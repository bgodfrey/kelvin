// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/cadstar_pcb_archive_loader.cpp (drawCadstarText, drawCadstarShape, the vertex and polygon helpers, applyTextCode) and common/io/cadstar/cadstar_archive_parser.cpp (FixTextPositionNoAlignment).

use crate::font::fontconfig::{find_font, FindResult};
use crate::font::{get_font, Metrics};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::{unwound, EdaAngle as GeomAngle};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint_flip::flip_layer;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{EdaShape, FillType, LineStyle, PolySet, Shape, ShapeType, Stroke, ARC_HIGH_DEF};
use crate::pcb::text::{EdaText, HAlign, Text, VAlign};
use crate::pcb::trigo::{rotate_point, rotate_point_about, EdaAngle, ANGLE_90};
use crate::pcb::units::{ki_round, mils_to_iu};
use crate::pcb::zone::{HatchStyle, Zone, ZoneFillMode};

use super::archive_parser::{Alignment, Point, Shape as CadstarShape, ShapeType as CadstarShapeType, Vertex, VertexType, FONT_BOLD, TXT_HEIGHT_RATIO};
use super::archive_items::Text as CadstarText;
use crate::import::common::layer_mapping::all_board_tech_mask;

use super::pcb_loader::CadstarPcbArchiveLoader;

#[derive(Debug, Clone, Copy)]
pub(super) struct Transform {
    pub move_vector: V2,
    pub rotation_angle: f64,
    pub scaling_factor: f64,
    pub centre: V2,
    pub mirror_invert: bool,
}

impl Transform {
    pub const NONE: Transform = Transform { move_vector: V2 { x: 0, y: 0 }, rotation_angle: 0.0, scaling_factor: 1.0, centre: V2 { x: 0, y: 0 }, mirror_invert: false };
}

#[derive(Debug, Clone)]
pub(super) struct VertexShape {
    pub shape: Shape,
    pub ends_swapped: bool,
}

pub(super) fn normalize_negative(angle: EdaAngle) -> EdaAngle {
    let mut value = unwound(angle.0);
    while value <= -360.0 {
        value += 360.0;
    }
    while value > 0.0 {
        value -= 360.0;
    }
    EdaAngle(value)
}

fn mirror_x(point: V2, centre_x: i32) -> V2 {
    V2::new(-(point.x - centre_x) + centre_x, point.y)
}

pub(super) fn flip_eda_shape_left_right(shape: &mut EdaShape, centre: V2) {
    match shape.shape {
        ShapeType::Segment | ShapeType::Rectangle | ShapeType::Circle => {
            shape.start = mirror_x(shape.start, centre.x);
            shape.end = mirror_x(shape.end, centre.x);
        }
        ShapeType::Arc => {
            shape.start = mirror_x(shape.start, centre.x);
            shape.end = mirror_x(shape.end, centre.x);
            shape.arc_center = mirror_x(shape.arc_center, centre.x);
            std::mem::swap(&mut shape.start, &mut shape.end);
        }
        ShapeType::Poly => {
            for chain in shape.poly.iter_mut().flatten() {
                for point in &mut chain.points {
                    *point = mirror_x(*point, centre.x);
                }
            }
        }
        ShapeType::Bezier => {
            shape.start = mirror_x(shape.start, centre.x);
            shape.end = mirror_x(shape.end, centre.x);
            shape.bezier_c1 = mirror_x(shape.bezier_c1, centre.x);
            shape.bezier_c2 = mirror_x(shape.bezier_c2, centre.x);
        }
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            shape.ellipse.mirror(centre, true);
            shape.update_ellipse_ends();
        }
    }
}

fn scale_eda_shape(shape: &mut EdaShape, scale: f64) {
    let scale_pt = |pt: &mut V2| *pt = V2::new(ki_round(f64::from(pt.x) * scale), ki_round(f64::from(pt.y) * scale));
    if shape.shape == ShapeType::Arc {
        scale_pt(&mut shape.arc_center);
    }
    scale_pt(&mut shape.start);
    scale_pt(&mut shape.end);
}

pub(super) fn model_chain(chain: &ShapeLineChain) -> LineChain {
    let mut out = LineChain::default();
    for i in 0..chain.point_count() {
        out.append(chain.cpoint(i));
    }
    out.set_closed(chain.is_closed());
    out
}

pub(super) fn model_poly_set(poly: &ShapePolySet) -> PolySet {
    (0..poly.outline_count()).map(|i| vec![model_chain(poly.coutline(i))]).collect()
}

pub(super) fn flip_text_left_right(board: &crate::pcb::board::Board, text: &mut Text, centre: V2) {
    text.base.pos.x = -(text.base.pos.x - centre.x) + centre.x;
    text.base.set_text_angle(-text.base.angle);
    text.layer = flip_layer(board, text.layer);
    if is_side_specific(text.layer) {
        text.base.mirrored = !text.base.mirrored;
    }
}

pub(super) fn is_side_specific(layer: PcbLayerId) -> bool {
    all_board_tech_mask().or(Lset::all_cu()).contains(layer)
}

pub(super) fn offset_text(text: &mut EdaText, offset: V2) {
    if offset == V2::new(0, 0) {
        return;
    }
    text.pos += offset;
    text.render_cache = None;
}

pub(super) fn fix_text_position_no_alignment(text: &mut EdaText) {
    if text.text.is_empty() {
        return;
    }
    let font = get_font(&text.font_name, text.bold, text.italic, &[]);
    let interline = ki_round(font.interline(f64::from(text.size.y), &Metrics::DEFAULT));
    let mut position_offset = rotate_point(V2::new(0, interline), text.angle);
    let mut num_extra_lines = text.text.matches('\n').count() as i32;
    if text.text.ends_with('\n') {
        num_extra_lines -= 1;
    }
    position_offset.x *= num_extra_lines;
    position_offset.y *= num_extra_lines;
    offset_text(text, position_offset);
}

pub(super) fn apply_alignment(text: &mut EdaText, alignment: Alignment) {
    let (v, h) = match alignment {
        Alignment::NoAlignment | Alignment::BottomLeft => (VAlign::Bottom, HAlign::Left),
        Alignment::BottomCenter => (VAlign::Bottom, HAlign::Center),
        Alignment::BottomRight => (VAlign::Bottom, HAlign::Right),
        Alignment::CenterLeft => (VAlign::Center, HAlign::Left),
        Alignment::CenterCenter => (VAlign::Center, HAlign::Center),
        Alignment::CenterRight => (VAlign::Center, HAlign::Right),
        Alignment::TopLeft => (VAlign::Top, HAlign::Left),
        Alignment::TopCenter => (VAlign::Top, HAlign::Center),
        Alignment::TopRight => (VAlign::Top, HAlign::Right),
    };
    text.v_align = v;
    text.h_align = h;
}

impl CadstarPcbArchiveLoader<'_> {
    fn request_font(&mut self, name: &str, bold: bool, italic: bool) {
        if name.is_empty() || name.starts_with(crate::font::KICAD_FONT_NAME) {
            return;
        }
        if !self.fonts_reported.insert((name.to_string(), bold, italic)) {
            return;
        }
        if let Some(found) = find_font(name, bold, italic, &[]) && found.result == FindResult::Substitute {
            self.message(format!("Font '{name}' not found; substituting '{}'.", found.name));
        }
    }

    pub(super) fn apply_text_code(&mut self, text: &mut EdaText, text_code_id: &str) {
        let tc = self.get_text_code(text_code_id);
        text.stroke_width = self.get_kicad_length(tc.line_width);
        if tc.font.modifier1 == FONT_BOLD {
            if !text.bold {
                if text.is_outline_font() {
                    self.request_font(&text.font_name.clone(), true, text.italic);
                } else {
                    let size = text.size.x.min(text.size.y);
                    text.stroke_width = ki_round(f64::from(size) / 5.0);
                }
            }
            text.bold = true;
        }
        if tc.font.italic {
            if !text.italic && text.is_outline_font() {
                self.request_font(&text.font_name.clone(), text.bold, true);
            }
            text.italic = true;
        }
        let mut text_size = V2::new(self.get_kicad_length(tc.width), 0);
        if text_size.x == 0 {
            text_size.x = self.get_kicad_length(tc.height);
        }
        text_size.y = ki_round(TXT_HEIGHT_RATIO * f64::from(self.get_kicad_length(tc.height)));
        if text_size.x == 0 || text_size.y == 0 {
            let size = mils_to_iu(50.0);
            text.set_text_size(V2::new(size, size));
        } else {
            text.set_text_size(text_size);
        }
        self.request_font(&tc.font.name, tc.font.modifier1 == FONT_BOLD, tc.font.italic);
        text.font_name = if tc.font.name.starts_with(crate::font::KICAD_FONT_NAME) { String::new() } else { tc.font.name.clone() };
        text.render_cache = None;
    }

    pub(super) fn get_shape_from_vertex(&self, cadstar_start_point: Point, vertex: &Vertex, t: &Transform) -> VertexShape {
        let start_point = self.get_kicad_point(cadstar_start_point.v2());
        let end_point = self.get_kicad_point(vertex.end.v2());
        let center_point = if matches!(vertex.type_, VertexType::AnticlockwiseSemicircle | VertexType::ClockwiseSemicircle) {
            (start_point + end_point) / 2.0
        } else {
            self.get_kicad_point(vertex.center.v2())
        };
        let mut ends_swapped = false;
        let mut shape = match vertex.type_ {
            VertexType::Point => {
                let mut shape = Shape::new(ShapeType::Segment);
                shape.base.start = start_point;
                shape.base.end = end_point;
                shape
            }
            _ => {
                let cw = matches!(vertex.type_, VertexType::ClockwiseSemicircle | VertexType::ClockwiseArc);
                let mut shape = Shape::new(ShapeType::Arc);
                shape.base.arc_center = center_point;
                shape.base.start = start_point;
                let d = |p: V2| EdaAngle::from_vector(f64::from(p.x - center_point.x), f64::from(p.y - center_point.y));
                let mut arc_angle = (d(end_point) - d(start_point)).normalized();
                if !cw {
                    arc_angle = normalize_negative(arc_angle);
                }
                shape.base.set_arc_angle_and_end(arc_angle, true);
                ends_swapped = arc_angle < EdaAngle(0.0);
                shape
            }
        };
        if t.mirror_invert {
            flip_eda_shape_left_right(&mut shape.base, t.centre);
            shape.layer = flip_layer(&self.board, shape.layer);
        }
        if t.scaling_factor != 1.0 {
            shape.base.move_by(V2::new(-t.centre.x, -t.centre.y));
            scale_eda_shape(&mut shape.base, t.scaling_factor);
            shape.base.move_by(t.centre);
        }
        if t.rotation_angle != 0.0 {
            shape.base.rotate(t.centre, EdaAngle(t.rotation_angle / 10.0), self.board.design.max_error);
        }
        if t.move_vector != V2::new(0, 0) {
            shape.base.move_by(t.move_vector);
        }
        VertexShape { shape, ends_swapped }
    }

    pub(super) fn get_shapes_from_vertices(&self, vertices: &[Vertex], t: &Transform) -> Vec<VertexShape> {
        if vertices.len() < 2 {
            return Vec::new();
        }
        let mut shapes = Vec::new();
        let mut prev = &vertices[0];
        for cur in &vertices[1..] {
            shapes.push(self.get_shape_from_vertex(prev.end, cur, t));
            prev = cur;
        }
        shapes
    }

    pub(super) fn get_poly_set_from_cadstar_shape(&self, shape: &CadstarShape, line_thickness: i32, t: &Transform) -> ShapePolySet {
        let mut poly_set = ShapePolySet::new();
        poly_set.add_outline(&get_line_chain_from_shapes(&self.get_shapes_from_vertices(&shape.vertices, t)));
        for cutout in &shape.cutouts {
            poly_set.add_hole(&get_line_chain_from_shapes(&self.get_shapes_from_vertices(&cutout.vertices, t)), -1);
        }
        poly_set.clear_arcs();
        if line_thickness > 0 {
            poly_set.inflate(line_thickness / 2, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
        }
        poly_set
    }

    pub(super) fn get_zone_from_cadstar_shape(&self, shape: &CadstarShape, line_thickness: i32) -> Zone {
        let mut zone = Zone::new();
        if shape.type_ == CadstarShapeType::Hatched {
            zone.fill_mode = ZoneFillMode::HatchPattern;
            zone.hatch_style = HatchStyle::DiagonalFull;
        } else {
            zone.hatch_style = HatchStyle::NoHatch;
        }
        let polygon = self.get_poly_set_from_cadstar_shape(shape, line_thickness, &Transform::NONE);
        if polygon.outline_count() > 0 {
            zone.outline.push(model_chain(polygon.coutline(0)));
            for i in 0..polygon.hole_count(0) {
                zone.outline.push(model_chain(polygon.chole(0, i)));
            }
        }
        zone
    }

    fn draw_cadstar_vertices_as_shapes(&self, vertices: &[Vertex], layer: PcbLayerId, line_thickness: i32, t: &Transform) -> Vec<Shape> {
        self.get_shapes_from_vertices(vertices, t)
            .into_iter()
            .map(|vs| {
                let mut shape = vs.shape;
                shape.base.stroke = Stroke::new(line_thickness, LineStyle::Solid);
                shape.set_layer(layer);
                shape
            })
            .collect()
    }

    pub(super) fn draw_cadstar_shape(&mut self, shape: &CadstarShape, layer: PcbLayerId, line_thickness: i32, t: &Transform) -> Vec<Shape> {
        let draw_as_outline = |this: &Self| {
            let mut shapes = this.draw_cadstar_vertices_as_shapes(&shape.vertices, layer, line_thickness, t);
            for cutout in &shape.cutouts {
                shapes.extend(this.draw_cadstar_vertices_as_shapes(&cutout.vertices, layer, line_thickness, t));
            }
            shapes
        };
        if matches!(shape.type_, CadstarShapeType::OpenShape | CadstarShapeType::Outline) || shape.vertices.len() < 3 {
            return draw_as_outline(self);
        }
        let mut poly_shape = Shape::new(ShapeType::Poly);
        poly_shape.base.fill = if shape.type_ == CadstarShapeType::Solid {
            FillType::FilledShape
        } else if self.get_hatch_code_angle(&shape.hatch_code_id) > ANGLE_90 {
            FillType::ReverseHatch
        } else {
            FillType::Hatch
        };
        let mut shape_polys = self.get_poly_set_from_cadstar_shape(shape, -1, t);
        shape_polys.fracture(true);
        poly_shape.base.poly = model_poly_set(&shape_polys);
        poly_shape.base.stroke = Stroke::new(line_thickness, LineStyle::Solid);
        poly_shape.set_layer(layer);
        vec![poly_shape]
    }

    pub(super) fn add_shapes_to_board(&mut self, shapes: Vec<Shape>, group_id: &str) {
        for shape in shapes {
            if !group_id.is_empty() {
                self.add_to_group(group_id, shape.uuid);
            }
            self.board.drawings.push(Drawing::Shape(shape));
        }
    }

    pub(super) fn add_to_group(&mut self, group_id: &str, uuid: Kiid) {
        if let Some(&index) = self.group_map.get(group_id) {
            let members = &mut self.board.groups[index].members;
            if !members.contains(&uuid) {
                members.push(uuid);
            }
        }
    }

    pub(super) fn draw_cadstar_text(&mut self, cadstar_text: &CadstarText, group_id: &str, layer_override: &str, t: &Transform) {
        let mut txt = Text::new_on_board();
        txt.base.text = cadstar_text.text.clone();
        let rotation_angle = EdaAngle(t.rotation_angle / 10.0);
        let mut rotated_text_pos = rotate_point_about(self.get_kicad_point(cadstar_text.position.v2()), t.centre, rotation_angle);
        rotated_text_pos.x = ki_round(f64::from(rotated_text_pos.x - t.centre.x) * t.scaling_factor);
        rotated_text_pos.y = ki_round(f64::from(rotated_text_pos.y - t.centre.y) * t.scaling_factor);
        rotated_text_pos += t.centre;
        txt.base.pos = rotated_text_pos;
        txt.base.set_text_angle(self.get_angle(cadstar_text.orient_angle) + rotation_angle);
        txt.base.mirrored = cadstar_text.mirror;
        self.apply_text_code(&mut txt.base, &cadstar_text.text_code_id);
        apply_alignment(&mut txt.base, cadstar_text.alignment);
        if t.mirror_invert {
            flip_text_left_right(&self.board, &mut txt, t.centre);
        }
        if t.scaling_factor != 1.0 {
            let unscaled_size = txt.base.size;
            let unscaled_thickness = txt.base.stroke_width;
            txt.base.set_text_size(V2::new(
                ki_round(f64::from(unscaled_size.x) * t.scaling_factor),
                ki_round(f64::from(unscaled_size.y) * t.scaling_factor),
            ));
            txt.base.stroke_width = ki_round(f64::from(unscaled_thickness) * t.scaling_factor);
        }
        offset_text(&mut txt.base, t.move_vector);
        if cadstar_text.alignment == Alignment::NoAlignment {
            fix_text_position_no_alignment(&mut txt.base);
        }
        let layers_to_draw_on = if layer_override.is_empty() { cadstar_text.layer_id.as_str() } else { layer_override };
        if self.is_layer_set(layers_to_draw_on) {
            for layer in self.get_kicad_layer_set(layers_to_draw_on).seq() {
                let mut new_txt = txt.clone();
                new_txt.layer = layer;
                new_txt.uuid = Kiid::random();
                if !group_id.is_empty() {
                    self.add_to_group(group_id, new_txt.uuid);
                }
                self.board.drawings.push(Drawing::Text(Box::new(new_txt)));
            }
        } else {
            txt.layer = self.get_kicad_layer(layers_to_draw_on);
            if !group_id.is_empty() {
                self.add_to_group(group_id, txt.uuid);
            }
            self.board.drawings.push(Drawing::Text(Box::new(txt)));
        }
    }
}

pub(super) fn get_line_chain_from_shapes(shapes: &[VertexShape]) -> ShapeLineChain {
    let mut line_chain = ShapeLineChain::new();
    for vs in shapes {
        let shape = &vs.shape.base;
        match shape.shape {
            ShapeType::Arc => {
                let mut arc = ShapeArc::from_center(shape.arc_center, shape.start, GeomAngle::degrees(shape.arc_angle().0), 0);
                if vs.ends_swapped {
                    arc.reverse();
                }
                line_chain.append_arc(&arc);
            }
            ShapeType::Segment => {
                line_chain.append(shape.start, false);
                line_chain.append(shape.end, false);
            }
            _ => {}
        }
    }
    if line_chain.point_count() > 0 && line_chain.cpoint(0) != line_chain.cpoint(line_chain.point_count() - 1) {
        let first = line_chain.cpoint(0);
        line_chain.append(first, false);
    }
    line_chain.set_closed(true);
    line_chain
}
