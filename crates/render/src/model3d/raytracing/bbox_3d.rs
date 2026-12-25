// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes3D/bbox_3d.cpp and bbox_3d_ray.cpp. The ray slope test of
// bbox_3d_ray.cpp writes one branch per ray classification; each branch is the same test with the bounds that the signs of
// the direction choose, so `intersect` derives the branch from the signs.

use crate::model3d::glm::{add, scale, sub, Vec3};

use super::fastmath::{next_float_down, next_float_up};
use super::ray::Ray;

macro_rules! by_sign_class {
    ($class:expr, $($f:ident)::+($($arg:expr),*)) => {
        match $class {
            0 => $($f)::+::<-1, -1, -1>($($arg),*),
            1 => $($f)::+::<-1, -1, 0>($($arg),*),
            2 => $($f)::+::<-1, -1, 1>($($arg),*),
            3 => $($f)::+::<-1, 0, -1>($($arg),*),
            4 => $($f)::+::<-1, 0, 0>($($arg),*),
            5 => $($f)::+::<-1, 0, 1>($($arg),*),
            6 => $($f)::+::<-1, 1, -1>($($arg),*),
            7 => $($f)::+::<-1, 1, 0>($($arg),*),
            8 => $($f)::+::<-1, 1, 1>($($arg),*),
            9 => $($f)::+::<0, -1, -1>($($arg),*),
            10 => $($f)::+::<0, -1, 0>($($arg),*),
            11 => $($f)::+::<0, -1, 1>($($arg),*),
            12 => $($f)::+::<0, 0, -1>($($arg),*),
            13 => $($f)::+::<0, 0, 0>($($arg),*),
            14 => $($f)::+::<0, 0, 1>($($arg),*),
            15 => $($f)::+::<0, 1, -1>($($arg),*),
            16 => $($f)::+::<0, 1, 0>($($arg),*),
            17 => $($f)::+::<0, 1, 1>($($arg),*),
            18 => $($f)::+::<1, -1, -1>($($arg),*),
            19 => $($f)::+::<1, -1, 0>($($arg),*),
            20 => $($f)::+::<1, -1, 1>($($arg),*),
            21 => $($f)::+::<1, 0, -1>($($arg),*),
            22 => $($f)::+::<1, 0, 0>($($arg),*),
            23 => $($f)::+::<1, 0, 1>($($arg),*),
            24 => $($f)::+::<1, 1, -1>($($arg),*),
            25 => $($f)::+::<1, 1, 0>($($arg),*),
            _ => $($f)::+::<1, 1, 1>($($arg),*),
        }
    };
}

pub(crate) use by_sign_class;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundingBox3d {
    pub min: Vec3,
    pub max: Vec3,
}

fn slope_and_offset(ray: &Ray, independent: usize, dependent: usize) -> (f32, f32) {
    match (independent, dependent) {
        (0, 1) => (ray.jbyi, ray.c_xy),
        (0, 2) => (ray.kbyi, ray.c_xz),
        (1, 0) => (ray.ibyj, ray.c_yx),
        (1, 2) => (ray.kbyj, ray.c_yz),
        (2, 0) => (ray.ibyk, ray.c_zx),
        _ => (ray.jbyk, ray.c_zy),
    }
}

impl Default for BoundingBox3d {
    fn default() -> BoundingBox3d {
        BoundingBox3d::reset()
    }
}

impl BoundingBox3d {
    pub fn reset() -> BoundingBox3d {
        BoundingBox3d { min: [f32::MAX; 3], max: [-f32::MAX; 3] }
    }

    pub fn from_point(point: Vec3) -> BoundingBox3d {
        BoundingBox3d { min: point, max: point }
    }

    pub fn new(point_min: Vec3, point_max: Vec3) -> BoundingBox3d {
        BoundingBox3d {
            min: std::array::from_fn(|axis| point_min[axis].min(point_max[axis])),
            max: std::array::from_fn(|axis| point_min[axis].max(point_max[axis])),
        }
    }

    pub fn is_initialized(&self) -> bool {
        !(self.min.iter().any(|value| *value == f32::MAX) || self.max.iter().any(|value| *value == -f32::MAX))
    }

    pub fn union_point(&mut self, point: Vec3) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(point[axis]);
            self.max[axis] = self.max[axis].max(point[axis]);
        }
    }

    pub fn union(&mut self, other: &BoundingBox3d) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(other.min[axis]);
            self.max[axis] = self.max[axis].max(other.max[axis]);
        }
    }

    pub fn center(&self) -> Vec3 {
        scale(add(self.max, self.min), 0.5)
    }

    pub fn center_axis(&self, axis: usize) -> f32 {
        (self.max[axis] + self.min[axis]) * 0.5
    }

    pub fn extent(&self) -> Vec3 {
        sub(self.max, self.min)
    }

    pub fn max_dimension(&self) -> usize {
        let [extent_x, extent_y, extent_z] = self.extent();
        let mut result = 0;
        if extent_y > extent_x {
            result = 1;
        }
        if extent_z > extent_y {
            result = 2;
        }
        result
    }

    pub fn get_max_dimension(&self) -> f32 {
        let [extent_x, extent_y, extent_z] = self.extent();
        extent_x.max(extent_y).max(extent_z)
    }

    pub fn scale(&mut self, factor: f32) {
        let center = self.center();
        self.min = add(scale(sub(self.min, center), factor), center);
        self.max = add(scale(sub(self.max, center), factor), center);
    }

    pub fn scale_next_up(&mut self) {
        self.min = self.min.map(next_float_down);
        self.max = self.max.map(next_float_up);
    }

    pub fn intersects(&self, other: &BoundingBox3d) -> bool {
        (0..3).all(|axis| self.max[axis] >= other.min[axis] && self.min[axis] <= other.max[axis])
    }

    pub fn inside_point(&self, point: Vec3) -> bool {
        (0..3).all(|axis| point[axis] >= self.min[axis] && point[axis] <= self.max[axis])
    }

    pub fn inside(&self, other: &BoundingBox3d) -> bool {
        self.inside_point(other.min) && self.inside_point(other.max)
    }

    pub fn offset(&self, p: Vec3) -> Vec3 {
        let extent = self.extent();
        std::array::from_fn(|axis| (p[axis] - self.min[axis]) / extent[axis])
    }

    pub fn intersect_range(&self, ray: &Ray) -> Option<(f32, f32)> {
        let bounds = [self.min, self.max];
        let near = |axis: usize| bounds[usize::from(ray.dir_is_neg[axis])][axis];
        let far = |axis: usize| bounds[1 - usize::from(ray.dir_is_neg[axis])][axis];
        let mut tmin = (near(0) - ray.origin[0]) * ray.inv_dir[0];
        let mut tmax = (far(0) - ray.origin[0]) * ray.inv_dir[0];
        let tymin = (near(1) - ray.origin[1]) * ray.inv_dir[1];
        let tymax = (far(1) - ray.origin[1]) * ray.inv_dir[1];
        if tmin > tymax || tymin > tmax {
            return None;
        }
        tmin = if tymin > tmin { tymin } else { tmin };
        tmax = if tymax < tmax { tymax } else { tmax };
        let tzmin = (near(2) - ray.origin[2]) * ray.inv_dir[2];
        let tzmax = (far(2) - ray.origin[2]) * ray.inv_dir[2];
        if tmin > tzmax || tzmin > tmax {
            return None;
        }
        tmin = if tzmin > tmin { tzmin } else { tmin };
        tmin = if tmin < 0.0 { 0.0 } else { tmin };
        tmax = if tzmax < tmax { tzmax } else { tmax };
        Some((tmin, tmax))
    }

    pub fn intersect(&self, ray: &Ray) -> Option<f32> {
        by_sign_class!(ray.sign_class, Self::slope_test(self, ray))
    }

    #[inline(always)]
    pub fn slope_test<const SX: i8, const SY: i8, const SZ: i8>(&self, ray: &Ray) -> Option<f32> {
        let signs = [SX, SY, SZ];
        for axis in 0..3 {
            let origin = ray.origin[axis];
            let outside = match signs[axis] {
                -1 => origin < self.min[axis],
                1 => origin > self.max[axis],
                _ => origin < self.min[axis] || origin > self.max[axis],
            };
            if outside {
                return None;
            }
        }
        for independent in 0..3 {
            for dependent in 0..3 {
                if independent == dependent || signs[independent] == 0 || signs[dependent] == 0 {
                    continue;
                }
                let independent_bound = if signs[independent] == -1 { self.min[independent] } else { self.max[independent] };
                let dependent_bound = if signs[dependent] == -1 { self.max[dependent] } else { self.min[dependent] };
                let (slope, offset) = slope_and_offset(ray, independent, dependent);
                let value = slope * independent_bound - dependent_bound + offset;
                let rejected = if signs[dependent] == -1 { value > 0.0 } else { value < 0.0 };
                if rejected {
                    return None;
                }
            }
        }
        let mut t: Option<f32> = None;
        for axis in 0..3 {
            if signs[axis] == 0 {
                continue;
            }
            let entry = if signs[axis] == -1 { self.max[axis] } else { self.min[axis] };
            let candidate = (entry - ray.origin[axis]) * ray.inv_dir[axis];
            t = Some(match t {
                Some(current) if candidate <= current => current,
                _ => candidate,
            });
        }
        t
    }

    pub fn hits(&self, ray: &Ray) -> bool {
        self.intersect(ray).is_some()
    }

}
