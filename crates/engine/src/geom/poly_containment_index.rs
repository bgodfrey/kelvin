// Port of KiCad 10.0.8 libs/kimath/include/geometry/poly_containment_index.h.

use super::rtree::RTree;
use super::seg::Seg;
use super::shape_poly_set::ShapePolySet;
use super::util::rescale;
use super::vector2d::V2;

struct Edge {
    p1: V2,
    p2: V2,
    outline_idx: i32,
}

#[derive(Default)]
pub struct PolyContainmentIndex {
    segments: Vec<Edge>,
    tree: RTree<usize, i32>,
    outline_count: i32,
}

impl PolyContainmentIndex {
    pub fn heap_bytes(&self) -> usize {
        self.segments.capacity() * std::mem::size_of::<Edge>() + self.tree.heap_bytes()
    }

    pub fn build(&mut self, poly_set: &ShapePolySet) {
        self.outline_count = poly_set.outline_count();
        for outline_idx in 0..self.outline_count {
            let outline = poly_set.coutline(outline_idx);
            let pt_count = outline.point_count();
            if pt_count < 3 {
                continue;
            }
            for j in 0..pt_count {
                let p1 = outline.cpoint(j);
                let p2 = outline.cpoint((j + 1) % pt_count);
                let idx = self.segments.len();
                self.segments.push(Edge { p1, p2, outline_idx });
                self.tree.insert([p1.x.min(p2.x), p1.y.min(p2.y)], [p1.x.max(p2.x), p1.y.max(p2.y)], idx);
            }
        }
    }

    pub fn contains(&self, pt: V2, accuracy: i32) -> bool {
        if self.segments.is_empty() {
            return false;
        }
        let mut crossings = vec![0i32; self.outline_count as usize];
        self.tree.search([pt.x, pt.y], [i32::MAX, pt.y], |idx| {
            let seg = &self.segments[idx];
            let (p1, p2) = (seg.p1, seg.p2);
            if (p1.y >= pt.y) == (p2.y >= pt.y) {
                return true;
            }
            let diff = p2 - p1;
            let d = rescale(diff.x, pt.y.wrapping_sub(p1.y), diff.y);
            if pt.x.wrapping_sub(p1.x) < d {
                crossings[seg.outline_idx as usize] += 1;
            }
            true
        });
        if crossings.iter().any(|c| c & 1 != 0) {
            return true;
        }
        if accuracy > 1 {
            let edge_min = [pt.x.wrapping_sub(accuracy), pt.y.wrapping_sub(accuracy)];
            let edge_max = [pt.x.wrapping_add(accuracy), pt.y.wrapping_add(accuracy)];
            let accuracy_sq = i64::from(accuracy) * i64::from(accuracy);
            let mut on_edge = false;
            self.tree.search(edge_min, edge_max, |idx| {
                let seg = &self.segments[idx];
                if Seg::new(seg.p1, seg.p2).squared_distance(pt) <= accuracy_sq {
                    on_edge = true;
                    return false;
                }
                true
            });
            return on_edge;
        }
        false
    }
}
