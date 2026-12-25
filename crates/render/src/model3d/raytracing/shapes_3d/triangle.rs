// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes3D/triangle_3d.cpp.

use crate::model3d::glm::{add, cross, dot, normalize, scale, sub, Vec3};
use crate::model3d::raytracing::bbox_3d::BoundingBox3d;
use crate::model3d::raytracing::hit_info::HitInfo;
use crate::model3d::raytracing::object_3d::{Object3d, Shape3d};
use crate::model3d::raytracing::ray::Ray;

const S_MODULO: [usize; 5] = [0, 1, 2, 0, 1];

#[derive(Debug, Clone)]
pub struct Triangle {
    normal: [Vec3; 3],
    vertex: [Vec3; 3],
    n: Vec3,
    vertex_color_rgba: [u32; 3],
    nu: f32,
    nv: f32,
    nd: f32,
    k: usize,
    bnu: f32,
    bnv: f32,
    cnu: f32,
    cnv: f32,
}

fn pack_color([r, g, b]: Vec3) -> u32 {
    (((r * 255.0) as u32) << 24) | (((g * 255.0) as u32) << 16) | (((b * 255.0) as u32) << 8) | 0xFF
}

fn unpack_color(rgba: u32) -> Vec3 {
    [((rgba >> 24) & 0xFF) as f32 / 255.0, ((rgba >> 16) & 0xFF) as f32 / 255.0, ((rgba >> 8) & 0xFF) as f32 / 255.0]
}

impl Triangle {
    pub fn object(v1: Vec3, v2: Vec3, v3: Vec3) -> Object3d {
        Triangle::build(v1, v2, v3, None)
    }

    pub fn object_with_vertex_normals(v1: Vec3, v2: Vec3, v3: Vec3, n1: Vec3, n2: Vec3, n3: Vec3) -> Object3d {
        Triangle::build(v1, v2, v3, Some([n1, n2, n3]))
    }

    fn build(a: Vec3, b: Vec3, c: Vec3, normals: Option<[Vec3; 3]>) -> Object3d {
        let edge_c = sub(b, a);
        let edge_b = sub(c, a);
        let mut bbox = BoundingBox3d::from_point(a);
        bbox.union_point(b);
        bbox.union_point(c);
        bbox.scale_next_up();
        let centroid = bbox.center();
        let mut n = cross(edge_b, edge_c);
        let k = if n[0].abs() > n[1].abs() {
            if n[0].abs() > n[2].abs() {
                0
            } else {
                2
            }
        } else if n[1].abs() > n[2].abs() {
            1
        } else {
            2
        };
        let u = (k + 1) % 3;
        let v = (k + 2) % 3;
        let krec = 1.0 / n[k];
        let nu = n[u] * krec;
        let nv = n[v] * krec;
        let nd = dot(n, a) * krec;
        let reci = 1.0 / (edge_b[u] * edge_c[v] - edge_b[v] * edge_c[u]);
        let bnu = edge_b[u] * reci;
        let bnv = -edge_b[v] * reci;
        let cnu = edge_c[v] * reci;
        let cnv = -edge_c[u] * reci;
        n = normalize(n);
        let triangle = Triangle {
            normal: normals.unwrap_or([n; 3]),
            vertex: [a, b, c],
            n,
            vertex_color_rgba: [0xFFFF_FFFF; 3],
            nu,
            nv,
            nd,
            k,
            bnu,
            bnv,
            cnu,
            cnv,
        };
        Object3d::new(Shape3d::Triangle(triangle), bbox, centroid)
    }

    pub fn set_color(&mut self, color: Vec3) {
        self.vertex_color_rgba = [pack_color(color); 3];
    }

    pub fn set_vertex_colors(&mut self, vc0: Vec3, vc1: Vec3, vc2: Vec3) {
        self.vertex_color_rgba = [pack_color(vc0), pack_color(vc1), pack_color(vc2)];
    }

    fn barycentric(&self, ray: &Ray, limit: f32) -> Option<(f32, f32, f32)> {
        let ku = S_MODULO[self.k + 1];
        let kv = S_MODULO[self.k + 2];
        let (o, d, a) = (ray.origin, ray.dir, self.vertex[0]);
        let lnd = 1.0 / (d[self.k] + self.nu * d[ku] + self.nv * d[kv]);
        let t = (self.nd - o[self.k] - self.nu * o[ku] - self.nv * o[kv]) * lnd;
        if !(limit > t && t > 0.0) {
            return None;
        }
        let hu = o[ku] + t * d[ku] - a[ku];
        let hv = o[kv] + t * d[kv] - a[kv];
        let beta = hv * self.bnu + hu * self.bnv;
        if beta < 0.0 {
            return None;
        }
        let gamma = hu * self.cnu + hv * self.cnv;
        if gamma < 0.0 {
            return None;
        }
        if (beta + gamma) > 1.0 {
            return None;
        }
        if dot(d, self.n) > 0.0 {
            return None;
        }
        Some((t, beta, gamma))
    }

    pub fn intersect(&self, object: &Object3d, index: usize, ray: &Ray, hit_info: &mut HitInfo) -> bool {
        let Some((t, u, v)) = self.barycentric(ray, hit_info.t_hit) else { return false };
        hit_info.t_hit = t;
        hit_info.hit_point = ray.at(t);
        let blended = add(add(scale(self.normal[0], 1.0 - u - v), scale(self.normal[1], u)), scale(self.normal[2], v));
        hit_info.hit_normal = normalize(blended);
        let mut normal = hit_info.hit_normal;
        object.material.generate(&mut normal, ray, hit_info);
        hit_info.hit_normal = normal;
        hit_info.hit_object = Some(index);
        true
    }

    pub fn intersect_p(&self, ray: &Ray, max_distance: f32) -> bool {
        self.barycentric(ray, max_distance).is_some()
    }

    pub fn diffuse_color(&self, hit_info: &HitInfo) -> Vec3 {
        let [c1, c2, c3] = self.vertex_color_rgba.map(unpack_color);
        let (u, v) = (hit_info.uv[0], hit_info.uv[1]);
        let w = 1.0 - u - v;
        add(add(scale(c1, w), scale(c2, u)), scale(c3, v))
    }
}
