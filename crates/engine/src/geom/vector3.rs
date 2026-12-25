// Port of KiCad 10.0.8 libs/kimath/include/math/vector3.h.

use std::ops::{DivAssign, MulAssign};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vector3<T> {
    pub x: T,
    pub y: T,
    pub z: T,
}

pub type Vector3I = Vector3<i32>;
pub type Vector3D = Vector3<f64>;

impl<T> Vector3<T> {
    pub const fn new(x: T, y: T, z: T) -> Vector3<T> {
        Vector3 { x, y, z }
    }
}

impl Vector3I {
    pub fn cross(self, v: Vector3I) -> Vector3I {
        let det = |a: i32, b: i32, c: i32, d: i32| a.wrapping_mul(b).wrapping_sub(c.wrapping_mul(d));
        Vector3I::new(det(self.y, v.z, self.z, v.y), det(self.z, v.x, self.x, v.z), det(self.x, v.y, self.y, v.x))
    }

    pub fn dot(self, v: Vector3I) -> i64 {
        i64::from(self.x) * i64::from(v.x) + i64::from(self.y) * i64::from(v.y) + i64::from(self.z) * i64::from(v.z)
    }
}

impl From<Vector3I> for Vector3D {
    fn from(v: Vector3I) -> Vector3D {
        Vector3D::new(f64::from(v.x), f64::from(v.y), f64::from(v.z))
    }
}

impl<T: MulAssign + Copy> MulAssign<T> for Vector3<T> {
    fn mul_assign(&mut self, scalar: T) {
        self.x *= scalar;
        self.y *= scalar;
        self.z *= scalar;
    }
}

impl<T: DivAssign + Copy> DivAssign<T> for Vector3<T> {
    fn div_assign(&mut self, scalar: T) {
        self.x /= scalar;
        self.y /= scalar;
        self.z /= scalar;
    }
}

impl Vector3D {
    pub fn cross(self, v: Vector3D) -> Vector3D {
        Vector3D::new(self.y * v.z - self.z * v.y, self.z * v.x - self.x * v.z, self.x * v.y - self.y * v.x)
    }

    pub fn euclidean_norm(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    pub fn normalize(&mut self) -> Vector3D {
        let norm = self.euclidean_norm();
        if norm > 0.0 {
            self.x /= norm;
            self.y /= norm;
            self.z /= norm;
        }
        *self
    }
}
