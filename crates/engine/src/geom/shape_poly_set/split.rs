// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_poly_set.cpp (outline splitting before Simplify and triangulation).

use super::ShapePolySet;
use crate::geom::rtree::RTree;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::stl_sort;
use crate::geom::util::rescale;
use crate::geom::vector2d::V2;

fn ring(outline: &ShapeLineChain, start: usize, size: usize) -> ShapeLineChain {
    let count = outline.point_count() as usize;
    let mut chain = ShapeLineChain::new();
    chain.reserve_points(size);
    for i in 0..size {
        chain.append(outline.cpoint(((start + i) % count) as i32), false);
    }
    chain.set_closed(true);
    chain
}

struct RingAreas<'a> {
    outline: &'a ShapeLineChain,
    count: usize,
    prefix: Vec<f64>,
}

impl RingAreas<'_> {
    fn ring_term(&mut self, from: usize, to: usize) -> f64 {
        let count = self.count;
        if self.prefix.is_empty() {
            self.prefix = vec![0.0; count + 1];
            for ii in 0..count {
                let a = self.outline.cpoint(ii as i32);
                let b = self.outline.cpoint(((ii + 1) % count) as i32);
                self.prefix[ii + 1] = self.prefix[ii] + (f64::from(a.x) + f64::from(b.x)) * (f64::from(a.y) - f64::from(b.y));
            }
        }
        let term = if from <= to {
            self.prefix[to] - self.prefix[from]
        } else {
            self.prefix[count] - self.prefix[from] + self.prefix[to]
        };
        let last = self.outline.cpoint(to as i32);
        let first = self.outline.cpoint(from as i32);
        term + (f64::from(last.x) + f64::from(first.x)) * (f64::from(last.y) - f64::from(first.y))
    }

    fn ring_size(&self, from: usize, to: usize) -> usize {
        if from <= to { to - from + 1 } else { self.count - from + to + 1 }
    }

    fn splittable(&mut self, vert_idx: usize, seg_idx: usize) -> bool {
        let start = (seg_idx + 1) % self.count;
        if self.ring_size(start, vert_idx) < 3 || self.ring_size(vert_idx, seg_idx) < 3 {
            return false;
        }
        let sign = self.ring_term(0, self.count - 1) > 0.0;
        let term1 = self.ring_term(start, vert_idx);
        let term2 = self.ring_term(vert_idx, seg_idx);
        term1 != 0.0 && term2 != 0.0 && (term1 > 0.0) == sign && (term2 > 0.0) == sign
    }

    fn is_pinch(&mut self, vert_idx: usize, seg_idx: usize) -> bool {
        let pt = self.outline.cpoint(vert_idx as i32);
        let a = self.outline.cpoint(seg_idx as i32);
        let b = self.outline.cpoint(((seg_idx + 1) % self.count) as i32);
        pt != a && pt != b && Seg::new(a, b).squared_distance(pt) == 0 && self.splittable(vert_idx, seg_idx)
    }
}

struct BoxGrid {
    x0: i64,
    y0: i64,
    cell: i64,
    side: i64,
}

impl BoxGrid {
    fn cells(&self, b: &[i32; 4]) -> (i64, i64, i64, i64) {
        let at = |v: i32, origin: i64| (i64::from(v) - origin) / self.cell;
        (at(b[0], self.x0), at(b[1], self.y0), at(b[2], self.x0), at(b[3], self.y0))
    }

    fn registrations(&self, boxes: &[[i32; 4]]) -> usize {
        boxes.iter().map(|b| self.cells(b)).map(|(x0, y0, x1, y1)| ((x1 - x0 + 1) * (y1 - y0 + 1)) as usize).sum()
    }
}

fn overlapping_pairs(boxes: &[[i32; 4]], mut visit: impl FnMut(usize, usize) -> bool) -> bool {
    let Some(first) = boxes.first() else {
        return false;
    };
    let bounds = boxes.iter().fold(*first, |c, b| [c[0].min(b[0]), c[1].min(b[1]), c[2].max(b[2]), c[3].max(b[3])]);
    let extent = (i64::from(bounds[2]) - i64::from(bounds[0])).max(i64::from(bounds[3]) - i64::from(bounds[1])) + 1;
    let mut side = ((boxes.len() as f64).sqrt() as i64).max(1);
    let grid = loop {
        let grid = BoxGrid { x0: i64::from(bounds[0]), y0: i64::from(bounds[1]), cell: (extent + side - 1) / side, side };
        if side == 1 || grid.registrations(boxes) <= 8 * boxes.len() {
            break grid;
        }
        side = (side / 2).max(1);
    };
    let cell_count = (grid.side * grid.side) as usize;
    let mut start = vec![0u32; cell_count + 1];
    for b in boxes {
        let (x0, y0, x1, y1) = grid.cells(b);
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                start[(cy * grid.side + cx) as usize + 1] += 1;
            }
        }
    }
    for c in 0..cell_count {
        start[c + 1] += start[c];
    }
    let mut fill = start.clone();
    let mut members = vec![0u32; start[cell_count] as usize];
    for (i, b) in boxes.iter().enumerate() {
        let (x0, y0, x1, y1) = grid.cells(b);
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                let c = (cy * grid.side + cx) as usize;
                members[fill[c] as usize] = i as u32;
                fill[c] += 1;
            }
        }
    }
    for c in 0..cell_count {
        let list = &members[start[c] as usize..start[c + 1] as usize];
        for (at, &i) in list.iter().enumerate() {
            let a = boxes[i as usize];
            for &j in &list[at + 1..] {
                let b = boxes[j as usize];
                if b[2] < a[0] || b[0] > a[2] || b[3] < a[1] || b[1] > a[3] {
                    continue;
                }
                let (cx, cy, _, _) = grid.cells(&[a[0].max(b[0]), a[1].max(b[1]), 0, 0]);
                if (cy * grid.side + cx) as usize != c {
                    continue;
                }
                if visit(i as usize, j as usize) {
                    return true;
                }
            }
        }
    }
    false
}

fn vertices_in_segment_boxes(pts: &[V2], mut visit: impl FnMut(usize, usize) -> bool) -> bool {
    let count = pts.len();
    let mut by_x: Vec<(i32, u32)> = pts.iter().enumerate().map(|(i, p)| (p.x, i as u32)).collect();
    let mut by_y: Vec<(i32, u32)> = pts.iter().enumerate().map(|(i, p)| (p.y, i as u32)).collect();
    by_x.sort_unstable();
    by_y.sort_unstable();
    for seg_idx in 0..count {
        let [min_x, min_y, max_x, max_y] = segment_box(pts[seg_idx], pts[(seg_idx + 1) % count]);
        let narrow_x = (i64::from(max_x) - i64::from(min_x)) <= (i64::from(max_y) - i64::from(min_y));
        let (order, low, high) = if narrow_x { (&by_x, min_x, max_x) } else { (&by_y, min_y, max_y) };
        let start = order.partition_point(|&(key, _)| key < low);
        for &(key, vert_idx) in &order[start..] {
            if key > high {
                break;
            }
            let p = pts[vert_idx as usize];
            if p.x < min_x || p.x > max_x || p.y < min_y || p.y > max_y {
                continue;
            }
            if visit(seg_idx, vert_idx as usize) {
                return true;
            }
        }
    }
    false
}

fn segment_box(a: V2, b: V2) -> [i32; 4] {
    [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)]
}

const RTREE_THRESHOLD: usize = 32;

fn find_pinch(outline: &ShapeLineChain) -> Option<(usize, usize)> {
    let count = outline.point_count() as usize;
    let mut areas = RingAreas { outline, count, prefix: Vec::new() };
    if count < RTREE_THRESHOLD {
        for vert_idx in 0..count {
            let prev_seg = (vert_idx + count - 1) % count;
            for seg_idx in 0..count {
                if seg_idx == prev_seg || seg_idx == vert_idx {
                    continue;
                }
                if areas.is_pinch(vert_idx, seg_idx) {
                    return Some((seg_idx, vert_idx));
                }
            }
        }
        return None;
    }
    let any_pinch = vertices_in_segment_boxes(outline.cpoints(), |seg_idx, vert_idx| {
        seg_idx != (vert_idx + count - 1) % count && seg_idx != vert_idx && areas.is_pinch(vert_idx, seg_idx)
    });
    if !any_pinch {
        return None;
    }
    let mut rtree: RTree<usize, i32> = RTree::new();
    for i in 0..count {
        let a = outline.cpoint(i as i32);
        let b = outline.cpoint(((i + 1) % count) as i32);
        rtree.insert([a.x.min(b.x), a.y.min(b.y)], [a.x.max(b.x), a.y.max(b.y)], i);
    }
    for vert_idx in 0..count {
        let pt = outline.cpoint(vert_idx as i32);
        let prev_seg = (vert_idx + count - 1) % count;
        let mut found = None;
        rtree.search([pt.x, pt.y], [pt.x, pt.y], |seg_idx| {
            if seg_idx == prev_seg || seg_idx == vert_idx {
                return true;
            }
            if areas.is_pinch(vert_idx, seg_idx) {
                found = Some((seg_idx, vert_idx));
                return false;
            }
            true
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

struct CrossingChain<'a> {
    points: &'a [V2],
    y0: i64,
    step: i64,
    starts: Vec<u32>,
    edges: Vec<u32>,
}

impl<'a> CrossingChain<'a> {
    fn new(chain: &'a ShapeLineChain) -> CrossingChain<'a> {
        let points = if chain.is_closed() && chain.point_count() >= 3 { chain.cpoints() } else { &[] };
        let count = points.len();
        let (low, high) = points.iter().fold((i64::MAX, i64::MIN), |(lo, hi), p| (lo.min(i64::from(p.y)), hi.max(i64::from(p.y))));
        let bucket_spans = |step: i64| {
            (0..count).filter_map(move |i| {
                let (y1, y2) = (i64::from(points[i].y), i64::from(points[if i + 1 == count { 0 } else { i + 1 }].y));
                (y1 != y2).then(|| (i as u32, ((y1.min(y2) - low) / step) as usize, ((y1.max(y2) - low) / step) as usize))
            })
        };
        let mut bucket_count = (count / 8).max(1);
        let mut step;
        loop {
            step = high.saturating_sub(low).max(0) / bucket_count as i64 + 1;
            let entries: usize = bucket_spans(step).map(|(_, first, last)| last - first + 1).sum();
            if entries <= 8 * count + 64 || bucket_count == 1 {
                break;
            }
            bucket_count /= 2;
        }
        let mut starts = vec![0u32; bucket_count + 2];
        for (_, first, last) in bucket_spans(step) {
            starts[first + 2..=last + 2].iter_mut().for_each(|start| *start += 1);
        }
        for bucket in 2..starts.len() {
            starts[bucket] += starts[bucket - 1];
        }
        let mut edges = vec![0; starts[bucket_count + 1] as usize];
        for (edge, first, last) in bucket_spans(step) {
            for next in &mut starts[first + 1..=last + 1] {
                edges[*next as usize] = edge;
                *next += 1;
            }
        }
        starts.pop();
        CrossingChain { points, y0: low, step, starts, edges }
    }

    fn point_inside(&self, pt: V2) -> bool {
        let y = i64::from(pt.y);
        if y < self.y0 {
            return false;
        }
        let bucket = ((y - self.y0) / self.step) as usize;
        let Some(&[from, to]) = self.starts.get(bucket..bucket + 2).and_then(|span| span.first_chunk()) else {
            return false;
        };
        let count = self.points.len();
        let mut inside = false;
        for &i in &self.edges[from as usize..to as usize] {
            let i = i as usize;
            let p1 = self.points[i];
            let p2 = self.points[if i + 1 == count { 0 } else { i + 1 }];
            let diff = p2 - p1;
            if ((p1.y >= pt.y) != (p2.y >= pt.y)) && (pt.x.wrapping_sub(p1.x) < rescale(diff.x, pt.y.wrapping_sub(p1.y), diff.y)) {
                inside = !inside;
            }
        }
        inside
    }
}

struct CrossingIndex<'a>(Vec<CrossingChain<'a>>);

impl<'a> CrossingIndex<'a> {
    fn new(set: &'a ShapePolySet) -> CrossingIndex<'a> {
        CrossingIndex(set.polys.iter().map(|polygon| CrossingChain::new(&polygon[0])).collect())
    }

    fn point_inside(&self, pt: V2) -> bool {
        self.0.iter().any(|chain| chain.point_inside(pt))
    }
}

fn is_exterior_waist(index: &CrossingIndex, seg_a: &Seg, seg_b: &Seg) -> bool {
    let da = seg_a.b - seg_a.a;
    let axis = if da.x.wrapping_abs() >= da.y.wrapping_abs() { 0 } else { 1 };
    let mut pts = [seg_a.a, seg_a.b, seg_b.a, seg_b.b];
    stl_sort::sort_by(&mut pts, |p, q| {
        if axis == 0 { p.x < q.x || (p.x == q.x && p.y < q.y) } else { p.y < q.y || (p.y == q.y && p.x < q.x) }
    });
    let s = pts[1];
    let e = pts[2];
    let midpoint = (s + e) / 2.0;
    let seg_dir = e - s;
    if seg_dir.euclidean_norm() > 25 {
        let perp = seg_dir.perpendicular().resize(10);
        let side1 = index.point_inside(midpoint + perp);
        let side2 = index.point_inside(midpoint - perp);
        if !side1 && !side2 {
            return true;
        }
    }
    false
}

impl ShapePolySet {
    fn find_exterior_waist(&self, outline: &ShapeLineChain) -> Option<(usize, usize)> {
        let count = outline.point_count() as usize;
        let seg_at = |i: usize| (outline.cpoint(i as i32), outline.cpoint(((i + 1) % count) as i32));
        let index = std::cell::OnceCell::new();
        let is_waist = |i: usize, j: usize| {
            if j == i || j == (i + 1) % count || j == (i + count - 1) % count {
                return false;
            }
            let ((a, b), (oa, ob)) = (seg_at(i), seg_at(j));
            if (oa == a && ob == b) || (oa == b && ob == a) {
                return false;
            }
            let (seg, other) = (Seg::new(a, b), Seg::new(oa, ob));
            seg.approx_collinear(&other, 10) && is_exterior_waist(index.get_or_init(|| CrossingIndex::new(self)), &seg, &other)
        };
        let boxes: Vec<[i32; 4]> = (0..count).map(|i| segment_box(seg_at(i).0, seg_at(i).1)).collect();
        if !overlapping_pairs(&boxes, |i, j| is_waist(i, j) || is_waist(j, i)) {
            return None;
        }
        let mut rtree: RTree<usize, i64> = RTree::new();
        for i in 0..count {
            let (a, b) = seg_at(i);
            rtree.insert([i64::from(a.x.min(b.x)), i64::from(a.y.min(b.y))], [i64::from(a.x.max(b.x)), i64::from(a.y.max(b.y))], i);
        }
        for i in 0..count {
            let (a, b) = seg_at(i);
            let mut found = None;
            rtree.search([i64::from(a.x.min(b.x)), i64::from(a.y.min(b.y))], [i64::from(a.x.max(b.x)), i64::from(a.y.max(b.y))], |j| {
                if is_waist(i, j) {
                    found = Some((i, j));
                    return false;
                }
                true
            });
            if found.is_some() {
                return found;
            }
        }
        None
    }

    pub(super) fn split_collinear_outlines(&mut self) {
        let mut poly_idx = 0;
        while poly_idx < self.polys.len() {
            loop {
                let outline = &self.polys[poly_idx][0];
                let Some((seg_a, seg_b)) = self.find_exterior_waist(outline) else {
                    break;
                };
                let count = outline.point_count() as usize;
                let a0 = seg_a;
                let a1 = (seg_a + 1) % count;
                let b0 = seg_b;
                let b1 = (seg_b + 1) % count;
                let size1 = if a1 <= b0 { b0 - a1 + 1 } else { count - a1 + b0 + 1 };
                let size2 = if b1 <= a0 { a0 - b1 + 1 } else { count - b1 + a0 + 1 };
                let lc1 = ring(outline, a1, size1);
                let lc2 = ring(outline, b1, size2);
                self.polys[poly_idx][0] = lc1;
                self.polys.push(vec![lc2]);
            }
            poly_idx += 1;
        }
    }

    pub(super) fn split_self_touching_outlines(&mut self) {
        let mut poly_idx = 0;
        while poly_idx < self.polys.len() {
            loop {
                let outline = &self.polys[poly_idx][0];
                let count = outline.point_count() as usize;
                if count < 4 {
                    break;
                }
                let Some((insert_seg_idx, insert_vert_idx)) = find_pinch(outline) else {
                    break;
                };
                let areas = RingAreas { outline, count, prefix: Vec::new() };
                let split_start1 = (insert_seg_idx + 1) % count;
                let size1 = areas.ring_size(split_start1, insert_vert_idx);
                let size2 = areas.ring_size(insert_vert_idx, insert_seg_idx);
                let poly1 = ring(outline, split_start1, size1);
                let poly2 = ring(outline, insert_vert_idx, size2);
                self.polys[poly_idx][0] = poly1;
                self.polys.push(vec![poly2]);
            }
            poly_idx += 1;
        }
    }
}
