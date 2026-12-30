mod grid;

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::{V2, seg::Seg};
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{ConstraintOption, DrcConstraintType, Severity};
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::drc::{code::DrcCode, job::DrcBoard};
use crate::pcb::expr::item::ItemId;
use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK, PcbLayerId};
use crate::pcb::length_delay::tuning_profile_parameters_user_defined::TuningProfileGeometryContext;
use crate::pcb::length_delay::tuning_profiles::{ProfileType, read_tuning_profiles};
use crate::pcb::padstack::PadShape;
use crate::pcb::track::{BoardTrack, Track};
use crate::project::project_file::NetClass;
use crate::router::pns_kicad_iface::BoardChange;

use super::super::pcb_route_check::Joins;
use super::super::pcb_route_limits::{CopperIds, ViaBan, written};
use super::super::pcb_route_spec::Beside;
use super::super::pcb_route_verify::violations;
use super::{Board, Checkpoints, Desk, Mesh, Request, Spec, board_with, lay};

#[derive(Clone, Copy)]
struct Trace {
    layer: PcbLayerId,
    width: i32,
    rate: i32,
}

struct Link {
    index: usize,
    net: i32,
    ends: [V2; 2],
    traces: [Trace; 2],
    clearance: i32,
    min: i32,
    max: i32,
}

fn failures(request: &Request<'_>, board: &Board) -> BTreeSet<Kiid> {
    let inputs = request.inputs;
    violations(inputs.board_file(), inputs.project_file(), inputs.rules(), board.clone(), Some(&[DrcCode::LengthOutOfRange]), &[], request.job)
        .into_iter()
        .flat_map(|v| v.items)
        .collect()
}

fn links(request: &Request<'_>, board: &Board) -> Vec<Link> {
    let Some(project) = request.inputs.project_file() else { return Vec::new() };
    let profiles = read_tuning_profiles(project);
    if profiles.is_empty() {
        return Vec::new();
    }
    let spec = request.spec.borrow();
    let mut count = BTreeMap::new();
    for pad in board.footprints.iter().flat_map(|fp| &fp.pads) {
        *count.entry(pad.net).or_insert(0) += 1;
    }
    for item in &board.tracks {
        count.remove(&item.net());
    }
    let candidates: Vec<_> = request
        .plan
        .connections
        .iter()
        .enumerate()
        .filter_map(|(index, c)| {
            let net = spec.net(c.net)?;
            if net.counted || net.partner.is_some() || !net.length.is_empty() || count.get(&c.net) != Some(&2) {
                return None;
            }
            let pad = |item| match item {
                ItemRef::Pad { footprint, pad } => Some((ItemId::Pad { footprint, pad }, &board.footprints[footprint as usize].pads[pad as usize])),
                _ => None,
            };
            let (a, from) = pad(c.source)?;
            let (b, to) = pad(c.target)?;
            let layers = &request.plan.layers_for[index];
            if from.pos == to.pos {
                return None;
            }
            let allowed = |layer: &PcbLayerId| layers.middle.contains(layer) && request.plan.allows(c.net, *layer);
            let source = layers.source.iter().copied().filter(allowed);
            let target = layers.target.iter().copied().filter(allowed);
            let pair = source.flat_map(|first| target.clone().map(move |last| [first, last]))
                .filter(|[first, last]| first == last || request.plan.vias && layers.vias)
                .min_by_key(|[first, last]| first != last)?;
            Some((index, a, b, from, to, pair))
        })
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let drc = DrcBoard::new(request.inputs.board_file(), board.clone(), Some(project.clone()));
    let expr = drc.expr_board();
    let engine = match request.inputs.rules() {
        Some(rules) => drc.engine_with_rules(&expr, rules.text.as_deref(), &rules.name),
        None => drc.engine(&expr),
    };
    expr.rebuild_from_to_cache();
    let clearance = engine.worst_clearance_between_items(DrcConstraintType::Clearance);
    let mut result = Vec::new();
    for (index, a, b, from, to, layers) in candidates {
        let eval = |item| engine.eval_rules(&expr, DrcConstraintType::Length, Some(item), None, item.layer(&drc.board));
        let limit = eval(a);
        if limit.is_null()
            || limit.severity(&engine) == Severity::Ignore
            || limit.options >> ConstraintOption::TimeDomain as u8 & 1 == 0
            || !limit.value.has_min()
            || !limit.value.has_max()
            || limit.parent_rule != eval(b).parent_rule
        {
            continue;
        }
        let class = expr.effective_net_class(a);
        let Some(profile) = profiles.iter().find(|p| p.type_ == ProfileType::Single && p.profile_name == class.tuning_profile) else { continue };
        let width = request.plan.net_intent(from.net).and_then(|i| i.min_width_nm).unwrap_or(1).max(1);
        let [Some(first), Some(last)] = layers.map(|layer| {
            let entry = profile.track_propagation_entries_map.get(&layer)?;
            let rate = entry.get_delay(false);
            (entry.width >= width && rate > 0).then_some(Trace { layer, width: entry.width, rate })
        }) else { continue };
        let mut traces = [first, last];
        let mut ends = [from.pos, to.pos];
        if (from.pos.y, from.pos.x) > (to.pos.y, to.pos.x) {
            ends.reverse();
            traces.reverse();
        }
        let mut delay = i64::from(from.pad_to_die_delay) + i64::from(to.pad_to_die_delay);
        if first.layer != last.layer {
            let calc = &drc.state.length_calculation;
            let class = NetClass { tuning_profile: Some(class.tuning_profile.clone()), ..NetClass::default() };
            let context = TuningProfileGeometryContext { net_class: Some(&class), ..Default::default() };
            delay += calc.tuning_profile_parameters.get_via_propagation_delay(&calc.board, first.layer, last.layer, F_CU, B_CU, &context);
        }
        let remaining = |value: i32| i32::try_from(i64::from(value) - delay);
        let (Ok(min), Ok(max)) = (remaining(limit.value.min()), remaining(limit.value.max())) else { continue };
        if max > 0 && i64::from((ends[1] - ends[0]).euclidean_norm()) * i64::from(first.rate.min(last.rate)) <= i64::from(max) * 1_000_000 {
            result.push(Link { index, net: from.net, ends, traces, clearance, min: min.max(0), max });
        }
    }
    result.sort_by_key(|link| (link.changes_layer(), link.ends[0].y, link.ends[0].x, link.net));
    result
}

impl Link {
    fn changes_layer(&self) -> bool {
        self.traces[0].layer != self.traces[1].layer
    }

    fn obstacles(&self, trace: Trace, board: &Board, spec: &mut Spec) -> Vec<(Seg, i32)> {
        let mut blocked = Vec::new();
        let layer = trace.layer;
        let mut tied = BTreeSet::new();
        let [a, b] = self.ends;
        let margin = ((grid::margin(self) + 1) * grid::STEP).saturating_add(self.clearance).saturating_add(trace.width / 2);
        let mut add = |net, kind, line: Seg, radius: i32| {
            let reach = margin.saturating_add(radius);
            if line.a.x.max(line.b.x) < a.x.min(b.x).saturating_sub(reach)
                || line.a.x.min(line.b.x) > a.x.max(b.x).saturating_add(reach)
                || line.a.y.max(line.b.y) < a.y.saturating_sub(reach)
                || line.a.y.min(line.b.y) > b.y.saturating_add(reach)
            {
                return;
            }
            let clearance = spec.clearance_to(self.net, layer, line.a, (net, kind));
            blocked.push((line, radius + trace.width / 2 + clearance));
        };
        for (i, fp) in board.footprints.iter().enumerate() {
            for (j, pad) in fp.pads.iter().enumerate() {
                if !pad.is_on_layer(layer) || pad.net == self.net {
                    continue;
                }
                let mask = layer == F_CU && pad.is_on_layer(F_MASK) || layer == B_CU && pad.is_on_layer(B_MASK);
                if !mask && fp.is_net_tie() && self.ends.contains(&pad.pos) && fp.pads.iter().any(|p| p.net == self.net && p.pos == pad.pos) {
                    tied.insert((pad.net, pad.pos));
                    continue;
                }
                let size = pad.size(layer);
                let radius = match pad.shape(layer) {
                    PadShape::Circle | PadShape::Oval => size.x.max(size.y) / 2,
                    _ => pad.bounding_radius(board.design.max_error),
                };
                add(pad.net, Beside::Pad { footprint: i as u32, pad: j as u32 }, Seg::new(pad.pos, pad.pos), radius);
            }
        }
        for item in &board.tracks {
            match item {
                BoardTrack::Via(v) if v.layer_set(board.copper_layer_count, false, false).contains(layer) => {
                    add(v.net, Beside::Via, Seg::new(v.pos, v.pos), v.width(layer) / 2);
                }
                BoardTrack::Track(t) if t.layer == layer && !tied.contains(&(t.net, t.start)) && !tied.contains(&(t.net, t.end)) => {
                    add(t.net, Beside::Track, Seg::new(t.start, t.end), t.width / 2)
                }
                _ => {}
            }
        }
        blocked
    }
}

fn clear_via(board: &Board, point: V2, diameter: i32, clearance: i32) -> bool {
    let gap = diameter / 2 + clearance;
    board.tracks.iter().all(|item| match item {
        BoardTrack::Via(v) => (v.pos - point).euclidean_norm() >= gap + v.width(F_CU) / 2,
        BoardTrack::Track(t) => Seg::new(t.start, t.end).distance(point) >= gap + t.width / 2,
    }) && board.footprints.iter().flat_map(|fp| &fp.pads).all(|pad| {
        let size = pad.size(F_CU);
        let diameter = match pad.shape(F_CU) {
            PadShape::Circle | PadShape::Oval => size.x.max(size.y),
            _ => size.euclidean_norm(),
        };
        (pad.pos - point).euclidean_norm() >= gap + diameter / 2
    })
}

fn cuts(board: &Board, before: &Joins, after: &Joins, laid: &[lay::Laid]) -> BTreeSet<usize> {
    let mut cuts = BTreeSet::new();
    for pad in before.split_off(after) {
        let Some(group) = after.group_of(pad) else { continue };
        for (_, layer, fill) in after.fills(board.item_net(pad)).filter(|&(id, _, _)| id == group) {
            let edge = fill.outline();
            let nearest = laid.iter().filter_map(|route| {
                let distance = route.changes.iter().filter_map(written).filter_map(|item| match item {
                    BoardTrack::Via(v) => Some(edge.distance(v.pos, true) - v.width(layer) / 2),
                    BoardTrack::Track(t) if t.layer == layer => {
                        let line = Seg::new(t.start, t.end);
                        edge.cpoints().iter().map(|&p| line.distance(p) - t.width / 2).min()
                    }
                    _ => None,
                }).min()?;
                Some((distance, route.net))
            }).min();
            if let Some((_, net)) = nearest {
                cuts.insert(net);
            }
        }
    }
    cuts
}

pub(super) struct Pending {
    nets: Vec<super::Net>,
    couples: Vec<super::Couple>,
    improving: bool,
}

pub(super) fn defer(desk: &Desk<'_>, mesh: &Mesh<'_>, improving: bool) -> bool {
    if desk.request.plan.connections.len() <= super::LARGE
        || mesh.effort() >= super::FIRST_HARVEST
        || mesh.job.search_time_left().is_none()
        || desk.request.inputs.project_file().is_none_or(|p| read_tuning_profiles(p).iter().all(|profile| !profile.enable_time_domain_tuning))
    {
        return false;
    }
    desk.request.pending.set(Some(Pending {
        nets: mesh.nets.clone(),
        couples: desk.couples.iter().copied().cloned().collect(),
        improving,
    }));
    true
}

pub(super) fn resume(desk: &Desk<'_>, mesh: &mut Mesh<'_>, checkpoints: &mut Checkpoints) {
    let Some(pending) = desk.request.pending.take() else { return };
    if mesh.job.cancelled() {
        return;
    }
    let couples: Vec<_> = pending.couples.iter().collect();
    let base = super::couples::with_couples(desk.request.base, &couples);
    let judge = desk.judge.over(&base, super::couples::owners(&couples));
    let saved = Desk { request: desk.request, base: &base, couples: &couples, judge };
    let live = mesh.nets.clone();
    mesh.adopt(pending.nets);
    super::limited::extend(&saved, mesh, checkpoints, pending.improving, &[]);
    extend(&saved, mesh, checkpoints);
    mesh.adopt(live);
}

pub(super) fn extend(desk: &Desk<'_>, mesh: &Mesh<'_>, checkpoints: &mut Checkpoints) {
    let request = desk.request;
    let Some((pairs, fixed)) = checkpoints.held_copper() else { return };
    if mesh.job.cancelled()
        || request.inputs.project_file().is_none_or(|p| read_tuning_profiles(p).iter().all(|profile| !profile.enable_time_domain_tuning))
    {
        return;
    }
    let base = board_with(request.original, fixed);
    let judge = desk.judge.over(&base, BTreeMap::new());
    let mut board = base.clone();
    let mut laid = Vec::new();
    let links = links(request, &board);
    if links.is_empty() {
        return;
    }
    let mut ids = CopperIds::new(&board, []);
    let mut proposed = BTreeMap::new();
    for link in &links {
        let Some(net) = mesh.nets.iter().position(|n| n.code == link.net) else { continue };
        if mesh.job.cancelled() {
            return;
        }
        let style = &mesh.styles[mesh.nets[net].style];
        let via = style.via_at(style.local.is_empty());
        let ban = link.changes_layer().then(|| ViaBan::of(&board, &[], via.0, via.1, mesh.hole_to_hole));
        let mut spec = request.spec.borrow_mut();
        let blocked = link.obstacles(link.traces[0], &board, &mut spec);
        let other = link.changes_layer().then(|| link.obstacles(link.traces[1], &board, &mut spec));
        let Some(route) = grid::route(link, &blocked, other.as_deref(), mesh.job, |point| {
            ban.as_ref().is_some_and(|ban| ban.clear(point))
                && spec.permits_via(link.net, point, via.0, via.1)
                && clear_via(&board, point, via.0, spec.sizes(link.net, F_CU, point).clearance)
        }) else { continue };
        let mut changes = Vec::new();
        let mut add = |mut item: BoardTrack| {
            ids.assign(&mut item);
            board.tracks.push(item.clone());
            changes.push(BoardChange::Add { item, group: None });
        };
        for (points, trace) in route.iter().zip(link.traces) {
            for p in points.windows(2) {
                add(BoardTrack::Track(Track {
                    start: p[0],
                    end: p[1],
                    mid: None,
                    layer: trace.layer,
                    width: trace.width,
                    net: link.net,
                    locked: false,
                    has_solder_mask: false,
                    local_solder_mask_margin: None,
                    uuid: Kiid::NIL,
                }));
            }
        }
        if link.changes_layer() {
            add(lay::through(route[1][0], link.net, via));
        }
        proposed.insert(net, link.index);
        laid.push(lay::Laid { net, path: usize::MAX, changes });
    }
    if laid.is_empty() {
        return;
    }
    let Some(base) = judge.pour(&[]) else { return };
    let before = Joins::new(&base);
    let openings = before.unconnected_nets().count();
    while !laid.is_empty() && !mesh.job.cancelled() {
        let mut verdict = judge.placed(mesh, &laid);
        if verdict.faults() == 0 {
            let Some(poured) = judge.pour(&laid) else { return };
            let after = Joins::new(&poured);
            let cut = cuts(&poured, &before, &after, &laid);
            let remaining = failures(request, &poured);
            let len = laid.len();
            laid.retain(|l| {
                let c = &request.plan.connections[proposed[&l.net]];
                !cut.contains(&l.net)
                    && !before.joined(c.source, c.target)
                    && after.joined(c.source, c.target)
                    && !l.changes.iter().filter_map(written).any(|item| remaining.contains(&item.uuid()))
            });
            if laid.len() != len {
                continue;
            }
            if before.lost_pad(&after).is_some() || after.unconnected_nets().count() + laid.len() > openings {
                return;
            }
            verdict = judge.poured(mesh, &laid, &poured);
            if verdict.faults() == 0 {
                match judge.checked(&laid, &[], fixed, &poured, mesh) {
                    Ok(mut checked) => {
                        checked.pairs = pairs;
                        desk.offer(checked, checkpoints);
                        return;
                    }
                    Err(rejected) => verdict = rejected,
                }
            }
        }
        let len = laid.len();
        laid.retain(|l| l.path != usize::MAX || !verdict.bad.contains(&(l.net, l.path)));
        if laid.len() == len {
            return;
        }
    }
}
