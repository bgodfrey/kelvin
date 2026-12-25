use std::collections::HashMap;
use std::path::PathBuf;

use kelvin_engine::pcb::footprint::{Footprint, Model3d};
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::s3d_model::{S3dModel, SMesh};
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use serde_json::json;

use super::board3d::BoardShape;
use super::gltf::{Document, Node};
use super::materials::{linear, of_model, Material, Materials};
use super::mesh::{cross, dot, from_z_up, sub, unit, Mesh, Primitive, V3};
use super::quat::{self, Quat};
use super::{Options, Summary};
use crate::model3d::synth;

const METRES_PER_MM: f32 = 0.001;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Source {
    File(PathBuf),
    Synthesized(Vec<u8>),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: Source,
    opacity: u64,
    baked_scale: Option<[u64; 3]>,
}

struct Instance {
    mesh: usize,
    label: String,
    translation: [f64; 3],
    rotation: Quat,
    scale: [f64; 3],
}

struct Library<'a> {
    materials: &'a mut Materials,
    meshes: HashMap<Key, Option<usize>>,
}

impl Library<'_> {
    fn mesh(&mut self, document: &mut Document, key: Key, name: &str, model: &S3dModel, opacity: f64) -> Option<usize> {
        if let Some(mesh) = self.meshes.get(&key) {
            return *mesh;
        }
        let baked = key.baked_scale.map_or([1.0; 3], |scale| scale.map(|bits| f64::from_bits(bits) as f32));
        let mesh = convert(name, model, opacity as f32, baked, self.materials).map(|mesh| document.mesh(mesh));
        self.meshes.insert(key, mesh);
        mesh
    }
}

fn placed(mesh: usize, label: &str, model: &Model3d) -> Instance {
    let [rx, ry, rz] = model.rotation.map(f64::to_radians);
    let rotation = quat::about_y(-rz).then_after(quat::about_z(ry)).then_after(quat::about_x(-rx));
    let [x, y, z] = model.offset;
    let [sx, sy, sz] = model.scale;
    let scale = if sx * sy * sz < 0.0 { [1.0; 3] } else { [sx, sz, sy] };
    Instance { mesh, label: label.to_string(), translation: [x * 0.001, z * 0.001, -y * 0.001], rotation, scale }
}

fn baked_scale(model: &Model3d) -> Option<[u64; 3]> {
    (model.scale[0] * model.scale[1] * model.scale[2] < 0.0).then(|| model.scale.map(f64::to_bits))
}

fn stem(file_name: &str) -> &str {
    let file = file_name.rsplit(['/', '\\', ':']).next().unwrap_or(file_name);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

fn synth_key(model: &S3dModel) -> Vec<u8> {
    let mut key = Vec::new();
    for mesh in &model.meshes {
        key.extend(model.materials[mesh.material_idx as usize].diffuse.iter().flat_map(|v| v.to_le_bytes()));
        key.extend((mesh.positions.len() as u64).to_le_bytes());
        key.extend(mesh.positions.iter().flatten().flat_map(|v| ((v * 1e4).round() as i32).to_le_bytes()));
    }
    key
}

fn instances(
    adapter: &BoardAdapter,
    index: usize,
    cache: &mut ModelCache,
    library: &mut Library,
    document: &mut Document,
    options: &Options,
    summary: &mut Summary,
) -> (Vec<Instance>, Option<(synth::Package, bool)>) {
    let footprint: &Footprint = &adapter.board.footprints[index];
    let base_path = cache.footprint_library_path(footprint);
    let mut out = Vec::new();
    let mut unresolved = Vec::new();
    for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
        if model.opacity <= 0.0 || model.scale.iter().any(|v| v.abs() < 1e-9) {
            continue;
        }
        let Some(path) = cache.resolve_loadable(&model.filename, &base_path) else {
            unresolved.push(model.filename.clone());
            continue;
        };
        let Some(loaded) = cache.get_model(&model.filename, &base_path) else {
            unresolved.push(model.filename.clone());
            continue;
        };
        let loaded = loaded.clone();
        let key = Key { source: Source::File(path), opacity: model.opacity.to_bits(), baked_scale: baked_scale(model) };
        if let Some(mesh) = library.mesh(document, key, stem(&model.filename), &loaded, model.opacity) {
            out.push(placed(mesh, stem(&model.filename), model));
        }
    }
    summary.models += out.len();
    let mut package = None;
    if options.synthesize && out.is_empty() && synth::is_missing(footprint, &base_path, cache) {
        if let Some(part) = synth::synthesize(&adapter.board, footprint) {
            let key = Key { source: Source::Synthesized(synth_key(&part.model)), opacity: 1.0f64.to_bits(), baked_scale: None };
            let name = format!("{} (synthesized)", footprint.fpid.item);
            if let Some(mesh) = library.mesh(document, key, &name, &part.model, 1.0) {
                out.push(Instance { mesh, label: name, translation: [0.0; 3], rotation: quat::IDENTITY, scale: [1.0; 3] });
                package = Some((part.package, part.height_estimated));
                summary.synthesized += 1;
            }
        }
    }
    if out.is_empty() && !unresolved.is_empty() {
        summary.missing.push(format!("{}: {}", footprint.reference(), unresolved.join(", ")));
    } else if !unresolved.is_empty() && package.is_some() {
        summary.replaced += 1;
    }
    (out, package)
}

pub fn add(adapter: &BoardAdapter, shape: &BoardShape, cache: &mut ModelCache, options: &Options, materials: &mut Materials, document: &mut Document, summary: &mut Summary) -> Vec<usize> {
    cache.load_embedded(&adapter.board);
    cache.preload_footprints(&adapter.board.footprints);
    let mut library = Library { materials, meshes: HashMap::new() };
    let mut nodes = Vec::new();
    for (index, footprint) in adapter.board.footprints.iter().enumerate() {
        if !adapter.is_footprint_shown(footprint) {
            continue;
        }
        let (instances, package) = instances(adapter, index, cache, &mut library, document, options, summary);
        if instances.is_empty() {
            continue;
        }
        summary.parts += 1;
        let flipped = footprint.is_flipped();
        let face = if flipped { &shape.back } else { &shape.front };
        let origin = from_z_up(shape.local(footprint.pos, face.component_z)).map(|v| f64::from(v) * 0.001);
        let turn = quat::about_y(footprint.orient.as_radians());
        let rotation = if flipped { turn.then_after(quat::about_x(std::f64::consts::PI)) } else { turn };
        let name = match footprint.reference() {
            "" => format!("footprint {}", index + 1),
            reference => reference.to_string(),
        };
        let mut node = Node::named(name.clone());
        node.extras.insert("reference".into(), json!(footprint.reference()));
        node.extras.insert("value".into(), json!(footprint.value()));
        node.extras.insert("footprint".into(), json!(footprint.fpid.item));
        node.extras.insert("side".into(), json!(if flipped { "back" } else { "front" }));
        if let Some((package, height_estimated)) = package {
            node.extras.insert("synthesized".into(), json!(package.label()));
            if height_estimated {
                node.extras.insert("height_estimated".into(), json!(true));
            }
        }
        if footprint.is_dnp() {
            node.extras.insert("dnp".into(), json!(true));
        }
        let uniform = |scale: [f64; 3]| (scale[0] - scale[1]).abs() < 1e-9 && (scale[1] - scale[2]).abs() < 1e-9;
        if let [only] = instances.as_slice() {
            let offset = rotation.rotate(only.translation);
            node.translation = std::array::from_fn(|i| origin[i] + offset[i]);
            node.rotation = rotation.then_after(only.rotation).0;
            node.scale = only.scale;
            node.mesh = Some(only.mesh);
            if !uniform(only.scale) {
                node.extras.insert("model".into(), json!(only.label));
            }
        } else {
            node.translation = origin;
            node.rotation = rotation.0;
            for instance in instances {
                let mut child = Node::named(format!("{name} {}", instance.label));
                child.translation = instance.translation;
                child.rotation = instance.rotation.0;
                child.scale = instance.scale;
                child.mesh = Some(instance.mesh);
                node.children.push(document.node(child));
            }
        }
        nodes.push(document.node(node));
    }
    nodes
}

struct Triangle {
    corners: [u32; 3],
    primitive: usize,
}

fn convert(name: &str, model: &S3dModel, opacity: f32, baked: V3, materials: &mut Materials) -> Option<Mesh> {
    let mut primitives: Vec<Primitive> = Vec::new();
    let mut sources: Vec<Material> = Vec::new();
    for mesh in &model.meshes {
        let Some(source) = model.materials.get(mesh.material_idx as usize) else { continue };
        let mut material = of_model(source, opacity);
        if mesh.colors.is_some() {
            material.base_color = [1.0, 1.0, 1.0, material.base_color[3]];
            material.name = "Vertex colours".into();
        }
        let primitive = welded(mesh, baked, primitives.len());
        if !primitive.indices.is_empty() {
            primitives.push(primitive);
            sources.push(material);
        }
    }
    if primitives.is_empty() {
        return None;
    }
    let open = orient(&mut primitives);
    for ((primitive, mut material), open) in primitives.iter_mut().zip(sources).zip(open) {
        material.double_sided = open;
        primitive.material = materials.add(material);
    }
    Some(Mesh { name: name.to_string(), primitives })
}

fn welded(mesh: &SMesh, baked: V3, material: usize) -> Primitive {
    let mut out = Primitive::new(material);
    let mut seen: HashMap<([u32; 3], [i16; 3], [u32; 3]), u32> = HashMap::new();
    for triangle in mesh.face_idx.chunks_exact(3) {
        let corners = [triangle[0], triangle[1], triangle[2]].map(|i| i as usize);
        if corners.iter().any(|&i| i >= mesh.positions.len()) {
            continue;
        }
        let mut points = corners.map(|i| from_z_up(std::array::from_fn(|axis| mesh.positions[i][axis] * baked[axis] * METRES_PER_MM)));
        if points.iter().flatten().any(|v| !v.is_finite()) {
            continue;
        }
        let Some(face) = unit(cross(sub(points[1], points[0]), sub(points[2], points[0]))) else { continue };
        let mut normals = corners.map(|i| {
            let n = mesh.normals.get(i).copied().unwrap_or_default();
            unit(from_z_up(std::array::from_fn(|axis| n[axis] / baked[axis]))).unwrap_or(face)
        });
        let mut order = [0, 1, 2];
        let agreement: f32 = normals.iter().map(|n| dot(*n, face)).sum();
        if agreement < 0.0 {
            order = [0, 2, 1];
        }
        let face = if order == [0, 1, 2] { face } else { face.map(|v| -v) };
        for normal in &mut normals {
            if dot(*normal, face) <= 0.0 {
                *normal = face;
            }
        }
        points = order.map(|i| points[i]);
        normals = order.map(|i| normals[i]);
        let colours = order.map(|i| mesh.colors.as_ref().and_then(|colours| colours.get(corners[i])).copied());
        for ((point, normal), colour) in points.into_iter().zip(normals).zip(colours) {
            let colour = colour.map(|c| c.map(linear));
            let key = (point.map(f32::to_bits), normal.map(|v| (v * 2000.0).round() as i16), colour.unwrap_or_default().map(f32::to_bits));
            let index = *seen.entry(key).or_insert_with(|| {
                if mesh.colors.is_some() {
                    let [r, g, b] = colour.unwrap_or([1.0; 3]);
                    out.colors.push([r, g, b, 1.0]);
                }
                out.vertex(point, normal)
            });
            out.indices.push(index);
        }
    }
    out
}

fn root(parents: &mut [u32], mut node: u32) -> u32 {
    while parents[node as usize] != node {
        parents[node as usize] = parents[parents[node as usize] as usize];
        node = parents[node as usize];
    }
    node
}

fn orient(primitives: &mut [Primitive]) -> Vec<bool> {
    let mut points: HashMap<[i64; 3], u32> = HashMap::new();
    let mut triangles = Vec::new();
    for (index, primitive) in primitives.iter().enumerate() {
        for corners in primitive.indices.chunks_exact(3) {
            let welded = [corners[0], corners[1], corners[2]].map(|i| {
                let key = primitive.positions[i as usize].map(|v| (f64::from(v) * 1e7).round() as i64);
                let next = points.len() as u32;
                *points.entry(key).or_insert(next)
            });
            triangles.push((welded, Triangle { corners: [corners[0], corners[1], corners[2]], primitive: index }));
        }
    }
    let mut parents: Vec<u32> = (0..points.len() as u32).collect();
    for (welded, _) in &triangles {
        let first = root(&mut parents, welded[0]);
        for &other in &welded[1..] {
            let other = root(&mut parents, other);
            parents[other as usize] = first;
        }
    }
    #[derive(Default)]
    struct Component {
        edges: HashMap<(u32, u32), i32>,
        volume: f64,
        members: Vec<usize>,
        origin: Option<V3>,
    }
    let mut components: HashMap<u32, Component> = HashMap::new();
    for (index, (welded, triangle)) in triangles.iter().enumerate() {
        let component = components.entry(root(&mut parents, welded[0])).or_default();
        component.members.push(index);
        for side in 0..3 {
            let (a, b) = (welded[side], welded[(side + 1) % 3]);
            if a != b {
                *component.edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        let corners = triangle.corners.map(|i| primitives[triangle.primitive].positions[i as usize]);
        let origin = *component.origin.get_or_insert(corners[0]);
        let [a, b, c] = corners.map(|p| sub(p, origin).map(f64::from));
        component.volume += (a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0;
    }
    let mut open = vec![false; primitives.len()];
    let mut inverted = vec![false; triangles.len()];
    for component in components.values() {
        let closed = component.edges.values().all(|balance| *balance == 0);
        for &member in &component.members {
            if !closed {
                open[triangles[member].1.primitive] = true;
            } else if component.volume < -1e-15 {
                inverted[member] = true;
            }
        }
    }
    if inverted.iter().any(|v| *v) {
        let mut offsets = vec![0usize; primitives.len()];
        let mut turned: Vec<Vec<bool>> = primitives.iter().map(|p| vec![false; p.positions.len()]).collect();
        for ((_, triangle), inverted) in triangles.iter().zip(&inverted) {
            let first = offsets[triangle.primitive];
            offsets[triangle.primitive] += 3;
            if !inverted {
                continue;
            }
            primitives[triangle.primitive].indices.swap(first + 1, first + 2);
            for &corner in &triangle.corners {
                if !std::mem::replace(&mut turned[triangle.primitive][corner as usize], true) {
                    let normal = &mut primitives[triangle.primitive].normals[corner as usize];
                    *normal = normal.map(|v| -v);
                }
            }
        }
    }
    open
}
