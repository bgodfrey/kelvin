// Port of KiCad 10.0.8 libs/kimath/include/geometry/eda_angle.h and src/geometry/eda_angle.cpp.

use std::f64::consts::{FRAC_1_SQRT_2, PI};
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use super::util::{equals, ki_round};
use super::vector2d::{V2, V2D};

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct EdaAngle {
    value: f64,
}

pub const DEGREES_TO_RADIANS: f64 = PI / 180.0;

pub const ANGLE_HORIZONTAL: EdaAngle = EdaAngle::degrees(0.0);
pub const ANGLE_VERTICAL: EdaAngle = EdaAngle::degrees(90.0);
pub const FULL_CIRCLE: EdaAngle = EdaAngle::degrees(360.0);
pub const ANGLE_0: EdaAngle = EdaAngle::degrees(0.0);
pub const ANGLE_45: EdaAngle = EdaAngle::degrees(45.0);
pub const ANGLE_90: EdaAngle = EdaAngle::degrees(90.0);
pub const ANGLE_135: EdaAngle = EdaAngle::degrees(135.0);
pub const ANGLE_180: EdaAngle = EdaAngle::degrees(180.0);
pub const ANGLE_270: EdaAngle = EdaAngle::degrees(270.0);
pub const ANGLE_360: EdaAngle = EdaAngle::degrees(360.0);

const UNWOUND: f64 = 360_000.0;

pub fn unwound(degrees: f64) -> f64 {
    if degrees.is_infinite() {
        0.0
    } else if degrees.abs() > UNWOUND {
        degrees % 360.0 + 360.0_f64.copysign(degrees)
    } else {
        degrees
    }
}

impl EdaAngle {
    pub const fn degrees(value: f64) -> EdaAngle {
        EdaAngle { value }
    }

    pub fn radians(value: f64) -> EdaAngle {
        EdaAngle { value: value / DEGREES_TO_RADIANS }
    }

    pub fn tenths(value: f64) -> EdaAngle {
        EdaAngle { value: value / 10.0 }
    }

    pub fn from_vector_d(v: V2D) -> EdaAngle {
        let value = if v.x == 0.0 && v.y == 0.0 {
            0.0
        } else if v.y == 0.0 {
            if v.x >= 0.0 { 0.0 } else { -180.0 }
        } else if v.x == 0.0 {
            if v.y >= 0.0 { 90.0 } else { -90.0 }
        } else if v.x == v.y {
            if v.x >= 0.0 { 45.0 } else { -180.0 + 45.0 }
        } else if v.x == -v.y {
            if v.x >= 0.0 { -45.0 } else { 180.0 - 45.0 }
        } else {
            return EdaAngle::radians(v.y.atan2(v.x));
        };
        EdaAngle { value }
    }

    pub fn from_vector(v: V2) -> EdaAngle {
        EdaAngle::from_vector_d(v.to_v2d())
    }

    pub fn as_degrees(self) -> f64 {
        self.value
    }

    pub fn as_tenths_of_a_degree(self) -> i32 {
        ki_round(self.value * 10.0)
    }

    pub fn as_radians(self) -> f64 {
        self.value * DEGREES_TO_RADIANS
    }

    pub fn is_cardinal(self) -> bool {
        let mut test = unwound(self.value);
        while test < 0.0 {
            test += 90.0;
        }
        while test >= 90.0 {
            test -= 90.0;
        }
        test == 0.0
    }

    pub fn is_cardinal90(self) -> bool {
        let mut test = unwound(self.value.abs());
        while test >= 180.0 {
            test -= 180.0;
        }
        test == 90.0
    }

    pub fn is_zero(self) -> bool {
        self.value == 0.0
    }

    pub fn is_horizontal(self) -> bool {
        self.value == 0.0 || self.value == 180.0
    }

    pub fn is_vertical(self) -> bool {
        self.value == 90.0 || self.value == 270.0
    }

    pub fn is_parallel_to(self, angle: EdaAngle) -> bool {
        let mut this_normalized = self.normalized90();
        if equals(this_normalized.value, -90.0) {
            this_normalized = EdaAngle::degrees(90.0);
        }
        let mut angle = angle.normalized90();
        if equals(angle.value, -90.0) {
            angle = EdaAngle::degrees(90.0);
        }
        equals(this_normalized.value, angle.value)
    }

    pub fn invert(self) -> EdaAngle {
        EdaAngle::degrees(-self.value)
    }

    pub fn sin(self) -> f64 {
        let test = self.normalized();
        let v = test.value;
        if v == 0.0 || v == 180.0 {
            0.0
        } else if v == 45.0 || v == 135.0 {
            FRAC_1_SQRT_2
        } else if v == 225.0 || v == 315.0 {
            -FRAC_1_SQRT_2
        } else if v == 90.0 {
            1.0
        } else if v == 270.0 {
            -1.0
        } else {
            self.as_radians().sin()
        }
    }

    pub fn cos(self) -> f64 {
        let test = self.normalized();
        let v = test.value;
        if v == 0.0 {
            1.0
        } else if v == 180.0 {
            -1.0
        } else if v == 90.0 || v == 270.0 {
            0.0
        } else if v == 45.0 || v == 315.0 {
            FRAC_1_SQRT_2
        } else if v == 135.0 || v == 225.0 {
            -FRAC_1_SQRT_2
        } else {
            self.as_radians().cos()
        }
    }

    pub fn tan(self) -> f64 {
        self.as_radians().tan()
    }

    pub fn arccos(x: f64) -> EdaAngle {
        EdaAngle::radians(x.acos())
    }

    pub fn normalize(&mut self) -> EdaAngle {
        self.value = unwound(self.value);
        while self.value < -0.0 {
            self.value += 360.0;
        }
        while self.value >= 360.0 {
            self.value -= 360.0;
        }
        *self
    }

    pub fn normalized(self) -> EdaAngle {
        let mut r = self;
        r.normalize()
    }

    pub fn normalize_negative(&mut self) -> EdaAngle {
        self.value = unwound(self.value);
        while self.value <= -360.0 {
            self.value += 360.0;
        }
        while self.value > 0.0 {
            self.value -= 360.0;
        }
        *self
    }

    pub fn normalize90(&mut self) -> EdaAngle {
        self.value = unwound(self.value);
        while self.value < -90.0 {
            self.value += 180.0;
        }
        while self.value > 90.0 {
            self.value -= 180.0;
        }
        *self
    }

    pub fn normalized90(self) -> EdaAngle {
        let mut r = self;
        r.normalize90()
    }

    pub fn normalize180(&mut self) -> EdaAngle {
        self.value = unwound(self.value);
        while self.value <= -180.0 {
            self.value += 360.0;
        }
        while self.value > 180.0 {
            self.value -= 360.0;
        }
        *self
    }

    pub fn normalized180(self) -> EdaAngle {
        let mut r = self;
        r.normalize180()
    }

    pub fn normalize720(&mut self) -> EdaAngle {
        self.value = unwound(self.value);
        while self.value < -360.0 {
            self.value += 360.0;
        }
        while self.value >= 360.0 {
            self.value -= 360.0;
        }
        *self
    }

    pub fn keep_upright(self) -> EdaAngle {
        let in_degrees = self.normalized().value;
        let out_degrees = if in_degrees <= 45.0
            || in_degrees >= 315.0
            || (in_degrees > 135.0 && in_degrees <= 225.0)
        {
            0.0
        } else {
            90.0
        };
        EdaAngle::degrees(out_degrees)
    }

    pub fn round(self, digits: i32) -> EdaAngle {
        let p = 10.0_f64.powi(digits);
        EdaAngle::degrees(f64::from(ki_round(self.value * p)) / p)
    }

    pub fn abs(self) -> EdaAngle {
        EdaAngle::degrees(self.value.abs())
    }
}

impl Neg for EdaAngle {
    type Output = EdaAngle;
    fn neg(self) -> EdaAngle {
        self.invert()
    }
}

impl Add for EdaAngle {
    type Output = EdaAngle;
    fn add(self, a: EdaAngle) -> EdaAngle {
        EdaAngle::degrees(self.value + a.value)
    }
}

impl Sub for EdaAngle {
    type Output = EdaAngle;
    fn sub(self, a: EdaAngle) -> EdaAngle {
        EdaAngle::degrees(self.value - a.value)
    }
}

impl AddAssign for EdaAngle {
    fn add_assign(&mut self, a: EdaAngle) {
        *self = *self + a;
    }
}

impl SubAssign for EdaAngle {
    fn sub_assign(&mut self, a: EdaAngle) {
        *self = *self - a;
    }
}

impl Mul<f64> for EdaAngle {
    type Output = EdaAngle;
    fn mul(self, f: f64) -> EdaAngle {
        EdaAngle::degrees(self.value * f)
    }
}

impl Div<f64> for EdaAngle {
    type Output = EdaAngle;
    fn div(self, f: f64) -> EdaAngle {
        EdaAngle::degrees(self.value / f)
    }
}

impl Div<EdaAngle> for EdaAngle {
    type Output = f64;
    fn div(self, a: EdaAngle) -> f64 {
        self.value / a.value
    }
}
