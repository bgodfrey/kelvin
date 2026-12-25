// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_poly_set.cpp (Fracture, RebuildHolesFromContours).

use std::collections::{BTreeMap, BTreeSet};

use super::{Polygon, ShapePolySet};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::stl_sort::sort_by;
use crate::geom::util::rescale;
use crate::geom::vector2d::V2;

#[derive(Clone, Copy, Default)]
struct FractureEdge {
    p1: V2,
    p2: V2,
    next: i32,
}

impl FractureEdge {
    fn new(p1: V2, p2: V2, next: i32) -> FractureEdge {
        FractureEdge { p1, p2, next }
    }

    fn matches(&self, y: i32) -> bool {
        (y >= self.p1.y || y >= self.p2.y) && (y <= self.p1.y || y <= self.p2.y)
    }
}

struct EdgeBuckets {
    y0: i64,
    step: i64,
    buckets: Vec<Vec<u32>>,
}

impl EdgeBuckets {
    fn new(paths: &Polygon, edge_count: usize) -> EdgeBuckets {
        let (mut low, mut high) = (i32::MAX, i32::MIN);
        for point in paths.iter().flat_map(|path| path.cpoints()) {
            low = low.min(point.y);
            high = high.max(point.y);
        }
        let count = (edge_count / 8).max(1);
        let step = (i64::from(high) - i64::from(low)).max(0) / count as i64 + 1;
        EdgeBuckets { y0: i64::from(low), step, buckets: vec![Vec::new(); count] }
    }

    fn bucket(&self, y: i32) -> usize {
        ((i64::from(y) - self.y0).max(0) / self.step).min(self.buckets.len() as i64 - 1) as usize
    }

    fn insert(&mut self, edges: &[FractureEdge], range: std::ops::Range<usize>) {
        for index in range {
            let edge = edges[index];
            for bucket in self.bucket(edge.p1.y.min(edge.p2.y))..=self.bucket(edge.p1.y.max(edge.p2.y)) {
                self.buckets[bucket].push(index as u32);
            }
        }
    }
}

fn process_hole(edges: &mut [FractureEdge], buckets: &mut EdgeBuckets, provoking_index: i32, edge_index: i32, bridge_index: i32) -> bool {
    let edge = edges[edge_index as usize];
    let x = edge.p1.x;
    let y = edge.p1.y;
    let mut min_dist = i32::MAX;
    let mut x_nearest = 0;
    let mut e_nearest: Option<usize> = None;
    for &i in &buckets.buckets[buckets.bucket(y)] {
        let i = i as usize;
        if i >= provoking_index as usize {
            continue;
        }
        let e = edges[i];
        if !e.matches(y) {
            continue;
        }
        let x_intersect = if e.p1.y == e.p2.y {
            e.p1.x.max(e.p2.x)
        } else {
            e.p1.x.wrapping_add(rescale(
                e.p2.x.wrapping_sub(e.p1.x),
                y.wrapping_sub(e.p1.y),
                e.p2.y.wrapping_sub(e.p1.y),
            ))
        };
        let dist = x.wrapping_sub(x_intersect);
        if dist >= 0 && (dist < min_dist || (dist == min_dist && e_nearest.is_some_and(|nearest| i < nearest))) {
            min_dist = dist;
            x_nearest = x_intersect;
            e_nearest = Some(i);
        }
    }
    let Some(n) = e_nearest else {
        return false;
    };
    let outline2hole_index = bridge_index;
    let hole2outline_index = bridge_index + 1;
    let split_index = bridge_index + 2;
    let bridge_pt = V2::new(x_nearest, y);
    edges[outline2hole_index as usize] = FractureEdge::new(bridge_pt, edge.p1, edge_index);
    edges[hole2outline_index as usize] = FractureEdge::new(edge.p1, bridge_pt, split_index);
    edges[split_index as usize] = FractureEdge::new(bridge_pt, edges[n].p2, edges[n].next);
    edges[n].p2 = bridge_pt;
    edges[n].next = outline2hole_index;
    let mut last = edge_index as usize;
    while edges[last].next != edge_index {
        last = edges[last].next as usize;
    }
    edges[last].next = hole2outline_index;
    buckets.insert(edges, provoking_index as usize..split_index as usize + 1);
    true
}

#[derive(Clone, Copy)]
struct PathInfo {
    path_or_provoking_index: i32,
    leftmost: i32,
    x: i32,
    y_or_bridge: i32,
}

fn fracture_single_cache_friendly(paths: &mut Polygon) {
    if paths.len() == 1 {
        return;
    }
    let total_point_count: usize = paths.iter().map(|p| p.point_count() as usize).sum();
    if total_point_count > i32::MAX as usize {
        return;
    }
    let mut edges: Vec<FractureEdge> = Vec::with_capacity(total_point_count + paths.len() * 3);
    let mut sorted_paths: Vec<PathInfo> = Vec::with_capacity(paths.len());
    for (path_index, path) in paths.iter().enumerate() {
        let mut x_min = i32::MAX;
        let mut y_min = i32::MAX;
        let mut leftmost = -1;
        for (point_index, point) in path.cpoints().iter().enumerate() {
            if point.x < x_min {
                x_min = point.x;
                leftmost = point_index as i32;
            }
            if point.y < y_min {
                y_min = point.y;
            }
        }
        sorted_paths.push(PathInfo { path_or_provoking_index: path_index as i32, leftmost, x: x_min, y_or_bridge: y_min });
    }
    sort_by(&mut sorted_paths[1..], |a, b| if a.x == b.x { a.y_or_bridge < b.y_or_bridge } else { a.x < b.x });
    let mut edge_index: i32 = 0;
    let mut outline = true;
    for path_info in sorted_paths.iter_mut() {
        let points = paths[path_info.path_or_provoking_index as usize].cpoints();
        let point_count = points.len();
        let provoking_edge = edge_index;
        for i in 0..point_count - 1 {
            edges.push(FractureEdge::new(points[i], points[i + 1], edge_index + 1));
            edge_index += 1;
        }
        edges.push(FractureEdge::new(points[point_count - 1], points[0], provoking_edge));
        edge_index += 1;
        if !outline {
            path_info.path_or_provoking_index = provoking_edge;
            path_info.y_or_bridge = edge_index;
            edge_index += 3;
            edges.resize(edge_index as usize, FractureEdge::default());
        }
        outline = false;
    }
    let mut buckets = EdgeBuckets::new(paths, edges.len());
    buckets.insert(&edges, 0..paths[0].point_count() as usize);
    for info in &sorted_paths[1..] {
        if !process_hole(
            &mut edges,
            &mut buckets,
            info.path_or_provoking_index,
            info.path_or_provoking_index + info.leftmost,
            info.y_or_bridge,
        ) {
            return;
        }
    }
    paths.truncate(1);
    let new_path = &mut paths[0];
    new_path.clear();
    new_path.set_closed(true);
    let mut e = 0usize;
    while edges[e].next != 0 {
        new_path.append(edges[e].p1, false);
        e = edges[e].next as usize;
    }
    new_path.append(edges[e].p1, false);
}

impl ShapePolySet {
    pub fn fracture(&mut self, simplify: bool) {
        if simplify {
            self.simplify();
        }
        let probe = crate::geom::op_trace::start("fracture_edges", || self.total_vertices() as u64);
        for paths in &mut self.polys {
            fracture_single_cache_friendly(paths);
        }
        if let Some(probe) = probe {
            probe.finish(self.total_vertices() as u64);
        }
    }

    pub fn rebuild_holes_from_contours(&mut self) {
        let mut contours: Vec<ShapeLineChain> = self.polys.iter().flatten().cloned().collect();
        let mut parent_to_children: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        let mut child_to_parents: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for contour in &mut contours {
            contour.generate_bbox_cache();
        }
        for (i, outline) in contours.iter().enumerate() {
            for (j, candidate) in contours.iter().enumerate() {
                if i == j {
                    continue;
                }
                if outline.point_inside(candidate.cpoint(0), 0, true) {
                    parent_to_children.entry(i).or_default().insert(j);
                    child_to_parents.entry(j).or_default().insert(i);
                }
            }
        }
        let top_level_parents: Vec<usize> =
            (0..contours.len()).filter(|i| child_to_parents.get(i).is_none_or(|s| s.is_empty())).collect();
        let mut result = ShapePolySet::new();
        let ctx = RebuildContext { contours: &contours, parent_to_children: &parent_to_children, child_to_parents: &child_to_parents };
        for top_parent_id in top_level_parents {
            ctx.process(&mut result, top_parent_id, -1, &[]);
        }
        *self = result;
    }
}

struct RebuildContext<'a> {
    contours: &'a [ShapeLineChain],
    parent_to_children: &'a BTreeMap<usize, BTreeSet<usize>>,
    child_to_parents: &'a BTreeMap<usize, BTreeSet<usize>>,
}

impl RebuildContext<'_> {
    fn process(&self, result: &mut ShapePolySet, my_id: usize, parent_outline_id: i32, path: &[usize]) {
        let mut my_outline = -1;
        if path.len() % 2 == 0 {
            my_outline = result.add_outline(&self.contours[my_id]);
        } else {
            result.add_hole(&self.contours[my_id], parent_outline_id);
        }
        if let Some(children) = self.parent_to_children.get(&my_id) {
            let mut this_path = path.to_vec();
            this_path.push(my_id);
            let this_path_set: BTreeSet<usize> = this_path.iter().copied().collect();
            let empty = BTreeSet::new();
            for &child_id in children {
                if *self.child_to_parents.get(&child_id).unwrap_or(&empty) != this_path_set {
                    continue;
                }
                self.process(result, child_id, my_outline, &this_path);
            }
        }
    }
}
