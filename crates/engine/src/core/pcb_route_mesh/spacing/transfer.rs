use super::super::{Checkpoints, Inspection, lattice::Lattice};
use super::nearby::reachable;
use super::{
    B_CU, BTreeMap, BTreeSet, Board, BoardChange, BoardTrack, CopperIds, Desk, Draft, F_CU, ItemRef, Joins, Kiid, Mesh, PcbLayerId, RouterTool, STEP,
    Track, V2, fine, remove, segment,
};
use crate::geom::box2::Box2I;

const MOVE_RADIUS: i32 = 4_000_000;
const LEAD_LENGTH: i32 = 600_000;

struct Transfer {
    at: V2,
    old: i32,
    end: V2,
    pad: V2,
    face: PcbLayerId,
    layer: PcbLayerId,
    take: BTreeSet<Kiid>,
    anchors: [Track; 2],
    net: i32,
}

fn lift(board: &Board, at: V2, net: i32, via: Kiid, owned: &BTreeSet<Kiid>) -> Option<(BTreeSet<Kiid>, [Track; 2])> {
    let mut take = BTreeSet::from([via]);
    let mut layers = BTreeSet::new();
    let mut near = Vec::new();
    for t in board.tracks.iter().filter(|t| t.net() == net) {
        let BoardTrack::Track(t) = t else { continue };
        if t.start == at || t.end == at {
            layers.insert(t.layer);
        }
        near.push(t);
    }
    if layers.len() != 2 {
        return None;
    }
    let mut anchors = Vec::new();
    for layer in layers {
        let mut x = at;
        let mut width = None;
        while (x - at).euclidean_norm() < LEAD_LENGTH {
            let mut next = near.iter().copied().filter(|t| t.layer == layer && (t.start == x || t.end == x) && !take.contains(&t.uuid));
            let Some(t) = next.next() else {
                break;
            };
            if next.next().is_some() || t.locked || t.mid.is_some() || !owned.contains(&t.uuid) {
                break;
            }
            let y = if t.start == x { t.end } else { t.start };
            if (y - at).euclidean_norm() > 2_000_000 {
                break;
            }
            if width.is_some_and(|w| w != t.width) {
                break;
            }
            take.insert(t.uuid);
            width = Some(t.width);
            x = y;
            if board.footprints.iter().flat_map(|part| &part.pads).any(|p| p.net == net && p.hit_test_on_layer(x, 0, layer, super::PAD_ERROR))
                || board.tracks.iter().any(|t| matches!(t, BoardTrack::Via(v) if v.pos == x))
            {
                break;
            }
        }
        if x == at {
            return None;
        }
        anchors.push(segment(net, layer, width?, at, x));
    }
    Some((take, anchors.try_into().ok()?))
}

impl Draft<'_> {
    fn relocate(&mut self, desk: &Desk<'_>, tool: &mut RouterTool, transfer: &Transfer) -> Option<()> {
        let net = transfer.old;
        let area = Box2I::by_corners(transfer.at, transfer.at).inflated_by(MOVE_RADIUS);
        let grid = Lattice::over(&area, STEP, transfer.at, vec![transfer.face]);
        let [a, b] = &transfer.anchors;
        if !transfer.anchors.iter().all(|t| desk.request.plan.allows(net, t.layer)) {
            return None;
        }
        let left = reachable(desk, tool, &grid, a.layer, a.end, net, a.width)?;
        let right = reachable(desk, tool, &grid, b.layer, b.end, net, b.width)?;
        let mut candidates = Vec::new();
        for (i, (u, v)) in left.into_iter().zip(right).enumerate() {
            if u == u32::MAX || v == u32::MAX {
                continue;
            }
            let p = grid.at(i as u32);
            let distance = (p - transfer.at).squared_euclidean_norm();
            if distance <= i64::from(MOVE_RADIUS).pow(2) {
                candidates.push((distance, u + v, p));
            }
        }
        candidates.sort_unstable();
        let mut bans = BTreeMap::new();
        let mut mask = fine::ViaMask::default();
        let mut calls = 0;
        for (_, _, at) in candidates {
            if desk.request.job.cancelled() {
                return None;
            }
            if mask.blocked(desk, tool, &grid, net, at) {
                continue;
            }
            let Some(via) = self.drill(desk, tool, &mut bans, net, at) else { continue };
            calls += 1;
            if calls > 24 {
                break;
            }
            let anchor = |tool: &mut RouterTool, t: &Track| self.links(desk, tool, &segment(net, t.layer, t.width, at, t.end), 1_300_000);
            if let Some(mut links) = anchor(tool, a)
                && let Some(back) = anchor(tool, b)
            {
                links.push(via);
                links.extend(back);
                drop(bans);
                return self.attach(desk, links, tool);
            }
        }
        None
    }

    fn exchange(&mut self, desk: &Desk<'_>, transfer: &Transfer) -> Option<()> {
        let net = transfer.net;
        if !self.can_drill(desk, net) || !self.can_drill(desk, transfer.old) {
            return None;
        }
        self.board.tracks.retain(|t| !transfer.take.contains(&t.uuid()));
        remove(&mut self.laid, &transfer.take);
        self.laid.retain(|l| !l.changes.is_empty());
        let mut tool = desk.request.inputs.build(&self.board).ok()?;
        tool.use_command_settings();
        let via = self.drill(desk, &mut tool, &mut BTreeMap::new(), net, transfer.at)?;
        let width = self.trace_width(desk, &mut tool, net, transfer.face, transfer.at, transfer.pad)?;
        let mut links = self.links(desk, &mut tool, &segment(net, transfer.face, width, transfer.at, transfer.pad), 500_000)?;
        links.push(via);
        self.attach(desk, links, &mut tool)?;
        self.relocate(desk, &mut tool, transfer)?;
        for item in self.span(desk, &mut tool, net, (transfer.at, None), (transfer.end, transfer.layer))? {
            self.add(item)?;
        }
        Some(())
    }
}

impl Desk<'_> {
    fn transfers(&self, mesh: &Mesh<'_>, pass: &Inspection, joins: &Joins) -> Vec<Transfer> {
        let board = &pass.board;
        let owned: BTreeSet<_> = pass
            .laid
            .iter()
            .flat_map(|path| &path.changes)
            .filter_map(|c| match c {
                BoardChange::Add { item, .. } => Some(item.uuid()),
                _ => None,
            })
            .collect();
        let mut edges = joins.unconnected_edges();
        edges.sort_by_key(|e| ((e.source_pos - e.target_pos).squared_euclidean_norm(), e.net, e.source_pos, e.target_pos));
        let mut out = Vec::new();
        let vias: Vec<_> = board
            .tracks
            .iter()
            .filter_map(|t| match t {
                BoardTrack::Via(v) if !v.locked && owned.contains(&v.uuid) && v.layer_pair() == (F_CU, B_CU) && self.can_add(v.net) => Some(v),
                _ => None,
            })
            .collect();
        for edge in edges {
            if mesh.job.cancelled() {
                break;
            }
            let net = edge.net;
            if !self.can_add(net) || self.request.plan.plane_nets.contains(&net) || !mesh.nets.iter().any(|n| n.code == net) {
                continue;
            }
            for (from, to, pad, end) in
                [(edge.source, edge.target, edge.source_pos, edge.target_pos), (edge.target, edge.source, edge.target_pos, edge.source_pos)]
            {
                let ItemRef::Pad { .. } = from else {
                    continue;
                };
                let side = |item| [F_CU, B_CU].into_iter().find(|&l| board.item_layer_set(item).contains(l));
                let (Some(face), Some(layer)) = (side(from), side(to)) else {
                    continue;
                };
                let mut cand: Vec<_> = vias.iter().copied().filter(|v| v.net != net && (v.pos - pad).euclidean_norm() <= 950_000).collect();
                cand.sort_by_key(|v| ((v.pos - pad).squared_euclidean_norm(), v.net, v.pos));
                for via in cand {
                    let Some((take, anchors)) = lift(board, via.pos, via.net, via.uuid, &owned) else { continue };
                    out.push(Transfer { at: via.pos, old: via.net, pad, end, face, layer, take, anchors, net });
                }
            }
        }
        out
    }

    pub(super) fn free_exits(&self, mesh: &Mesh<'_>, pass: &mut Inspection, checkpoints: &mut Checkpoints) {
        let mut joined = Joins::new(&pass.board);
        let options = self.transfers(mesh, pass, &joined);
        let mut changed = BTreeSet::new();
        for transfer in options {
            if mesh.job.cancelled() {
                break;
            }
            if changed.contains(&transfer.net) || changed.contains(&transfer.old) {
                continue;
            }
            let mut trial = Draft { mesh, laid: pass.laid.clone(), board: pass.board.clone(), ids: CopperIds::new(&pass.board, []) };
            if trial.exchange(self, &transfer).is_none() {
                continue;
            }
            let Some((next, after)) = trial.review(self, &pass.checked, &joined, None) else {
                continue;
            };
            if !self.offer(next.checked.clone(), checkpoints) {
                break;
            }
            changed.insert(transfer.net);
            changed.insert(transfer.old);
            joined = after;
            *pass = next;
        }
    }
}
