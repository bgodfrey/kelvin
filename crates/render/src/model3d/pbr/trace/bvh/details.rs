use kelvin_engine::pcb::layer::{B_CU, B_MASK, B_PASTE, F_CU, F_MASK, F_PASTE};
use kelvin_engine::pcb::model3d::resolver::model_key;
use kelvin_engine::pcb::pad::{Pad, PadAttrib, PadProp};
use kelvin_engine::pcb::padstack::PadShape;
use rustc_hash::FxHashMap;

use crate::model3d::glm::{add, cross, dot, mul_vec4, normalize, scale, sub, Mat4, Vec3};
use crate::model3d::synth::{bands, marking, names};
use super::{Bounds, Instances, Item, ModelArrays, Object, StudioScene, Triangle, Zeroable};

fn pack(n: Vec3) -> u32 {
    u32::from_le_bytes([n[0], n[1], n[2], 0.0].map(|c| (c * 127.0).round() as i8 as u8))
}

pub(super) fn edges(triangles: &mut [Item<Triangle>]) {
    let mut pairs = FxHashMap::default();
    let key = |p: Vec3| p.map(|c| (c * 10000.0).round() as i32);
    for i in 0..triangles.len() {
        let Triangle { a, b, c, .. } = triangles[i].value;
        let n = normalize(cross(sub(b, a), sub(c, a)));
        for (k, [p, q]) in [[b, c], [c, a], [a, b]].into_iter().enumerate() {
            let mut ends = [key(p), key(q)];
            ends.sort_unstable();
            if let Some((j, l, other)) = pairs.insert(ends, (i, k, n)) {
                if dot(n, other).abs() < 0.92 {
                    triangles[i].value.edge[k] = pack(other);
                    triangles[j].value.edge[l] = pack(n);
                }
            }
        }
    }
}

fn transform(world: &Mat4, p: Vec3) -> Vec3 {
    let [x, y, z, _] = mul_vec4(world, [p[0], p[1], p[2], 1.0]);
    [x, y, z]
}

fn section(scene: &StudioScene, world: &Mat4, metal: &[Vec3]) -> [Vec<Vec3>; 2] {
    let mut cuts = [Vec::new(), Vec::new()];
    for tri in metal.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|i| transform(world, tri[i]));
        for (cut, z) in cuts.iter_mut().zip(scene.surface_z) {
            for (p, q) in [(a, b), (b, c), (c, a)] {
                if (p[2] < z) != (q[2] < z) {
                    cut.push(add(p, scale(sub(q, p), (z - p[2]) / (q[2] - p[2]))));
                }
            }
        }
    }
    cuts
}

fn joint(pad: &Pad, side: usize, scene: &StudioScene, pins: &[Vec3], out: &mut Vec<Item<Triangle>>) {
    let (cu, mask, paste, up) = [(F_CU, F_MASK, F_PASTE, 1.0), (B_CU, B_MASK, B_PASTE, -1.0)][side];
    if pad.property != PadProp::None || !pad.is_on_layer(cu) || !pad.is_on_layer(mask) {
        return;
    }
    let through = pad.attribute == PadAttrib::Pth;
    if !through && !pad.is_on_layer(paste) {
        return;
    }
    let size = pad.size(cu);
    let half = [size.x, size.y].map(|x| x as f32 * 0.0000005);
    let small = half[0].min(half[1]);
    if small < 0.05 {
        return;
    }
    let round = match pad.shape(cu) {
        PadShape::RoundRect => 2.0 * small * pad.padstack.copper_layer(cu).shape.round_rect_radius_ratio as f32,
        PadShape::Rectangle => 0.0,
        PadShape::Oval | PadShape::Circle => small,
        _ => return,
    };
    let pos = pad.shape_pos(cu);
    let drill = pad.padstack.drill.size;
    if through && (drill.x <= 0 || drill.y <= 0) {
        return;
    }
    let limit = if through { [drill.x, drill.y].map(|d| d as f32 * 0.0000005) } else { half };
    let unit = scene.units_per_mm;
    let center = [pos.x as f32 * 1e-6 * unit, -(pos.y as f32) * 1e-6 * unit, scene.surface_z[side]];
    let (s, c) = (pad.padstack.orientation.as_radians() as f32).sin_cos();
    let offset = pad.pos - pos;
    let [dx, dy] = [offset.x as f32 * 1e-6, -(offset.y as f32) * 1e-6];
    let hole = if through { [c * dx + s * dy, c * dy - s * dx] } else { [0.0; 2] };
    if through && (0..2).any(|k| hole[k].abs() + limit[k] > half[k] + 0.001) {
        return;
    }
    let mut lo = half;
    let mut hi = half.map(|v| -v);
    let mut base = 1.0_f32;
    let mut corners = Vec::new();
    for &point in pins {
        let [x, y, z] = scale(sub(point, center), unit.recip());
        let xy = [c * x + s * y, c * y - s * x];
        if !(-0.04..=0.16).contains(&(up * z)) || (0..2).any(|k| (xy[k] - hole[k]).abs() > limit[k] + 0.015) {
            continue;
        }
        if through { corners.push(xy); }
        base = base.min(z * up);
        for i in 0..2 {
            lo[i] = lo[i].min(xy[i]);
            hi[i] = hi[i].max(xy[i]);
        }
    }
    if base > 0.13 || (0..2).any(|i| hi[i] - lo[i] < 0.025) {
        return;
    }
    let flat = !through || corners.iter().any(|p| {
        (0..2).all(|k| (p[k] - lo[k]).min(hi[k] - p[k]) < (hi[k] - lo[k]) * 0.06)
    });
    let height = if through { (small * 0.74).min(0.58) } else { (small * 0.61).min(0.16) } + base.max(0.0);
    let ring = |i: usize, t: f32| {
        let corner = i / 3;
        let (y, x) = ((corner as f32 + (i % 3) as f32 / 2.0) * std::f32::consts::FRAC_PI_2).sin_cos();
        let signs = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]][corner];
        let mut point = [0.0; 2];
        let mut run = 0.0;
        for k in 0..2 {
            let dir = [x, y][k];
            let radius = round.max(small * 0.10).min(small);
            let outer = ((half[k] - radius) * signs[k] + radius * dir) * 0.995;
            let inner = if signs[k] > 0.0 { hi[k] } else { lo[k] };
            let inset = (hi[k] - lo[k]) * 0.09;
            let pin = if !flat {
                (hi[k] + lo[k]) * 0.5 + (hi[k] - lo[k]) * 0.48 * dir
            } else {
                inner + inset * (dir - signs[k] * 1.25)
            };
            run += (outer - pin) * dir;
            point[k] = pin + (outer - pin) * (1.0 - t).powi(2);
        }
        let wetting = 1.0 + 0.063 * (center[0] * 37.0 + center[1] * 19.0 + 2.8 * x + y).sin();
        let height = height * wetting;
        let [a, b] = point;
        let p = add(center, scale([a * c - b * s, a * s + b * c, up * (0.002 + height * t * t * t)], unit));
        let n = normalize([(x * c - y * s) * height * 1.5 * t * t, (x * s + y * c) * height * 1.5 * t * t, up * run.max(0.01) * (1.0 - t)]);
        (p, pack(n))
    };
    for i in 0..12 {
        let j = (i + 1) % 12;
        for step in 0..4 {
            let t = step as f32 / 4.0;
            let (a, b, c, d) = (ring(i, t), ring(j, t), ring(j, t + 0.25), ring(i, t + 0.25));
            for [(a, na), (b, nb), (c, nc)] in [[a, b, c], [a, c, d]] {
                out.push(Triangle { a, b, c, na, nb, nc, material: 4, ..Triangle::zeroed() }.item());
            }
        }
    }
}

fn model(scene: &StudioScene, index: usize, owner: usize) -> &str {
    let footprint = &scene.design.footprints[owner];
    footprint.models.iter().find(|m| scene.mesh_of.get(model_key(&scene.design, footprint, &m.filename)) == Some(&index))
        .and_then(|m| m.filename.rsplit(['/', '\\']).next()).unwrap_or_default()
}

pub(super) fn alignment(scene: &StudioScene, placed: &mut Instances) {
    for draw in &placed.draws {
        for id in draw.instances.clone() {
            let inst = &mut placed.data[id as usize];
            let owner = inst.params[2] as usize;
            let file = model(scene, draw.mesh, owner);
            if matches!(file.as_bytes(), [b'R' | b'C', b'_', b'0'..=b'9', ..]) && file.contains("Metric") {
                let angle = 0.008 * (owner as f32 * 47.31).sin();
                inst.world = crate::model3d::glm::rotate(&inst.world, angle, [0.0, 0.0, 1.0]);
            }
        }
    }
}

fn header_pitch(file: &str) -> Option<f32> {
    let (_, rest) = file.strip_prefix("PinHeader_")?.split_once("_P")?;
    let (pitch, _) = rest.split_once("mm_Vertical.")?;
    pitch.parse::<f32>().ok().filter(|p| (1.0..=3.96).contains(p))
}

pub(super) fn pins(scene: &StudioScene, mesh: usize, owner: usize, body: Bounds, tris: &mut [Item<Triangle>]) {
    let Some(pitch) = header_pitch(model(scene, mesh, owner)) else { return };
    if !body.hi[2].is_finite() { return; }
    for item in tris {
        let t = &mut item.value;
        if t.material.to_le_bytes()[1] < 128 || item.bounds.hi[2] <= body.hi[2] { continue; }
        for p in [&mut t.a, &mut t.b, &mut t.c] {
            let length = (p[2] - body.hi[2]).max(0.0);
            let phase = (p[0] / pitch).round() * 47.19 + (p[1] / pitch).round() * 19.73;
            p[0] += length * 0.005 * (phase + 0.9).sin();
            p[1] += length * 0.005 * (phase * 1.31).cos();
            p[2] += length * 0.006 * ((phase * 1.7).sin() - 1.0);
        }
        *item = t.item();
    }
}

pub(super) fn finish(scene: &StudioScene, index: usize, owner: usize, body: Bounds, local: Bounds, obj: &mut Object) {
    let fp = &scene.design.footprints[owner];
    let file = model(scene, index, owner);
    let bounds = if body.lo[0].is_finite() { body } else { local };
    obj.lo = bounds.lo;
    obj.hi = bounds.hi;
    if file.starts_with("R_Axial_") {
        if let Some(code) = bands::resistor(fp.value().trim()) {
            obj.kind = if file.contains("_Vertical") { 2 } else { 1 };
            obj.count = code.bands.len() as u32;
            for (slot, band) in obj.bands.iter_mut().zip(code.bands) {
                let [r, g, b] = band.rgb;
                *slot = u32::from_le_bytes([r, g, b, band.metallic]);
            }
        }
    } else if file.starts_with("Screw_") && !file.contains("Hex") && !file.contains("Phillips") {
        obj.kind = 3;
        obj.lo = local.lo;
        obj.hi = local.hi;
    } else if let Some(pitch) = header_pitch(file) {
        obj.kind = 6;
        obj.bands[0] = pitch.to_bits();
    } else if fp.reference().starts_with('J') || file.starts_with("Connector_") {
        obj.kind = 4;
    } else if file.starts_with("C_0") && file.contains("Metric") && body.lo[0].is_finite() {
        obj.kind = 8;
        obj.bands[0] = body.lo[0].to_bits();
        obj.bands[1] = body.hi[0].to_bits();
        obj.lo = local.lo;
        obj.hi = local.hi;
    } else if file.starts_with("C_Disc_") {
        obj.kind = 5;
    }
}

pub(super) fn assembly(scene: &StudioScene, arrays: &ModelArrays, placed: &Instances, dress_parts: bool, out: &mut Vec<Item<Triangle>>) {
    for draw in &placed.draws {
        let mesh = &scene.meshes[draw.mesh];
        let mut contacts = Vec::new();
        let mut top = Vec::new();
        let Some(id) = draw.instances.clone().next() else { continue };
        let file = model(scene, draw.mesh, placed.data[id as usize].params[2] as usize);
        let chip = file.strip_prefix("R_").is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()));
        let front = file.starts_with("TO-92") && !file.contains("Horizontal");
        let axial = file.starts_with("CP_Axial_") && file.contains("_Horizontal");
        for part in &mesh.parts {
            let start = (mesh.first_index + part.first_index) as usize;
            for &index in &arrays.indices[start..start + part.index_count as usize] {
                let v = arrays.vertices[index as usize];
                if part.material.metallic > 0.5 {
                    contacts.push(v.position);
                } else if dress_parts && v.color[..3].iter().all(|&x| x < 110) {
                    let [x, y, z] = v.position;
                    if front && v.normal[1] < -124 {
                        top.push([x, z, -y]);
                    } else if !front && v.normal[2] > 124 {
                        top.push(v.position);
                    }
                }
            }
        }
        let mut vertices = contacts.clone();
        vertices.sort_unstable_by(|a,b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
        vertices.dedup();
        for id in draw.instances.clone() {
            let inst = &placed.data[id as usize];
            let fp = &scene.design.footprints[inst.params[2] as usize];
            if fp.is_dnp() || fp.models.iter().any(|m| m.filename.contains("synth_")) {
                continue;
            }
            let side = usize::from(fp.is_flipped());
            let pins: Vec<_> = vertices.iter().map(|&p| transform(&inst.world, p))
                .filter(|p| (p[2] - scene.surface_z[side]).abs() <= scene.units_per_mm * 0.16).collect();
            let mut cuts = None;
            for pad in &fp.pads {
                match pad.attribute {
                    PadAttrib::Smd if !pins.is_empty() => joint(pad, side, scene, &pins, out),
                    PadAttrib::Pth => {
                        let sections = cuts.get_or_insert_with(|| section(scene, &inst.world, &contacts));
                        for (face, points) in sections.iter().enumerate() {
                            joint(pad, face, scene, points, out);
                        }
                    }
                    _ => {}
                }
            }
            let text = fp.value().trim();
            if !dress_parts || text.is_empty() || text == "~" || text.contains('$') || text.len() > 32 {
                continue;
            }
            if axial {
                let span = sub(mesh.bbox_max, mesh.bbox_min);
                let r = span[1] * 0.5;
                if r > 0.5 && span[0] > span[1] {
                    let mid = scale(add(mesh.bbox_max, mesh.bbox_min), 0.5);
                    for tri in marking::triangles(text, (r * 0.32).min(0.85), [span[0] * 0.43, r * 0.45]) {
                        let [a, b, c] = tri.map(|[x, y]| {
                            let (sin, cos) = (y / r - 0.73).sin_cos();
                            transform(&inst.world, [mid[0] + x, mid[1] + (r + 0.008) * sin, mesh.bbox_max[2] - r + (r + 0.008) * cos])
                        });
                        let n = pack(normalize(cross(sub(b, a), sub(c, a))));
                        out.push(Triangle { a, b, c, na: n, nb: n, nc: n, material: 6, ..Triangle::zeroed() }.item());
                    }
                }
                continue;
            }
            let code;
            let text = if chip {
                let Some(value) = names::resistor_code(text) else { continue };
                code = value;
                &code
            } else {
                text
            };
            if !(chip || fp.reference().starts_with('U') || fp.reference().starts_with("IC") || (front && fp.reference().starts_with('Q'))) || top.is_empty() {
                continue;
            }
            let z = top.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
            let surface = if front { -mesh.bbox_min[1] } else { mesh.bbox_max[2] };
            if surface - z > 0.02 {
                continue;
            }
            let mut low = [f32::INFINITY; 2];
            let mut high = [f32::NEG_INFINITY; 2];
            for p in top.iter().filter(|p| p[2] > z - 0.003) {
                for k in 0..2 {
                    low[k] = low[k].min(p[k]);
                    high[k] = high[k].max(p[k]);
                }
            }
            let w = high[0] - low[0];
            let h = high[1] - low[1];
            if w.min(h) < (if chip { 0.42 } else { 1.0 }) {
                continue;
            }
            let axis = if front { 1 } else { 2 };
            let normal = normalize(inst.normal[axis][..3].try_into().unwrap());
            let n = pack(if front { scale(normal, -1.0) } else { normal });
            let height = if chip { 0.38 } else { 0.18 };
            for triangle in marking::triangles(text, (h * height).min(0.65), [w * 0.78, h * (height + 0.1)]) {
                let [a, b, c] = triangle.map(|[x, y]| {
                    let x = x + low[0] + w * 0.5;
                    let y = y + low[1] + h * 0.55;
                    transform(&inst.world, if front { [x, -z - 0.002, y] } else { [x, y, z + 0.002] })
                });
                out.push(Triangle { a, b, c, na: n, nb: n, nc: n, material: 5, ..Triangle::zeroed() }.item());
            }
        }
    }
}
