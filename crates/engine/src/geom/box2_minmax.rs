// Port of KiCad 10.0.8 libs/kimath/include/math/box2_minmax.h.

use super::box2::Box2I;
use super::seg::Seg;
use super::shape_arc::ShapeArc;
use super::vector2d::V2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Box2IMinMax {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Box2IMinMax {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Box2IMinMax {
        Box2IMinMax { left, top, right, bottom }
    }

    pub const fn from_point(p: V2) -> Box2IMinMax {
        Box2IMinMax::new(p.x, p.y, p.x, p.y)
    }

    pub fn from_box(b: &Box2I) -> Box2IMinMax {
        Box2IMinMax::new(b.left(), b.top(), b.right(), b.bottom())
    }

    pub fn from_points(a: V2, b: V2) -> Box2IMinMax {
        Box2IMinMax::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
    }

    pub fn from_arc(arc: &ShapeArc) -> Box2IMinMax {
        Box2IMinMax::from_box(&arc.bbox(0))
    }

    pub fn from_seg(s: &Seg) -> Box2IMinMax {
        Box2IMinMax::from_points(s.a, s.b)
    }

    pub fn intersects(&self, o: &Box2IMinMax) -> bool {
        let left = self.left.max(o.left);
        let right = self.right.min(o.right);
        let top = self.top.max(o.top);
        let bottom = self.bottom.min(o.bottom);
        left <= right && top <= bottom
    }

    pub fn merge(&mut self, p: V2) {
        self.left = self.left.min(p.x);
        self.right = self.right.max(p.x);
        self.top = self.top.min(p.y);
        self.bottom = self.bottom.max(p.y);
    }

    pub fn center(&self) -> V2 {
        V2::new(
            ((i64::from(self.left) + i64::from(self.right)) / 2) as i32,
            ((i64::from(self.top) + i64::from(self.bottom)) / 2) as i32,
        )
    }

    pub fn diameter(&self) -> f64 {
        let dx = i64::from(self.right) - i64::from(self.left);
        let dy = i64::from(self.bottom) - i64::from(self.top);
        (dx as f64).hypot(dy as f64)
    }
}
