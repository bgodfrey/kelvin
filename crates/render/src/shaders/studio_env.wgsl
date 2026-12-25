struct Softbox {
    center: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    color: vec4<f32>,
};

struct Env {
    boxes: array<Softbox, 6>,
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    ground: vec4<f32>,
    params: vec4<f32>,
};

struct Face {
    face: u32,
    size: f32,
    roughness: f32,
    samples: u32,
};

@group(0) @binding(0) var<uniform> env: Env;
@group(0) @binding(1) var<uniform> face: Face;

const PI: f32 = 3.14159265;

fn env_radiance(d: vec3<f32>) -> vec3<f32> {
    let up = d.z;
    var c: vec3<f32>;
    if up >= 0.0 {
        c = mix(env.horizon.rgb, env.zenith.rgb, pow(up, env.zenith.w));
    } else {
        c = mix(env.horizon.rgb, env.ground.rgb, smoothstep(0.0, env.ground.w, -up));
    }
    let count = u32(env.params.x);
    for (var i = 0u; i < count; i++) {
        let b = env.boxes[i];
        let cd = dot(d, b.center.xyz);
        if cd <= 0.0 {
            continue;
        }
        let x = abs(dot(d, b.right.xyz) / cd) / b.right.w;
        let y = abs(dot(d, b.up.xyz) / cd) / b.up.w;
        let soft = b.center.w;
        let mask = (1.0 - smoothstep(1.0 - soft, 1.0, x)) * (1.0 - smoothstep(1.0 - soft, 1.0, y));
        let height = dot(d, b.up.xyz) / (cd * b.up.w);
        let falloff = 1.0 - b.color.w * (0.5 + 0.44 * height + x * x * 0.15);
        c += b.color.rgb * mask * max(falloff, 0.0);
    }
    return c;
}

fn face_direction(uv: vec2<f32>, f: u32) -> vec3<f32> {
    let u = uv.x * 2.0 - 1.0;
    let v = uv.y * 2.0 - 1.0;
    switch f {
        case 0u: { return normalize(vec3<f32>(1.0, -v, -u)); }
        case 1u: { return normalize(vec3<f32>(-1.0, -v, u)); }
        case 2u: { return normalize(vec3<f32>(u, 1.0, v)); }
        case 3u: { return normalize(vec3<f32>(u, -1.0, -v)); }
        case 4u: { return normalize(vec3<f32>(u, -v, 1.0)); }
        default: { return normalize(vec3<f32>(-u, -v, -1.0)); }
    }
}

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn radical_inverse(bits_in: u32) -> f32 {
    var bits = bits_in;
    bits = (bits << 16u) | (bits >> 16u);
    bits = ((bits & 0x55555555u) << 1u) | ((bits & 0xAAAAAAAAu) >> 1u);
    bits = ((bits & 0x33333333u) << 2u) | ((bits & 0xCCCCCCCCu) >> 2u);
    bits = ((bits & 0x0F0F0F0Fu) << 4u) | ((bits & 0xF0F0F0F0u) >> 4u);
    bits = ((bits & 0x00FF00FFu) << 8u) | ((bits & 0xFF00FF00u) >> 8u);
    return f32(bits) * 2.3283064365386963e-10;
}

fn hammersley(i: u32, n: u32) -> vec2<f32> {
    return vec2<f32>(f32(i) / f32(n), radical_inverse(i));
}

fn basis(n: vec3<f32>) -> mat3x3<f32> {
    let helper = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(n.z) < 0.999);
    let t = normalize(cross(helper, n));
    let b = cross(n, t);
    return mat3x3<f32>(t, b, n);
}

fn importance_sample_ggx(xi: vec2<f32>, n: vec3<f32>, roughness: f32) -> vec3<f32> {
    let a = roughness * roughness;
    let phi = 2.0 * PI * xi.x;
    let cos_theta = sqrt((1.0 - xi.y) / (1.0 + (a * a - 1.0) * xi.y));
    let sin_theta = sqrt(1.0 - cos_theta * cos_theta);
    let h = vec3<f32>(sin_theta * cos(phi), sin_theta * sin(phi), cos_theta);
    return normalize(basis(n) * h);
}

@fragment
fn fs_specular(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let n = face_direction(pos.xy / face.size, face.face);
    if face.roughness <= 0.0 {
        return vec4<f32>(env_radiance(n), 1.0);
    }
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    for (var i = 0u; i < face.samples; i++) {
        let h = importance_sample_ggx(hammersley(i, face.samples), n, face.roughness);
        let l = normalize(2.0 * dot(n, h) * h - n);
        let n_dot_l = dot(n, l);
        if n_dot_l > 0.0 {
            sum += env_radiance(l) * n_dot_l;
            weight += n_dot_l;
        }
    }
    return vec4<f32>(sum / max(weight, 1e-4), 1.0);
}

@fragment
fn fs_irradiance(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let n = face_direction(pos.xy / face.size, face.face);
    let frame = basis(n);
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < face.samples; i++) {
        let xi = hammersley(i, face.samples);
        let phi = 2.0 * PI * xi.x;
        let cos_theta = sqrt(1.0 - xi.y);
        let sin_theta = sqrt(xi.y);
        let l = frame * vec3<f32>(sin_theta * cos(phi), sin_theta * sin(phi), cos_theta);
        sum += env_radiance(normalize(l));
    }
    return vec4<f32>(sum / f32(face.samples), 1.0);
}

fn geometry_schlick_ibl(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    let k = roughness * roughness / 2.0;
    let gv = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let gl = n_dot_l / (n_dot_l * (1.0 - k) + k);
    return gv * gl;
}

@fragment
fn fs_brdf(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / face.size;
    let n_dot_v = max(uv.x, 1e-3);
    let roughness = max(1.0 - uv.y, 0.02);
    let v = vec3<f32>(sqrt(1.0 - n_dot_v * n_dot_v), 0.0, n_dot_v);
    let n = vec3<f32>(0.0, 0.0, 1.0);
    var a = 0.0;
    var b = 0.0;
    for (var i = 0u; i < face.samples; i++) {
        let h = importance_sample_ggx(hammersley(i, face.samples), n, roughness);
        let l = normalize(2.0 * dot(v, h) * h - v);
        let n_dot_l = max(l.z, 0.0);
        let n_dot_h = max(h.z, 0.0);
        let v_dot_h = max(dot(v, h), 0.0);
        if n_dot_l > 0.0 {
            let g = geometry_schlick_ibl(n_dot_v, n_dot_l, roughness);
            let g_vis = g * v_dot_h / (n_dot_h * n_dot_v);
            let fc = pow(1.0 - v_dot_h, 5.0);
            a += (1.0 - fc) * g_vis;
            b += fc * g_vis;
        }
    }
    return vec4<f32>(a / f32(face.samples), b / f32(face.samples), 0.0, 1.0);
}
