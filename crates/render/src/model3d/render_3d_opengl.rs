// Port of KiCad 10.0.8 3d-viewer/3d_rendering/opengl/render_3d_opengl.cpp (setupMaterials, setLayerMaterial,
// init_lights, renderBoardBody, renderSolderMaskLayer, the 3D model passes and Redraw without the grid and the
// navigator), the draws of layer_triangles.cpp, MODEL_3D::Draw of 3d_model.cpp and 3d-viewer/common_ogl/ogl_utils.cpp
// (OglSetMaterial, OglSetDiffuseMaterial, OglDrawBackground) as draw commands for wgpu.

use super::extruded::extruded_key;
use std::collections::HashMap;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::*;
use kelvin_engine::pcb::model3d::resolver::model_key;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{Bbox3d, BoardAdapter, Sfvec4f};
use kelvin_engine::settings::layer_id::map_pcb_layer_to_3d_layer;
use kelvin_engine::settings::layer_ids::{LAYER_3D_BOARD, LAYER_3D_SOLDERMASK_BOTTOM, LAYER_3D_SOLDERMASK_TOP, LAYER_3D_USER_1, LAYER_3D_USER_45};

use super::camera::TrackBall;
use super::create_scene::OpenglScene;
use super::glm::{self, Mat4};
use super::grid::{grid_size_mm, LineSegment};
use super::layer_triangles::{RenderList, Vertex};
use super::model_3d::{bbox_center, bbox_inside, make_bbox, MaterialMode, ModelMaterial, ModelVertex};
use super::spheres_gizmo::{last_sphere_normal, SpheresGizmo, RING_VERTICES};

const UNITS3D_TO_UNITSPCB: f64 = 1e6;

#[derive(Debug, Clone, Copy, Default)]
struct Material {
    ambient: [f32; 3],
    diffuse: [f32; 3],
    specular: [f32; 3],
    emissive: [f32; 3],
    shininess: f32,
    transparency: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Materials {
    paste: Material,
    silk_s_bot: Material,
    silk_s_top: Material,
    solder_mask: Material,
    epoxy_board: Material,
    copper: Material,
    non_plated_copper: Material,
    plastic: Material,
}

fn rgb(color: Sfvec4f) -> [f32; 3] {
    [color[0], color[1], color[2]]
}

fn map(v: [f32; 3], f: impl Fn(f32) -> f32) -> [f32; 3] {
    [f(v[0]), f(v[1]), f(v[2])]
}

fn mapf(x: f32, in_min: f32, in_max: f32, out_min: f32, out_max: f32) -> f32 {
    let x = x.clamp(in_min, in_max);
    (x - in_min) * (out_max - out_min) / (in_max - in_min) + out_min
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct DrawUniform {
    model: Mat4,
    normal: [[f32; 4]; 3],
    ambient: [f32; 4],
    diffuse: [f32; 4],
    specular: [f32; 4],
    emissive: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct FrameUniform {
    pub view: Mat4,
    pub projection: Mat4,
    pub light0: [f32; 4],
    pub light1: [f32; 4],
    pub light2: [f32; 4],
    pub background_top: [f32; 4],
    pub background_bottom: [f32; 4],
    pub viewport: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Plain,
    Mark,
    CulledBot,
    CulledTop,
    CulledSubtractMiddle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Offset {
    None,
    PlatedCopper,
    NonCopper,
    Board,
    Mask,
}

impl Offset {
    pub fn factor_units(self) -> (f32, i32) {
        match self {
            Offset::None => (0.0, 0),
            Offset::PlatedCopper => (-0.1, -2),
            Offset::NonCopper => (0.0, -4),
            Offset::Board => (0.0, 2),
            Offset::Mask => (0.0, -2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PipelineKey {
    pub step: Step,
    pub offset: Offset,
    pub blend: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Background,
    ClearStencil,
    Draw { key: PipelineKey, uniform: u32, vertices: Range<u32>, stencil_reference: u32 },
    DrawModel { transparent: bool, uniform: u32, indices: Range<u32> },
    DrawLines { depth_write: bool, uniform: u32, lines: Range<u32> },
    Navigator { viewport: [u32; 4] },
    NavigatorSphere { uniform: u32 },
    NavigatorRing { uniform: u32, vertices: Range<u32> },
    NavigatorLines { depth_test: bool, uniform: u32, lines: Range<u32> },
}

pub struct NavigatorFrame {
    pub uniform: FrameUniform,
    pub rings: Vec<Vertex>,
    pub lines: Vec<LineSegment>,
}

#[derive(Debug, Clone, Default)]
pub struct ListRanges {
    top_segment_ends: Range<u32>,
    top_triangles: Range<u32>,
    middle: Range<u32>,
    bot_triangles: Range<u32>,
    bot_segment_ends: Range<u32>,
    z_bot: f32,
    z_top: f32,
}

#[derive(Debug, Clone)]
struct ModelList {
    materials: Vec<ModelMaterial>,
    model_bbox: Bbox3d,
    have_opaque_meshes: bool,
    have_transparent_meshes: bool,
    material_mode: MaterialMode,
    first_index: u32,
    mesh_bbox_lines: Range<u32>,
    bbox_lines: Range<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct SceneLists {
    pub vertices: Vec<Vertex>,
    pub model_vertices: Vec<ModelVertex>,
    pub model_indices: Vec<u32>,
    models: HashMap<String, ModelList>,
    pub line_segments: Vec<LineSegment>,
    grid_lines: Vec<Range<u32>>,
    lists: Vec<ListRanges>,
    board: Option<usize>,
    anti_board: Option<usize>,
    board_with_holes: Option<usize>,
    post_machine_plugs: Option<usize>,
    outer_through_holes: Option<usize>,
    outer_through_hole_rings: Option<usize>,
    outer_layer_holes: HashMap<PcbLayerId, usize>,
    layers: Vec<(PcbLayerId, usize)>,
    plated_pads_front: Option<usize>,
    plated_pads_back: Option<usize>,
    offboard_pads_front: Option<usize>,
    offboard_pads_back: Option<usize>,
    microvia_holes: Option<usize>,
    pad_holes: Option<usize>,
    via_front_cover: Option<usize>,
    via_back_cover: Option<usize>,
}

impl SceneLists {
    pub fn has_models(&self) -> bool {
        !self.models.is_empty()
    }

    pub fn new(scene: &OpenglScene) -> SceneLists {
        let mut lists = SceneLists::default();
        lists.board = lists.push_option(&scene.board);
        lists.anti_board = lists.push_option(&scene.anti_board);
        lists.board_with_holes = lists.push_option(&scene.board_with_holes);
        lists.post_machine_plugs = lists.push_option(&scene.post_machine_plugs);
        lists.outer_through_holes = lists.push_option(&scene.outer_through_holes);
        lists.outer_through_hole_rings = lists.push_option(&scene.outer_through_hole_rings);
        for (layer, list) in &scene.outer_layer_holes {
            if let Some(index) = lists.push_option(list) {
                lists.outer_layer_holes.insert(*layer, index);
            }
        }
        for (layer, list) in &scene.layers {
            let index = lists.push(list);
            lists.layers.push((*layer, index));
        }
        lists.plated_pads_front = lists.push_option(&scene.plated_pads_front);
        lists.plated_pads_back = lists.push_option(&scene.plated_pads_back);
        lists.offboard_pads_front = lists.push_option(&scene.offboard_pads_front);
        lists.offboard_pads_back = lists.push_option(&scene.offboard_pads_back);
        lists.microvia_holes = lists.push_option(&scene.microvia_holes);
        lists.pad_holes = lists.push_option(&scene.pad_holes);
        lists.via_front_cover = lists.push_option(&scene.via_front_cover);
        lists.via_back_cover = lists.push_option(&scene.via_back_cover);
        for grid in &scene.grids {
            let lines = lists.append_lines(grid);
            lists.grid_lines.push(lines);
        }
        for (name, model) in &scene.models {
            let mesh_bbox_lines = lists.append_lines(&model.mesh_bbox_lines);
            let bbox_lines = lists.append_lines(&make_bbox(&model.model_bbox, [0.0, 1.0, 0.0, 1.0]));
            let base = lists.model_vertices.len() as u32;
            let first_index = lists.model_indices.len() as u32;
            lists.model_vertices.extend_from_slice(&model.vertices);
            lists.model_indices.extend(model.indices.iter().map(|index| index + base));
            let list = ModelList {
                materials: model.materials.clone(),
                model_bbox: model.model_bbox,
                have_opaque_meshes: model.have_opaque_meshes,
                have_transparent_meshes: model.have_transparent_meshes,
                material_mode: model.material_mode,
                first_index,
                mesh_bbox_lines,
                bbox_lines,
            };
            lists.models.insert(name.clone(), list);
        }
        lists
    }

    fn append_lines(&mut self, lines: &[LineSegment]) -> Range<u32> {
        let start = self.line_segments.len() as u32;
        self.line_segments.extend_from_slice(lines);
        start..self.line_segments.len() as u32
    }

    fn append(&mut self, vertices: &[Vertex]) -> Range<u32> {
        let start = self.vertices.len() as u32;
        self.vertices.extend_from_slice(vertices);
        start..self.vertices.len() as u32
    }

    fn push(&mut self, list: &RenderList) -> usize {
        let ranges = ListRanges {
            top_segment_ends: self.append(&list.top_segment_ends),
            top_triangles: self.append(&list.top_triangles),
            middle: self.append(&list.middle_contours_quads),
            bot_triangles: self.append(&list.bot_triangles),
            bot_segment_ends: self.append(&list.bot_segment_ends),
            z_bot: list.z_bot,
            z_top: list.z_top,
        };
        self.lists.push(ranges);
        self.lists.len() - 1
    }

    fn push_option(&mut self, list: &Option<RenderList>) -> Option<usize> {
        list.as_ref().map(|list| self.push(list))
    }

    fn layer(&self, layer: PcbLayerId) -> Option<usize> {
        self.layers.iter().find(|(id, _)| *id == layer).map(|(_, index)| *index)
    }
}

#[derive(Debug, Clone, Default)]
pub struct GlState {
    transforms: HashMap<usize, (f32, f32)>,
}

pub struct Frame {
    pub uniform: FrameUniform,
    pub draws: Vec<DrawUniform>,
    pub commands: Vec<Command>,
    pub navigator: Option<NavigatorFrame>,
}

struct Recorder<'a> {
    lists: &'a SceneLists,
    state: &'a mut GlState,
    materials: Materials,
    material: DrawUniform,
    offset: Offset,
    draws: Vec<DrawUniform>,
    commands: Vec<Command>,
}

#[derive(Clone, Copy)]
enum Part {
    TopSegmentEnds,
    TopTriangles,
    Middle,
    BotTriangles,
    BotSegmentEnds,
}

impl Recorder<'_> {
    fn set_material(&mut self, material: Material) {
        let one = |v: [f32; 3]| [v[0], v[1], v[2], 1.0];
        self.material.ambient = one(material.ambient);
        self.material.diffuse = [material.diffuse[0], material.diffuse[1], material.diffuse[2], 1.0 - material.transparency];
        self.material.specular = one(material.specular);
        self.material.emissive = one(material.emissive);
        self.material.params[0] = 128.0 * material.shininess.min(1.0);
    }

    fn apply_scale_position(&mut self, list: usize, z_position: f32, z_scale: f32) {
        let z_scale = if z_scale > f32::EPSILON { z_scale } else { f32::EPSILON + 1.0 };
        self.state.transforms.insert(list, (z_position, z_scale));
    }

    fn apply_scale_position_of(&mut self, list: usize, other: usize) {
        let other = &self.lists.lists[other];
        let (z_bot, z_top) = (other.z_bot, other.z_top);
        self.apply_scale_position(list, z_bot, z_top - z_bot);
    }

    fn part(&mut self, list: usize, part: Part, step: Step, stencil_reference: u32, two_side: bool) {
        let ranges = &self.lists.lists[list];
        let (vertices, textured) = match part {
            Part::TopSegmentEnds => (ranges.top_segment_ends.clone(), true),
            Part::TopTriangles => (ranges.top_triangles.clone(), false),
            Part::Middle => (ranges.middle.clone(), false),
            Part::BotTriangles => (ranges.bot_triangles.clone(), false),
            Part::BotSegmentEnds => (ranges.bot_segment_ends.clone(), true),
        };
        if vertices.is_empty() {
            return;
        }
        let mut uniform = self.material;
        let (z_position, z_scale) = self.state.transforms.get(&list).copied().unwrap_or((0.0, 1.0));
        uniform.model = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, z_scale, 0.0], [0.0, 0.0, z_position, 1.0]];
        uniform.normal = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0 / z_scale, 0.0]];
        uniform.params[1] = if textured { 1.0 } else { 0.0 };
        uniform.params[2] = if two_side { 1.0 } else { 0.0 };
        self.draws.push(uniform);
        let key = PipelineKey { step, offset: self.offset, blend: !textured };
        self.commands.push(Command::Draw { key, uniform: self.draws.len() as u32 - 1, vertices, stencil_reference });
    }

    fn draw_top(&mut self, list: usize, step: Step, stencil_reference: u32) {
        self.part(list, Part::TopTriangles, step, stencil_reference, false);
        self.part(list, Part::TopSegmentEnds, step, stencil_reference, false);
    }

    fn draw_bot(&mut self, list: usize, step: Step, stencil_reference: u32) {
        self.part(list, Part::BotTriangles, step, stencil_reference, false);
        self.part(list, Part::BotSegmentEnds, step, stencil_reference, false);
    }

    fn draw_lines(&mut self, lines: Range<u32>, model: Mat4, width: f32, depth_write: bool) {
        if lines.is_empty() {
            return;
        }
        let uniform = self.push_draw(DrawUniform { model, params: [0.0, 0.0, width, 0.0], ..DrawUniform::default() });
        self.commands.push(Command::DrawLines { depth_write, uniform, lines });
    }

    fn push_draw(&mut self, draw: DrawUniform) -> u32 {
        self.draws.push(draw);
        self.draws.len() as u32 - 1
    }

    fn draw_all(&mut self, list: usize) {
        for part in [Part::Middle, Part::TopTriangles, Part::BotTriangles, Part::TopSegmentEnds, Part::BotSegmentEnds] {
            self.part(list, part, Step::Plain, 0, false);
        }
    }

    fn draw_culled(&mut self, list: usize, draw_middle: bool, subtracts: [Option<usize>; 4]) {
        self.commands.push(Command::ClearStencil);
        for subtract in subtracts.into_iter().flatten() {
            self.draw_bot(subtract, Step::Mark, 1);
        }
        self.draw_bot(list, Step::CulledBot, 0);
        for subtract in subtracts.into_iter().flatten() {
            self.draw_top(subtract, Step::Mark, 2);
        }
        self.draw_top(list, Step::CulledTop, 2);
        if draw_middle {
            self.part(list, Part::Middle, Step::CulledTop, 2, false);
            if let Some(subtract) = subtracts[0] {
                self.part(subtract, Part::Middle, Step::CulledSubtractMiddle, 3, true);
            }
        }
    }
}

struct ModelToRender<'a> {
    model_world_mat: Mat4,
    model: &'a ModelList,
    opacity: f32,
    is_transparent: bool,
    is_selected: bool,
}

pub(super) fn radians(degrees: f32) -> f32 {
    degrees * 0.017_453_292_f32
}

fn get_3d_models_from_footprint<'a>(dst: &mut Vec<ModelToRender<'a>>, lists: &'a SceneLists, adapter: &BoardAdapter, footprint: &Footprint, render_transparent_only: bool, is_selected: bool) {
    let zpos = adapter.footprint_z_pos(footprint.is_flipped());
    let biu = adapter.biu_to_3d_units;
    let mut fp_matrix = glm::translation([(f64::from(footprint.pos.x) * biu) as f32, (f64::from(-footprint.pos.y) * biu) as f32, zpos]);
    if !footprint.orient.is_zero() {
        fp_matrix = glm::rotate(&fp_matrix, footprint.orient.as_radians() as f32, [0.0, 0.0, 1.0]);
    }
    if footprint.is_flipped() {
        fp_matrix = glm::rotate(&fp_matrix, std::f32::consts::PI, [0.0, 1.0, 0.0]);
        fp_matrix = glm::rotate(&fp_matrix, std::f32::consts::PI, [0.0, 0.0, 1.0]);
    }
    let modelunit_to_3d_units_factor = (biu * UNITS3D_TO_UNITSPCB) as f32;
    fp_matrix = glm::scale_matrix(&fp_matrix, [modelunit_to_3d_units_factor; 3]);
    for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
        let Some(list) = lists.models.get(model_key(&adapter.board, footprint, &model.filename)) else { continue };
        let opaque = model.opacity >= 1.0;
        if !((!render_transparent_only && list.have_opaque_meshes && opaque) || (render_transparent_only && (list.have_transparent_meshes || !opaque))) {
            continue;
        }
        let [offset, rotation, scale] = [model.offset, model.rotation, model.scale].map(|v| v.map(|x| x as f32));
        let mut mtx = glm::translation(offset);
        mtx = glm::rotate(&mtx, radians(-rotation[2]), [0.0, 0.0, 1.0]);
        mtx = glm::rotate(&mtx, radians(-rotation[1]), [0.0, 1.0, 0.0]);
        mtx = glm::rotate(&mtx, radians(-rotation[0]), [1.0, 0.0, 0.0]);
        mtx = glm::scale_matrix(&mtx, scale);
        let opacity = if render_transparent_only { model.opacity as f32 } else { 1.0 };
        dst.push(ModelToRender { model_world_mat: glm::mul(&fp_matrix, &mtx), model: list, opacity, is_transparent: render_transparent_only, is_selected });
    }
    if footprint.extruded.is_some()
        && let Some(list) = lists.models.get(&extruded_key(footprint))
        && (if render_transparent_only { list.have_transparent_meshes } else { list.have_opaque_meshes })
    {
        dst.push(ModelToRender { model_world_mat: glm::translation([0.0; 3]), model: list, opacity: 1.0, is_transparent: render_transparent_only, is_selected });
    }
}

fn get_3d_models<'a>(lists: &'a SceneLists, adapter: &BoardAdapter, render_transparent_only: bool, highlighted: &[usize]) -> Vec<ModelToRender<'a>> {
    let mut list = Vec::new();
    for (index, footprint) in adapter.board.footprints.iter().enumerate() {
        if (!footprint.models.is_empty() || footprint.extruded.is_some()) && adapter.is_footprint_shown(footprint) {
            get_3d_models_from_footprint(&mut list, lists, adapter, footprint, render_transparent_only, adapter.is_board_view && highlighted.contains(&index));
        }
    }
    list
}

fn world_center(world: &Mat4, bbox: &Bbox3d) -> [f32; 3] {
    let center = bbox_center(bbox);
    let p = glm::mul_vec4(world, [center[0], center[1], center[2], 1.0]);
    [p[0], p[1], p[2]]
}

impl Recorder<'_> {
    fn render_model(&mut self, mtr: &ModelToRender, camera_world_pos: Option<[f32; 3]>, show_bbox: bool, selection_color: [f32; 3]) {
        if mtr.opacity <= f32::EPSILON {
            return;
        }
        let model = mtr.model;
        let shown = |mat: &ModelMaterial| {
            mat.render_idx_count > 0
                && !(mat.is_transparent() != mtr.is_transparent && mtr.opacity >= 1.0 && model.material_mode != MaterialMode::DiffuseOnly)
        };
        let mut materials: Vec<(usize, &ModelMaterial, f32)> =
            model.materials.iter().enumerate().filter(|(_, mat)| shown(mat)).map(|(i, mat)| (i, mat, 0.0)).collect();
        if let Some(camera) = camera_world_pos {
            for (_, mat, distance) in &mut materials {
                *distance = glm::length(glm::sub(camera, world_center(&mtr.model_world_mat, &mat.bbox)));
            }
            kelvin_engine::geom::stl_sort::stable_sort_by_less(&mut materials, |a, b| {
                let (a_inside_b, b_inside_a) = (bbox_inside(&a.1.bbox, &b.1.bbox), bbox_inside(&b.1.bbox, &a.1.bbox));
                if a_inside_b != b_inside_a {
                    return b_inside_a;
                }
                if a.2 != b.2 {
                    return a.2 > b.2;
                }
                a.0 > b.0
            });
        }
        let normal = glm::inverse_transpose3(&mtr.model_world_mat);
        for (_, mat, _) in materials {
            let material = &mat.material;
            let (specular, emissive, shininess) = match model.material_mode {
                MaterialMode::Normal => (material.specular, material.emissive, 128.0 * material.shininess.min(1.0)),
                MaterialMode::DiffuseOnly | MaterialMode::CadMode => ([0.0; 3], [0.0; 3], 0.0),
            };
            let one = |v: [f32; 3]| [v[0], v[1], v[2], 1.0];
            let (diffuse, selected) = if mtr.is_selected {
                let [r, g, b] = selection_color;
                ([r, g, b, (1.0 - material.transparency) * mtr.opacity], 2.0)
            } else {
                (one(material.diffuse), 0.0)
            };
            self.draws.push(DrawUniform {
                model: mtr.model_world_mat,
                normal,
                ambient: one(material.ambient),
                diffuse,
                specular: one(specular),
                emissive: one(emissive),
                params: [shininess, selected, 0.0, mtr.opacity],
            });
            let start = model.first_index + mat.render_idx_buffer_offset;
            let indices = start..start + mat.render_idx_count;
            self.commands.push(Command::DrawModel { transparent: mtr.is_transparent, uniform: self.draws.len() as u32 - 1, indices });
        }
        if show_bbox {
            self.draw_lines(model.mesh_bbox_lines.clone(), mtr.model_world_mat, 1.0, !mtr.is_transparent);
            self.draw_lines(model.bbox_lines.clone(), mtr.model_world_mat, 4.0, !mtr.is_transparent);
        }
    }
}

fn selection_color(adapter: &BoardAdapter) -> [f32; 3] {
    let color = &adapter.cfg.render_opengl_selection_color;
    [color.r as f32, color.g as f32, color.b as f32]
}

fn render_opaque_models(recorder: &mut Recorder, adapter: &BoardAdapter, highlighted: &[usize]) {
    let selection = selection_color(adapter);
    for mtr in get_3d_models(recorder.lists, adapter, false, highlighted) {
        recorder.render_model(&mtr, None, adapter.cfg.render_opengl_show_model_bbox, selection);
    }
}

fn render_transparent_models(recorder: &mut Recorder, adapter: &BoardAdapter, camera_pos: [f32; 3], highlighted: &[usize]) {
    let selection = selection_color(adapter);
    let models = get_3d_models(recorder.lists, adapter, true, highlighted);
    let mut sorted: Vec<(usize, &ModelToRender, f32)> = models
        .iter()
        .enumerate()
        .map(|(i, mtr)| (i, mtr, glm::length(glm::sub(camera_pos, world_center(&mtr.model_world_mat, &mtr.model.model_bbox)))))
        .collect();
    kelvin_engine::geom::stl_sort::stable_sort_by_less(&mut sorted, |a, b| if a.2 != b.2 { a.2 > b.2 } else { a.0 > b.0 });
    for (_, mtr, _) in sorted {
        recorder.render_model(mtr, Some(camera_pos), adapter.cfg.render_opengl_show_model_bbox, selection);
    }
}

fn setup_materials(adapter: &BoardAdapter) -> Materials {
    let mut m = Materials::default();
    let copper = rgb(adapter.copper_color);
    m.copper.ambient = map(copper, |c| c * 0.1);
    m.copper.specular = map(copper, |c| c * 0.75 + 0.25);
    let shininess_factor = 0.40 - mapf((copper[0] - copper[1]).abs(), 0.15, 1.00, 0.00, 0.30);
    m.copper.shininess = shininess_factor * 128.0;
    m.non_plated_copper.ambient = [0.191, 0.073, 0.022];
    m.non_plated_copper.diffuse = [184.0 / 255.0, 115.0 / 255.0, 50.0 / 255.0];
    m.non_plated_copper.specular = [0.256, 0.137, 0.086];
    m.non_plated_copper.shininess = 0.1 * 128.0;
    let paste = rgb(adapter.solder_paste_color);
    m.paste.ambient = paste;
    m.paste.specular = map(paste, |c| c * c);
    m.paste.shininess = 0.1 * 128.0;
    let silk_top = rgb(adapter.silk_screen_color_top);
    m.silk_s_top.ambient = silk_top;
    m.silk_s_top.specular = map(silk_top, |c| c * c + 0.10);
    m.silk_s_top.shininess = 0.078125 * 128.0;
    let silk_bot = rgb(adapter.silk_screen_color_bot);
    m.silk_s_bot.ambient = silk_bot;
    m.silk_s_bot.specular = map(silk_bot, |c| c * c + 0.10);
    m.silk_s_bot.shininess = 0.078125 * 128.0;
    m.solder_mask.shininess = 0.8 * 128.0;
    m.epoxy_board.ambient = [117.0 / 255.0, 97.0 / 255.0, 47.0 / 255.0];
    m.epoxy_board.specular = [18.0 / 255.0, 3.0 / 255.0, 20.0 / 255.0];
    m.epoxy_board.shininess = 0.1 * 128.0;
    m
}

fn set_plastic(plastic: &mut Material, diffuse: Sfvec4f) {
    plastic.diffuse = rgb(diffuse);
    plastic.ambient = map(plastic.diffuse, |c| c * 0.05);
    plastic.specular = map(plastic.diffuse, |c| c * 0.7);
    plastic.shininess = 0.078125 * 128.0;
    plastic.emissive = [0.0; 3];
}

fn set_layer_material(recorder: &mut Recorder, adapter: &BoardAdapter, layer: PcbLayerId) {
    let m = &mut recorder.materials;
    if adapter.cfg.render_use_board_editor_copper_colors && layer.is_copper() {
        let copper_color = adapter.board_editor_colors[layer.0 as usize];
        m.copper.diffuse = rgb(copper_color);
        m.non_plated_copper.diffuse = m.copper.diffuse;
        let material = m.non_plated_copper;
        recorder.set_material(material);
        return;
    }
    let material = match layer {
        F_MASK | B_MASK => {
            let layer_color = if layer == F_MASK { adapter.solder_mask_color_top } else { adapter.solder_mask_color_bot };
            m.solder_mask.diffuse = rgb(layer_color);
            m.solder_mask.transparency = 1.0 - layer_color[3];
            m.solder_mask.ambient = map(m.solder_mask.diffuse, |c| c * 0.3);
            m.solder_mask.specular = map(m.solder_mask.diffuse, |c| c * c);
            m.solder_mask
        }
        B_PASTE | F_PASTE => {
            m.paste.diffuse = rgb(adapter.solder_paste_color);
            m.paste
        }
        B_SILKS => {
            m.silk_s_bot.diffuse = rgb(adapter.silk_screen_color_bot);
            m.silk_s_bot
        }
        F_SILKS => {
            m.silk_s_top.diffuse = rgb(adapter.silk_screen_color_top);
            m.silk_s_top
        }
        B_ADHES | F_ADHES | DWGS_USER | CMTS_USER | ECO1_USER | ECO2_USER | EDGE_CUTS | MARGIN | B_CRTYD | F_CRTYD | B_FAB | F_FAB => {
            let diffuse = match layer {
                DWGS_USER | EDGE_CUTS | MARGIN => adapter.user_drawings_color,
                CMTS_USER => adapter.user_comments_color,
                ECO1_USER => adapter.eco1_color,
                ECO2_USER => adapter.eco2_color,
                _ => adapter.layer_color(layer.0),
            };
            set_plastic(&mut m.plastic, diffuse);
            m.plastic
        }
        _ => {
            let layer_3d = map_pcb_layer_to_3d_layer(layer.0);
            if (LAYER_3D_USER_1..=LAYER_3D_USER_45).contains(&layer_3d) {
                set_plastic(&mut m.plastic, adapter.user_defined_layer_color[(layer_3d - LAYER_3D_USER_1) as usize]);
                m.plastic
            } else {
                m.copper.diffuse = rgb(adapter.copper_color);
                m.copper
            }
        }
    };
    recorder.set_material(material);
}

pub(crate) fn spherical_to_cartesian(inclination: f32, azimuth: f32) -> [f32; 3] {
    let sin_inc = inclination.sin();
    [sin_inc * azimuth.cos(), sin_inc * azimuth.sin(), inclination.cos()]
}

fn premultiply_alpha(color: Sfvec4f) -> [f32; 4] {
    [color[0] * color[3], color[1] * color[3], color[2] * color[3], color[3]]
}

const IDENTITY_NORMAL: [[f32; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

const DEPTH_ZERO_TO_ONE: Mat4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.5, 0.0], [0.0, 0.0, 0.5, 1.0]];

pub fn redraw(adapter: &BoardAdapter, lists: &SceneLists, state: &mut GlState, camera: &TrackBall, navigator: Option<&SpheresGizmo>, highlighted: &[usize], is_moving: bool) -> Frame {
    let mut recorder = Recorder {
        lists,
        state,
        materials: setup_materials(adapter),
        material: DrawUniform::default(),
        offset: Offset::None,
        draws: Vec::new(),
        commands: vec![Command::Background],
    };
    let uniform = scene_uniform(adapter, camera);
    let cfg = &adapter.cfg;
    let layer_flags = adapter.visible_layers();
    let skip_thickness = is_moving && cfg.render_opengl_thickness_disable_on_move;
    let skip_render_holes = is_moving && cfg.render_opengl_holes_disable_on_move;
    let skip_render_micro_vias = is_moving && cfg.render_opengl_vias_disable_on_move;
    let show_thickness = !skip_thickness;
    set_layer_material(&mut recorder, adapter, B_CU);
    if let Some(list) = lists.microvia_holes.filter(|_| !(skip_render_micro_vias || skip_render_holes)) {
        recorder.draw_all(list);
    }
    if let Some(list) = lists.pad_holes.filter(|_| !skip_render_holes) {
        recorder.draw_all(list);
    }
    for &(layer, list) in &lists.layers {
        let is_silk_layer = layer == F_SILKS || layer == B_SILKS;
        if layer == F_MASK || layer == B_MASK {
            continue;
        }
        let opacity_min = 0.8;
        if layer_flags.test(LAYER_3D_BOARD) && f64::from(adapter.board_body_color[3]) > opacity_min && layer.0 > B_CU.0 && layer.is_copper() {
            continue;
        }
        if layer.is_copper() {
            if adapter.differentiate_plated_copper() {
                let material = recorder.materials.non_plated_copper;
                recorder.set_material(material);
            } else {
                set_layer_material(&mut recorder, adapter, layer);
            }
            let outer_th = lists.outer_through_holes.filter(|_| !skip_render_holes);
            let via_holes = lists.outer_layer_holes.get(&layer).copied().filter(|_| !skip_render_holes);
            if let Some(anti_board) = lists.anti_board {
                recorder.apply_scale_position_of(anti_board, list);
            }
            if let Some(outer_th) = outer_th {
                recorder.apply_scale_position_of(outer_th, list);
            }
            recorder.draw_culled(list, show_thickness, [outer_th, via_holes, lists.anti_board, None]);
            let (plated, offboard) = match layer {
                F_CU => (lists.plated_pads_front, lists.offboard_pads_front),
                B_CU => (lists.plated_pads_back, lists.offboard_pads_back),
                _ => (None, None),
            };
            if plated.is_some() || offboard.is_some() {
                recorder.offset = Offset::PlatedCopper;
                set_layer_material(&mut recorder, adapter, layer);
                if let Some(plated) = plated {
                    recorder.draw_culled(plated, show_thickness, [outer_th, via_holes, lists.anti_board, None]);
                }
                if let Some(offboard) = offboard {
                    recorder.draw_culled(offboard, show_thickness, [outer_th, via_holes, None, None]);
                }
            }
            recorder.offset = Offset::None;
        } else {
            set_layer_material(&mut recorder, adapter, layer);
            let through_holes_outer = if skip_render_holes {
                None
            } else if is_silk_layer && cfg.render_clip_silk_on_via_annulus {
                lists.outer_through_hole_rings
            } else {
                lists.outer_through_holes
            };
            let anti_board = if is_silk_layer && cfg.render_opengl_show_off_board_silk {
                None
            } else if super::create_scene::is_physical_layer(layer) {
                lists.anti_board
            } else {
                None
            };
            let solder_mask = if is_silk_layer && cfg.render_subtract_mask_from_silk && !cfg.render_opengl_show_off_board_silk {
                lists.layer(if layer == B_SILKS { B_MASK } else { F_MASK })
            } else {
                None
            };
            for subtract in [through_holes_outer, anti_board, solder_mask].into_iter().flatten() {
                recorder.apply_scale_position_of(subtract, list);
            }
            recorder.offset = Offset::NonCopper;
            recorder.draw_culled(list, show_thickness, [solder_mask, through_holes_outer, anti_board, None]);
            recorder.offset = Offset::None;
        }
    }
    render_opaque_models(&mut recorder, adapter, highlighted);
    if layer_flags.test(LAYER_3D_BOARD) {
        recorder.offset = Offset::Board;
        let mut epoxy = recorder.materials.epoxy_board;
        epoxy.diffuse = rgb(adapter.board_body_color);
        epoxy.transparency = 1.0 - adapter.board_body_color[3];
        recorder.materials.epoxy_board = epoxy;
        recorder.set_material(epoxy);
        if let Some(list) = if skip_render_holes { lists.board } else { lists.board_with_holes } {
            let thickness = adapter.board_body_thickness_3du;
            recorder.apply_scale_position(list, -thickness / 2.0, thickness);
            recorder.draw_all(list);
        }
        if let Some(list) = lists.post_machine_plugs.filter(|_| !skip_render_holes) {
            let thickness = adapter.board_body_thickness_3du;
            recorder.apply_scale_position(list, -thickness / 2.0, thickness);
            recorder.draw_all(list);
        }
        recorder.offset = Offset::None;
    }
    if layer_flags.test(LAYER_3D_SOLDERMASK_TOP) || layer_flags.test(LAYER_3D_SOLDERMASK_BOTTOM) {
        recorder.offset = Offset::Mask;
        let bottom = (B_MASK, adapter.layer_top_z_pos(B_MASK), layer_flags.test(LAYER_3D_SOLDERMASK_BOTTOM));
        let top = (F_MASK, adapter.layer_bottom_z_pos(F_MASK), layer_flags.test(LAYER_3D_SOLDERMASK_TOP));
        let order = if camera.pos[2] > 0.0 { [bottom, top] } else { [top, bottom] };
        for (layer, z_pos, visible) in order {
            if visible {
                render_solder_mask_layer(&mut recorder, adapter, layer, z_pos, show_thickness, skip_render_holes);
            }
        }
        recorder.offset = Offset::None;
    }
    render_transparent_models(&mut recorder, adapter, camera.pos, highlighted);
    if grid_size_mm(cfg.render_grid_type).is_some() {
        let lines = lists.grid_lines[(cfg.render_grid_type - 1) as usize].clone();
        recorder.draw_lines(lines, glm::IDENTITY, 1.0, true);
    }
    let navigator = navigator.filter(|_| cfg.render_show_navigator).and_then(|gizmo| render_navigator(&mut recorder, gizmo, camera, &uniform));
    Frame { uniform, draws: recorder.draws, commands: recorder.commands, navigator }
}

fn scene_uniform(adapter: &BoardAdapter, camera: &TrackBall) -> FrameUniform {
    let [camera_pos_x, camera_pos_y, camera_pos_z] = camera.pos;
    let zpos = if camera_pos_z > 0.0 {
        camera_pos_z.max(0.5) + camera_pos_z * camera_pos_z
    } else {
        camera_pos_z.min(-0.5) - camera_pos_z * camera_pos_z
    };
    let [vector_light_x, vector_light_y, vector_light_z] = spherical_to_cartesian(std::f32::consts::PI * 0.03, std::f32::consts::PI * 0.25);
    FrameUniform {
        view: camera.view_matrix,
        projection: glm::mul(&DEPTH_ZERO_TO_ONE, &camera.projection_matrix),
        light0: glm::mul_vec4(&camera.view_matrix, [camera_pos_x, camera_pos_y, zpos, 1.0]),
        light1: [vector_light_x, vector_light_y, vector_light_z, 0.0],
        light2: [vector_light_x, vector_light_y, -vector_light_z, 0.0],
        background_top: premultiply_alpha(adapter.bg_color_top),
        background_bottom: premultiply_alpha(adapter.bg_color_bot),
        viewport: [camera.window_size[0] as f32, camera.window_size[1] as f32, 0.0, 0.0],
    }
}

pub fn redraw_navigator(adapter: &BoardAdapter, lists: &SceneLists, state: &mut GlState, camera: &TrackBall, navigator: &SpheresGizmo) -> Frame {
    let mut recorder = Recorder { lists, state, materials: setup_materials(adapter), material: DrawUniform::default(), offset: Offset::None, draws: Vec::new(), commands: Vec::new() };
    let uniform = scene_uniform(adapter, camera);
    let navigator = Some(navigator).filter(|_| adapter.cfg.render_show_navigator).and_then(|gizmo| render_navigator(&mut recorder, gizmo, camera, &uniform));
    Frame { uniform, draws: recorder.draws, commands: recorder.commands, navigator }
}

fn render_navigator(recorder: &mut Recorder, gizmo: &SpheresGizmo, camera: &TrackBall, scene: &FrameUniform) -> Option<NavigatorFrame> {
    let frame = gizmo.frame(&camera.get_rotation_matrix());
    let [x, y, width, height] = frame.viewport;
    let [window_w, window_h] = camera.window_size;
    if width <= 0 || x + width > window_w || y + height > window_h {
        return None;
    }
    recorder.commands.push(Command::Navigator { viewport: [x as u32, (window_h - y - height) as u32, width as u32, height as u32] });
    let material = DrawUniform { specular: [0.1, 0.1, 0.1, 1.0], params: [96.0, 0.0, 0.0, 0.0], normal: IDENTITY_NORMAL, ..DrawUniform::default() };
    for (i, &(center, color)) in frame.spheres.iter().enumerate() {
        let uniform = recorder.push_draw(DrawUniform { model: glm::translation(center), ambient: color, diffuse: color, ..material });
        recorder.commands.push(Command::NavigatorSphere { uniform });
        let ring = frame.ring_colors[i];
        let uniform = recorder.push_draw(DrawUniform { model: glm::IDENTITY, ambient: ring, diffuse: ring, ..material });
        let start = i as u32 * RING_VERTICES;
        recorder.commands.push(Command::NavigatorRing { uniform, vertices: start..start + RING_VERTICES });
    }
    let labels = frame.labels.len() as u32;
    let uniform = recorder.push_draw(DrawUniform { model: glm::IDENTITY, params: [0.0, 0.0, 3.0, 0.0], ..DrawUniform::default() });
    recorder.commands.push(Command::NavigatorLines { depth_test: false, uniform, lines: 0..labels });
    let [_, sin, cos] = last_sphere_normal();
    let normal = [[1.0, 0.0, 0.0, 0.0], [0.0, cos, -sin, 0.0], [0.0, sin, cos, 0.0]];
    let uniform = recorder.push_draw(DrawUniform { model: glm::IDENTITY, normal, params: [96.0, 1.0, 2.0, 0.0], ..material });
    recorder.commands.push(Command::NavigatorLines { depth_test: true, uniform, lines: labels..labels + frame.axes.len() as u32 });
    let navigator_uniform = FrameUniform {
        view: frame.view,
        projection: glm::mul(&DEPTH_ZERO_TO_ONE, &frame.projection),
        viewport: [width as f32, height as f32, 0.0, 0.0],
        ..*scene
    };
    Some(NavigatorFrame { uniform: navigator_uniform, rings: frame.rings, lines: [frame.labels, frame.axes].concat() })
}

fn render_solder_mask_layer(recorder: &mut Recorder, adapter: &BoardAdapter, layer: PcbLayerId, z_pos: f32, show_thickness: bool, skip_render_holes: bool) {
    let lists = recorder.lists;
    let Some(board) = lists.board else { return };
    let solder_mask = lists.layer(layer);
    let via_holes = lists.outer_through_holes.filter(|_| !skip_render_holes);
    let thickness = adapter.non_copper_layer_thickness_3du;
    if let Some(via_holes) = via_holes {
        recorder.apply_scale_position(via_holes, z_pos, thickness);
    }
    recorder.apply_scale_position(board, z_pos, thickness);
    set_layer_material(recorder, adapter, layer);
    recorder.draw_culled(board, show_thickness, [solder_mask, via_holes, None, None]);
    if layer == F_MASK && let Some(cover) = lists.via_front_cover {
        recorder.apply_scale_position(cover, z_pos, 4.0 * thickness);
        recorder.draw_top(cover, Step::Plain, 0);
    } else if layer == B_MASK && let Some(cover) = lists.via_back_cover {
        recorder.apply_scale_position(cover, z_pos, 4.0 * thickness);
        recorder.draw_bot(cover, Step::Plain, 0);
    }
}
