struct View {
    center: vec2<i32>,
    anchor: vec2<f32>,
    size: vec2<f32>,
    scale: f32,
    dim_normal: u32,
    lod_scale: f32,
    faint_alpha: f32,
    min_line_px: f32,
    dim: f32,
    clip: vec4<f32>,
    also: vec4<f32>,
    visible_layers: vec4<u32>,
    elements: u32,
    turn_cos: f32,
    turn_sin: f32,
    pad0: u32,
};

struct VisPred {
    layers: vec4<u32>,
    any_a: vec4<u32>,
    any_b: vec4<u32>,
    elements: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

struct Prim {
    p0: vec2<i32>,
    p1: vec2<i32>,
    p2: vec2<i32>,
    i0: i32,
    i1: i32,
    kind: u32,
    shape: u32,
};

struct Look {
    lod: vec2<f32>,
    tint: u32,
    pred: u32,
};

struct Tri {
    v0: vec2<i32>,
    v1: vec2<i32>,
    v2: vec2<i32>,
    edges: u32,
    shape: u32,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> emphasis: array<u32>;
@group(0) @binding(2) var<storage, read> looks: array<Look>;
@group(0) @binding(3) var<storage, read> look_of: array<u32>;
@group(0) @binding(4) var<uniform> moved: vec4<i32>;
@group(0) @binding(5) var<uniform> vis_preds: array<VisPred, 256>;
@group(1) @binding(0) var<storage, read> prims: array<Prim>;
@group(1) @binding(1) var<storage, read> tris: array<Tri>;
@group(1) @binding(2) var<storage, read> palette: array<vec4<f32>>;
@group(1) @binding(3) var<storage, read> page_table: array<u32>;
@group(2) @binding(0) var<storage, read> listed: array<u32>;
@group(2) @binding(1) var<storage, read_write> kept: array<u32>;
@group(2) @binding(2) var<storage, read_write> draw: Draw;
@group(2) @binding(3) var<storage, read> near: array<u32>;

struct Draw {
    vertex_count: u32,
    instance_count: atomic<u32>,
    first_vertex: u32,
    first_instance: u32,
    total: u32,
};

var<workgroup> group_kept: atomic<u32>;
var<workgroup> group_base: u32;

const KIND_SEGMENT: u32 = 1u;
const KIND_EDGE: u32 = 2u;
const KIND_ARC: u32 = 3u;
const KIND_DISC: u32 = 4u;
const KIND_RECT: u32 = 5u;
const KIND_CROSS: u32 = 6u;
const CROSS_ARM: f32 = 5.0;
const POINTS_PER_VIEW_SCALE: f32 = 3.583e-6;
const AXIS_ALIGNED: u32 = 4096u;
const ARC_WIDE: u32 = 8192u;
const EXACT_PX: f32 = 131072.0;
const EDGE_INNER_PX: f32 = 0.0625;
const CULLED: vec4<f32> = vec4<f32>(-4.0, -4.0, 0.0, 1.0);
const MOVING: u32 = 128u;
const FORCE_VISIBLE: u32 = 64u;
const PAGE_SHIFT: u32 = 8u;
const PAGE_MASK: u32 = 255u;

fn emphasis_of(shape: u32) -> u32 {
    return (emphasis[shape >> 2u] >> ((shape & 3u) * 8u)) & 255u;
}

fn is_moving(shape: u32) -> bool {
    return moved.z != 0 && (emphasis_of(shape) & MOVING) != 0u;
}

fn placed(p: Prim) -> Prim {
    if !is_moving(p.shape) {
        return p;
    }
    var q = p;
    let kind = p.kind & 255u;
    q.p0 = p.p0 + moved.xy;
    if kind == KIND_SEGMENT || kind == KIND_EDGE || kind == KIND_ARC {
        q.p1 = p.p1 + moved.xy;
    }
    if kind == KIND_ARC {
        q.p2 = p.p2 + moved.xy;
    }
    return q;
}

fn placed_tri(t: Tri) -> Tri {
    if !is_moving(t.shape) {
        return t;
    }
    var q = t;
    q.v0 = t.v0 + moved.xy;
    q.v1 = t.v1 + moved.xy;
    q.v2 = t.v2 + moved.xy;
    return q;
}

fn rel(p: vec2<i32>) -> vec2<f32> {
    let high = (p >> vec2<u32>(16u)) - (view.center >> vec2<u32>(16u));
    let low = (p & vec2<i32>(65535)) - (view.center & vec2<i32>(65535));
    return vec2<f32>(high) * 65536.0 + vec2<f32>(low);
}

fn fits(p: vec2<i32>) -> bool {
    let d = p - view.center;
    let o = (p ^ view.center) & (p ^ d);
    return (o.x | o.y) >= 0;
}

fn mul_wide_u(a: u32, b: u32) -> vec2<u32> {
    let al = a & 65535u;
    let ah = a >> 16u;
    let bl = b & 65535u;
    let bh = b >> 16u;
    let ll = al * bl;
    let lh = al * bh;
    let hl = ah * bl;
    let mid = lh + hl;
    let mid_carry = select(0u, 65536u, mid < lh);
    let lo = ll + (mid << 16u);
    let lo_carry = select(0u, 1u, lo < ll);
    return vec2<u32>(lo, ah * bh + (mid >> 16u) + mid_carry + lo_carry);
}

fn neg64(v: vec2<u32>) -> vec2<u32> {
    let lo = ~v.x + 1u;
    return vec2<u32>(lo, ~v.y + select(0u, 1u, lo == 0u));
}

fn add64(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let lo = a.x + b.x;
    return vec2<u32>(lo, a.y + b.y + select(0u, 1u, lo < a.x));
}

fn mul_wide(a: i32, b: i32) -> vec2<u32> {
    let m = mul_wide_u(u32(abs(a)), u32(abs(b)));
    return select(m, neg64(m), (a < 0) != (b < 0));
}

fn to_f32(v: vec2<u32>) -> f32 {
    let negative = (v.y >> 31u) != 0u;
    let m = select(v, neg64(v), negative);
    let f = f32(m.y) * 4294967296.0 + f32(m.x);
    return select(f, -f, negative);
}

fn cross_exact(a: vec2<i32>, b: vec2<i32>) -> f32 {
    return to_f32(add64(mul_wide(a.x, b.y), neg64(mul_wide(a.y, b.x))));
}

fn square_exact(a: vec2<i32>, r: i32) -> f32 {
    return to_f32(add64(add64(mul_wide(a.x, a.x), mul_wide(a.y, a.y)), neg64(mul_wide(r, r))));
}

fn cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

fn max_abs(a: vec2<f32>) -> f32 {
    return max(abs(a.x), abs(a.y));
}

fn line_offset(a: vec2<i32>, d: vec2<i32>, len: f32, far: bool) -> f32 {
    if far && fits(a) {
        return cross_exact(d, a - view.center) / len;
    }
    return cross2(vec2<f32>(d), rel(a)) / len;
}

fn is_turned() -> bool {
    return view.turn_sin != 0.0 || view.turn_cos != 1.0;
}

fn turned(q: vec2<f32>) -> vec2<f32> {
    if !is_turned() {
        return q;
    }
    return vec2<f32>(view.turn_cos * q.x - view.turn_sin * q.y, view.turn_sin * q.x + view.turn_cos * q.y);
}

fn unturned(q: vec2<f32>) -> vec2<f32> {
    if !is_turned() {
        return q;
    }
    return vec2<f32>(view.turn_cos * q.x + view.turn_sin * q.y, view.turn_cos * q.y - view.turn_sin * q.x);
}

fn unturned_box(box: vec4<f32>) -> vec4<f32> {
    if !is_turned() {
        return box;
    }
    let half = (box.zw - box.xy) * 0.5;
    let centre = unturned((box.xy + box.zw) * 0.5);
    let c = abs(view.turn_cos);
    let s = abs(view.turn_sin);
    let span = vec2<f32>(c * half.x + s * half.y, s * half.x + c * half.y);
    return vec4<f32>(centre - span, centre + span);
}

fn clip_of(q: vec2<f32>) -> vec4<f32> {
    let p = (turned(q) + view.anchor) / view.size;
    return vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
}

fn pred_visible(p: VisPred) -> bool {
    let seen = view.visible_layers;
    if any((seen & p.layers) != p.layers) {
        return false;
    }
    if any(p.any_a != vec4<u32>(0u)) && all((seen & p.any_a) == vec4<u32>(0u)) {
        return false;
    }
    if any(p.any_b != vec4<u32>(0u)) && all((seen & p.any_b) == vec4<u32>(0u)) {
        return false;
    }
    return (view.elements & p.elements) == p.elements;
}

fn shown(shape: u32) -> bool {
    let id = looks[look_of[shape]].pred;
    if id == 0u || (emphasis_of(shape) & FORCE_VISIBLE) != 0u {
        return true;
    }
    return pred_visible(vis_preds[id - 1u]);
}

fn physical(index: u32) -> u32 {
    if page_table[0] == 0u {
        return index;
    }
    return (page_table[1u + (index >> PAGE_SHIFT)] << PAGE_SHIFT) | (index & PAGE_MASK);
}

fn zoomed_out(shape: u32) -> bool {
    return view.lod_scale <= looks[look_of[shape]].lod.x || !shown(shape);
}

fn tone(shape: u32) -> vec2<f32> {
    let faint = select(1.0, view.faint_alpha, view.lod_scale < looks[look_of[shape]].lod.y);
    let t = base_tone(shape);
    return vec2<f32>(t.x * faint, t.y);
}

fn base_tone(shape: u32) -> vec2<f32> {
    let e = emphasis_of(shape) & ~(MOVING | FORCE_VISIBLE);
    if e == 1u {
        return vec2<f32>(1.0, 1.0);
    }
    if e == 4u {
        return vec2<f32>(0.0, 0.0);
    }
    if e == 3u || is_moving(shape) {
        return vec2<f32>(1.0, 0.0);
    }
    if e == 2u || view.dim_normal != 0u {
        return vec2<f32>(view.dim, 0.0);
    }
    return vec2<f32>(1.0, 0.0);
}

fn tint_of(shape: u32) -> u32 {
    let tint = looks[look_of[shape]].tint;
    return 2u * tint + select(0u, 1u, tint != 0u && base_tone(shape).x == view.dim);
}

fn board_box(clip: vec4<f32>) -> vec4<f32> {
    return unturned_box(vec4<f32>(clip.xy - view.anchor - vec2<f32>(2.0), clip.zw - view.anchor + vec2<f32>(2.0)));
}

fn screen_lo() -> vec2<f32> {
    return board_box(view.clip).xy;
}

fn screen_hi() -> vec2<f32> {
    return board_box(view.clip).zw;
}

fn box_corner(lo: vec2<f32>, hi: vec2<f32>, corner: vec2<f32>) -> vec4<f32> {
    let a = max(lo, screen_lo());
    let b = min(hi, screen_hi());
    if any(a >= b) {
        return CULLED;
    }
    return clip_of(mix(a, b, corner));
}

struct PrimOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) kind: u32,
    @location(1) @interpolate(flat) tone: vec2<f32>,
    @location(2) @interpolate(flat) a: vec4<f32>,
    @location(3) @interpolate(flat) b: vec4<f32>,
    @location(4) @interpolate(flat) c: vec4<f32>,
    @location(5) @interpolate(flat) d: vec4<f32>,
    @location(6) @interpolate(flat) tint: u32,
};

fn culled() -> PrimOut {
    var out: PrimOut;
    out.pos = CULLED;
    out.kind = 0u;
    out.tint = 0u;
    out.tone = vec2<f32>(0.0);
    out.a = vec4<f32>(0.0);
    out.b = vec4<f32>(0.0);
    out.c = vec4<f32>(0.0);
    out.d = vec4<f32>(0.0);
    return out;
}

fn thin(half_px: f32) -> vec2<f32> {
    let covered = select(min(half_px * 2.0, 1.0), 1.0, view.min_line_px >= 1.0);
    return vec2<f32>(max(half_px, 0.5), covered);
}

fn segment_vertex(p: Prim, corner: vec2<f32>, out: ptr<function, PrimOut>) {
    let s = view.scale;
    let a = rel(p.p0) * s;
    let b = rel(p.p1) * s;
    let d = p.p1 - p.p0;
    let df = vec2<f32>(d);
    let len = length(df);
    var dir = vec2<f32>(1.0, 0.0);
    if len > 0.0 {
        dir = df / len;
    }
    let n = vec2<f32>(-dir.y, dir.x);
    let reach = max(max_abs(a), max_abs(b));
    var t = dot(a, n);
    if len > 0.0 {
        let near = select(p.p1, p.p0, max_abs(a) <= max_abs(b));
        t = line_offset(near, d, len, reach > EXACT_PX) * s;
    }
    let va = dot(a, dir);
    let vb = dot(b, dir);
    let radius = length(view.size) + length(view.anchor) + 4.0;
    var half = vec2<f32>(0.0, 1.0);
    var v0 = max(va - 0.5, -radius);
    var v1 = min(vb + 0.5, radius);
    let slack = max(reach * 4.8e-7, EDGE_INNER_PX);
    var w = vec2<f32>(-1.0, 1.0 + slack);
    if (p.kind & 255u) == KIND_SEGMENT {
        half = thin(f32(p.i0) * 0.5 * s);
        v0 = max(va - half.x - 1.0, -radius);
        v1 = min(vb + half.x + 1.0, radius);
        w = vec2<f32>(-half.x - 1.0, half.x + 1.0);
    }
    if v0 >= v1 || abs(t) > radius + half.x + 2.0 {
        (*out).pos = CULLED;
        return;
    }
    let along = mix(v0, v1, corner.x);
    let across = mix(w.x, w.y, corner.y);
    (*out).pos = clip_of(along * dir + (t + across) * n);
    (*out).a = vec4<f32>(dir, t, half.x);
    (*out).b = vec4<f32>(va, vb, half.y, slack);
}

fn arc_vertex(p: Prim, corner: vec2<f32>, out: ptr<function, PrimOut>) {
    let s = view.scale;
    let o = rel(p.p2) * s;
    let r = f32(p.i1) * s;
    let half = thin(f32(p.i0) * 0.5 * s);
    let far = max_abs(o) > EXACT_PX && fits(p.p2);
    let e = view.center - p.p2;
    let sv = vec2<f32>(p.p0 - p.p2) * s;
    let ev = vec2<f32>(p.p1 - p.p2) * s;
    var k = dot(o, o) - r * r;
    var cs0 = cross2(sv, -o);
    var ce0 = cross2(-o, ev);
    if far {
        k = square_exact(e, p.i1) * s * s;
        cs0 = cross_exact(p.p0 - p.p2, e) * s * s;
        ce0 = cross_exact(e, p.p1 - p.p2) * s * s;
    }
    let cap_s = rel(p.p0) * s;
    let cap_e = rel(p.p1) * s;
    let wide = (p.kind & ARC_WIDE) != 0u;
    var lo = min(cap_s, cap_e);
    var hi = max(cap_s, cap_e);
    var axes = array<vec2<f32>, 4>(vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0), vec2<f32>(-1.0, 0.0), vec2<f32>(0.0, -1.0));
    for (var i = 0; i < 4; i++) {
        let u = axes[i];
        let a = cross2(sv, u) >= 0.0;
        let b = cross2(u, ev) >= 0.0;
        if select(a && b, a || b, wide) {
            lo = min(lo, o + u * r);
            hi = max(hi, o + u * r);
        }
    }
    let pad = vec2<f32>(half.x + 1.5 + max_abs(o) * 4.8e-7);
    (*out).pos = box_corner(lo - pad, hi + pad, corner);
    (*out).a = vec4<f32>(o, r, k);
    (*out).b = vec4<f32>(sv, ev);
    (*out).c = vec4<f32>(cs0, ce0, half.x, half.y);
    (*out).d = vec4<f32>(cap_s, cap_e);
}

fn disc_vertex(p: Prim, corner: vec2<f32>, out: ptr<function, PrimOut>) {
    let s = view.scale;
    let o = rel(p.p0) * s;
    let outer = f32(p.i0) * s;
    let inner = f32(p.i1) * s;
    let far = max_abs(o) > EXACT_PX && fits(p.p0);
    let e = view.center - p.p0;
    let r = max(outer, 0.5);
    var ko = dot(o, o) - r * r;
    var ki = dot(o, o) - inner * inner;
    if far {
        ko = square_exact(e, p.i0) * s * s;
        ki = square_exact(e, p.i1) * s * s;
    }
    let pad = vec2<f32>(r + 1.5 + max_abs(o) * 4.8e-7);
    (*out).pos = box_corner(o - pad, o + pad, corner);
    (*out).a = vec4<f32>(o, r, ko);
    (*out).b = vec4<f32>(inner, ki, min(outer * outer * 4.0, 1.0), 0.0);
}

fn rect_vertex(p: Prim, corner: vec2<f32>, out: ptr<function, PrimOut>) {
    let s = view.scale;
    let o = rel(p.p0) * s;
    let rot = bitcast<vec2<f32>>(p.p2);
    let h = vec2<f32>(p.p1) * s;
    let he = max(h, vec2<f32>(0.5));
    let fade = min(h.x * 2.0, 1.0) * min(h.y * 2.0, 1.0);
    let aligned = (p.kind & AXIS_ALIGNED) != 0u;
    var g = vec2<f32>(dot(o, rot), cross2(rot, o));
    var lo_edge = g - he;
    var hi_edge = g + he;
    if aligned && max_abs(o) > EXACT_PX && fits(p.p0) {
        let c = vec2<i32>(i32(round(rot.x)), i32(round(rot.y)));
        let x = p.p0 - view.center;
        let gi = vec2<i32>(c.x * x.x + c.y * x.y, c.x * x.y - c.y * x.x);
        g = vec2<f32>(gi) * s;
        lo_edge = vec2<f32>(gi - p.p1) * s;
        hi_edge = vec2<f32>(gi + p.p1) * s;
    }
    let reach = max_abs(o) + max(h.x, h.y);
    let pad = he + vec2<f32>(1.5 + reach * 4.8e-7);
    if aligned {
        let ext = abs(vec2<f32>(rot.x * pad.x, rot.y * pad.x)) + abs(vec2<f32>(rot.y * pad.y, rot.x * pad.y));
        (*out).pos = box_corner(o - ext, o + ext, corner);
    } else {
        let local = mix(-pad, pad, corner);
        let q = o + vec2<f32>(local.x * rot.x - local.y * rot.y, local.x * rot.y + local.y * rot.x);
        let ext = abs(vec2<f32>(rot.x * pad.x, rot.y * pad.x)) + abs(vec2<f32>(rot.y * pad.y, rot.x * pad.y));
        if any(o + ext < screen_lo()) || any(o - ext > screen_hi()) {
            (*out).pos = CULLED;
        } else {
            (*out).pos = clip_of(q);
        }
    }
    (*out).a = vec4<f32>(lo_edge, hi_edge);
    (*out).b = vec4<f32>(g, f32(p.i0) * s, f32(p.i1) * s);
    (*out).c = vec4<f32>(rot, fade, 0.0);
}

fn point_px() -> f32 {
    return view.scale / (view.lod_scale * POINTS_PER_VIEW_SCALE);
}

fn cross_vertex(p: Prim, corner: vec2<f32>, out: ptr<function, PrimOut>) {
    let o = rel(p.p0) * view.scale;
    let point = point_px();
    let pad = vec2<f32>(CROSS_ARM * point + 1.5);
    (*out).pos = box_corner(o - pad, o + pad, corner);
    (*out).a = vec4<f32>(o, CROSS_ARM * point, max(point * 0.5, 0.5));
}

fn off_screen(p: Prim, kind: u32) -> bool {
    let s = view.scale;
    var center = rel(p.p0) * s;
    var extent = vec2<f32>(length(vec2<f32>(p.p1)) * s);
    switch kind {
        case 1u, 2u: {
            let b = rel(p.p1) * s;
            extent = abs(b - center) * 0.5 + f32(p.i0) * 0.5 * s;
            center = (center + b) * 0.5;
        }
        case 3u: {
            center = rel(p.p2) * s;
            extent = vec2<f32>((f32(p.i1) + f32(p.i0) * 0.5) * s);
        }
        case 4u: {
            extent = vec2<f32>(f32(p.i0) * s);
        }
        case 6u: {
            extent = vec2<f32>(CROSS_ARM * point_px());
        }
        default: {}
    }
    let pad = extent + 4.0 + (max_abs(center) + max(extent.x, extent.y)) * 4.8e-7;
    return outside(center - pad, center + pad, view.clip) && outside(center - pad, center + pad, view.also);
}

fn outside(lo: vec2<f32>, hi: vec2<f32>, clip: vec4<f32>) -> bool {
    let seen = board_box(clip);
    return any(hi < seen.xy) || any(lo > seen.zw);
}

fn tri_off_screen(t: Tri) -> bool {
    let s = view.scale;
    let q0 = rel(t.v0) * s;
    let q1 = rel(t.v1) * s;
    let q2 = rel(t.v2) * s;
    let lo = min(q0, min(q1, q2));
    let hi = max(q0, max(q1, q2));
    let pad = 4.0 + max(max_abs(lo), max_abs(hi)) * 4.8e-7;
    return outside(lo - pad, hi + pad, view.clip) && outside(lo - pad, hi + pad, view.also);
}

@compute @workgroup_size(64)
fn cull_prims(@builtin(local_invocation_index) local: u32, @builtin(workgroup_id) group: vec3<u32>) {
    let index = near[group.x] * 64u + local;
    var keep = false;
    if index < draw.total {
        let p = placed(prims[index]);
        let kind = p.kind & 255u;
        keep = kind != 0u && !zoomed_out(p.shape) && !off_screen(p, kind);
    }
    keep_listed(keep, index, local);
}

@compute @workgroup_size(64)
fn cull_tris(@builtin(local_invocation_index) local: u32, @builtin(workgroup_id) group: vec3<u32>) {
    let index = near[group.x] * 64u + local;
    var keep = false;
    if index < draw.total {
        let t = placed_tri(tris[index]);
        keep = !zoomed_out(t.shape) && !tri_off_screen(t);
    }
    keep_listed(keep, index, local);
}

fn keep_listed(keep: bool, index: u32, local: u32) {
    if local == 0u {
        atomicStore(&group_kept, 0u);
    }
    workgroupBarrier();
    var at = 0u;
    if keep {
        at = atomicAdd(&group_kept, 1u);
    }
    workgroupBarrier();
    let kept_here = atomicLoad(&group_kept);
    if local == 0u && kept_here > 0u {
        group_base = atomicAdd(&draw.instance_count, kept_here);
    }
    workgroupBarrier();
    if keep {
        kept[group_base + at] = index;
    }
}

@vertex
fn prim_vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PrimOut {
    return prim_out(vi, physical(ii));
}

@vertex
fn prim_listed_vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PrimOut {
    return prim_out(vi, listed[ii]);
}

@vertex
fn prim_lit_vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PrimOut {
    return prim_lit_out(vi, physical(ii));
}

@vertex
fn prim_lit_listed_vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PrimOut {
    return prim_lit_out(vi, listed[ii]);
}

fn prim_lit_out(vi: u32, ii: u32) -> PrimOut {
    if base_tone(prims[ii].shape).y == 0.0 {
        return culled();
    }
    return prim_out(vi, ii);
}

fn prim_out(vi: u32, ii: u32) -> PrimOut {
    let p = placed(prims[ii]);
    let kind = p.kind & 255u;
    if kind == 0u || zoomed_out(p.shape) || off_screen(p, kind) {
        return culled();
    }
    var out = culled();
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u)) * 2.0;
    switch kind {
        case 1u, 2u: { segment_vertex(p, corner, &out); }
        case 3u: { arc_vertex(p, corner, &out); }
        case 4u: { disc_vertex(p, corner, &out); }
        case 6u: { cross_vertex(p, corner, &out); }
        default: { rect_vertex(p, corner, &out); }
    }
    out.kind = p.kind;
    out.tone = tone(p.shape);
    out.tint = tint_of(p.shape);
    return out;
}

struct LeanOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) a: vec4<f32>,
    @location(1) @interpolate(flat) b: vec4<f32>,
};

@vertex
fn lean_vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> LeanOut {
    var out: LeanOut;
    out.pos = CULLED;
    let p = placed(prims[ii]);
    let kind = p.kind & 255u;
    if (kind != KIND_SEGMENT && kind != KIND_EDGE) || zoomed_out(p.shape) || off_screen(p, kind) {
        return out;
    }
    var full = culled();
    segment_vertex(p, vec2<f32>(f32(vi & 1u), f32(vi >> 1u)) * 2.0, &full);
    let tone = tone(p.shape).x;
    out.pos = full.pos;
    out.a = full.a;
    out.b = full.b;
    if kind == KIND_EDGE {
        out.b.z = tone;
    } else {
        out.b.w = tone;
    }
    return out;
}

fn lean_cover(i: LeanOut) -> f32 {
    let d = unturned(i.pos.xy - view.anchor);
    let dir = i.a.xy;
    let n = vec2<f32>(-dir.y, dir.x);
    let v = dot(d, dir);
    let w = dot(d, n) - i.a.z;
    if i.a.w == 0.0 {
        if v < i.b.x || v > i.b.y || w > i.b.w {
            return 0.0;
        }
        return clamp(0.5 + w, 0.0, 1.0);
    }
    let along = clamp(v, i.b.x, i.b.y);
    let dist = length(vec2<f32>(v - along, w)) - i.a.w;
    return clamp(0.5 - dist, 0.0, 1.0) * i.b.z;
}

@fragment
fn lean_fragment(i: LeanOut) -> @location(0) vec4<f32> {
    let c = lean_cover(i);
    if c <= 0.0 {
        discard;
    }
    return vec4<f32>(c * select(i.b.w, i.b.z, i.a.w == 0.0));
}

fn segment_coverage(i: PrimOut, d: vec2<f32>) -> f32 {
    let dir = i.a.xy;
    let n = vec2<f32>(-dir.y, dir.x);
    let v = dot(d, dir);
    let w = dot(d, n) - i.a.z;
    if (i.kind & 255u) == KIND_EDGE {
        if v < i.b.x || v > i.b.y || w > i.b.w {
            return 0.0;
        }
        return clamp(0.5 + w, 0.0, 1.0);
    }
    let along = clamp(v, i.b.x, i.b.y);
    let dist = length(vec2<f32>(v - along, w)) - i.a.w;
    return clamp(0.5 - dist, 0.0, 1.0) * i.b.z;
}

fn arc_coverage(i: PrimOut, d: vec2<f32>) -> f32 {
    let o = i.a.xy;
    let r = i.a.z;
    let k = i.a.w;
    let p = d - o;
    let radial = (k - 2.0 * dot(o, d) + dot(d, d)) / max(length(p) + r, 1e-6);
    let cs = i.c.x + cross2(i.b.xy, d);
    let ce = i.c.y + cross2(d, i.b.zw);
    let wide = (i.kind & ARC_WIDE) != 0u;
    let inside = select(cs >= 0.0 && ce >= 0.0, cs >= 0.0 || ce >= 0.0, wide);
    let half = i.c.z;
    var dist = min(length(d - i.d.xy), length(d - i.d.zw)) - half;
    if inside {
        dist = min(dist, abs(radial) - half);
    }
    return clamp(0.5 - dist, 0.0, 1.0) * i.c.w;
}

fn disc_coverage(i: PrimOut, d: vec2<f32>) -> f32 {
    let o = i.a.xy;
    let q = dot(d, d) - 2.0 * dot(o, d);
    let l = length(d - o);
    let outer = (i.a.w + q) / max(l + i.a.z, 1e-6);
    var c = clamp(0.5 - outer, 0.0, 1.0);
    if i.b.x > 0.0 {
        let inner = (i.b.y + q) / max(l + i.b.x, 1e-6);
        c = min(c, clamp(0.5 + inner, 0.0, 1.0));
    }
    return c * i.b.z;
}

fn rect_coverage(i: PrimOut, d: vec2<f32>) -> f32 {
    let rot = i.c.xy;
    let ld = vec2<f32>(dot(d, rot), cross2(rot, d));
    let u = max(ld - i.a.zw, i.a.xy - ld);
    let side = ld - i.b.xy;
    var bit = 1u;
    if side.x >= 0.0 {
        bit = bit << 1u;
    }
    if side.y >= 0.0 {
        bit = bit << 2u;
    }
    let chamfer = i.b.w;
    var dist: f32;
    if ((i.kind >> 8u) & bit) != 0u && chamfer > 0.0 {
        dist = max(max(u.x, u.y), (u.x + u.y + chamfer) * 0.70710678);
    } else {
        let r = i.b.z;
        dist = length(max(u + r, vec2<f32>(0.0))) + min(max(u.x + r, u.y + r), 0.0) - r;
    }
    return clamp(0.5 - dist, 0.0, 1.0) * i.c.z;
}

fn cross_coverage(i: PrimOut, d: vec2<f32>) -> f32 {
    let p = abs(d - i.a.xy);
    let horizontal = max(p.x - i.a.z, p.y - i.a.w);
    let vertical = max(p.y - i.a.z, p.x - i.a.w);
    return clamp(0.5 - min(horizontal, vertical), 0.0, 1.0);
}

fn prim_cover(i: PrimOut) -> f32 {
    let d = unturned(i.pos.xy - view.anchor);
    var c = 0.0;
    switch i.kind & 255u {
        case 1u, 2u: { c = segment_coverage(i, d); }
        case 3u: { c = arc_coverage(i, d); }
        case 4u: { c = disc_coverage(i, d); }
        case 6u: { c = cross_coverage(i, d); }
        default: { c = rect_coverage(i, d); }
    }
    return c;
}

@fragment
fn prim_cover_fragment(i: PrimOut) -> @location(0) vec4<f32> {
    let c = prim_cover(i);
    if c <= 0.0 {
        discard;
    }
    return vec4<f32>(c * i.tone.x);
}

@fragment
fn prim_lit_fragment(i: PrimOut) -> @location(0) vec4<f32> {
    let c = prim_cover(i);
    if c <= 0.0 {
        discard;
    }
    return vec4<f32>(c * i.tone.y);
}

@fragment
fn prim_tint_fragment(i: PrimOut) -> @location(0) vec4<f32> {
    if i.tint == 0u || i.tone.x <= 0.0 || prim_cover(i) <= 0.0 {
        discard;
    }
    return palette[i.tint];
}

struct TriOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) edges: u32,
    @location(1) @interpolate(flat) tone: vec2<f32>,
    @location(2) @interpolate(flat) e0: vec4<f32>,
    @location(3) @interpolate(flat) e1: vec4<f32>,
    @location(4) @interpolate(flat) e2: vec4<f32>,
    @location(5) @interpolate(flat) tint: u32,
};

fn edge_line(a: vec2<i32>, b: vec2<i32>, far: bool, sign: f32) -> vec4<f32> {
    let d = b - a;
    let df = vec2<f32>(d);
    let len = max(length(df), 1e-6);
    let n = vec2<f32>(-df.y, df.x) / len * sign;
    return vec4<f32>(n, line_offset(a, d, len, far) * view.scale * sign, 0.0);
}

@vertex
fn tri_vertex(@builtin(vertex_index) vi: u32) -> TriOut {
    return tri_out(vi % 3u, physical(vi / 3u));
}

@vertex
fn tri_listed_vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> TriOut {
    return tri_out(vi, listed[ii]);
}

@vertex
fn tri_lit_vertex(@builtin(vertex_index) vi: u32) -> TriOut {
    return tri_lit_out(vi % 3u, physical(vi / 3u));
}

@vertex
fn tri_lit_listed_vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> TriOut {
    return tri_lit_out(vi, listed[ii]);
}

fn tri_lit_out(corner: u32, index: u32) -> TriOut {
    if base_tone(tris[index].shape).y == 0.0 {
        var out: TriOut;
        out.pos = CULLED;
        return out;
    }
    return tri_out(corner, index);
}

fn tri_out(corner: u32, index: u32) -> TriOut {
    var out: TriOut;
    let t = placed_tri(tris[index]);
    let s = view.scale;
    if zoomed_out(t.shape) {
        out.pos = CULLED;
        return out;
    }
    let q0 = rel(t.v0) * s;
    let q1 = rel(t.v1) * s;
    let q2 = rel(t.v2) * s;
    let area = cross2(q1 - q0, q2 - q0);
    out.edges = t.edges;
    out.tone = tone(t.shape);
    out.tint = tint_of(t.shape);
    if area == 0.0 {
        out.pos = CULLED;
        return out;
    }
    let sign = select(-1.0, 1.0, area > 0.0);
    let far = max(max_abs(q0), max(max_abs(q1), max_abs(q2))) > EXACT_PX;
    if t.edges != 0u {
        out.e0 = edge_line(t.v0, t.v1, far, sign);
        out.e1 = edge_line(t.v1, t.v2, far, sign);
        out.e2 = edge_line(t.v2, t.v0, far, sign);
    }
    out.pos = clip_of(select(select(q2, q1, corner == 1u), q0, corner == 0u));
    return out;
}

fn edge_coverage(e: vec4<f32>, d: vec2<f32>) -> f32 {
    return clamp(0.5 + dot(d, e.xy) - e.z, 0.0, 1.0);
}

fn tri_cover(i: TriOut) -> f32 {
    let d = unturned(i.pos.xy - view.anchor);
    var c = 1.0;
    if (i.edges & 1u) != 0u {
        c = min(c, edge_coverage(i.e0, d));
    }
    if (i.edges & 2u) != 0u {
        c = min(c, edge_coverage(i.e1, d));
    }
    if (i.edges & 4u) != 0u {
        c = min(c, edge_coverage(i.e2, d));
    }
    return c;
}

@fragment
fn tri_cover_fragment(i: TriOut) -> @location(0) vec4<f32> {
    let c = tri_cover(i);
    if c <= 0.0 {
        discard;
    }
    return vec4<f32>(c * i.tone.x);
}

@fragment
fn tri_lit_fragment(i: TriOut) -> @location(0) vec4<f32> {
    let c = tri_cover(i);
    if c <= 0.0 {
        discard;
    }
    return vec4<f32>(c * i.tone.y);
}

@fragment
fn tri_tint_fragment(i: TriOut) -> @location(0) vec4<f32> {
    if i.tint == 0u || i.tone.x <= 0.0 || tri_cover(i) <= 0.0 {
        discard;
    }
    return palette[i.tint];
}

@vertex
fn clear_vertex(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn clear_fragment() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}
