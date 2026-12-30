use super::super::{Inspection, lattice::Lattice};
use super::{
    B_CU, Board, BoardTrack, CopperIds, Desk, Draft, F_CU, ItemRef, Joins, Mesh, PadAttrib, PcbLayerId, RouterTool, V2, fine, nearby::reachable, segment,
};
use crate::geom::box2::Box2I;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const REACH: i32 = 4_000_000;

impl Draft<'_> {
    fn spurs(
        &mut self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        board: &Board,
        joins: &Joins,
        net: i32,
        proposals: &mut Vec<Vec<BoardTrack>>,
    ) -> Option<()> {
        const REACH: i32 = 1_000_000;
        let mut contacts = BTreeSet::new();
        for (index, item) in board.tracks.iter().enumerate().filter(|(_, t)| t.net() == net) {
            let Some(group) = joins.group_of(ItemRef::Track(index as u32)).filter(|&g| g != 0) else { continue };
            let points = match item {
                BoardTrack::Track(t) => [(t.layer, t.start), (t.layer, t.end)],
                BoardTrack::Via(v) => [(v.layer_pair().0, v.pos), (v.layer_pair().1, v.pos)],
            };
            for (layer, p) in points {
                if desk.request.plan.allows(net, layer) {
                    contacts.insert((layer, p.x, p.y, group));
                }
            }
        }
        let mut choices = BTreeMap::<_, BTreeSet<_>>::new();
        for &(layer, x, y, group) in &contacts {
            let a = V2::new(x, y);
            let last = (layer, x.saturating_add(REACH), i32::MAX, usize::MAX);
            for &(_, u, v, other) in contacts.range((layer, x, y, group)..=last) {
                if group == other || v.abs_diff(y) > REACH as u32 {
                    continue;
                }
                let b = V2::new(u, v);
                let distance = (a - b).euclidean_norm();
                if distance <= REACH {
                    let nearby = choices.entry((group.min(other), group.max(other))).or_default();
                    nearby.insert((distance, layer, a, b));
                    if nearby.len() > 12 {
                        nearby.pop_last();
                    }
                }
            }
        }
        for nearby in choices.into_values() {
            for (_, layer, a, b) in nearby {
                if desk.request.job.cancelled() {
                    return None;
                }
                let Some(width) = self.trace_width(desk, tool, net, layer, a, b) else { continue };
                let Some(items) = self.links(desk, tool, &segment(net, layer, width, a, b), 300_000) else { continue };
                self.attach(desk, items.clone(), tool)?;
                proposals.push(items);
                break;
            }
        }
        Some(())
    }

    fn tap(
        &self,
        desk: &Desk<'_>,
        tool: &mut RouterTool,
        joins: &Joins,
        net: i32,
        layer: PcbLayerId,
        start: V2,
        target: usize,
        contacts: &[V2],
    ) -> Option<Vec<BoardTrack>> {
        let width = self.trace_width(desk, tool, net, layer, start, start)?;
        let pitch = fine::PITCH;
        let area = Box2I::by_corners(start, start).inflated_by(REACH);
        let grid = Lattice::over(&area, pitch, start, vec![layer]);
        let steps = reachable(desk, tool, &grid, layer, start, net, width)?;
        let (x, y) = grid.nearest(start);
        let origin = grid.node(0, x, y);
        let fills: Vec<_> = joins.fills(net).filter(|&(group, l, _)| group == target && l != layer).map(|(_, _, fill)| fill).collect();
        let route = |tool: &mut RouterTool, ends: &[u32]| {
            let pts = fine::find(desk, tool, &grid, net, layer, width, &[(origin, 0)], ends)?;
            if pts.len() < 2 || pts[0] != start || pts.first() == pts.last() {
                return None;
            }
            let mut spec = desk.request.spec.borrow_mut();
            if !pts.iter().all(|&p| spec.permits_track(net, layer, p, width)) {
                return None;
            }
            let tracks: Vec<_> = pts.windows(2).map(|p| BoardTrack::Track(segment(net, layer, width, p[0], p[1]))).collect();
            (!tracks.iter().any(|t| desk.request.plan.protect.kept(&self.board, t))).then_some(tracks)
        };
        let ends: Vec<_> = contacts
            .iter()
            .filter(|&&p| area.contains(p))
            .filter_map(|&p| {
                let (x, y) = grid.nearest(p);
                let i = grid.node(0, x, y);
                (i != origin && steps[i as usize] != u32::MAX).then_some(i)
            })
            .collect();
        if !ends.is_empty()
            && let Some(tracks) = route(tool, &ends)
        {
            return Some(tracks);
        }
        if fills.is_empty() || !self.can_drill(desk, net) {
            return None;
        }
        let mut sites: Vec<_> = steps
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(i, d)| {
                if d == 0 || d == u32::MAX {
                    return None;
                }
                let p = grid.at(i as u32);
                ((p.x - start.x) % (pitch * 2) == 0 && (p.y - start.y) % (pitch * 2) == 0 && area.contains(p)).then_some((d, i as u32))
            })
            .collect();
        sites.sort_unstable();
        let mut mask = fine::ViaMask::default();
        let mut bans = BTreeMap::new();
        let mut tries = 0;
        for (_, i) in sites {
            if desk.request.job.cancelled() {
                return None;
            }
            let at = grid.at(i);
            if mask.blocked(desk, tool, &grid, net, at) {
                continue;
            }
            let Some(via) = self.drill(desk, tool, &mut bans, net, at) else { continue };
            if !fills.iter().any(|fill| fill.contains_point(at)) {
                continue;
            }
            tries += 1;
            if tries > 8 {
                break;
            }
            let Some(mut tracks) = route(tool, &[i]) else { continue };

            tracks.push(via);
            return Some(tracks);
        }

        None
    }
}
impl Desk<'_> {
    pub(super) fn area_links(&self, mesh: &Mesh<'_>, pass: &Inspection, from_tracks: bool) -> Option<Vec<Vec<BoardTrack>>> {
        let board = &pass.board;
        let mut draft = Draft { mesh, board: board.clone(), laid: vec![], ids: CopperIds::new(board, []) };
        let joins = Joins::new(board);
        let wanted: BTreeSet<_> = joins
            .unconnected_nets()
            .filter(|net| self.can_add(*net) && mesh.nets.iter().any(|n| n.code == *net) && joins.fills(*net).next().is_some())
            .collect();
        let mut tool = self.request.inputs.build(board).ok()?;
        tool.use_command_settings();
        let mut proposed = Vec::new();
        for net in wanted {
            if self.request.job.cancelled() {
                return None;
            }
            if from_tracks {
                draft.spurs(self, &mut tool, board, &joins, net, &mut proposed)?;
                continue;
            }
            let fills: BTreeSet<_> = joins.fills(net).map(|(g, _, _)| g).collect();
            let mut pads = BTreeMap::<usize, Vec<_>>::new();
            for (f, fp) in board.footprints.iter().enumerate() {
                for (i, pad) in fp.pads.iter().enumerate().filter(|(_, p)| p.net == net) {
                    let Some(g) = joins.group_of(ItemRef::Pad { footprint: f as u32, pad: i as u32 }) else { continue };
                    pads.entry(g).or_default().push(pad);
                }
            }
            let Some((&target, _)) = pads.iter().filter(|(g, _)| fills.contains(g)).max_by_key(|(_, p)| p.len()) else { continue };
            for layer in [F_CU, B_CU] {
                if !self.request.plan.allows(net, layer) {
                    continue;
                }
                let mut contacts: Vec<_> = pads[&target].iter().filter(|p| p.is_on_layer(layer)).map(|p| p.pos).collect();
                contacts.extend(board.tracks.iter().enumerate().filter_map(|(i, t)| {
                    let BoardTrack::Via(v) = t else { return None };
                    (v.net == net
                        && [v.layer_pair().0, v.layer_pair().1].contains(&layer)
                        && joins.group_of(ItemRef::Track(i as u32)) == Some(target))
                    .then_some(v.pos)
                }));
                for (&group, pads) in &pads {
                    if target == group || fills.contains(&group) {
                        continue;
                    }
                    for pad in pads.iter().filter(|p| p.attribute == PadAttrib::Smd && p.is_on_layer(layer)) {
                        if self.request.job.cancelled() {
                            return None;
                        }
                        let Some(items) = draft.tap(self, &mut tool, &joins, net, layer, pad.pos, target, &contacts) else { continue };
                        draft.attach(self, items.clone(), &mut tool)?;
                        proposed.push(items);
                        break;
                    }
                }
            }
        }
        Some(proposed)
    }
}
