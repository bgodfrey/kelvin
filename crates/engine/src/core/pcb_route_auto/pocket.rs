mod chain;
mod inner;

use super::stitch::Pass;
use super::{BaseFills, CommandError, Entry, Job, PAD_ERROR, Plan, RouterInputs, Spec, layers_of, planes};
use crate::core::pcb_route_check::Joins;
use crate::core::pcb_route_limits::{CopperIds, ViaBan, apart, replaced, written};
use crate::core::pcb_route_spec::Sizes;
use crate::core::pcb_route_verify::board_with;
use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::{BoardChange, net_handle};
use crate::router::router_tool::RouterTool;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::collections::{BTreeMap, BTreeSet};

fn path(tool: &mut RouterTool, job: &Job, track: &Track, keep: Option<(V2, i32)>) -> Option<Vec<V2>> {
    search(tool, job, track, keep, (track.width / 2).max(25_000))
}

fn search(tool: &mut RouterTool, job: &Job, track: &Track, keep: Option<(V2, i32)>, step: i32) -> Option<Vec<V2>> {
    let mut clear =
        |a, b| keep.is_none_or(|(p, r)| Seg::new(a, b).distance(p) >= r) && tool.segment_free(a, b, track.layer, net_handle(track.net), track.width);
    let (start, end) = (track.start, track.end);
    let mut queue = BinaryHeap::from([Reverse((0i64, 0i64, start))]);
    let mut seen = BTreeMap::from([(start, (0i64, start))]);
    while let Some(Reverse((_, cost, at))) = queue.pop() {
        if job.cancelled() || seen.len() > 4500 {
            return None;
        }
        if seen[&at].0 != cost {
            continue;
        }
        if at == end || clear(at, end) {
            let mut points = vec![end];
            let mut p = at;
            while p != start {
                let prev = seen[&p].1;
                if p != end && !clear(prev, *points.last().unwrap()) {
                    points.push(p);
                }
                p = prev;
            }
            points.push(start);
            points.reverse();
            return Some(points);
        }
        for x in -1i32..=1 {
            for y in -1i32..=1 {
                let next = at + V2::new(x, y) * step;
                let distance = cost + apart(at, next) as i64;
                if seen.get(&next).is_some_and(|s| s.0 <= distance) || !clear(at, next) {
                    continue;
                }
                seen.insert(next, (distance, at));
                queue.push(Reverse((distance + apart(next, end) as i64, distance, next)));
            }
        }
    }
    None
}

fn add(ids: &mut CopperIds, changes: &mut Vec<BoardChange>, mut item: BoardTrack) {
    ids.assign(&mut item);
    changes.push(BoardChange::Add { item, group: None });
}

fn trace(ids: &mut CopperIds, changes: &mut Vec<BoardChange>, track: &Track, points: &[V2]) {
    for p in points.windows(2) {
        add(
            ids,
            changes,
            BoardTrack::Track(Track {
                start: p[0],
                end: p[1],
                ..track.clone()
            }),
        );
    }
}

fn through(net: i32, pos: V2, sizes: &Sizes) -> BoardTrack {
    let mut via = Via { pos, net, ..Via::new() };
    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(sizes.via_diameter, sizes.via_diameter);
    via.padstack.drill.start = F_CU;
    via.padstack.drill.end = B_CU;
    via.padstack.drill.size = V2::new(sizes.via_drill, sizes.via_drill);
    BoardTrack::Via(via)
}

impl Pass<'_> {
    fn eligible_run(&self, net: i32) -> bool {
        !self.plan.windows.contains_key(&net)
            && self.plan.net_intent(net).is_some_and(|i| !i.skip && !i.protect)
            && self
                .rules
                .borrow()
                .net(net)
                .is_some_and(|n| n.partner.is_none() && n.skew.is_none() && n.length.is_empty())
    }

    fn displace(&self, trial: &mut [Entry], board: &Board, site: V2, sizes: &Sizes, ids: &mut CopperIds) -> Result<bool, CommandError> {
        let clearance = (sizes.via_diameter / 2 + sizes.clearance)
            .max(sizes.via_drill / 2 + crate::pcb::design_settings::BoardDesignSettings::load(self.inputs.project_file(), board).hole_clearance);
        let mut tracks = Vec::new();
        let replaced: BTreeSet<_> = trial.iter().flat_map(|e| &e.changes).filter_map(replaced).collect();
        for (slot, e) in trial.iter().enumerate() {
            for change in &e.changes {
                let BoardChange::Add {
                    item: item @ BoardTrack::Track(t),
                    group: None,
                } = change
                else {
                    continue;
                };
                if t.mid.is_none()
                    && !t.has_solder_mask
                    && !replaced.contains(&t.uuid)
                    && !self.plan.protect.kept(board, item)
                    && Seg::new(t.start, t.end).distance(site) < sizes.via_diameter * 3
                    && self.eligible_run(t.net)
                {
                    tracks.push((slot, t.clone()));
                }
            }
        }
        let mut cut = BTreeSet::new();
        let mut runs = Vec::new();
        for (slot, t) in &tracks {
            if cut.contains(&t.uuid) || Seg::new(t.start, t.end).distance(site) >= clearance + t.width / 2 {
                continue;
            }
            let mut run = t.clone();
            cut.insert(t.uuid);
            for end in [&mut run.start, &mut run.end] {
                while apart(*end, site) < f64::from(sizes.via_diameter * 2) {
                    let mut next = tracks.iter().filter(|(s, u)| {
                        s == slot
                            && u.net == t.net
                            && u.layer == t.layer
                            && u.width == t.width
                            && !cut.contains(&u.uuid)
                            && (u.start == *end || u.end == *end)
                    });
                    let Some((_, u)) = next.next() else { break };
                    if next.next().is_some() {
                        break;
                    }
                    cut.insert(u.uuid);
                    *end = if *end == u.start { u.end } else { u.start };
                }
            }
            runs.push((*slot, run));
        }
        if runs.is_empty() || runs.len() > 6 {
            return Ok(false);
        }
        for e in &mut *trial {
            e.changes.retain(|c| written(c).is_none_or(|t| !cut.contains(&t.uuid())));
        }
        runs.sort_by_key(|(_, t)| Seg::new(t.start, t.end).distance(site));
        for (i, (slot, t)) in runs.iter().enumerate() {
            let mut tool = self.inputs.build(&board_with(self.base, trial))?;
            tool.use_command_settings();
            let extra = runs[i + 1..]
                .iter()
                .filter(|(_, u)| u.layer == t.layer && u.net != t.net)
                .map(|(_, u)| u.width + sizes.clearance)
                .sum::<i32>();
            let radius = clearance + t.width / 2 + extra + PAD_ERROR;
            let Some(points) = path(&mut tool, self.job, t, Some((site, radius))) else {
                return Ok(false);
            };
            let changes = &mut trial[*slot].changes;
            let start = changes.len();
            trace(ids, changes, t, &points);
            if changes[start..]
                .iter()
                .filter_map(written)
                .any(|item| self.plan.protect.kept(board, item))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn pocket(&mut self, log: &[Entry], board: &Board, index: usize, ends: [ItemRef; 2], chain: Option<&BTreeMap<usize, String>>) -> Result<Option<Vec<Entry>>, CommandError> {
        let c = self.plan.connections[index];
        let net = c.net;
        let [Item::Pad(a), Item::Pad(b)] = ends.map(|e| board.item(e)) else {
            return Ok(None);
        };
        let [la] = layers_of(board, ends[0])[..] else { return Ok(None) };
        let [lb] = layers_of(board, ends[1])[..] else { return Ok(None) };
        if !self.plan.layers_for[index].middle.iter().any(|&l| l != la && l != lb) || !self.plan.allows(net, la) || !self.plan.allows(net, lb) {
            return Ok(None);
        }
        let sizes = self.rules.borrow_mut().sizes(net, la, a.pos);
        let (diameter, drill) = (sizes.via_diameter, sizes.via_drill);
        if diameter <= 0 || drill <= 0 || diameter > i32::MAX / 4 {
            return Ok(None);
        }
        let width = self.plan.net_intent(net).unwrap().width(sizes.width);
        let stub = |start, end, layer| Track {
            start,
            end,
            layer,
            width,
            net,
            mid: None,
            locked: false,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            uuid: Kiid::NIL,
        };
        if let Some(pending) = chain {
            return if la == lb && diameter <= i32::MAX / 16 {
                self.chain(log, board, index, &stub(a.pos, b.pos, la), &sizes, pending)
            } else {
                Ok(None)
            };
        }
        let mut tool = self.inputs.build(board)?;
        tool.use_command_settings();
        let mut ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
        ban.approach(&BTreeSet::from([net]), drill);
        let mut other = Vec::new();
        let step = (width / 2).max(25_000);
        let span = (diameter.saturating_mul(4) / step).min(48);
        for x in -span..=span {
            if self.job.cancelled() {
                return Ok(None);
            }
            for y in -span..=span {
                let q = b.pos + V2::new(x, y) * step;
                if ban.clear(q) && tool.via_free(q, net_handle(net), diameter, drill) && self.rules.borrow_mut().permits_via(net, q, diameter, drill)
                {
                    other.push(q);
                }
            }
        }
        other.sort_by_key(|q| apart(*q, b.pos) as i64);
        let Some((q, lead)) = other
            .into_iter()
            .take(8)
            .find_map(|q| path(&mut tool, self.job, &stub(b.pos, q, lb), None).map(|p| (q, p)))
        else {
            return Ok(None);
        };
        let mut fixed = board.clone();
        let added: BTreeSet<_> = log
            .iter()
            .flat_map(|e| &e.changes)
            .filter_map(|change| match change {
                BoardChange::Add {
                    item: BoardTrack::Track(t),
                    group: None,
                } => Some(t.uuid),
                _ => None,
            })
            .collect();
        fixed.tracks.retain(|t| !added.contains(&t.uuid()));
        let mut bare = self.inputs.build(&fixed)?;
        bare.use_command_settings();
        let bounds = crate::pcb::item_bbox::pad_bbox(a, board.design.max_error);
        let mut sites = Vec::new();
        for axis in [V2::new(1, 0), V2::new(0, 1)] {
            let (depth, span) = if axis.x == 1 {
                (bounds.width(), bounds.height())
            } else {
                (bounds.height(), bounds.width())
            };
            let radius = depth as i32 / 2 + drill / 2;
            for sign in [-1, 1] {
                for i in -((span as i32 / 2).min(diameter) / PAD_ERROR)..=((span as i32 / 2).min(diameter) / PAD_ERROR) {
                    if self.job.cancelled() {
                        return Ok(None);
                    }
                    for j in 0..=3 {
                        let p = a.pos + axis * (sign * (radius + j * PAD_ERROR)) + axis.perpendicular() * (i * PAD_ERROR);
                        if ban.clear(p)
                            && bare.via_free(p, net_handle(net), diameter, drill)
                            && bare.segment_free(a.pos, p, la, net_handle(net), width)
                            && !tool.via_free(p, net_handle(net), diameter, drill)
                            && self.rules.borrow_mut().permits_via(net, p, diameter, drill)
                        {
                            sites.push(p);
                        }
                    }
                }
            }
        }
        sites.sort_by_key(|p| apart(*p, a.pos) as i64);
        for p in sites.into_iter().take(3) {
            if self.job.cancelled() {
                break;
            }
            let mut ids = CopperIds::new(board, &[]);
            let mut trial = log.to_vec();
            if !self.displace(&mut trial, board, p, &sizes, &mut ids)? {
                continue;
            }
            let mut tool = self.inputs.build(&board_with(self.base, &trial))?;
            tool.use_command_settings();
            if !tool.via_free(p, net_handle(net), diameter, drill) || !tool.segment_free(a.pos, p, la, net_handle(net), width) {
                continue;
            }
            let mut changes = Vec::new();
            for pos in [p, q] {
                add(&mut ids, &mut changes, through(net, pos, &sizes));
            }
            add(&mut ids, &mut changes, BoardTrack::Track(stub(a.pos, p, la)));
            trace(&mut ids, &mut changes, &stub(b.pos, q, lb), &lead);
            for &layer in &self.plan.layers_for[index].middle {
                if layer == la || layer == lb || !self.plan.allows(net, layer) {
                    continue;
                }
                let middle = stub(q, p, layer);
                let Some(points) = path(&mut tool, self.job, &middle, None) else {
                    continue;
                };
                let mut entry = Entry {
                    of: vec![index],
                    changes: changes.clone(),
                    narrowed: None,
                };
                trace(&mut ids, &mut entry.changes, &middle, &points);
                if entry.changes.iter().filter_map(written).any(|item| self.plan.protect.kept(board, item)) {
                    continue;
                }
                let mut candidate = trial.clone();
                candidate.push(entry);
                if let Some(ok) = self.settled(candidate)? {
                    let mut after = board_with(self.base, &ok);
                    if planes::refill(&mut after, self.inputs, self.job, true).is_err() {
                        continue;
                    }
                    let joins = Joins::new(&after);
                    if joins.joined(c.source, c.target) && Joins::new(board).lost_pad(&joins).is_none() {
                        return Ok(Some(ok));
                    }
                }
            }
        }
        Ok(None)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn recover(
    plan: &Plan,
    base: &Board,
    inputs: &RouterInputs,
    log: &mut Vec<Entry>,
    failed: &mut BTreeMap<usize, String>,
    rules: &RefCell<Spec>,
    fills: &mut BaseFills,
    job: &Job,
) -> Result<bool, CommandError> {
    if failed.is_empty()
        || plan.searched_layers().len() < 3
        || !plan.field
        || !plan.whole
        || !plan.vias
        || !plan.full_check
        || plan.repair.is_some()
        || log.is_empty()
        || job.cancelled()
    {
        return Ok(false);
    }
    let mut pass = Pass {
        plan,
        base,
        inputs,
        rules,
        fills,
        job,
    };
    let mut changed = false;
    let mut current = None;
    let pending = failed.keys().copied().collect::<Vec<_>>();
    for (chain, index) in [false, true].into_iter().flat_map(|chain| pending.iter().map(move |&index| (chain, index))) {
        if !failed.contains_key(&index) {
            continue;
        }
        if job.cancelled() {
            break;
        }
        let c = plan.connections[index];
        if !pass.eligible_run(c.net) || plan.plane_nets.contains(&c.net) || !plan.layers_for[index].vias {
            continue;
        }
        if !matches!((c.source, c.target), (ItemRef::Pad { .. }, ItemRef::Pad { .. })) {
            continue;
        }
        if current.is_none() {
            let mut board = board_with(base, log);
            if planes::refill(&mut board, inputs, job, true).is_err() {
                break;
            }
            current = Some((Joins::new(&board), board));
        }
        let (joins, board) = current.as_ref().unwrap();
        if joins.joined(c.source, c.target) {
            continue;
        }
        for ends in [[c.source, c.target], [c.target, c.source]] {
            if let Some(trial) = pass.pocket(log, board, index, ends, chain.then_some(&*failed))? {
                for entry in trial.iter().skip(log.len()) {
                    for i in &entry.of {
                        failed.remove(i);
                    }
                }
                *log = trial;
                failed.remove(&index);
                current = None;
                changed = true;
                break;
            }
        }
    }
    Ok(inner::recover(&mut pass, log, failed)? || changed)
}
