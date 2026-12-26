// Port of KiCad 10.0.8 3d-viewer/3d_canvas/create_3Dgraphic_brd_items.cpp.

use crate::font::glyph::Polygon;
use crate::font::{get_font, Glyph, Metrics};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::geometry_utils::get_arc_to_segment_count;
use crate::geom::roundrect::RoundRect;
use crate::geom::shape::{ErrorLoc, Shape as GeomShape};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::trigo::{calc_arc_center, rotate_point_around};
use crate::geom::V2;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::dimension::Dimension;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_polygons::pad_effective_polygon;
use crate::pcb::plot::brditems_textbox::{textbox_text, textbox_text_to_poly_set};
use crate::pcb::plot::stroke::stroke;
use crate::pcb::shape_hatch::shape_hatching;
use crate::pcb::table::Table;
use crate::pcb::table_geom::draw_borders;
use crate::pcb::textbox::TextBox;
use crate::pcb::layer::*;
use crate::pcb::pad::Pad;
use crate::pcb::pad_geom::PadEffectiveShape;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{LineStyle, Shape, ShapeType};
use crate::pcb::text::{FieldId, Text};
use crate::pcb::text_polygons::{attributes, draw_rotation, text_to_poly_set};
use crate::pcb::text_vars::{shown_text, table_cell_shown_text, textbox_shown_text};
use crate::plot::render_settings::RenderSettings;
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::track_geom::is_solder_mask_layer;
use crate::pcb::units::ki_round;
use crate::pcb::zone::Zone;
use crate::settings::layer_ids::{LAYER_FP_REFERENCES, LAYER_FP_TEXT, LAYER_FP_VALUES};

use super::board_adapter::{BoardAdapter, DimensionShape, LayerFlags};
use super::board_item_ref::{BoardItemRef, ItemRuns};
use super::object_2d::{add_filled_circle_2d, add_ring_2d, add_round_segment_2d, convert_polygon_to_triangles, Object2d, Sfvec2f};
use super::ViewerError;

fn polygon_set(polygons: impl Iterator<Item = (Vec<V2>, Vec<Vec<V2>>)>) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for (outline, holes) in polygons {
        let index = set.new_outline();
        for p in outline {
            set.append(p, index, -1);
        }
        for hole in holes {
            let hole_index = set.new_hole(index);
            for p in hole {
                set.append(p, index, hole_index);
            }
        }
    }
    set
}

pub fn has_hole(pad: &Pad) -> bool {
    pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0
}

fn glyph_polygons(polygons: &[Polygon]) -> ShapePolySet {
    polygon_set(polygons.iter().map(|p| (p.outline.clone(), p.holes.clone())))
}

impl BoardAdapter {
    pub fn to_3du(&self, value: i32) -> f64 {
        f64::from(value) * self.biu_to_3d_units
    }

    pub fn to_sfvec2f(&self, v: V2) -> Sfvec2f {
        [self.to_3du(v.x) as f32, self.to_3du(-v.y) as f32]
    }

    fn biu_to_3d_units_f32(&self) -> f32 {
        self.biu_to_3d_units as f32
    }

    fn add_triangles(&self, container: &mut Vec<Object2d>, set: &mut ShapePolySet) {
        set.cache_triangulation(false, false);
        for j in 0..set.triangulated_poly_count() {
            let polygon = set.triangulated_polygon(j as i32);
            for i in 0..polygon.get_triangle_count() {
                let (a, b, c) = polygon.get_triangle(i);
                container.push(Object2d::Triangle([self.to_sfvec2f(a), self.to_sfvec2f(b), self.to_sfvec2f(c)]));
            }
        }
    }

    pub fn add_text(&self, text: &Text, footprint: Option<&Footprint>, container: &mut Vec<Object2d>) {
        let shown = shown_text(&self.board, footprint, text, 0);
        if text.knockout {
            let mut final_poly = ShapePolySet::new();
            text_to_poly_set(&self.board, footprint, text, true, &mut final_poly, 0, self.max_error(), ErrorLoc::Inside);
            convert_polygon_to_triangles(&mut final_poly, container, self.biu_to_3d_units_f32());
            return;
        }
        let rotation = draw_rotation(&text.base, footprint.is_some());
        self.add_shown_text(text, &shown, rotation, container);
    }

    pub fn add_text_box(&self, textbox: &TextBox, footprint: Option<&Footprint>, container: &mut Vec<Object2d>) {
        let shown = textbox_shown_text(&self.board, footprint, textbox, 0);
        if footprint.is_none() && textbox.knockout {
            let mut final_poly = textbox_text_to_poly_set(&self.board, textbox, &shown, self.max_error());
            convert_polygon_to_triangles(&mut final_poly, container, self.biu_to_3d_units_f32());
        } else {
            self.add_shown_text(&textbox_text(&self.board, textbox), &shown, textbox.text.angle, container);
        }
        if !textbox.border_enabled {
            return;
        }
        let mut shape = Shape::new(textbox.shape.shape);
        shape.base = textbox.shape.clone();
        shape.layer = textbox.layer;
        if textbox.shape.shape == ShapeType::Rectangle {
            self.add_shape_with_style(&shape, container, UNDEFINED_LAYER, footprint);
        } else {
            let mut poly_list = ShapePolySet::new();
            textbox.shape.transform_shape_to_polygon_with_fill(&mut poly_list, 0, self.max_error(), ErrorLoc::Inside, false, true);
            convert_polygon_to_triangles(&mut poly_list, container, self.biu_to_3d_units_f32());
        }
    }

    pub fn add_table(&self, table: &Table, footprint: Option<&Footprint>, container: &mut Vec<Object2d>) {
        for (a, b, line) in draw_borders(&self.board, table) {
            add_round_segment_2d(container, self.to_sfvec2f(a), self.to_sfvec2f(b), self.to_3du(line.width) as f32);
        }
        for (index, cell) in table.cells.iter().enumerate() {
            if cell.col_span > 0 && cell.row_span > 0 {
                let shown = table_cell_shown_text(&self.board, footprint, table, index, 0);
                self.add_shown_text(&textbox_text(&self.board, &cell.textbox), &shown, cell.textbox.text.angle, container);
            }
        }
    }

    fn add_shown_text(&self, text: &Text, shown: &str, rotation: EdaAngle, container: &mut Vec<Object2d>) {
        let pen_width_3du = self.to_3du(text.base.effective_pen_width()) as f32;
        let shown = shown.to_string();
        let cache = text.base.render_cache.as_ref().filter(|c| text.base.is_outline_font() && c.text == shown && c.angle == rotation);
        if let Some(cache) = cache {
            for glyph in &cache.glyphs {
                let mut set = polygon_set(glyph.iter().filter_map(|polygon| {
                    let (outline, holes) = polygon.split_first()?;
                    Some((outline.points.clone(), holes.iter().map(|h| h.points.clone()).collect()))
                }));
                self.add_triangles(container, &mut set);
            }
            return;
        }
        let font = get_font(&text.base.font_name, text.base.bold, text.base.italic, &[]);
        for glyph in font.draw(&shown, text.base.pos, V2::ZERO, &attributes(&text.base, rotation), &Metrics::DEFAULT) {
            match &glyph {
                Glyph::Stroke(_) => {
                    for segment in glyph.stroke_segments() {
                        add_round_segment_2d(
                            container,
                            self.to_sfvec2f(segment.start),
                            self.to_sfvec2f(segment.end),
                            pen_width_3du,
                        );
                    }
                }
                Glyph::Outline(outline) => self.add_triangles(container, &mut glyph_polygons(&outline.polygons)),
            }
        }
    }

    pub fn dimension_shapes_of(&self, dimension: &Dimension, footprint: Option<&Footprint>) -> Vec<DimensionShape> {
        (self.dimension_shapes)(dimension, &shown_text(&self.board, footprint, &dimension.text, 0))
    }

    pub fn add_dimension(&self, dimension: &Dimension, footprint: Option<&Footprint>, container: &mut Vec<Object2d>) {
        self.add_text(&dimension.text, footprint, container);
        let linewidth = self.to_3du(dimension.line_thickness);
        for shape in self.dimension_shapes_of(dimension, footprint) {
            match shape {
                DimensionShape::Segment(a, b) => add_round_segment_2d(container, self.to_sfvec2f(a), self.to_sfvec2f(b), linewidth as f32),
                DimensionShape::Circle(center, radius) => {
                    let inner = (self.to_3du(radius) - linewidth / 2.0) as f32;
                    let outer = (self.to_3du(radius) + linewidth / 2.0) as f32;
                    add_ring_2d(container, self.to_sfvec2f(center), inner, outer);
                }
            }
        }
    }

    fn add_bar_code(&self, barcode: &crate::pcb::barcode::Barcode, footprint: Option<&Footprint>, container: &mut Vec<Object2d>) {
        let mut shape = ShapePolySet::new();
        barcode.transform_shape_to_polygon(&self.board, footprint, &mut shape, barcode.layer, 0, 0, ErrorLoc::Inside);
        shape.simplify();
        convert_polygon_to_triangles(&mut shape, container, self.biu_to_3d_units_f32());
    }

    pub fn add_footprint_shapes(
        &self,
        fp_index: usize,
        container: &mut Vec<Object2d>,
        layer: PcbLayerId,
        flags: &LayerFlags,
        runs: &mut ItemRuns,
    ) -> Result<(), ViewerError> {
        let footprint = &self.board.footprints[fp_index];
        runs.mark(container.len(), BoardItemRef::Field(fp_index as u32));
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
                self.add_text(&field.text, Some(footprint), container);
            }
        }
        runs.mark(container.len(), BoardItemRef::Other);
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
                        self.add_text(text, Some(footprint), container);
                    }
                }
                Drawing::TextBox(textbox) if textbox.layer == layer => self.add_text_box(textbox, Some(footprint), container),
                Drawing::Table(table) if table.layer == layer => self.add_table(table, Some(footprint), container),
                Drawing::Dimension(dimension) if item.layer() == layer => self.add_dimension(dimension, Some(footprint), container),
                Drawing::Shape(shape) if shape.layer_set().contains(layer) => self.add_shape(shape, container, layer, Some(footprint)),
                Drawing::Barcode(barcode) if barcode.layer == layer => self.add_bar_code(barcode, Some(footprint), container),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn create_track_with_margin(&self, track: &BoardTrack, container: &mut Vec<Object2d>, layer: PcbLayerId, margin: i32) {
        match track {
            BoardTrack::Via(via) => {
                let width_3du = self.to_3du(via.width(layer) + margin * 2) as f32;
                add_filled_circle_2d(container, self.to_sfvec2f(via.pos), (f64::from(width_3du) / 2.0) as f32);
            }
            BoardTrack::Track(track) => match track.mid {
                Some(mid) => self.create_arc_track(track, mid, container, layer, margin),
                None => {
                    let width_3du = self.to_3du(track.width + margin * 2) as f32;
                    add_round_segment_2d(container, self.to_sfvec2f(track.start), self.to_sfvec2f(track.end), width_3du);
                }
            },
        }
    }

    fn create_arc_track(&self, arc: &Track, mid: V2, container: &mut Vec<Object2d>, layer: PcbLayerId, margin: i32) {
        let center = calc_arc_center(arc.start, mid, arc.end);
        let radius = center.distance(arc.start).min(f64::from(i32::MAX) / 2.0);
        let degenerated = radius >= f64::from(i32::MAX) / 2.0
            || ((mid - arc.start).euclidean_norm() < 5 && (mid - arc.end).euclidean_norm() < 5);
        if degenerated {
            let segment = Track { mid: None, ..arc.clone() };
            self.create_track_with_margin(&BoardTrack::Track(segment), container, layer, margin);
            return;
        }
        let centre_d = crate::geom::V2D::from(center);
        let angle1 = GeomAngle::from_vector_d(crate::geom::V2D::from(mid) - centre_d)
            - GeomAngle::from_vector_d(crate::geom::V2D::from(arc.start) - centre_d);
        let angle2 = GeomAngle::from_vector_d(crate::geom::V2D::from(arc.end) - centre_d)
            - GeomAngle::from_vector_d(crate::geom::V2D::from(mid) - centre_d);
        let arc_angle = angle1.normalized180() + angle2.normalized180();
        let arcsegcount = get_arc_to_segment_count(ki_round(radius), self.max_error(), arc_angle);
        if radius < f64::MIN_POSITIVE || arc_angle.is_zero() {
            return;
        }
        let circlesegcount = if arcsegcount <= 1 {
            1
        } else {
            ki_round(f64::from(arcsegcount) * 360.0 / arc_angle.as_degrees().abs()).clamp(1, 128)
        };
        self.create_arc_segments(center, arc.start, arc_angle, circlesegcount, arc.width + margin * 2, container);
    }

    fn create_pad_with_margin(&self, fp_index: usize, pad_index: usize, container: &mut Vec<Object2d>, layer: PcbLayerId, margin: V2) {
        let pad = &self.board.footprints[fp_index].pads[pad_index];
        let max_error = self.max_error();
        let mut poly = ShapePolySet::new();
        let mut clearance = margin;
        if (clearance.x < 0 || clearance.x != clearance.y) && pad.shape(layer) != PadShape::Custom {
            let dummy_size = pad.size(layer) + clearance + clearance;
            if dummy_size.x <= 0 || dummy_size.y <= 0 {
                return;
            }
            let mut dummy = pad.clone();
            dummy.padstack.set_size(dummy_size, layer);
            dummy.transform_shape_to_polygon(&mut poly, layer, 0, max_error, ErrorLoc::Inside, self.board.design.max_error);
            clearance = V2::new(0, 0);
        } else if pad.shape(layer) == PadShape::Custom {
            pad.transform_shape_to_polygon(&mut poly, layer, 0, max_error, ErrorLoc::Inside, self.board.design.max_error);
        } else {
            let item = ItemRef::Pad { footprint: fp_index as u32, pad: pad_index as u32 };
            let flash = self.connectivity.flash_layer(&self.board, item, layer);
            let shapes = pad.build_effective_shapes(max_error);
            let compound = match pad.effective_shape(&shapes, layer, flash, &self.board) {
                PadEffectiveShape::Null => Vec::new(),
                PadEffectiveShape::Hole(hole) => vec![GeomShape::Segment(hole)],
                PadEffectiveShape::Circle(circle) => vec![GeomShape::Circle(circle)],
                PadEffectiveShape::Layer(l) => shapes.layers[&l].shapes().to_vec(),
            };
            for shape in &compound {
                match shape {
                    GeomShape::Segment(seg) => add_round_segment_2d(
                        container,
                        self.to_sfvec2f(seg.get_seg().a),
                        self.to_sfvec2f(seg.get_seg().b),
                        self.to_3du(seg.width() + clearance.x * 2) as f32,
                    ),
                    GeomShape::Circle(circle) => add_filled_circle_2d(
                        container,
                        self.to_sfvec2f(circle.center()),
                        self.to_3du(circle.radius() + clearance.x) as f32,
                    ),
                    GeomShape::Rect(rect) => {
                        let index = poly.new_outline();
                        let (position, size) = (rect.get_position(), rect.get_size());
                        poly.append(position, index, -1);
                        poly.append(V2::new(position.x + size.x, position.y), index, -1);
                        poly.append(position + size, index, -1);
                        poly.append(V2::new(position.x, position.y + size.y), index, -1);
                    }
                    GeomShape::Simple(simple) => {
                        poly.add_outline(simple.vertices());
                    }
                    GeomShape::PolySet(set) => poly.append_set(set),
                    GeomShape::Arc(arc) => {
                        let l = arc.convert_to_polyline(max_error, None);
                        for i in 0..l.segment_count() {
                            let seg = l.segment(i);
                            add_round_segment_2d(
                                container,
                                self.to_sfvec2f(seg.a),
                                self.to_sfvec2f(seg.b),
                                self.to_3du(arc.width() + clearance.x * 2) as f32,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        if !poly.is_empty() {
            if clearance.x != 0 {
                poly.inflate(clearance.x, CornerStrategy::RoundAllCorners, max_error, false);
            }
            convert_polygon_to_triangles(&mut poly, container, self.biu_to_3d_units_f32());
        }
    }

    pub fn create_pad_hole_shape(&self, pad: &Pad, container: &mut Vec<Object2d>, inflate_value: i32) {
        if !has_hole(pad) {
            return;
        }
        let slot = pad.effective_hole_shape();
        add_round_segment_2d(
            container,
            self.to_sfvec2f(slot.get_seg().a),
            self.to_sfvec2f(slot.get_seg().b),
            self.to_3du(slot.width() + inflate_value * 2) as f32,
        );
    }

    pub fn add_pads(&self, fp_index: usize, container: &mut Vec<Object2d>, layer: PcbLayerId, runs: &mut ItemRuns) {
        let footprint = &self.board.footprints[fp_index];
        for (pad_index, pad) in footprint.pads.iter().enumerate() {
            if !pad.is_on_layer(layer) {
                continue;
            }
            if layer.is_copper() {
                if !pad.is_on_copper_layer() {
                    continue;
                }
                let item = ItemRef::Pad { footprint: fp_index as u32, pad: pad_index as u32 };
                if !self.connectivity.flash_layer(&self.board, item, layer) {
                    continue;
                }
            }
            let margin = match layer {
                F_MASK | B_MASK => {
                    let expansion = pad.solder_mask_expansion(&self.board, Some(footprint), layer);
                    V2::new(expansion, expansion)
                }
                F_PASTE | B_PASTE => pad.solder_paste_margin(&self.board, Some(footprint), layer),
                _ => V2::new(0, 0),
            };
            runs.mark(container.len(), BoardItemRef::Pad { footprint: fp_index as u32, pad: pad_index as u32 });
            self.create_pad_with_margin(fp_index, pad_index, container, layer, margin);
        }
    }

    fn create_arc_segments(
        &self,
        centre: V2,
        start: V2,
        arc_angle: GeomAngle,
        circle_to_segments_count: i32,
        width: i32,
        container: &mut Vec<Object2d>,
    ) {
        if width == 0 {
            return;
        }
        let mut arc_angle = arc_angle;
        let delta = GeomAngle::degrees(360.0 / f64::from(circle_to_segments_count));
        let mut arc_start = start;
        let mut arc_end = start;
        if arc_angle != GeomAngle::degrees(360.0) {
            rotate_point_around(&mut arc_end, centre, -arc_angle);
        }
        if arc_angle < GeomAngle::degrees(0.0) {
            std::mem::swap(&mut arc_start, &mut arc_end);
            arc_angle = -arc_angle;
        }
        let width_3du = self.to_3du(width) as f32;
        let mut curr_end = arc_start;
        let mut curr_start = arc_start;
        let mut ii = delta;
        while ii < arc_angle {
            curr_end = arc_start;
            rotate_point_around(&mut curr_end, centre, -ii);
            add_round_segment_2d(container, self.to_sfvec2f(curr_start), self.to_sfvec2f(curr_end), width_3du);
            curr_start = curr_end;
            ii += delta;
        }
        if curr_end != arc_end {
            add_round_segment_2d(container, self.to_sfvec2f(curr_end), self.to_sfvec2f(arc_end), width_3du);
        }
    }

    fn shape_solder_mask_expansion(&self, shape: &Shape) -> i32 {
        let mut margin = shape.local_solder_mask_margin.unwrap_or(self.board.design.solder_mask_expansion);
        if margin < 0 && !shape.base.is_solid_fill() {
            margin = margin.max(-shape.base.width() / 2);
        }
        margin
    }

    pub fn add_shape(&self, shape: &Shape, container: &mut Vec<Object2d>, layer: PcbLayerId, parent: Option<&Footprint>) {
        self.add_shape_with_style(shape, container, layer, parent)
    }

    fn add_shape_with_style(&self, shape: &Shape, container: &mut Vec<Object2d>, layer: PcbLayerId, parent: Option<&Footprint>) {
        let base = &shape.base;
        let mut line_style = base.stroke.style;
        let mut linewidth = base.width();
        let mut margin = 0;
        let mut is_solid_fill = base.is_solid_fill();
        let mut is_hatched_fill = base.is_hatched_fill();
        let layers = shape.layer_set();
        if is_solder_mask_layer(layer) && shape.has_solder_mask && (layers.contains(F_CU) || layers.contains(B_CU)) {
            margin = self.shape_solder_mask_expansion(shape);
            linewidth += margin * 2;
            line_style = LineStyle::Solid;
            if is_hatched_fill {
                is_solid_fill = true;
                is_hatched_fill = false;
            }
        }
        let max_error = self.max_error();
        let linewidth_3du = self.to_3du(linewidth) as f32;
        let segment = |container: &mut Vec<Object2d>, a: V2, b: V2| {
            add_round_segment_2d(container, self.to_sfvec2f(a), self.to_sfvec2f(b), linewidth_3du)
        };
        if matches!(line_style, LineStyle::Default | LineStyle::Solid) || is_solid_fill {
            match base.shape {
                ShapeType::Circle => {
                    let center_3du = self.to_sfvec2f(base.shape_center(max_error));
                    let radius_3du = self.to_3du(base.radius());
                    let inner_r_3du = (radius_3du - f64::from(linewidth_3du) / 2.0) as f32;
                    let outer_r_3du = (radius_3du + f64::from(linewidth_3du) / 2.0) as f32;
                    if is_solid_fill || inner_r_3du <= 0.0 {
                        add_filled_circle_2d(container, center_3du, outer_r_3du);
                    } else {
                        add_ring_2d(container, center_3du, inner_r_3du, outer_r_3du);
                    }
                }
                ShapeType::Rectangle if is_solid_fill => {
                    let mut poly_list = ShapePolySet::new();
                    base.transform_shape_to_polygon(&mut poly_list, 0, max_error, ErrorLoc::Inside, false);
                    poly_list.simplify();
                    if margin != 0 {
                        poly_list.inflate(margin, CornerStrategy::RoundAllCorners, max_error, false);
                    }
                    convert_polygon_to_triangles(&mut poly_list, container, self.biu_to_3d_units_f32());
                }
                ShapeType::Rectangle if base.corner_radius > 0 => {
                    let (w, h) = (base.end.x - base.start.x, base.end.y - base.start.y);
                    let rr = RoundRect::new(ShapeRect::from_pos_size(base.start, w, h), base.corner_radius, false);
                    let mut poly = ShapePolySet::new();
                    rr.transform_to_polygon(&mut poly, max_error);
                    let mut r_outline: ShapeLineChain = poly.coutline(0).clone();
                    r_outline.set_closed(true);
                    for ii in 0..r_outline.point_count() {
                        segment(container, r_outline.cpoint(ii), r_outline.cpoint(ii + 1));
                    }
                    segment(container, r_outline.clast_point(), r_outline.cpoint(0));
                }
                ShapeType::Rectangle => {
                    let pts = base.rect_corners();
                    for i in 0..4 {
                        segment(container, pts[i], pts[(i + 1) % 4]);
                    }
                }
                ShapeType::Arc => {
                    let seg_count = self.circle_segment_count(base.bounding_box(max_error).size_max() as i32);
                    let arc_angle = GeomAngle::degrees(base.arc_angle().degrees());
                    self.create_arc_segments(base.arc_center, base.start, arc_angle, seg_count as i32, linewidth, container);
                }
                ShapeType::Segment => segment(container, base.start, base.end),
                ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc | ShapeType::Poly if base.shape != ShapeType::Poly || is_solid_fill => {
                    let mut poly_list = ShapePolySet::new();
                    base.transform_shape_to_polygon(&mut poly_list, 0, max_error, ErrorLoc::Inside, false);
                    poly_list.simplify();
                    if poly_list.is_empty() {
                        return;
                    }
                    if margin != 0 {
                        let corner = if margin >= 0 { CornerStrategy::RoundAllCorners } else { CornerStrategy::AllowAcuteCorners };
                        poly_list.inflate(margin, corner, max_error, false);
                    }
                    convert_polygon_to_triangles(&mut poly_list, container, self.biu_to_3d_units_f32());
                }
                ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc | ShapeType::Poly => {
                    let mut pts: Vec<V2> = base.poly.iter().filter_map(|polygon| polygon.first()).flat_map(|o| o.points.iter().copied()).collect();
                    while pts.len() < 4 {
                        let last = *pts.last().expect("a polygon shape has a point");
                        pts.push(last + V2::new(10, 10));
                    }
                    for i in 0..pts.len() - 1 {
                        segment(container, pts[i], pts[i + 1]);
                    }
                    segment(container, pts[pts.len() - 1], pts[0]);
                }
            }
        }
        if line_style != LineStyle::Default && line_style != LineStyle::Solid {
            let mut settings = RenderSettings::default();
            settings.dash_length_ratio = self.board.plot_params.dashed_line_dash_ratio;
            settings.gap_length_ratio = self.board.plot_params.dashed_line_gap_ratio;
            let geometry = if base.is_ellipse() {
                let chain = ShapeLineChain::from_points(&base.ellipse_points(max_error), base.shape == ShapeType::Ellipse);
                vec![GeomShape::LineChain(Box::new(chain))]
            } else if base.shape == ShapeType::Bezier {
                vec![GeomShape::LineChain(Box::new(ShapeLineChain::from_points(&base.bezier_points(max_error), false)))]
            } else {
                base.make_effective_shapes(true, false, max_error)
            };
            for piece in &geometry {
                stroke(piece, line_style, base.width(), &settings, &mut |a, b| segment(container, a, b));
            }
        }
        if is_hatched_fill {
            let mut hatching = shape_hatching(&self.board, shape, parent);
            convert_polygon_to_triangles(&mut hatching, container, self.biu_to_3d_units_f32());
        }
    }

    pub fn add_solid_areas_shapes(&self, zone: &Zone, container: &mut Vec<Object2d>, layer: PcbLayerId) {
        let mut fill = zone.fill_poly_set(layer);
        convert_polygon_to_triangles(&mut fill, container, self.biu_to_3d_units_f32());
    }

    pub fn build_pad_outline_as_segments(&self, pad: &Pad, layer: PcbLayerId, container: &mut Vec<Object2d>, width: i32) {
        if pad.shape(layer) == PadShape::Circle {
            let center_3du = self.to_sfvec2f(pad.shape_pos(layer));
            let radius = pad.size(layer).x / 2;
            let inner_radius_3du = ((f64::from(radius) - f64::from(width) / 2.0) * self.biu_to_3d_units) as f32;
            let outer_radius_3du = ((f64::from(radius) + f64::from(width) / 2.0) * self.biu_to_3d_units) as f32;
            add_ring_2d(container, center_3du, inner_radius_3du, outer_radius_3du);
        } else {
            let corners = pad_effective_polygon(pad, layer, self.max_error(), ErrorLoc::Inside);
            let path = corners.coutline(0);
            for j in 0..path.point_count() {
                add_round_segment_2d(
                    container,
                    self.to_sfvec2f(path.cpoint(j)),
                    self.to_sfvec2f(path.cpoint(j + 1)),
                    self.to_3du(width) as f32,
                );
            }
        }
    }
}
