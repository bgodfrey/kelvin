// Port of KiCad 10.0.8 pcbnew/exporters/step/exporter_step.cpp (buildFootprint3DShapes, buildTrack3DShape, buildZones3DShape, buildGraphic3DShape, buildBoard3DShapes, netFilterMatches).

use std::collections::BTreeMap;

use rayon::prelude::*;

use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::Shape as GeomShape;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::pcb::plot::stroke::stroke;
use crate::pcb::shape_hatch::shape_hatching;
use crate::pcb::table_geom::draw_borders;
use crate::pcb::text_vars::table_cell_shown_text;
use crate::plot::render_settings::RenderSettings;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ErrorLoc, ShapeRef};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::jobs::ExportPcb3d;
use crate::libeval::units::wild_compare_string;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::plot::brditems_shapes::shape_solder_mask_expansion;
use crate::pcb::plot::brditems_textbox::textbox_text_to_poly_set;
use crate::pcb::plot::layer_outlines::{track_to_polygon, transform_fp_shapes_to_poly_set};
use crate::pcb::shape::{LineStyle, Shape, ShapeType};
use crate::pcb::shape_hatch::transform_shape_to_poly_set;
use crate::pcb::text_polygons::text_to_poly_set;
use crate::pcb::text_vars::textbox_shown_text;
use crate::pcb::track::{BoardTrack, Via};
use crate::pcb::export::{ExportError, Severity};

use crate::pcb::model3d::cache::ModelCache;

use super::component::{add_components, prefetch_models, ComponentSettings};
use super::cuts::{is_layer_in_backdrill_span, Holes};
use super::model::{Body, LayerSolids, StepModel};
use crate::geom::shape_segment::ShapeSegment;
use crate::pcb::padstack::{Padstack, PostMachiningMode};

const PLATING_THICKNESS: i32 = 25_000;
const SIMPLIFICATION_LEVEL: i32 = 50;
const OUTLINE_SIMPLIFY: i32 = 3_000;

pub struct Built {
    pub bodies: Vec<Body>,
    pub pad_points: Vec<super::model::PadPoint>,
    pub messages: Vec<(Severity, String)>,
}

struct Collector<'a> {
    board: &'a Board,
    connectivity: &'a ConnectivityData,
    params: &'a ExportPcb3d,
    layers: Lset,
    model: StepModel,
    poly_shapes: BTreeMap<PcbLayerId, BTreeMap<String, ShapePolySet>>,
    poly_holes: BTreeMap<PcbLayerId, ShapePolySet>,
    cache: &'a mut ModelCache,
    components: Vec<Body>,
    messages: Vec<(Severity, String)>,
    mesh_format: bool,
}

pub fn net_filter_matches(filter: &str, net: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    filter.split(',').map(str::trim).filter(|token| !token.is_empty()).any(|token| wild_compare_string(token, net, true))
}

fn layers_to_export(board: &Board, params: &ExportPcb3d) -> Lset {
    let mut layers = Lset::of(&[F_CU, B_CU]);
    if params.export_inner_copper {
        layers = layers.or(Lset::internal_cu());
    }
    if params.export_silkscreen {
        layers = layers.or(Lset::of(&[F_SILKS, B_SILKS]));
    }
    if params.export_soldermask {
        layers = layers.or(Lset::of(&[F_MASK, B_MASK]));
    }
    layers.and(board.enabled_layers)
}

pub fn build_board_3d_shapes(board: &Board, connectivity: &ConnectivityData, params: &ExportPcb3d, pcb_name: &str, cache: &mut ModelCache, mesh_format: bool) -> Result<Built, ExportError> {
    let (_, outlines) = board_polygon_outlines(board, true);
    let mut outlines_no_arcs = outlines.clone();
    outlines_no_arcs.clear_arcs();
    let layers = layers_to_export(board, params);
    let model = StepModel::new(
        pcb_name.to_string(),
        board_stackup(board),
        layers,
        params.extra_pad_thickness,
        board.design.max_error,
        [0.7, 0.61, 0.0],
        if params.export_components { [0.5, 0.5, 0.5] } else { [0.7, 0.61, 0.0] },
    );
    let mut model = model;
    model.fuse_shapes = params.fuse_shapes;
    let mut collector = Collector { board, connectivity, params, layers, model, poly_shapes: BTreeMap::new(), poly_holes: BTreeMap::new(), cache, components: Vec::new(), messages: Vec::new(), mesh_format };
    let settings = ComponentSettings { board, params, z: collector.model.z(), origin: origin_for(board, params), mesh_format };
    prefetch_models(&settings, collector.cache);
    for (index, footprint) in board.footprints.iter().enumerate() {
        collector.build_footprint_3d_shapes(index, footprint, &outlines_no_arcs)?;
    }
    for track in &board.tracks {
        collector.build_track_3d_shape(track)?;
    }
    for item in &board.drawings {
        collector.build_graphic_3d_shape(item)?;
    }
    if params.export_zones {
        collector.build_zones_3d_shape(false);
    }
    if params.export_soldermask && !params.export_zones {
        collector.build_zones_3d_shape(true);
    }
    collector.add_layer_polygons(&outlines_no_arcs);
    let components = std::mem::take(&mut collector.components);
    let mut messages = std::mem::take(&mut collector.messages);
    let mut collector_model = collector.model;
    let bodies = collector_model.create_pcb(&outlines, params.export_board_body, components);
    messages.extend(collector_model.warnings.into_iter().map(|warning| (Severity::Warning, warning)));
    Ok(Built { bodies, pad_points: collector_model.pad_points, messages })
}

impl Collector<'_> {
    fn net_matches(&self, net: &str) -> bool {
        net_filter_matches(&self.params.net_filter, net)
    }

    fn holes(&mut self, layer: PcbLayerId) -> &mut ShapePolySet {
        self.poly_holes.entry(layer).or_default()
    }

    fn shapes(&mut self, layer: PcbLayerId, net: &str) -> &mut ShapePolySet {
        self.poly_shapes.entry(layer).or_default().entry(net.to_string()).or_default()
    }

    fn add_layer_polygons(&mut self, outlines_no_arcs: &ShapePolySet) {
        let layers: Vec<(PcbLayerId, ShapePolySet, Vec<(String, ShapePolySet)>)> = self
            .layers
            .seq()
            .map(|layer| {
                let holes = self.poly_holes.get(&layer).cloned().unwrap_or_default();
                (layer, holes, self.poly_shapes.remove(&layer).unwrap_or_default().into_iter().collect())
            })
            .collect();
        let model = &self.model;
        let built: Vec<LayerSolids> = layers
            .into_par_iter()
            .flat_map(|(layer, mut holes, mut nets)| {
                holes.simplify();
                nets.par_iter_mut().for_each(|(_, poly)| {
                    poly.simplify();
                    poly.simplify_outlines(OUTLINE_SIMPLIFY);
                    poly.simplify();
                });
                if layer == F_MASK || layer == B_MASK {
                    let mut mask = outlines_no_arcs.clone();
                    for (_, poly) in &nets {
                        mask.boolean_subtract(poly);
                    }
                    mask.boolean_subtract(&holes);
                    return vec![model.polygon_shapes(&mask, layer, String::new())];
                }
                let holes = Holes::new(&holes);
                nets.into_par_iter()
                    .map(|(net, mut poly)| {
                        holes.subtract_from(&mut poly);
                        poly.boolean_intersection(outlines_no_arcs);
                        model.polygon_shapes(&poly, layer, net)
                    })
                    .collect()
            })
            .collect();
        for solids in built {
            self.model.add_polygon_shapes(solids);
        }
    }

    fn build_footprint_3d_shapes(&mut self, fp_index: usize, footprint: &Footprint, clip: &ShapePolySet) -> Result<(), ExportError> {
        let board = self.board;
        let max_error = board.design.max_error;
        let mut pads_matching = Vec::new();
        for (pad_index, pad) in footprint.pads.iter().enumerate() {
            let hole = pad.effective_hole_shape();
            let has_hole = pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0;
            if has_hole {
                let mut hole_poly = ShapePolySet::new();
                hole.transform_to_polygon(&mut hole_poly, max_error, ErrorLoc::Inside);
                hole_poly.deflate(PLATING_THICKNESS / 2, CornerStrategy::RoundAllCorners, max_error);
                for layer in pad.padstack.layer_set.seq() {
                    self.holes(layer).append_set(&hole_poly);
                }
                let plating = if pad.attribute == PadAttrib::Pth { PLATING_THICKNESS } else { 0 };
                self.model.add_hole(&hole, plating, true, true);
                if self.layers.contains(F_SILKS) || self.layers.contains(B_SILKS) {
                    let mut silk_hole = ShapePolySet::new();
                    hole.transform_to_polygon(&mut silk_hole, max_error, ErrorLoc::Inside);
                    if self.layers.contains(F_SILKS) {
                        self.holes(F_SILKS).append_set(&silk_hole);
                    }
                    if self.layers.contains(B_SILKS) {
                        self.holes(B_SILKS).append_set(&silk_hole);
                    }
                }
                self.add_drill_features(pad.pos, &pad.padstack, pad.padstack.layer_set);
            }
            let net = board.net_name(pad.net);
            if !self.net_matches(net) {
                continue;
            }
            if self.params.export_pads {
                self.add_pad(fp_index, pad_index, footprint, pad, net, (pad.property == PadProp::Castellated).then_some(clip));
            }
            pads_matching.push(pad);
        }
        for layer in self.layers.seq() {
            if layer.is_copper() && !self.params.export_tracks_vias {
                continue;
            }
            let mut buffer = ShapePolySet::new();
            transform_fp_shapes_to_poly_set(board, footprint, &mut buffer, layer, 0, max_error, ErrorLoc::Inside, true, true, false);
            if !layer.is_copper() {
                self.shapes(layer, "").append_set(&buffer);
                continue;
            }
            let mut has_net = vec![false; buffer.cpolygons().len()];
            for (index, polygon) in buffer.cpolygons().iter().enumerate() {
                let graphic = ShapePolySet::from_polygon(polygon);
                for pad in &pads_matching {
                    if !pad.is_on_layer(layer) {
                        continue;
                    }
                    let mut pad_poly = ShapePolySet::new();
                    pad.transform_shape_to_polygon(&mut pad_poly, layer, 0, max_error, ErrorLoc::Inside, max_error);
                    if pad_poly.collide_shape(ShapeRef::PolySet(&graphic), 0, None, None) {
                        has_net[index] = true;
                        self.shapes(layer, board.net_name(pad.net)).append_set(&graphic);
                        break;
                    }
                }
            }
            if self.params.net_filter.is_empty() {
                for (index, polygon) in buffer.cpolygons().iter().enumerate() {
                    if !has_net[index] {
                        self.shapes(layer, "").append_set(&ShapePolySet::from_polygon(polygon));
                    }
                }
            }
        }
        let settings = ComponentSettings { board, params: self.params, z: self.model.z(), origin: origin_for(board, self.params), mesh_format: self.mesh_format };
        add_components(&settings, self.cache, footprint, &mut self.components, &mut self.messages);
        Ok(())
    }

    fn add_drill_features(&mut self, position: V2, padstack: &Padstack, layer_set: Lset) {
        let max_error = self.board.design.max_error;
        for drill in [&padstack.secondary_drill, &padstack.tertiary_drill] {
            if drill.size.x <= 0 {
                continue;
            }
            let backdrill = ShapeSegment::new(position, position, drill.size.x);
            self.model.add_backdrill(&backdrill, drill.start, drill.end);
            let mut polygon = ShapePolySet::new();
            backdrill.transform_to_polygon(&mut polygon, max_error, ErrorLoc::Inside);
            for layer in layer_set.seq() {
                if is_layer_in_backdrill_span(layer, drill.start, drill.end) {
                    self.holes(layer).append_set(&polygon);
                }
            }
            for (copper, silk, mask) in [(F_CU, F_SILKS, F_MASK), (B_CU, B_SILKS, B_MASK)] {
                if is_layer_in_backdrill_span(copper, drill.start, drill.end) {
                    self.holes(silk).append_set(&polygon);
                    self.holes(mask).append_set(&polygon);
                }
            }
        }
        for (machining, front) in [(&padstack.front_post_machining, true), (&padstack.back_post_machining, false)] {
            let Some(mode) = machining.mode else { continue };
            let valid = machining.size > 0
                && match mode {
                    PostMachiningMode::Counterbore => machining.depth > 0,
                    PostMachiningMode::Countersink => machining.angle > 0,
                };
            if !valid {
                continue;
            }
            let angle = if mode == PostMachiningMode::Countersink { machining.angle } else { 0 };
            if mode == PostMachiningMode::Counterbore {
                self.model.add_counterbore(position, machining.size, machining.depth, front);
            } else {
                self.model.add_countersink(position, machining.size, machining.depth, machining.angle, front);
            }
            for (layer, diameter) in self.model.copper_layer_knockouts(machining.size, machining.depth, angle, front) {
                let mut polygon = ShapePolySet::new();
                transform_circle_to_polygon(&mut polygon, position, diameter / 2, max_error, ErrorLoc::Inside);
                self.holes(PcbLayerId(layer)).append_set(&polygon);
            }
            let mut polygon = ShapePolySet::new();
            transform_circle_to_polygon(&mut polygon, position, machining.size / 2, max_error, ErrorLoc::Inside);
            let (silk, mask) = if front { (F_SILKS, F_MASK) } else { (B_SILKS, B_MASK) };
            self.holes(silk).append_set(&polygon);
            self.holes(mask).append_set(&polygon);
        }
    }

    fn add_pad(&mut self, fp_index: usize, pad_index: usize, footprint: &Footprint, pad: &Pad, net: &str, clip: Option<&ShapePolySet>) {
        let board = self.board;
        let max_error = board.design.max_error;
        let mut layer_polygons = Vec::new();
        for layer in pad.padstack.layer_set.seq() {
            if !self.layers.contains(layer) || layer == F_MASK || layer == B_MASK {
                continue;
            }
            if !self.connectivity.flash_layer(board, ItemRef::Pad { footprint: fp_index as u32, pad: pad_index as u32 }, layer) {
                continue;
            }
            let mut polygons = ShapePolySet::new();
            pad.transform_shape_to_polygon(&mut polygons, layer, 0, max_error, ErrorLoc::Inside, max_error);
            if let Some(clip) = clip {
                polygons.clear_arcs();
                polygons.boolean_intersection(clip);
            }
            layer_polygons.push((layer, polygons));
        }
        self.model.add_pad_shape(pad, footprint.reference(), &layer_polygons, net, clip);
        if self.params.export_soldermask {
            for layer in pad.padstack.layer_set.seq() {
                if layer != F_MASK && layer != B_MASK {
                    continue;
                }
                let copper = if layer == F_MASK { F_CU } else { B_CU };
                let mut polygons = ShapePolySet::new();
                pad.transform_shape_to_polygon(&mut polygons, copper, pad.solder_mask_expansion(board, Some(footprint), copper), max_error, ErrorLoc::Inside, max_error);
                self.shapes(layer, "").append_set(&polygons);
            }
        }
    }

    fn build_track_3d_shape(&mut self, track: &BoardTrack) -> Result<(), ExportError> {
        let board = self.board;
        let max_error = board.design.max_error;
        let (net, mask_expansion) = match track {
            BoardTrack::Track(track) => (board.net_name(track.net), track.solder_mask_expansion(board)),
            BoardTrack::Via(via) => (board.net_name(via.net), board.design.solder_mask_expansion),
        };
        let skip_copper = !self.params.export_tracks_vias || !self.net_matches(net);
        for mask in [F_MASK, B_MASK] {
            if self.params.export_soldermask && track_on_layer(board, track, mask) {
                let mut polygons = ShapePolySet::new();
                track_to_polygon(board, track, &mut polygons, mask, mask_expansion, max_error, ErrorLoc::Inside);
                self.shapes(mask, "").append_set(&polygons);
            }
        }
        if let BoardTrack::Via(via) = track {
            return self.build_via_3d_shape(via, net, skip_copper);
        }
        if skip_copper {
            return Ok(());
        }
        let layer = track.layer();
        if !self.layers.contains(layer) {
            return Ok(());
        }
        let mut polygons = ShapePolySet::new();
        track_to_polygon(board, track, &mut polygons, layer, 0, max_error, ErrorLoc::Inside);
        self.shapes(layer, net).append_set(&polygons);
        Ok(())
    }

    fn build_via_3d_shape(&mut self, via: &Via, net: &str, skip_copper: bool) -> Result<(), ExportError> {
        let board = self.board;
        let max_error = board.design.max_error;
        let hole = crate::geom::shape_segment::ShapeSegment::new(via.pos, via.pos, via.drill_value(&board.legacy, net));
        let mut hole_poly = ShapePolySet::new();
        hole.transform_to_polygon(&mut hole_poly, max_error, ErrorLoc::Inside);
        hole_poly.deflate(PLATING_THICKNESS / 2, CornerStrategy::RoundAllCorners, max_error);
        let (top, bottom) = via.layer_pair();
        if !skip_copper {
            for layer in self.layers.seq() {
                if !via.is_on_layer(layer, board) {
                    continue;
                }
                let mut polygons = ShapePolySet::new();
                transform_circle_to_polygon(&mut polygons, via.pos, via.effective_shape(layer, true, board).radius(), max_error, ErrorLoc::Inside);
                self.shapes(layer, net).append_set(&polygons);
                self.holes(layer).append_set(&hole_poly);
            }
            self.model.add_barrel(&hole, top, bottom, true, net);
        }
        let hole_open = !self.params.fill_all_vias && via.padstack.drill.is_filled != Some(true) && via.padstack.drill.is_capped != Some(true);
        if (self.layers.contains(F_SILKS) || self.layers.contains(B_SILKS)) && hole_open {
            let mut silk_hole = ShapePolySet::new();
            hole.transform_to_polygon(&mut silk_hole, max_error, ErrorLoc::Inside);
            if top == F_CU && self.layers.contains(F_SILKS) {
                self.holes(F_SILKS).append_set(&silk_hole);
            }
            if bottom == B_CU && self.layers.contains(B_SILKS) {
                self.holes(B_SILKS).append_set(&silk_hole);
            }
        }
        if self.params.export_soldermask {
            for mask in [F_MASK, B_MASK] {
                if via.is_on_layer(mask, board) {
                    self.holes(mask).append_set(&hole_poly);
                }
            }
        }
        self.model.add_hole(&hole, PLATING_THICKNESS, !self.params.fill_all_vias, self.params.cut_vias_in_body);
        let via_layers = Lset::all_cu().seq().filter(|&layer| via.is_on_layer(layer, board)).fold(Lset::EMPTY, |mut set, layer| {
            set.set(layer);
            set
        });
        self.add_drill_features(via.pos, &via.padstack, via_layers);
        Ok(())
    }

    fn build_zones_3d_shape(&mut self, solder_mask_only: bool) {
        let board = self.board;
        for zone in &board.zones {
            let net = board.net_name(zone.net);
            if zone.layers.and(Lset::all_cu()).any() && !self.net_matches(net) {
                continue;
            }
            for layer in zone.layers.seq() {
                let is_mask = layer == F_MASK || layer == B_MASK;
                if solder_mask_only && !is_mask {
                    continue;
                }
                if !solder_mask_only && is_mask && !self.params.export_zones {
                    continue;
                }
                let mut fill = zone.fill_poly_set(layer);
                fill.unfracture();
                fill.simplify_outlines(SIMPLIFICATION_LEVEL);
                self.shapes(layer, net).append_set(&fill);
            }
        }
    }

    fn build_graphic_3d_shape(&mut self, item: &Drawing) -> Result<(), ExportError> {
        let board = self.board;
        let max_error = board.design.max_error;
        let layer = item.layer();
        if !self.layers.contains(layer) {
            return Ok(());
        }
        if layer.is_copper() && !self.params.export_tracks_vias {
            return Ok(());
        }
        if layer.is_copper() && layer != F_CU && layer != B_CU && !self.params.export_inner_copper {
            return Ok(());
        }
        match item {
            Drawing::Shape(shape) => self.build_shape(shape)?,
            Drawing::Text(text) => {
                let mut polygons = ShapePolySet::new();
                text_to_poly_set(board, None, text, text.knockout, &mut polygons, 0, max_error, ErrorLoc::Inside);
                self.shapes(layer, "").append_set(&polygons);
            }
            Drawing::Barcode(barcode) => {
                let mut polygons = ShapePolySet::new();
                barcode.transform_shape_to_polygon(board, None, &mut polygons, layer, 0, max_error, ErrorLoc::Inside);
                self.shapes(layer, "").append_set(&polygons);
            }
            Drawing::TextBox(textbox) => {
                let mut polygons = ShapePolySet::new();
                if textbox.border_enabled {
                    textbox.shape.transform_shape_to_polygon(&mut polygons, 0, max_error, ErrorLoc::Inside, false);
                }
                let shown = textbox_shown_text(board, None, textbox, 0);
                polygons.append_set(&textbox_text_to_poly_set(board, textbox, &shown, max_error));
                self.shapes(layer, "").append_set(&polygons);
            }
            Drawing::Table(table) => {
                let mut polygons = ShapePolySet::new();
                for (index, cell) in table.cells.iter().enumerate() {
                    let shown = table_cell_shown_text(board, None, table, index, 0);
                    polygons.append_set(&textbox_text_to_poly_set(board, &cell.textbox, &shown, max_error));
                }
                for (a, b, stroke) in draw_borders(board, table) {
                    transform_oval_to_polygon(&mut polygons, a, b, stroke.width, max_error, ErrorLoc::Inside, 0);
                }
                self.shapes(layer, "").append_set(&polygons);
            }
            _ => {}
        }
        Ok(())
    }

    fn build_shape(&mut self, shape: &Shape) -> Result<(), ExportError> {
        let board = self.board;
        let max_error = board.design.max_error;
        let layer = shape.layer;
        let net = board.net_name(shape.net);
        if layer.is_copper() && !self.net_matches(net) {
            return Ok(());
        }
        let mut polygons = ShapePolySet::new();
        if matches!(shape.base.stroke.style, LineStyle::Default | LineStyle::Solid) {
            transform_shape_to_poly_set(board, shape, None, &mut polygons, 0, max_error, ErrorLoc::Inside);
        } else {
            let eda = &shape.base;
            let geometry = if eda.shape == ShapeType::Bezier {
                vec![GeomShape::LineChain(Box::new(ShapeLineChain::from_points(&eda.bezier_points(max_error), false)))]
            } else {
                eda.make_effective_shapes(true, false, max_error)
            };
            let mut settings = RenderSettings::default();
            settings.dash_length_ratio = board.plot_params.dashed_line_dash_ratio;
            settings.gap_length_ratio = board.plot_params.dashed_line_gap_ratio;
            let width = eda.width();
            for piece in &geometry {
                stroke(piece, shape.base.stroke.style, width, &settings, &mut |a, b| transform_oval_to_polygon(&mut polygons, a, b, width, max_error, ErrorLoc::Inside, 0));
            }
            if eda.is_hatched_fill() {
                let hatching = shape_hatching(board, shape, None);
                for index in 0..hatching.outline_count() {
                    polygons.add_outline(hatching.coutline(index));
                }
            }
        }
        self.shapes(layer, net).append_set(&polygons);
        for mask in [F_MASK, B_MASK] {
            if self.params.export_soldermask && shape.layer_set().contains(mask) {
                let mut polygons = ShapePolySet::new();
                shape.base.transform_shape_to_polygon(&mut polygons, shape_solder_mask_expansion(shape, board), max_error, ErrorLoc::Inside, false);
                self.shapes(mask, "").append_set(&polygons);
            }
        }
        Ok(())
    }
}

fn track_on_layer(board: &Board, track: &BoardTrack, layer: PcbLayerId) -> bool {
    match track {
        BoardTrack::Track(track) => track.is_on_layer(layer),
        BoardTrack::Via(via) => via.is_on_layer(layer, board),
    }
}

pub fn origin_for(board: &Board, params: &ExportPcb3d) -> V2 {
    if params.use_drill_origin {
        board.design.aux_origin
    } else if params.use_grid_origin {
        board.design.grid_origin
    } else {
        V2::new(params.origin_x.0 as i32, params.origin_y.0 as i32)
    }
}
