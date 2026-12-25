use std::ops::{Add, Mul, Sub};

pub fn add<T: Add<Output = T>>([ax, ay, az]: [T; 3], [bx, by, bz]: [T; 3]) -> [T; 3] {
    [ax + bx, ay + by, az + bz]
}

pub fn sub<T: Sub<Output = T>>([ax, ay, az]: [T; 3], [bx, by, bz]: [T; 3]) -> [T; 3] {
    [ax - bx, ay - by, az - bz]
}

pub fn dot<T: Copy + Add<Output = T> + Mul<Output = T>>([ax, ay, az]: [T; 3], [bx, by, bz]: [T; 3]) -> T {
    ax * bx + ay * by + az * bz
}

pub fn cross<T: Copy + Sub<Output = T> + Mul<Output = T>>([ax, ay, az]: [T; 3], [bx, by, bz]: [T; 3]) -> [T; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

pub fn length(v: [f64; 3]) -> f64 {
    dot(v, v).sqrt()
}
