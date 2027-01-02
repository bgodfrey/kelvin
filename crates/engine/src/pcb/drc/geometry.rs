// Port of KiCad 10.0.8 the GetBoundingBox, GetEffectiveShape, GetEffectiveHoleShape and TransformShapeToPolygon
// overrides of pcbnew/pad.cpp, pcbnew/pcb_track.cpp, pcbnew/pcb_shape.cpp, pcbnew/pcb_text.cpp, pcbnew/zone.cpp,
// pcbnew/pcb_point.cpp and pcbnew/footprint.cpp, with FOOTPRINT::BuildCourtyardCaches.

use std::borrow::Cow;

use crate::pcb::board::indices;
use crate::font::{Metrics, TextItem};
use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ErrorLoc, Shape, ShapeRef};
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_poly_set::{ShapePolySet, Threads};
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::vector2d::{V2, V2L};
use crate::properties::ItemRef;

use super::super::board::Board;
use super::super::board_connected_item::ItemRef as ConnRef;
use super::super::board_outline::{convert_outline_reporting, convert_outline_to_polygon, OutlineError};
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::footprint::Footprint;
use super::super::item::Drawing;
use super::super::item_bbox::{table_bbox, target_bbox};
use super::super::item_polygons::geom_angle;
use super::super::layer::{PcbLayerId, B_CRTYD, CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, F_CRTYD, UNDEFINED_LAYER};
use super::super::pad::PadAttrib;
use super::super::pad_geom::{PadEffectiveShape, PadShapes};
use super::super::shape::EdaShape;
use super::super::text::{FieldId, Text};
use super::super::dimension_geom::{dimension_bbox, dimension_effective_shape, dimension_to_polygon};
use super::super::table_geom::table_effective_shape;
use super::super::textbox_geom::{textbox_effective_shape, textbox_shape_to_polygon, textbox_shown_effective_shape};
use super::super::text_polygons::{attributes, draw_rotation, knockout_text_margin, text_effective_shape};
use super::super::text_vars::{shown_text, table_cell_shown_text};
use super::super::track::Via;
use super::super::track_geom::is_solder_mask_layer;
use super::super::units::mm_to_iu;
use super::super::zone::Zone;
use super::super::zone_fill::items::{table_to_polygon, target_to_polygon};

#[derive(Debug, Clone, Default)]
pub struct Courtyard {
    pub front: ShapePolySet,
    pub back: ShapePolySet,
    pub malformed_front: bool,
    pub malformed_back: bool,
}

fn courtyard_shapes(footprint: &Footprint, layer: PcbLayerId) -> Vec<&EdaShape> {
    footprint
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.layer == layer => Some(&shape.base),
            _ => None,
        })
        .collect()
}

impl Courtyard {
    pub fn build(footprint: &Footprint, board_max_error: i32) -> Courtyard {
        Self::build_for(footprint, board_max_error, false)
    }

    pub(crate) fn build_for(footprint: &Footprint, board_max_error: i32, newer: bool) -> Courtyard {
        let mut courtyard = Courtyard::default();
        let front = courtyard_shapes(footprint, F_CRTYD);
        let back = courtyard_shapes(footprint, B_CRTYD);
        if front.is_empty() && back.is_empty() {
            return courtyard;
        }
        let max_error = mm_to_iu(0.005);
        let chaining_epsilon = mm_to_iu(0.02);
        for (shapes, poly, malformed) in [
            (&front, &mut courtyard.front, &mut courtyard.malformed_front),
            (&back, &mut courtyard.back, &mut courtyard.malformed_back),
        ] {
            if convert_outline_to_polygon(shapes, poly, max_error, board_max_error, chaining_epsilon) {
                poly.inflate(-max_error, CornerStrategy::ChamferAcuteCorners, max_error, false);
                if !newer || !poly.triangulate_11() {
                    poly.cache_triangulation(false, false);
                }
            } else {
                *malformed = true;
            }
        }
        courtyard
    }

    pub fn on(&self, layer: PcbLayerId) -> &ShapePolySet {
        if layer.is_back() { &self.back } else { &self.front }
    }

    pub fn is_malformed(&self) -> bool {
        self.malformed_front || self.malformed_back
    }

    pub fn outline_errors(footprint: &Footprint, board_max_error: i32) -> Vec<OutlineError<usize>> {
        let mut errors = Vec::new();
        let mut report = |error: OutlineError<usize>| errors.push(error);
        for layer in [F_CRTYD, B_CRTYD] {
            let shapes = courtyard_shapes(footprint, layer);
            let mut poly = ShapePolySet::new();
            convert_outline_reporting(&shapes, &mut poly, mm_to_iu(0.005), board_max_error, mm_to_iu(0.02), true, Some(&mut report));
        }
        errors
    }
}

pub fn zone_outline_poly_set(zone: &Zone) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    for chain in &zone.outline {
        let mut chain = super::super::shape_geom::geom_chain(chain);
        chain.set_closed(true);
        if poly.outline_count() == 0 {
            poly.add_outline(&chain);
        } else {
            poly.add_hole(&chain, 0);
        }
    }
    poly
}

pub fn zone_bbox(zone: &Zone) -> Box2I {
    let mut bbox = Box2I::default();
    for p in zone.outline.iter().flat_map(|chain| chain.points.iter()) {
        bbox.merge_point(*p);
    }
    bbox
}

fn zone_of<'a>(board: &'a Board, item: ItemId) -> Option<&'a Zone> {
    match item.view(board) {
        ItemRef::Zone(zone) => Some(zone),
        _ => None,
    }
}

fn conn_ref(item: ItemId) -> Option<ConnRef> {
    match item {
        ItemId::Track(i) => Some(ConnRef::Track(i)),
        ItemId::Pad { footprint, pad } => Some(ConnRef::Pad { footprint, pad }),
        _ => None,
    }
}

pub fn flash_layer(board: &ExprBoard, item: ItemId, layer: PcbLayerId) -> bool {
    match conn_ref(item) {
        Some(conn) => board.connectivity.flash_layer(board.board, conn, layer),
        None => false,
    }
}

pub fn text_bbox(board: &Board, footprint: Option<&Footprint>, text: &Text) -> Box2I {
    let base = &text.base;
    let rotation = draw_rotation(base, footprint.is_some());
    let item = TextItem { shown_text: shown_text(board, footprint, text, 0), draw_pos: base.pos, attributes: attributes(base, base.angle) };
    let font_box = item.text_box(-1, &Metrics::DEFAULT);
    let mut rect = font_box.geom();
    if text.knockout {
        rect.inflate_by(knockout_text_margin(base.size, base.effective_pen_width()));
    }
    if rotation.degrees() == 0.0 {
        return rect;
    }
    rect.bounding_box_rotated(base.pos, geom_angle(rotation))
}

fn via_hole(via: &Via) -> ShapeSegment {
    ShapeSegment::new(via.pos, via.pos, via.padstack.drill.size.x)
}

impl ExprBoard<'_> {
    pub fn pad_shapes(&self, footprint: u32, pad: u32) -> &PadShapes {
        self.pad_shapes[footprint as usize][pad as usize]
            .get_or_init(|| self.board.pad(footprint, pad).build_effective_shapes(self.design.max_error))
    }

    pub fn zone_outline(&self, item: ItemId) -> std::sync::Arc<ShapePolySet> {
        self.zone_outlines.get_or_init(item, || {
            let zone = zone_of(self.board, item).expect("a zone outline names a zone");
            let mut poly = zone_outline_poly_set(zone);
            poly.cache_triangulation_with(false, false, Threads::Caller);
            std::sync::Arc::new(poly)
        })
    }

    pub fn deflated_zone_outline(&self, item: ItemId) -> std::sync::Arc<ShapePolySet> {
        self.deflated_outlines.get_or_init(item, || {
            let zone = zone_of(self.board, item).expect("a rule area names a zone");
            let mut poly = zone_outline_poly_set(zone);
            poly.clear_arcs();
            poly.deflate(self.drc_epsilon(), CornerStrategy::AllowAcuteCorners, crate::geom::shape::ARC_LOW_DEF);
            poly.cache_triangulation_with(false, false, Threads::Caller);
            std::sync::Arc::new(poly)
        })
    }

    pub fn zone_fill(&self, item: ItemId, layer: PcbLayerId) -> std::sync::Arc<ShapePolySet> {
        self.zone_fills.get_or_init((item, layer), || {
            if let ItemId::Zone(index) = item {
                return crate::pcb::connectivity::algo::zone_fill_poly_set(self.board, index as usize, layer);
            }
            let zone = zone_of(self.board, item).expect("a zone fill names a zone");
            let mut poly = zone.fill_poly_set(layer);
            poly.cache_triangulation_with(true, false, Threads::Caller);
            std::sync::Arc::new(poly)
        })
    }

    pub fn cache_zone_fills(&self, fills: &[(ItemId, PcbLayerId)]) {
        use rayon::prelude::*;
        fills.par_iter().for_each(|&(item, layer)| {
            self.zone_fill(item, layer);
        });
    }

    pub fn courtyard(&self, footprint: usize, layer: PcbLayerId) -> &ShapePolySet {
        self.courtyards[footprint].on(layer)
    }

    pub fn bounding_box(&self, item: ItemId) -> Box2I {
        let board = self.board;
        match item {
            ItemId::Pad { footprint, pad } => return self.pad_shapes(footprint, pad).bbox,
            ItemId::Footprint(index) => return self.footprint_bbox(index as usize, true),
            _ => {}
        }
        match item.view(board) {
            ItemRef::Track(track) => track.bounding_box(board),
            ItemRef::Via(via) => via.bounding_box(),
            ItemRef::PcbShape(shape) => shape.base.bounding_box(self.design.max_error),
            ItemRef::Zone(zone) => zone_bbox(zone),
            ItemRef::PcbText(text) => text_bbox(board, item.parent_footprint().map(|fp| &*board.footprints[fp]), text),
            ItemRef::PcbField(field) => text_bbox(board, item.parent_footprint().map(|fp| &*board.footprints[fp]), &field.text),
            ItemRef::PcbTextBox(textbox) => textbox.shape.bounding_box(self.design.max_error),
            ItemRef::PcbTableCell(cell) => cell.textbox.shape.bounding_box(self.design.max_error),
            ItemRef::PcbTable(table) => table_bbox(table, self.design.max_error),
            ItemRef::Dimension(dimension) => dimension_bbox(board, item.parent_footprint().map(|fp| &*board.footprints[fp]), dimension),
            ItemRef::Target(target) => target_bbox(target),
            ItemRef::Barcode(barcode) => barcode.bounding_box(board, item.parent_footprint().map(|fp| &*board.footprints[fp])),
            ItemRef::Point(point) => Box2I::by_center(point.pos, V2L::new(i64::from(point.size), i64::from(point.size))),
            _ => Box2I::default(),
        }
    }

    pub fn footprint_center(&self, index: usize) -> V2 {
        self.footprint_bbox(index, false).center()
    }

    pub fn footprint_bbox(&self, index: usize, include_text: bool) -> Box2I {
        let board = self.board;
        let fp = &board.footprints[index];
        let mut bbox = Box2I::new(fp.pos, V2L::new(0, 0));
        bbox.inflate_by(mm_to_iu(0.25));
        let mut texts: Vec<&Text> = Vec::new();
        let sided = !include_text && fp.side() != UNDEFINED_LAYER;
        for (d, drawing) in (0..).zip(fp.drawings.iter()) {
            let item = ItemId::FpDrawing { footprint: index as u32, drawing: d };
            let layer = item.layer(board);
            if layer != UNDEFINED_LAYER && fp.private_layers.contains(layer) {
                continue;
            }
            match drawing {
                Drawing::ReferenceImage(_) => continue,
                Drawing::Text(text) => {
                    texts.push(text);
                    continue;
                }
                Drawing::Dimension(_) if sided => continue,
                _ if sided && matches!(layer, CMTS_USER | DWGS_USER | ECO1_USER | ECO2_USER) => continue,
                _ => {}
            }
            bbox.merge(&self.bounding_box(item));
        }
        for field in &fp.fields {
            if field.id == FieldId::Reference || field.id == FieldId::Value {
                continue;
            }
            texts.push(&field.text);
        }
        for pad in indices(&fp.pads) {
            bbox.merge(&self.pad_shapes(index as u32, pad).bbox);
        }
        for zone in &fp.zones {
            bbox.merge(&zone_bbox(zone));
        }
        for point in &fp.points {
            bbox.merge(&Box2I::by_center(point.pos, V2L::new(i64::from(point.size), i64::from(point.size))));
        }
        let no_draw_items = fp.drawings.is_empty() && fp.pads.is_empty() && fp.zones.is_empty();
        if !include_text && !no_draw_items {
            return bbox;
        }
        let is_field = |text: &Text| fp.fields.iter().any(|field| std::ptr::eq(&field.text, text));
        for text in texts {
            if fp.private_layers.contains(text.layer) {
                continue;
            }
            if is_field(text) && !text.base.visible {
                continue;
            }
            bbox.merge(&text_bbox(board, Some(fp), text));
        }
        for id in [FieldId::Value, FieldId::Reference] {
            if let Some(field) = fp.fields.iter().find(|field| field.id == id) {
                if field.text.base.visible || no_draw_items {
                    bbox.merge(&text_bbox(board, Some(fp), &field.text));
                }
            }
        }
        bbox
    }

    pub fn effective_shape(&self, item: ItemId, layer: PcbLayerId) -> Shape {
        let board = self.board;
        match item {
            ItemId::Pad { footprint, pad } => return self.pad_effective_shape(footprint, pad, layer),
            ItemId::Footprint(index) => return self.footprint_effective_shape(index as usize, layer),
            _ => {}
        }
        match item.view(board) {
            ItemRef::Track(track) => match self.track_mask_margin(item).filter(|_| is_solder_mask_layer(layer)) {
                Some(margin) => track.effective_shape_with_mask_margin(margin, board),
                None => track.effective_shape(layer, board),
            },
            ItemRef::Via(via) => Shape::Circle(via.effective_shape(layer, flash_layer(self, item, layer), board)),
            ItemRef::PcbShape(shape) => {
                let mut shapes = shape.base.make_effective_shapes(false, false, self.design.max_error);
                if board.kicad11.is_some() {
                    for part in &mut shapes {
                        if let Shape::Arc(arc) = part {
                            **arc = crate::geom::shape_arc::ShapeArc::from_points(arc.p0(), arc.arc_mid(), arc.p1(), arc.width(), true);
                        }
                    }
                }
                Shape::Compound(ShapeCompound::from_shapes(shapes))
            }
            ItemRef::PcbText(text) => self.text_effective_shape(item, text),
            ItemRef::PcbField(field) => self.text_effective_shape(item, &field.text),
            ItemRef::PcbTextBox(textbox) => {
                let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
                Shape::Compound(textbox_effective_shape(board, footprint, textbox))
            }
            ItemRef::PcbTableCell(cell) => {
                let (table, index, footprint) = match item {
                    ItemId::TableCell { table, cell } => (table, cell, None),
                    ItemId::FpTableCell { footprint, table, cell } => (table, cell, Some(footprint as usize)),
                    _ => unreachable!("a table cell item names its table"),
                };
                let drawings = footprint.map_or(&*board.drawings, |footprint| &board.footprints[footprint].drawings);
                let Drawing::Table(table) = &drawings[table as usize] else { unreachable!("a table cell names a table") };
                let shown = table_cell_shown_text(board, footprint.map(|footprint| &*board.footprints[footprint]), table, index as usize, 0);
                Shape::Compound(textbox_shown_effective_shape(board, &cell.textbox, &shown))
            }
            ItemRef::PcbTable(table) => Shape::Compound(table_effective_shape(board, table)),
            ItemRef::Dimension(dimension) => {
                let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
                Shape::Compound(dimension_effective_shape(board, footprint, dimension))
            }
            ItemRef::Barcode(barcode) => {
                let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
                Shape::PolySet(Box::new(barcode.effective_shape(board, footprint, layer)))
            }
            ItemRef::Zone(zone) => {
                if zone.is_rule_area {
                    Shape::PolySet(Box::new((*self.zone_outline(item)).clone()))
                } else if zone.fills.contains_key(&layer) {
                    Shape::PolySet(Box::new((*self.zone_fill(item, layer)).clone()))
                } else {
                    Shape::Null
                }
            }
            _ => Shape::Null,
        }
    }

    fn text_effective_shape(&self, item: ItemId, text: &Text) -> Shape {
        let footprint = item.parent_footprint().map(|index| &*self.board.footprints[index]);
        text_effective_shape(self.board, footprint, text, self.design.max_error)
    }

    fn pad_effective_shape(&self, footprint: u32, pad_index: u32, layer: PcbLayerId) -> Shape {
        let pad = self.board.pad(footprint, pad_index);
        let shapes = self.pad_shapes(footprint, pad_index);
        let flash = pad.attribute != PadAttrib::Pth || flash_layer(self, ItemId::Pad { footprint, pad: pad_index }, layer);
        match pad.effective_shape(shapes, layer, flash, self.board) {
            PadEffectiveShape::Null => Shape::Null,
            PadEffectiveShape::Hole(hole) => Shape::Segment(hole),
            PadEffectiveShape::Circle(circle) => Shape::Circle(circle),
            PadEffectiveShape::Layer(l) => Shape::Compound(shapes.layers[&l].clone()),
        }
    }

    fn footprint_effective_shape(&self, index: usize, layer: PcbLayerId) -> Shape {
        let mut compound = ShapeCompound::new();
        if layer == F_CRTYD || layer == B_CRTYD {
            let courtyard = self.courtyard(index, layer);
            if courtyard.outline_count() > 0 {
                compound.add_shape(Shape::Simple(Box::new(ShapeSimple::from_line_chain(courtyard.coutline(0)))));
            }
            return Shape::Compound(compound);
        }
        let fp = &self.board.footprints[index];
        for pad in indices(&fp.pads) {
            compound.add_shape(self.pad_effective_shape(index as u32, pad, layer));
        }
        for drawing in &fp.drawings {
            if let Drawing::Shape(shape) = drawing {
                compound.add_shape(Shape::Compound(shape.effective_shape(self.design.max_error)));
            }
        }
        Shape::Compound(compound)
    }

    pub fn effective_hole_shape(&self, item: ItemId) -> Option<ShapeSegment> {
        match item.view(self.board) {
            ItemRef::Pad(_) => {
                let ItemId::Pad { footprint, pad } = item else { unreachable!() };
                Some(self.pad_shapes(footprint, pad).hole.clone())
            }
            ItemRef::Via(via) => Some(via_hole(via)),
            _ => None,
        }
    }

    pub fn transform_shape_to_polygon(&self, item: ItemId, buffer: &mut ShapePolySet, layer: PcbLayerId, clearance: i32, error: i32, error_loc: ErrorLoc) {
        let board = self.board;
        match item.view(board) {
            ItemRef::Pad(pad) => pad.transform_shape_to_polygon(buffer, layer, clearance, error, error_loc, self.design.max_error),
            ItemRef::Via(via) => transform_circle_to_polygon(buffer, via.pos, via.width(layer) / 2 + clearance, error, error_loc),
            ItemRef::Track(track) => {
                let mut width = track.width + 2 * clearance;
                if is_solder_mask_layer(layer) {
                    width += 2 * self.track_mask_margin(item).unwrap_or_else(|| track.solder_mask_expansion(board));
                }
                match track.mid {
                    Some(mid) => transform_arc_to_polygon(buffer, track.start, mid, track.end, width, error, error_loc),
                    None => transform_oval_to_polygon(buffer, track.start, track.end, width, error, error_loc, 0),
                }
            }
            ItemRef::PcbShape(shape) => shape.base.transform_shape_to_polygon(buffer, clearance, error, error_loc, false),
            ItemRef::PcbTextBox(text_box) => textbox_shape_to_polygon(text_box, buffer, clearance, error, error_loc),
            ItemRef::PcbTableCell(cell) => textbox_shape_to_polygon(&cell.textbox, buffer, clearance, error, error_loc),
            ItemRef::PcbTable(table) => table_to_polygon(table, buffer, clearance, error, error_loc),
            ItemRef::Target(target) => target_to_polygon(target, buffer, clearance, error, error_loc, false),
            ItemRef::Dimension(dimension) => {
                let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
                dimension_to_polygon(board, footprint, dimension, buffer, clearance, error, error_loc);
            }
            ItemRef::Barcode(barcode) => {
                let footprint = item.parent_footprint().map(|index| &*board.footprints[index]);
                barcode.transform_shape_to_polygon(board, footprint, buffer, layer, clearance, error, error_loc);
            }
            ItemRef::Zone(zone) => {
                if !zone.fills.contains_key(&layer) {
                    return;
                }
                let mut fill = zone.fill_poly_set(layer);
                if clearance != 0 && (clearance > 0 || error_loc == ErrorLoc::Outside) {
                    let clearance = if error_loc == ErrorLoc::Outside { clearance + error } else { clearance };
                    fill.inflate_with_linked_holes(clearance, CornerStrategy::RoundAllCorners, error);
                }
                buffer.append_set(&fill);
            }
            _ => {}
        }
    }

    pub fn zone_fill_collides(&self, item: ItemId, layer: PcbLayerId, area_bbox: &Box2I, area_outline: &ShapePolySet) -> bool {
        let fill = self.zone_fill(item, layer);
        let mut area = Cow::Borrowed(area_outline);
        if !area.is_triangulation_up_to_date() {
            area.to_mut().cache_triangulation_with(false, false, Threads::Caller);
        }
        let area_triangles: Vec<(Box2I, ShapeRef)> = (0..area.triangulated_poly_count())
            .flat_map(|index| area.triangulated_polygon(index as i32).tri_refs())
            .map(|tri| (tri.bbox(1), ShapeRef::Tri(tri)))
            .collect();
        (0..fill.triangulated_poly_count()).flat_map(|index| fill.triangulated_polygon(index as i32).tri_refs()).any(|tri| {
            let bbox = tri.bbox(0);
            let tri = ShapeRef::Tri(tri);
            bbox.intersects(area_bbox)
                && area_triangles.iter().any(|(area_box, area_tri)| {
                    area_box.intersects(&bbox) && tri.collide(area_tri, 0, Some(&mut 0), Some(&mut V2::default()))
                })
        })
    }

    pub fn zones_named(&self, pattern: &str) -> Vec<ItemId> {
        let board = self.board;
        if !pattern.contains(['*', '?']) {
            let index = || {
                let mut names: std::collections::HashMap<String, Vec<ItemId>> = Default::default();
                for (i, zone) in (0..).zip(board.zones.iter()) {
                    names.entry(zone.name.clone()).or_default().push(ItemId::Zone(i));
                }
                for (footprint, fp) in (0..).zip(board.footprints.iter()) {
                    for (zone, data) in (0..).zip(fp.zones.iter()) {
                        names.entry(data.name.clone()).or_default().push(ItemId::FpZone { footprint, zone });
                    }
                }
                names
            };
            return self.zone_names.unwrap_or_else(|| self.zone_name_index.get_or_init(index)).get(pattern).cloned().unwrap_or_default();
        }
        let matches = |zone: &Zone| crate::libeval::units::wild_compare_string(pattern, &zone.name, true);
        let mut zones: Vec<ItemId> = indices(&board.zones).filter(|&i| matches(board.zone(i))).map(ItemId::Zone).collect();
        for (f, fp) in (0..).zip(board.footprints.iter()) {
            for (z, zone) in (0..).zip(fp.zones.iter()) {
                if matches(zone) {
                    zones.push(ItemId::FpZone { footprint: f, zone: z });
                }
            }
        }
        zones
    }
}
