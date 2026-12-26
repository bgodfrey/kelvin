// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (AddBackdrill, AddCounterbore, AddCountersink, GetCopperLayerKnockouts) and pcbnew/exporters/step/exporter_step.cpp (isLayerInBackdrillSpan).
// Forced by Kelvin's solid model: a solid is a prism of polygons, so a countersink cone is cut as a stack of short cylinders.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::{Polygon, ShapePolySet};
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::pcb::layer::*;
use crate::pcb::setup::StackupItemType;

use super::model::{Solid, StepModel};

const MARGIN: f64 = 0.001;
const COPPER_MARGIN: f64 = 0.5;
const COUNTERSINK_STEP_MM: f64 = 0.02;
const SAME_Z: f64 = 1e-9;

pub struct Cutout {
    pub polygons: ShapePolySet,
    pub low: f64,
    pub high: f64,
}

pub struct SlabParts {
    pub low: f64,
    pub high: f64,
    pub polygons: ShapePolySet,
    pub top: Option<ShapePolySet>,
    pub bottom: Option<ShapePolySet>,
}

pub fn is_layer_in_backdrill_span(layer: PcbLayerId, start: PcbLayerId, end: PcbLayerId) -> bool {
    if !layer.is_copper() {
        return false;
    }
    if layer == start || layer == end {
        return true;
    }
    let index = |layer: PcbLayerId| -> i32 {
        if layer == F_CU {
            -1
        } else if layer == B_CU {
            MAX_CU_LAYERS
        } else if layer.is_copper() {
            layer.0 - IN1_CU.0
        } else {
            -2
        }
    };
    let layer_index = index(layer);
    if layer_index == -2 {
        return false;
    }
    let (start_index, end_index) = (index(start), index(end));
    layer_index >= start_index.min(end_index) && layer_index <= start_index.max(end_index)
}

pub(super) struct Holes<'a> {
    polygons: &'a [Polygon],
    boxes: Vec<Box2I>,
}

impl<'a> Holes<'a> {
    pub(super) fn new(holes: &'a ShapePolySet) -> Holes<'a> {
        Holes { polygons: holes.cpolygons(), boxes: holes.cpolygons().iter().map(|polygon| polygon[0].bbox(0)).collect() }
    }

    pub(super) fn subtract_from(&self, polygons: &mut ShapePolySet) {
        let targets: Vec<Box2I> = polygons.cpolygons().iter().map(|polygon| polygon[0].bbox(0)).collect();
        let mut near = ShapePolySet::new();
        for (polygon, area) in self.polygons.iter().zip(&self.boxes) {
            if targets.iter().any(|target| target.intersects(area)) {
                near.append_set(&ShapePolySet::from_polygon(polygon));
            }
        }
        polygons.boolean_subtract(&near);
    }
}

fn same_polygons(a: &ShapePolySet, b: &ShapePolySet) -> bool {
    let mut left = a.clone();
    left.boolean_xor(b);
    left.is_empty()
}

pub fn slab_parts(solid: &Solid) -> Vec<SlabParts> {
    let (low, high) = (solid.z.min(solid.z + solid.thickness), solid.z.max(solid.z + solid.thickness));
    if solid.cuts.is_empty() {
        let exposed = |covered: &Option<Arc<ShapePolySet>>| {
            covered.as_ref().map(|covered| {
                let mut polygons = solid.polygons.clone();
                polygons.boolean_subtract(covered);
                polygons
            })
        };
        return vec![SlabParts { low, high, polygons: solid.polygons.clone(), top: exposed(&solid.covered_above), bottom: exposed(&solid.covered_below) }];
    }
    let mut breaks = vec![low, high];
    for cut in &solid.cuts {
        breaks.extend([cut.low, cut.high].into_iter().filter(|&z| z > low + SAME_Z && z < high - SAME_Z));
    }
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|a, b| (*a - *b).abs() < SAME_Z);
    let mut slabs: Vec<SlabParts> = Vec::new();
    for pair in breaks.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let mut covering = ShapePolySet::new();
        for cut in solid.cuts.iter().filter(|cut| cut.low <= from + SAME_Z && cut.high >= to - SAME_Z) {
            covering.append_set(&cut.polygons);
        }
        let mut polygons = solid.polygons.clone();
        if !covering.is_empty() {
            polygons.boolean_subtract(&covering);
        }
        if polygons.is_empty() {
            continue;
        }
        match slabs.last_mut() {
            Some(previous) if (previous.high - from).abs() < SAME_Z && same_polygons(&previous.polygons, &polygons) => previous.high = to,
            _ => slabs.push(SlabParts { low: from, high: to, polygons, top: None, bottom: None }),
        }
    }
    for index in 0..slabs.len() {
        if let Some(next) = slabs.get(index + 1).filter(|next| (next.low - slabs[index].high).abs() < SAME_Z) {
            let mut exposed = slabs[index].polygons.clone();
            exposed.boolean_subtract(&next.polygons);
            let mut buried = next.polygons.clone();
            buried.boolean_subtract(&slabs[index].polygons);
            slabs[index].top = Some(exposed);
            slabs[index + 1].bottom = Some(buried);
        }
    }
    slabs
}

impl StepModel {
    fn push_cutout(&mut self, polygons: ShapePolySet, low: f64, high: f64, board: bool, copper: bool) {
        if polygons.is_empty() {
            return;
        }
        let cutout = Arc::new(Cutout { polygons, low, high });
        if board {
            self.board_partial.push(cutout.clone());
        }
        if copper {
            self.copper_partial.push(cutout);
        }
    }

    fn outer_surfaces(&self) -> (f64, f64) {
        let (front_position, front_thickness) = self.z().layer(F_CU);
        let (back_position, back_thickness) = self.z().layer(B_CU);
        (front_position.max(front_position + front_thickness), back_position.min(back_position + back_thickness))
    }

    pub fn add_backdrill(&mut self, shape: &ShapeSegment, start: PcbLayerId, end: PcbLayerId) {
        let (start_position, start_thickness) = self.z().layer(start);
        let (end_position, end_thickness) = self.z().layer(end);
        let mut top = [start_position, start_position + start_thickness, end_position, end_position + end_thickness].into_iter().fold(f64::MIN, f64::max);
        let mut bottom = [start_position, start_position + start_thickness, end_position, end_position + end_thickness].into_iter().fold(f64::MAX, f64::min);
        if start == F_CU || end == F_CU {
            top += COPPER_MARGIN;
        }
        if start == B_CU || end == B_CU {
            bottom -= COPPER_MARGIN;
        }
        let mut polygons = ShapePolySet::new();
        transform_oval_to_polygon(&mut polygons, shape.get_seg().a, shape.get_seg().b, shape.width(), self.max_error, ErrorLoc::Inside, 0);
        self.push_cutout(polygons, bottom - MARGIN, top + MARGIN, true, true);
    }

    pub fn add_counterbore(&mut self, position: V2, diameter: i32, depth: i32, front: bool) {
        if diameter <= 0 || depth <= 0 {
            return;
        }
        let (top_outer, bottom_outer) = self.outer_surfaces();
        let depth_mm = f64::from(depth) / 1e6;
        let (low, high) = if front {
            (top_outer - depth_mm - MARGIN, top_outer + COPPER_MARGIN + MARGIN)
        } else {
            (bottom_outer - COPPER_MARGIN - MARGIN, bottom_outer + depth_mm + MARGIN)
        };
        let mut polygons = ShapePolySet::new();
        transform_circle_to_polygon(&mut polygons, position, diameter / 2, self.max_error, ErrorLoc::Inside);
        self.push_cutout(polygons, low, high, true, true);
    }

    pub fn add_countersink(&mut self, position: V2, diameter: i32, depth: i32, angle: i32, front: bool) {
        if diameter <= 0 || angle <= 0 {
            return;
        }
        let (top_outer, bottom_outer) = self.outer_surfaces();
        let radius = f64::from(diameter) / 2e6;
        let half_angle = (f64::from(angle) / 10.0).to_radians() / 2.0;
        let depth_mm = if depth <= 0 { radius / half_angle.tan() } else { f64::from(depth) / 1e6 };
        let bottom_radius = (radius - depth_mm * half_angle.tan()).max(0.0);
        let height = depth_mm + COPPER_MARGIN + MARGIN;
        let top_radius = radius + (COPPER_MARGIN + MARGIN) * half_angle.tan();
        let (z0, deep_radius, surface_radius) = if front { (top_outer - depth_mm - MARGIN, bottom_radius, top_radius) } else { (bottom_outer - COPPER_MARGIN - MARGIN, bottom_radius, top_radius) };
        let steps = (((surface_radius - deep_radius) / COUNTERSINK_STEP_MM).ceil() as usize).clamp(1, 400);
        for step in 0..steps {
            let (from, to) = (step as f64 / steps as f64, (step + 1) as f64 / steps as f64);
            let (low, high) = (z0 + height * from, z0 + height * to);
            let fraction = (from + to) / 2.0;
            let slab_radius = if front { deep_radius + (surface_radius - deep_radius) * fraction } else { surface_radius - (surface_radius - deep_radius) * fraction };
            let mut polygons = ShapePolySet::new();
            transform_circle_to_polygon(&mut polygons, position, (slab_radius * 1e6).round() as i32, self.max_error, ErrorLoc::Inside);
            self.push_cutout(polygons, low, high, true, true);
        }
    }

    pub fn copper_layer_knockouts(&self, diameter: i32, depth: i32, angle: i32, front: bool) -> BTreeMap<i32, i32> {
        let mut knockouts = BTreeMap::new();
        let (top_outer, bottom_outer) = self.outer_surfaces();
        let radius = f64::from(diameter) / 2e6;
        let mut half_angle = 0.0;
        let depth_mm = if angle > 0 {
            half_angle = (f64::from(angle) / 10.0).to_radians() / 2.0;
            if depth <= 0 { radius / half_angle.tan() } else { f64::from(depth) / 1e6 }
        } else {
            f64::from(depth) / 1e6
        };
        let (feature_top, feature_bottom) = if front { (top_outer, top_outer - depth_mm) } else { (bottom_outer + depth_mm, bottom_outer) };
        for item in &self.stackup.items {
            if item.item_type != StackupItemType::Copper {
                continue;
            }
            let (position, thickness) = self.z().layer(item.layer);
            let (layer_top, layer_bottom) = (position.max(position + thickness), position.min(position + thickness));
            if !(layer_top >= feature_bottom && layer_bottom <= feature_top) {
                continue;
            }
            let knockout = if angle > 0 {
                let surface = if front { layer_top } else { layer_bottom };
                let distance = if front { top_outer - surface } else { surface - bottom_outer };
                let radius_at_layer = radius - distance * half_angle.tan();
                if radius_at_layer <= 0.0 {
                    continue;
                }
                (radius_at_layer * 2.0 * 1e6).round() as i32
            } else {
                diameter
            };
            knockouts.insert(item.layer.0, knockout);
        }
        knockouts
    }

    pub fn attach_cuts(&mut self) {
        let attach = |solids: &mut [Solid], cutouts: &[Arc<Cutout>]| {
            for solid in solids.iter_mut().filter(|solid| solid.thickness != 0.0) {
                let (low, high) = (solid.z.min(solid.z + solid.thickness), solid.z.max(solid.z + solid.thickness));
                let area = solid.polygons.bbox(0);
                solid.cuts = cutouts.iter().filter(|cut| cut.high > low && cut.low < high && cut.polygons.bbox(0).intersects(&area)).cloned().collect();
            }
        };
        if !self.board_partial.is_empty() {
            attach(&mut self.board_outlines, &self.board_partial);
        }
        if !self.copper_partial.is_empty() {
            for solids in self.copper_pads.values_mut().chain(self.copper_vias.values_mut()) {
                attach(solids, &self.copper_partial);
            }
        }
    }
}

pub fn split_into_slabs(solid: &Solid) -> Vec<Solid> {
    if solid.cuts.is_empty() {
        return vec![solid.clone()];
    }
    slab_parts(solid).into_iter().map(|slab| Solid { polygons: slab.polygons, z: slab.low, thickness: slab.high - slab.low, cuts: Vec::new(), covered_above: None, covered_below: None }).collect()
}
