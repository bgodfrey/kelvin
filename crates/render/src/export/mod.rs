pub(crate) mod board3d;
mod board_mesh;
mod case_photo;
mod components;
mod gltf;
mod materials;
mod mesh;
mod pcb3d;
mod picture;
mod quat;
mod raster;
mod sanitize;
#[cfg(test)]
mod tests;
mod textures;

use kelvin_engine::kicad11::{Output, refusal};
use std::path::Path;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::export::Reporter;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::project::Project;
use serde_json::json;

pub use case_photo::{add_case, case_photos, finish_case, CasePiece, CaseShot};
pub use pcb3d::{pcb3d, Pcb3dSummary};
pub use picture::{studio_picture, studio_photo, Composition, Photo, Shot};

use gltf::{Document, Node};
use materials::Materials;

#[derive(Clone, Debug)]
pub struct Options {
    pub components: bool,
    pub synthesize: bool,
    pub paste: Option<bool>,
    pub include_dnp: bool,
    pub pixels_per_mm: f64,
    pub longest_texture: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options { components: true, synthesize: true, paste: None, include_dnp: false, pixels_per_mm: 32.0, longest_texture: 4096 }
    }
}

impl Options {
    pub fn shows_paste(&self) -> bool {
        self.paste.unwrap_or(!self.components)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub bytes: usize,
    pub triangles: usize,
    pub nodes: usize,
    pub meshes: usize,
    pub materials: usize,
    pub parts: usize,
    pub models: usize,
    pub synthesized: usize,
    pub replaced: usize,
    pub missing: Vec<String>,
    pub texture: [usize; 2],
    pub size_mm: [f64; 3],
}

#[derive(Debug)]
pub enum ExportError {
    Board(String),
    Files(String),
    NoOutline,
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::Board(message) => write!(f, "the 3D layers could not be built: {message}"),
            ExportError::Files(message) => write!(f, "{message}"),
            ExportError::NoOutline => write!(f, "the board has no closed outline on Edge.Cuts"),
        }
    }
}

impl std::error::Error for ExportError {}

pub struct Input<'a> {
    pub board: &'a Board,
    pub project: Option<&'a Project>,
    pub file: &'a Path,
    pub name: &'a str,
}

pub fn model_cache(input: &Input) -> ModelCache {
    ModelCache::new(input.project, input.file.parent().unwrap_or(Path::new("."))).substituting_missing_wrl().with_installed_libraries()
}

fn refuse_unread(input: &Input) -> Result<(), ExportError> {
    refusal(&input.board.unread(), Output::Model3d).map_or(Ok(()), |message| Err(ExportError::Files(message)))
}

pub fn glb(input: &Input, options: &Options, reporter: &mut Reporter) -> Result<(Vec<u8>, Summary), ExportError> {
    refuse_unread(input)?;
    let adapter = board3d::adapter(&sanitize::without_placeholder_drills(input.board), input.project, options.include_dnp, reporter)?;
    let shape = board3d::shape(&adapter, reporter)?;
    let mut summary = Summary {
        size_mm: [(shape.max[0] - shape.min[0]) / 1e6, (shape.max[1] - shape.min[1]) / 1e6, f64::from(shape.front.z - shape.back.z)],
        ..Summary::default()
    };
    let mut materials = Materials::default();
    let mut document = Document::default();
    let mut children = board_mesh::add(&shape, options, &mut materials, &mut document, &mut summary);
    if options.components {
        let mut cache = model_cache(input);
        let parts = components::add(&adapter, &shape, &mut cache, options, &mut materials, &mut document, &mut summary);
        if !parts.is_empty() {
            let mut group = Node::named("Components");
            group.children = parts;
            children.push(document.node(group));
        }
    }
    let mut root = Node::named(input.name);
    root.children = children;
    root.extras.insert("board_thickness_mm".into(), json!((f64::from(shape.front.z - shape.back.z) * 1000.0).round() / 1000.0));
    document.root = document.node(root);
    document.materials = materials.list;
    summary.nodes = document.nodes.len();
    summary.meshes = document.meshes.len();
    summary.materials = document.materials.len();
    summary.triangles = document.nodes.iter().filter_map(|node| node.mesh).map(|mesh| document.meshes[mesh].triangles()).sum();
    let bytes = gltf::write_glb(&document);
    summary.bytes = bytes.len();
    Ok((bytes, summary))
}
