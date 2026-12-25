// Port of KiCad 10.0.8 libs/kimath/include/geometry/line.h and src/geometry/line.cpp.

use super::seg::Seg;
use super::util::rescale_l;
use super::vector2d::{V2, V2L};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    seg: Seg,
}

pub(crate) fn nearest_point_on_line(seg: &Seg, p: V2, clamp_to_start: bool) -> V2 {
    let d = V2L::new(i64::from(seg.b.x) - i64::from(seg.a.x), i64::from(seg.b.y) - i64::from(seg.a.y));
    let l_squared = d.x * d.x + d.y * d.y;
    if l_squared == 0 {
        return seg.a;
    }
    let t = d.dot(V2L::from(p - seg.a));
    if clamp_to_start && t < 0 {
        return seg.a;
    }
    let xp = rescale_l(t, d.x, l_squared);
    let yp = rescale_l(t, d.y, l_squared);
    V2L::new(i64::from(seg.a.x) + xp, i64::from(seg.a.y) + yp).to_v2()
}

impl Line {
    pub fn from_seg(seg: Seg) -> Line {
        Line { seg }
    }

    pub fn new(start: V2, end: V2) -> Line {
        Line { seg: Seg::new(start, end) }
    }

    pub fn get_contained_seg(&self) -> &Seg {
        &self.seg
    }

    pub fn intersect_seg(&self, seg: &Seg) -> Option<V2> {
        let intersection = seg.intersect(&self.seg, false, true)?;
        if seg.contains(intersection) { Some(intersection) } else { None }
    }

    pub fn intersect_line(&self, other: &Line) -> Option<V2> {
        other.seg.intersect(&self.seg, false, true)
    }

    pub fn distance(&self, p: V2) -> i32 {
        self.seg.line_distance(p, false)
    }

    pub fn nearest_point(&self, p: V2) -> V2 {
        nearest_point_on_line(&self.seg, p, false)
    }
}
