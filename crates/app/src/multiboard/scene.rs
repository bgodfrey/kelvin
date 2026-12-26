// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_asm_frame.cpp (MB_ASM_CANVAS): the boards of an
// assembly in space, with the shapes of Kelvin's own 3D export in the scene of the 3D viewer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kelvin_engine::multiboard::assembly::{Assembly, Collision, Instance, transform_point};
use kelvin_engine::multiboard::solids::{BoardShape, Shapes};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::{Footprint, Model3d as Placement};
use kelvin_engine::pcb::layer::F_PASTE;
use kelvin_engine::pcb::model3d::s3d_model::{S3dModel, SMaterial, SMesh};
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, RANGE_SCALE_3D};
use kelvin_engine::settings::eda_3d_viewer_settings::Eda3dViewerSettings;
use kelvin_render::model3d::camera::TrackBall;
use kelvin_render::model3d::create_scene::OpenglScene;
use kelvin_render::model3d::model_3d::{MaterialMode, Model3d};
use kelvin_render::model3d::render_3d_opengl::SceneLists;
use kelvin_render::model3d::glm;
use kelvin_render::model3d::spheres_gizmo::SpheresGizmo;
use rune::{Drag, El, Phase, Tx, WheelEvent, effect};

use crate::shell::State;
use crate::theme::{Colors, plot};
use crate::shell::viewer3d::preview::{ISOMETRIC, camera_on};
use crate::shell::viewer3d::blank_adapter;
use crate::shell::viewer3d::navigation::Navigation;

pub const MULTIBOARD_MARK: u32 = 0x6B35;
const SPAN_3D: f32 = RANGE_SCALE_3D * 1.6;
const NM: f64 = 1e6;
const FILL: f32 = 0.86;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Aim {
    Isometric,
    Top,
    Front,
    Right,
}

type Triangle = [[f64; 3]; 3];

pub(super) struct Part {
    id: String,
    shape: Arc<BoardShape>,
    red: Vec<String>,
    boxes: Vec<(String, Vec<Triangle>)>,
}

impl Part {
    fn same(&self, other: &Part) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.shape, &other.shape) && self.red == other.red && self.boxes == other.boxes
    }
}

pub struct Scene {
    pub adapter: BoardAdapter,
    pub lists: SceneLists,
    pub generation: u64,
    parts: Arc<Vec<Part>>,
    size_mm: f64,
    bounds: ([f64; 3], [f64; 3]),
    corners: Vec<[f64; 3]>,
}

pub(super) type Known = (u64, Arc<Vec<Part>>);

pub(super) struct Paint {
    pub boards: Vec<[f32; 3]>,
    pub hit: [f32; 3],
    pub background: [f32; 4],
}

impl Paint {
    pub fn of(c: &Colors, count: usize) -> Paint {
        let rgb = |color: rune::Color| {
            let [r, g, b, _] = color.premul_srgb(1.0);
            [r, g, b]
        };
        Paint { boards: (0..count).map(|index| rgb(plot::trace(index))).collect(), hit: rgb(c.error), background: c.ground.premul_srgb(1.0) }
    }
}

fn material(color: [f32; 3], transparency: f32) -> SMaterial {
    SMaterial { ambient: color.map(|channel| channel * 0.4), diffuse: color, emissive: [0.0; 3], specular: [0.12; 3], shininess: 0.1, transparency }
}

#[derive(Default)]
struct Meshes {
    model: Vec<SMesh>,
    materials: Vec<SMaterial>,
    known: BTreeMap<[u32; 4], usize>,
}

impl Meshes {
    fn add(&mut self, color: [f32; 4], triangles: &[Triangle]) {
        let key = color.map(f32::to_bits);
        let at = *self.known.entry(key).or_insert_with(|| {
            let [r, g, b, alpha] = color;
            self.materials.push(material([r, g, b], 1.0 - alpha));
            self.model.push(SMesh { positions: Vec::new(), normals: Vec::new(), colors: None, face_idx: Vec::new(), material_idx: self.materials.len() as u32 - 1 });
            self.model.len() - 1
        });
        let mesh = &mut self.model[at];
        for [a, b, c] in triangles {
            let [a, b, c] = [a, b, c].map(|corner| corner.map(|axis| axis as f32));
            let normal = glm::cross(glm::sub(b, a), glm::sub(c, a));
            let length = glm::length(normal);
            if length <= 0.0 {
                continue;
            }
            let first = mesh.positions.len() as u32;
            mesh.positions.extend([a, b, c]);
            mesh.normals.extend([normal.map(|axis| axis / length); 3]);
            mesh.face_idx.extend([first, first + 1, first + 2]);
        }
    }
}

fn board_model(shape: &BoardShape, boxes: &[(String, Vec<Triangle>)], red: &[String], tint: [f32; 3], hit: [f32; 3]) -> S3dModel {
    let mut meshes = Meshes::default();
    let solid = |[r, g, b]: [f32; 3]| [r, g, b, 1.0];
    for piece in &shape.pieces {
        let is_red = red.contains(&piece.reference);
        for (at, (start, color)) in piece.colors.iter().enumerate() {
            let end = piece.colors.get(at + 1).map_or(piece.triangles.len(), |(next, _)| *next);
            let color = if is_red { solid(hit) } else if piece.reference == "BOARD" { solid(tint) } else { *color };
            meshes.add(color, &piece.triangles[*start..end]);
        }
    }
    for (reference, triangles) in boxes {
        let [r, g, b] = if red.contains(reference) { hit } else { tint };
        meshes.add([r, g, b, 0.35], triangles);
    }
    S3dModel { materials: meshes.materials, meshes: meshes.model }
}

fn corners(shape: &BoardShape) -> [[f64; 3]; 8] {
    let geometry = &shape.geometry;
    let tallest = |bottom: bool| geometry.components.iter().filter(|part| part.is_bottom == bottom).map(|part| part.height_mm).fold(0.0, f64::max);
    let (low, high) = ([geometry.min_mm[0], -geometry.max_mm[1], -tallest(true)], [geometry.max_mm[0], -geometry.min_mm[1], geometry.thickness_mm + tallest(false)]);
    std::array::from_fn(|corner| [0, 1, 2].map(|axis| if corner >> axis & 1 == 1 { high[axis] } else { low[axis] }))
}

fn placement(instance: &Instance) -> Footprint {
    let rotation = instance.transform.rotation_deg.map(|angle| -angle);
    let model = Placement { filename: instance.id.clone(), offset: instance.transform.translation_mm, scale: [1.0; 3], rotation, opacity: 1.0, show: true };
    Footprint { models: vec![model], ..Footprint::default() }
}

impl Scene {
    pub(super) fn build(assembly: &Assembly, shapes: &Shapes, hits: &[Collision], cfg: Eda3dViewerSettings, paint: &Paint, last: Option<Known>) -> Result<Option<Scene>, String> {
        let marked: BTreeSet<(String, String)> = hits.iter().flat_map(|hit| [hit.first.clone(), hit.second.clone()]).collect();
        let mut parts = Vec::new();
        for instance in &assembly.instances {
            let Some(Ok(shape)) = shapes.get(&assembly.resolve_path(&instance.pcb_path)) else { continue };
            let red = marked.iter().filter(|(board, _)| *board == instance.id).map(|(_, part)| part.clone()).collect();
            parts.push(Part { id: instance.id.clone(), shape: shape.clone(), red, boxes: shape.boxes(assembly, &instance.id) });
        }
        if last.as_ref().is_some_and(|(_, last)| last.len() == parts.len() && last.iter().zip(&parts).all(|(last, part)| last.same(part))) {
            return Ok(None);
        }
        let mut scene = OpenglScene::default();
        for part in &parts {
            let tint = assembly.instances.iter().position(|instance| instance.id == part.id).map_or(paint.hit, |index| paint.boards[index]);
            let model = board_model(&part.shape, &part.boxes, &part.red, tint, paint.hit);
            scene.models.insert(part.id.clone(), Model3d::new(&model, MaterialMode::Normal));
        }
        let bounds = extent(&world_corners(assembly, &parts));
        let size_mm = (0..3).map(|axis| bounds.1[axis] - bounds.0[axis]).fold(20.0, f64::max);
        let mut adapter = blank_adapter(cfg)?;
        adapter.biu_to_3d_units = f64::from(SPAN_3D) / (size_mm * NM);
        adapter.layer_zcoord_top.insert(F_PASTE, 0.0);
        (adapter.bg_color_top, adapter.bg_color_bot) = (paint.background, paint.background);
        let mut made = Scene { adapter, lists: SceneLists::new(&scene), generation: last.map_or(1, |(generation, _)| generation + 1), parts: Arc::new(parts), size_mm, bounds, corners: Vec::new() };
        made.place(assembly);
        Ok(Some(made))
    }

    pub(super) fn known(&self) -> Known {
        (self.generation, self.parts.clone())
    }

    pub(super) fn place(&mut self, assembly: &Assembly) {
        let known = |instance: &&Instance| self.parts.iter().any(|part| part.id == instance.id);
        let footprints = assembly.instances.iter().filter(known).map(|instance| placement(instance).into()).collect();
        self.adapter.board = Arc::new(Board { footprints, ..Board::default() });
        self.corners = world_corners(assembly, &self.parts);
        self.bounds = extent(&self.corners);
    }

    fn in_3d(&self, point: [f64; 3]) -> [f32; 3] {
        point.map(|axis| (axis * f64::from(SPAN_3D) / self.size_mm) as f32)
    }

    fn aim(&self, window: [i32; 2], aim: Aim) -> TrackBall {
        let (low, high) = self.bounds;
        let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
        let radius = (0..3).map(|axis| (high[axis] - low[axis]).powi(2)).sum::<f64>().sqrt() / 2.0;
        let quarter = (-90.0f32).to_radians();
        let turns = match aim {
            Aim::Isometric => ISOMETRIC,
            Aim::Top => [0.0, 0.0],
            Aim::Front => [quarter, 0.0],
            Aim::Right => [quarter, quarter],
        };
        let mut camera = camera_on(window, self.in_3d(middle), self.in_3d([radius, 0.0, 0.0])[0], turns);
        for _ in 0..3 {
            let matrix = glm::mul(&camera.projection_matrix, &camera.view_matrix);
            let reach = |corner: &[f64; 3]| {
                let [x, y, z] = self.in_3d(*corner);
                let [clip_x, clip_y, _, w] = glm::mul_vec4(&matrix, [x, y, z, 1.0]);
                if w > 0.0 { (clip_x / w).abs().max((clip_y / w).abs()) } else { 2.0 }
            };
            let furthest = self.corners.iter().map(reach).fold(0.0, f32::max);
            if furthest > 0.0 {
                camera.zoom(FILL / furthest);
            }
        }
        camera
    }

    fn above(&self, instance: &Instance) -> Option<[f64; 3]> {
        let geometry = &self.parts.iter().find(|part| part.id == instance.id)?.shape.geometry;
        let middle = [0, 1].map(|axis| (geometry.min_mm[axis] + geometry.max_mm[axis]) / 2.0);
        Some(transform_point([middle[0], -middle[1], geometry.thickness_mm], &instance.transform))
    }
}

fn world_corners(assembly: &Assembly, parts: &[Part]) -> Vec<[f64; 3]> {
    let placed = assembly.instances.iter().filter_map(|instance| Some((instance, parts.iter().find(|part| part.id == instance.id)?)));
    placed.flat_map(|(instance, part)| corners(&part.shape).map(|corner| transform_point(corner, &instance.transform))).collect()
}

fn extent(corners: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let all = corners.iter().map(|point| (*point, *point)).reduce(|(low, high), (point, _)| ([0, 1, 2].map(|axis| low[axis].min(point[axis])), [0, 1, 2].map(|axis| high[axis].max(point[axis]))));
    all.unwrap_or(([0.0; 3], [100.0; 3]))
}

pub struct Stage {
    pub scene: Option<Scene>,
    pub camera: TrackBall,
    pub gizmo: SpheresGizmo,
    pub moving: bool,
    scale: f32,
    aim: Option<Aim>,
    navigation: Navigation,
    labels_moved: bool,
}

impl Default for Stage {
    fn default() -> Stage {
        Stage { scene: None, camera: TrackBall::new(2.0 * RANGE_SCALE_3D), gizmo: SpheresGizmo::default(), moving: false, scale: 1.0, aim: Some(Aim::Isometric), navigation: Navigation::default(), labels_moved: false }
    }
}

impl Stage {
    pub fn prepare(&mut self, size: [i32; 2], scale: f32) -> bool {
        let labels_move = self.aim.is_some() || self.camera.window_size != size;
        self.labels_moved |= labels_move;
        self.scale = scale;
        self.camera.set_cur_window_size(size);
        if let (Some(scene), Some(aim)) = (&self.scene, self.aim.take()) {
            self.camera = scene.aim(size, aim);
        }
        self.gizmo.set_viewport(0, 0, size[0], size[1]);
        labels_move
    }

    pub(super) fn labels_moved(&mut self) -> bool {
        std::mem::take(&mut self.labels_moved)
    }

    pub(super) fn look(&mut self, aim: Aim) {
        self.navigation.stop();
        self.aim = Some(aim);
    }

    fn drag(&mut self, drag: &Drag) {
        let native = [drag.x, drag.y].map(|at| (at * self.scale).round() as i32);
        match drag.phase {
            Phase::Down => self.navigation.stop(),
            Phase::Move => self.camera.drag(native),
            Phase::Up => {}
        }
        self.moving = matches!(drag.phase, Phase::Move);
        self.camera.set_cur_mouse_position(native);
    }

    pub(super) fn labels(&self, assembly: &Assembly) -> Vec<(String, [f32; 2])> {
        let Some(scene) = &self.scene else { return Vec::new() };
        let (matrix, size) = (glm::mul(&self.camera.projection_matrix, &self.camera.view_matrix), self.camera.window_size.map(|side| side as f32 / self.scale));
        let on_screen = |point: [f64; 3]| {
            let [x, y, z] = scene.in_3d(point);
            let [clip_x, clip_y, _, w] = glm::mul_vec4(&matrix, [x, y, z, 1.0]);
            (w > 0.0 && size[0] > 0.0).then(|| [(clip_x / w + 1.0) * 0.5 * size[0], (1.0 - clip_y / w) * 0.5 * size[1]])
        };
        assembly.instances.iter().filter_map(|instance| Some((instance.id.clone(), on_screen(scene.above(instance)?)?))).collect()
    }
}

pub(super) fn slot() -> El {
    effect(MULTIBOARD_MARK)
        .key("mb-3d")
        .w_full()
        .h_full()
        .label("3D assembly")
        .help("Drag to turn. Scroll to zoom.")
        .on_drag(|s: &mut State, drag: &mut Drag, _: &mut Tx| {
            if let Some(stage) = s.multi_board_stage() {
                stage.drag(drag);
            }
        })
        .on_wheel(|s: &mut State, event: WheelEvent, _: &mut Tx| {
            s.multi_board_stage().is_some_and(|stage| stage.scene.is_some() && stage.navigation.wheel(&mut stage.camera, stage.scale, &event))
        })
}

impl State {
    pub(crate) fn multi_board_stage(&mut self) -> Option<&mut Stage> {
        self.multiboard.as_mut().map(|open| &mut open.assembly.stage)
    }

    pub(crate) fn multi_board_stage_stopped(&mut self, message: &str) {
        if let Some(open) = self.multiboard.as_mut() {
            open.assembly.stage.scene = None;
            open.say(format!("The 3D view stopped: {message}"), true);
        }
    }
}
