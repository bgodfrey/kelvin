// Port of KiCad 10.0.8 libs/kimath/include/geometry/eda_angle.h, libs/kimath/src/trigo.cpp and libs/kimath/include/math/box2.h (the parts the font code uses).
use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::{get_rotated, get_rotated_around, rotate_point_d as rotate_d, rotate_point_d_around};
use crate::geom::{box2, V2, V2L};

pub use crate::geom::vector2d::V2D;

pub fn ki_round(value: f64) -> i32 {
    value.round() as i64 as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Angle {
    pub degrees: f64,
}

impl Angle {
    pub const ZERO: Angle = Angle { degrees: 0.0 };

    pub const fn from_degrees(degrees: f64) -> Angle {
        Angle { degrees }
    }

    fn eda(self) -> EdaAngle {
        EdaAngle::degrees(self.degrees)
    }

    pub fn is_zero(self) -> bool {
        self.degrees == 0.0
    }

    pub fn normalized(self) -> Angle {
        Angle { degrees: self.eda().normalized().as_degrees() }
    }

    pub fn sin(self) -> f64 {
        self.eda().sin()
    }

    pub fn cos(self) -> f64 {
        self.eda().cos()
    }
}

impl std::ops::Add for Angle {
    type Output = Angle;
    fn add(self, other: Angle) -> Angle {
        Angle::from_degrees(self.degrees + other.degrees)
    }
}

impl std::ops::Neg for Angle {
    type Output = Angle;
    fn neg(self) -> Angle {
        Angle::from_degrees(-self.degrees)
    }
}

pub fn rotate_point_d(mut point: V2D, angle: Angle) -> V2D {
    rotate_d(&mut point, angle.eda());
    point
}

pub fn rotate_point_d_about(mut point: V2D, centre: V2D, angle: Angle) -> V2D {
    rotate_point_d_around(&mut point, centre, angle.eda());
    point
}

pub fn rotate_point_i(point: V2, angle: Angle) -> V2 {
    get_rotated(point, angle.eda())
}

pub fn rotate_point_i_about(point: V2, centre: V2, angle: Angle) -> V2 {
    get_rotated_around(point, centre, angle.eda())
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Box2D {
    pub pos: V2D,
    pub size: V2D,
}

impl Box2D {
    pub fn width(&self) -> f64 {
        self.size.x
    }

    pub fn end(&self) -> V2D {
        V2D::new(self.pos.x + self.size.x, self.pos.y + self.size.y)
    }

    pub fn set_end(&mut self, end: V2D) {
        self.size = V2D::new(end.x - self.pos.x, end.y - self.pos.y);
    }

    pub fn offset(&mut self, offset: V2) {
        self.pos.x += f64::from(offset.x);
        self.pos.y += f64::from(offset.y);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Box2I {
    pub pos: V2,
    pub width: i64,
    pub height: i64,
}

impl Box2I {
    pub fn geom(&self) -> box2::Box2I {
        box2::Box2I::new(self.pos, V2L::new(self.width, self.height))
    }

    pub fn right(&self) -> i32 {
        self.geom().right()
    }

    pub fn bottom(&self) -> i32 {
        self.geom().bottom()
    }
}

impl From<box2::Box2I> for Box2I {
    fn from(bbox: box2::Box2I) -> Box2I {
        Box2I { pos: bbox.origin(), width: bbox.width(), height: bbox.height() }
    }
}
