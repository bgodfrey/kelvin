use super::{B_CU, BTreeSet, Board, BoardTrack, Checked, CopperIds, Desk, Draft, F_CU, ItemRef, Joins, Laid, MAX_LINK, Mesh, PadAttrib, V2, fine, segment};
use super::super::Checkpoints;
use std::collections::BTreeMap;

impl Desk<'_> {
    pub(in crate::core::pcb_route_mesh) fn supply_pads(&self, mesh: &Mesh<'_>, laid: &[Laid], board: &Board, checked: &Checked, checkpoints: &mut Checkpoints) {
        if checked.board_open > super::EAGER_SURFACE && let Some((better, ..)) = self.surface(mesh, laid, board, checked) {
            self.offer(better, checkpoints);
        }
    }

    pub(super) fn surface(&self, mesh: &Mesh<'_>, laid: &[Laid], board: &Board, checked: &Checked) -> Option<(Checked, Joins, Vec<Laid>)> {
        let plan = self.request.plan;
        if !plan.full_check || self.request.job.cancelled() {
            return None;
        }
        let done: BTreeSet<_> = checked.log.iter().flat_map(|entry| entry.of.iter().copied()).collect();
        let mut links = BTreeMap::<_, BTreeSet<V2>>::new();
        let mut before = None;
        for (index, c) in plan.connections.iter().enumerate() {
            if done.contains(&index) || !plan.plane_nets.contains(&c.net) || plan.windows.contains_key(&c.net) {
                continue;
            }
            let joins = before.get_or_insert_with(|| Joins::new(board));
            for item in [c.source, c.target] {
                let ItemRef::Pad { footprint, pad } = item else { continue };
                let pad = &board.footprints[footprint as usize].pads[pad as usize];
                if pad.attribute != PadAttrib::Smd || joins.fills(c.net).any(|(group, ..)| Some(group) == joins.group_of(item)) {
                    continue;
                }
                if let Some(layer) = [F_CU, B_CU].into_iter().find(|&layer| pad.is_on_layer(layer) && plan.allows(c.net, layer)) {
                    links.entry((c.net, layer)).or_default().insert(pad.pos);
                }
            }
        }
        let before = before?;
        let mut trial = Draft { mesh, board: self.judge.with_copper(laid), laid: laid.to_vec(), ids: CopperIds::new(board, []) };
        let mut changed = false;
        for ((net, layer), mut pads) in links {
            let Some([width, _]) = trial.widths(net, layer) else { continue };
            let groups: BTreeSet<_> = before.fills(net).map(|(group, ..)| group).collect();
            let mut tied: Vec<_> = board
                .tracks
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    let BoardTrack::Via(via) = item else { return None };
                    if via.net != net || ![via.layer_pair().0, via.layer_pair().1].contains(&layer) {
                        return None;
                    }
                    groups.contains(&before.group_of(ItemRef::Track(index as u32))?).then_some(via.pos)
                })
                .collect();
            let mut budget = 12;
            if checked.board_open > super::EAGER_SURFACE {
                budget = (pads.len() * 4).clamp(12, 160);
                for (footprint, part) in board.footprints.iter().enumerate() {
                    for (index, pad) in part.pads.iter().enumerate() {
                        let item = ItemRef::Pad { footprint: footprint as u32, pad: index as u32 };
                        if pad.net == net && pad.attribute == PadAttrib::Smd && pad.is_on_layer(layer) && before.group_of(item).is_some_and(|group| groups.contains(&group)) {
                            tied.push(pad.pos);
                        }
                    }
                }
            }
            let mut tool = self.request.inputs.build(&trial.board).ok()?;
            tool.use_command_settings();
            let mut blocked = BTreeSet::new();
            while !pads.is_empty() && budget > 0 && !self.request.job.cancelled() {
                let Some((_, start, end)) = pads
                    .iter()
                    .flat_map(|&end| tied.iter().map(move |&start| ((end - start).euclidean_norm(), start, end)))
                    .filter(|&(length, start, end)| i64::from(length) <= MAX_LINK && !blocked.contains(&(start, end)))
                    .min()
                else {
                    break;
                };
                budget -= 1;
                if trial.wire(self, &mut tool, &segment(net, layer, width, start, end), fine::MARGIN).is_some() {
                    pads.remove(&end);
                    tied.push(end);
                    changed = true;
                } else {
                    blocked.insert((start, end));
                }
            }
            if plan.connections.len() > super::super::DENSE && !pads.is_empty() {
                changed |= trial.supply(self, &before, net, layer, &pads);
            }
        }
        if !changed {
            return None;
        }
        let (result, next) = trial.review(self, checked, &before, None)?;
        let joined = result.checked;
        Some((joined, next, result.laid))
    }
}
