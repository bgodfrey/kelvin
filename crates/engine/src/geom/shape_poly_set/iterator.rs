// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape_poly_set.h (ITERATOR_TEMPLATE, SEGMENT_ITERATOR_TEMPLATE).

use super::{ShapePolySet, VertexIndex};
use crate::geom::seg::Seg;
use crate::geom::vector2d::V2;

#[derive(Clone, Copy, Debug)]
pub struct PolyIterator {
    current_polygon: i32,
    current_contour: i32,
    current_vertex: i32,
    last_polygon: i32,
    iterate_holes: bool,
}

impl PolyIterator {
    pub fn is_end_contour(&self, poly: &ShapePolySet) -> bool {
        self.current_vertex + 1
            == poly.cpolygon(self.current_polygon)[self.current_contour as usize].point_count()
    }

    pub fn valid(&self, poly: &ShapePolySet) -> bool {
        if self.current_polygon < self.last_polygon {
            return true;
        }
        if self.current_polygon != poly.outline_count() - 1 {
            return false;
        }
        let current_polygon = poly.cpolygon(self.current_polygon);
        i64::from(self.current_contour) < current_polygon.len() as i64 - 1
            || self.current_vertex < current_polygon[self.current_contour as usize].point_count()
    }

    pub fn advance(&mut self, poly: &ShapePolySet) {
        self.current_vertex += 1;
        if self.iterate_holes {
            if self.current_vertex
                >= poly.cpolygon(self.current_polygon)[self.current_contour as usize].point_count()
            {
                self.current_vertex = 0;
                self.current_contour += 1;
                let total_contours = poly.cpolygon(self.current_polygon).len() as i32;
                if self.current_contour >= total_contours {
                    self.current_contour = 0;
                    self.current_polygon += 1;
                }
            }
        } else if self.current_vertex >= poly.cpolygon(self.current_polygon)[0].point_count() {
            self.current_vertex = 0;
            self.current_polygon += 1;
        }
    }

    pub fn get(&self, poly: &ShapePolySet) -> V2 {
        poly.cpolygon(self.current_polygon)[self.current_contour as usize].cpoint(self.current_vertex)
    }

    pub fn get_index(&self) -> VertexIndex {
        VertexIndex { polygon: self.current_polygon, contour: self.current_contour, vertex: self.current_vertex }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SegmentIterator {
    current_polygon: i32,
    current_contour: i32,
    current_segment: i32,
    last_polygon: i32,
    iterate_holes: bool,
}

impl SegmentIterator {
    pub fn valid(&self) -> bool {
        self.current_polygon <= self.last_polygon
    }

    pub fn advance(&mut self, poly: &ShapePolySet) {
        self.current_segment += 1;
        if self.iterate_holes {
            let last = poly.cpolygon(self.current_polygon)[self.current_contour as usize].segment_count();
            if self.current_segment >= last {
                self.current_segment = 0;
                self.current_contour += 1;
                let total_contours = poly.cpolygon(self.current_polygon).len() as i32;
                if self.current_contour >= total_contours {
                    self.current_contour = 0;
                    self.current_polygon += 1;
                }
            }
        } else {
            let last = poly.cpolygon(self.current_polygon)[0].segment_count();
            if self.current_segment >= last {
                self.current_segment = 0;
                self.current_polygon += 1;
            }
        }
    }

    pub fn get(&self, poly: &ShapePolySet) -> Seg {
        poly.cpolygon(self.current_polygon)[self.current_contour as usize].segment(self.current_segment)
    }

    pub fn get_index(&self) -> VertexIndex {
        VertexIndex { polygon: self.current_polygon, contour: self.current_contour, vertex: self.current_segment }
    }

}

impl ShapePolySet {
    pub fn citerate_range(&self, first: i32, last: i32, iterate_holes: bool) -> PolyIterator {
        PolyIterator {
            current_polygon: first,
            last_polygon: if last < 0 { self.outline_count() - 1 } else { last },
            current_contour: 0,
            current_vertex: 0,
            iterate_holes,
        }
    }

    pub fn citerate_with_holes(&self) -> PolyIterator {
        self.citerate_range(0, self.outline_count() - 1, true)
    }

    pub fn citerate_segments_range(&self, first: i32, last: i32, iterate_holes: bool) -> SegmentIterator {
        SegmentIterator {
            current_polygon: first,
            last_polygon: if last < 0 { self.outline_count() - 1 } else { last },
            current_contour: 0,
            current_segment: 0,
            iterate_holes,
        }
    }

    pub fn citerate_segments(&self) -> SegmentIterator {
        self.citerate_segments_range(0, self.outline_count() - 1, false)
    }

    pub fn citerate_segments_with_holes(&self) -> SegmentIterator {
        self.citerate_segments_range(0, self.outline_count() - 1, true)
    }

    pub fn citerate_segments_with_holes_outline(&self, outline: i32) -> SegmentIterator {
        self.citerate_segments_range(outline, outline, true)
    }
}
