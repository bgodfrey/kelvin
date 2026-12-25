// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes3D/frustum_3d.cpp (TRUNCATED_CONE).

use crate::model3d::glm::{normalize, Vec3};
use crate::model3d::raytracing::bbox_3d::BoundingBox3d;
use crate::model3d::raytracing::hit_info::HitInfo;
use crate::model3d::raytracing::object_3d::{Object3d, Shape3d};
use crate::model3d::raytracing::ray::Ray;

#[derive(Debug, Clone)]
pub struct TruncatedCone {
    pub center: [f32; 2],
    pub radius_min: f32,
    pub z_min: f32,
    pub z_max: f32,
    pub slope: f32,
    pub diffuse_color: Vec3,
}

impl TruncatedCone {
    pub fn object(center_point: [f32; 2], z_min: f32, z_max: f32, radius_min: f32, radius_max: f32) -> Object3d {
        let height = z_max - z_min;
        let slope = if height > 0.0 { (radius_max - radius_min) / height } else { 0.0 };
        let max_radius = radius_min.max(radius_max);
        let mut bbox = BoundingBox3d::new([center_point[0] - max_radius, center_point[1] - max_radius, z_min], [center_point[0] + max_radius, center_point[1] + max_radius, z_max]);
        bbox.scale_next_up();
        let centroid = bbox.center();
        let cone = TruncatedCone { center: center_point, radius_min, z_min, z_max, slope, diffuse_color: [0.0; 3] };
        Object3d::new(Shape3d::TruncatedCone(cone), bbox, centroid)
    }

    fn roots(&self, ray: &Ray) -> Option<(f64, f64, f64)> {
        let oc_x = f64::from(ray.origin[0] - self.center[0]);
        let oc_y = f64::from(ray.origin[1] - self.center[1]);
        let oc_z = f64::from(ray.origin[2] - self.z_min);
        let (dx, dy, dz) = (f64::from(ray.dir[0]), f64::from(ray.dir[1]), f64::from(ray.dir[2]));
        let r0 = f64::from(self.radius_min);
        let k = f64::from(self.slope);
        let a = dx * dx + dy * dy - k * k * dz * dz;
        let b = oc_x * dx + oc_y * dy - k * (r0 + k * oc_z) * dz;
        let c = oc_x * oc_x + oc_y * oc_y - (r0 + k * oc_z) * (r0 + k * oc_z);
        let discriminant = b * b - a * c;
        (discriminant >= 0.0).then_some((a, b, c))
    }

    fn candidates(a: f64, b: f64, c: f64) -> impl Iterator<Item = f64> {
        let sqrt_disc = (b * b - a * c).sqrt();
        (0..2).filter_map(move |i| {
            if a.abs() < 1e-10 {
                if b.abs() < 1e-10 || i == 1 {
                    return None;
                }
                Some(-c / (2.0 * b))
            } else {
                Some((-b + if i == 0 { -sqrt_disc } else { sqrt_disc }) / a)
            }
        })
    }

    pub fn intersect(&self, object: &Object3d, index: usize, ray: &Ray, hit_info: &mut HitInfo) -> bool {
        let Some((a, b, c)) = self.roots(ray) else { return false };
        for t in TruncatedCone::candidates(a, b, c) {
            if t <= 0.0 || t >= f64::from(hit_info.t_hit) {
                continue;
            }
            let t = t as f32;
            let z = ray.origin[2] + t * ray.dir[2];
            if z < self.z_min || z > self.z_max {
                continue;
            }
            let hit_point = ray.at(t);
            let hit_radius = self.radius_min + self.slope * (z - self.z_min);
            let hit_normal = if hit_radius > 1e-6 {
                let inv_r = 1.0 / hit_radius;
                let nx = -(hit_point[0] - self.center[0]) * inv_r;
                let ny = -(hit_point[1] - self.center[1]) * inv_r;
                let nz = self.slope / (1.0 + self.slope * self.slope).sqrt();
                normalize([nx, ny, nz])
            } else {
                [0.0, 0.0, -1.0]
            };
            hit_info.t_hit = t;
            hit_info.hit_point = ray.at(t);
            hit_info.hit_normal = hit_normal;
            let mut normal = hit_info.hit_normal;
            object.material.generate(&mut normal, ray, hit_info);
            hit_info.hit_normal = normal;
            hit_info.hit_object = Some(index);
            return true;
        }
        false
    }

    pub fn intersect_p(&self, ray: &Ray, max_distance: f32) -> bool {
        let Some((a, b, c)) = self.roots(ray) else { return false };
        TruncatedCone::candidates(a, b, c).any(|t| {
            if t <= 0.0 || t >= f64::from(max_distance) {
                return false;
            }
            let z = ray.origin[2] + t as f32 * ray.dir[2];
            z >= self.z_min && z <= self.z_max
        })
    }
}
