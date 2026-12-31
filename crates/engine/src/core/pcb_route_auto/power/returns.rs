mod contact;
mod necks;
mod strip;

pub(in crate::core::pcb_route_auto) use necks::fill_necks;

use std::cell::RefCell;

use super::*;
use super::super::{CommandError, Connection, Layers, Worlds, layers_of, planes};
use crate::pcb::board_connected_item::Item;

struct Check<'a> {
    plan: &'a Plan,
    base: &'a Board,
    inputs: &'a RouterInputs,
    rules: &'a RefCell<Spec>,
    fills: &'a mut BaseFills,
    job: &'a Job,
    relaxed: &'a BTreeMap<Kiid, Value>,
}

impl Check<'_> {
    fn valid(&mut self, trial: &mut Vec<Entry>) -> bool {
        if self.job.cancelled() || !is_clean(self.plan, self.base, self.inputs, trial, self.fills, self.job) {
            return false;
        }
        let read = settle(self.plan, self.base, self.inputs, trial, &mut BTreeMap::new(), self.job);
        read.unjoined == 0 && read.dangling_removed == 0 && !self.job.cancelled()
    }

    fn eligible(&self, net: i32) -> bool {
        self.plan.net_intent(net).is_some_and(|i| !i.skip && !i.protect && matches!(i.role, NetRole::Power | NetRole::Ground))
            && self.rules.borrow().net(net).is_some_and(|n| n.skew.is_none() && n.length.is_empty())
    }

    fn widen(&mut self, log: &mut Vec<Entry>) -> Result<bool, CommandError> {
        let removed: BTreeSet<_> = log.iter().flat_map(|e| &e.changes).filter_map(replaced).collect();
        let mut trial = log.clone();
        let mut tool = None;
        let mut touched = BTreeMap::new();
        let mut area = Box2I::default();
        for entry in &mut trial {
            if self.job.cancelled() { return Ok(false); }
            if entry.changes.iter().filter_map(written).any(|item| self.relaxed.contains_key(&item.uuid())) {
                continue;
            }
            let net = match entry.of.as_slice() {
                [index] => self.plan.connections[*index].net,
                [] => match entry.changes.iter().find_map(written) {
                    Some(item) => item.net(),
                    None => continue,
                },
                _ => continue,
            };
            if !self.eligible(net) { continue; }
            let intent = self.plan.net_intent(net).unwrap();
            for change in &mut entry.changes {
                let BoardChange::Add { item, group: None } = change else { continue };
                if self.plan.protect.kept(self.base, item) { continue; }
                let BoardTrack::Track(t) = item else { continue };
                if t.net != net || t.mid.is_some() || removed.contains(&t.uuid) { continue; }
                let sizes = self.rules.borrow_mut().sizes(net, t.layer, t.start);
                let target = intent.preferred(t.layer, sizes.width);
                if sizes.explicit_width || t.width >= target || t.width < sizes.width { continue; }
                if self.base.footprints.iter().any(|fp| fp.pads.iter().any(|pad| {
                    if pad.net != net || !pad.is_on_layer(t.layer) || (pad.pos != t.start && pad.pos != t.end) { return false; }
                    let size = pad.size(t.layer);
                    size.x.min(size.y) < target && t.width >= size.x.min(size.y)
                })) { continue; }
                if tool.is_none() {
                    tool = Some(self.inputs.build(&board_with(self.base, log))?);
                }
                if tool.as_mut().unwrap().segment_free(t.start, t.end, t.layer, net_handle(net), target) {
                    touched.insert(t.uuid, (net, t.width));
                    t.width = target;
                    area.merge_point(t.start);
                    area.merge_point(t.end);
                }
            }
        }
        self.keep_widths(log, trial, touched, area)
    }

    fn keep_widths(&mut self, log: &mut Vec<Entry>, mut trial: Vec<Entry>, mut touched: BTreeMap<Kiid, (i32, i32)>, area: Box2I) -> Result<bool, CommandError> {
        if touched.is_empty() || self.job.cancelled() { return Ok(false); }
        let mut board = board_with(self.base, &trial);
        for zone in &mut board.zones {
            if !zone.is_rule_area { zone.un_fill(); }
        }
        let Ok((board, _)) = planes::prepare(&board, self.inputs, self.job) else { return Ok(false) };
        let codes: Vec<_> = PLACEMENT.into_iter().chain(SIZES).collect();
        let Ok(issues) = Window::new(&board, self.inputs).check_edit(area, &codes, self.job) else { return Ok(false) };
        let blocked: BTreeSet<_> = issues.iter().flat_map(|v| &v.items).copied().collect();
        for change in trial.iter_mut().flat_map(|e| &mut e.changes) {
            if let BoardChange::Add { item: BoardTrack::Track(t), .. } = change
                && blocked.contains(&t.uuid) && let Some((_, width)) = touched.remove(&t.uuid)
            {
                t.width = width;
            }
        }
        if touched.is_empty() { return Ok(false); }
        if self.valid(&mut trial.clone()) {
            *log = trial;
            return Ok(true);
        }
        let nets: BTreeSet<_> = touched.values().map(|&(net, _)| net).collect();
        if nets.len() < 2 { return Ok(false); }
        let mut kept = false;
        for net in nets {
            if self.job.cancelled() { break; }
            let mut single = log.clone();
            for (entry, proposed) in single.iter_mut().zip(&trial) {
                for (change, replacement) in entry.changes.iter_mut().zip(&proposed.changes) {
                    if written(replacement).is_some_and(|t| t.net() == net && touched.contains_key(&t.uuid())) {
                        *change = replacement.clone();
                    }
                }
            }
            if self.valid(&mut single) {
                *log = single;
                kept = true;
            }
        }
        Ok(kept)
    }

    fn try_drop(&mut self, log: &mut Vec<Entry>, source: ItemRef, index: Option<usize>) -> Result<bool, CommandError> {
        let Item::Pad(pad) = self.base.item(source) else { return Ok(false) };
        let net = pad.net;
        if !self.plan.plane_nets.contains(&net) || !self.eligible(net) || self.plan.net_intent(net).unwrap().vias() > 1 {
            return Ok(false);
        }
        let from = pad.pos;
        let sides = layers_of(self.base, source);
        if sides.len() != 1 || !self.plan.allows(net, sides[0]) { return Ok(false); }
        for (z, zone) in self.base.zones.iter().enumerate() {
            if self.job.cancelled() { break; }
            let target = ItemRef::Zone(z as u32);
            if zone.net != net || zone.is_rule_area || planes::drop_ends(self.base, source, target).is_none() { continue; }
            let board = board_with(self.base, log);
            if board.tracks.iter().any(|t| matches!(t, BoardTrack::Via(v) if v.net == net && apart(v.pos,from) <= 1_500_000.0)) {
                break;
            }
            let sizes = self.rules.borrow_mut().sizes(net, sides[0], from);
            let intent = self.plan.net_intent(net).unwrap();
            let wide = intent.preferred(sides[0], sizes.width);
            let optional = !sizes.explicit_width && wide > intent.width(sizes.width);
            for preferred in optional.then_some(Some(wide)).into_iter().chain([None]) {
                if self.job.cancelled() { return Ok(false); }
                let mut tool = self.inputs.build(&board)?;
                tool.use_command_settings();
                let mut worlds = Worlds::new(tool, self.inputs, board.clone(), self.job);
                worlds.rules = Some(self.rules);
                let connection = Connection { net, source, target, from, to: from, length: 0 };
                let layers = Layers { source: sides.clone(), target: zone.layers.cu_stack(), middle: Vec::new(), planes: Vec::new(), vias: true, bias: None, avoid_pour: None };
                let Ok(changes) = planes::drop_to_plane(&mut worlds, &board, &connection, &layers, self.plan, preferred) else { continue };
                if changes.iter().filter_map(written).any(|item| self.plan.protect.kept(&board, item)) { continue; }
                let mut trial = log.clone();
                trial.push(Entry { of: index.into_iter().collect(), changes, narrowed: None });
                if self.valid(&mut trial) {
                    *log = trial;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

pub(in crate::core::pcb_route_auto) fn complete(
    plan: &Plan, base: &Board, inputs: &RouterInputs, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>,
    relaxed: &BTreeMap<Kiid, Value>, rules: &RefCell<Spec>, fills: &mut BaseFills, job: &Job,
) -> Result<bool, CommandError> {
    let Some(intent) = &plan.intent else { return Ok(false) };
    if plan.repair.is_some() || !plan.full_check || job.cancelled() { return Ok(false); }
    let mut check = Check { plan, base, inputs, rules, fills, job, relaxed };
    if !plan.vias || plan.plane_nets.is_empty() { return check.widen(log); }
    let mut changed = false;
    for index in failed.keys().copied().collect::<Vec<_>>() {
        if job.cancelled() { break; }
        let c = plan.connections[index];
        if !intent.decoupling.iter().any(|p| p.rail == c.net) || planes::is_drop(&c) { continue; }
        if check.try_drop(log, c.source, Some(index))? || check.try_drop(log, c.target, Some(index))? {
            failed.remove(&index);
            changed = true;
        }
    }
    for pair in &intent.decoupling {
        if job.cancelled() { break; }
        let (fp, pin) = pair.cap_pad;
        let cap = ItemRef::Pad { footprint: fp as u32, pad: pin as u32 };
        if !log.iter().flat_map(|e| &e.of).any(|&i| {
            let c = plan.connections[i];
            c.source == cap || c.target == cap
        }) { continue; }
        if let Some(pin) = base.footprints[fp].pads.iter().position(|p| p.net == pair.ground) {
            changed |= check.try_drop(log, ItemRef::Pad { footprint: fp as u32, pad: pin as u32 }, None)?;
        }
    }
    changed |= check.widen(log)?;
    if plan.whole && !failed.is_empty() && !job.cancelled() {
        changed |= check.contacts(log, failed)?;
    }
    Ok(changed)
}
