use crate::core::pcb_route_auto::{Connection, Layers, PAD_ERROR, Plan, Worlds};
use crate::core::pcb_route_connect::STOPPED;
use crate::core::pcb_route_limits::{CopperIds, ViaBan, apply_to_board, written};
use crate::core::pcb_route_verify::{PLACEMENT, SIZES, window::Window};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::{BoardChange, net_handle};

use super::CELL;

pub(super) fn nearby_fill(zone: &crate::pcb::zone::Zone, layer: crate::pcb::layer::PcbLayerId, from: V2) -> impl Iterator<Item = V2> {
    let fill = zone.fill_poly_set(layer);
    (1..=6).flat_map(move |step| {
        [(0,-1), (1,0), (0,1), (-1,0), (1,-1), (1,1), (-1,1), (-1,-1)]
            .into_iter().filter_map(move |(x,y)| {
                if x != 0 && y != 0 && step > 4 { return None; }
                Some(V2::new(from.x.checked_add(x * step * CELL)?, from.y.checked_add(y * step * CELL)?))
            })
    }).filter(move |&at| fill.contains(at, -1, 0, false))
}

fn end_lies_inside(fill: &ShapePolySet, at: V2, radius: i32) -> bool {
    [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().all(|(x, y)| fill.contains(V2::new(at.x + x * radius, at.y + y * radius), -1, 0, false))
}

pub(in crate::core::pcb_route_auto) fn drop_to_plane(
    worlds: &mut Worlds,
    board: &Board,
    connection: &Connection,
    layers: &Layers,
    plan: &Plan,
    preferred: Option<i32>,
) -> Result<Vec<BoardChange>, String> {
    let ItemRef::Zone(index) = connection.target else { unreachable!() };
    let zone = &board.zones[index as usize];
    let Item::Pad(pad) = board.item(connection.source) else { unreachable!() };
    let net = connection.net;
    let from = pad.pos;
    let fail = |why: &str| format!("NoPlaneSite: {why} by {} at ({:.3}, {:.3}) mm", board.net_name(net), f64::from(from.x) / 1e6, f64::from(from.y) / 1e6);
    let direct = layers.source.len() == 1 && layers.target == layers.source;
    if !direct && !layers.vias {
        return Err(fail("a through via is required"));
    }
    let layer = *layers.source.first().ok_or_else(|| fail("no pad layer"))?;
    let spec = worlds.rules.expect("a planned connection has a spec");
    let sizes = spec.borrow_mut().sizes(net, layer, from);
    let width = plan.net_intent(net).map_or(sizes.width, |i| i.width(sizes.width)).max(worlds.tool.board_min_track_width());
    let width = width.max(preferred.unwrap_or_default());
    if direct {
        let minimum = worlds.tool.board_min_track_width().max(worlds.tool.width_rule_min(from, net_handle(net), layer).unwrap_or_default());
        let size = pad.size(layer);
        let neck = size.x.min(size.y).max(minimum).max(plan.net_intent(net).map_or(minimum, |intent| intent.width(minimum)));
        let fallback = (!sizes.explicit_width && preferred.is_none() && neck < width).then_some(neck);
        let fill = zone.fill_poly_set(layer);
        let mut sites: Vec<_> = nearby_fill(zone, layer, from).collect();
        for candidate in std::iter::once(width).chain(fallback) {
            sites.sort_by_cached_key(|&at| !end_lies_inside(&fill, at, candidate / 2));
            for &at in &sites {
                if worlds.job.cancelled() { return Err(STOPPED.into()); }
                if candidate < width && (at - from).euclidean_norm() > size.x.max(size.y) { continue; }
                if !worlds.tool.segment_free(from, at, layer, net_handle(net), candidate) { continue; }
                let mut item = BoardTrack::Track(Track {
                    start: from, end: at, mid: None, width: candidate, layer, net, locked: false, has_solder_mask: false,
                    local_solder_mask_margin: None, uuid: Kiid::NIL,
                });
                CopperIds::new(board, &worlds.kept).assign(&mut item);
                let changes = vec![BoardChange::Add { item, group: None }];
                if accept(worlds, board, &changes, Box2I::by_corners(from, at).inflated_by(candidate))? {
                    return Ok(changes);
                }
            }
        }
        return Err(format!("No clear track to nearby fill by {} at ({:.3}, {:.3}) mm", board.net_name(net), f64::from(from.x) / 1e6, f64::from(from.y) / 1e6));
    }
    let diameter = sizes.via_diameter;
    let drill = sizes.via_drill;
    let keepout = ViaBan::of(board, &worlds.kept, diameter, drill, worlds.tool.hole_to_hole_min());
    let target: Vec<_> = zone.fills.keys().filter(|to| layers.target.contains(to) && **to != layer).map(|&to| zone.fill_poly_set(to)).collect();
    let mut sites: Vec<_> = (-10_i32..=10)
        .flat_map(|x| (-10_i32..=10).map(move |y| (x * x + y * y, x, y)))
        .filter(|&(d, _, _)| d > 0 && d <= 100)
        .collect();
    sites.sort_unstable();
    let mut reason = "no fill within 2.5 mm";
    for (d, x, y) in sites {
        if worlds.job.cancelled() {
            return Err(STOPPED.into());
        }
        let Some(px) = from.x.checked_add(x * CELL) else { continue };
        let Some(py) = from.y.checked_add(y * CELL) else { continue };
        let at = V2::new(px, py);
        if !target.iter().any(|fill| fill.contains(at, -1, 0, false)) {
            continue;
        }
        if d > 36 {
            reason = "no filled site within a 1.5 mm stub";
            break;
        }
        if pad.hit_test(at, diameter / 2, PAD_ERROR) || !keepout.clear(at) {
            reason = "the nearest via would touch a pad, hole or connector";
            continue;
        }
        if !spec.borrow_mut().allows_via(net, at) || !worlds.tool.via_free(at, net_handle(net), diameter, drill) {
            reason = "a via would break the rules";
            continue;
        }
        let offset = match (x,y) {
            (0,_) | (_,0) => V2::default(),
            _ if x.abs() > y.abs() => V2::new(x.signum() * (x.abs() - y.abs()) * CELL, 0),
            _ => V2::new(0, y.signum() * (y.abs() - x.abs()) * CELL),
        };
        let start = from + offset;
        if !pad.hit_test(start, 0, PAD_ERROR) || !worlds.tool.segment_free(start, at, layer, net_handle(net), width) {
            reason = "the pad stub is blocked";
            continue;
        }
        let stub =
            Track { start, end: at, mid: None, width, layer, net, locked: false, has_solder_mask: false, local_solder_mask_margin: None, uuid: Kiid::NIL };
        let mut via = Via { pos: at, net, ..Via::new() };
        via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
        via.padstack.drill.start = F_CU;
        via.padstack.drill.end = B_CU;
        via.padstack.drill.size = V2::new(drill, drill);
        let mut ids = CopperIds::new(board, &worlds.kept);
        let changes: Vec<_> = [BoardTrack::Track(stub), BoardTrack::Via(via)]
            .into_iter()
            .map(|mut item| {
                ids.assign(&mut item);
                BoardChange::Add { item, group: None }
            })
            .collect();
        if accept(worlds, board, &changes, Box2I::by_corners(from, at).inflated_by(width.max(diameter)))? {
            return Ok(changes);
        }
        reason = "the stub or via fails the local design rules";
    }
    Err(fail(reason))
}

fn accept(worlds: &mut Worlds, board: &Board, changes: &[BoardChange], rect: Box2I) -> Result<bool, String> {
    let mut candidate = board.clone();
    apply_to_board(&mut candidate, &worlds.kept);
    apply_to_board(&mut candidate, changes);
    let window = Window::new(&candidate, worlds.inputs);
    let codes: Vec<_> = PLACEMENT.into_iter().chain(SIZES).collect();
    let check = window.check_edit(rect, &codes, worlds.job)?;
    if check.iter().any(|v| changes.iter().filter_map(written).any(|track| v.items.contains(&track.uuid()))) {
        return Ok(false);
    }
    worlds.kept.extend_from_slice(changes);
    worlds.rebuild()?;
    Ok(true)
}
