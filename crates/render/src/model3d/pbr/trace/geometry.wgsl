struct Panel {
    center: vec4f,
    u: vec4f,
    v: vec4f,
    emission: vec4f,
};

struct Frame {
    eye: mat4x4f,
    lens: vec4f,
    plane: vec4f,
    board: vec4f,
    mask: array<vec4f, 2>,
    silk: array<vec4f, 2>,
    layers: array<vec4f, 2>,
    finish: vec4f,
    body: vec4f,
    boardz: vec4f,
    stage: vec4f,
    floor: vec4f,
    sky: vec4f,
    lights: array<Panel, 5>,
    edge: vec4f,
    base: vec4f,
    tree: vec4u,
    tile: vec4u,
};

struct Node {
    lo: vec3f,
    next: u32,
    hi: vec3f,
    first: u32,
};

struct Object {
    inv: mat4x4f,
    root: u32,
    end: u32,
    opacity: f32,
    first: u32,
    lo: vec3f,
    kind: u32,
    hi: vec3f,
    count: u32,
    bands: array<u32, 5>,
};

struct Triangle {
    a: vec3f,
    material: u32,
    b: vec3f,
    color: u32,
    c: vec3f,
    na: u32,
    nb: u32,
    nc: u32,
    cb: u32,
    cc: u32,
    edge: vec4u,
};

struct Pixel {
    light: vec4f,
    color: vec4f,
    normal: vec4f,
};

@group(0) @binding(0) var<uniform> f: Frame;
@group(0) @binding(2) var<storage, read> triangles: array<Triangle>;
@group(0) @binding(3) var<storage, read> objects: array<Object>;
@group(0) @binding(4) var<storage, read_write> film: array<Pixel>;
@group(0) @binding(5) var surface: texture_2d_array<f32>;
@group(0) @binding(6) var slope: texture_2d_array<f32>;
@group(0) @binding(7) var linear: sampler;

const MISS = 0xffffffffu;
const GROUND = 0xfffffffeu;
const PI = 3.14159265;

struct Hit {
    t: f32,
    index: u32,
    object: u32,
    uv: vec2f,
};

fn hash(x: u32) -> u32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return h ^ (h >> 22u);
}

var<private> seed: u32;
var<private> sample_id: u32;

fn rand() -> f32 {
    seed += 1u;
    return f32(hash(seed) >> 8u) * (1.0 / 16777216.0);
}

fn sequence(step: vec2f) -> vec2f {
    return fract(vec2f(rand(), rand()) + f32(sample_id) * step);
}

fn reciprocal(d: vec3f) -> vec3f {
    return 1.0 / select(d, vec3f(1e-20), abs(d) < vec3f(1e-20));
}

fn ground(o: vec3f, d: vec3f, distance: f32) -> Hit {
    var hit = Hit(distance, MISS, 0u, vec2f(0.0));
    let plane = (f.plane.x - o.z) * reciprocal(d).z;
    if d.z * f.plane.y < 0.0 && plane > 0.000001 && plane < distance {
        hit.t = plane;
        hit.index = GROUND;
    }
    return hit;
}

struct Material {
    n: vec3f,
    geometric: vec3f,
    base: vec3f,
    f0: vec3f,
    rough: f32,
    buried: vec3f,
};

fn srgb(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

fn grain(mm: vec3f) -> f32 {
    let p = bitcast<vec3u>(vec3i(floor(mm * 27.0)));
    return f32(hash(p.x ^ hash(p.y ^ hash(p.z))) >> 8u) / 16777216.0 - 0.5;
}

fn visible(tri: Triangle, opacity: f32, shadow: bool) -> bool {
    let kind = tri.material & 255u;
    if kind != 3u && kind != 7u { return true; }
    let alpha = unpack4x8unorm(tri.color).w;
    let coverage = select(alpha, 1.0, kind == 7u && !shadow && alpha > 0.0);
    return rand() < opacity * coverage;
}

fn stone(p: vec2f) -> f32 {
    let cell = floor(p);
    let d = fract(p);
    let t = d * d * (3.0 - 2.0 * d);
    let q = vec3f(cell, 0.0);
    return mix(mix(grain(q), grain(q + vec3f(1,0,0)), t.x), mix(grain(q + vec3f(0,1,0)), grain(q + vec3f(1,1,0)), t.x), t.y);
}

fn material(hit: Hit, pos: vec3f, view: vec3f) -> Material {
    let up = vec3f(0.0, 0.0, f.plane.y);
    if hit.index == GROUND {
        let offset = (pos.xy - f.board.xy - 0.5 * f.board.zw) / max(f.board.z, f.board.w);
        let x = dot(offset, f.eye[0].xy);
        let y = dot(offset, vec2f(-f.eye[0].y, f.eye[0].x)) * f.plane.y;
        let sweep = smoothstep(-0.68, 0.71, 0.56 * x + y);
        if f.stage.x == 1.0 {
            let glow = vec2f(x - 0.26, (y - 0.21) * 0.72);
            let reflected = (0.050 + 1.3 * exp(-4.4 * dot(glow, glow))) * (0.93 + 0.14 * stone(pos.xy / f.plane.z * 4.0));
            return Material(up, up, f.floor.rgb * reflected, vec3f(0.03), 0.09, vec3f(0.0));
        }
        if f.stage.x == 2.0 {
            let uv = pos.xy / f.plane.z * vec2f(2.1, 3.2);
            let h = stone(uv);
            let slope = vec2f(stone(uv + vec2f(0.3,0.0)), stone(uv + vec2f(0.0,0.3))) - h;
            let normal = normalize(up + vec3f(slope * 0.28, 0.0));
            let grit = 1.0 + 0.26 * h + 0.16 * stone(uv * 0.28) + 0.13 * stone(uv * 3.0);
            let pool = 1.0 - smoothstep(0.18, 0.80, length(vec2f(0.88*x + 0.14, y - 0.06)));
            return Material(normal, up, f.floor.rgb * grit * (0.065 + 1.25 * pool), vec3f(0.035), 0.57 + 0.14 * h, vec3f(0.0));
        }
        if f.stage.x == 3.0 {
            let paper = 1.05 - 0.21 * sweep + 0.035 * stone(pos.xy / f.plane.z * 6.0);
            return Material(up, up, f.floor.rgb * paper, vec3f(0.02), 0.87, vec3f(0.0));
        }
        if f.stage.x == 4.0 {
            return Material(up, up, f.floor.rgb * (0.24 + 1.50 * sweep), vec3f(0.02), 0.78, vec3f(0.0));
        }
        let spot = vec2f(x - 0.21, 0.62 * y - 0.19);
        let pool = select(1.0, 0.15 + 1.76 * exp(-5.2 * dot(spot, spot)), f.boardz.w > 0.0);
        let paper = pool * f.floor.rgb * (1.0 + 0.027 * grain(pos / f.plane.z * 0.23)) * mix(vec3f(1.03, 1.01, 0.99), vec3f(0.53, 0.56, 0.60), sweep);
        return Material(up, up, paper, vec3f(min(0.025, f.floor.g * 0.35)), f.floor.w, vec3f(0.0));
    }
    let tri = triangles[hit.index];
    let obj = objects[hit.object];
    let weights = vec3f(1.0 - hit.uv.x - hit.uv.y, hit.uv);
    let local = unpack4x8snorm(tri.na).xyz * weights.x + unpack4x8snorm(tri.nb).xyz * weights.y + unpack4x8snorm(tri.nc).xyz * weights.z;
    let normals = transpose(mat3x3f(obj.inv[0].xyz, obj.inv[1].xyz, obj.inv[2].xyz));
    var geo = normalize(normals * cross(tri.b - tri.a, tri.c - tri.a));
    geo = faceForward(geo, -view, geo);
    var n = normalize(normals * local);
    n = faceForward(n, -view, n);
    if dot(local, local) < 1e-7 || dot(n, geo) < 0.1 { n = geo; }
    let mm = pos / f.plane.z;
    let pixel = 2.0 * f.lens.z * f.lens.x / (f32(f.tree.z) * f.plane.z);
    let detail = 1.0 / sqrt(1.0 + 480.0 * pixel * pixel);
    let fleck = grain(mm) * detail;
    if tri.material == 4u {
        if f.base.w != 0.0 {
            let meniscus = grain(mm * 0.94);
            let tilt = vec3f(grain(mm * 3.7), grain(mm * 3.7 + 1.7), 0.0);
            n = normalize(n + vec3f(n.xy * meniscus * 0.32, 0.0) + tilt * 0.060);
            return Material(n, geo, vec3f(0.0), vec3f(0.69, 0.70, 0.72), 0.19 + meniscus * 0.084, vec3f(0.0));
        }
        return Material(n, geo, vec3f(0.0), mix(vec3f(0.71, 0.71, 0.72), f.finish.rgb, 0.065), 0.155 + fleck * 0.025, vec3f(0.0));
    }
    if tri.material == 6u {
        return Material(n, geo, vec3f(0.75), vec3f(0.035), 0.51, vec3f(0.0));
    }
    if tri.material == 5u {
        return Material(n, geo, vec3f(0.24, 0.245, 0.23) * (1.0 + fleck * 0.34), vec3f(0.018), 0.72 + fleck * 0.13, vec3f(0.0));
    }
    if tri.material == 2u {
        let depth = min(f.boardz.x - pos.z, pos.z - f.boardz.y) / f.plane.z;
        let cavity = smoothstep(0.0, 0.5, depth);
        return Material(n, geo, vec3f(0.0), f.finish.rgb * (1.0 - 0.69 * cavity), f.finish.w + cavity * 0.14, vec3f(0.0));
    }
    if tri.material == 1u {
        let core = srgb(f.body.rgb);
        let uv = (pos.xy - f.board.xy) / f.board.zw * vec2f(1.0, -1.0) + vec2f(0.0, 1.0);
        if abs(geo.z) < 0.5 {
            let depth = vec2f(f.boardz.x - pos.z, pos.z - f.boardz.y) / f.plane.z;
            let face = select(1u, 0u, depth.x < depth.y);
            let dist = max(0.0, depth[face]);
            let opening = textureSampleLevel(surface, linear, uv, i32(face), 0.0).g;
            let coating = (1.0 - smoothstep(0.018, 0.055, dist)) * f.layers[face].y * (1.0 - opening);
            let milling = sin(dot(mm.xy, vec2f(57.0, 67.0)) + 0.35 * sin(5.0 * mm.z));
            let scatter = exp(-dist * 2.4);
            let warp = sin(dot(mm.xy, vec2f(17.0, 13.0)));
            let glass = cos(36.0 * mm.z + 0.54 * warp);
            let cut = mix(core, vec3f(0.27, 0.22, 0.105), 0.89) * (0.75 + 0.30 * scatter + fleck * 0.26 + 0.065 * milling + glass * (0.12 + 0.06 * warp));
            return Material(n, geo, mix(cut, srgb(f.mask[face].rgb), coating), vec3f(0.04), 0.63, vec3f(0.0));
        }
        let side = select(1u, 0u, local.z > 0.0);
        let layer = textureSampleLevel(surface, linear, uv, i32(side), 0.0).rgb;
        let bump = textureSampleLevel(slope, linear, uv, i32(side), 0.0).rg;
        let copper = layer.r * f.layers[side].x;
        let opening = max(layer.g, 1.0 - f.layers[side].y);
        let ink = smoothstep(0.0, 1.0, layer.b + 0.11 * fleck) * f.layers[side].z * (1.0 - opening);
        let bare = opening * (1.0 - copper);
        let ripple = vec2f(grain(mm * 0.31), grain(mm * 0.31 + 0.44)) * detail;
        let relief = bump * (1.76 / (1.0 + 2.7 * length(bump)));
        n = normalize(n + vec3f((-relief + ripple * 0.010 + fleck * 0.012) * (1.0 - 0.72 * bare), 0.0));
        let dye = srgb(f.mask[side].rgb);
        let path = 0.5 + 0.5 / sqrt(1.0 - 0.42 * (1.0 - pow(max(dot(n, view), 0.0), 2.0)));
        let transmittance = pow(max(dye, vec3f(0.0001)), vec3f(path * mix(0.97, 0.59, copper)));
        let fabric = fleck * 0.012;
        let laminate = dye * 0.42 + transmittance * core * 0.19;
        let plated = dye * 0.61 + transmittance * vec3f(0.15, 0.23, 0.17);
        let mask = mix(laminate, plated, copper) * (1.0 + fabric);
        let base = mix(mix(mask, core, opening), srgb(f.silk[side].rgb) * vec3f(0.76, 0.75, 0.72), ink);
        let metal = copper * opening;
        let buried = transmittance * vec3f(0.24, 0.23, 0.18) * copper * (1.0 - opening) * (1.0 - ink);
        let gloss = select(f.sky.w - 0.035 * copper, 0.35 - 0.09 * copper, f.base.w != 0.0);
        let rough = mix(mix(gloss, 0.62, max(ink, opening)), f.finish.w, metal);
        return Material(n, geo, base * (1.0 - metal), mix(vec3f(select(0.009, 0.026, f.base.w != 0.0)) + 0.014 * dye, f.finish.rgb, metal), rough + 0.028 * fleck, buried);
    }
    let params = unpack4x8unorm(tri.material);
    let c = unpack4x8unorm(tri.color) * weights.x + unpack4x8unorm(tri.cb) * weights.y + unpack4x8unorm(tri.cc) * weights.z;
    let kind = tri.material & 255u;
    if kind == 8u || kind == 9u {
        let albedo = srgb(c.rgb);
        var normal = n + vec3f(grain(mm * 0.9), grain(mm * 0.9 + 0.31), grain(mm * 0.9 + 0.67)) * detail * 0.05 * smoothstep(0.3, 0.6, params.z);
        if kind == 9u {
            normal += normalize(normals[1]) * grain(mm * vec3f(0.035, 2.6, 2.6)) * (0.05 + 0.13 * detail);
        }
        let rough = mix(params.z, 0.1, params.w);
        return Material(normalize(normal), geo, albedo * (1.0 - params.y), mix(vec3f(0.045), albedo, params.y), rough, vec3f(0.0));
    }
    let conductor = select(vec3f(0.71, 0.71, 0.72), vec3f(1.0, 0.69, 0.23), c.r - c.b > 0.22);
    if f.boardz.z == 0.0 {
        return Material(n, geo, srgb(c.rgb) * (1.0 - params.y), mix(vec3f(0.04), conductor, params.y), params.z, vec3f(0.0));
    }
    let area = length(cross(tri.b - tri.a, tri.c - tri.a));
    let altitudes = area / max(vec3f(1e-7), vec3f(length(tri.c - tri.b), length(tri.a - tri.c), length(tri.b - tri.a)));
    var rounded = n;
    for (var k = 0u; k < 3u; k++) {
        let bevel = 1.0 - smoothstep(0.0, min(mix(0.23, 0.13, params.y), altitudes[k] * 0.25), weights[k] * altitudes[k]);
        if tri.edge[k] != 0u && bevel > 0.0 {
            var other = normalize(normals * unpack4x8snorm(tri.edge[k]).xyz);
            if dot(normals * cross(tri.b - tri.a, tri.c - tri.a), geo) < 0.0 { other = -other; }
            rounded += bevel * other;
        }
    }
    let unrounded = n;
    if dot(rounded, view) > 0.0 { n = normalize(rounded); }
    let point = tri.a * weights.x + tri.b * weights.y + tri.c * weights.z;
    let size = max(obj.hi - obj.lo, vec3f(0.001));
    let uvw = (point - obj.lo) / size;
    let batch = grain(obj.inv[3].xyz);
    let grit = point * vec3f(6.4, 6.4, 5.7) + 3.1 * point.yzx - 2.3 * point.zxy;
    let fine = vec3f(grain(grit), grain(grit + 0.61), grain(grit + 0.33)) * detail;
    if obj.kind == 8u && f.base.w != 0.0 {
        var low = obj.lo;
        var high = obj.hi;
        let a = bitcast<f32>(obj.bands[0]);
        let b = bitcast<f32>(obj.bands[1]);
        if params.y < 0.5 { low.x = a; high.x = b; }
        else if point.x < 0.5 * (a + b) { high.x = a; }
        else { low.x = b; }
        let radius = min(0.034, size.y * 0.055);
        let centre = (low + high) * 0.5;
        let delta = point - centre;
        let edge = sign(delta) * max(vec3f(0.0), abs(delta) - max(vec3f(0.0), (high - low) * 0.5 - radius));
        if dot(edge, local) > 0.0 {
            n = normalize(unrounded + normals * edge / (length(normals[0]) * radius));
        }
    }
    if obj.kind == 3u && local.z > 0.95 && uvw.z > 0.98 {
        let slot = abs(dot(uvw.xy - 0.5, vec2f(0.8, 0.6)));
        let shade = smoothstep(0.043, 0.060, slot);
        return Material(n, geo, vec3f(0.0), vec3f(0.66, 0.61, 0.53) * mix(0.05, 1.0, shade), 0.29, vec3f(0.0));
    }
    if obj.kind == 6u {
        let pitch = bitcast<f32>(obj.bands[0]);
        let pin = round(point.xy / pitch);
        let offset = point.xy - pitch * pin;
        let gap = abs(point.z - obj.hi.z);
        let wear = grain(vec3f(pin, batch));
        if params.y > 0.5 {
            let satin = grain(point * vec3f(1.4, 1.4, 0.09));
            let contact = 0.38 + 0.62 * smoothstep(0.0, 0.46, gap);
            let bend = vec3f(offset, 0.0) * (0.19 / pitch) + fine * 0.023;
            n = normalize(n + normalize(normals[0]) * satin * 0.056 + normals * bend / length(normals[0]));
            return Material(n, geo, vec3f(0.0), conductor * contact * (0.90 + wear * 0.08), 0.29 + 0.07 * wear + 0.03 * satin, vec3f(0.0));
        }
        let seat = smoothstep(0.09, 0.27, max(abs(offset.x), abs(offset.y)) / pitch);
        let foot = smoothstep(0.0, 0.36, point.z - obj.lo.z);
        return Material(n, geo, srgb(c.rgb) * (0.55 + 0.45 * seat * foot), vec3f(0.035) * (0.4 + 0.6 * seat), 0.43 + wear * 0.075, vec3f(0.0));
    }
    if params.y > 0.5 {
        if obj.kind == 4u && abs(local.z) > 0.55 && abs(local.z) < 0.85 && uvw.z > 0.48 {
            let tarnish = grain(point * 0.44);
            return Material(normalize(n + fine * 0.05), geo, vec3f(0.0), conductor * (0.57 + tarnish * 0.11), 0.43 + 0.06 * tarnish, vec3f(0.0));
        }
        let streak = grain(point * vec3f(0.075, 1.6, 1.6)) * detail;
        let texture = fine.y;
        n = normalize(n + normalize(normals[1]) * streak * 0.075 + fine * 0.036);
        let satin = select(0.285, select(0.24, 0.38, size.x * size.y > 45.0), f.base.w != 0.0 && min(size.x, size.y) > 2.0 && abs(local.z) > 0.90);
        let rough = select(satin, 0.225, c.r - c.b > 0.22) + texture * 0.087 + batch * 0.085;
        return Material(n, geo, vec3f(0.0), conductor * (0.97 + streak * 0.065), rough, vec3f(0.0));
    }
    if obj.count > 0u {
        let t = select(uvw.x, uvw.z, obj.kind == 2u);
        for (var k = 0u; k < obj.count; k++) {
            var center = 0.17 + f32(k) * select(0.17, 0.143, obj.count == 5u);
            if k + 1u == obj.count { center = select(0.83, 0.50, obj.count == 1u); }
            if abs(t - center) < 0.045 + 0.004 * fleck {
                let band = unpack4x8unorm(obj.bands[k]);
                let metal = band.a * 2.55;
                return Material(n, geo, srgb(band.rgb) * (1.0 - metal), mix(vec3f(0.045), band.rgb, metal), 0.35, vec3f(0.0));
            }
        }
    }
    let tilt = vec3f(batch, grain(obj.inv[3].xyz + 0.75), 0.0);
    n = normalize(n + tilt * 0.021);
    var base = srgb(c.rgb) * (1.0 + batch * 0.12);
    let bright = max(c.r, max(c.g, c.b));
    let ceramic = obj.kind == 5u || (c.r > c.g && c.g > c.b && c.r - c.b > 0.08);
    let mould = params.z > 0.4;
    let dark = mould && bright < 0.35;
    var reflectance = 0.04;
    var rough = select(mix(params.z, 0.22, params.w), 0.25, ceramic);
    if mould {
        let peel = vec3f(grain(mm * 0.43), grain(mm * 0.43 + 0.9), grain(mm * 0.43 + 1.4));
        n = normalize(n + fine * 0.075 + peel * select(0.012, 0.024, ceramic));
        let peak = smoothstep(0.68, 1.0, bright);
        base = mix(base, base * 0.59 + 0.018, peak);
        base *= 1.0 + 0.21 * fine.x + 0.118 * batch + 0.014 * peel.y;
        if obj.kind == 5u {
            n = normalize(n + sin(point.yzx * 4.2 + point.zxy) * 0.058);
            rough += peel.x * 0.12;
        }
        if obj.kind == 4u {
            let wrap = 0.10 * smoothstep(0.36, 0.92, bright);
            base = mix(base, sqrt(base), wrap);
            let inner = min(point - obj.lo, obj.hi - point);
            base *= 1.0 - 0.57 * smoothstep(0.05, 0.68, min(inner.x, min(inner.y, inner.z)));
        }
        if dark {
            base *= 1.0 + 0.34 * fine.y;
            rough = select(0.37, 0.43, f.base.w != 0.0) + fine.x * 0.034;
            let crown = vec3f((uvw.xy - 0.5) * 0.093, 0.0);
            if local.z > 0.95 && uvw.z > 0.99 && min(size.x, size.y) > 2.0 {
                let inset = max(vec2f(0.0), min(point.xy - obj.lo.xy, obj.hi.xy - point.xy));
                let width = min(select(0.098, pixel * f32(f.tree.z) * (0.00162 + 0.00032 * uvw.x), f.base.w != 0.0), min(size.x, size.y) * 0.022);
                let edge = sign(uvw.xy - 0.5) * (1.0 - smoothstep(vec2f(0.0), vec2f(width), inset));
                let bevel = vec3f(select(edge * 0.67, edge * (1.04 - 0.61 * abs(edge)), f.base.w != 0.0), 0.0);
                rough = mix(rough, 0.18, smoothstep(0.08, 0.48, length(edge)));
                let powder = grain(grit + batch) * detail;
                reflectance *= 1.0 + 0.50 * powder;
                base *= 1.0 + 0.50 * powder;
                n = normalize(unrounded + normals * (bevel + crown) / length(normals[0]) + tilt * 0.021 + fine * 0.065);
            }
        }
    }
    return Material(n, geo, base, vec3f(reflectance), rough + select(0.0, batch * 0.1, mould) + fine.z * 0.045, vec3f(0.0));
}
