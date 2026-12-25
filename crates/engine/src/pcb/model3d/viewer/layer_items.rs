// Port of KiCad 10.0.8 3d-viewer/3d_canvas/create_layer_items.cpp.

use std::collections::BTreeMap;

use rayon::prelude::*;

use crate::geom::convert_basic_shapes_to_polygon::{
 transform_circle_to_polygon, transform_oval_to_polygon, transform_ring_to_polygon,
};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::footprint_hull::transform_hole_to_polygon;
use crate::pcb::export::vrml::layer_contours::transform_pads_to_poly_set;
use crate::pcb::export::{Reporter, Severity};
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_polygons::pad_effective_polygon;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::plot::brditems_textbox::textbox_text_to_poly_set;
use crate::pcb::plot::layer_outlines::track_to_polygon;
use crate::pcb::shape_hatch::transform_shape_to_poly_set;
use crate::pcb::table_geom::draw_borders;
use crate::pcb::textbox::TextBox;
use crate::pcb::padstack::PadShape;
use crate::pcb::text::FieldId;
use crate::pcb::text_polygons::text_to_poly_set;
use crate::pcb::text_vars::{table_cell_shown_text, textbox_shown_text};
use crate::pcb::track::{BoardTrack, ViaType};
use crate::pcb::track_geom::is_solder_mask_layer;
use crate::pcb::units::ki_round;
use crate::settings::layer_ids::{
    LAYER_3D_SOLDERMASK_BOTTOM, LAYER_3D_SOLDERMASK_TOP, LAYER_FP_REFERENCES, LAYER_FP_TEXT, LAYER_FP_VALUES,
};

use super::board_adapter::{BoardAdapter, DimensionShape, LayerFlags};
use super::board_item_ref::{BoardItemRef, ItemRuns};
use super::brd_items::has_hole;
use super::object_2d::{convert_polygon_to_triangles, Object2d};
use super::post_machining::ViaCenter;
use super::ViewerError;

#[derive(Debug, Clone, Default)]
pub struct Layers {
    pub layer_map: BTreeMap<PcbLayerId, Vec<Object2d>>,
    pub layer_hole_map: BTreeMap<PcbLayerId, Vec<Object2d>>,
    pub layer_item_runs: BTreeMap<PcbLayerId, ItemRuns>,
    pub layers_poly: BTreeMap<PcbLayerId, ShapePolySet>,
    pub layer_hole_od_polys: BTreeMap<PcbLayerId, ShapePolySet>,
    pub layer_hole_id_polys: BTreeMap<PcbLayerId, ShapePolySet>,
    pub th_od_polys: ShapePolySet,
    pub npth_od_polys: ShapePolySet,
    pub via_th_od_polys: ShapePolySet,
    pub via_annuli_polys: ShapePolySet,
    pub front_counterbore_polys: ShapePolySet,
    pub back_counterbore_polys: ShapePolySet,
    pub front_countersink_polys: ShapePolySet,
    pub back_countersink_polys: ShapePolySet,
    pub backdrill_polys: ShapePolySet,
    pub tertiary_drill_polys: ShapePolySet,
    pub front_counterbore_cutouts: Vec<Object2d>,
    pub back_counterbore_cutouts: Vec<Object2d>,
    pub front_countersink_cutouts: Vec<Object2d>,
    pub back_countersink_cutouts: Vec<Object2d>,
    pub backdrill_cutouts: Vec<Object2d>,
    pub tertiary_drill_cutouts: Vec<Object2d>,
    pub th_ods: Vec<Object2d>,
    pub th_ids: Vec<Object2d>,
    pub via_annuli: Vec<Object2d>,
    pub via_th_ods: Vec<Object2d>,
    pub plated_pads_front: Option<Vec<Object2d>>,
    pub plated_pads_back: Option<Vec<Object2d>>,
    pub offboard_pads_front: Option<Vec<Object2d>>,
    pub offboard_pads_back: Option<Vec<Object2d>>,
    pub front_plated_copper_polys: Option<ShapePolySet>,
    pub back_plated_copper_polys: Option<ShapePolySet>,
    pub track_count: u32,
    pub average_track_width: f32,
    pub via_count: u32,
    pub average_via_hole_diameter: f32,
    pub hole_count: u32,
    pub average_hole_diameter: f32,
}

fn tech_layer_list() -> Vec<PcbLayerId> {
    let mut layers = vec![B_ADHES, F_ADHES, B_PASTE, F_PASTE, B_SILKS, F_SILKS, B_MASK, F_MASK, DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER];
    layers.extend((0..45).map(|i| PcbLayerId(USER_1.0 + 2 * i)));
    layers
}

fn is_external_copper_layer(layer: PcbLayerId) -> bool {
    layer == F_CU || layer == B_CU
}

impl BoardAdapter {
    pub(super) fn track_is_on_layer(&self, track: &BoardTrack, layer: PcbLayerId) -> bool {
        match track {
            BoardTrack::Via(via) => via.is_on_layer(layer, &self.board),
            BoardTrack::Track(track) => track.is_on_layer(layer),
        }
    }

    pub(super) fn via_flash_layer(&self, index: usize, layer: PcbLayerId) -> bool {
        self.connectivity.flash_layer(&self.board, ItemRef::Track(index as u32), layer)
    }

    pub(super) fn track_to_polygon(&self, track: &BoardTrack, buffer: &mut ShapePolySet, layer: PcbLayerId, clearance: i32) {
        track_to_polygon(&self.board, track, buffer, layer, clearance, self.max_error(), ErrorLoc::Inside);
    }

    fn transform_fp_shapes_to_poly_set(&self, footprint: &Footprint, layer: PcbLayerId, buffer: &mut ShapePolySet) -> Result<(), ViewerError> {
        let max_error = self.max_error();
        for item in &footprint.drawings {
            match item {
                Drawing::Shape(shape) if shape.layer_set().contains(layer) => {
                    let mut margin = 0;
                    if is_solder_mask_layer(layer) && shape.has_solder_mask {
                        margin = shape.local_solder_mask_margin.unwrap_or(self.board.design.solder_mask_expansion);
                        if margin < 0 && !shape.base.is_solid_fill() {
                            margin = margin.max(-shape.base.width() / 2);
                        }
                    }
                    transform_shape_to_poly_set(&self.board, shape, Some(footprint), buffer, margin, max_error, ErrorLoc::Inside);
                }
                Drawing::Barcode(barcode) if barcode.layer == layer => {
                    barcode.transform_shape_to_polygon(&self.board, Some(footprint), buffer, layer, 0, max_error, ErrorLoc::Inside)
                }
                Drawing::Dimension(dimension) if item.layer() == layer => {
                    for shape in self.dimension_shapes_of(dimension, Some(footprint)) {
                        match shape {
                            DimensionShape::Circle(center, radius) => {
                                transform_circle_to_polygon(buffer, center, radius + dimension.line_thickness / 2, max_error, ErrorLoc::Inside)
                            }
                            DimensionShape::Segment(a, b) => {
                                transform_oval_to_polygon(buffer, a, b, dimension.line_thickness, max_error, ErrorLoc::Inside, 0)
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn transform_fp_text_to_poly_set(
        &self,
        footprint: &Footprint,
        layer: PcbLayerId,
        flags: &LayerFlags,
        buffer: &mut ShapePolySet,
    ) -> Result<(), ViewerError> {
        let max_error = self.max_error();
        for item in &footprint.drawings {
            match item {
                Drawing::Text(text) => {
                    if !flags.test(LAYER_FP_TEXT) {
                        continue;
                    }
                    if text.base.text == "${REFERENCE}" && !flags.test(LAYER_FP_REFERENCES) {
                        continue;
                    }
                    if text.base.text == "${VALUE}" && !flags.test(LAYER_FP_VALUES) {
                        continue;
                    }
                    if text.layer == layer {
                        text_to_poly_set(&self.board, Some(footprint), text, text.knockout, buffer, 0, max_error, ErrorLoc::Inside);
                    }
                }
                Drawing::TextBox(textbox) if textbox.layer == layer => self.textbox_to_poly_set(textbox, Some(footprint), buffer),
                _ => {}
            }
        }
        for field in &footprint.fields {
            if !flags.test(LAYER_FP_TEXT) {
                continue;
            }
            if field.id == FieldId::Reference && !flags.test(LAYER_FP_REFERENCES) {
                continue;
            }
            if field.id == FieldId::Value && !flags.test(LAYER_FP_VALUES) {
                continue;
            }
            if field.text.layer == layer && field.text.base.visible {
                text_to_poly_set(&self.board, Some(footprint), &field.text, field.text.knockout, buffer, 0, max_error, ErrorLoc::Inside);
            }
        }
        Ok(())
    }

    pub(super) fn footprint_contours(&self, fp_index: usize, layer: PcbLayerId, flags: &LayerFlags, buffer: &mut ShapePolySet) -> Result<(), ViewerError> {
        let footprint = &self.board.footprints[fp_index];
        transform_pads_to_poly_set(&self.board, &self.connectivity, fp_index, buffer, layer, self.max_error(), ErrorLoc::Inside);
        self.transform_fp_text_to_poly_set(footprint, layer, flags, buffer)?;
        self.transform_fp_shapes_to_poly_set(footprint, layer, buffer)
    }

    fn textbox_to_poly_set(&self, textbox: &TextBox, footprint: Option<&Footprint>, buffer: &mut ShapePolySet) {
        let max_error = self.max_error();
        if textbox.border_enabled {
            textbox.shape.transform_shape_to_polygon(buffer, 0, max_error, ErrorLoc::Inside, false);
        }
        let shown = textbox_shown_text(&self.board, footprint, textbox, 0);
        buffer.append_set(&textbox_text_to_poly_set(&self.board, textbox, &shown, max_error));
    }

    pub(super) fn drawing_contours(
        &self,
        item: &Drawing,
        layer: PcbLayerId,
        margin: i32,
        barcode_error: i32,
        buffer: &mut ShapePolySet,
    ) -> Result<(), ViewerError> {
        let max_error = self.max_error();
        match item {
            Drawing::Shape(shape) => {
                transform_shape_to_poly_set(&self.board, shape, None, buffer, margin, max_error, ErrorLoc::Inside);
            }
            Drawing::Text(text) => text_to_poly_set(&self.board, None, text, text.knockout, buffer, 0, max_error, ErrorLoc::Inside),
            Drawing::Barcode(barcode) => {
                barcode.transform_shape_to_polygon(&self.board, None, buffer, layer, 0, barcode_error, ErrorLoc::Inside)
            }
            Drawing::TextBox(textbox) => self.textbox_to_poly_set(textbox, None, buffer),
            Drawing::Table(table) => {
                for (index, cell) in table.cells.iter().enumerate() {
                    let shown = table_cell_shown_text(&self.board, None, table, index, 0);
                    buffer.append_set(&textbox_text_to_poly_set(&self.board, &cell.textbox, &shown, max_error));
                }
                for (a, b, line) in draw_borders(&self.board, table) {
                    transform_oval_to_polygon(buffer, a, b, line.width, max_error, ErrorLoc::Inside, 0);
                }
            }
            Drawing::Dimension(dimension) => {
                text_to_poly_set(&self.board, None, &dimension.text, dimension.text.knockout, buffer, 0, max_error, ErrorLoc::Inside);
                for shape in self.dimension_shapes_of(dimension, None) {
                    match shape {
                        DimensionShape::Circle(center, radius) => transform_circle_to_polygon(buffer, center, radius, max_error, ErrorLoc::Inside),
                        DimensionShape::Segment(a, b) => transform_oval_to_polygon(buffer, a, b, 0, max_error, ErrorLoc::Inside, 0),
                    }
                }
            }
            Drawing::Target(_) | Drawing::ReferenceImage(_) => {}
        }
        Ok(())
    }

    fn add_drawing(&self, item: &Drawing, container: &mut Vec<Object2d>, layer: PcbLayerId) -> Result<(), ViewerError> {
        match item {
            Drawing::Shape(shape) => self.add_shape(shape, container, layer, None),
            Drawing::Text(text) => self.add_text(text, None, container),
            Drawing::Barcode(barcode) => {
                let mut shape = ShapePolySet::new();
                barcode.transform_shape_to_polygon(&self.board, None, &mut shape, barcode.layer, 0, 0, ErrorLoc::Inside);
                shape.simplify();
                convert_polygon_to_triangles(&mut shape, container, self.biu_to_3d_units as f32);
            }
            Drawing::TextBox(textbox) => self.add_text_box(textbox, None, container),
            Drawing::Table(table) => self.add_table(table, None, container),
            Drawing::Dimension(dimension) => self.add_dimension(dimension, None, container),
            Drawing::Target(_) | Drawing::ReferenceImage(_) => {}
        }
        Ok(())
    }

    pub(super) fn drawing_is_on_layer(&self, index: usize, layer: PcbLayerId) -> bool {
        ItemId::Drawing(index as u32).is_on_layer(&self.board, layer)
    }

    fn build_pad_outline_as_polygon(&self, pad: &Pad, layer: PcbLayerId, buffer: &mut ShapePolySet, width: i32) {
        let max_error = self.max_error();
        if pad.shape(layer) == PadShape::Circle {
            transform_ring_to_polygon(buffer, pad.shape_pos(layer), pad.size(layer).x / 2, width, max_error, ErrorLoc::Inside);
        } else {
            let path = pad_effective_polygon(pad, layer, max_error, ErrorLoc::Inside);
            let path = path.coutline(0);
            for ii in 0..path.point_count() {
                transform_oval_to_polygon(buffer, path.cpoint(ii), path.cpoint(ii + 1), width, max_error, ErrorLoc::Inside, 0);
            }
        }
    }

    pub(super) fn tech_layer_polygon(&self, layer: PcbLayerId, visibility_flags: &LayerFlags) -> Result<ShapePolySet, ViewerError> {
        let max_error = self.max_error();
        let silk_line_width = self.silk_line_width;
        let mut layer_poly = ShapePolySet::new();
        for (index, item) in self.board.drawings.iter().enumerate() {
            if !self.drawing_is_on_layer(index, layer) {
                continue;
            }
            let margin = match item {
                Drawing::Shape(shape) if is_solder_mask_layer(layer) && shape.has_solder_mask => {
                    let mut margin = shape.local_solder_mask_margin.unwrap_or(self.board.design.solder_mask_expansion);
                    if margin < 0 && !shape.base.is_solid_fill() {
                        margin = margin.max(-shape.base.width() / 2);
                    }
                    margin
                }
                _ => 0,
            };
            match item {
                Drawing::Shape(_) | Drawing::Text(_) | Drawing::Barcode(_) | Drawing::TextBox(_) | Drawing::Table(_) => {
                    self.drawing_contours(item, layer, margin, 0, &mut layer_poly)?
                }
                _ => {}
            }
        }
        if layer == F_MASK || layer == B_MASK {
            let mask_expansion = self.board.design.solder_mask_expansion;
            for (index, track) in self.board.tracks.iter().enumerate() {
                match track {
                    BoardTrack::Via(via) => {
                        if self.via_flash_layer(index, layer) && !via.is_tented(layer, &self.board) {
                            self.track_to_polygon(track, &mut layer_poly, layer, mask_expansion);
                        }
                    }
                    BoardTrack::Track(t) => {
                        if t.has_solder_mask {
                            self.track_to_polygon(track, &mut layer_poly, layer, mask_expansion);
                        }
                    }
                }
            }
        }
        for (fp_index, footprint) in self.board.footprints.iter().enumerate() {
            if layer == F_SILKS || layer == B_SILKS {
                for pad in &footprint.pads {
                    if pad.is_on_layer(layer) {
                        self.build_pad_outline_as_polygon(pad, layer, &mut layer_poly, silk_line_width);
                    }
                }
            } else {
                transform_pads_to_poly_set(&self.board, &self.connectivity, fp_index, &mut layer_poly, layer, max_error, ErrorLoc::Inside);
            }
            self.transform_fp_text_to_poly_set(footprint, layer, visibility_flags, &mut layer_poly)?;
            self.transform_fp_shapes_to_poly_set(footprint, layer, &mut layer_poly)?;
        }
        if self.cfg.render_show_zones || layer == F_MASK || layer == B_MASK {
            for zone in &self.board.zones {
                if zone.layers.contains(layer) {
                    layer_poly.append_set(&zone.fill_poly_set(layer));
                }
            }
        }
        layer_poly.simplify();
        Ok(layer_poly)
    }

    pub fn tech_layer_objects(&self, layers: &[PcbLayerId], flags: &LayerFlags) -> Result<BTreeMap<PcbLayerId, Vec<Object2d>>, ViewerError> {
        layers
            .par_iter()
            .filter(|&&layer| self.is_3d_layer_enabled(layer, flags))
            .map(|&layer| {
                let mut container = Vec::new();
                self.add_tech_layer_items(layer, flags, &mut container, &mut ItemRuns::default())?;
                Ok((layer, container))
            })
            .collect()
    }

    fn add_tech_layer_items(&self, layer: PcbLayerId, flags: &LayerFlags, container: &mut Vec<Object2d>, runs: &mut ItemRuns) -> Result<(), ViewerError> {
        for (index, item) in self.board.drawings.iter().enumerate() {
            if self.drawing_is_on_layer(index, layer) {
                runs.mark(container.len(), BoardItemRef::Other);
                self.add_drawing(item, container, layer)?;
            }
        }
        if is_solder_mask_layer(layer) {
            for (index, track) in self.board.tracks.iter().enumerate() {
                if !self.track_is_on_layer(track, layer) {
                    continue;
                }
                let copper_layer = if layer == F_MASK { F_CU } else { B_CU };
                let mask_expansion = match track {
                    BoardTrack::Via(_) if !self.via_flash_layer(index, copper_layer) => continue,
                    BoardTrack::Via(via) => {
                        let margin = self.board.design.solder_mask_expansion;
                        if margin < 0 { margin.max(-via.width(F_CU) / 2) } else { margin }
                    }
                    BoardTrack::Track(t) => t.solder_mask_expansion(&self.board),
                };
                runs.mark(container.len(), BoardItemRef::Track(index as u32));
                self.create_track_with_margin(track, container, layer, mask_expansion);
            }
        }
        for (fp_index, footprint) in self.board.footprints.iter().enumerate() {
            if layer == F_SILKS || layer == B_SILKS {
                for (pad_index, pad) in footprint.pads.iter().enumerate() {
                    if pad.is_on_layer(layer) {
                        runs.mark(container.len(), BoardItemRef::Pad { footprint: fp_index as u32, pad: pad_index as u32 });
                        self.build_pad_outline_as_segments(pad, layer, container, self.silk_line_width);
                    }
                }
            } else {
                self.add_pads(fp_index, container, layer, runs);
            }
            self.add_footprint_shapes(fp_index, container, layer, flags, runs)?;
        }
        if self.cfg.render_show_zones {
            for (zone_index, zone) in self.board.zones.iter().enumerate() {
                if zone.layers.contains(layer) {
                    runs.mark(container.len(), BoardItemRef::Zone(zone_index as u32));
                    self.add_solid_areas_shapes(zone, container, layer);
                }
            }
        }
        Ok(())
    }

    pub fn create_layers(&mut self, footprint_bbox: &dyn Fn(usize) -> crate::geom::box2::Box2I, status: &mut Reporter) -> Result<(), ViewerError> {
        status.report("Create tracks and vias", Severity::Info);
        let mut layers = Layers::default();
        let visibility_flags = self.visible_layers();
        let opengl_thickness = self.cfg.render_opengl_copper_thickness && self.cfg.render_engine == 0;
        let differentiate = self.differentiate_plated_copper();
        let biu = self.biu_to_3d_units;
        let max_error = self.max_error();
        let plating = self.hole_plating_thickness();

        let mut track_list: Vec<(usize, &BoardTrack)> = Vec::new();
        for (index, track) in self.board.tracks.iter().enumerate() {
            if let BoardTrack::Track(t) = track {
                if !self.is_3d_layer_enabled(t.layer, &visibility_flags) {
                    continue;
                }
            }
            track_list.push((index, track));
            match track {
                BoardTrack::Via(via) => {
                    layers.via_count += 1;
                    let drill = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
                    layers.average_via_hole_diameter += (f64::from(drill) * biu) as f32;
                }
                BoardTrack::Track(t) => {
                    layers.track_count += 1;
                    layers.average_track_width += (f64::from(t.width) * biu) as f32;
                }
            }
        }
        if layers.track_count > 0 {
            layers.average_track_width /= layers.track_count as f32;
        }
        if layers.via_count > 0 {
            layers.average_via_hole_diameter /= layers.via_count as f32;
        }

        let mut layer_ids = Vec::new();
        for layer in Lset::all_cu_mask(self.copper_layers_count).cu_stack() {
            if !self.is_3d_layer_enabled(layer, &visibility_flags) {
                continue;
            }
            layer_ids.push(layer);
            layers.layer_map.insert(layer, Vec::new());
            if opengl_thickness {
                layers.layers_poly.insert(layer, ShapePolySet::new());
            }
        }
        if differentiate {
            layers.front_plated_copper_polys = Some(ShapePolySet::new());
            layers.back_plated_copper_polys = Some(ShapePolySet::new());
            layers.plated_pads_front = Some(Vec::new());
            layers.plated_pads_back = Some(Vec::new());
        }
        if self.cfg.render_opengl_show_off_board_silk {
            layers.offboard_pads_front = Some(Vec::new());
            layers.offboard_pads_back = Some(Vec::new());
        }

        for &layer in &layer_ids {
            let mut container = std::mem::take(layers.layer_map.get_mut(&layer).expect("a copper layer container"));
            let mut runs = ItemRuns::default();
            for &(index, track) in &track_list {
                if !self.track_is_on_layer(track, layer) {
                    continue;
                }
                if matches!(track, BoardTrack::Via(_)) && !self.via_flash_layer(index, layer) {
                    continue;
                }
                runs.mark(container.len(), BoardItemRef::Track(index as u32));
                self.create_track_with_margin(track, &mut container, layer, 0);
            }
            layers.layer_map.insert(layer, container);
            layers.layer_item_runs.insert(layer, runs);
        }

        let mut front_plated = layers.front_plated_copper_polys.take();
        let mut back_plated = layers.back_plated_copper_polys.take();
        let plated_tracks = |polys: &mut Option<ShapePolySet>, layer: PcbLayerId| {
            if !differentiate || !layer_ids.contains(&layer) {
                return;
            }
            let polys = polys.as_mut().expect("plated polygons");
            for &(_, track) in &track_list {
                if self.track_is_on_layer(track, layer) {
                    self.track_to_polygon(track, polys, layer, 0);
                }
            }
        };
        rayon::join(
            || rayon::join(|| plated_tracks(&mut front_plated, F_CU), || plated_tracks(&mut back_plated, B_CU)),
            || {
                for &layer in &layer_ids {
                    let mut hole_container = layers.layer_hole_map.remove(&layer).unwrap_or_default();
                    for &(_, track) in &track_list {
                        if !self.track_is_on_layer(track, layer) {
                            continue;
                        }
                        if let BoardTrack::Via(via) = track {
                            let holediameter = f64::from(via.drill_value(&self.board.legacy, self.board.net_name(via.net))) * biu;
                            let viasize = f64::from(via.width(layer)) * biu;
                            let plating_3du = f64::from(plating) * biu;
                            let thickness = (plating_3du / 2.0) as f32;
                            let hole_inner_radius = (holediameter / 2.0) as f32;
                            let ring_radius = (viasize / 2.0) as f32;
                            let via_center = [(f64::from(via.pos.x) * biu) as f32, (-f64::from(via.pos.y) * biu) as f32];
                            if via.via_type != ViaType::Through {
                                hole_container.push(Object2d::FilledCircle { center: via_center, radius: hole_inner_radius + thickness });
                            } else if layer == layer_ids[0] {
                                let capped = via.padstack.drill.is_capped == Some(true);
                                if !capped || !is_external_copper_layer(layer) {
                                    layers.th_ods.push(Object2d::FilledCircle { center: via_center, radius: hole_inner_radius + thickness });
                                    layers.via_th_ods.push(Object2d::FilledCircle { center: via_center, radius: hole_inner_radius + thickness });
                                }
                                if self.cfg.render_clip_silk_on_via_annulus && ring_radius > 0.0 {
                                    layers.via_annuli.push(Object2d::FilledCircle { center: via_center, radius: ring_radius });
                                }
                                if hole_inner_radius > 0.0 {
                                    layers.th_ids.push(Object2d::FilledCircle { center: via_center, radius: hole_inner_radius });
                                }
                            }
                            let at = ViaCenter { center: via_center, hole_inner_radius, thickness };
                            self.via_cutouts(&mut layers, &mut hole_container, via, layer, &layer_ids, &at);
                        }
                    }
                    layers.layer_hole_map.insert(layer, hole_container);
                }
            },
        );
        layers.front_plated_copper_polys = front_plated;
        layers.back_plated_copper_polys = back_plated;

        for &layer in &layer_ids {
            let mut outer = layers.layer_hole_od_polys.remove(&layer).unwrap_or_default();
            let mut inner = layers.layer_hole_id_polys.remove(&layer).unwrap_or_default();
            for &(_, track) in &track_list {
                if !self.track_is_on_layer(track, layer) {
                    continue;
                }
                let BoardTrack::Via(via) = track else { continue };
                let holediameter = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
                let hole_outer_radius = holediameter / 2 + plating;
                if via.via_type != ViaType::Through {
                    transform_circle_to_polygon(&mut outer, via.pos, hole_outer_radius, max_error, ErrorLoc::Inside);
                    transform_circle_to_polygon(&mut inner, via.pos, holediameter / 2, max_error, ErrorLoc::Inside);
                } else if layer == layer_ids[0] {
                    let hole_outer_ring_radius = ki_round(f64::from(via.width(layer)) / 2.0);
                    transform_circle_to_polygon(&mut layers.th_od_polys, via.pos, hole_outer_radius, max_error, ErrorLoc::Inside);
                    transform_circle_to_polygon(&mut layers.via_th_od_polys, via.pos, hole_outer_radius, max_error, ErrorLoc::Inside);
                    if self.cfg.render_clip_silk_on_via_annulus {
                        transform_circle_to_polygon(&mut layers.via_annuli_polys, via.pos, hole_outer_ring_radius, max_error, ErrorLoc::Inside);
                    }
                }
                self.via_polygons(&mut layers, &mut outer, &mut inner, via, layer, holediameter, hole_outer_radius);
            }
            layers.layer_hole_od_polys.insert(layer, outer);
            layers.layer_hole_id_polys.insert(layer, inner);
        }

        if opengl_thickness {
            for &layer in &layer_ids {
                let mut layer_poly = layers.layers_poly.remove(&layer).expect("a copper layer polygon");
                for &(index, track) in &track_list {
                    if !self.track_is_on_layer(track, layer) {
                        continue;
                    }
                    if matches!(track, BoardTrack::Via(_)) && !self.via_flash_layer(index, layer) {
                        continue;
                    }
                    self.track_to_polygon(track, &mut layer_poly, layer, 0);
                }
                layers.layers_poly.insert(layer, layer_poly);
            }
        }

        for footprint in &self.board.footprints {
            for pad in &footprint.pads {
                if !has_hole(pad) {
                    continue;
                }
                layers.hole_count += 1;
                let hole_diameter = f64::from(pad.padstack.drill.size.x + pad.padstack.drill.size.y) / 2.0;
                layers.average_hole_diameter += (hole_diameter * biu) as f32;
                if pad.attribute == PadAttrib::Npth {
                    self.create_pad_hole_shape(pad, &mut layers.th_ods, 0);
                    continue;
                }
                let inflate = ki_round(f64::from(plating) / 2.0);
                self.create_pad_hole_shape(pad, &mut layers.th_ods, inflate);
                if self.cfg.render_clip_silk_on_via_annulus {
                    self.create_pad_hole_shape(pad, &mut layers.via_annuli, inflate);
                }
                self.create_pad_hole_shape(pad, &mut layers.th_ids, 0);
                self.pad_cutouts(&mut layers, pad);
            }
        }
        if layers.hole_count > 0 {
            layers.average_hole_diameter /= layers.hole_count as f32;
        }

        for footprint in &self.board.footprints {
            for pad in &footprint.pads {
                if !has_hole(pad) {
                    continue;
                }
                let inflate = plating;
                if pad.attribute != PadAttrib::Npth {
                    if self.cfg.render_clip_silk_on_via_annulus {
                        transform_hole_to_polygon(pad, &mut layers.via_annuli_polys, inflate, max_error, ErrorLoc::Inside);
                    }
                    transform_hole_to_polygon(pad, &mut layers.th_od_polys, inflate, max_error, ErrorLoc::Inside);
                } else {
                    if self.cfg.render_clip_silk_on_via_annulus {
                        transform_hole_to_polygon(pad, &mut layers.via_annuli_polys, 0, max_error, ErrorLoc::Inside);
                    }
                    transform_hole_to_polygon(pad, &mut layers.npth_od_polys, 0, max_error, ErrorLoc::Inside);
                }
                self.pad_polygons(&mut layers, pad, inflate);
            }
        }

        for &layer in &layer_ids {
            let mut container = layers.layer_map.remove(&layer).expect("a copper layer container");
            let mut runs = layers.layer_item_runs.remove(&layer).unwrap_or_default();
            for fp_index in 0..self.board.footprints.len() {
                self.add_pads(fp_index, &mut container, layer, &mut runs);
                self.add_footprint_shapes(fp_index, &mut container, layer, &visibility_flags, &mut runs)?;
                if differentiate && is_external_copper_layer(layer) {
                    let polys = if layer == F_CU { &mut layers.front_plated_copper_polys } else { &mut layers.back_plated_copper_polys };
                    self.footprint_contours(fp_index, layer, &visibility_flags, polys.as_mut().expect("plated polygons"))?;
                }
                if opengl_thickness {
                    self.footprint_contours(fp_index, layer, &visibility_flags, layers.layers_poly.get_mut(&layer).expect("a polygon"))?;
                }
            }
            layers.layer_map.insert(layer, container);
            layers.layer_item_runs.insert(layer, runs);
        }

        for &layer in &layer_ids {
            let mut container = layers.layer_map.remove(&layer).expect("a copper layer container");
            let mut runs = layers.layer_item_runs.remove(&layer).unwrap_or_default();
            for (index, item) in self.board.drawings.iter().enumerate() {
                if !self.drawing_is_on_layer(index, layer) {
                    continue;
                }
                runs.mark(container.len(), BoardItemRef::Other);
                self.add_drawing(item, &mut container, layer)?;
                if differentiate && is_external_copper_layer(layer) {
                    let polys = if layer == F_CU { &mut layers.front_plated_copper_polys } else { &mut layers.back_plated_copper_polys };
                    self.drawing_contours(item, layer, 0, max_error, polys.as_mut().expect("plated polygons"))?;
                }
                if opengl_thickness {
                    self.drawing_contours(item, layer, 0, 0, layers.layers_poly.get_mut(&layer).expect("a polygon"))?;
                }
            }
            layers.layer_map.insert(layer, container);
            layers.layer_item_runs.insert(layer, runs);
        }

        let mut zone_layers: Vec<(usize, PcbLayerId)> = Vec::new();
        if self.cfg.render_show_zones {
            status.report("Create zones", Severity::Info);
            for zone in &self.board.zones {
                for layer in zone.layers.seq() {
                    if differentiate && is_external_copper_layer(layer) && zone.fills.contains_key(&layer) {
                        let polys = if layer == F_CU { &mut layers.front_plated_copper_polys } else { &mut layers.back_plated_copper_polys };
                        polys.as_mut().expect("plated polygons").append_set(&zone.fill_poly_set(layer));
                    }
                }
            }
            zone_layers = self.board.zones.iter().enumerate().flat_map(|(zone_index, zone)| zone.layers.seq().into_iter().map(move |layer| (zone_index, layer))).collect();
        }
        let zone_has_container: Vec<bool> = zone_layers.iter().map(|(_, layer)| layers.layer_map.contains_key(layer)).collect();
        let plated_copper = |layers: &mut Layers, status: &mut Reporter| {
            status.report("Simplifying copper layer polygons", Severity::Info);
            if differentiate {
                status.report("Calculating plated copper", Severity::Info);
                let mut front = layers.front_plated_copper_polys.take().expect("plated polygons");
                let mut back = layers.back_plated_copper_polys.take().expect("plated polygons");
                let (front_mask, back_mask) = (layers.layers_poly.get(&F_MASK), layers.layers_poly.get(&B_MASK));
                rayon::join(
                    || {
                        if let Some(mask) = front_mask {
                            front.boolean_intersection(mask);
                        }
                    },
                    || {
                        if let Some(mask) = back_mask {
                            back.boolean_intersection(mask);
                        }
                    },
                );
                let mut front_copper = layers.layers_poly.remove(&F_CU);
                let mut back_copper = layers.layers_poly.remove(&B_CU);
                rayon::join(
                    || {
                        if let Some(poly) = front_copper.as_mut() {
                            poly.boolean_subtract(&front);
                        }
                    },
                    || {
                        if let Some(poly) = back_copper.as_mut() {
                            poly.boolean_subtract(&back);
                        }
                    },
                );
                layers.layers_poly.extend(front_copper.map(|poly| (F_CU, poly)));
                layers.layers_poly.extend(back_copper.map(|poly| (B_CU, poly)));
                let (front_pads, back_pads) = (layers.plated_pads_front.as_mut().expect("plated pads"), layers.plated_pads_back.as_mut().expect("plated pads"));
                rayon::join(|| convert_polygon_to_triangles(&mut front, front_pads, biu as f32), || convert_polygon_to_triangles(&mut back, back_pads, biu as f32));
                layers.front_plated_copper_polys = Some(front);
                layers.back_plated_copper_polys = Some(back);
            }
        };
        let plated_beside_zones = !opengl_thickness;
        let (zone_shapes, tech_result) = rayon::join(
            || -> Vec<Option<Vec<Object2d>>> {
                zone_layers
                    .par_iter()
                    .zip(&zone_has_container)
                    .map(|(&(zone_index, layer), &has_container)| {
                        has_container.then(|| {
                            let mut shapes = Vec::new();
                            self.add_solid_areas_shapes(&self.board.zones[zone_index], &mut shapes, layer);
                            shapes
                        })
                    })
                    .collect()
            },
            || -> Result<(), ViewerError> {
            rayon::join(
                || rayon::join(|| layers.th_od_polys.simplify(), || layers.npth_od_polys.simplify()),
                || rayon::join(|| layers.via_th_od_polys.simplify(), || layers.via_annuli_polys.simplify()),
            );

            let mut enabled_flags = visibility_flags.clone();
            if self.cfg.render_subtract_mask_from_silk || differentiate {
                enabled_flags.set(LAYER_3D_SOLDERMASK_TOP, true);
                enabled_flags.set(LAYER_3D_SOLDERMASK_BOTTOM, true);
            }
            status.report("Build Tech layers", Severity::Info);
            let tech_layers = tech_layer_list();
            let built: Vec<Option<Result<(Vec<Object2d>, ItemRuns, ShapePolySet), ViewerError>>> = tech_layers
                .par_iter()
                .map(|&layer| {
                    self.is_3d_layer_enabled(layer, &enabled_flags).then(|| -> Result<(Vec<Object2d>, ItemRuns, ShapePolySet), ViewerError> {
                    let mut container = Vec::new();
                    let mut runs = ItemRuns::default();
                    let mut layer_poly = ShapePolySet::new();
                    if self.is_3d_layer_enabled(layer, &visibility_flags) {
                        self.add_tech_layer_items(layer, &visibility_flags, &mut container, &mut runs)?;
                    }
                    if opengl_thickness || (differentiate && is_solder_mask_layer(layer)) {
                        layer_poly = self.tech_layer_polygon(layer, &visibility_flags)?;
                    }
                        Ok((container, runs, layer_poly))
                    })
                })
                .collect();
            for (&layer, built) in tech_layers.iter().zip(built) {
                status.report(format!("Build Tech layer {}", layer.0), Severity::Info);
                let Some(built) = built else { continue };
                let (container, runs, layer_poly) = built?;
                layers.layer_map.insert(layer, container);
                layers.layer_item_runs.insert(layer, runs);
                layers.layers_poly.insert(layer, layer_poly);
            }
            if plated_beside_zones {
                plated_copper(&mut layers, status);
            }
            Ok(())
            },
        );
        tech_result?;
        if self.cfg.render_opengl_show_off_board_silk {
            let board_bbox = self.board_poly.bbox(0);
            for (fp_index, footprint) in self.board.footprints.iter().enumerate() {
                if !footprint_bbox(fp_index).intersects(&board_bbox) {
                    let (pads, layer) = if footprint.layer == B_CU {
                        (layers.offboard_pads_back.as_mut(), B_CU)
                    } else {
                        (layers.offboard_pads_front.as_mut(), F_CU)
                    };
                    self.add_pads(fp_index, pads.expect("off-board pads"), layer, &mut ItemRuns::default());
                }
            }
        }

        for (&(zone_index, layer), shapes) in zone_layers.iter().zip(zone_shapes) {
            if let (Some(container), Some(shapes)) = (layers.layer_map.get_mut(&layer), shapes) {
                layers.layer_item_runs.entry(layer).or_default().mark(container.len(), BoardItemRef::Zone(zone_index as u32));
                container.extend(shapes);
            }
            if opengl_thickness {
                if let Some(poly) = layers.layers_poly.get_mut(&layer) {
                    poly.append_set(&self.board.zones[zone_index].fill_poly_set(layer));
                }
            }
        }
        if !plated_beside_zones {
            plated_copper(&mut layers, status);
        }

        if opengl_thickness {
            let selected = layer_ids.iter().filter(|layer| !(differentiate && is_external_copper_layer(**layer))).count();
            if selected > 0 {
                status.report(format!("Simplifying {selected} copper layers"), Severity::Info);
            }
            for layer in &layer_ids {
                if differentiate && is_external_copper_layer(*layer) {
                    continue;
                }
                if let Some(poly) = layers.layers_poly.get_mut(layer) {
                    poly.clear_arcs();
                    poly.simplify();
                }
            }
        }

        status.report("Simplify holes contours", Severity::Info);
        let hole_layers: Vec<PcbLayerId> = layer_ids.iter().copied().filter(|layer| layers.layer_hole_od_polys.contains_key(layer)).collect();
        let mut hole_polys: Vec<&mut ShapePolySet> = layers.layer_hole_od_polys.iter_mut().filter(|(layer, _)| hole_layers.contains(layer)).map(|(_, poly)| poly).collect();
        hole_polys.extend(layers.layer_hole_id_polys.iter_mut().filter(|(layer, _)| hole_layers.contains(layer)).map(|(_, poly)| poly));
        hole_polys.par_iter_mut().for_each(|poly| poly.simplify());
        status.report("Build BVH for holes and vias", Severity::Info);
        self.layers = layers;
        Ok(())
    }
}
