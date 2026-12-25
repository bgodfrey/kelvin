struct Frame {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    light_view_proj_below: mat4x4<f32>,
    camera: vec4<f32>,
    toward_eye: vec4<f32>,
    key_dir: vec4<f32>,
    key_color: vec4<f32>,
    surface_origin: vec4<f32>,
    surface_size: vec4<f32>,
    surface_z: vec4<f32>,
    mask_top: vec4<f32>,
    mask_bot: vec4<f32>,
    silk_top: vec4<f32>,
    silk_bot: vec4<f32>,
    fr4: vec4<f32>,
    core: vec4<f32>,
    finish: vec4<f32>,
    selection: vec4<f32>,
    env: vec4<f32>,
    look: vec4<f32>,
    shown_top: vec4<f32>,
    shown_bot: vec4<f32>,
    output: vec4<f32>,
};

struct Part {
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var specular_cube: texture_cube<f32>;
@group(0) @binding(2) var irradiance_cube: texture_cube<f32>;
@group(0) @binding(3) var brdf_lut: texture_2d<f32>;
@group(0) @binding(4) var linear_sampler: sampler;
@group(0) @binding(5) var surface: texture_2d_array<f32>;
@group(0) @binding(6) var surface_sampler: sampler;
@group(0) @binding(7) var shadow_map: texture_depth_2d;
@group(0) @binding(8) var shadow_sampler: sampler_comparison;
@group(0) @binding(9) var shadow_map_below: texture_depth_2d;
@group(0) @binding(10) var slope_map: texture_2d_array<f32>;
@group(1) @binding(0) var<uniform> part: Part;

const PI: f32 = 3.14159265;

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn max3(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b));
}

fn resolvable(c: vec3<f32>) -> vec3<f32> {
    let exposed = max(c * frame.output.x, vec3<f32>(0.0));
    return exposed / (1.0 + max3(exposed));
}

struct Material {
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
    clearcoat: f32,
    clearcoat_roughness: f32,
    normal: vec3<f32>,
};

struct Rig {
    below: bool,
    key: vec3<f32>,
};

fn f_schlick(f0: vec3<f32>, cos_theta: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - cos_theta, 5.0);
}

const POISSON: array<vec2<f32>, 12> = array<vec2<f32>, 12>(
    vec2<f32>(-0.326, -0.406), vec2<f32>(-0.840, -0.074), vec2<f32>(-0.696, 0.457), vec2<f32>(-0.203, 0.621),
    vec2<f32>(0.962, -0.195), vec2<f32>(0.473, -0.480), vec2<f32>(0.519, 0.767), vec2<f32>(0.185, -0.893),
    vec2<f32>(0.507, 0.064), vec2<f32>(0.896, 0.412), vec2<f32>(-0.322, -0.933), vec2<f32>(-0.792, -0.598),
);

fn shadow_taps(map: texture_depth_2d, uv: vec2<f32>, depth: f32, spread: vec2<f32>, rotation: mat2x2<f32>) -> f32 {
    var lit = 0.0;
    for (var i = 0; i < 12; i++) {
        lit += textureSampleCompareLevel(map, shadow_sampler, uv + rotation * POISSON[i] * spread, depth);
    }
    return lit / 12.0;
}

fn shadow_factor(world: vec3<f32>, n: vec3<f32>, rig: Rig) -> f32 {
    let texel = frame.key_color.w;
    let lifted = world + n * texel * 1.5 + rig.key * texel * 0.5;
    var light = frame.light_view_proj;
    if rig.below {
        light = frame.light_view_proj_below;
    }
    let clip = light * vec4<f32>(lifted, 1.0);
    let uv = vec2<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5);
    let size = vec2<f32>(textureDimensions(shadow_map));
    let spread = frame.key_dir.w / size;
    let angle = fract(sin(dot(floor(world.xy / max(texel, 1e-6)), vec2<f32>(12.9898, 78.233))) * 43758.5453) * 6.2831;
    let rotation = mat2x2<f32>(cos(angle), sin(angle), -sin(angle), cos(angle));
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || clip.z > 1.0 {
        return 1.0;
    }
    if rig.below {
        return shadow_taps(shadow_map_below, uv, clip.z, spread, rotation);
    }
    return shadow_taps(shadow_map, uv, clip.z, spread, rotation);
}

fn rig_at(world: vec3<f32>) -> Rig {
    let below = frame.toward_eye.z < 0.0;
    let key = select(frame.key_dir.xyz, frame.key_dir.xyz * vec3<f32>(1.0, 1.0, -1.0), below);
    return Rig(below, key);
}

fn env_dir(d: vec3<f32>, rig: Rig) -> vec3<f32> {
    return select(d, d * vec3<f32>(1.0, 1.0, -1.0), rig.below);
}

fn shade(m: Material, world: vec3<f32>, v: vec3<f32>, geometric: vec3<f32>) -> vec3<f32> {
    let rig = rig_at(world);
    let n = m.normal;
    let n_dot_v = max(dot(n, v), 1e-4);
    let f0 = mix(vec3<f32>(0.04), m.albedo, m.metallic);
    let diffuse_color = m.albedo * (1.0 - m.metallic);
    let r = reflect(-v, n);
    let max_mip = frame.env.x;
    let prefiltered = textureSampleLevel(specular_cube, linear_sampler, env_dir(r, rig), m.roughness * max_mip).rgb;
    let brdf = textureSampleLevel(brdf_lut, linear_sampler, vec2<f32>(n_dot_v, 1.0 - m.roughness), 0.0).rg;
    let irradiance = textureSampleLevel(irradiance_cube, linear_sampler, env_dir(n, rig), 0.0).rgb;
    let shadow = mix(1.0, shadow_factor(world, geometric, rig), frame.env.w);
    let horizon = clamp(1.0 + dot(r, geometric), 0.0, 1.0);
    let base_specular = f0 * brdf.x + brdf.y;
    let local = (world.xy - frame.surface_origin.xy) / frame.surface_origin.zw - 0.5;
    let gradient = 1.0 + dot(local, frame.key_dir.xy) * 0.54;
    let reflection = prefiltered * base_specular * frame.env.z * horizon * horizon;
    var color = diffuse_color * irradiance * frame.env.y + reflection * (1.0 - m.clearcoat) * mix(1.0, shadow, 0.54);
    let l = rig.key;
    let n_dot_l = max(dot(n, l), 0.0);
    let key = frame.key_color.rgb * shadow * gradient;
    color += diffuse_color / PI * key * n_dot_l * (vec3<f32>(1.0) - base_specular);
    if m.clearcoat > 0.0 {
        let fc = f_schlick(vec3<f32>(0.04), n_dot_v).x * m.clearcoat;
        let coat = textureSampleLevel(specular_cube, linear_sampler, env_dir(r, rig), m.clearcoat_roughness * max_mip).rgb * frame.env.z * horizon;
        color = color * (1.0 - fc) + coat * fc * mix(1.0, shadow, 0.54);
    }
    return color;
}

fn normal_variance(n: vec3<f32>) -> f32 {
    let du = dpdx(n);
    let dv = dpdy(n);
    return min(0.5 * (dot(du, du) + dot(dv, dv)), 0.18);
}

fn widened(roughness: f32, variance: f32) -> f32 {
    return sqrt(clamp(roughness * roughness + variance, 0.0, 1.0));
}

fn view_dir(world: vec3<f32>) -> vec3<f32> {
    if frame.camera.w > 0.5 {
        return normalize(frame.toward_eye.xyz);
    }
    return normalize(frame.camera.xyz - world);
}

fn safe_normal(n: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let length_squared = dot(n, n);
    return select(fallback, n * inverseSqrt(length_squared), length_squared > 1e-12);
}

@vertex
fn vs_far(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 1.0, 1.0);
}

@fragment
fn fs_far() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

struct SurfaceOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) laminate: vec3<f32>,
    @location(3) @interpolate(flat) trace: vec3<f32>,
    @location(4) @interpolate(flat) silk: vec3<f32>,
};

@vertex
fn vs_surface(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>) -> SurfaceOut {
    var out: SurfaceOut;
    out.clip = frame.view_proj * vec4<f32>(position, 1.0);
    out.world = position;
    out.normal = normal;
    if abs(normal.z) > 0.5 {
        let mask = select(frame.mask_bot, frame.mask_top, normal.z > 0.0);
        out.laminate = mask_albedo(mask.rgb, 0.0);
        out.trace = mask_albedo(mask.rgb, 1.0);
        out.silk = to_linear(select(frame.silk_bot, frame.silk_top, normal.z > 0.0).rgb) * 0.88;
    }
    return out;
}

fn surface_uv(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>((p.x - frame.surface_origin.x) / frame.surface_origin.z, 1.0 - (p.y - frame.surface_origin.y) / frame.surface_origin.w);
}

fn shown_on(side: i32) -> vec3<f32> {
    return select(frame.shown_bot.xyz, frame.shown_top.xyz, side == 0);
}

fn layers_at(raw: vec3<f32>, side: i32) -> vec3<f32> {
    let shown = shown_on(side);
    let open = max(raw.g, 1.0 - shown.y);
    return vec3<f32>(raw.r * shown.x, open, raw.b * shown.z);
}

fn finish_material(n: vec3<f32>) -> Material {
    return Material(frame.finish.rgb, 1.0, frame.finish.w, 0.0, 0.0, n);
}

fn mask_albedo(mask_color: vec3<f32>, copper: f32) -> vec3<f32> {
    let linear = to_linear(mask_color);
    let chroma = (max3(mask_color) - min(mask_color.r, min(mask_color.g, mask_color.b))) / max(max3(mask_color), 1e-3);
    let film = linear * min(frame.look.z, 0.75 / max(max3(linear), 1e-3));
    let substrate = film * mix(vec3<f32>(1.0), vec3<f32>(0.77, 0.81, 0.61), chroma);
    let transmitted = pow(film, vec3<f32>(0.61)) * vec3<f32>(0.93, 0.62, 0.52);
    return mix(substrate, film + transmitted * 0.38, copper * clamp(chroma * 1.4, 0.05, 1.0));
}

fn grain(p: vec3<f32>) -> f32 {
    var q = fract(floor(p) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z) - 0.5;
}

fn slope_tap(texel: vec2<f32>, size: vec2<f32>, side: i32) -> vec2<f32> {
    return textureSampleLevel(slope_map, surface_sampler, texel / size, side, 0.0).rg;
}

fn slope_at(uv: vec2<f32>, side: i32, dx: vec2<f32>, dy: vec2<f32>) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(slope_map));
    if max(length(dx * size), length(dy * size)) >= 1.0 {
        return textureSampleGrad(slope_map, surface_sampler, uv, side, dx, dy).rg;
    }
    let p = uv * size - 0.5;
    let i = floor(p);
    let f = p - i;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w2 = (1.0 + 3.0 * f + 3.0 * f * f - 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let h0 = i - 0.5 + w1 / g0;
    let h1 = i + 1.5 + w3 / g1;
    let top = slope_tap(vec2<f32>(h0.x, h0.y), size, side) * g0.x + slope_tap(vec2<f32>(h1.x, h0.y), size, side) * g1.x;
    let bottom = slope_tap(vec2<f32>(h0.x, h1.y), size, side) * g0.x + slope_tap(vec2<f32>(h1.x, h1.y), size, side) * g1.x;
    return top * g0.y + bottom * g1.y;
}

struct CoveredColor {
    @location(0) color: vec4<f32>,
    @builtin(sample_mask) mask: u32,
};

fn coverage_mask(coverage: f32, pixel: vec2<f32>) -> u32 {
    let dither = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let count = u32(clamp(floor(coverage * 4.0 + dither), 0.0, 4.0));
    let rotate = u32(pixel.x + pixel.y * 2.0) & 3u;
    let bits = (1u << count) - 1u;
    return ((bits << rotate) | (bits >> (4u - rotate))) & 15u;
}

@fragment
fn fs_board(in: SurfaceOut) -> CoveredColor {
    let geometric = normalize(in.normal);
    let v = view_dir(in.world);
    let mm = (in.world - vec3<f32>(frame.surface_origin.xy, frame.surface_z.y)) / frame.surface_size.w;
    let footprint = length(fwidth(mm));
    let fleck = grain(mm * 18.0) * (1.0 - smoothstep(0.035, 0.12, footprint));
    if abs(geometric.z) < 0.5 {
        let ply = sin(mm.z * 39.27 + fleck * 0.35) * (1.0 - smoothstep(0.06, 0.15, footprint));
        let cut = frame.core.rgb * vec3<f32>(1.12, 0.97, 0.71) * (1.0 + 0.16 * ply + 0.2 * fleck);
        var m = Material(cut, 0.0, 0.76, 0.0, 0.0, geometric);
        let below_top = (frame.surface_z.x - in.world.z) / frame.surface_size.w;
        let above_bottom = (in.world.z - frame.surface_z.y) / frame.surface_size.w;
        let band = select(select(-1, 1, above_bottom < 0.03), 0, below_top < 0.03);
        if band >= 0 && shown_on(band).y > 0.5 {
            let mask_color = select(frame.mask_bot, frame.mask_top, band == 0);
            m = Material(mask_albedo(mask_color.rgb, 0.0), 0.0, 0.45, 1.0, frame.look.w, geometric);
        }
        return CoveredColor(vec4<f32>(resolvable(shade(m, in.world, v, geometric)), 1.0), 15u);
    }
    let uv = surface_uv(in.world.xy);
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let side = select(1, 0, geometric.z > 0.0);
    let size = frame.surface_size.xy;
    let sampled = textureSampleGrad(surface, surface_sampler, uv, side, dx, dy);
    let raw = sampled.rgb;
    let rho = max(length(dx * size), length(dy * size));
    let sharpen = max(1.0, 0.75 / max(rho, 1e-4));
    let cover = layers_at(clamp((raw - 0.5) * sharpen + 0.5, vec3<f32>(0.0), vec3<f32>(1.0)), side);
    let slope = slope_at(uv, side, dx, dy) * frame.look.y;
    let up = select(-1.0, 1.0, geometric.z > 0.0);
    let bumped = normalize(vec3<f32>(-slope + fleck * 0.014, up));
    let variance = normal_variance(bumped);
    let body = clamp((sampled.a - 0.5) * sharpen + 0.5, 0.0, 1.0);
    let mask = coverage_mask(body, in.clip.xy);
    if mask == 0u {
        discard;
    }
    let copper = cover.r;
    let open = cover.g;
    let silk = cover.b * (1.0 - open);
    let dye = mix(in.laminate, in.trace, copper);
    var m = Material(dye, 0.0, 0.45, 1.0, frame.look.w + 0.045 * fleck, bumped);
    m = Material(mix(m.albedo, in.silk, silk), 0.0, mix(m.roughness, 0.7, silk), mix(m.clearcoat, 0.0, silk), m.clearcoat_roughness, bumped);
    let bare = (1.0 - copper) * open;
    m = Material(mix(m.albedo, frame.fr4.rgb, bare), 0.0, mix(m.roughness, 0.6, bare), mix(m.clearcoat, 0.0, bare), m.clearcoat_roughness, bumped);
    let metal = copper * open;
    m = Material(mix(m.albedo, frame.finish.rgb, metal), metal, mix(m.roughness, frame.finish.w, metal), mix(m.clearcoat, 0.0, metal), m.clearcoat_roughness, bumped);
    m.roughness = widened(m.roughness + fleck * 0.055, variance);
    m.clearcoat_roughness = widened(m.clearcoat_roughness, variance);
    return CoveredColor(vec4<f32>(resolvable(shade(m, in.world, v, geometric)), 1.0), mask);
}

@fragment
fn fs_metal(in: SurfaceOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = view_dir(in.world);
    let variance = normal_variance(n);
    if dot(n, v) < 0.0 {
        discard;
    }
    var m = finish_material(n);
    m.roughness = widened(m.roughness, variance);
    return vec4<f32>(resolvable(shade(m, in.world, v, n)), 1.0);
}

struct ModelOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
};

@vertex
fn vs_model(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) w0: vec4<f32>,
    @location(4) w1: vec4<f32>,
    @location(5) w2: vec4<f32>,
    @location(6) w3: vec4<f32>,
    @location(7) n0: vec4<f32>,
    @location(8) n1: vec4<f32>,
    @location(9) n2: vec4<f32>,
    @location(10) params: vec4<f32>,
) -> ModelOut {
    let world = mat4x4<f32>(w0, w1, w2, w3) * vec4<f32>(position, 1.0);
    var out: ModelOut;
    out.clip = frame.view_proj * world;
    out.world = world.xyz;
    out.normal = mat3x3<f32>(n0.xyz, n1.xyz, n2.xyz) * normal.xyz;
    out.color = color;
    out.params = params;
    return out;
}

fn model_color(in: ModelOut) -> vec4<f32> {
    let v = view_dir(in.world);
    let smooth_normal = safe_normal(in.normal, v);
    let variance = normal_variance(smooth_normal);
    let n = faceForward(smooth_normal, -v, smooth_normal);
    var albedo = to_linear(in.color.rgb);
    if in.params.x > 0.5 {
        albedo = mix(albedo, to_linear(frame.selection.rgb), 0.7);
    }
    let mm = (in.world - vec3<f32>(frame.surface_origin.xy, 0.0)) / frame.surface_size.w;
    let fleck = grain(mm * 25.0) * (1.0 - smoothstep(0.028, 0.09, length(fwidth(mm))));
    var m = Material(albedo * (1.0 + 0.065 * fleck), part.params.x, part.params.y + 0.065 * fleck, part.params.z, 0.22, n);
    m.roughness = widened(m.roughness, variance);
    var color = shade(m, in.world, v, n);
    if in.params.x > 0.5 {
        color += to_linear(frame.selection.rgb) * 0.08;
    }
    return vec4<f32>(color, in.color.a * in.params.y);
}

@fragment
fn fs_model(in: ModelOut, @builtin(sample_mask) coverage: u32) -> CoveredColor {
    return CoveredColor(vec4<f32>(resolvable(model_color(in).rgb), 1.0), coverage);
}

@fragment
fn fs_model_transparent(in: ModelOut) -> @location(0) vec4<f32> {
    let c = model_color(in);
    let a = clamp(c.a, 0.0, 1.0);
    return vec4<f32>(resolvable(c.rgb) * a, a);
}
