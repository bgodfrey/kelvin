// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes3D/cylinder_3d.cpp.

use crate::model3d::glm::Vec3;
use crate::model3d::raytracing::bbox_3d::BoundingBox3d;
use crate::model3d::raytracing::hit_info::HitInfo;
use crate::model3d::raytracing::object_3d::{Object3d, Shape3d};
use crate::model3d::raytracing::ray::Ray;

#[derive(Debug, Clone)]
pub struct Cylinder {
    pub center: [f32; 2],
    pub radius_squared: f32,
    pub inv_radius: f32,
    pub diffuse_color: Vec3,
}

impl Cylinder {
    pub fn object(center_point: [f32; 2], zmin: f32, zmax: f32, radius: f32) -> Object3d {
        let mut bbox = BoundingBox3d::new([center_point[0] - radius, center_point[1] - radius, zmin], [center_point[0] + radius, center_point[1] + radius, zmax]);
        bbox.scale_next_up();
        let centroid = bbox.center();
        let cylinder = Cylinder { center: center_point, radius_squared: radius * radius, inv_radius: 1.0 / radius, diffuse_color: [0.0; 3] };
        Object3d::new(Shape3d::Cylinder(cylinder), bbox, centroid)
    }

    fn roots(&self, ray: &Ray) -> Option<(f64, f32, f32)> {
        let oc_x_start = f64::from(ray.origin[0] - self.center[0]);
        let oc_y_start = f64::from(ray.origin[1] - self.center[1]);
        let p_dot_p = oc_x_start * oc_x_start + oc_y_start * oc_y_start;
        let a = f64::from(ray.dir[0]) * f64::from(ray.dir[0]) + f64::from(ray.dir[1]) * f64::from(ray.dir[1]);
        let b = f64::from(ray.dir[0]) * oc_x_start + f64::from(ray.dir[1]) * oc_y_start;
        let c = p_dot_p - f64::from(self.radius_squared);
        let delta = (b * b - a * c) as f32;
        if delta > f32::EPSILON {
            let inv_a = (1.0 / a) as f32;
            let sdelta = delta.sqrt();
            let t = ((-b - f64::from(sdelta)) * f64::from(inv_a)) as f32;
            let t1 = ((-b + f64::from(sdelta)) * f64::from(inv_a)) as f32;
            return Some((a, t, t1));
        }
        None
    }

    pub fn intersect(&self, object: &Object3d, index: usize, ray: &Ray, hit_info: &mut HitInfo) -> bool {
        let mut hit_result = false;
        if let Some((_, t, t1)) = self.roots(ray) {
            let z = ray.origin[2] + t * ray.dir[2];
            if z >= object.bbox.min[2] && z <= object.bbox.max[2] && t < hit_info.t_hit {
                hit_result = true;
                hit_info.t_hit = t;
            }
            if !hit_result {
                let z1 = ray.origin[2] + t1 * ray.dir[2];
                if z1 > object.bbox.min[2] && z1 < object.bbox.max[2] && t1 < hit_info.t_hit {
                    hit_result = true;
                    hit_info.t_hit = t1;
                }
            }
        }
        if hit_result {
            hit_info.hit_point = ray.at(hit_info.t_hit);
            let [hit_point_2d_x, hit_point_2d_y] = [hit_info.hit_point[0], hit_info.hit_point[1]];
            hit_info.hit_normal = [-(hit_point_2d_x - self.center[0]) * self.inv_radius, -(hit_point_2d_y - self.center[1]) * self.inv_radius, 0.0];
            let mut normal = hit_info.hit_normal;
            object.material.generate(&mut normal, ray, hit_info);
            hit_info.hit_normal = normal;
            hit_info.hit_object = Some(index);
        }
        hit_result
    }

    pub fn intersect_p(&self, object: &Object3d, ray: &Ray, max_distance: f32) -> bool {
        let Some((_, t, t1)) = self.roots(ray) else { return false };
        let z = ray.origin[2] + t * ray.dir[2];
        if z >= object.bbox.min[2] && z <= object.bbox.max[2] && t < max_distance {
            return true;
        }
        let z1 = ray.origin[2] + t1 * ray.dir[2];
        z1 > object.bbox.min[2] && z1 < object.bbox.max[2] && t1 < max_distance
    }
}
