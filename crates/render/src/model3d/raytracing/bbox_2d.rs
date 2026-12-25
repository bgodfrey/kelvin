// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes2D/bbox_2d.cpp.

use kelvin_engine::pcb::model3d::viewer::object_2d::RaySeg2d;

use super::fastmath::{next_float_down, next_float_up};
use super::ray::Ray2d;

fn glm_min(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

fn glm_max(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundingBox2d {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Default for BoundingBox2d {
    fn default() -> BoundingBox2d {
        BoundingBox2d::reset()
    }
}

impl BoundingBox2d {
    pub fn reset() -> BoundingBox2d {
        BoundingBox2d { min: [f32::MAX; 2], max: [-f32::MAX; 2] }
    }

    pub fn from_point(point: [f32; 2]) -> BoundingBox2d {
        BoundingBox2d { min: point, max: point }
    }

    pub fn new([point_min_x, point_min_y]: [f32; 2], [point_max_x, point_max_y]: [f32; 2]) -> BoundingBox2d {
        BoundingBox2d {
            min: [point_min_x.min(point_max_x), point_min_y.min(point_max_y)],
            max: [point_min_x.max(point_max_x), point_min_y.max(point_max_y)],
        }
    }

    pub fn is_initialized(&self) -> bool {
        !(self.min[0] == f32::MAX || self.min[1] == f32::MAX || self.max[0] == -f32::MAX || self.max[1] == -f32::MAX)
    }

    pub fn union_point(&mut self, point: [f32; 2]) {
        for axis in 0..2 {
            self.min[axis] = self.min[axis].min(point[axis]);
            self.max[axis] = self.max[axis].max(point[axis]);
        }
    }

    pub fn union(&mut self, other: &BoundingBox2d) {
        for axis in 0..2 {
            self.min[axis] = self.min[axis].min(other.min[axis]);
            self.max[axis] = self.max[axis].max(other.max[axis]);
        }
    }

    pub fn center(&self) -> [f32; 2] {
        [(self.max[0] + self.min[0]) * 0.5, (self.max[1] + self.min[1]) * 0.5]
    }

    pub fn extent(&self) -> [f32; 2] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }

    pub fn max_dimension(&self) -> usize {
        let [extent_x, extent_y] = self.extent();
        usize::from(extent_y > extent_x)
    }

    pub fn perimeter(&self) -> f32 {
        let [extent_x, extent_y] = self.extent();
        2.0 * (extent_x + extent_y)
    }

    pub fn scale(&mut self, factor: f32) {
        let center = self.center();
        for axis in 0..2 {
            self.min[axis] = (self.min[axis] - center[axis]) * factor + center[axis];
            self.max[axis] = (self.max[axis] - center[axis]) * factor + center[axis];
        }
    }

    pub fn scale_next_up(&mut self) {
        self.min = self.min.map(next_float_down);
        self.max = self.max.map(next_float_up);
    }

    pub fn intersects_circle(&self, center: [f32; 2], radius_squared: f32) -> bool {
        let mut dist_sq = 0.0;
        for axis in 0..2 {
            if center[axis] < self.min[axis] {
                let dist = center[axis] - self.min[axis];
                dist_sq += dist * dist;
            } else if center[axis] > self.max[axis] {
                let dist = center[axis] - self.max[axis];
                dist_sq += dist * dist;
            }
        }
        dist_sq <= radius_squared
    }

    pub fn intersects(&self, other: &BoundingBox2d) -> bool {
        let x = self.max[0] >= other.min[0] && self.min[0] <= other.max[0];
        let y = self.max[1] >= other.min[1] && self.min[1] <= other.max[1];
        x && y
    }

    pub fn inside_point(&self, [point_x, point_y]: [f32; 2]) -> bool {
        point_x >= self.min[0] && point_x <= self.max[0] && point_y >= self.min[1] && point_y <= self.max[1]
    }

    pub fn inside(&self, other: &BoundingBox2d) -> bool {
        self.inside_point(other.min) && self.inside_point(other.max)
    }

    pub fn area(&self) -> f32 {
        let [extent_x, extent_y] = self.extent();
        extent_x * extent_y
    }

    fn slab(&self, [origin_x, origin_y]: [f32; 2], [inv_dir_x, inv_dir_y]: [f32; 2]) -> (f32, f32) {
        let tx1 = (self.min[0] - origin_x) * inv_dir_x;
        let tx2 = (self.max[0] - origin_x) * inv_dir_x;
        let mut tmin = glm_min(tx1, tx2);
        let mut tmax = glm_max(tx1, tx2);
        let ty1 = (self.min[1] - origin_y) * inv_dir_y;
        let ty2 = (self.max[1] - origin_y) * inv_dir_y;
        tmin = glm_max(tmin, glm_min(ty1, ty2));
        tmax = glm_min(tmax, glm_max(ty1, ty2));
        (tmin, tmax)
    }

    pub fn intersect_ray_seg(&self, ray_seg: &RaySeg2d) -> bool {
        let (tmin, tmax) = self.slab(ray_seg.start, ray_seg.inv_dir);
        if tmax >= 0.0 && tmax >= tmin {
            let t = if tmin > 0.0 { tmin } else { tmax };
            return t < ray_seg.length;
        }
        false
    }

    pub fn intersect_range(&self, ray: &Ray2d) -> Option<(f32, f32)> {
        let (tmin, tmax) = self.slab(ray.origin, ray.inv_dir);
        (tmax >= 0.0 && tmax >= tmin).then_some((if tmin > 0.0 { tmin } else { 0.0 }, tmax))
    }
}
