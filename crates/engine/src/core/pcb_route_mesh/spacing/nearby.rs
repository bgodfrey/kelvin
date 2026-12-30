use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::super::{Checkpoints, Inspection, lattice::{DX, DY, Lattice}, walls::OPEN};
use super::{B_CU, Board, BoardTrack, Kiid, Seg, CopperIds, Desk, Draft, F_CU, ItemRef, Joins, Mesh, PcbLayerId, RouterTool, STEP, V2, fine, segment};
use crate::geom::box2::Box2I;
use crate::pcb::connectivity::UnconnectedEdge;

#[derive(Clone, Copy)]
enum Search {
    Short,
    Long,
    Rejoin,
}

const RADIUS: i32 = 3_000_000;
const MAX_GAP: i32 = 5_500_000;
const ATTEMPTS: usize = 14;

pub(super) fn reachable(desk: &Desk<'_>, tool: &mut RouterTool, grid: &Lattice, layer: PcbLayerId, start: V2, net: i32, width: i32) -> Option<Vec<u32>> {
    let cells = fine::clearance(desk, tool, grid, net, layer, width)?;
    let (x, y) = grid.nearest(start);
    let root = grid.node(0, x, y);
    if cells[root as usize] != OPEN {
        return None;
    }
    let mut steps = vec![u32::MAX; grid.flat];
    steps[root as usize] = 0;
    let mut queue = VecDeque::from([root]);
    while let Some(node) = queue.pop_front() {
        let (_, x, y) = grid.split(node);
        for (dx, dy) in DX.into_iter().zip(DY) {
            let (x, y) = (x + dx, y + dy);
            if !grid.holds(x, y) {
                continue;
            }
            let next = grid.node(0, x, y);
            if steps[next as usize] == u32::MAX && cells[next as usize] == OPEN {
                steps[next as usize] = steps[node as usize] + 1;
                queue.push_back(next);
            }
        }
    }
    Some(steps)
}

impl Draft<'_> {
    fn short_link(&self, desk: &Desk<'_>, tool: &mut RouterTool, edge: &UnconnectedEdge) -> Option<Vec<BoardTrack>> {
        let net = edge.net;
        let (a, b) = (edge.source_pos, edge.target_pos);
        let from = self.board.item_layer_set(edge.source);
        let to = self.board.item_layer_set(edge.target);
        let mut layers = Vec::new();
        for face in [F_CU, B_CU] {
            let Some(width) = self.trace_width(desk, tool, net, face, a, b) else { continue };
            if from.contains(face) && to.contains(face) && a != b {
                for (start, end) in [(a, b), (b, a)] {
                    let track = segment(net, face, width, start, end);
                    if let Some(links) = self.links(desk, tool, &track, 800_000) {
                        return Some(links);
                    }
                }
            }
            layers.push((face, width));
        }
        if !self.can_drill(desk, net) || layers.len() != 2 {
            return None;
        }
        let (first, last) = if from.contains(F_CU) && to.contains(B_CU) {
            (layers[0], layers[1])
        } else if from.contains(B_CU) && to.contains(F_CU) {
            (layers[1], layers[0])
        } else {
            return None;
        };
        let mid = a + (b - a) / 2.0;
        let phase = if matches!(edge.source, ItemRef::Pad { .. }) { b } else { a };
        let area = Box2I::by_corners(mid, mid).inflated_by(RADIUS);
        let grid = Lattice::over(&area, STEP, phase, vec![first.0]);
        let left = reachable(desk, tool, &grid, first.0, a, net, first.1)?;
        let right = reachable(desk, tool, &grid, last.0, b, net, last.1)?;
        let mut choices = Vec::new();
        for (node, (u, v)) in left.into_iter().zip(right).enumerate() {
            if u == u32::MAX || v == u32::MAX || u == 0 || v == 0 {
                continue;
            }
            let at = grid.at(node as u32);
            choices.push((u + v, (mid - at).squared_euclidean_norm(), at));
        }
        choices.sort_unstable();
        let mut mask = fine::ViaMask::default();
        let mut bans = BTreeMap::new();
        let mut tried = Vec::<V2>::new();
        for (_, _, at) in choices {
            if desk.request.job.cancelled() || tried.len() == 4 {
                break;
            }
            if tried.iter().any(|&p| (p - at).euclidean_norm() < 150_000) || mask.blocked(desk, tool, &grid, net, at) {
                continue;
            }
            let Some(via) = self.drill(desk, tool, &mut bans, net, at) else { continue };
            tried.push(at);
            let start = segment(net, first.0, first.1, at, a);
            let end = segment(net, last.0, last.1, at, b);
            if let Some(left) = self.links(desk, tool, &start, 900_000)
                && let Some(right) = self.links(desk, tool, &end, 900_000)
            {
                let mut links = vec![via];
                links.extend(left);
                links.extend(right);
                return Some(links);
            }
        }
        None
    }
}

impl Desk<'_> {
    fn proposals(&self, mesh: &Mesh<'_>, pass: &Inspection, search: Search) -> Option<Vec<Vec<BoardTrack>>> {
        let board = &pass.board;
        let mut draft = Draft { mesh, board: board.clone(), laid: Vec::new(), ids: CopperIds::new(board, []) };
        let joins = Joins::new(board);
        let mut edges = joins.unconnected_edges();
        edges.sort_by_key(|e| ((e.source_pos - e.target_pos).euclidean_norm(), e.net, e.source_pos, e.target_pos));
        let mut tool = self.request.inputs.build(board).ok()?;
        tool.use_command_settings();
        let mut proposals = Vec::new();
        for edge in edges {
            if self.request.job.cancelled() {
                return None;
            }

            if !matches!(edge.source, ItemRef::Track(_) | ItemRef::Pad { .. })
                || !matches!(edge.target, ItemRef::Track(_) | ItemRef::Pad { .. })
                || !mesh.nets.iter().any(|item| item.code == edge.net)
                || !self.can_add(edge.net)
            {
                continue;
            }
            let short = (edge.source_pos - edge.target_pos).euclidean_norm() <= MAX_GAP;
            let items = match search {
                Search::Short if short => draft.short_link(self, &mut tool, &edge),
                Search::Long if !short => draft.inner_link(self, &mut tool, &edge),
                Search::Rejoin => draft.rejoin(self, &mut tool, &edge, &joins),
                _ => continue,
            };
            let Some(items) = items else { continue };
            draft.attach(self, items.clone(), &mut tool)?;
            proposals.push(items);
        }
        Some(proposals)
    }

    pub(in super::super) fn close_gaps(&self, mesh: &Mesh<'_>, pass: &mut Inspection, checkpoints: &mut Checkpoints) {
        for search in [Search::Short, Search::Long] {
            if mesh.job.cancelled() || pass.checked.board_open == 0 {
                return;
            }
            if let Some(links) = self.proposals(mesh, pass, search).filter(|items| !items.is_empty()) {
                self.accept_links(mesh, pass, checkpoints, &links);
            }
        }
        for from_tracks in [false, true] {
            if mesh.job.cancelled() || pass.checked.board_open == 0 {
                return;
            }
            if let Some(links) = self.area_links(mesh, pass, from_tracks).filter(|items| !items.is_empty()) {
                self.accept_links(mesh, pass, checkpoints, &links);
            }
        }
        if !mesh.job.cancelled() && pass.checked.board_open > 0 {
            self.free_exits(mesh, pass, checkpoints);
        }
        if !mesh.job.cancelled()
            && pass.checked.board_open > 0
            && let Some(links) = self.proposals(mesh, pass, Search::Rejoin).filter(|items| !items.is_empty())
        {
            self.accept_links(mesh, pass, checkpoints, &links);
        }
        if !mesh.job.cancelled()
            && pass.checked.board_open > 0
            && let Some(links) = self.join_groups(mesh, pass).filter(|items| !items.is_empty())
        {
            self.accept_links(mesh, pass, checkpoints, &links);
        }
        if !mesh.job.cancelled() && pass.checked.board_open > 0 {
            self.redundant_exit(mesh, pass, checkpoints);
        }
        for unpoured in [false, true] {
            if mesh.job.cancelled() || pass.checked.board_open == 0 {
                return;
            }
            if let Some(links) = self.layered(mesh, pass, unpoured).filter(|p| !p.is_empty()) {
                self.accept_links(mesh, pass, checkpoints, &links);
            }
        }
    }

    fn accept_links(&self, mesh: &Mesh<'_>, pass: &mut Inspection, checkpoints: &mut Checkpoints, proposals: &[Vec<BoardTrack>]) {
        let mut joins = Joins::new(&pass.board);
        let mut queue = VecDeque::from([(0..proposals.len()).collect::<Vec<_>>()]);
        for _ in 0..ATTEMPTS {
            let Some(indices) = queue.pop_front() else { break };
            if mesh.job.cancelled() {
                return;
            }
            let mut batch = Batch { proposals, indices, suspect: BTreeSet::new() };
            let base = self.judge.with_copper(&pass.laid);
            let mut trial = Draft { mesh, laid: Vec::new(), ids: CopperIds::new(&base, []), board: base };
            for item in batch.indices.iter().flat_map(|&i| &proposals[i]) {
                if trial.add(item.clone()).is_none() {
                    return;
                }
            }
            let mut laid = pass.laid.clone();
            laid.append(&mut trial.laid);
            trial.laid = laid;
            if let Some((result, after)) = trial.review(self, &pass.checked, &joins, Some(&mut batch)) {
                if !self.offer(result.checked.clone(), checkpoints) {
                    return;
                }
                joins = after;
                *pass = result;
            } else {
                batch.retry(&mut queue);
            }
        }
    }
}

pub(super) struct Batch<'a> {
    proposals: &'a [Vec<BoardTrack>],
    indices: Vec<usize>,
    suspect: BTreeSet<usize>,
}

impl Batch<'_> {
    fn retry(mut self, queue: &mut VecDeque<Vec<usize>>) {
        if self.indices.len() <= 1 {
            return;
        }
        if self.suspect.is_empty() || self.suspect.len() == self.indices.len() {
            let right = self.indices.split_off(self.indices.len() / 2);
            queue.extend([self.indices, right]);
        } else {
            let (hold, rest) = self.indices.into_iter().partition(|id| self.suspect.contains(id));
            queue.push_front(rest);
            queue.push_back(hold);
        }
    }

    fn closest(&mut self, net: i32, layer: Option<PcbLayerId>, points: &[V2]) {
        let nearest = self.indices.iter().filter_map(|&i| {
            let distance = self.proposals[i].iter().filter(|item| item.net() != net).filter_map(|item| match item {
                BoardTrack::Via(v) => points.iter().map(|&p| (v.pos - p).euclidean_norm() - v.width(layer.unwrap_or(F_CU)) / 2).min(),
                BoardTrack::Track(t) if layer.is_none_or(|l| t.layer == l) => {
                    let edge = Seg::new(t.start, t.end);
                    points.iter().map(|&p| edge.distance(p) - t.width / 2).min()
                }
                _ => None,
            }).min()?;
            Some((distance, i))
        }).min();
        if let Some((distance, i)) = nearest && distance <= super::areas::REACH {
            self.suspect.insert(i);
        }
    }

    pub(super) fn isolate(&mut self, before: &Joins, after: &Joins, board: &Board, islands: &[(Kiid, PcbLayerId, V2)]) {
        if self.indices.len() <= 1 {
            return;
        }
        for pad in before.split_off(after) {
            let Some(own) = after.group_of(pad) else { continue };
            let net = board.item_net(pad);
            let mut fills = after.fills(net).filter(|&(id, _, _)| id == own).peekable();
            if fills.peek().is_none() && let ItemRef::Pad { footprint, pad } = pad {
                self.closest(net, None, &[board.footprints[footprint as usize].pads[pad as usize].pos]);
            }
            for (_, layer, fill) in fills {
                self.closest(net, Some(layer), fill.outline().cpoints());
            }
        }
        for &(id, layer, at) in islands {
            if let Some(zone) = board.zones.iter().find(|z| z.uuid == id)
                && let Some(fill) = zone.fills.get(&layer)
                && let Some(edge) = fill.outlines.iter().find(|e| e.points.first() == Some(&at))
            {
                self.closest(zone.net, Some(layer), &edge.points);
            }
        }
    }
}
