use super::*;
use crate::core::pcb_route_check::Joins;
use crate::core::pcb_route_mesh::openings::bare_openings;
use crate::geom::shape::ErrorLoc;
use crate::geom::seg::Seg;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, B_MASK, F_MASK};
use crate::pcb::text_polygons::transform_text_to_poly_set;

impl Check<'_> {
    pub(super) fn contacts(&mut self, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>) -> Result<bool, CommandError> {
        let pending: Vec<_> = failed.keys().copied().filter(|&index| {
            let c = self.plan.connections[index];
            self.eligible(c.net) && !self.plan.windows.contains_key(&c.net)
                && matches!((c.source, c.target), (ItemRef::Pad { .. }, ItemRef::Pad { .. }))
                && self.base.zones.iter().any(|z| z.net == c.net && !z.is_rule_area && !z.is_teardrop_area())
        }).collect();
        if pending.is_empty() { return Ok(false); }
        let mut board = board_with(self.base, log);
        if planes::refill(&mut board, self.inputs, self.job, true).is_err() { return Ok(false); }
        let mut joins = Joins::new(&board);
        let mut changed = false;
        for index in pending {
            if self.job.cancelled() { break; }
            let c = self.plan.connections[index];
            if joins.joined(c.source, c.target) { continue; }
            if let Some((trial, after, next)) = self.contact(log, &board, &joins, index)? {
                *log = trial;
                board = after;
                joins = next;
                failed.remove(&index);
                changed = true;
            }
        }
        Ok(changed)
    }

    fn contact(&mut self, log: &[Entry], board: &Board, joins: &Joins, index: usize) -> Result<Option<(Vec<Entry>, Board, Joins)>, CommandError> {
        let c = self.plan.connections[index];
        let net = c.net;
        let intent = self.plan.net_intent(net).unwrap();
        if intent.vias() > 1 { return Ok(None); }
        if let Some(trial) = self.crossing(log, board, index)
            && let Some(result) = self.improves(trial, joins, c)
        {
            return Ok(Some(result));
        }
        for source in [c.source, c.target] {
            let Some(group) = joins.pads().find(|pads| pads.contains(&source)) else { continue };
            if group.len() > 4 { continue; }
            let Item::Pad(pad) = board.item(source) else { continue };
            let [layer] = layers_of(board, source)[..] else { continue };
            if !self.plan.allows(net, layer) { continue; }
            let fills: Vec<_> = board.zones.iter().filter(|z| z.net == net && !z.is_rule_area && !z.is_teardrop_area())
                .flat_map(|z| z.fills.keys().filter(|&&side| side != layer).map(|&side| z.fill_poly_set(side))).collect();
            if fills.is_empty() { continue; }
            let from = pad.pos;
            let sizes = self.rules.borrow_mut().sizes(net, layer, from);
            let (diameter, drill) = (sizes.via_diameter, sizes.via_drill);
            let mut tool = self.inputs.build(&self.plan.world_board(board))?;
            tool.use_command_settings();
            let ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
            let openings = [(F_MASK, F_CU), (B_MASK, B_CU)].map(|(mask, copper)| {
                let mut open = bare_openings(board, mask, copper, diameter / 2);
                for drawing in &board.drawings {
                    if let Drawing::Text(text) = drawing && text.layer == mask {
                        transform_text_to_poly_set(board, None, text, &mut open, diameter / 2, board.design.max_error, ErrorLoc::Outside);
                    }
                }
                open
            });
            let step = (sizes.width / 2).max(25_000);
            let clear = |at: V2, tool: &mut RouterTool| {
                ban.clear(at)
                    && fills.iter().any(|fill| fill.contains(at, -1, 0, false))
                    && !openings.iter().any(|open| open.contains(at, -1, 0, false))
                    && self.rules.borrow_mut().allows_via(net, at)
                    && tool.via_free(at, net_handle(net), diameter, drill)
            };
            let mut sites = Vec::new();
            for distance in (step..=1_500_000).step_by(step as usize) {
                for (x,y) in [(-1,0),(1,0),(0,-1),(0,1),(-1,-1),(1,-1),(-1,1),(1,1)] {
                    let Some(px) = from.x.checked_add(x * distance) else { continue };
                    let Some(py) = from.y.checked_add(y * distance) else { continue };
                    let at = V2::new(px, py);
                    if apart(from, at) <= 1_500_000.0 && clear(at, &mut tool) {
                        sites.push((from, at));
                    }
                }
            }
            sites.sort_by_key(|&(_, at)| apart(from, at) as i64);
            if sites.is_empty() && group.len() > 1 {
                let reach = 2_500_000 / step;
                for dx in -reach..=reach {
                    if self.job.cancelled() { return Ok(None); }
                    for dy in -reach..=reach {
                        if dx * dx + dy * dy > reach * reach { continue; }
                        let Some(x) = from.x.checked_add(dx * step) else { continue };
                        let Some(y) = from.y.checked_add(dy * step) else { continue };
                        let at = V2::new(x, y);
                        if !clear(at, &mut tool) { continue; }
                        let run = dx.abs().min(dy.abs()) * step;
                        let bend = from + V2::new(dx.signum() * run, dy.signum() * run);
                        if bend != from && bend != at { sites.push((bend, at)); }
                    }
                }
                sites.sort_by_key(|&(bend, at)| (apart(from, bend) + apart(bend, at)) as i64);
            }
            let width = intent.width(sizes.width);
            let wide = intent.preferred(layer, sizes.width);
            for width in (!sizes.explicit_width && wide > width).then_some(wide).into_iter().chain([width]) {
                let feasible = sites.iter().copied().filter(|&(bend, at)| {
                    (bend == from || tool.segment_free(from, bend, layer, net_handle(net), width))
                        && tool.segment_free(bend, at, layer, net_handle(net), width)
                });
                for (bend, at) in feasible.take(3) {
                    let stub = Track { start: bend, end: at, mid: None, width, layer, net, locked: false, has_solder_mask: false, local_solder_mask_margin: None, uuid: Kiid::NIL };
                    let mut via = Via { pos: at, net, ..Via::new() };
                    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
                    via.padstack.drill.start = F_CU;
                    via.padstack.drill.end = B_CU;
                    via.padstack.drill.size = V2::new(drill, drill);
                    let mut ids = CopperIds::new(board, &[]);
                    let mut changes = Vec::new();
                    if bend != from {
                        changes.push(add(&mut ids, BoardTrack::Track(Track { start: from, end: bend, ..stub.clone() })));
                    }
                    changes.push(add(&mut ids, BoardTrack::Track(stub)));
                    changes.push(add(&mut ids, BoardTrack::Via(via)));
                    if changes.iter().filter_map(written).any(|item| self.plan.protect.kept(board, item)) { continue; }
                    let mut trial = log.to_vec();
                    trial.push(Entry { of: vec![index], changes, narrowed: None });
                    if let Some(result) = self.improves(trial.clone(), joins, c) { return Ok(Some(result)); }
                    if bend != from && !self.job.cancelled()
                        && self.open_strip(&mut trial, board, layer, bend, at, diameter, &mut ids)
                        && let Some(result) = self.improves(trial, joins, c)
                    {
                        return Ok(Some(result));
                    }
                    if self.job.cancelled() { return Ok(None); }
                }
            }
        }
        Ok(None)
    }

    fn improves(&mut self, mut trial: Vec<Entry>, before: &Joins, c: Connection) -> Option<(Vec<Entry>, Board, Joins)> {
        if !self.valid(&mut trial) { return None; }
        let mut after = board_with(self.base, &trial);
        planes::refill(&mut after, self.inputs, self.job, true).ok()?;
        let next = Joins::new(&after);
        if !next.joined(c.source, c.target) || before.lost_pad(&next).is_some() { return None; }
        let window = Window::new(&after, self.inputs);
        let area = Box2I::by_corners(c.from, c.to).inflated_by(2_500_000);
        let codes = [crate::pcb::drc::code::DrcCode::ConnectionWidth];
        if !window.check_edit(area, &codes, self.job).ok()?.is_empty() { return None; }
        Some((trial, after, next))
    }

    fn crossing(&self, log: &[Entry], board: &Board, index: usize) -> Option<Vec<Entry>> {
        let c = self.plan.connections[index];
        let [layer] = layers_of(board, c.source)[..] else { return None };
        if !self.plan.allows(c.net, layer) || layers_of(board, c.target) != [layer] { return None; }
        let Item::Pad(target) = board.item(c.target) else { return None };
        let start = c.from;
        let delta = c.to - start;
        let run = delta.x.abs().min(delta.y.abs());
        let end = start + V2::new(delta.x.signum() * run, delta.y.signum() * run);
        if run == 0 || !target.hit_test(end, 0, board.design.max_error) { return None; }
        let path = Seg::new(start, end);
        let mut crossings = log.iter().enumerate().flat_map(|(slot, entry)| {
            entry.changes.iter().enumerate().filter_map(move |(part, change)| {
                let BoardChange::Add { item: item @ BoardTrack::Track(t), group: None } = change else { return None };
                (t.layer == layer && t.net != c.net && t.mid.is_none() && path.intersects(&Seg::new(t.start, t.end))).then_some((slot, part, item))
            })
        });
        let (slot, part, item) = crossings.next()?;
        if crossings.next().is_some() || self.plan.protect.kept(board, item) || !self.eligible(item.net())
            || self.plan.windows.contains_key(&item.net()) || self.plan.net_intent(item.net())?.role != NetRole::Ground
            || log.iter().flat_map(|e| &e.changes).filter_map(replaced).any(|id| id == item.uuid())
        {
            return None;
        }
        let net = c.net;
        let sizes = self.rules.borrow_mut().sizes(net, layer, start);
        let width = self.plan.net_intent(net)?.width(sizes.width);
        let track = BoardTrack::Track(Track { start, end, mid: None, width, layer, net, locked: false, has_solder_mask: false, local_solder_mask_margin: None, uuid: Kiid::NIL });
        if self.plan.protect.kept(board, &track) { return None; }
        let mut trial = log.to_vec();
        trial[slot].changes.remove(part);
        let mut ids = CopperIds::new(board, &[]);
        trial.push(Entry { of: vec![index], changes: vec![add(&mut ids, track)], narrowed: None });
        Some(trial)
    }
}
