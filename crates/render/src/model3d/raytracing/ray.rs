// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/ray.cpp (RAY, RAY2D and the free IntersectSegment).

use crate::model3d::glm::Vec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RayClassification {
    Mmm,
    Mmp,
    Mpm,
    Mpp,
    Pmm,
    Pmp,
    Ppm,
    Ppp,
    Poo,
    Moo,
    Opo,
    Omo,
    Oop,
    Oom,
    Omm,
    Omp,
    Opm,
    Opp,
    Mom,
    Mop,
    Pom,
    Pop,
    Mmo,
    Mpo,
    Pmo,
    Ppo,
}

#[derive(Debug, Clone, Copy)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
    pub classification: RayClassification,
    pub inv_dir: Vec3,
    pub ibyj: f32,
    pub jbyi: f32,
    pub kbyj: f32,
    pub jbyk: f32,
    pub ibyk: f32,
    pub kbyi: f32,
    pub c_xy: f32,
    pub c_xz: f32,
    pub c_yx: f32,
    pub c_yz: f32,
    pub c_zx: f32,
    pub c_zy: f32,
    pub dir_is_neg: [bool; 3],
    pub sign_class: u8,
}

fn direction_sign(component: f32) -> u8 {
    if component < 0.0 {
        0
    } else if component == 0.0 {
        1
    } else {
        2
    }
}

fn classify(dir: Vec3) -> RayClassification {
    use RayClassification::*;
    let [x, y, z] = dir;
    if x < 0.0 {
        if y < 0.0 {
            if z < 0.0 {
                Mmm
            } else if z > 0.0 {
                Mmp
            } else {
                Mmo
            }
        } else if z < 0.0 {
            if y == 0.0 { Mom } else { Mpm }
        } else if y == 0.0 && z == 0.0 {
            Moo
        } else if z == 0.0 {
            Mpo
        } else if y == 0.0 {
            Mop
        } else {
            Mpp
        }
    } else if y < 0.0 {
        if z < 0.0 {
            if x == 0.0 { Omm } else { Pmm }
        } else if x == 0.0 && z == 0.0 {
            Omo
        } else if z == 0.0 {
            Pmo
        } else if x == 0.0 {
            Omp
        } else {
            Pmp
        }
    } else if z < 0.0 {
        if x == 0.0 && y == 0.0 {
            Oom
        } else if x == 0.0 {
            Opm
        } else if y == 0.0 {
            Pom
        } else {
            Ppm
        }
    } else if x == 0.0 {
        if y == 0.0 {
            Oop
        } else if z == 0.0 {
            Opo
        } else {
            Opp
        }
    } else if y == 0.0 && z == 0.0 {
        Poo
    } else if y == 0.0 {
        Pop
    } else if z == 0.0 {
        Ppo
    } else {
        Ppp
    }
}

impl Ray {
    pub fn init(origin: Vec3, dir: Vec3) -> Ray {
        let inv_dir = [1.0 / dir[0], 1.0 / dir[1], 1.0 / dir[2]];
        let ibyj = dir[0] * inv_dir[1];
        let jbyi = dir[1] * inv_dir[0];
        let jbyk = dir[1] * inv_dir[2];
        let kbyj = dir[2] * inv_dir[1];
        let ibyk = dir[0] * inv_dir[2];
        let kbyi = dir[2] * inv_dir[0];
        Ray {
            origin,
            dir,
            classification: classify(dir),
            inv_dir,
            ibyj,
            jbyi,
            kbyj,
            jbyk,
            ibyk,
            kbyi,
            c_xy: origin[1] - jbyi * origin[0],
            c_xz: origin[2] - kbyi * origin[0],
            c_yx: origin[0] - ibyj * origin[1],
            c_yz: origin[2] - kbyj * origin[1],
            c_zx: origin[0] - ibyk * origin[2],
            c_zy: origin[1] - jbyk * origin[2],
            dir_is_neg: [dir[0] < 0.0, dir[1] < 0.0, dir[2] < 0.0],
            sign_class: direction_sign(dir[0]) * 9 + direction_sign(dir[1]) * 3 + direction_sign(dir[2]),
        }
    }

    pub fn at(&self, t: f32) -> Vec3 {
        [self.origin[0] + self.dir[0] * t, self.origin[1] + self.dir[1] * t, self.origin[2] + self.dir[2] * t]
    }

}

#[derive(Debug, Clone, Copy)]
pub struct Ray2d {
    pub origin: [f32; 2],
    pub dir: [f32; 2],
    pub inv_dir: [f32; 2],
}

impl Ray2d {
    pub fn new(origin: [f32; 2], dir: [f32; 2]) -> Ray2d {
        Ray2d { origin, dir, inv_dir: [1.0 / dir[0], 1.0 / dir[1]] }
    }

    pub fn at(&self, t: f32) -> [f32; 2] {
        [self.origin[0] + self.dir[0] * t, self.origin[1] + self.dir[1] * t]
    }
}

pub fn intersect_segment([start_a_x, start_a_y]: [f32; 2], [end_minus_start_a_x, end_minus_start_a_y]: [f32; 2], [start_b_x, start_b_y]: [f32; 2], [end_minus_start_b_x, end_minus_start_b_y]: [f32; 2]) -> bool {
    let rxs = end_minus_start_a_x * end_minus_start_b_y - end_minus_start_a_y * end_minus_start_b_x;
    if rxs.abs() <= f32::EPSILON {
        return false;
    }
    let inv_rxs = 1.0 / rxs;
    let [pq_x, pq_y] = [start_b_x - start_a_x, start_b_y - start_a_y];
    let t = (pq_x * end_minus_start_b_y - pq_y * end_minus_start_b_x) * inv_rxs;
    if !(0.0..=1.0).contains(&t) {
        return false;
    }
    let u = (pq_x * end_minus_start_a_y - pq_y * end_minus_start_a_x) * inv_rxs;
    (0.0..=1.0).contains(&u)
}
