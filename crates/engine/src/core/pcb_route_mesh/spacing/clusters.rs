use super::super::Inspection;
use super::{B_CU, Board, BoardTrack, CopperIds, Desk, Draft, F_CU, ItemRef, Joins, Mesh, PcbLayerId, V2};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Point {
    at: V2,
    layer: Option<PcbLayerId>,
}

fn groups(board: &Board, joins: &Joins, net: i32) -> BTreeMap<usize, Vec<Point>> {
    let mut ports = BTreeMap::<_, Vec<_>>::new();
    for (i, t) in board.tracks.iter().enumerate() {
        let BoardTrack::Via(v) = t else { continue };
        if v.net == net
            && v.layer_pair() == (F_CU, B_CU)
            && let Some(g) = joins.group_of(ItemRef::Track(i as u32)).filter(|&g| g != 0)
        {
            ports.entry(g).or_default().push(Point { at: v.pos, layer: None });
        }
    }
    for (i, fp) in board.footprints.iter().enumerate() {
        for (j, pad) in fp.pads.iter().enumerate().filter(|(_, p)| p.net == net) {
            if let Some(g) = joins.group_of(ItemRef::Pad { footprint: i as u32, pad: j as u32 }).filter(|&g| g != 0) {
                for layer in [F_CU, B_CU] {
                    if pad.is_on_layer(layer) {
                        ports.entry(g).or_default().push(Point { at: pad.pos, layer: Some(layer) });
                    }
                }
            }
        }
    }
    for points in ports.values_mut() {
        points.sort_unstable();
        points.dedup();
    }
    ports
}

struct Connection {
    net: i32,
    groups: [usize; 2],
    distance: i32,
    ends: [Point; 2],
}

fn connections(desk: &Desk<'_>, net: i32, points: &BTreeMap<usize, Vec<Point>>, results: &mut Vec<Connection>) {
    for (&g, left) in points {
        for (&h, right) in points.range((g + 1)..) {
            if desk.request.job.cancelled() {
                return;
            }
            let mut nearby = BTreeSet::new();
            for &a in left {
                for &b in right {
                    if a.layer.is_some() && b.layer.is_some() && a.layer != b.layer {
                        continue;
                    }
                    let distance = (a.at - b.at).euclidean_norm();
                    let faces = a.layer.is_some() || b.layer.is_some();
                    if distance > if faces { 9_000_000 } else { 62_000_000 } {
                        continue;
                    }
                    nearby.insert((faces, distance, [a, b]));
                    if nearby.len() > 5 {
                        nearby.pop_last();
                    }
                }
            }
            for (_, distance, ends) in nearby {
                results.push(Connection { net, groups: [g, h], distance, ends });
            }
        }
    }
}

impl Desk<'_> {
    pub(super) fn join_groups(&self, mesh: &Mesh<'_>, pass: &Inspection) -> Option<Vec<Vec<BoardTrack>>> {
        let board = &pass.board;
        let joins = Joins::new(board);
        let mut candidates = Vec::new();
        for net in joins.unconnected_nets().collect::<BTreeSet<_>>() {
            if self.request.job.cancelled() {
                return None;
            }
            if !self.can_add(net) || !mesh.nets.iter().any(|n| n.code == net) {
                continue;
            }
            if joins.fills(net).next().is_none() {
                continue;
            }
            let all = groups(board, &joins, net);
            connections(self, net, &all, &mut candidates);
        }
        candidates.sort_by_key(|c| (c.distance, c.net, c.groups, c.ends));
        if candidates.is_empty() {
            return None;
        }
        let mut draft = Draft { mesh, board: board.clone(), laid: vec![], ids: CopperIds::new(board, []) };
        let mut tool = self.request.inputs.build(board).ok()?;
        tool.use_command_settings();
        let mut proposed = Vec::new();
        let mut parent: BTreeMap<usize, usize> = BTreeMap::new();
        for opt in candidates {
            if self.request.job.cancelled() {
                return None;
            }
            let [g, h] = opt.groups.map(|mut n| {
                while let Some(&i) = parent.get(&n) {
                    n = i;
                }
                n
            });
            if g == h {
                continue;
            }
            let [a, b] = opt.ends;
            let Some(items) = draft.existing_link(self, &mut tool, opt.net, [a.at, b.at], a.layer.or(b.layer)) else { continue };
            draft.attach(self, items.clone(), &mut tool)?;
            proposed.push(items);
            parent.insert(g, h);
        }
        Some(proposed)
    }
}
