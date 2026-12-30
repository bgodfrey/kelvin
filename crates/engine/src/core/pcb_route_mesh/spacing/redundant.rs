use super::super::{Checkpoints, Inspection};
use super::{
    B_CU, BTreeMap, BTreeSet, Board, BoardChange, BoardTrack, CopperIds, Desk, Draft, F_CU, ItemRef, Joins, Kiid, Mesh, PcbLayerId, Track, V2,
    remove, segment,
};

type Ends<'a> = BTreeMap<(i32, PcbLayerId, V2), Vec<&'a Track>>;

fn branch(ends: &Ends<'_>, net: i32, at: V2, id: Kiid) -> Option<BTreeSet<Kiid>> {
    let mut cut = BTreeSet::from([id]);
    for layer in [F_CU, B_CU] {
        let mut point = at;
        let mut last = V2::new(0, 0);
        for _ in 0..8 {
            let Some(items) = ends.get(&(net, layer, point)) else {
                break;
            };
            let mut next = items.iter().filter(|t| !cut.contains(&t.uuid));
            let Some(t) = next.next() else { break };
            let to = if point == t.start { t.end } else { t.start };
            let step = to - point;
            if next.next().is_some() || last.dot(step) < 0 || (to - at).euclidean_norm() > 4_000_000 {
                break;
            }
            cut.insert(t.uuid);
            point = to;
            last = step;
        }
        if point == at {
            return None;
        }
    }
    Some(cut)
}

fn retained(board: &Board, before: &Joins, next: &Board, after: &Joins, cut: &BTreeSet<Kiid>, rail: i32, net: i32) -> bool {
    let mut groups = BTreeMap::new();
    let mut keep = |a, b| {
        let (Some(old), Some(new)) = (before.group_of(a), after.group_of(b)) else {
            return false;
        };
        old != 0 && new != 0 && *groups.entry(old).or_insert(new) == new
    };
    let affected = |n| n == net || n == rail;
    let ids: BTreeMap<_, _> =
        next.tracks.iter().enumerate().filter(|(_, t)| affected(t.net())).map(|(i, t)| (t.uuid(), ItemRef::Track(i as u32))).collect();
    for (i, t) in board.tracks.iter().enumerate() {
        if affected(t.net()) && !cut.contains(&t.uuid()) && !ids.get(&t.uuid()).is_some_and(|&b| keep(ItemRef::Track(i as u32), b)) {
            return false;
        }
    }
    for (i, part) in board.footprints.iter().enumerate() {
        for (j, pad) in part.pads.iter().enumerate() {
            let item = ItemRef::Pad { footprint: i as u32, pad: j as u32 };
            if affected(pad.net) && !keep(item, item) {
                return false;
            }
        }
    }
    for n in [rail, net] {
        let fills: Vec<_> = after.fills(n).collect();
        for (old, layer, fill) in before.fills(n) {
            let Some(&point) = fill.outline().cpoints().first() else { return false };
            let Some(&(new, _, _)) = fills.iter().find(|(_, face, other)| *face == layer && other.contains_point(point)) else {
                return false;
            };
            if old == 0 || new == 0 || *groups.entry(old).or_insert(new) != new {
                return false;
            }
        }
    }
    let mut counts = BTreeMap::<i32, i32>::new();
    for n in before.unconnected_nets() {
        *counts.entry(n).or_default() += 1;
    }
    for n in after.unconnected_nets() {
        *counts.entry(n).or_default() -= 1;
    }
    counts.get(&net) == Some(&1) && counts.iter().all(|(&n, &delta)| n == net || delta == 0)
}

impl Desk<'_> {
    pub(super) fn redundant_exit(&self, mesh: &Mesh<'_>, pass: &mut Inspection, checkpoints: &mut Checkpoints) {
        let mut ends = Ends::new();
        let mut vias = BTreeMap::<i32, Vec<_>>::new();
        let plane = |n| self.request.plan.plane_nets.contains(&n);
        for change in pass.laid.iter().flat_map(|p| &p.changes) {
            let BoardChange::Add { item, group: None } = change else {
                continue;
            };
            if !plane(item.net()) {
                continue;
            }
            match item {
                BoardTrack::Via(v) if !v.locked && v.layer_pair() == (F_CU, B_CU) => vias.entry(v.pos.x).or_default().push((v.pos, v.net, v.uuid)),
                BoardTrack::Track(t) if !t.locked && t.mid.is_none() => {
                    for at in [t.start, t.end] {
                        ends.entry((t.net, t.layer, at)).or_default().push(t);
                    }
                }
                _ => {}
            }
        }
        if vias.is_empty() {
            return;
        }
        let before = Joins::new(&pass.board);
        let mut candidates = Vec::new();
        for edge in before.unconnected_edges() {
            let net = edge.net;
            let (a, b) = (edge.source_pos, edge.target_pos);
            if (a - b).euclidean_norm() > 2_500_000 || !self.can_add(net) || !mesh.nets.iter().any(|n| n.code == net) {
                continue;
            }
            if !matches!(edge.source, ItemRef::Pad { .. }) && !matches!(edge.target, ItemRef::Pad { .. }) {
                continue;
            }
            let Some(face) = [F_CU, B_CU]
                .into_iter()
                .find(|&l| pass.board.item_layer_set(edge.source).contains(l) && pass.board.item_layer_set(edge.target).contains(l))
            else {
                continue;
            };
            for (_, row) in vias.range(a.x.min(b.x).saturating_sub(700_000)..=a.x.max(b.x).saturating_add(700_000)) {
                for &(at, rail, id) in row {
                    let d = (at - a).euclidean_norm().min((at - b).euclidean_norm());
                    if d > 700_000 || rail == net || !self.can_add(rail) {
                        continue;
                    }
                    if let Some(cut) = branch(&ends, rail, at, id) {
                        candidates.push((d, net, a, b, face, rail, cut));
                    }
                }
            }
        }
        candidates.sort_unstable();
        for (_, net, a, b, face, rail, cut) in candidates.into_iter().take(8) {
            if mesh.job.cancelled() {
                break;
            }
            if pass.board.tracks.iter().any(|t| cut.contains(&t.uuid()) && self.request.plan.protect.kept(&pass.board, t)) {
                continue;
            }
            let mut laid = pass.laid.clone();
            remove(&mut laid, &cut);
            let board = self.judge.with_copper(&laid);
            let Ok(mut tool) = self.request.inputs.build(&board) else {
                return;
            };
            tool.use_command_settings();
            let mut trial = Draft { mesh, laid, ids: CopperIds::new(&pass.board, []), board };
            let Some(width) = trial.trace_width(self, &mut tool, net, face, a, b) else {
                continue;
            };
            let Some(items) = [(a, b), (b, a)].into_iter().find_map(|(p, q)| trial.links(self, &mut tool, &segment(net, face, width, p, q), 800_000))
            else {
                continue;
            };
            if items.into_iter().any(|t| trial.add(t).is_none()) {
                continue;
            }
            let Some((next, after)) = trial.review(self, &pass.checked, &before, None) else {
                continue;
            };
            if !retained(&pass.board, &before, &next.board, &after, &cut, rail, net) {
                continue;
            }
            if self.offer(next.checked.clone(), checkpoints) {
                *pass = next;
            }
            break;
        }
    }
}
