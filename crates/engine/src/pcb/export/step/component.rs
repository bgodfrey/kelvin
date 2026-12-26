// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (AddComponent, getModelLabel, getModelLocation) and pcbnew/exporters/step/exporter_step.cpp (the model loop of buildFootprint3DShapes).

use std::path::{Path, PathBuf};

use crate::geom::V2;
use crate::jobs::{Export3dFormat, ExportPcb3d};
use crate::libeval::units::wild_compare_string;
use crate::pcb::board::Board;
use crate::pcb::extruded::{extrusion_outline, extrusion_pin_outlines, ExtrudedBody};
use crate::pcb::footprint::{Footprint, Model3d, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::model3d::cache::ModelCache;
use crate::pcb::model3d::resolver::ModelOrigin;
use crate::pcb::model3d::s3d_model::S3dModel;

use super::mesh::{Point, Triangle};
use std::rc::Rc;

use super::exact::read_exact;
use super::model::{Body, Instance, Material, Part, StepModel};
use crate::pcb::export::Severity;
use super::zplace::ZPlacement;

const BOARD_OFFSET: f64 = 0.05;

const PIN_MATERIAL: Material = Material { name: "extruded_pin", color: [0.75, 0.75, 0.75, 1.0], metallic: 0.6, roughness: 0.3 };
const PIN_PROTRUSION_MM: f64 = 1.0;
const COMPONENT_MATERIAL: Material = Material { name: "component", color: [0.6, 0.6, 0.6, 1.0], metallic: 0.0, roughness: 0.0 };

const SUBSTITUTE_EXTENSIONS: &[&str] = &["stp", "step", "STP", "STEP", "Stp", "Step", "stpz", "stpZ", "STPZ", "step.gz", "stp.gz", "iges", "IGES", "igs", "IGS"];

pub type Affine = [[f64; 4]; 3];

fn compose(a: &Affine, b: &Affine) -> Affine {
    let mut out = [[0.0; 4]; 3];
    for row in 0..3 {
        for column in 0..4 {
            out[row][column] = a[row][0] * b[0][column] + a[row][1] * b[1][column] + a[row][2] * b[2][column] + if column == 3 { a[row][3] } else { 0.0 };
        }
    }
    out
}

fn translation(x: f64, y: f64, z: f64) -> Affine {
    [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]
}

fn rotation_x(angle: f64) -> Affine {
    let (s, c) = angle.sin_cos();
    [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0]]
}

fn rotation_y(angle: f64) -> Affine {
    let (s, c) = angle.sin_cos();
    [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0]]
}

fn rotation_z(angle: f64) -> Affine {
    let (s, c) = angle.sin_cos();
    [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
}

fn apply(matrix: &Affine, point: Point) -> Point {
    matrix.map(|[x, y, z, offset]| crate::geom::xyz::dot([x, y, z], point) + offset)
}

pub fn model_location(z: &ZPlacement<'_>, bottom: bool, position: [f64; 2], rotation: f64, offset: [f64; 3], orientation: [f64; 3]) -> Affine {
    let mut matrix = translation(position[0], -position[1], 0.0);
    let mut offset = offset;
    offset[2] += BOARD_OFFSET;
    let (body_z, body_thickness, _) = z.board_body();
    let mut top = body_z.max(body_z + body_thickness);
    let mut low = body_z.min(body_z + body_thickness);
    top += z.layer(F_CU).1;
    low += z.layer(B_CU).1;
    if bottom {
        offset[2] -= low;
        matrix = compose(&matrix, &rotation_z(rotation));
        matrix = compose(&matrix, &rotation_x(std::f64::consts::PI));
    } else {
        offset[2] += top;
        matrix = compose(&matrix, &rotation_z(rotation));
    }
    matrix = compose(&matrix, &translation(offset[0], offset[1], offset[2]));
    matrix = compose(&matrix, &rotation_z(-orientation[2]));
    matrix = compose(&matrix, &rotation_y(-orientation[1]));
    compose(&matrix, &rotation_x(-orientation[0]))
}

fn base_name(file_name: &str) -> &str {
    let after = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    after.rsplit_once('.').map_or(after, |(stem, _)| stem)
}

fn extension(path: &Path) -> String {
    path.extension().map(|ext| ext.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_vrml(path: &Path) -> bool {
    matches!(extension(path).to_lowercase().as_str(), "wrl" | "wrz")
}

fn is_step_extension(path: &Path) -> bool {
    matches!(extension(path).to_lowercase().as_str(), "stp" | "step" | "stpz" | "gz")
}

fn reader_name(path: &Path) -> &'static str {
    match extension(path).to_lowercase().as_str() {
        "wrl" | "wrz" => "readVRML",
        "igs" | "iges" => "readIGES",
        _ => "readSTEP",
    }
}

fn exact_format(params: &ExportPcb3d) -> bool {
    matches!(params.format, Export3dFormat::Step | Export3dFormat::Stpz)
}

fn substitute(path: &Path) -> Option<PathBuf> {
    let directory = path.parent()?;
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    SUBSTITUTE_EXTENSIONS.iter().map(|ext| directory.join(format!("{stem}.{ext}"))).find(|candidate| candidate.is_file())
}

pub fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

fn quantized(point: Point) -> [i64; 3] {
    point.map(|value| (value * 1e4).round() as i64)
}

fn cyclic(a: [i64; 3], b: [i64; 3], c: [i64; 3]) -> [[i64; 3]; 3] {
    [[a, b, c], [b, c, a], [c, a, b]].into_iter().min().expect("three rotations")
}

fn single_sided(triangles: Vec<Triangle>) -> Vec<Triangle> {
    let mut seen: std::collections::HashSet<[[i64; 3]; 3]> = std::collections::HashSet::new();
    let mut kept = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        let [a, b, c] = triangle.map(quantized);
        let forward = cyclic(a, b, c);
        if seen.contains(&cyclic(a, c, b)) && !seen.contains(&forward) {
            continue;
        }
        seen.insert(forward);
        kept.push(triangle);
    }
    kept
}

fn local_parts(model: &S3dModel, scale: [f64; 3]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for mesh in &model.meshes {
        let diffuse = model.materials.get(mesh.material_idx as usize).map_or(([0.6; 3], 0.0), |material| (material.diffuse, material.transparency));
        let linear = diffuse.0.map(srgb_to_linear);
        let material = Material { name: "component", color: [linear[0], linear[1], linear[2], 1.0 - diffuse.1], metallic: 0.0, roughness: 0.0 };
        let corner = |index: u32| {
            let position = mesh.positions[index as usize];
            [f64::from(position[0]) * scale[0], f64::from(position[1]) * scale[1], f64::from(position[2]) * scale[2]]
        };
        let triangles = single_sided(mesh.face_idx.chunks_exact(3).map(|face| [corner(face[0]), corner(face[1]), corner(face[2])]).collect());
        if triangles.is_empty() {
            continue;
        }
        parts.push(Part { material, triangles });
    }
    parts
}

fn placed(parts: &[Part], matrix: &Affine) -> Vec<Part> {
    parts.iter().map(|part| Part { material: part.material, triangles: part.triangles.iter().map(|triangle| triangle.map(|corner| apply(matrix, corner))).collect() }).collect()
}

pub struct ComponentSettings<'a> {
    pub board: &'a Board,
    pub params: &'a ExportPcb3d,
    pub z: ZPlacement<'a>,
    pub origin: V2,
    pub mesh_format: bool,
}

enum ModelSource {
    Missing,
    VrmlWithoutMesh,
    File(PathBuf, [f64; 3]),
}

fn model_source(cache: &ModelCache, settings: &ComponentSettings<'_>, model: &Model3d, origin: &ModelOrigin) -> ModelSource {
    let Some(main_path) = cache.resolve(&model.filename, origin).filter(|path| path.is_file()) else {
        return ModelSource::Missing;
    };
    if !is_vrml(&main_path) {
        return ModelSource::File(main_path, model.scale);
    }
    match if settings.params.subst_models { substitute(&main_path) } else { None } {
        Some(replacement) => ModelSource::File(replacement, [1.0; 3]),
        None if settings.mesh_format => ModelSource::File(main_path, model.scale),
        None => ModelSource::VrmlWithoutMesh,
    }
}

pub fn prefetch_models(settings: &ComponentSettings<'_>, cache: &mut ModelCache) {
    if settings.params.board_only || !settings.params.export_components {
        return;
    }
    let mut files = Vec::new();
    for footprint in &settings.board.footprints {
        let origin = cache.origin(settings.board, footprint);
        for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
            if let ModelSource::File(file, scale) = model_source(cache, settings, model, &origin) {
                if !(exact_format(settings.params) && scale == [1.0; 3] && is_step_extension(&file)) {
                    files.push(file.to_string_lossy().into_owned());
                }
            }
        }
    }
    let placed = ModelOrigin::default();
    let requests: Vec<(&str, &ModelOrigin)> = files.iter().map(|file| (file.as_str(), &placed)).collect();
    cache.preload(&requests);
}

fn add_extruded(settings: &ComponentSettings<'_>, footprint: &Footprint, body: &ExtrudedBody, bodies: &mut Vec<Body>) {
    let Some(outline) = extrusion_outline(settings.board, footprint, body) else { return };
    let (front, front_thickness) = settings.z.layer(F_CU);
    let (back, back_thickness) = settings.z.layer(B_CU);
    let board_top = front.max(front + front_thickness);
    let board_bottom = back.min(back + back_thickness);
    let flipped = footprint.layer == B_CU;
    let (standoff, height) = body.z_range();
    let z = if flipped { board_bottom - height } else { board_top + standoff };
    let mut shell = Vec::new();
    StepModel::make_shapes(&mut shell, &outline, height - standoff, z);
    let mut pins = Vec::new();
    if standoff > 0.0 {
        let (pin_outlines, peg_outlines) = extrusion_pin_outlines(footprint, body);
        let (pin_z, pin_height) = if flipped {
            let top = board_top + PIN_PROTRUSION_MM - body.offset[2];
            (board_bottom - standoff, top - (board_bottom - standoff))
        } else {
            let bottom = board_bottom - PIN_PROTRUSION_MM + body.offset[2];
            (bottom, board_top + standoff - bottom)
        };
        StepModel::make_shapes(&mut pins, &pin_outlines, pin_height, pin_z);
        StepModel::make_shapes(&mut shell, &peg_outlines, pin_height, pin_z);
    }
    let [red, green, blue, alpha] = body.rgba().map(|channel| channel as f32);
    let (metallic, roughness) = body.material.surface();
    let material = Material { name: "extruded_body", color: [red, green, blue, alpha], metallic, roughness };
    let name = format!("{} (extruded)", footprint.reference());
    for (solids, material, suffix) in [(shell, material, "_body"), (pins, PIN_MATERIAL, "_pin")] {
        if !solids.is_empty() {
            bodies.push(Body { name: name.clone(), product: format!("{}{suffix}", footprint.reference()), label: "Component", material, solids, parts: Vec::new(), instance: None });
        }
    }
}

pub fn add_components(settings: &ComponentSettings<'_>, cache: &mut ModelCache, footprint: &Footprint, bodies: &mut Vec<Body>, messages: &mut Vec<(Severity, String)>) {
    let params = settings.params;
    if footprint.attributes & (FP_THROUGH_HOLE | FP_SMD) == 0 && !params.include_unspecified {
        return;
    }
    if footprint.dnp_for_variant(&params.variant) && !params.include_dnp {
        return;
    }
    if params.board_only || !params.export_components {
        return;
    }
    if !params.component_filter.is_empty() {
        let found = params.component_filter.split([',', ' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()).any(|pattern| wild_compare_string(pattern, footprint.reference(), true));
        if !found {
            return;
        }
    }
    let origin = cache.origin(settings.board, footprint);
    let reference = footprint.reference().to_string();
    if let Some(extruded) = footprint.extruded.as_deref().filter(|body| body.show) {
        add_extruded(settings, footprint, extruded, bodies);
    }
    let position = [f64::from(footprint.pos.x.wrapping_sub(settings.origin.x)) / 1e6, f64::from(footprint.pos.y.wrapping_sub(settings.origin.y)) / 1e6];
    for model in footprint.models.iter().filter(|model: &&Model3d| model.show && !model.filename.is_empty()) {
        let (file, scale) = match model_source(cache, settings, model, &origin) {
            ModelSource::Missing => {
                messages.push((Severity::Warning, format!("Could not add 3D model for {reference}.\nFile not found: {}\n", model.filename)));
                continue;
            }
            ModelSource::VrmlWithoutMesh => {
                messages.push((Severity::Error, "Cannot use VRML models when exporting to non-mesh formats.\n".to_string()));
                continue;
            }
            ModelSource::File(file, scale) => (file, scale),
        };
        let rotation_radians = model.rotation.map(f64::to_radians);
        let matrix = model_location(&settings.z, footprint.layer == B_CU, position, footprint.orient.as_radians(), model.offset, rotation_radians);
        let key = format!("{}_{}_{}_{}", file.to_string_lossy(), scale[0], scale[1], scale[2]);
        let name = if reference.is_empty() { base_name(&model.filename).to_string() } else { reference.clone() };
        let product = base_name(&model.filename).to_string();
        let known = bodies.iter().find_map(|body| body.instance.as_ref().filter(|instance| instance.key == key));
        let exact = match known {
            Some(instance) => instance.exact.clone(),
            None if exact_format(params) && scale == [1.0; 3] => read_exact(&file).ok().map(Rc::new),
            None => None,
        };
        if let Some(exact) = exact {
            bodies.push(Body { name, product, label: "Component", material: COMPONENT_MATERIAL, solids: Vec::new(), parts: Vec::new(), instance: Some(Instance { key, matrix, parts: Rc::new(Vec::new()), exact: Some(exact) }) });
            continue;
        }
        let local = match known {
            Some(instance) => Rc::clone(&instance.parts),
            None => {
                let Some(loaded) = cache.get_model(&file.to_string_lossy(), &ModelOrigin::default()) else {
                    let path = file.to_string_lossy();
                    messages.push((Severity::Error, format!("{}() failed on filename '{path}'.\n", reader_name(&file))));
                    messages.push((Severity::Error, format!("No model for filename '{path}'.\n")));
                    continue;
                };
                Rc::new(local_parts(loaded, scale))
            }
        };
        let parts = placed(&local, &matrix);
        if parts.is_empty() {
            continue;
        }
        bodies.push(Body { name, product, label: "Component", material: parts[0].material, solids: Vec::new(), parts, instance: Some(Instance { key, matrix, parts: local, exact: None }) });
    }
}
