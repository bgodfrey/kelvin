// Port of the glm 0.9.9 functions that KiCad 10.0.8's 3D viewer calls (column-major matrices, quaternions stored
// x, y, z, w, the right-handed clip space of OpenGL).

pub type Vec3 = [f32; 3];
pub type Vec4 = [f32; 4];
pub type Mat4 = [[f32; 4]; 4];
pub type Quat = [f32; 4];

pub const IDENTITY: Mat4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
pub const QUAT_IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn at_height([x, y]: [f32; 2], z: f32) -> Vec3 {
    [x, y, z]
}

pub fn add([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> Vec3 {
    [ax + bx, ay + by, az + bz]
}

pub fn sub([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> Vec3 {
    [ax - bx, ay - by, az - bz]
}

pub fn scale([vx, vy, vz]: Vec3, factor: f32) -> Vec3 {
    [vx * factor, vy * factor, vz * factor]
}

pub fn dot([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> f32 {
    ax * bx + ay * by + az * bz
}

pub fn cross([ax, ay, az]: Vec3, [bx, by, bz]: Vec3) -> Vec3 {
    [ay * bz - by * az, az * bx - bz * ax, ax * by - bx * ay]
}

pub fn length(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

pub fn normalize(v: Vec3) -> Vec3 {
    scale(v, 1.0 / dot(v, v).sqrt())
}

pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut result = [[0.0; 4]; 4];
    for (column, out) in result.iter_mut().enumerate() {
        for (row, value) in out.iter_mut().enumerate() {
            *value = a[0][row] * b[column][0] + a[1][row] * b[column][1] + a[2][row] * b[column][2] + a[3][row] * b[column][3];
        }
    }
    result
}

pub fn mul_vec4(m: &Mat4, [vx, vy, vz, vw]: Vec4) -> Vec4 {
    let mut result = [0.0; 4];
    for (row, value) in result.iter_mut().enumerate() {
        *value = m[0][row] * vx + m[1][row] * vy + m[2][row] * vz + m[3][row] * vw;
    }
    result
}

pub fn translation([vx, vy, vz]: Vec3) -> Mat4 {
    let mut result = IDENTITY;
    result[3] = [vx, vy, vz, 1.0];
    result
}

pub fn translate(m: &Mat4, [vx, vy, vz]: Vec3) -> Mat4 {
    let mut result = *m;
    result[3] = std::array::from_fn(|row| m[0][row] * vx + m[1][row] * vy + m[2][row] * vz + m[3][row]);
    result
}

pub fn scale_matrix(m: &Mat4, v: Vec3) -> Mat4 {
    let column = |i: usize| m[i].map(|x| x * v[i]);
    [column(0), column(1), column(2), m[3]]
}

pub fn inverse_transpose3(m: &Mat4) -> [Vec4; 3] {
    let a = |row: usize, column: usize| m[column][row];
    let cofactor = |r: usize, c: usize| {
        a((r + 1) % 3, (c + 1) % 3) * a((r + 2) % 3, (c + 2) % 3) - a((r + 1) % 3, (c + 2) % 3) * a((r + 2) % 3, (c + 1) % 3)
    };
    let det = a(0, 0) * cofactor(0, 0) + a(0, 1) * cofactor(0, 1) + a(0, 2) * cofactor(0, 2);
    std::array::from_fn(|column| [cofactor(0, column) / det, cofactor(1, column) / det, cofactor(2, column) / det, 0.0])
}

pub fn rotate(m: &Mat4, angle: f32, v: Vec3) -> Mat4 {
    let c = angle.cos();
    let s = angle.sin();
    let axis = normalize(v);
    let [temp_x, temp_y, temp_z] = scale(axis, 1.0 - c);
    let r = [
        [c + temp_x * axis[0], temp_x * axis[1] + s * axis[2], temp_x * axis[2] - s * axis[1]],
        [temp_y * axis[0] - s * axis[2], c + temp_y * axis[1], temp_y * axis[2] + s * axis[0]],
        [temp_z * axis[0] + s * axis[1], temp_z * axis[1] - s * axis[0], c + temp_z * axis[2]],
    ];
    let column = |i: usize| -> Vec4 {
        let mut out = [0.0; 4];
        for (row, value) in out.iter_mut().enumerate() {
            *value = m[0][row] * r[i][0] + m[1][row] * r[i][1] + m[2][row] * r[i][2];
        }
        out
    };
    [column(0), column(1), column(2), m[3]]
}

pub fn perspective(fovy: f32, aspect: f32, z_near: f32, z_far: f32) -> Mat4 {
    let tan_half_fovy = (fovy / 2.0).tan();
    let mut result = [[0.0; 4]; 4];
    result[0][0] = 1.0 / (aspect * tan_half_fovy);
    result[1][1] = 1.0 / tan_half_fovy;
    result[2][2] = -(z_far + z_near) / (z_far - z_near);
    result[2][3] = -1.0;
    result[3][2] = -(2.0 * z_far * z_near) / (z_far - z_near);
    result
}

pub fn ortho(left: f32, right: f32, bottom: f32, top: f32, z_near: f32, z_far: f32) -> Mat4 {
    let mut result = IDENTITY;
    result[0][0] = 2.0 / (right - left);
    result[1][1] = 2.0 / (top - bottom);
    result[2][2] = -2.0 / (z_far - z_near);
    result[3][0] = -(right + left) / (right - left);
    result[3][1] = -(top + bottom) / (top - bottom);
    result[3][2] = -(z_far + z_near) / (z_far - z_near);
    result
}

pub fn inverse(m: &Mat4) -> Mat4 {
    let coef00 = m[2][2] * m[3][3] - m[3][2] * m[2][3];
    let coef02 = m[1][2] * m[3][3] - m[3][2] * m[1][3];
    let coef03 = m[1][2] * m[2][3] - m[2][2] * m[1][3];
    let coef04 = m[2][1] * m[3][3] - m[3][1] * m[2][3];
    let coef06 = m[1][1] * m[3][3] - m[3][1] * m[1][3];
    let coef07 = m[1][1] * m[2][3] - m[2][1] * m[1][3];
    let coef08 = m[2][1] * m[3][2] - m[3][1] * m[2][2];
    let coef10 = m[1][1] * m[3][2] - m[3][1] * m[1][2];
    let coef11 = m[1][1] * m[2][2] - m[2][1] * m[1][2];
    let coef12 = m[2][0] * m[3][3] - m[3][0] * m[2][3];
    let coef14 = m[1][0] * m[3][3] - m[3][0] * m[1][3];
    let coef15 = m[1][0] * m[2][3] - m[2][0] * m[1][3];
    let coef16 = m[2][0] * m[3][2] - m[3][0] * m[2][2];
    let coef18 = m[1][0] * m[3][2] - m[3][0] * m[1][2];
    let coef19 = m[1][0] * m[2][2] - m[2][0] * m[1][2];
    let coef20 = m[2][0] * m[3][1] - m[3][0] * m[2][1];
    let coef22 = m[1][0] * m[3][1] - m[3][0] * m[1][1];
    let coef23 = m[1][0] * m[2][1] - m[2][0] * m[1][1];
    let fac0 = [coef00, coef00, coef02, coef03];
    let fac1 = [coef04, coef04, coef06, coef07];
    let fac2 = [coef08, coef08, coef10, coef11];
    let fac3 = [coef12, coef12, coef14, coef15];
    let fac4 = [coef16, coef16, coef18, coef19];
    let fac5 = [coef20, coef20, coef22, coef23];
    let vec0 = [m[1][0], m[0][0], m[0][0], m[0][0]];
    let vec1 = [m[1][1], m[0][1], m[0][1], m[0][1]];
    let vec2 = [m[1][2], m[0][2], m[0][2], m[0][2]];
    let vec3 = [m[1][3], m[0][3], m[0][3], m[0][3]];
    let combine = |a: Vec4, fa: Vec4, b: Vec4, fb: Vec4, c: Vec4, fc: Vec4, sign: Vec4| -> Vec4 {
        let mut out = [0.0; 4];
        for i in 0..4 {
            out[i] = (a[i] * fa[i] - b[i] * fb[i] + c[i] * fc[i]) * sign[i];
        }
        out
    };
    let sign_a = [1.0, -1.0, 1.0, -1.0];
    let sign_b = [-1.0, 1.0, -1.0, 1.0];
    let inv0 = combine(vec1, fac0, vec2, fac1, vec3, fac2, sign_a);
    let inv1 = combine(vec0, fac0, vec2, fac3, vec3, fac4, sign_b);
    let inv2 = combine(vec0, fac1, vec1, fac3, vec3, fac5, sign_a);
    let inv3 = combine(vec0, fac2, vec1, fac4, vec2, fac5, sign_b);
    let row0 = [inv0[0], inv1[0], inv2[0], inv3[0]];
    let dot0 = [m[0][0] * row0[0], m[0][1] * row0[1], m[0][2] * row0[2], m[0][3] * row0[3]];
    let dot1 = (dot0[0] + dot0[1]) + (dot0[2] + dot0[3]);
    let one_over_determinant = 1.0 / dot1;
    let column = |v: Vec4| [v[0] * one_over_determinant, v[1] * one_over_determinant, v[2] * one_over_determinant, v[3] * one_over_determinant];
    [column(inv0), column(inv1), column(inv2), column(inv3)]
}

pub fn quat_cast(m: &Mat4) -> Quat {
    let four_x_squared_minus1 = m[0][0] - m[1][1] - m[2][2];
    let four_y_squared_minus1 = m[1][1] - m[0][0] - m[2][2];
    let four_z_squared_minus1 = m[2][2] - m[0][0] - m[1][1];
    let four_w_squared_minus1 = m[0][0] + m[1][1] + m[2][2];
    let mut biggest_index = 0;
    let mut four_biggest_squared_minus1 = four_w_squared_minus1;
    if four_x_squared_minus1 > four_biggest_squared_minus1 {
        four_biggest_squared_minus1 = four_x_squared_minus1;
        biggest_index = 1;
    }
    if four_y_squared_minus1 > four_biggest_squared_minus1 {
        four_biggest_squared_minus1 = four_y_squared_minus1;
        biggest_index = 2;
    }
    if four_z_squared_minus1 > four_biggest_squared_minus1 {
        four_biggest_squared_minus1 = four_z_squared_minus1;
        biggest_index = 3;
    }
    let biggest_val = (four_biggest_squared_minus1 + 1.0).sqrt() * 0.5;
    let mult = 0.25 / biggest_val;
    let (w, x, y, z) = match biggest_index {
        0 => (biggest_val, (m[1][2] - m[2][1]) * mult, (m[2][0] - m[0][2]) * mult, (m[0][1] - m[1][0]) * mult),
        1 => ((m[1][2] - m[2][1]) * mult, biggest_val, (m[0][1] + m[1][0]) * mult, (m[2][0] + m[0][2]) * mult),
        2 => ((m[2][0] - m[0][2]) * mult, (m[0][1] + m[1][0]) * mult, biggest_val, (m[1][2] + m[2][1]) * mult),
        _ => ((m[0][1] - m[1][0]) * mult, (m[2][0] + m[0][2]) * mult, (m[1][2] + m[2][1]) * mult, biggest_val),
    };
    [x, y, z, w]
}

pub fn mat4_cast(q: Quat) -> Mat4 {
    let [x, y, z, w] = q;
    let (qxx, qyy, qzz) = (x * x, y * y, z * z);
    let (qxz, qxy, qyz) = (x * z, x * y, y * z);
    let (qwx, qwy, qwz) = (w * x, w * y, w * z);
    [
        [1.0 - 2.0 * (qyy + qzz), 2.0 * (qxy + qwz), 2.0 * (qxz - qwy), 0.0],
        [2.0 * (qxy - qwz), 1.0 - 2.0 * (qxx + qzz), 2.0 * (qyz + qwx), 0.0],
        [2.0 * (qxz + qwy), 2.0 * (qyz - qwx), 1.0 - 2.0 * (qxx + qyy), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

pub fn conjugate(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

pub fn quat_dot(a: Quat, b: Quat) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

pub fn quat_normalize(q: Quat) -> Quat {
    let len = quat_dot(q, q).sqrt();
    if len <= 0.0 {
        return QUAT_IDENTITY;
    }
    let one_over_len = 1.0 / len;
    [q[0] * one_over_len, q[1] * one_over_len, q[2] * one_over_len, q[3] * one_over_len]
}

pub fn slerp(x: Quat, y: Quat, a: f32) -> Quat {
    let mut z = y;
    let mut cos_theta = quat_dot(x, y);
    if cos_theta < 0.0 {
        z = [-y[0], -y[1], -y[2], -y[3]];
        cos_theta = -cos_theta;
    }
    if cos_theta > 1.0 - f32::EPSILON {
        let mix = |p: f32, q: f32| p * (1.0 - a) + q * a;
        return [mix(x[0], z[0]), mix(x[1], z[1]), mix(x[2], z[2]), mix(x[3], z[3])];
    }
    let angle = cos_theta.acos();
    let (sa, sb, s) = (((1.0 - a) * angle).sin(), (a * angle).sin(), angle.sin());
    [(sa * x[0] + sb * z[0]) / s, (sa * x[1] + sb * z[1]) / s, (sa * x[2] + sb * z[2]) / s, (sa * x[3] + sb * z[3]) / s]
}
