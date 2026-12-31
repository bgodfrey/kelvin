// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (the board origin of JobExportStep for VRML) with the scene
// that pcbnew/exporters/exporter_vrml.cpp builds.

pub mod cache;
pub mod discovery;
mod idf;
mod idf_board;
#[cfg(test)]
mod idf_board_tests;
pub mod idf_outlines;
mod iges;
pub mod placement;
pub mod resolver;
pub mod s3d_model;
pub mod sg;
mod sg_build;
mod sg_cache;
pub mod step;
pub mod stock;
pub mod substitution;
#[cfg(test)]
mod tests;
pub mod viewer;
pub mod vrml;
mod x3d;
#[cfg(test)]
mod x3d_tests;

use crate::core::ReadScope;
use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{json, Value};

use crate::core::{ArgDef, ArgKind, Args, CommandError, Engine, QueryDef};
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::export::vrml::exporter_vrml::BoardScene;
use crate::pcb::export::vrml::export_board_scene;
use crate::pcb::export::{ExportError, Reporter};
use crate::project::project_file::ProjectFile;

pub struct PluginManager {
    idf_color: i32,
}

impl Default for PluginManager {
    fn default() -> Self {
        PluginManager { idf_color: 1 }
    }
}

impl PluginManager {
    pub fn load_3d_model(&mut self, path: &Path) -> Option<sg::Scene> {
        let ext = path.extension()?.to_string_lossy().into_owned();
        match ext.to_lowercase().as_str() {
            "x3d" if ext == "x3d" || ext == "X3D" => x3d::load_x3d(path),
            "wrl" | "wrz" | "x3d" => vrml::load_vrml(path),
            "idf" if ext == "idf" || ext == "IDF" => idf::load_idf_outline(path, &mut self.idf_color),
            "emn" if ext == "emn" || ext == "EMN" => idf::load_idf_board(path, &mut self.idf_color),
            "stp" | "step" | "stpz" => step::load_step(path).ok(),
            "gz" if [".stp.gz", ".step.gz"].iter().any(|suffix| path.to_string_lossy().to_lowercase().ends_with(suffix)) => step::load_step(path).ok(),
            "igs" | "iges" => iges::load_iges(path).ok(),
            _ => None,
        }
    }
}

pub fn board_centre_mm(board: &Board) -> (f64, f64) {
    let centre = board_edges_bbox(board).centre();
    (f64::from(centre.x) / 1e6, f64::from(centre.y) / 1e6)
}

pub fn board_scene(board: &Board, project: Option<&ProjectFile>, reporter: &mut Reporter) -> Result<BoardScene, ExportError> {
    export_board_scene(board, project, 1.0, None, reporter)
}

fn shape_json(scene: &sg::Scene, shape: usize) -> Value {
    let shape = &scene.shapes[shape];
    let appearance = shape.appearance.map(|a| &scene.appearances[a.index()]);
    let face_set = shape.face_set.map(|f| &scene.face_sets[f.index()]);
    let coords = face_set.and_then(|f| f.coords).map_or(&[][..], |c| &scene.coords[c.index()][..]);
    let normals = face_set.and_then(|f| f.normals).map_or(&[][..], |n| &scene.normals[n.index()][..]);
    let index = face_set.and_then(|f| f.coord_index).map_or(&[][..], |i| &scene.coord_indices[i][..]);
    json!({
        "material": appearance.map(|a| json!({
            "diffuse": a.diffuse,
            "specular": a.specular,
            "emissive": a.emissive,
            "ambient": a.ambient[0],
            "shininess": a.shininess,
            "transparency": a.transparency,
        })),
        "coords": coords,
        "normals": normals,
        "triangles": index,
    })
}

const LAYER_NAMES: [&str; 10] =
    ["Board", "TopCopper", "TopPaste", "TopSolderMask", "BottomCopper", "BottomPaste", "BottomSolderMask", "PlatedHoles", "TopSilk", "BottomSilk"];
const SUMMARY_MODEL_BYTES: usize = 2000;
const SUMMARY_REFERENCES: usize = 12;
const SUMMARY_WARNINGS: usize = 3;
const SUMMARY_WARNING_CHARS: usize = 200;

fn rounded(value: f64) -> f64 {
    (value * 1e4).round() / 1e4
}

fn layer_summary(layer: &Value, scene: &sg::Scene, shapes: &[sg::Link]) -> Value {
    let mut triangles = 0;
    let mut bounds: Option<([f64; 3], [f64; 3])> = None;
    let mut materials: Vec<Value> = Vec::new();
    for shape in shapes.iter().map(|link| &scene.shapes[link.index()]) {
        if let Some(appearance) = shape.appearance.map(|a| &scene.appearances[a.index()]) {
            let material = json!({
                "diffuse": appearance.diffuse.map(|c| rounded(f64::from(c))),
                "transparency": rounded(f64::from(appearance.transparency)),
            });
            if !materials.contains(&material) {
                materials.push(material);
            }
        }
        let Some(face_set) = shape.face_set.map(|f| &scene.face_sets[f.index()]) else { continue };
        triangles += face_set.coord_index.map_or(0, |i| scene.coord_indices[i].len() / 3);
        for point in face_set.coords.map_or(&[][..], |c| &scene.coords[c.index()][..]) {
            let (low, high) = bounds.get_or_insert((*point, *point));
            for axis in 0..3 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
    }
    let bbox = bounds.map(|(low, high)| [low.map(rounded), high.map(rounded)]);
    json!({ "layer": layer, "shapes": shapes.len(), "triangles": triangles, "bbox": bbox, "materials": materials })
}

fn model_files(models: &[placement::ModelInstance]) -> (Vec<Value>, usize) {
    let mut files: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for model in models {
        files.entry(&model.filename).or_default().push(&model.reference);
    }
    let total = files.len();
    let mut listed = Vec::new();
    let mut bytes = 0;
    for (filename, references) in files {
        let shown = &references[..references.len().min(SUMMARY_REFERENCES)];
        let file = json!({ "filename": filename, "count": references.len(), "references": shown });
        bytes += file.to_string().len();
        if bytes > SUMMARY_MODEL_BYTES {
            break;
        }
        listed.push(file);
    }
    let omitted = total - listed.len();
    (listed, omitted)
}

fn board_model3d(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let Some((_, board)) = engine.design().board.as_ref() else { return Err(CommandError::Text("no board is loaded".into())) };
    let wanted = args.texts("layers");
    if let Some(unknown) = wanted.iter().find(|name| !LAYER_NAMES.contains(&name.as_str())) {
        return Err(CommandError::argument("layers", format!("{unknown} is not one of {}", LAYER_NAMES.join(", "))));
    }
    let detail = args.bool("detail");
    let mut reporter = Reporter::default();
    let project = engine.project.as_ref().map(|project| &project.file);
    let board_scene = board_scene(board, project, &mut reporter).map_err(|error| CommandError::Text(error.message))?;
    let scene = &board_scene.scene;
    let layers: Vec<Value> = board_scene
        .layers
        .iter()
        .filter_map(|(layer, transform)| {
            let layer = json!(layer);
            if !wanted.is_empty() && !wanted.iter().any(|name| layer == name.as_str()) {
                return None;
            }
            let shapes = &scene.transforms[*transform].shapes;
            Some(if detail {
                json!({ "layer": layer, "shapes": shapes.iter().map(|s| shape_json(scene, s.index())).collect::<Vec<_>>() })
            } else {
                layer_summary(&layer, scene, shapes)
            })
        })
        .collect();
    let models = placement::model_instances(board, board_scene.origin_mm);
    let warnings = reporter.messages.iter().map(|(_, message)| message);
    if detail {
        let warnings: Vec<&String> = warnings.collect();
        return Ok(json!({ "units": "mm", "layers": layers, "models": models, "warnings": warnings }));
    }
    let shown: Vec<String> = warnings.take(SUMMARY_WARNINGS).map(|message| message.chars().take(SUMMARY_WARNING_CHARS).collect()).collect();
    let (files, omitted) = model_files(&models);
    Ok(json!({
        "units": "mm",
        "layers": layers,
        "models_total": models.len(),
        "model_files": files,
        "model_files_omitted": omitted,
        "warnings_total": reporter.messages.len(),
        "warnings": shown,
    }))
}

pub const BOARD_MODEL3D: QueryDef = QueryDef {
    name: "board.model3d",
    effects: &[],
    scope: ReadScope::Board,
    title: "Board 3D scene",
    description: "Summarizes the board in 3D as `pcb export vrml` builds it: per layer (board body, copper, paste, solder \
                  mask, silkscreen, plated holes) the shape and triangle counts, bounding box and materials, and the shown \
                  footprint 3D model files with their references (a bounded list; model_files_omitted counts the rest). \
                  With detail: true it returns the shapes with their material and triangles (coordinates and per-vertex \
                  normals) and `models`, each footprint model with its placement (scale, then rotation as axis and angle in \
                  radians, then translation). That form is large: name layers, and reduce it in the script before \
                  returning it. Units are mm; x right, y up, z up; the board-edge box is centred on the origin. Holes are \
                  cut. A layer with no triangles is left out.",
    args: &[
        ArgDef::new("layers", ArgKind::Texts, "Only these layers: Board, TopCopper, TopPaste, TopSolderMask, BottomCopper, BottomPaste, BottomSolderMask, PlatedHoles, TopSilk, BottomSilk. Left out, every layer."),
        ArgDef::new("detail", ArgKind::Bool, "Return the triangles and model placements instead of the summary.").default("false"),
    ],
    run: board_model3d,
};
