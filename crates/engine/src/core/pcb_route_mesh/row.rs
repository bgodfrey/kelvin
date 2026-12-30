use super::super::pcb_escape::laid::through_via;
use super::super::pcb_escape::problem::Rules;
use super::super::pcb_route_limits::{CopperIds, ViaBan};
use super::{CommandError, Job, Plan, RouterInputs, Spec};
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::net_handle;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn screen(plan: &Plan, board: &Board, inputs: &RouterInputs, spec: &RefCell<Spec>, wanted: &BTreeSet<i32>, job: &Job) -> Result<Board, CommandError> {
    let mut field = board.clone();
    let mut tool = inputs.build(board)?;
    tool.use_command_settings();
    let (via, drill) = super::style::via_sizes(board, inputs.project_file()).minimum;
    let hole_gap = tool.hole_to_hole_min();
    if drill <= 0 || via <= drill {
        return Ok(field);
    }
    let mut ids = CopperIds::new(board, []);
    let ban = ViaBan::of(board, &[], via, drill, hole_gap);
    let mut observed = BTreeMap::new();
    for part in &board.footprints {
        for p in &part.pads {
            *observed.entry(p.net).or_insert(0) += 1;
        }
    }
    let mut spec = spec.borrow_mut();
    let mut used: Vec<V2> = Vec::new();
    let width_min = tool.board_min_track_width();
    for part in &board.footprints {
        let ordinary = |p: &Pad| {
            p.attribute == PadAttrib::Smd
                && wanted.contains(&p.net)
                && observed[&p.net] > 1
                && spec.net(p.net).is_some_and(|n| n.partner.is_none() && n.length.is_empty() && !n.counted)
        };
        let mut rows = Vec::new();
        for p in part.pads.iter().filter(|p| ordinary(p)) {
            if job.cancelled() {
                return Ok(field);
            }
            let layer = if p.is_on_layer(F_CU) { F_CU } else { B_CU };
            if !p.is_on_layer(layer) {
                continue;
            }
            let size = p.size(layer);
            let angle = p.padstack.orientation.as_radians();
            if size.x.max(size.y) > 700_000 || (2. * angle).sin().abs() > 1e-6 {
                continue;
            }
            let size = if angle.cos().abs() > 0.5 { size } else { V2::new(size.y, size.x) };
            let side = |d: V2, across: V2| {
                part.pads.iter().find(|q| {
                    q.net != p.net && q.is_on_layer(layer) && {
                        let delta = q.pos - p.pos;
                        (1..550_000).contains(&delta.dot(d)) && delta.dot(across).abs() < 35_000
                    }
                })
            };
            for ahead in [V2::new(1, 0), V2::new(0, 1)] {
                let around = V2::new(-ahead.y, ahead.x);
                let (Some(a), Some(b)) = (side(around, ahead), side(-around, ahead)) else {
                    continue;
                };
                let paired = |q: &Pad| spec.net(q.net).is_some_and(|n| n.partner.is_some());
                if !(paired(a) && ordinary(b) || paired(b) && ordinary(a)) {
                    continue;
                }
                let (near, away) = if paired(a) { (b, -around) } else { (a, around) };
                let far = part.pads.iter().find(|q| {
                    let delta = q.pos - near.pos;
                    q.net != near.net && q.is_on_layer(layer) && ordinary(q) && (1..550_000).contains(&delta.dot(away)) && delta.dot(ahead).abs() < 35_000
                });
                rows.push((p, layer, size, ahead, around, near, far));
            }
        }
        for (p, layer, size, ahead, around, near, far) in rows {
            let net = p.net;
            if plan.plane_nets.contains(&net) {
                continue;
            }
            let handle = net_handle(net);
            let sizes = spec.sizes(net, layer, p.pos);
            let desired = plan.net_intent(net).and_then(|i| i.min_width_nm).unwrap_or_default();
            let width = width_min.max(tool.width_rule_min(p.pos, handle, layer).unwrap_or_default()).max(desired);
            if width <= 0 {
                continue;
            }
            let rules = Rules { width, via, drill, clearance: sizes.clearance, hole_gap, hole_clearance: 0 };
            let mut site = None;
            let mut exits = 0;
            for u in [ahead, -ahead, around, -around] {
                let b = V2::new(-u.y, u.x);
                let mut exit = false;
                for extra in [5_000, 55_000, 105_000, 205_000, 305_000] {
                    let offset = if u.x != 0 { size.x } else { size.y };
                    let dist = (offset + via) / 2 + extra;
                    for t in [0i32, 50_000, -50_000, 100_000, -100_000, 200_000, -200_000] {
                        let scale = |v: V2, k: i32| V2::new(v.x * k, v.y * k);
                        let at = p.pos + scale(u, dist) + scale(b, t);
                        let mid = p.pos + scale(u, dist - t.abs());
                        if !ban.clear(at)
                            || !tool.via_free(at, handle, via, drill)
                            || !spec.permits_via(net, at, via, drill)
                            || !tool.segment_free(p.pos, mid, layer, handle, width)
                            || (at != mid && !tool.segment_free(mid, at, layer, handle, width))
                        {
                            continue;
                        }
                        exit = true;
                        if site.is_none() && u.dot(ahead) != 0 && !used.iter().any(|&q| (at - q).euclidean_norm() < rules.via_step()) {
                            site = Some(at);
                        }
                    }
                }
                if exit {
                    exits += 1;
                    if exits > 1 {
                        break;
                    }
                }
            }
            if exits == 1
                && let Some(at) = site
            {
                if let Some(far) = far {
                    let direction = if (at - p.pos).dot(ahead) > 0 { ahead } else { -ahead };
                    let half = (if direction.x != 0 { size.x } else { size.y }) / 2;
                    let offset = direction * (half + via + 3 * sizes.clearance + width / 2);
                    let track = super::spacing::segment(near.net, layer, width, near.pos + offset, far.pos + offset);
                    let mut item = BoardTrack::Track(track);
                    ids.assign(&mut item);
                    field.tracks.push(item);
                }
                used.push(at);
                let mut item = BoardTrack::Via(through_via(at, net, &rules));
                ids.assign(&mut item);
                field.tracks.push(item);
            }
        }
    }
    Ok(field)
}
