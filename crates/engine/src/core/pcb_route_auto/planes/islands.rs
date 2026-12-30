use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::core::pcb_route_auto::{CommandError, Connection, Entry, FieldStats, Layers, Spec, Worlds, field_route, layers_of, stitch::Pass};
use crate::core::pcb_route_check::Joins;
use crate::core::pcb_route_guard::Guard;
use crate::core::pcb_route_limits::{CopperIds, ViaBan, apart};
use crate::core::pcb_route_verify::board_with;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::{ConnectivityData, items::ZoneLayer};
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::{BoardTrack, Via};
use crate::router::pns_kicad_iface::{BoardChange, net_handle};

const STEP: i32 = 100_000;

fn sites(fill: &ZoneLayer, from: V2) -> Vec<V2> {
    let bounds = fill.outline().bbox(0);
    let mut sites = Vec::new();
    let first = |n: i32| n.saturating_add((-n.rem_euclid(STEP)).rem_euclid(STEP));
    let span = |lo: i32, hi: i32| (i64::from(hi) - i64::from(lo)) / i64::from(STEP) + 1;
    if span(bounds.x(), bounds.right()) * span(bounds.y(), bounds.bottom()) > 250_000 {
        return sites;
    }
    for x in (first(bounds.x())..=bounds.right()).step_by(STEP as usize) {
        for y in (first(bounds.y())..=bounds.bottom()).step_by(STEP as usize) {
            let at = V2::new(x, y);
            if fill.contains_point(at) {
                sites.push(at);
            }
        }
    }
    sites.sort_by_cached_key(|&at| (apart(at, from) as i64, at.x, at.y));
    sites
}

fn closes(pass: &Pass, board: &Board, net: i32, trial: &[Entry]) -> bool {
    let mut filled = board_with(pass.base, trial);
    if super::refill(&mut filled, pass.inputs, pass.job, true).is_err() { return false; }
    let joins = Joins::new(&filled);
    let mut extra = BTreeMap::<i32, usize>::new();
    for open in joins.unconnected_nets() {
        if open == net { return false; }
        *extra.entry(open).or_default() += 1;
    }
    let Some(guard) = Guard::new(&pass.plan.file, pass.inputs, board, pass.job) else { return false };
    for open in guard.joins().unconnected_nets() {
        if let Some(count) = extra.get_mut(&open) {
            *count = count.saturating_sub(1);
        }
    }
    extra.values().all(|n| *n == 0) && guard.harms_poured(&filled, &joins, pass.job).is_some_and(|harms| harms.is_empty())
}

fn connect(pass: &mut Pass, board: &Board, log: &mut Vec<Entry>, net: i32, source: ItemRef, fill: &ZoneLayer, of: &[usize]) -> Result<bool, CommandError> {
    let Item::Via(start) = board.item(source) else { return Ok(false) };
    let from = start.pos;
    let layers: Vec<_> = layers_of(board, source).into_iter().filter(|&layer| layer != fill.layer && pass.plan.allows(net, layer)).collect();
    if layers.is_empty() { return Ok(false); }
    let sites = sites(fill, from);
    if sites.is_empty() { return Ok(false); }
    let rules = RefCell::new(Spec::read(board, &pass.plan.file, pass.inputs.project_file(), pass.inputs.rules(), &[net].into(), None));
    if !rules.borrow().net(net).is_some_and(|n| n.partner.is_none() && n.length.is_empty() && n.skew.is_none() && n.via_count_max.is_none()) {
        return Ok(false);
    }
    let design = BoardDesignSettings::load(pass.inputs.project_file(), board);
    let drill = design.min_through_drill;
    let diameter = design.vias_min_size.max(drill + 2 * design.vias_min_annular_width);
    if drill <= 0 || diameter <= drill { return Ok(false); }
    let mut probe = pass.inputs.build(board)?;
    probe.use_command_settings();
    let ban = ViaBan::of(board, &[], diameter, drill, probe.hole_to_hole_min());
    let mut tried = Vec::new();
    for to in sites {
        if pass.job.cancelled() || tried.len() == 6 { break; }
        if tried.iter().any(|&at| apart(at, to) < f64::from(diameter / 2)) || !ban.clear(to)
            || !rules.borrow_mut().permits_via(net, to, diameter, drill) || !probe.via_free(to, net_handle(net), diameter, drill) {
            continue;
        }
        let clear: Vec<_> = layers.iter().copied().filter(|&layer| {
            let sizes = rules.borrow_mut().sizes(net, layer, from);
            let width = pass.plan.net_intent(net).map_or(sizes.width, |i| i.width(sizes.width));
            probe.segment_free(to, to, layer, net_handle(net), width) && probe.segment_free(from, from, layer, net_handle(net), width)
        }).collect();
        if clear.is_empty() { continue; }
        tried.push(to);
        let mut via = Via { pos: to, net, ..Via::new() };
        via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
        via.padstack.drill.start = F_CU;
        via.padstack.drill.end = B_CU;
        via.padstack.drill.size = V2::new(drill, drill);
        let mut item = BoardTrack::Via(via);
        CopperIds::new(board, []).assign(&mut item);
        let mut trial_board = board.clone();
        let target = ItemRef::Track(trial_board.tracks.len() as u32);
        trial_board.tracks.push(item.clone());
        let world = pass.plan.world_board(&trial_board);
        let mut tool = pass.inputs.build(&world)?;
        tool.use_command_settings();
        let mut worlds = Worlds::new(tool, pass.inputs, world, pass.job);
        worlds.rules = Some(&rules);
        let connection = Connection { net, source, target, from, to, length: apart(from, to) as i64 };
        let route = Layers { source: clear.clone(), target: clear.clone(), middle: clear, planes: pass.plan.planes().to_vec(), vias: false, bias: None, avoid_pour: None };
        let Ok(path) = field_route(&mut worlds, &trial_board, &connection, &route, pass.plan, &mut FieldStats::default()) else { continue };
        let mut changes = vec![BoardChange::Add { item, group: None }];
        if !path.iter().all(|change| matches!(change, BoardChange::Add { item: BoardTrack::Track(t), .. } if t.net == net)) { continue; }
        changes.extend(path);
        if changes.iter().filter_map(crate::core::pcb_route_limits::written).any(|item| pass.plan.protect.kept(board, item)) { continue; }
        let mut trial = log.clone();
        trial.push(Entry { of: of.to_vec(), changes, narrowed: None });
        let Some(checked) = pass.settled(trial)? else { continue };
        if closes(pass, board, net, &checked) {
            *log = checked;
            return Ok(true);
        }
    }
    Ok(false)
}

pub(in crate::core::pcb_route_auto) fn bridge(pass: &mut Pass, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>) -> Result<Option<i32>, CommandError> {
    let plan = pass.plan;
    if !plan.field || !plan.vias || !plan.full_check || plan.repair.is_some() || (plan.skipped.is_empty() && failed.is_empty()) || plan.plane_nets.is_empty() || pass.job.cancelled() {
        return Ok(None);
    }
    let mut board = board_with(pass.base, log);
    if !log.is_empty() && super::refill(&mut board, pass.inputs, pass.job, true).is_err() { return Ok(None); }
    let data = ConnectivityData::build(&mut board);
    let items = &data.algo.list.items;
    for edge in data.unconnected_edges() {
        let net = edge.net;
        if !matches!((edge.source, edge.target), (ItemRef::Zone(_), ItemRef::Zone(_))) || !plan.plane_nets.contains(&net)
            || plan.net_intent(net).is_some_and(|i| i.skip || i.protect || i.vias() > 1) { continue; }
        let of: Vec<_> = failed.keys().copied().filter(|&i| plan.connections[i].net == net).collect();
        if of.is_empty() && !plan.skipped.iter().any(|s| s.copper_area == Some(net)) { continue; }
        let clusters: Vec<_> = data.algo.ratsnest_clusters.iter().filter(|c| c.origin_net() == net).collect();
        let [a, b] = clusters[..] else { continue };
        for (source, target) in [(a,b), (b,a)] {
            for &id in target.items() {
                let Some(fill) = &items[id].zone else { continue };
                if ![edge.source, edge.target].contains(&items[id].parent) { continue; }
                let mut anchors: Vec<_> = source.items().iter().filter_map(|&id| {
                    let parent = items[id].parent;
                    let Item::Via(via) = board.item(parent) else { return None };
                    Some((apart(via.pos, fill.outline().bbox(0).centre()) as i64, parent))
                }).collect();
                anchors.sort_unstable();
                for (_, via) in anchors.into_iter().take(3) {
                    if connect(pass, &board, log, net, via, fill, &of)? {
                        for index in of { failed.remove(&index); }
                        return Ok(Some(net));
                    }
                }
            }
        }
    }
    Ok(None)
}
