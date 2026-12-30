use std::collections::{BTreeMap, VecDeque};

use super::super::lattice::{DX, DY, Lattice, TILE_NODES};
use super::{BTreeSet, BoardTrack, Desk, Draft, FieldProbe, Joins, PcbLayerId, V2, ViaBan, lay, net_handle, segment};
use crate::core::pcb_route_field::{CAP, TILE, stamp};
use crate::geom::box2::Box2I;

const PITCH: i32 = 50_000;
const REACH: i32 = 4_000_000;

fn branch(grid: &Lattice, parent: &[u32], mut node: u32) -> Vec<V2> {
    let mut points = vec![grid.at(node)];
    let mut last = None;
    while parent[node as usize] != node {
        let next = parent[node as usize];
        let step = grid.at(next) - grid.at(node);
        if last.is_some_and(|previous| previous != step) {
            points.push(grid.at(node));
        }
        last = Some(step);
        node = next;
    }
    points.push(grid.at(node));
    points.reverse();
    points
}

impl Draft<'_> {
    pub(super) fn supply(&mut self, desk: &Desk<'_>, joins: &Joins, net: i32, layer: PcbLayerId, pads: &BTreeSet<V2>) -> bool {
        let plan = desk.request.plan;
        if !plan.vias || plan.connections.iter().zip(&plan.layers_for).any(|(c, layers)| c.net == net && !layers.vias) {
            return false;
        }
        let fills: Vec<_> = joins.fills(net).filter_map(|(_, face, fill)| (face != layer).then_some(fill)).collect();
        if fills.is_empty() || desk.request.job.cancelled() {
            return false;
        }
        let Ok(mut tool) = desk.request.inputs.build(&self.board) else { return false };
        tool.use_command_settings();
        let handle = net_handle(net);
        let gap = tool.hole_to_hole_min();
        let minimum = tool.board_min_track_width().max(plan.net_intent(net).and_then(|intent| intent.min_width_nm).unwrap_or_default());
        let mut bans = BTreeMap::new();
        let mut branches: Vec<(V2, (i32, i32), i32, Vec<V2>)> = Vec::new();
        let mut spec = desk.request.spec.borrow_mut();
        'pads: for &start in pads {
            let width = minimum.max(tool.width_rule_min(start, handle, layer).unwrap_or_default());
            if width <= 0 || !spec.permits_track(net, layer, start, width) {
                continue;
            }
            let area = Box2I::by_corners(start, start).inflated_by(REACH);
            let grid = Lattice::over(&area, PITCH, start, vec![layer]);
            let mut slack = vec![CAP; grid.flat];
            let mut rules = Vec::with_capacity(grid.flat / TILE_NODES);
            let half = TILE * PITCH / 2;
            let probe = FieldProbe::Track { layer, width };
            for (tile, cells) in slack.chunks_exact_mut(TILE_NODES).enumerate() {
                if desk.request.job.cancelled() {
                    return false;
                }
                let corner = grid.at((tile * TILE_NODES) as u32);
                let centre = corner + V2::new(half, half);
                rules.push(spec.uniform_sizes(centre, 2 * half).then(|| spec.sizes(net, layer, centre)));
                tool.visit_obstacles(handle, None, None, probe, centre, 2 * half + width / 2 + CAP, &mut |shape, reach, _| {
                    stamp(cells, corner, PITCH, &shape, reach);
                });
            }
            let (x, y) = grid.nearest(start);
            let source = grid.node(0, x, y);
            let mut parent = vec![u32::MAX; grid.flat];
            parent[source as usize] = source;
            let mut queue = VecDeque::from([source]);
            while let Some(node) = queue.pop_front() {
                if desk.request.job.cancelled() {
                    return false;
                }
                let at = grid.at(node);
                let rule = rules[node as usize / TILE_NODES].unwrap_or_else(|| spec.sizes(net, layer, at));
                let (diameter, drill) = (rule.via_diameter, rule.via_drill);
                let size = (diameter, drill);
                if node != source
                    && drill > 0
                    && diameter > drill
                    && bans.entry(size).or_insert_with(|| ViaBan::of(&self.board, &[], diameter, drill, gap)).clear(at)
                    && branches.iter().all(|&(other, (_, hole), _, _)| (at - other).euclidean_norm() >= gap + drill / 2 + hole / 2)
                    && tool.via_free(at, handle, diameter, drill)
                    && spec.permits_via(net, at, diameter, drill)
                    && fills.iter().any(|fill| fill.contains_point(at))
                {
                    let points = branch(&grid, &parent, node);
                    if points.windows(2).all(|p| tool.segment_free(p[0], p[1], layer, handle, width) && spec.permits_track(net, layer, p[0], width)) {
                        branches.push((at, size, width, points));
                        continue 'pads;
                    }
                }
                let (_, x, y) = grid.split(node);
                for (dx, dy) in DX.into_iter().zip(DY) {
                    let (x, y) = (x + dx, y + dy);
                    if !grid.holds(x, y) {
                        continue;
                    }
                    let next = grid.node(0, x, y);
                    if parent[next as usize] == u32::MAX && slack[next as usize] >= 0 && area.contains(grid.at(next)) {
                        parent[next as usize] = node;
                        queue.push_back(next);
                    }
                }
            }
        }
        let changed = !branches.is_empty();
        for (at, size, width, points) in branches {
            self.add(lay::through(at, net, size)).expect("surface net has a mesh style");
            for pair in points.windows(2) {
                self.add(BoardTrack::Track(segment(net, layer, width, pair[0], pair[1]))).expect("surface net has a mesh style");
            }
        }
        changed
    }
}
