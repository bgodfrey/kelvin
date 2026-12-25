// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape_index.h.

use super::box2::Box2I;
use super::rtree::RTree;
use super::shape::ShapeRef;

pub struct ShapeIndex<T: Copy + PartialEq> {
    tree: RTree<T, i32>,
}

impl<T: Copy + PartialEq> Default for ShapeIndex<T> {
    fn default() -> ShapeIndex<T> {
        ShapeIndex { tree: RTree::new() }
    }
}

fn corners(bbox: &Box2I) -> ([i32; 2], [i32; 2]) {
    ([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()])
}

fn corners_gap(a_min: &[i32; 2], a_max: &[i32; 2], b_min: &[i32; 2], b_max: &[i32; 2]) -> i64 {
    (0..2).map(|axis| (i64::from(b_min[axis]) - i64::from(a_max[axis])).max(i64::from(a_min[axis]) - i64::from(b_max[axis]))).fold(0, i64::max)
}

pub fn box_gap(a: &Box2I, b: &Box2I) -> i64 {
    let ((a_min, a_max), (b_min, b_max)) = (corners(a), corners(b));
    corners_gap(&a_min, &a_max, &b_min, &b_max)
}

impl<T: Copy + PartialEq> ShapeIndex<T> {
    pub fn add(&mut self, shape: T, bbox: &Box2I) {
        let (min, max) = corners(bbox);
        self.tree.insert(min, max, shape);
    }

    pub fn remove(&mut self, shape: T, bbox: &Box2I) {
        let (min, max) = corners(bbox);
        self.tree.remove(min, max, shape);
    }

    pub fn remove_all(&mut self) {
        self.tree.remove_all();
    }

    pub fn query(&self, shape: &ShapeRef<'_>, min_distance: i32, mut visitor: impl FnMut(T, i64) -> bool) -> i32 {
        let bbox = shape.bbox(0);
        let (near_min, near_max) = corners(&bbox);
        let (min, max) = corners(&bbox.inflated_by(min_distance));
        self.tree.search_boxes(min, max, |item, item_min, item_max| visitor(item, corners_gap(&near_min, &near_max, item_min, item_max)))
    }
}
