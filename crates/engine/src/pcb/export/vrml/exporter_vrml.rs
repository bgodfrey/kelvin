// Port of KiCad 10.0.8 pcbnew/exporters/exporter_vrml.cpp (EXPORTER_PCB_VRML).

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use crate::geom::eda_angle::FULL_CIRCLE;
use crate::geom::geometry_utils::get_arc_to_segment_count;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::footprint::{Footprint, Model3d, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::layer::*;
use crate::pcb::model3d::PluginManager;
use crate::pcb::model3d::placement::{model_offset, model_rotation};
use crate::pcb::model3d::resolver::FilenameResolver;
use crate::pcb::model3d::sg::{calc_tri_norm, sg_vector, Appearance, FaceSet, Link, Scene, Shape, Transform};
use crate::pcb::model3d::vrml::gunzip;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::DrillShape;
use crate::pcb::setup::StackupItemType;
use crate::pcb::track::BoardTrack;
use crate::pcb::units::mm_to_iu;
use crate::plot::fmt::general;
use crate::settings::color4d::Color4d;

use super::super::{ExportError, Reporter, Severity};
use super::layer_contours::convert_brd_layer_to_polygonal_contours;
use super::vrml_layer::VrmlLayer;

const ERR_APPROX_MAX_MM: f64 = 0.005;
const ART_OFFSET: f64 = 0.025;
const PLATE_OFFSET: f64 = 0.005;
const MM_PER_IU: f64 = 1.0 / 1e6;
const PRECISION: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VrmlColorIndex {
    Pcb,
    Copper,
    TopSoldmask,
    BotSoldmask,
    Paste,
    TopSilk,
    BotSilk,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrmlColor {
    pub diffuse: [f32; 3],
    pub spec: [f32; 3],
    pub emit: [f32; 3],
    pub ambient: f32,
    pub transp: f32,
    pub shiny: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum SceneLayer {
    Board,
    TopCopper,
    TopPaste,
    TopSolderMask,
    BottomCopper,
    BottomPaste,
    BottomSolderMask,
    PlatedHoles,
    TopSilk,
    BottomSilk,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct BoardScene {
    pub scene: Scene,
    pub layers: Vec<(SceneLayer, usize)>,
    pub origin_mm: (f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrmlOptions {
    pub mm_to_wrml_unit: f64,
    pub x_ref: f64,
    pub y_ref: f64,
}

pub struct ModelOptions {
    pub resolver: FilenameResolver,
    pub embedded: HashMap<String, PathBuf>,
    pub footprint_libraries: Vec<(String, PathBuf)>,
    pub include_unspecified: bool,
    pub include_dnp: bool,
    pub variant: String,
    pub subdir: PathBuf,
    pub relative_paths: bool,
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn rgb(r: u8, g: u8, b: u8, a: f64) -> Color4d {
    Color4d::new(f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0, a)
}

pub(crate) fn silkscreen_colors() -> Vec<(&'static str, Color4d)> {
    vec![
        ("Not specified", rgb(245, 245, 245, 1.0)),
        ("Green", rgb(20, 51, 36, 1.0)),
        ("Red", rgb(181, 19, 21, 1.0)),
        ("Blue", rgb(2, 59, 162, 1.0)),
        ("Black", rgb(11, 11, 11, 1.0)),
        ("White", rgb(245, 245, 245, 1.0)),
        ("Purple", rgb(32, 2, 53, 1.0)),
        ("Yellow", rgb(194, 195, 0, 1.0)),
    ]
}

pub(crate) fn mask_colors() -> Vec<(&'static str, Color4d)> {
    vec![
        ("Not specified", rgb(20, 51, 36, 0.83)),
        ("Green", rgb(20, 51, 36, 0.83)),
        ("Light Green", rgb(91, 168, 12, 0.83)),
        ("Saturated Green", rgb(13, 104, 11, 0.83)),
        ("Red", rgb(181, 19, 21, 0.83)),
        ("Light Red", rgb(210, 40, 14, 0.83)),
        ("Red/Orange", rgb(239, 53, 41, 0.83)),
        ("Blue", rgb(2, 59, 162, 0.83)),
        ("Light Blue 1", rgb(54, 79, 116, 0.83)),
        ("Light Blue 2", rgb(61, 85, 130, 0.83)),
        ("Green/Blue", rgb(21, 70, 80, 0.83)),
        ("Black", rgb(11, 11, 11, 0.83)),
        ("White", rgb(245, 245, 245, 0.83)),
        ("Purple", rgb(32, 2, 53, 0.83)),
        ("Light Purple", rgb(119, 31, 91, 0.83)),
        ("Yellow", rgb(194, 195, 0, 0.83)),
    ]
}

pub(crate) fn finish_colors() -> Vec<(&'static str, Color4d)> {
    vec![
        ("Copper", rgb(184, 115, 50, 1.0)),
        ("Gold", rgb(178, 156, 0, 1.0)),
        ("Silver", rgb(213, 213, 213, 1.0)),
        ("Tin", rgb(160, 160, 160, 1.0)),
    ]
}

pub(crate) fn board_colors() -> Vec<(&'static str, Color4d)> {
    vec![
        ("FR4 natural, dark", rgb(51, 43, 22, 0.83)),
        ("FR4 natural", rgb(109, 116, 75, 0.83)),
        ("PTFE natural", rgb(252, 252, 250, 0.90)),
        ("Polyimide", rgb(205, 130, 0, 0.68)),
        ("Phenolic natural", rgb(92, 17, 6, 0.90)),
        ("Brown 1", rgb(146, 99, 47, 0.83)),
        ("Brown 2", rgb(160, 123, 54, 0.83)),
        ("Brown 3", rgb(146, 99, 47, 0.83)),
        ("Aluminum", rgb(213, 213, 213, 1.0)),
    ]
}

pub(crate) fn find_color(name: &str, set: &[(&'static str, Color4d)]) -> Color4d {
    if name.starts_with('#') {
        return Color4d::from_string(name);
    }
    set.iter().find(|(n, _)| *n == name).map_or(Color4d::BLACK, |(_, c)| c.clone())
}

fn same(a: &Color4d, b: &Color4d) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a
}

fn to_vrml_color(color: &Color4d, specular: f64, ambient: f64, shiny: f64) -> VrmlColor {
    let spec = color.brightened(specular);
    VrmlColor {
        diffuse: [color.r as f32, color.g as f32, color.b as f32],
        spec: [spec.r as f32, spec.g as f32, spec.b as f32],
        emit: [0.0; 3],
        ambient: ambient as f32,
        transp: (1.0 - color.a) as f32,
        shiny: shiny as f32,
    }
}

pub fn vrml_colors(board: &Board) -> [VrmlColor; 7] {
    let mut top_silk = Color4d::new(0.94, 0.94, 0.94, 1.0);
    let mut bot_silk = top_silk.clone();
    let mut top_mask = Color4d::new(0.08, 0.20, 0.14, 0.83);
    let mut bot_mask = top_mask.clone();
    let paste = Color4d::new(0.50, 0.50, 0.50, 1.0);
    let mut finish = Color4d::new(0.75, 0.61, 0.23, 1.0);
    let transparent = Color4d::new(0.0, 0.0, 0.0, 0.0);
    let mut board_body = transparent.clone();
    let stackup = board_stackup(board);
    for item in &stackup.items {
        let color_name = &item.sublayers[0].color;
        match item.item_type {
            StackupItemType::Silkscreen if item.layer == F_SILKS => top_silk = find_color(color_name, &silkscreen_colors()),
            StackupItemType::Silkscreen => bot_silk = find_color(color_name, &silkscreen_colors()),
            StackupItemType::SolderMask if item.layer == F_MASK => top_mask = find_color(color_name, &mask_colors()),
            StackupItemType::SolderMask => bot_mask = find_color(color_name, &mask_colors()),
            StackupItemType::Dielectric => {
                let layer_color = find_color(color_name, &board_colors());
                if same(&board_body, &transparent) {
                    board_body = layer_color.clone();
                } else {
                    board_body = board_body.mix(&layer_color, 1.0 - layer_color.a);
                }
                board_body.a += (1.0 - board_body.a) * layer_color.a / 2.0;
            }
            _ => {}
        }
    }
    if same(&board_body, &transparent) {
        board_body = Color4d::new(0.43, 0.45, 0.30, 0.90);
    }
    let finish_name = &stackup.finish_type;
    if finish_name.ends_with("OSP") {
        finish = find_color("Copper", &finish_colors());
    } else if finish_name.ends_with("IG") || finish_name.ends_with("gold") {
        finish = find_color("Gold", &finish_colors());
    } else if finish_name.starts_with("HAL")
        || finish_name.starts_with("HASL")
        || finish_name.ends_with("tin")
        || finish_name.ends_with("nickel")
    {
        finish = find_color("Tin", &finish_colors());
    } else if finish_name.ends_with("silver") {
        finish = find_color("Silver", &finish_colors());
    }
    [
        to_vrml_color(&board_body, 0.1, 0.7, 0.01),
        to_vrml_color(&finish, 0.6, 0.7, 0.90),
        to_vrml_color(&top_mask, 0.3, 0.8, 0.30),
        to_vrml_color(&bot_mask, 0.3, 0.8, 0.30),
        to_vrml_color(&paste, 0.6, 0.7, 0.70),
        to_vrml_color(&top_silk, 0.1, 0.7, 0.02),
        to_vrml_color(&bot_silk, 0.1, 0.7, 0.02),
    ]
}

pub struct ExporterPcbVrml<'a> {
    board: &'a Board,
    connectivity: &'a ConnectivityData,
    colors: [VrmlColor; 7],
    board_to_vrml_scale: f64,
    brd_thickness: f64,
    layer_z: Vec<f64>,
    pcb_outlines: ShapePolySet,
    holes: VrmlLayer,
    board_3d: VrmlLayer,
    top_copper: VrmlLayer,
    bot_copper: VrmlLayer,
    top_silk: VrmlLayer,
    bot_silk: VrmlLayer,
    top_soldermask: VrmlLayer,
    bot_soldermask: VrmlLayer,
    top_paste: VrmlLayer,
    bot_paste: VrmlLayer,
    plated_holes: VrmlLayer,
    output: BoardScene,
    sg_material: [Option<usize>; 7],
    inline: Option<String>,
    tx: f64,
    ty: f64,
    models: Option<&'a ModelOptions>,
    plugins: PluginManager,
    model_cache: HashMap<PathBuf, Option<usize>>,
    attached: HashSet<usize>,
}

impl<'a> ExporterPcbVrml<'a> {
    pub fn new(board: &'a Board, connectivity: &'a ConnectivityData) -> ExporterPcbVrml<'a> {
        ExporterPcbVrml {
            board,
            connectivity,
            colors: vrml_colors(board),
            board_to_vrml_scale: MM_PER_IU,
            brd_thickness: 0.0,
            layer_z: vec![0.0; PCB_LAYER_ID_COUNT as usize],
            pcb_outlines: ShapePolySet::new(),
            holes: VrmlLayer::new(),
            board_3d: VrmlLayer::new(),
            top_copper: VrmlLayer::new(),
            bot_copper: VrmlLayer::new(),
            top_silk: VrmlLayer::new(),
            bot_silk: VrmlLayer::new(),
            top_soldermask: VrmlLayer::new(),
            bot_soldermask: VrmlLayer::new(),
            top_paste: VrmlLayer::new(),
            bot_paste: VrmlLayer::new(),
            plated_holes: VrmlLayer::new(),
            output: BoardScene::default(),
            sg_material: [None; 7],
            inline: None,
            tx: 0.0,
            ty: 0.0,
            models: None,
            plugins: PluginManager::default(),
            model_cache: HashMap::new(),
            attached: HashSet::new(),
        }
    }

    pub fn with_models(mut self, models: &'a ModelOptions) -> ExporterPcbVrml<'a> {
        self.models = Some(models);
        self
    }

    fn layer_z(&self, layer: PcbLayerId) -> f64 {
        self.layer_z[layer.0 as usize]
    }

    fn set_layer_z(&mut self, layer: PcbLayerId, z: f64) {
        self.layer_z[layer.0 as usize] = z;
    }

    fn set_offset(&mut self, x: f64, y: f64) {
        self.tx = x;
        self.ty = -y;
        for layer in [
            &mut self.holes,
            &mut self.board_3d,
            &mut self.top_copper,
            &mut self.bot_copper,
            &mut self.top_silk,
            &mut self.bot_silk,
            &mut self.top_paste,
            &mut self.bot_paste,
            &mut self.top_soldermask,
            &mut self.bot_soldermask,
            &mut self.plated_holes,
        ] {
            layer.set_vertex_offsets(x, y);
        }
    }

    fn compute_layer_3d_zpos(&mut self) {
        let copper_layers = self.board.copper_layer_count;
        self.brd_thickness = f64::from(self.board.design.board_thickness) * self.board_to_vrml_scale;
        let half_thickness = self.brd_thickness / 2.0;
        for (order_from_top, layer) in Lset::all_cu_mask(copper_layers).cu_stack().into_iter().enumerate() {
            let z = half_thickness - self.brd_thickness * order_from_top as f64 / f64::from(copper_layers - 1);
            self.set_layer_z(layer, z);
        }
        let epsilon_z = f64::from(mm_to_iu(ART_OFFSET)) * self.board_to_vrml_scale;
        self.set_layer_z(B_PASTE, -half_thickness - epsilon_z);
        self.set_layer_z(B_ADHES, -half_thickness - epsilon_z);
        self.set_layer_z(B_SILKS, -half_thickness - epsilon_z * 3.0);
        self.set_layer_z(B_MASK, -half_thickness - epsilon_z * 2.0);
        self.set_layer_z(F_MASK, half_thickness + epsilon_z * 2.0);
        self.set_layer_z(F_SILKS, half_thickness + epsilon_z * 3.0);
        self.set_layer_z(F_ADHES, half_thickness + epsilon_z);
        self.set_layer_z(F_PASTE, half_thickness + epsilon_z);
        self.set_layer_z(DWGS_USER, half_thickness + epsilon_z * 5.0);
        self.set_layer_z(CMTS_USER, half_thickness + epsilon_z * 6.0);
        self.set_layer_z(ECO1_USER, half_thickness + epsilon_z * 7.0);
        self.set_layer_z(ECO2_USER, half_thickness + epsilon_z * 8.0);
        self.set_layer_z(EDGE_CUTS, 0.0);
    }

    fn export_vrml_polygon_set(&self, layer: &mut VrmlLayer, outlines: &ShapePolySet) {
        for icnt in 0..outlines.outline_count() {
            let outline = outlines.coutline(icnt);
            let seg = layer.new_contour(false);
            for jj in 0..outline.point_count() {
                let p = outline.cpoint(jj);
                layer.add_vertex(seg, f64::from(p.x) * self.board_to_vrml_scale, f64::from(-p.y) * self.board_to_vrml_scale);
            }
            layer.ensure_winding(seg, false);
        }
    }

    fn export_vrml_board(&mut self, reporter: &mut Reporter) {
        let (ok, outlines) = board_polygon_outlines(self.board, true);
        if !ok {
            reporter.report("Board outline is malformed. Run DRC for a full analysis.", Severity::Warning);
        }
        self.pcb_outlines = outlines;
        let scale = self.board_to_vrml_scale;
        for cnt in 0..self.pcb_outlines.outline_count() {
            let outline = self.pcb_outlines.coutline(cnt);
            let seg = self.board_3d.new_contour(false);
            for j in 0..outline.point_count() {
                let p = outline.cpoint(j);
                self.board_3d.add_vertex(seg, f64::from(p.x) * scale, -(f64::from(p.y) * scale));
            }
            self.board_3d.ensure_winding(seg, false);
            for ii in 0..self.pcb_outlines.hole_count(cnt) {
                let hole = self.pcb_outlines.chole(cnt, ii);
                let seg = self.holes.new_contour(false);
                for j in 0..hole.point_count() {
                    let p = hole.cpoint(j);
                    self.holes.add_vertex(seg, f64::from(p.x) * scale, -(f64::from(p.y) * scale));
                }
                self.holes.ensure_winding(seg, true);
            }
        }
    }

    fn layer_contours(&self, layer: PcbLayerId) -> Result<ShapePolySet, ExportError> {
        let mut outlines = ShapePolySet::new();
        convert_brd_layer_to_polygonal_contours(self.board, self.connectivity, layer, &mut outlines, self.board.design.max_error)?;
        Ok(outlines)
    }

    fn export_vrml_solder_mask(&mut self) -> Result<(), ExportError> {
        for (pcb_layer, top) in [(F_MASK, true), (B_MASK, false)] {
            let holes = self.layer_contours(pcb_layer)?;
            let mut outlines = self.pcb_outlines.clone();
            outlines.boolean_subtract(&holes);
            outlines.fracture(true);
            let mut layer = std::mem::take(if top { &mut self.top_soldermask } else { &mut self.bot_soldermask });
            self.export_vrml_polygon_set(&mut layer, &outlines);
            *(if top { &mut self.top_soldermask } else { &mut self.bot_soldermask }) = layer;
        }
        Ok(())
    }

    fn export_standard_layers(&mut self) -> Result<(), ExportError> {
        for pcb_layer in [F_CU, B_CU, F_SILKS, B_SILKS, F_PASTE, B_PASTE] {
            let mut outlines = self.layer_contours(pcb_layer)?;
            outlines.boolean_intersection(&self.pcb_outlines);
            outlines.fracture(true);
            let mut layer = std::mem::take(self.standard_layer(pcb_layer));
            self.export_vrml_polygon_set(&mut layer, &outlines);
            *self.standard_layer(pcb_layer) = layer;
        }
        Ok(())
    }

    fn standard_layer(&mut self, layer: PcbLayerId) -> &mut VrmlLayer {
        match layer {
            F_CU => &mut self.top_copper,
            B_CU => &mut self.bot_copper,
            F_SILKS => &mut self.top_silk,
            B_SILKS => &mut self.bot_silk,
            F_PASTE => &mut self.top_paste,
            _ => &mut self.bot_paste,
        }
    }

    fn max_error_mm(&self) -> f64 {
        if self.inline.is_some() { ERR_APPROX_MAX_MM / 2.54 } else { ERR_APPROX_MAX_MM }
    }

    fn export_vrml_via_holes(&mut self) {
        for track in &self.board.tracks {
            let BoardTrack::Via(via) = track else { continue };
            let (top_layer, bottom_layer) = via.layer_pair();
            if top_layer != F_CU && bottom_layer != B_CU {
                continue;
            }
            let drill = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
            let hole_radius = f64::from(drill) * self.board_to_vrml_scale / 2.0;
            if hole_radius <= 0.0 {
                continue;
            }
            let x = f64::from(via.pos.x) * self.board_to_vrml_scale;
            let y = f64::from(via.pos.y) * self.board_to_vrml_scale;
            let nsides = get_arc_to_segment_count(drill, mm_to_iu(self.max_error_mm()), FULL_CIRCLE);
            let min_seg_length = PI * 2.0 * hole_radius / f64::from(nsides);
            let max_seg_length = min_seg_length * 2.0;
            self.holes.set_arc_params(nsides * 2, min_seg_length, max_seg_length);
            self.plated_holes.set_arc_params(nsides * 2, min_seg_length, max_seg_length);
            self.holes.add_circle(x, -y, hole_radius, true, true);
            self.plated_holes.add_circle(x, -y, hole_radius, true, false);
            self.holes.reset_arc_params();
            self.plated_holes.reset_arc_params();
        }
    }

    fn export_vrml_pad_hole(&mut self, pad: &Pad) {
        let drill = &pad.padstack.drill;
        let hole_drill_w = f64::from(drill.size.x) * self.board_to_vrml_scale / 2.0;
        let hole_drill_h = f64::from(drill.size.y) * self.board_to_vrml_scale / 2.0;
        let hole_drill = hole_drill_w.min(hole_drill_h);
        let hole_x = f64::from(pad.pos.x) * self.board_to_vrml_scale;
        let hole_y = f64::from(pad.pos.y) * self.board_to_vrml_scale;
        if hole_drill <= 0.0 {
            return;
        }
        let nsides = get_arc_to_segment_count(hole_drill as i32, mm_to_iu(self.max_error_mm()), FULL_CIRCLE);
        let min_seg_length = PI * hole_drill / f64::from(nsides);
        let max_seg_length = min_seg_length * 2.0;
        self.holes.set_arc_params(nsides * 2, min_seg_length, max_seg_length);
        self.plated_holes.set_arc_params(nsides * 2, min_seg_length, max_seg_length);
        let pth = pad.attribute != PadAttrib::Npth;
        let angle = pad.padstack.orientation.degrees();
        if drill.shape == DrillShape::Oblong {
            if pth {
                self.holes.add_slot(hole_x, -hole_y, hole_drill_w * 2.0 + PLATE_OFFSET, hole_drill_h * 2.0 + PLATE_OFFSET, angle, true, true);
                self.plated_holes.add_slot(hole_x, -hole_y, hole_drill_w * 2.0, hole_drill_h * 2.0, angle, true, false);
            } else {
                self.holes.add_slot(hole_x, -hole_y, hole_drill_w * 2.0, hole_drill_h * 2.0, angle, true, false);
            }
        } else if pth {
            self.holes.add_circle(hole_x, -hole_y, hole_drill + PLATE_OFFSET, true, true);
            self.plated_holes.add_circle(hole_x, -hole_y, hole_drill, true, false);
        } else {
            self.holes.add_circle(hole_x, -hole_y, hole_drill, true, false);
        }
        self.holes.reset_arc_params();
        self.plated_holes.reset_arc_params();
    }

    fn export_vrml_footprint(&mut self, footprint: &Footprint) {
        for pad in &footprint.pads {
            self.export_vrml_pad_hole(pad);
        }
        let Some(models) = self.models else { return };
        if !models.include_unspecified && footprint.attributes & (FP_THROUGH_HOLE | FP_SMD) == 0 {
            return;
        }
        if !models.include_dnp && footprint.dnp_for_variant(&models.variant) {
            return;
        }
        let base_path = models
            .footprint_libraries
            .iter()
            .find(|(nickname, _)| *nickname == footprint.fpid.library)
            .map(|(_, path)| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        for model in footprint.models.iter().filter(|m| m.show) {
            let mod3d = self.load_model(models, &model.filename, &base_path);
            let rot = model_rotation(footprint, model);
            let offset = model_offset(footprint, model);
            let trans = [
                offset[0] * self.board_to_vrml_scale + self.tx,
                -offset[1] * self.board_to_vrml_scale - self.ty,
                offset[2] * self.board_to_vrml_scale + self.layer_z(footprint.layer),
            ];
            if self.inline.is_some() {
                self.write_linked_model(models, model, &base_path, rot, trans);
                continue;
            }
            let Some(top) = mod3d else { continue };
            let mut transform = Transform { translation: trans, scale: model.scale, ..Transform::default() };
            if rot[3].abs() > 0.0001745 {
                transform.rotation_axis = sg_vector(rot[0], rot[1], rot[2]);
                transform.rotation_angle = rot[3];
            }
            let scene = &mut self.output.scene;
            scene.transforms.push(transform);
            let model_shape = scene.transforms.len() - 1;
            scene.transforms[0].transforms.push(Link::Child(model_shape));
            let link = if self.attached.insert(top) { Link::Child(top) } else { Link::Ref(top) };
            scene.transforms[model_shape].transforms.push(link);
        }
    }

    fn load_model(&mut self, models: &ModelOptions, file_name: &str, base_path: &str) -> Option<usize> {
        let full = models.embedded.get(file_name).cloned().or_else(|| models.resolver.resolve_for_load(file_name, base_path))?;
        if let Some(&cached) = self.model_cache.get(&full) {
            return cached;
        }
        let top = self.plugins.load_3d_model(&full).map(|mut scene| {
            scene.swap_parents_as_cached();
            self.output.scene.graft(scene)
        });
        self.model_cache.insert(full, top);
        top
    }

    fn write_linked_model(&mut self, models: &ModelOptions, model: &Model3d, base_path: &str, rot: [f64; 4], trans: [f64; 3]) {
        let Some(src) = models.embedded.get(&model.filename).cloned().or_else(|| models.resolver.resolve_path(&model.filename, base_path)) else { return };
        let name = src.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let dst = models.subdir.join(format!("{name}.wrl"));
        if modified(&src) != modified(&dst) {
            let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let copied = match ext.as_str() {
                "wrl" => fs::copy(&src, &dst).is_ok(),
                "wrz" => fs::read(&src).ok().and_then(|bytes| gunzip(&bytes)).is_some_and(|text| crate::atomic_file::write(&dst, &text).is_ok()),
                _ => self.plugins.load_3d_model(&src).is_some_and(|scene| crate::atomic_file::write(&dst, scene.write_vrml().as_bytes()).is_ok()),
            };
            if !copied {
                return;
            }
        }
        let g = |v: f64| general(v, PRECISION);
        let url = if models.relative_paths {
            let base = models.subdir.parent().unwrap_or(Path::new(""));
            dst.strip_prefix(base).unwrap_or(&dst).to_path_buf()
        } else {
            dst
        };
        let out = self.inline.as_mut().expect("the linked-file output");
        out.push_str("Transform {\n");
        if rot[3].abs() > 0.0001745 {
            let _ = writeln!(out, "  rotation {} {} {} {}", g(rot[0]), g(rot[1]), g(rot[2]), g(rot[3]));
        }
        let _ = writeln!(out, "  translation {} {} {}", g(trans[0]), g(trans[1]), g(trans[2]));
        let _ = writeln!(out, "  scale {} {} {}", g(model.scale[0]), g(model.scale[1]), g(model.scale[2]));
        let _ = write!(out, "  children [\n    Inline {{\n      url \"{}\"\n    }} ]\n", url.to_string_lossy().replace('\\', "/"));
        out.push_str("  }\n");
    }

    fn sg_color(&mut self, color: VrmlColorIndex) -> Link {
        let index = color as usize;
        if let Some(a) = self.sg_material[index] {
            return Link::Ref(a);
        }
        let cp = &self.colors[index];
        let appearance = Appearance {
            ambient: [cp.ambient; 3],
            diffuse: cp.diffuse,
            emissive: [0.0; 3],
            specular: cp.spec,
            shininess: cp.shiny,
            transparency: cp.transp,
        };
        let scene = &mut self.output.scene;
        scene.appearances.push(appearance);
        self.sg_material[index] = Some(scene.appearances.len() - 1);
        Link::Child(scene.appearances.len() - 1)
    }

    fn new_transform(&mut self, layer: SceneLayer) -> usize {
        let scene = &mut self.output.scene;
        scene.transforms.push(Transform::default());
        let tx0 = scene.transforms.len() - 1;
        scene.transforms[0].transforms.push(Link::Child(tx0));
        self.output.layers.push((layer, tx0));
        tx0
    }

    fn new_shape(&mut self, tx0: usize, appearance: Link, coords: Vec<[f64; 3]>, index: Vec<i32>, normals: Vec<[f64; 3]>) {
        let scene = &mut self.output.scene;
        scene.coords.push(coords);
        scene.coord_indices.push(index);
        scene.normals.push(normals);
        scene.face_sets.push(FaceSet {
            coords: Some(Link::Child(scene.coords.len() - 1)),
            coord_index: Some(scene.coord_indices.len() - 1),
            normals: Some(Link::Child(scene.normals.len() - 1)),
            colors: None,
        });
        scene.shapes.push(Shape { appearance: Some(appearance), face_set: Some(Link::Child(scene.face_sets.len() - 1)) });
        let shape = scene.shapes.len() - 1;
        scene.transforms[tx0].shapes.push(Link::Child(shape));
    }

    fn create_vrml_plane(&mut self, layer: SceneLayer, color: VrmlColorIndex, which: fn(&mut Self) -> &mut VrmlLayer, top_z: f64, top_plane: bool) {
        let holes = std::mem::take(&mut self.holes);
        let triangles = which(self).get_2d_triangles(Some(&holes), top_z, top_plane);
        self.holes = holes;
        let Some((vertices, idx_plane)) = triangles else { return };
        assert!(idx_plane.len() % 3 == 0, "index lists are a multiple of 3");
        let vlist: Vec<[f64; 3]> = vertices.chunks_exact(3).map(|v| [v[0], v[1], v[2]]).collect();
        let tx0 = self.new_transform(layer);
        let normal = sg_vector(0.0, 0.0, if top_plane { 1.0 } else { -1.0 });
        let normals = vec![normal; vlist.len()];
        let appearance = self.sg_color(color);
        self.new_shape(tx0, appearance, vlist, idx_plane, normals);
    }

    fn create_vrml_shell(
        &mut self,
        layer: SceneLayer,
        color: VrmlColorIndex,
        which: fn(&mut Self) -> &mut VrmlLayer,
        with_holes: bool,
        top_z: f64,
        bottom_z: f64,
    ) {
        let (top_z, bottom_z) = if top_z < bottom_z { (bottom_z, top_z) } else { (top_z, bottom_z) };
        let holes = std::mem::take(&mut self.holes);
        let triangles = which(self).get_3d_triangles(with_holes.then_some(&holes), top_z, bottom_z);
        self.holes = holes;
        let Some(triangles) = triangles else { return };
        if triangles.plane.is_empty() || triangles.side.is_empty() {
            return;
        }
        assert!(triangles.plane.len() % 3 == 0 && triangles.side.len() % 3 == 0, "index lists are a multiple of 3");
        let vlist: Vec<[f64; 3]> = triangles.vertices.chunks_exact(3).map(|v| [v[0], v[1], v[2]]).collect();
        let tx0 = self.new_transform(layer);
        let j = vlist.len() / 2;
        let mut normals = vec![sg_vector(0.0, 0.0, 1.0); j];
        normals.extend(std::iter::repeat_n(sg_vector(0.0, 0.0, -1.0), j));
        let appearance = self.sg_color(color);
        let model_color = Link::Ref(appearance.index());
        let mut side_coords = Vec::with_capacity(triangles.side.len());
        let mut side_normals = Vec::with_capacity(triangles.side.len());
        for tri in triangles.side.chunks_exact(3) {
            let (p1, p2, p3) = (vlist[tri[0] as usize], vlist[tri[1] as usize], vlist[tri[2] as usize]);
            side_coords.extend([p1, p2, p3]);
            let vnorm = calc_tri_norm(p1, p2, p3);
            side_normals.extend([vnorm; 3]);
        }
        let side_index = (0..side_coords.len() as i32).collect();
        self.new_shape(tx0, appearance, vlist, triangles.plane, normals);
        self.new_shape(tx0, model_color, side_coords, side_index, side_normals);
    }

    #[allow(clippy::too_many_arguments)]
    fn write_triangle_bag(
        &mut self,
        color: VrmlColorIndex,
        which: fn(&mut Self) -> &mut VrmlLayer,
        with_holes: bool,
        plane: bool,
        top: bool,
        top_z: f64,
        bottom_z: f64,
    ) {
        let mut out = self.inline.take().expect("the inline output");
        let holes = std::mem::take(&mut self.holes);
        let c = self.colors[color as usize];
        let f = |value: f32| general(f64::from(value), 3);
        out.push_str("Transform {\n  children [\n    Group {\n      children [\n        Shape {\n          appearance Appearance {\n            material Material {\n");
        let _ = writeln!(out, "              diffuseColor {} {} {}", f(c.diffuse[0]), f(c.diffuse[1]), f(c.diffuse[2]));
        let _ = writeln!(out, "              specularColor {} {} {}", f(c.spec[0]), f(c.spec[1]), f(c.spec[2]));
        let _ = writeln!(out, "              emissiveColor {} {} {}", f(c.emit[0]), f(c.emit[1]), f(c.emit[2]));
        let _ = writeln!(out, "              ambientIntensity {}", f(c.ambient));
        let _ = writeln!(out, "              transparency {}", f(c.transp));
        let _ = writeln!(out, "              shininess {}", f(c.shiny));
        out.push_str("            }\n          }\n          geometry IndexedFaceSet {\n            solid TRUE\n            coord Coordinate {\n              point [\n");
        let layer = which(self);
        let holes_ref = with_holes.then_some(&holes);
        if plane {
            layer.write_vertices(holes_ref, top_z, &mut out, PRECISION);
        } else {
            layer.write_3d_vertices(holes_ref, top_z, bottom_z, &mut out, PRECISION);
        }
        out.push_str("\n              ]\n            }\n            coordIndex [\n");
        if plane {
            layer.write_indices(top, &mut out);
        } else {
            layer.write_3d_indices(holes_ref, &mut out);
        }
        out.push_str("\n            ]\n          }\n        }\n      ]\n    }\n  ]\n}\n");
        self.holes = holes;
        self.inline = Some(out);
    }

    fn plane(&mut self, layer: SceneLayer, color: VrmlColorIndex, which: fn(&mut Self) -> &mut VrmlLayer, z: f64, top: bool) {
        if self.inline.is_some() {
            self.write_triangle_bag(color, which, true, true, top, z, 0.0);
        } else {
            self.create_vrml_plane(layer, color, which, z, top);
        }
    }

    fn shell(&mut self, layer: SceneLayer, color: VrmlColorIndex, which: fn(&mut Self) -> &mut VrmlLayer, with_holes: bool, top_z: f64, bottom_z: f64) {
        if self.inline.is_some() {
            self.write_triangle_bag(color, which, with_holes, false, false, top_z, bottom_z);
        } else {
            self.create_vrml_shell(layer, color, which, with_holes, top_z, bottom_z);
        }
    }

    fn write_layers(&mut self) {
        let art = f64::from(mm_to_iu(ART_OFFSET / 2.0)) * self.board_to_vrml_scale;
        self.tesselate(|e| &mut e.board_3d);
        let brdz = self.brd_thickness / 2.0 - art;
        self.shell(SceneLayer::Board, VrmlColorIndex::Pcb, |e| &mut e.board_3d, true, brdz, -brdz);
        let f_cu = self.layer_z(F_CU);
        let b_cu = self.layer_z(B_CU);
        self.tesselate(|e| &mut e.top_copper);
        self.plane(SceneLayer::TopCopper, VrmlColorIndex::Copper, |e| &mut e.top_copper, f_cu, true);
        self.tesselate(|e| &mut e.top_paste);
        self.plane(SceneLayer::TopPaste, VrmlColorIndex::Paste, |e| &mut e.top_paste, f_cu + art, true);
        self.tesselate(|e| &mut e.top_soldermask);
        self.plane(SceneLayer::TopSolderMask, VrmlColorIndex::TopSoldmask, |e| &mut e.top_soldermask, f_cu + art, true);
        self.tesselate(|e| &mut e.bot_copper);
        self.plane(SceneLayer::BottomCopper, VrmlColorIndex::Copper, |e| &mut e.bot_copper, b_cu, false);
        self.tesselate(|e| &mut e.bot_paste);
        self.plane(SceneLayer::BottomPaste, VrmlColorIndex::Paste, |e| &mut e.bot_paste, b_cu - art, false);
        self.tesselate(|e| &mut e.bot_soldermask);
        self.plane(SceneLayer::BottomSolderMask, VrmlColorIndex::BotSoldmask, |e| &mut e.bot_soldermask, b_cu - art, false);
        self.plated_holes.tesselate(None, true);
        self.shell(SceneLayer::PlatedHoles, VrmlColorIndex::Paste, |e| &mut e.plated_holes, false, f_cu + art, b_cu - art);
        let f_silk = self.layer_z(F_SILKS);
        let b_silk = self.layer_z(B_SILKS);
        self.tesselate(|e| &mut e.top_silk);
        self.plane(SceneLayer::TopSilk, VrmlColorIndex::TopSilk, |e| &mut e.top_silk, f_silk, true);
        self.tesselate(|e| &mut e.bot_silk);
        self.plane(SceneLayer::BottomSilk, VrmlColorIndex::BotSilk, |e| &mut e.bot_silk, b_silk, false);
    }

    fn tesselate(&mut self, which: fn(&mut Self) -> &mut VrmlLayer) {
        let mut holes = std::mem::take(&mut self.holes);
        which(self).tesselate(Some(&mut holes), false);
        self.holes = holes;
    }

    fn export_layers(&mut self, options: &VrmlOptions, unit_mm: f64, reporter: &mut Reporter) -> Result<(), ExportError> {
        if !(0.001..=10.0).contains(&options.mm_to_wrml_unit) {
            return Err(ExportError { message: "WorldScale out of range (valid range is 0.001 to 10.0)".into() });
        }
        self.board_to_vrml_scale = MM_PER_IU / unit_mm;
        self.set_offset(-options.x_ref / unit_mm, options.y_ref / unit_mm);
        self.compute_layer_3d_zpos();
        self.export_vrml_board(reporter);
        self.export_vrml_solder_mask()?;
        self.export_vrml_via_holes();
        self.export_standard_layers()?;
        for footprint in &self.board.footprints {
            self.export_vrml_footprint(footprint);
        }
        self.write_layers();
        Ok(())
    }

    pub fn export(mut self, options: &VrmlOptions, reporter: &mut Reporter) -> Result<BoardScene, ExportError> {
        let world_scale = options.mm_to_wrml_unit * 2.54;
        self.output.scene.transforms.push(Transform { scale: [world_scale; 3], ..Transform::default() });
        self.output.origin_mm = (options.x_ref, options.y_ref);
        self.export_layers(options, 1.0, reporter)?;
        Ok(self.output)
    }

    pub fn export_inline(mut self, options: &VrmlOptions, file_name: &str, reporter: &mut Reporter) -> Result<String, ExportError> {
        self.inline = Some(String::new());
        self.export_layers(options, 2.54, reporter)?;
        let scale = general(options.mm_to_wrml_unit * 2.54, PRECISION);
        let mut out = format!("#VRML V2.0 utf8\nWorldInfo {{\n  title \"{} - Generated by Pcbnew\"\n}}\n", file_name.replace('\\', "/"));
        let _ = write!(out, "Transform {{\n  scale {scale} {scale} {scale}\n  children [\n");
        out.push_str(&self.inline.take().expect("the inline output"));
        out.push_str("]\n}\n");
        Ok(out)
    }
}
