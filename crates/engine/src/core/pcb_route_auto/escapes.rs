use super::{CommandError, Entry, Spec, layers_of, planes, stitch::Pass};
use crate::core::pcb_route_check::Joins;
use crate::core::pcb_route_field as field;
use crate::core::pcb_route_limits::{CopperIds, ViaBan};
use crate::core::pcb_route_verify::board_with;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::{ConnectivityData, UnconnectedEdge};
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::{BoardChange, net_handle};
use std::collections::{BTreeMap, BTreeSet};

mod pair;
use crate::pcb::layer::PcbLayerId;

fn trace(start: V2, end: V2, layer: PcbLayerId, net: i32, width: i32) -> BoardTrack {
    BoardTrack::Track(Track {
        start,
        end,
        net,
        width,
        layer,
        mid: None,
        locked: false,
        has_solder_mask: false,
        local_solder_mask_margin: None,
        uuid: Kiid::NIL,
    })
}

fn through(at: V2, net: i32, diameter: i32, drill: i32) -> BoardTrack {
    let mut via = Via { pos: at, net, ..Via::new() };
    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
    via.padstack.drill.start = F_CU;
    via.padstack.drill.end = B_CU;
    via.padstack.drill.size = V2::new(drill, drill);
    BoardTrack::Via(via)
}

fn search(pass: &Pass, board: &Board, edge: UnconnectedEdge, outer: bool, reverse: bool) -> Result<Option<Vec<BoardChange>>, CommandError> {
    let net = edge.net;
    let plan = pass.plan;
    let mut ends = [(edge.source, edge.source_pos), (edge.target, edge.target_pos)];
    if reverse {
        ends.reverse();
    }
    let [(a, from), (b, to)] = ends;
    let source = layers_of(board, a);
    let target = layers_of(board, b);
    let mut spec = Spec::read(board, &plan.file, pass.inputs.project_file(), pass.inputs.rules(), &[net].into(), None);
    let layers: Vec<_> = plan
        .searched
        .iter()
        .copied()
        .filter(|&l| (!outer || [F_CU, B_CU].contains(&l)) && plan.allows(net, l) && spec.allows_track(net, l, from))
        .collect();
    if source.len() != 1 || target.len() != 1 || !layers.contains(&source[0]) || !layers.contains(&target[0]) {
        return Ok(None);
    }
    let design = BoardDesignSettings::load(pass.inputs.project_file(), board);
    let drill = design.min_through_drill;
    let diameter = design.vias_min_size.max(drill.saturating_add(design.vias_min_annular_width.saturating_mul(2)));
    let sizes = spec.sizes(net, source[0], from);
    let width = plan.net_intent(net).map_or(sizes.width, |i| i.width(sizes.width)).max(design.track_min_width);
    if drill <= 0 || diameter <= drill || diameter > sizes.via_diameter || width <= 0 {
        return Ok(None);
    }
    let paired = spec.net(net).is_some_and(|net| net.partner.is_some());
    let mut tool = pass.inputs.build(board)?;
    tool.use_command_settings();
    let mut ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
    ban.approach(&BTreeSet::from([net]), drill);
    let exposed: Vec<_> = board
        .drawings
        .iter()
        .filter_map(|drawing| {
            let crate::pcb::item::Drawing::Shape(shape) = drawing else { return None };
            (shape.net == net && shape.has_solder_mask)
                .then(|| crate::pcb::item_bbox::drawing_bbox(board, None, drawing))
                .flatten()
                .map(|bounds| bounds.inflated_by(diameter / 2))
        })
        .collect();
    let blocked = |p| !ban.clear(p) || exposed.iter().any(|area| area.contains(p));
    let request = field::Request {
        job: pass.job,
        keepouts: plan.dfm.then_some(&plan.keepouts),
        experiment: plan.experiment,
        directions: (!paired).then_some(&plan.directions),
        plane: plan.map.penalty(plan, net, false, None),
        no_via: &blocked,
        net: net_handle(net),
        partner: None,
        from,
        to,
        source,
        target,
        layers,
        width,
        diameter,
        drill,
        vias: true,
        via_cost: if paired { plan.pair_via_cost } else { plan.via_cost },
        retry_max: plan.retry_max,
        at_end: &|p| p == from || p == to,
        own: None,
        area: None,
        allows: None,
        bias: None,
        guard: None,
    };
    let mut store = field::TileStore::default();
    store.sync(board, &[], tool.clearances_read_only_item_classes());
    let Ok(found) = field::search(&mut tool, &request, true, &[], &mut store) else {
        return Ok(None);
    };
    let mut ids = CopperIds::new(board, []);
    let mut changes = Vec::new();
    let mut add = |mut item: BoardTrack| {
        ids.assign(&mut item);
        changes.push(BoardChange::Add { item, group: None });
    };
    let mut layer = found.start_layer;
    let mut start = from;
    for (end, next) in found.points.iter().map(|p| (p.at, p.via_to)).chain([(to, None)]) {
        if start != end {
            if !tool.segment_free(start, end, layer, net_handle(net), width) {
                return Ok(None);
            }
            add(trace(start, end, layer, net, width));
        }
        if let Some(other) = next {
            if blocked(end) || !spec.permits_via(net, end, diameter, drill) || !tool.via_free(end, net_handle(net), diameter, drill) {
                return Ok(None);
            }
            add(through(end, net, diameter, drill));
            layer = other;
        }
        start = end;
    }
    Ok(Some(changes))
}

pub(super) fn recover(pass: &mut Pass, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>) -> Result<Option<i32>, CommandError> {
    let mut changed = planes::bridge(pass, log, failed)?;
    let mut drawing = changed.is_some();
    let plan = pass.plan;
    if !plan.whole || !plan.field || !plan.vias || !plan.full_check || plan.repair.is_some() || plan.searched.len() < 3 || pass.job.cancelled() {
        return Ok(changed);
    }
    let rules = pass.rules;
    let constrained = |net| {
        rules
            .borrow()
            .net(net)
            .is_some_and(|n| n.partner.is_some() && (n.skew.is_some() || n.uncoupled_max.is_some()))
    };
    if !failed.keys().any(|&i| constrained(plan.connections[i].net))
        && !pass
            .base
            .drawings
            .iter()
            .any(|d| matches!(d,crate::pcb::item::Drawing::Shape(s) if s.net>0 && plan.skipped.iter().any(|skip|skip.net==pass.base.net_name(s.net))))
    {
        return Ok(changed);
    }
    let mut board = board_with(pass.base, log);
    if planes::refill(&mut board, pass.inputs, pass.job, true).is_err() {
        return Ok(changed);
    }
    let data = ConnectivityData::build(&mut board);
    for edge in data.unconnected_edges() {
        let net = edge.net;
        let shape = matches!(
            (edge.source, edge.target),
            (ItemRef::Shape(_), ItemRef::Pad { .. }) | (ItemRef::Pad { .. }, ItemRef::Shape(_))
        );
        if pass.job.cancelled() {
            break;
        }
        if plan.windows.contains_key(&net) || plan.plane_nets.contains(&net) || plan.net_intent(net).is_some_and(|i| i.skip || i.vias() > 1) {
            continue;
        }
        let of: Vec<_> = failed.keys().copied().filter(|&i| plan.connections[i].net == net).collect();
        if shape {
            if drawing || !plan.skipped.iter().any(|s| s.net == board.net_name(net)) {
                continue;
            }
        } else if !constrained(net)
            || of.len() != 1
            || !plan.layers_for[of[0]].vias
            || !matches!((edge.source, edge.target), (ItemRef::Pad { .. }, ItemRef::Pad { .. }))
        {
            continue;
        }

        let pair = constrained(net);
        for reverse in [false, true] {
            if pass.job.cancelled() {
                break;
            }
            let Some(changes) = search(pass, &board, edge, pair, reverse)? else {
                continue;
            };
            if changes
                .iter()
                .filter_map(crate::core::pcb_route_limits::written)
                .any(|item| plan.protect.kept(&board, item))
            {
                continue;
            }
            let mut trial = log.clone();
            trial.push(Entry {
                of: of.clone(),
                changes,
                narrowed: None,
            });
            let Some(accepted) = pass.settled(trial)? else { continue };
            let mut after = board_with(pass.base, &accepted);
            if planes::refill(&mut after, pass.inputs, pass.job, true).is_err() {
                break;
            }
            let joins = Joins::new(&after);
            if joins.unconnected_nets().any(|n| n == net) || Joins::new(&board).lost_pad(&joins).is_some() {
                continue;
            }

            *log = accepted;
            board = after;
            for index in &of {
                failed.remove(index);
            }
            if shape {
                drawing = true;
                changed = Some(net);
            } else {
                changed = changed.or(Some(net));
            }
            break;
        }
    }
    if let Some(net) = pair::recover(pass, &board, log, failed)? {
        changed = changed.or(Some(net));
    }
    Ok(changed)
}
