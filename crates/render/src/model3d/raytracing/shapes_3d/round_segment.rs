// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes3D/round_segment_3d.cpp.

use kelvin_engine::pcb::model3d::viewer::object_2d::{RaySeg2d, RoundSegment2d};

use crate::model3d::glm::{add, at_height, dot, scale, sub, Vec3};
use crate::model3d::raytracing::bbox_3d::BoundingBox3d;
use crate::model3d::raytracing::hit_info::HitInfo;
use crate::model3d::raytracing::object_3d::{Object3d, Shape3d};
use crate::model3d::raytracing::ray::Ray;

#[derive(Debug, Clone)]
pub struct RoundSegment {
    pub segment: RaySeg2d,
    pub center_left: Vec3,
    pub center_right: Vec3,
    pub plane_dir_left: Vec3,
    pub plane_dir_right: Vec3,
    pub radius: f32,
    pub radius_squared: f32,
    pub inv_radius: f32,
    pub seglen_over_two_squared: f32,
    pub diffuse_color: Vec3,
}

struct CircleRoots {
    start: Option<f32>,
    end: Option<f32>,
}

impl RoundSegment {
    pub fn object(seg_2d: &RoundSegment2d, zmin: f32, zmax: f32) -> Object3d {
        let segment = RaySeg2d::new(seg_2d.start, seg_2d.end);
        let radius = seg_2d.radius;
        let plane_dir_left = [-segment.dir[1], segment.dir[0], 0.0];
        let plane_dir_right = [segment.dir[1], -segment.dir[0], 0.0];
        let mut bbox = BoundingBox3d::new(at_height(segment.start, zmin), at_height(segment.end, zmax));
        bbox = BoundingBox3d::new(sub(bbox.min, [radius, radius, 0.0]), add(bbox.max, [radius, radius, 0.0]));
        bbox.scale_next_up();
        let centroid = bbox.center();
        let center_left = add(centroid, scale(plane_dir_left, radius));
        let center_right = add(centroid, scale(plane_dir_right, radius));
        let half_length = segment.length / 2.0;
        let round_segment = RoundSegment {
            segment,
            center_left,
            center_right,
            plane_dir_left,
            plane_dir_right,
            radius,
            radius_squared: radius * radius,
            inv_radius: 1.0 / radius,
            seglen_over_two_squared: half_length * half_length,
            diffuse_color: [0.0; 3],
        };
        Object3d::new(Shape3d::RoundSegment(round_segment), bbox, centroid)
    }

    fn side_plane_hit(&self, ray: &Ray, plane_dir: Vec3, center: Vec3, bbox: &BoundingBox3d) -> Option<(f32, Vec3)> {
        let normal_dot_ray = dot(plane_dir, ray.dir);
        if normal_dot_ray < 0.0 {
            let n_dot_ray_origin = dot(plane_dir, sub(center, ray.origin));
            let t = n_dot_ray_origin / normal_dot_ray;
            if t > 0.0 {
                let hit_p = ray.at(t);
                let v = sub(hit_p, center);
                let len = dot(v, v);
                if len <= self.seglen_over_two_squared && hit_p[2] >= bbox.min[2] && hit_p[2] <= bbox.max[2] {
                    return Some((t, hit_p));
                }
            }
        }
        None
    }

    fn end_cap_root(&self, ray: &Ray, [cap_center_x, cap_center_y]: [f32; 2]) -> Option<f32> {
        let oc_x = f64::from(ray.origin[0] - cap_center_x);
        let oc_y = f64::from(ray.origin[1] - cap_center_y);
        let p_dot_p = oc_x * oc_x + oc_y * oc_y;
        let a = f64::from(ray.dir[0]) * f64::from(ray.dir[0]) + f64::from(ray.dir[1]) * f64::from(ray.dir[1]);
        let b = f64::from(ray.dir[0]) * oc_x + f64::from(ray.dir[1]) * oc_y;
        let c = p_dot_p - f64::from(self.radius_squared);
        let delta = (b * b - a * c) as f32;
        (delta > f32::EPSILON).then(|| ((-b - f64::from(delta.sqrt())) / a) as f32)
    }

    pub fn intersect(&self, object: &Object3d, index: usize, ray: &Ray, hit_info: &mut HitInfo) -> bool {
        let bbox = &object.bbox;
        let z_plane_pos = if ray.dir_is_neg[2] { bbox.max[2] } else { bbox.min[2] };
        let t_plane = (z_plane_pos - ray.origin[2]) * ray.inv_dir[2];
        if t_plane >= hit_info.t_hit || t_plane < f32::EPSILON {
            return false;
        }
        let plane_hit_point = [ray.origin[0] + ray.dir[0] * t_plane, ray.origin[1] + ray.dir[1] * t_plane];
        let d_squared = self.segment.distance_to_point_squared(plane_hit_point);
        let finish = |hit_info: &mut HitInfo, normal: Vec3| {
            hit_info.hit_normal = normal;
            hit_info.hit_object = Some(index);
            let mut generated = hit_info.hit_normal;
            object.material.generate(&mut generated, ray, hit_info);
            hit_info.hit_normal = generated;
            true
        };
        if d_squared <= self.radius_squared {
            if t_plane < hit_info.t_hit {
                hit_info.t_hit = t_plane;
                hit_info.hit_point = at_height(plane_hit_point, ray.origin[2] + ray.dir[2] * t_plane);
                return finish(hit_info, [0.0, 0.0, if ray.dir_is_neg[2] { 1.0 } else { -1.0 }]);
            }
            return false;
        }
        let right = self.side_plane_hit(ray, self.plane_dir_right, self.center_right, bbox);
        let side = if dot(self.plane_dir_right, ray.dir) < 0.0 {
            right.map(|hit| (hit, self.plane_dir_right))
        } else {
            self.side_plane_hit(ray, self.plane_dir_left, self.center_left, bbox).map(|hit| (hit, self.plane_dir_left))
        };
        if let Some(((t, hit_p), plane_dir)) = side {
            if t < hit_info.t_hit {
                hit_info.t_hit = t;
                hit_info.hit_point = hit_p;
                return finish(hit_info, [plane_dir[0], plane_dir[1], 0.0]);
            }
            return false;
        }
        let roots = CircleRoots { start: self.end_cap_root(ray, self.segment.start), end: self.end_cap_root(ray, self.segment.end) };
        for (root, cap_center) in [(roots.start, self.segment.start), (roots.end, self.segment.end)] {
            let Some(t) = root else { continue };
            let z = ray.origin[2] + t * ray.dir[2];
            if z >= bbox.min[2] && z <= bbox.max[2] {
                if t < hit_info.t_hit {
                    hit_info.t_hit = t;
                    hit_info.hit_point = ray.at(t);
                    let normal = [(hit_info.hit_point[0] - cap_center[0]) * self.inv_radius, (hit_info.hit_point[1] - cap_center[1]) * self.inv_radius, 0.0];
                    return finish(hit_info, normal);
                }
                return false;
            }
        }
        false
    }

    pub fn intersect_p(&self, object: &Object3d, ray: &Ray, max_distance: f32) -> bool {
        let z_plane_pos = if ray.dir_is_neg[2] { object.bbox.max[2] } else { object.bbox.min[2] };
        let t_plane = (z_plane_pos - ray.origin[2]) * ray.inv_dir[2];
        if t_plane >= max_distance || t_plane < f32::EPSILON {
            return false;
        }
        let plane_hit_point = [ray.origin[0] + ray.dir[0] * t_plane, ray.origin[1] + ray.dir[1] * t_plane];
        self.segment.distance_to_point_squared(plane_hit_point) <= self.radius_squared && t_plane < max_distance
    }
}
