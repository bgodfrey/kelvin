// Port of KiCad 10.0.8 libs/kimath/include/geometry/eda_angle.h and libs/kimath/src/trigo.cpp.

use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::{trigo, V2, V2D};

use super::units::ki_round;

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct EdaAngle(pub f64);

pub const ANGLE_0: EdaAngle = EdaAngle(0.0);
pub const ANGLE_45: EdaAngle = EdaAngle(45.0);
pub const ANGLE_90: EdaAngle = EdaAngle(90.0);
pub const ANGLE_180: EdaAngle = EdaAngle(180.0);
pub const ANGLE_270: EdaAngle = EdaAngle(270.0);
pub const ANGLE_360: EdaAngle = EdaAngle(360.0);

const DEGREES_TO_RADIANS: f64 = std::f64::consts::PI / 180.0;

impl EdaAngle {
    pub fn from_radians(radians: f64) -> EdaAngle {
        EdaAngle(radians / DEGREES_TO_RADIANS)
    }

    pub fn from_vector(x: f64, y: f64) -> EdaAngle {
        EdaAngle(GeomAngle::from_vector_d(V2D::new(x, y)).as_degrees())
    }

    fn geom(self) -> GeomAngle {
        GeomAngle::degrees(self.0)
    }

    pub fn degrees(self) -> f64 {
        self.0
    }

    pub fn as_radians(self) -> f64 {
        self.0 * DEGREES_TO_RADIANS
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0.0
    }

    pub fn is_cardinal(self) -> bool {
        let n = self.normalized().0;
        n == 0.0 || n == 90.0 || n == 180.0 || n == 270.0
    }

    pub fn normalize(&mut self) -> EdaAngle {
        self.0 = self.geom().normalize().as_degrees();
        *self
    }

    pub fn normalized(self) -> EdaAngle {
        let mut angle = self;
        angle.normalize()
    }

    pub fn normalize180(&mut self) -> EdaAngle {
        self.0 = self.geom().normalize180().as_degrees();
        *self
    }

    pub fn normalize720(&mut self) -> EdaAngle {
        self.0 = self.geom().normalize720().as_degrees();
        *self
    }

    pub fn sin(self) -> f64 {
        self.geom().sin()
    }

    pub fn cos(self) -> f64 {
        self.geom().cos()
    }
}

impl std::ops::Add for EdaAngle {
    type Output = EdaAngle;
    fn add(self, other: EdaAngle) -> EdaAngle {
        EdaAngle(self.0 + other.0)
    }
}

impl std::ops::Sub for EdaAngle {
    type Output = EdaAngle;
    fn sub(self, other: EdaAngle) -> EdaAngle {
        EdaAngle(self.0 - other.0)
    }
}

impl std::ops::Neg for EdaAngle {
    type Output = EdaAngle;
    fn neg(self) -> EdaAngle {
        EdaAngle(-self.0)
    }
}

pub fn rotate_point(point: V2, angle: EdaAngle) -> V2 {
    trigo::get_rotated(point, angle.geom())
}

pub fn rotate_point_about(point: V2, centre: V2, angle: EdaAngle) -> V2 {
    rotate_point(point - centre, angle) + centre
}

pub fn calc_arc_center_f64(start: (f64, f64), mid: (f64, f64), end: (f64, f64)) -> (f64, f64) {
    let point = |(x, y): (f64, f64)| V2D::new(x, y);
    let center = trigo::calc_arc_center_d(point(start), point(mid), point(end));
    (center.x, center.y)
}

pub fn calc_arc_center(start: V2, mid: V2, end: V2) -> V2 {
    let f = |p: V2| (f64::from(p.x), f64::from(p.y));
    let (x, y) = calc_arc_center_f64(f(start), f(mid), f(end));
    let lo = f64::from(i32::MIN + 100);
    let hi = f64::from(i32::MAX - 100);
    V2 { x: ki_round(x.clamp(lo, hi)), y: ki_round(y.clamp(lo, hi)) }
}

pub fn euclidean_norm(x: f64, y: f64) -> f64 {
    V2D::new(x, y).euclidean_norm()
}
