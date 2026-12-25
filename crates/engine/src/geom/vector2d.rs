// Port of KiCad 10.0.8 libs/kimath/include/math/vector2d.h.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use super::util::{ki_round, ki_round_l, rescale_l, sign};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct V2 {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct V2L {
    pub x: i64,
    pub y: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, PartialOrd)]
pub struct V2D {
    pub x: f64,
    pub y: f64,
}

pub const ECOORD_MAX: i64 = i64::MAX;
pub const ECOORD_MIN: i64 = i64::MIN;

impl V2 {
    pub const ZERO: V2 = V2 { x: 0, y: 0 };

    pub const fn new(x: i32, y: i32) -> V2 {
        V2 { x, y }
    }

    pub fn euclidean_norm(self) -> i32 {
        if self.x.wrapping_abs() == self.y.wrapping_abs() {
            return ki_round(self.x.wrapping_abs() as f64 * SQRT_2);
        }
        if self.x == 0 {
            return self.y.wrapping_abs();
        }
        if self.y == 0 {
            return self.x.wrapping_abs();
        }
        ki_round((self.x as f64).hypot(self.y as f64))
    }

    pub const fn squared_euclidean_norm(self) -> i64 {
        (self.x as i64 * self.x as i64).wrapping_add(self.y as i64 * self.y as i64)
    }

    pub const fn perpendicular(self) -> V2 {
        V2::new(self.y.wrapping_neg(), self.x)
    }

    pub fn resize(self, new_length: i32) -> V2 {
        if self.x == 0 && self.y == 0 {
            return V2::ZERO;
        }
        let (new_x, new_y);
        if self.x.wrapping_abs() == self.y.wrapping_abs() {
            new_x = (new_length as f64).abs() * FRAC_1_SQRT_2;
            new_y = new_x;
        } else {
            let x_sq = self.x as i64 * self.x as i64;
            let y_sq = self.y as i64 * self.y as i64;
            let l_sq = x_sq + y_sq;
            let new_length_sq = new_length as i64 * new_length as i64;
            new_x = (rescale_l(new_length_sq, x_sq, l_sq) as f64).sqrt();
            new_y = (rescale_l(new_length_sq, y_sq, l_sq) as f64).sqrt();
        }
        let rx = ki_round(new_x);
        let ry = ki_round(new_y);
        V2::new(if self.x < 0 { -rx } else { rx }, if self.y < 0 { -ry } else { ry })
            * sign(new_length)
    }

    pub fn format(self) -> String {
        format!("( xy {} {} )", self.x, self.y)
    }

    pub const fn cross(self, v: V2) -> i64 {
        self.x as i64 * v.y as i64 - self.y as i64 * v.x as i64
    }

    pub const fn dot(self, v: V2) -> i64 {
        self.x as i64 * v.x as i64 + self.y as i64 * v.y as i64
    }

    pub fn distance(self, v: V2) -> f64 {
        V2D::new(v.x as f64 - self.x as f64, v.y as f64 - self.y as f64).euclidean_norm()
    }

    pub const fn squared_distance(self, v: V2) -> i64 {
        let dx = self.x as i64 - v.x as i64;
        let dy = self.y as i64 - v.y as i64;
        dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy))
    }

    pub const fn to_v2l(self) -> V2L {
        V2L { x: self.x as i64, y: self.y as i64 }
    }

    pub const fn to_v2d(self) -> V2D {
        V2D { x: self.x as f64, y: self.y as f64 }
    }

    pub fn sub_scalar(self, s: i32) -> V2 {
        V2::new(self.x.wrapping_sub(s), self.y.wrapping_sub(s))
    }

    pub fn sub_scalar_f(self, s: f64) -> V2 {
        V2::new(ki_round(self.x as f64 - s), ki_round(self.y as f64 - s))
    }

    pub fn norm_less(self, v: V2) -> bool {
        self.dot(self) < v.dot(v)
    }
}

impl Add for V2 {
    type Output = V2;
    fn add(self, v: V2) -> V2 {
        V2::new(self.x.wrapping_add(v.x), self.y.wrapping_add(v.y))
    }
}

impl Sub for V2 {
    type Output = V2;
    fn sub(self, v: V2) -> V2 {
        V2::new(self.x.wrapping_sub(v.x), self.y.wrapping_sub(v.y))
    }
}

impl Neg for V2 {
    type Output = V2;
    fn neg(self) -> V2 {
        V2::new(self.x.wrapping_neg(), self.y.wrapping_neg())
    }
}

impl AddAssign for V2 {
    fn add_assign(&mut self, v: V2) {
        *self = *self + v;
    }
}

impl SubAssign for V2 {
    fn sub_assign(&mut self, v: V2) {
        *self = *self - v;
    }
}

impl Mul<i32> for V2 {
    type Output = V2;
    fn mul(self, s: i32) -> V2 {
        V2::new(self.x.wrapping_mul(s), self.y.wrapping_mul(s))
    }
}

impl Mul<f64> for V2 {
    type Output = V2D;
    fn mul(self, s: f64) -> V2D {
        V2D::new(self.x as f64 * s, self.y as f64 * s)
    }
}

impl Div<f64> for V2 {
    type Output = V2;
    fn div(self, f: f64) -> V2 {
        V2::new(ki_round(self.x as f64 / f), ki_round(self.y as f64 / f))
    }
}

impl V2L {
    pub const fn new(x: i64, y: i64) -> V2L {
        V2L { x, y }
    }

    pub fn to_v2(self) -> V2 {
        V2::new(
            self.x.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            self.y.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        )
    }

    pub const fn to_v2d(self) -> V2D {
        V2D { x: self.x as f64, y: self.y as f64 }
    }

    pub fn euclidean_norm(self) -> i64 {
        if self.x.wrapping_abs() == self.y.wrapping_abs() {
            return ki_round_l(self.x.wrapping_abs() as f64 * SQRT_2);
        }
        if self.x == 0 {
            return self.y.wrapping_abs();
        }
        if self.y == 0 {
            return self.x.wrapping_abs();
        }
        ki_round_l((self.x as f64).hypot(self.y as f64))
    }

    pub fn squared_euclidean_norm(self) -> i64 {
        self.x.wrapping_mul(self.x).wrapping_add(self.y.wrapping_mul(self.y))
    }

    pub fn cross(self, v: V2L) -> i64 {
        self.x.wrapping_mul(v.y).wrapping_sub(self.y.wrapping_mul(v.x))
    }

    pub fn dot(self, v: V2L) -> i64 {
        self.x.wrapping_mul(v.x).wrapping_add(self.y.wrapping_mul(v.y))
    }

    pub fn resize(self, new_length: i64) -> V2L {
        if self.x == 0 && self.y == 0 {
            return V2L::new(0, 0);
        }
        let (new_x, new_y);
        if self.x.wrapping_abs() == self.y.wrapping_abs() {
            new_x = (new_length as f64).abs() * FRAC_1_SQRT_2;
            new_y = new_x;
        } else {
            let x_sq = self.x.wrapping_mul(self.x);
            let y_sq = self.y.wrapping_mul(self.y);
            let l_sq = x_sq.wrapping_add(y_sq);
            let new_length_sq = new_length.wrapping_mul(new_length);
            new_x = (rescale_l(new_length_sq, x_sq, l_sq) as f64).sqrt();
            new_y = (rescale_l(new_length_sq, y_sq, l_sq) as f64).sqrt();
        }
        let rx = ki_round(new_x) as i64;
        let ry = ki_round(new_y) as i64;
        let s = sign(new_length) as i64;
        V2L::new(if self.x < 0 { -rx } else { rx } * s, if self.y < 0 { -ry } else { ry } * s)
    }
}

impl Add for V2L {
    type Output = V2L;
    fn add(self, v: V2L) -> V2L {
        V2L::new(self.x.wrapping_add(v.x), self.y.wrapping_add(v.y))
    }
}

impl Sub for V2L {
    type Output = V2L;
    fn sub(self, v: V2L) -> V2L {
        V2L::new(self.x.wrapping_sub(v.x), self.y.wrapping_sub(v.y))
    }
}

impl Neg for V2L {
    type Output = V2L;
    fn neg(self) -> V2L {
        V2L::new(self.x.wrapping_neg(), self.y.wrapping_neg())
    }
}

impl Mul<i64> for V2L {
    type Output = V2L;
    fn mul(self, s: i64) -> V2L {
        V2L::new(self.x.wrapping_mul(s), self.y.wrapping_mul(s))
    }
}

impl Div<f64> for V2L {
    type Output = V2L;
    fn div(self, f: f64) -> V2L {
        V2L::new(ki_round(self.x as f64 / f) as i64, ki_round(self.y as f64 / f) as i64)
    }
}

impl From<V2> for V2L {
    fn from(v: V2) -> V2L {
        v.to_v2l()
    }
}

impl V2D {
    pub const fn new(x: f64, y: f64) -> V2D {
        V2D { x, y }
    }

    pub fn to_v2(self) -> V2 {
        V2::new(self.x as i32, self.y as i32)
    }

    pub fn round(self) -> V2 {
        V2::new(ki_round(self.x), ki_round(self.y))
    }

    pub fn euclidean_norm(self) -> f64 {
        if self.x.abs() == self.y.abs() {
            return self.x.abs() * SQRT_2;
        }
        if self.x == 0.0 {
            return self.y.abs();
        }
        if self.y == 0.0 {
            return self.x.abs();
        }
        self.x.hypot(self.y)
    }

    pub fn squared_euclidean_norm(self) -> f64 {
        self.x * self.x + self.y * self.y
    }

    pub fn perpendicular(self) -> V2D {
        V2D::new(-self.y, self.x)
    }

    pub fn resize(self, new_length: f64) -> V2D {
        if self.x == 0.0 && self.y == 0.0 {
            return V2D::new(0.0, 0.0);
        }
        let (new_x, new_y);
        if self.x.abs() == self.y.abs() {
            new_x = new_length.abs() * FRAC_1_SQRT_2;
            new_y = new_x;
        } else {
            let x_sq = self.x * self.x;
            let y_sq = self.y * self.y;
            let l_sq = x_sq + y_sq;
            let new_length_sq = new_length * new_length;
            new_x = (new_length_sq * x_sq / l_sq).sqrt();
            new_y = (new_length_sq * y_sq / l_sq).sqrt();
        }
        let s = sign(new_length) as f64;
        V2D::new(
            if self.x < 0.0 { -new_x } else { new_x } * s,
            if self.y < 0.0 { -new_y } else { new_y } * s,
        )
    }

    pub fn cross(self, v: V2D) -> f64 {
        self.x * v.y - self.y * v.x
    }

    pub fn dot(self, v: V2D) -> f64 {
        self.x * v.x + self.y * v.y
    }

    pub fn distance(self, v: V2D) -> f64 {
        V2D::new(v.x - self.x, v.y - self.y).euclidean_norm()
    }

    pub fn squared_distance(self, v: V2D) -> f64 {
        let dx = self.x - v.x;
        let dy = self.y - v.y;
        dx * dx + dy * dy
    }
}

impl Add for V2D {
    type Output = V2D;
    fn add(self, v: V2D) -> V2D {
        V2D::new(self.x + v.x, self.y + v.y)
    }
}

impl Sub for V2D {
    type Output = V2D;
    fn sub(self, v: V2D) -> V2D {
        V2D::new(self.x - v.x, self.y - v.y)
    }
}

impl Neg for V2D {
    type Output = V2D;
    fn neg(self) -> V2D {
        V2D::new(-self.x, -self.y)
    }
}

impl AddAssign for V2D {
    fn add_assign(&mut self, v: V2D) {
        *self = *self + v;
    }
}

impl SubAssign for V2D {
    fn sub_assign(&mut self, v: V2D) {
        *self = *self - v;
    }
}

impl Mul<f64> for V2D {
    type Output = V2D;
    fn mul(self, s: f64) -> V2D {
        V2D::new(self.x * s, self.y * s)
    }
}

impl Div<f64> for V2D {
    type Output = V2D;
    fn div(self, f: f64) -> V2D {
        V2D::new(self.x / f, self.y / f)
    }
}

impl From<V2> for V2D {
    fn from(v: V2) -> V2D {
        v.to_v2d()
    }
}

pub fn lexicographical_compare(a: V2, b: V2) -> i32 {
    a.cmp(&b) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resize() {
        assert_eq!(V2::new(4, 3).resize(8), V2::new(6, 5));
        assert_eq!(V2::new(5, -1).resize(10), V2::new(10, -2));
        assert_eq!(V2::new(-2, 1).resize(4), V2::new(-4, 2));
        assert_eq!(V2::new(1, 1).resize(1), V2::new(1, 1));
        assert_eq!(V2::new(-70, -70).resize(100), V2::new(-71, -71));
    }

    #[test]
    fn test_casting() {
        let vint = V2::new(4, 3);
        let vdouble = V2D::new(4.0, 3.0);
        let vlong = V2L::new(4, 3);
        assert_eq!(vint, vdouble.to_v2());
        assert_eq!(vint, vlong.to_v2());
        assert_eq!(vdouble, vint.to_v2d());
        assert_eq!(vdouble, vlong.to_v2d());
        assert_eq!(vlong, vint.to_v2l());
        let vint = vint.sub_scalar(1);
        assert_eq!(vint, V2::new(3, 2));
        let vint = vint.sub_scalar(1);
        assert_eq!(vint, V2::new(2, 1));
        let vint = vint.sub_scalar_f(5.0);
        assert_eq!(vint, V2::new(-3, -4));
        let vint = V2::new(-4, -3).sub_scalar(1);
        assert_eq!(vint, V2::new(-5, -4));
        let vint = vint.sub_scalar(1);
        assert_eq!(vint, V2::new(-6, -5));
        let add = vint.to_v2d() + V2D::new(-6.0, -5.0);
        assert_eq!(add, V2D::new(-12.0, -10.0));
        let sub = vint.to_v2l() - V2L::new(-6, -5) * 2;
        assert_eq!(sub, V2L::new(6, 5));
        assert_eq!(V2L::new(u32::MAX as i64, u32::MAX as i64).to_v2().x, i32::MAX);
    }
}
