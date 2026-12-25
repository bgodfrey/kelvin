struct Post {
    inv_proj: mat4x4<f32>,
    proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    backdrop_top: vec4<f32>,
    backdrop_bottom: vec4<f32>,
    ground_rect: vec4<f32>,
    ground: vec4<f32>,
    params: vec4<f32>,
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var depth: texture_depth_multisampled_2d;
@group(0) @binding(2) var hdr: texture_2d<f32>;
@group(0) @binding(3) var ao_texture: texture_2d<f32>;
@group(0) @binding(4) var ground_texture: texture_2d<f32>;
@group(0) @binding(5) var linear_sampler: sampler;

const PI: f32 = 3.14159265;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

fn depth_at(px: vec2<i32>) -> f32 {
    let size = vec2<i32>(post.size.xy);
    let d = textureLoad(depth, clamp(px, vec2<i32>(0), size - 1), 0);
    let raw = bitcast<u32>(d);
    return select(1.0, d, raw > 0x358637bdu && raw < 0x3f800000u);
}

fn view_position(px: vec2<f32>, d: f32) -> vec3<f32> {
    let ndc = vec2<f32>(px.x * post.size.z * 2.0 - 1.0, 1.0 - px.y * post.size.w * 2.0);
    let p = post.inv_proj * vec4<f32>(ndc, d, 1.0);
    return p.xyz / p.w;
}

const AO_STEP: i32 = 2;

@fragment
fn fs_ssao(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy) * AO_STEP;
    let d = depth_at(px);
    if d >= 1.0 {
        return vec4<f32>(1.0);
    }
    let at = vec2<f32>(px) + 0.5;
    let p = view_position(at, d);
    let right = view_position(at + vec2<f32>(1.0, 0.0), depth_at(px + vec2<i32>(1, 0)));
    let left = view_position(at - vec2<f32>(1.0, 0.0), depth_at(px - vec2<i32>(1, 0)));
    let down = view_position(at + vec2<f32>(0.0, 1.0), depth_at(px + vec2<i32>(0, 1)));
    let up = view_position(at - vec2<f32>(0.0, 1.0), depth_at(px - vec2<i32>(0, 1)));
    let dx = select(p - left, right - p, abs(right.z - p.z) < abs(p.z - left.z));
    let dy = select(p - up, down - p, abs(down.z - p.z) < abs(p.z - up.z));
    var n = normalize(cross(dy, dx));
    if dot(n, -p) < 0.0 && post.proj[3][3] < 0.5 {
        n = -n;
    }
    if post.proj[3][3] > 0.5 && n.z < 0.0 {
        n = -n;
    }
    let helper = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let t = normalize(cross(helper, n));
    let b = cross(n, t);
    let angle = ign(pos.xy) * 2.0 * PI + post.params.x * 2.39996;
    let radius = post.params.y;
    let count = 12u;
    var occlusion = 0.0;
    for (var i = 0u; i < count; i++) {
        let fi = f32(i);
        let phi = fi * 2.39996 + angle;
        let cos_theta = 1.0 - (fi + 0.5) / f32(count);
        let sin_theta = sqrt(1.0 - cos_theta * cos_theta);
        let scale = mix(0.15, 1.0, pow((fi + ign(pos.yx + fi)) / f32(count), 2.0));
        let direction = t * (cos(phi) * sin_theta) + b * (sin(phi) * sin_theta) + n * cos_theta;
        let s = p + direction * radius * scale;
        let clip = post.proj * vec4<f32>(s, 1.0);
        let ndc = clip.xy / clip.w;
        let spx = vec2<f32>((ndc.x * 0.5 + 0.5) * post.size.x, (0.5 - ndc.y * 0.5) * post.size.y);
        let sd = depth_at(vec2<i32>(spx));
        if sd >= 1.0 {
            continue;
        }
        let sp = view_position(spx, sd);
        let range = smoothstep(0.0, 1.0, radius / max(abs(p.z - sp.z), 1e-6));
        occlusion += select(0.0, range, sp.z >= s.z + radius * 0.02);
    }
    let ao = round(255.0 * (1.0 - occlusion / f32(count))) / 255.0;
    return vec4<f32>(ao, d, 0.0, 1.0);
}

fn film(color: vec3<f32>) -> vec3<f32> {
    let black = min(color.r, min(color.g, color.b));
    let base = color - 0.028 * black / (black + 0.035);
    let peak = max(base.r, max(base.g, base.b));
    let excess = max(peak - 0.64, 0.0);
    let white = 0.64 + 0.34 * excess / (0.34 + excess);
    let exposed = base * min(1.0, white / max(peak, 1e-5));
    return mix(exposed, vec3<f32>(white), excess / (6.0 + excess));
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn tap_shares(odd: i32) -> vec4<f32> {
    return select(vec4<f32>(1.0, 1.0, 1.0, 0.0), vec4<f32>(0.5, 1.0, 1.0, 0.5), odd == 1);
}

fn blurred_ao(px: vec2<i32>, centre_depth: f32) -> f32 {
    var sum = 0.0;
    var weight = 0.0;
    let size = vec2<i32>(textureDimensions(ao_texture));
    let base = px / AO_STEP;
    let across = tap_shares(px.x - base.x * AO_STEP);
    let down = tap_shares(px.y - base.y * AO_STEP);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let at = clamp(base + vec2<i32>(x - 1, y - 1), vec2<i32>(0), size - 1);
            let sample = textureLoad(ao_texture, at, 0).rg;
            let w = across[x] * down[y] / (1.0 + abs(sample.g - centre_depth) * 4000.0);
            sum += sample.r * w;
            weight += w;
        }
    }
    return sum / max(weight, 1e-6);
}

fn screen_up_z() -> f32 {
    let centre = post.inv_view_proj * vec4<f32>(0.0, 0.0, 0.5, 1.0);
    let above = post.inv_view_proj * vec4<f32>(0.0, 0.1, 0.5, 1.0);
    return normalize(above.xyz / above.w - centre.xyz / centre.w).z;
}

fn ground_shadow(pos: vec2<f32>) -> f32 {
    let upright = smoothstep(-0.25, -0.05, screen_up_z());
    if upright <= 0.0 {
        return 0.0;
    }
    let ndc = vec2<f32>(pos.x * post.size.z * 2.0 - 1.0, 1.0 - pos.y * post.size.w * 2.0);
    let near = post.inv_view_proj * vec4<f32>(ndc, 0.0, 1.0);
    let far = post.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let o = near.xyz / near.w;
    let dir = far.xyz / far.w - o;
    if dir.z >= 0.0 || o.z <= post.ground.x {
        return 0.0;
    }
    let hit = o + dir * ((post.ground.x - o.z) / dir.z);
    let uv = vec2<f32>((hit.x - post.ground_rect.x) / post.ground_rect.z, 1.0 - (hit.y - post.ground_rect.y) / post.ground_rect.w);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return 0.0;
    }
    let border = min(uv, 1.0 - uv);
    let fade = smoothstep(0.0, 0.11, min(border.x, border.y));
    let s = textureSampleLevel(ground_texture, linear_sampler, uv, 0.0).rg;
    return (1.0 - (1.0 - s.r * post.ground.y) * (1.0 - s.g * post.ground.z)) * upright * fade;
}

fn uncompressed(c: vec3<f32>) -> vec3<f32> {
    return c / max(1.0 - max(c.r, max(c.g, c.b)), 1e-4);
}

fn radiance(pos: vec4<f32>) -> vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let c = textureLoad(hdr, px, 0);
    let a = clamp(c.a, 0.0, 1.0);
    var rgb = uncompressed(c.rgb / max(a, 1e-4));
    let d = depth_at(px);
    if a > 0.0 {
        let ao = blurred_ao(px, d);
        rgb *= mix(1.0, ao * ao, post.params.z);
    }
    let shadow = ground_shadow(pos.xy);
    return vec4<f32>(rgb * a, a + shadow * (1.0 - a));
}

fn develop(pos: vec4<f32>, sample: vec4<f32>) -> vec4<f32> {
    let a = clamp(sample.a, 0.0, 1.0);
    let mapped = film(sample.rgb / max(a, 1e-5));
    let uv = pos.xy * post.size.zw;
    let centred = uv - vec2<f32>(0.36, 0.4);
    let vignette = 1.0 - post.ground.w * dot(centred, centred);
    let backdrop = mix(post.backdrop_top.rgb, post.backdrop_bottom.rgb, smoothstep(0.0, 1.0, dot(uv, vec2<f32>(0.52, 0.56)))) * vignette;
    let dither = (ign(pos.xy) - 0.5) / 255.0;
    if post.params.w > 0.5 {
        if a <= 0.0 {
            return vec4<f32>(0.0);
        }
        let colour = clamp(to_srgb(mapped) + dither, vec3<f32>(0.0), vec3<f32>(1.0));
        if post.params.w > 1.5 {
            return vec4<f32>(colour, a);
        }
        return vec4<f32>(colour * a, a);
    }
    let lit = mapped * a + backdrop * (1.0 - a);
    return vec4<f32>(clamp(to_srgb(lit) + dither, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

@fragment
fn fs_composite(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return develop(pos, radiance(pos));
}

@fragment
fn fs_accumulate(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return radiance(pos);
}

@fragment
fn fs_resolve(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return develop(pos, textureLoad(hdr, vec2<i32>(pos.xy), 0) / post.params.x);
}
