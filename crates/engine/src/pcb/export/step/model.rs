// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (AddPolygonShapes, AddPadShape, AddHole, AddBarrel, MakeShapes, MakeShapeAsThickSegment, CreatePCB).

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use rayon::prelude::*;

use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::V2;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::setup::Stackup;

use super::cuts::{Cutout, Holes};
use super::zplace::ZPlacement;

const PAD_EXTRA_THICKNESS: f64 = 0.005;

#[derive(Clone)]
pub struct Solid {
    pub cuts: Vec<Arc<Cutout>>,
    pub covered_above: Option<Arc<ShapePolySet>>,
    pub covered_below: Option<Arc<ShapePolySet>>,
    pub polygons: ShapePolySet,
    pub z: f64,
    pub thickness: f64,
}

#[derive(Clone, Copy)]
pub struct Material {
    pub name: &'static str,
    pub color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}

pub struct Part {
    pub material: Material,
    pub triangles: Vec<super::mesh::Triangle>,
}

pub struct PadPoint {
    pub name: String,
    pub position: V2,
    pub z: f64,
    pub outline: Vec<V2>,
}

pub struct Instance {
    pub key: String,
    pub matrix: super::component::Affine,
    pub parts: Rc<Vec<Part>>,
    pub exact: Option<Rc<super::exact::ExactModel>>,
}

pub struct Body {
    pub name: String,
    pub product: String,
    pub label: &'static str,
    pub material: Material,
    pub solids: Vec<Solid>,
    pub parts: Vec<Part>,
    pub instance: Option<Instance>,
}

pub struct LayerSolids {
    layer: PcbLayerId,
    net: String,
    solids: Vec<Solid>,
    warnings: Vec<String>,
}

pub struct StepModel {
    pub pcb_name: String,
    pub stackup: Stackup,
    pub enabled_layers: Lset,
    pub extra_pad_thickness: bool,
    pub max_error: i32,
    pub copper_color: [f32; 3],
    pub pad_color: [f32; 3],
    pub warnings: Vec<String>,
    pub pad_points: Vec<PadPoint>,
    pub fuse_shapes: bool,
    pub(super) board_outlines: Vec<Solid>,
    board_cutouts: ShapePolySet,
    pub(super) board_partial: Vec<Arc<Cutout>>,
    pub(super) copper_partial: Vec<Arc<Cutout>>,
    copper_cutouts: ShapePolySet,
    copper: BTreeMap<String, Vec<Solid>>,
    pub(super) copper_pads: BTreeMap<String, Vec<Solid>>,
    pub(super) copper_vias: BTreeMap<String, Vec<Solid>>,
    front_silk: Vec<Solid>,
    back_silk: Vec<Solid>,
    front_mask: Vec<Solid>,
    back_mask: Vec<Solid>,
}

impl StepModel {
    pub fn new(pcb_name: String, stackup: Stackup, enabled_layers: Lset, extra_pad_thickness: bool, max_error: i32, copper_color: [f32; 3], pad_color: [f32; 3]) -> StepModel {
        StepModel {
            pcb_name,
            stackup,
            enabled_layers,
            extra_pad_thickness,
            max_error,
            copper_color,
            pad_color,
            warnings: Vec::new(),
            pad_points: Vec::new(),
            fuse_shapes: false,
            board_outlines: Vec::new(),
            board_cutouts: ShapePolySet::new(),
            board_partial: Vec::new(),
            copper_partial: Vec::new(),
            copper_cutouts: ShapePolySet::new(),
            copper: BTreeMap::new(),
            copper_pads: BTreeMap::new(),
            copper_vias: BTreeMap::new(),
            front_silk: Vec::new(),
            back_silk: Vec::new(),
            front_mask: Vec::new(),
            back_mask: Vec::new(),
        }
    }

    pub fn z(&self) -> ZPlacement<'_> {
        ZPlacement { stackup: &self.stackup }
    }

    pub fn make_shapes(shapes: &mut Vec<Solid>, polygons: &ShapePolySet, thickness: f64, z: f64) {
        let mut working = polygons.clone();
        working.simplify();
        for polygon in working.cpolygons() {
            if polygon.is_empty() {
                continue;
            }
            shapes.push(Solid { polygons: ShapePolySet::from_polygon(polygon), z, thickness, cuts: Vec::new(), covered_above: None, covered_below: None });
        }
    }

    fn thick_segment(&self, a: V2, b: V2, width: i32, thickness: f64, z: f64) -> Solid {
        let mut polygons = ShapePolySet::new();
        transform_oval_to_polygon(&mut polygons, a, b, width, self.max_error, ErrorLoc::Inside, 0);
        Solid { polygons, z, thickness, cuts: Vec::new(), covered_above: None, covered_below: None }
    }

    pub fn polygon_shapes(&self, polygons: &ShapePolySet, layer: PcbLayerId, net: String) -> LayerSolids {
        let mut built = LayerSolids { layer, net, solids: Vec::new(), warnings: Vec::new() };
        if !polygons.is_empty() && self.enabled_layers.contains(layer) {
            let (z, thickness) = self.z().layer(layer);
            super::wire_check::make_shapes_checked(&mut built.solids, &mut built.warnings, polygons, true, thickness, z);
        }
        built
    }

    pub fn add_polygon_shapes(&mut self, built: LayerSolids) {
        self.warnings.extend(built.warnings);
        let layer = built.layer;
        if layer.is_copper() {
            self.copper.entry(built.net).or_default().extend(built.solids);
        } else if layer == F_SILKS {
            self.front_silk.extend(built.solids);
        } else if layer == B_SILKS {
            self.back_silk.extend(built.solids);
        } else if layer == F_MASK {
            self.front_mask.extend(built.solids);
        } else {
            self.back_mask.extend(built.solids);
        }
    }

    pub fn add_pad_shape(&mut self, pad: &Pad, reference: &str, layer_polygons: &[(PcbLayerId, ShapePolySet)], net: &str, clip: Option<&ShapePolySet>) {
        let mut pad_shapes = Vec::new();
        for (layer, polygons) in layer_polygons {
            let (z, mut thickness) = self.z().layer(*layer);
            if self.extra_pad_thickness {
                if *layer == F_CU {
                    thickness += PAD_EXTRA_THICKNESS;
                } else if *layer == B_CU {
                    thickness -= PAD_EXTRA_THICKNESS;
                }
            }
            super::wire_check::make_shapes_checked(&mut pad_shapes, &mut self.warnings, polygons, true, thickness, z);
            if self.extra_pad_thickness && !polygons.is_empty() {
                let top = z + thickness;
                let mut working = polygons.clone();
                working.simplify();
                let outline = working.cpolygons().iter().find_map(|polygon| polygon.iter().next().map(|chain| chain.cpoints().to_vec())).unwrap_or_default();
                if (*layer == F_CU || *layer == B_CU) && !outline.is_empty() {
                    let side = if *layer == F_CU { 'F' } else { 'B' };
                    let short_net = net.rsplit('/').next().unwrap_or(net);
                    self.pad_points.push(PadPoint { name: format!("Pad_{side}_{reference}_{}_{short_net}", pad.number), position: pad.pos, z: top, outline });
                }
            }
        }
        if pad.attribute == PadAttrib::Pth && pad.is_on_layer(F_CU) && pad.is_on_layer(B_CU) {
            let (front_position, mut front_thickness) = self.z().layer(F_CU);
            let (back_position, mut back_thickness) = self.z().layer(B_CU);
            if self.extra_pad_thickness {
                front_thickness += PAD_EXTRA_THICKNESS;
                back_thickness -= PAD_EXTRA_THICKNESS;
            }
            let top = front_position.max(front_position + front_thickness);
            let bottom = back_position.min(back_position + back_thickness);
            let hole = pad.effective_hole_shape();
            let width = pad.padstack.drill.size.x.min(pad.padstack.drill.size.y);
            let seg = hole.get_seg();
            match clip {
                None => pad_shapes.push(self.thick_segment(seg.a, seg.b, width, top - bottom, bottom)),
                Some(clip) => {
                    let mut hole_polygon = ShapePolySet::new();
                    if seg.a == seg.b {
                        transform_circle_to_polygon(&mut hole_polygon, seg.a, width / 2, self.max_error, ErrorLoc::Outside);
                    } else {
                        transform_oval_to_polygon(&mut hole_polygon, seg.a, seg.b, width, self.max_error, ErrorLoc::Outside, 0);
                    }
                    hole_polygon.clear_arcs();
                    hole_polygon.boolean_intersection(clip);
                    let mut wall = Vec::new();
                    super::wire_check::make_shapes_checked(&mut wall, &mut self.warnings, &hole_polygon, true, top - bottom, bottom);
                    pad_shapes.extend(wall.into_iter().next());
                }
            }
        }
        self.copper_pads.entry(net.to_string()).or_default().extend(pad_shapes);
    }

    pub fn add_hole(&mut self, shape: &ShapeSegment, plating_thickness: i32, cut_copper: bool, cut_body: bool) {
        let board_drill = shape.width();
        let copper_drill = board_drill - plating_thickness * 2;
        if cut_copper {
            transform_oval_to_polygon(&mut self.copper_cutouts, shape.get_seg().a, shape.get_seg().b, copper_drill, self.max_error, ErrorLoc::Inside, 0);
        }
        if cut_body {
            transform_oval_to_polygon(&mut self.board_cutouts, shape.get_seg().a, shape.get_seg().b, board_drill, self.max_error, ErrorLoc::Inside, 0);
        }
    }

    pub fn add_barrel(&mut self, shape: &ShapeSegment, layer_top: PcbLayerId, layer_bottom: PcbLayerId, via: bool, net: &str) {
        let (front_position, front_thickness) = self.z().layer(layer_top);
        let (back_position, back_thickness) = self.z().layer(layer_bottom);
        let top = front_position.max(front_position + front_thickness);
        let bottom = back_position.min(back_position + back_thickness);
        let plating = self.thick_segment(shape.get_seg().a, shape.get_seg().b, shape.width(), top - bottom, bottom);
        let target = if via { &mut self.copper_vias } else { &mut self.copper_pads };
        target.entry(net.to_string()).or_default().push(plating);
    }

    pub fn create_pcb(&mut self, outline: &ShapePolySet, push_board_body: bool, imports: Vec<Body>) -> Vec<Body> {
        let (z, thickness, fallback) = self.z().board_body();
        if let Some(thickness) = fallback {
            self.warnings.push(format!("Board stackup does not define a board thickness; exporting a {thickness:.3} mm board body."));
        }
        super::wire_check::make_shapes_checked(&mut self.board_outlines, &mut self.warnings, outline, false, thickness, z);
        if !self.board_cutouts.is_empty() {
            for solid in &mut self.board_outlines {
                solid.polygons.boolean_subtract(&self.board_cutouts);
            }
        }
        if !self.copper_cutouts.is_empty() {
            let holes = Holes::new(&self.copper_cutouts);
            let solids: Vec<&mut Solid> = self.copper_pads.values_mut().chain(self.copper_vias.values_mut()).flatten().collect();
            solids.into_par_iter().for_each(|solid| holes.subtract_from(&mut solid.polygons));
        }
        self.attach_cuts();
        let materials = Materials::new(self);
        let mut bodies = imports;
        let push_compound = |bodies: &mut Vec<Body>, solids: Vec<Solid>, material: Material, shape_name: &str, label: &'static str, pcb_name: &str| {
            if solids.is_empty() {
                return;
            }
            bodies.push(Body { name: format!("{pcb_name}_{shape_name}"), product: format!("{pcb_name}_{shape_name}"), label, material, solids, parts: Vec::new(), instance: None });
        };
        let flatten = |map: &BTreeMap<String, Vec<Solid>>| map.values().flatten().cloned().collect::<Vec<Solid>>();
        if self.fuse_shapes {
            let mut nets: BTreeMap<&String, Vec<Solid>> = BTreeMap::new();
            for map in [&self.copper, &self.copper_pads, &self.copper_vias] {
                for (net, solids) in map {
                    nets.entry(net).or_default().extend(solids.iter().flat_map(super::cuts::split_into_slabs));
                }
            }
            let fused: Vec<Solid> = nets.values().flat_map(|solids| fuse_solids(&solids.iter().collect::<Vec<_>>())).collect();
            push_compound(&mut bodies, fused, materials.copper, "copper", "Copper", &self.pcb_name);
        } else {
            push_compound(&mut bodies, flatten(&self.copper), materials.copper, "copper", "Copper", &self.pcb_name);
            push_compound(&mut bodies, flatten(&self.copper_pads), materials.pad, "pad", "Pads", &self.pcb_name);
            push_compound(&mut bodies, flatten(&self.copper_vias), materials.copper, "via", "Via", &self.pcb_name);
        }
        push_compound(&mut bodies, self.front_silk.clone(), materials.front_silk, "silkscreen", "Top Silkscreen", &self.pcb_name);
        push_compound(&mut bodies, self.back_silk.clone(), materials.back_silk, "silkscreen", "Bottom Silkscreen", &self.pcb_name);
        push_compound(&mut bodies, self.front_mask.clone(), materials.front_mask, "soldermask", "Top Soldermask", &self.pcb_name);
        push_compound(&mut bodies, self.back_mask.clone(), materials.back_mask, "soldermask", "Bottom Soldermask", &self.pcb_name);
        if push_board_body {
            let count = self.board_outlines.len();
            for (index, solid) in self.board_outlines.iter().enumerate() {
                let suffix = if count > 1 { format!("_{}", index + 1) } else { String::new() };
                bodies.push(Body { name: format!("{}_PCB{suffix}", self.pcb_name), product: format!("{}_PCB{suffix}", self.pcb_name), label: "Body", material: materials.board, solids: vec![solid.clone()], parts: Vec::new(), instance: None });
            }
        }
        bodies
    }
}

struct Materials {
    copper: Material,
    pad: Material,
    front_silk: Material,
    back_silk: Material,
    front_mask: Material,
    back_mask: Material,
    board: Material,
}

impl Materials {
    fn new(model: &StepModel) -> Materials {
        let [copper_r, copper_g, copper_b] = model.copper_color;
        let [pad_r, pad_g, pad_b] = model.pad_color;
        let board_color = [0.42, 0.45, 0.29, 1.0];
        let front_silk_color = [1.0, 1.0, 1.0, 0.9];
        let front_mask_color = [0.08, 0.2, 0.14, 0.83];
        let (mut front_mask, mut back_mask, mut front_silk, mut back_silk, mut board) = (front_mask_color, front_mask_color, front_silk_color, front_silk_color, board_color);
        for item in &model.stackup.items {
            let Some(mut color) = super::colors::color_from_stackup(item.item_type, &item.sublayers[0].color) else { continue };
            if item.layer == F_MASK || item.layer == B_MASK {
                color = super::colors::darken(color, 0.2);
                if item.layer == F_MASK {
                    front_mask = color;
                } else {
                    back_mask = color;
                }
            }
            if item.layer == F_SILKS {
                front_silk = color;
            } else if item.layer == B_SILKS {
                back_silk = color;
            }
            if item.item_type == crate::pcb::setup::StackupItemType::Dielectric && item.type_name == "core" {
                board = color;
            }
        }
        if !model.enabled_layers.contains(F_MASK) && !model.enabled_layers.contains(B_MASK) {
            board = front_mask;
            board[3] = 1.0;
        }
        let material = |name, color, metallic, roughness| Material { name, color, metallic, roughness };
        Materials {
            copper: material("copper", [copper_r, copper_g, copper_b, 1.0], 1.0, 0.4),
            pad: material("pad", [pad_r, pad_g, pad_b, 1.0], 1.0, 0.4),
            front_silk: material("silkscreen", front_silk, 0.0, 0.9),
            back_silk: material("silkscreen", back_silk, 0.0, 0.9),
            front_mask: material("soldermask", front_mask, 0.0, 0.6),
            back_mask: material("soldermask", back_mask, 0.0, 0.6),
            board: material("board", board, 0.0, 0.8),
        }
    }
}

fn fuse_solids(solids: &[&Solid]) -> Vec<Solid> {
    let bounds = |solid: &Solid| (solid.z.min(solid.z + solid.thickness), solid.z.max(solid.z + solid.thickness));
    let mut breaks: Vec<f64> = solids.iter().flat_map(|solid| [bounds(solid).0, bounds(solid).1]).collect();
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let mut slabs: Vec<(f64, f64, ShapePolySet)> = Vec::new();
    for pair in breaks.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        let mut union = ShapePolySet::new();
        for solid in solids {
            let (solid_low, solid_high) = bounds(solid);
            if solid_low <= low + 1e-9 && solid_high >= high - 1e-9 {
                union.boolean_add(&solid.polygons);
            }
        }
        if union.is_empty() {
            continue;
        }
        union.simplify();
        match slabs.last_mut() {
            Some((_, previous_high, previous)) if (*previous_high - low).abs() < 1e-9 && same_polygons(previous, &union) => *previous_high = high,
            _ => slabs.push((low, high, union)),
        }
    }
    let sets: Vec<Arc<ShapePolySet>> = slabs.iter().map(|slab| Arc::new(slab.2.clone())).collect();
    let mut fused = Vec::new();
    for (low, high, polygons) in &slabs {
        let above = slabs.iter().position(|slab| (slab.0 - high).abs() < 1e-9).map(|index| sets[index].clone());
        let below = slabs.iter().position(|slab| (slab.1 - low).abs() < 1e-9).map(|index| sets[index].clone());
        let first = fused.len();
        StepModel::make_shapes(&mut fused, polygons, high - low, *low);
        for solid in &mut fused[first..] {
            solid.covered_above = above.clone();
            solid.covered_below = below.clone();
        }
    }
    fused
}

fn same_polygons(a: &ShapePolySet, b: &ShapePolySet) -> bool {
    let mut left = a.clone();
    left.boolean_xor(b);
    left.is_empty()
}
