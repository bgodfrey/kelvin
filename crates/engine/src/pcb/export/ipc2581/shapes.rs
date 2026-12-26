// Port of KiCad 10.0.8 pcbnew/pcb_io/ipc2581/pcb_io_ipc2581.cpp (addFillDesc, addLineDesc, addKnockoutText, addText,
// addShape, addSlotCavity, addLocationNode, addPolygonNode, addPolygonCutouts, addOutlineNode, addContourNode).

use std::collections::VecDeque;

use crate::font::get_font;
use crate::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::{Polygon, ShapePolySet};
use crate::geom::V2;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib, RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_BOTTOM_RIGHT, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_TOP_RIGHT};
use crate::pcb::padstack::{DrillShape, PadShape};
use crate::pcb::shape::{EdaShape, FillType, LineStyle, PolySet, Shape, ShapeType, ARC_HIGH_DEF};
use crate::pcb::text::{EdaText, Text};
use crate::pcb::text_polygons::{attributes, text_to_poly_set};
use crate::pcb::trigo::{EdaAngle, ANGLE_0, ANGLE_90};
use crate::pcb::units::ki_round;

use super::super::layer_items::{text_parts, TextPart};
use super::super::hash_eda::{pad_key, shape_key, HASH_POS, REL_COORD};
use super::xml::NodeId;
use super::Ipc2581Writer;

pub(crate) fn shape_poly_set(poly: &PolySet) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for polygon in poly {
        let outline = set.new_outline();
        for (index, chain) in polygon.iter().enumerate() {
            let hole = if index == 0 { -1 } else { set.new_hole(outline) };
            for &point in &chain.points {
                set.append(point, outline, hole);
            }
        }
    }
    set
}

impl Ipc2581Writer<'_> {
    pub(super) fn add_fill_desc(&mut self, node: NodeId, fill: FillType, force: bool) {
        if fill == FillType::FilledShape {
            if force {
                let desc = self.append_node(node, "FillDesc");
                self.add_attribute(desc, "fillProperty", "FILL");
            }
        } else {
            let desc = self.append_node(node, "FillDesc");
            self.add_attribute(desc, "fillProperty", "HOLLOW");
        }
    }

    pub(super) fn add_line_desc(&mut self, node: NodeId, width: i32, dash: LineStyle, force: bool) {
        if width < 0 {
            return;
        }
        let entry = if force {
            node
        } else {
            let name = format!("LINE_{}", self.line_dict.len() + 1);
            let key = (width, dash as i32);
            let inserted = !self.line_dict.contains_key(&key);
            let id = self.line_dict.entry(key).or_insert(name.clone()).clone();
            let reference = self.append_node(node, "LineDescRef");
            self.add_attribute(reference, "id", &id);
            if !inserted {
                return;
            }
            let entry = self.append_node(self.line_node, "EntryLineDesc");
            self.add_attribute(entry, "id", &name);
            entry
        };
        let line = self.append_node(entry, "LineDesc");
        self.add_float_attribute(line, "lineWidth", self.scale * f64::from(width));
        self.add_attribute(line, "lineEnd", "ROUND");
        let property = match dash {
            LineStyle::Dot => Some("DOTTED"),
            LineStyle::Dash => Some("DASHED"),
            LineStyle::DashDot => Some("CENTER"),
            LineStyle::DashDotDot => Some("PHANTOM"),
            _ => None,
        };
        if let Some(property) = property {
            self.add_attribute(line, "lineProperty", property);
        }
    }

    pub(super) fn add_knockout_text(&mut self, node: NodeId, footprint: Option<&Footprint>, text: &Text) {
        let mut final_poly = ShapePolySet::new();
        text_to_poly_set(self.board, footprint, text, text.knockout, &mut final_poly, 0, ARC_HIGH_DEF, ErrorLoc::Inside);
        final_poly.fracture(true);
        let outline_count = final_poly.outline_count();
        if outline_count == 0 {
            return;
        }
        if outline_count == 1 {
            self.add_contour_node(node, &final_poly, 0, FillType::FilledShape, 0, LineStyle::Solid);
            return;
        }
        let special = self.append_node(node, "UserSpecial");
        for index in 0..outline_count {
            self.add_contour_node(special, &final_poly, index, FillType::FilledShape, 0, LineStyle::Solid);
        }
    }

    fn add_text_strokes(&mut self, text_node: NodeId, points: &VecDeque<V2>, stroke_width: i32) {
        let line = if points.len() < 3 {
            let line = self.append_node(text_node, "Line");
            self.add_xy(line, points[0], Some(("startX", "startY")));
            self.add_xy(line, points[points.len() - 1], Some(("endX", "endY")));
            line
        } else {
            let line = self.append_node(text_node, "Polyline");
            let begin = self.append_node(line, "PolyBegin");
            self.add_xy(begin, points[0], None);
            self.add_step_run_of(line, points.iter().skip(1).copied());
            line
        };
        self.add_line_desc(line, stroke_width, LineStyle::Solid, false);
    }

    pub(super) fn add_text(&mut self, node: NodeId, text: &EdaText, shown: &str, rotation: EdaAngle) {
        let font = get_font(&text.font_name, text.bold, text.italic, &[]);
        let mut attrs = attributes(text, rotation);
        attrs.stroke_width = text.effective_pen_width();
        attrs.multiline = false;
        let text_node = self.append_node(node, "UserSpecial");
        for part in text_parts(&font, shown, text.pos, &attrs) {
            match part {
                TextPart::Strokes(points) => self.add_text_strokes(text_node, &points, attrs.stroke_width),
                TextPart::Outline(chain) => {
                    let outline_node = self.append_node(text_node, "Outline");
                    let poly_node = self.append_node(outline_node, "Polygon");
                    self.add_line_desc(outline_node, 0, LineStyle::Solid, false);
                    let pts = chain.cpoints();
                    let begin = self.append_node(poly_node, "PolyBegin");
                    self.add_xy(begin, pts[0], None);
                    self.add_step_run(poly_node, pts);
                }
            }
        }
        if !self.doc.has_children(text_node) {
            self.doc.remove_child(node, text_node);
        }
    }

    pub(super) fn add_pad_shape(
        &mut self,
        node: NodeId,
        pad: &Pad,
        footprint: Option<&Footprint>,
        layer: PcbLayerId,
        flash_layer: impl Fn(PcbLayerId) -> bool,
    ) {
        let max_error = self.board.design.max_error;
        let mut expansion = V2::ZERO;
        if layer == F_MASK || layer == B_MASK {
            let margin = 2 * pad.solder_mask_expansion(self.board, footprint, layer);
            expansion = V2::new(margin, margin);
        }
        if layer == F_PASTE || layer == B_PASTE {
            let margin = pad.solder_paste_margin(self.board, footprint, layer);
            expansion = V2::new(2 * margin.x, 2 * margin.y);
        }
        let key = format!("{} {},{}", pad_key(self.board, pad, footprint, 0, flash_layer), expansion.x, expansion.y);
        if let Some(id) = self.std_shape_dict.get(&key).cloned() {
            let reference = self.append_node(node, "StandardPrimitiveRef");
            self.add_attribute(reference, "id", &id);
            return;
        }
        let props = pad.padstack.copper_layer(F_CU).shape.clone();
        let index = self.std_shape_dict.len() + 1;
        let size = props.size;
        let pad_size = (f64::from(size.x) + f64::from(expansion.x), f64::from(size.y) + f64::from(expansion.y));
        let shape_std = self.shape_std_node;
        let add_entry = |writer: &mut Self, prefix: &str| -> (String, NodeId) {
            let name = format!("{prefix}_{index}");
            writer.std_shape_dict.insert(key.clone(), name.clone());
            let entry = writer.append_node(shape_std, "EntryStandard");
            writer.add_attribute(entry, "id", &name);
            (name, entry)
        };
        let name = match props.shape {
            PadShape::Circle => {
                let (name, entry) = add_entry(self, "CIRCLE");
                let circle = self.append_node(entry, "Circle");
                self.add_float_attribute(circle, "diameter", self.scale * f64::from(expansion.x + size.x));
                name
            }
            PadShape::Rectangle => {
                let (name, entry) = add_entry(self, "RECT");
                let rect = self.append_node(entry, "RectCenter");
                self.add_float_attribute(rect, "width", self.scale * pad_size.0.abs());
                self.add_float_attribute(rect, "height", self.scale * pad_size.1.abs());
                name
            }
            PadShape::Oval => {
                let (name, entry) = add_entry(self, "OVAL");
                let oval = self.append_node(entry, "Oval");
                self.add_float_attribute(oval, "width", self.scale * pad_size.0);
                self.add_float_attribute(oval, "height", self.scale * pad_size.1);
                name
            }
            PadShape::RoundRect => {
                let (name, entry) = add_entry(self, "ROUNDRECT");
                let rect = self.append_node(entry, "RectRound");
                self.add_float_attribute(rect, "width", self.scale * pad_size.0);
                self.add_float_attribute(rect, "height", self.scale * pad_size.1);
                let base_radius = pad.padstack.round_rect_radius(F_CU);
                let radius_margin = expansion.x.max(expansion.y) / 2;
                let max_radius = ki_round(pad_size.0.min(pad_size.1) / 2.0).max(0);
                let radius = (base_radius + radius_margin).clamp(0, max_radius);
                self.add_float_attribute(rect, "radius", self.scale * f64::from(radius));
                for corner in ["upperRight", "upperLeft", "lowerRight", "lowerLeft"] {
                    self.add_attribute(rect, corner, "true");
                }
                name
            }
            PadShape::ChamferedRect => {
                let (name, entry) = add_entry(self, "RECTCHAMFERED");
                let rect = self.append_node(entry, "RectCham");
                self.add_float_attribute(rect, "width", self.scale * pad_size.0);
                self.add_float_attribute(rect, "height", self.scale * pad_size.1);
                let shorter_side = pad_size.0.min(pad_size.1) as i32;
                let chamfer = ki_round(props.chamfered_rect_ratio * f64::from(shorter_side)).max(0);
                self.add_float_attribute(rect, "chamfer", self.scale * f64::from(chamfer));
                let positions = props.chamfered_rect_positions;
                for (flag, corner) in [
                    (RECT_CHAMFER_TOP_LEFT, "upperLeft"),
                    (RECT_CHAMFER_TOP_RIGHT, "upperRight"),
                    (RECT_CHAMFER_BOTTOM_LEFT, "lowerLeft"),
                    (RECT_CHAMFER_BOTTOM_RIGHT, "lowerRight"),
                ] {
                    if positions & flag != 0 {
                        self.add_attribute(rect, corner, "true");
                    }
                }
                name
            }
            PadShape::Trapezoid => {
                let (name, entry) = add_entry(self, "TRAPEZOID");
                let delta = props.trapezoid_delta_size;
                let (dx, dy, ddx, ddy) = (size.x / 2, size.y / 2, delta.x / 2, delta.y / 2);
                let mut outline = ShapePolySet::new();
                let index = outline.new_outline();
                for (x, y) in [(-dx - ddy, dy + ddx), (dx + ddy, dy - ddx), (dx - ddy, -dy + ddx), (-dx + ddy, -dy - ddx)] {
                    outline.append(V2::new(x, y), index, -1);
                }
                if expansion.x != 0 {
                    outline.inflate_with_linked_holes(expansion.x, CornerStrategy::RoundAllCorners, max_error);
                }
                self.add_contour_node(entry, &outline, 0, FillType::FilledShape, 0, LineStyle::Solid);
                name
            }
            PadShape::Custom => {
                let (name, entry) = add_entry(self, "CUSTOM");
                let mut shape = pad.merge_primitives_as_polygon(F_CU, max_error, ErrorLoc::Inside);
                if expansion != V2::ZERO {
                    shape.inflate_with_linked_holes(expansion.x.max(expansion.y), CornerStrategy::RoundAllCorners, max_error);
                }
                self.add_contour_node(entry, &shape, 0, FillType::FilledShape, 0, LineStyle::Solid);
                name
            }
        };
        let reference = self.append_node(node, "StandardPrimitiveRef");
        self.add_attribute(reference, "id", &name);
    }

    pub(super) fn add_shape(&mut self, node: NodeId, shape: &Shape, footprint: Option<&Footprint>, inline: bool) {
        self.add_eda_shape(node, &shape.base, shape_key(shape, footprint, HASH_POS | REL_COORD), inline);
    }

    pub(super) fn add_eda_shape(&mut self, node: NodeId, base: &EdaShape, key: String, inline: bool) {
        let mut key = key;
        if base.shape == ShapeType::Rectangle {
            key.push_str(&format!(" radius {}", base.corner_radius));
        }
        if !inline {
            if let Some(id) = self.user_shape_dict.get(&key).cloned() {
                let reference = self.append_node(node, "UserPrimitiveRef");
                self.add_attribute(reference, "id", &id);
                return;
            }
        }
        let (stroke_width, dash) = (base.stroke.width, base.stroke.style);
        let mut name = None;
        match base.shape {
            ShapeType::Circle if inline => {
                let radius = base.radius();
                let polyline = self.append_node(node, "Polyline");
                let center = base.start;
                let start = V2::new(center.x + radius, center.y);
                let mid = V2::new(center.x - radius, center.y);
                let begin = self.append_node(polyline, "PolyBegin");
                self.add_xy(begin, start, None);
                for end in [mid, start] {
                    let arc = self.append_node(polyline, "PolyStepCurve");
                    self.add_xy(arc, end, None);
                    self.add_xy(arc, center, Some(("centerX", "centerY")));
                    self.add_attribute(arc, "clockwise", "true");
                }
                self.add_line_desc(polyline, stroke_width, dash, true);
            }
            ShapeType::Circle => {
                let id = format!("UCIRCLE_{}", self.user_shape_dict.len() + 1);
                self.user_shape_dict.insert(key, id.clone());
                let diameter = (f64::from(base.radius()) * 2.0) as i32;
                let entry = self.append_node(self.shape_user_node, "EntryUser");
                self.add_attribute(entry, "id", &id);
                let special = self.append_node(entry, "UserSpecial");
                let circle = self.append_node(special, "Circle");
                if base.fill == FillType::NoFill {
                    self.add_float_attribute(circle, "diameter", self.scale * f64::from(diameter));
                    self.add_line_desc(circle, stroke_width, dash, true);
                } else {
                    self.add_float_attribute(circle, "diameter", self.scale * f64::from(diameter + stroke_width));
                }
                self.add_fill_desc(circle, base.fill, false);
                name = Some(id);
            }
            ShapeType::Rectangle if inline => {
                let polyline = self.append_node(node, "Polyline");
                let corners = base.rect_corners();
                let begin = self.append_node(polyline, "PolyBegin");
                self.add_xy(begin, corners[0], None);
                for &corner in corners[1..].iter().chain(std::iter::once(&corners[0])) {
                    let step = self.append_node(polyline, "PolyStepSegment");
                    self.add_xy(step, corner, None);
                }
                self.add_line_desc(polyline, stroke_width, dash, true);
            }
            ShapeType::Rectangle => {
                let id = format!("URECT_{}", self.user_shape_dict.len() + 1);
                self.user_shape_dict.insert(key, id.clone());
                let entry = self.append_node(self.shape_user_node, "EntryUser");
                self.add_attribute(entry, "id", &id);
                let special = self.append_node(entry, "UserSpecial");
                let mut width = (base.end.x - base.start.x).abs();
                let mut height = (base.end.y - base.start.y).abs();
                let corner_radius = base.corner_radius;
                let rect = self.append_node(special, "RectRound");
                self.add_line_desc(rect, stroke_width, dash, true);
                let flag = if corner_radius > 0 { "true" } else { "false" };
                for corner in ["upperRight", "upperLeft", "lowerRight", "lowerLeft"] {
                    self.add_attribute(rect, corner, flag);
                }
                if base.fill != FillType::NoFill {
                    width += stroke_width;
                    height += stroke_width;
                }
                self.add_fill_desc(rect, base.fill, false);
                self.add_float_attribute(rect, "width", self.scale * f64::from(width));
                self.add_float_attribute(rect, "height", self.scale * f64::from(height));
                self.add_float_attribute(rect, "radius", self.scale * f64::from(corner_radius));
                name = Some(id);
            }
            ShapeType::Poly if inline => {
                let poly_set = shape_poly_set(&base.poly);
                for index in 0..poly_set.outline_count() {
                    let outline = poly_set.coutline(index);
                    if outline.point_count() < 2 {
                        continue;
                    }
                    let pts = outline.cpoints().to_vec();
                    let polyline = self.append_node(node, "Polyline");
                    let begin = self.append_node(polyline, "PolyBegin");
                    self.add_xy(begin, pts[0], None);
                    let closing = (pts.len() > 2 && pts[0] != pts[pts.len() - 1]).then_some(pts[0]);
                    self.add_step_run_of(polyline, pts[1..].iter().copied().chain(closing));
                    self.add_line_desc(polyline, stroke_width, dash, true);
                }
            }
            ShapeType::Poly => {
                let id = format!("UPOLY_{}", self.user_shape_dict.len() + 1);
                self.user_shape_dict.insert(key, id.clone());
                let entry = self.append_node(self.shape_user_node, "EntryUser");
                self.add_attribute(entry, "id", &id);
                let special = self.append_node(entry, "UserSpecial");
                let poly_set = shape_poly_set(&base.poly);
                for index in 0..poly_set.outline_count() {
                    if base.fill != FillType::NoFill {
                        self.add_contour_node(special, &poly_set, index, FillType::FilledShape, 0, LineStyle::Solid);
                    }
                    self.add_contour_node(special, &poly_set, index, FillType::NoFill, stroke_width, dash);
                }
                name = Some(id);
            }
            ShapeType::Arc => {
                let arc = self.append_node(node, "Arc");
                self.add_xy(arc, base.start, Some(("startX", "startY")));
                self.add_xy(arc, base.end, Some(("endX", "endY")));
                self.add_xy(arc, base.arc_center, Some(("centerX", "centerY")));
                let mid = base.arc_mid();
                let orient = (f64::from(mid.x) - f64::from(base.start.x)) * (f64::from(base.end.y) - f64::from(base.start.y))
                    - (f64::from(mid.y) - f64::from(base.start.y)) * (f64::from(base.end.x) - f64::from(base.start.x));
                self.add_attribute(arc, "clockwise", if orient < 0.0 { "false" } else { "true" });
                self.add_line_desc(arc, stroke_width, dash, true);
            }
            ShapeType::Bezier => {
                let polyline = self.append_node(node, "Polyline");
                let points = base.bezier_points(ARC_HIGH_DEF);
                let begin = self.append_node(polyline, "PolyBegin");
                self.add_xy(begin, points[0], None);
                self.add_step_run_of(polyline, points[1..].iter().copied());
                self.add_line_desc(polyline, stroke_width, dash, true);
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                let points = base.ellipse_points(self.board.design.max_error);
                let closed = base.shape == ShapeType::Ellipse;
                if inline {
                    if points.len() >= 2 {
                        let polyline = self.append_node(node, "Polyline");
                        let begin = self.append_node(polyline, "PolyBegin");
                        self.add_xy(begin, points[0], None);
                        let closing = (closed && points.len() > 2 && points[0] != points[points.len() - 1]).then_some(points[0]);
                        self.add_step_run_of(polyline, points[1..].iter().copied().chain(closing));
                        self.add_line_desc(polyline, stroke_width, dash, true);
                    }
                } else {
                    let id = format!("UPOLY_{}", self.user_shape_dict.len() + 1);
                    self.user_shape_dict.insert(key, id.clone());
                    let entry = self.append_node(self.shape_user_node, "EntryUser");
                    self.add_attribute(entry, "id", &id);
                    let special = self.append_node(entry, "UserSpecial");
                    let mut poly_set = ShapePolySet::new();
                    poly_set.new_outline();
                    for &point in &points {
                        poly_set.append(point, -1, -1);
                    }
                    if base.fill != FillType::NoFill && closed {
                        self.add_contour_node(special, &poly_set, 0, FillType::FilledShape, 0, LineStyle::Solid);
                    }
                    self.add_contour_node(special, &poly_set, 0, FillType::NoFill, stroke_width, dash);
                    name = Some(id);
                }
            }
            ShapeType::Segment => {
                let line = self.append_node(node, "Line");
                self.add_xy(line, base.start, Some(("startX", "startY")));
                self.add_xy(line, base.end, Some(("endX", "endY")));
                self.add_line_desc(line, stroke_width, dash, true);
            }
        }
        if let Some(name) = name.filter(|_| !inline) {
            let reference = self.append_node(node, "UserPrimitiveRef");
            self.add_attribute(reference, "id", &name);
        }
    }

    pub(super) fn add_slot_cavity(&mut self, node: NodeId, pad: &Pad, name: &str) {
        let slot = self.append_node(node, "SlotCavity");
        self.add_attribute(slot, "name", name);
        self.add_attribute(slot, "platingStatus", if pad.attribute == PadAttrib::Pth { "PLATED" } else { "NONPLATED" });
        self.add_attribute(slot, "plusTol", "0.0");
        self.add_attribute(slot, "minusTol", "0.0");
        if self.version > 'B' {
            self.add_pad_location_node(slot, pad, None);
        }
        if pad.padstack.drill.shape == DrillShape::Oblong {
            let mut drill_size = pad.padstack.drill.size;
            let mut rotation = pad.padstack.orientation.normalized();
            if drill_size.y > drill_size.x {
                std::mem::swap(&mut drill_size.x, &mut drill_size.y);
                rotation = (rotation + ANGLE_90).normalized();
            }
            if rotation != ANGLE_0 {
                let xform = self.append_node(slot, "Xform");
                self.add_float_attribute(xform, "rotation", rotation.degrees());
            }
            let oval = self.append_node(slot, "Oval");
            self.add_float_attribute(oval, "width", self.scale * f64::from(drill_size.x));
            self.add_float_attribute(oval, "height", self.scale * f64::from(drill_size.y));
        } else {
            let mut poly_set = ShapePolySet::new();
            let hole = pad.effective_hole_shape();
            transform_oval_to_polygon(&mut poly_set, hole.get_seg().a, hole.get_seg().b, hole.width(), self.board.design.max_error, ErrorLoc::Inside, 0);
            self.add_outline_node(slot, &poly_set, 0, LineStyle::Solid);
        }
    }

    pub(super) fn add_pad_location_node(&mut self, node: NodeId, pad: &Pad, footprint: Option<&Footprint>) {
        let mut pos = match footprint {
            Some(footprint) => pad.fp_relative_position(Some(&footprint.frame())),
            None => pad.pos,
        };
        let offset = pad.padstack.copper_layer(F_CU).shape.offset;
        if offset != V2::ZERO {
            pos += offset;
        }
        self.add_location_node(node, f64::from(pos.x), f64::from(pos.y));
    }

    pub(super) fn add_shape_location_node(&mut self, node: NodeId, shape: &Shape) {
        self.add_eda_shape_location_node(node, &shape.base);
    }

    pub(super) fn add_eda_shape_location_node(&mut self, node: NodeId, base: &EdaShape) {
        let (x, y) = match base.shape {
            ShapeType::Rectangle => {
                let width = f64::from(base.end.x - base.start.x);
                let height = f64::from(base.end.y - base.start.y);
                (base.start.x + (width / 2.0) as i32, base.start.y + (height / 2.0) as i32)
            }
            ShapeType::Circle => (base.start.x, base.start.y),
            ShapeType::Ellipse | ShapeType::EllipseArc => (base.ellipse.center.x, base.ellipse.center.y),
            ShapeType::Poly | ShapeType::Bezier | ShapeType::Segment | ShapeType::Arc => (0, 0),
        };
        self.add_location_node(node, f64::from(x), f64::from(y));
    }

    fn add_step_run(&mut self, parent: NodeId, pts: &[V2]) {
        self.add_step_run_of(parent, pts[1..].iter().chain(std::iter::once(&pts[0])).copied());
    }

    fn add_step_run_of(&mut self, parent: NodeId, points: impl Iterator<Item = V2>) {
        let steps = points.map(|point| [point.x, point.y]);
        self.doc.add_point_run(parent, "PolyStepSegment", "x", "y", self.scale, self.sigfig, steps);
    }

    pub(super) fn add_polygon_node(&mut self, parent: NodeId, polygon: &ShapeLineChain, fill: FillType, width: i32, dash: LineStyle) -> bool {
        if polygon.point_count() < 3 {
            return false;
        }
        let pts = polygon.cpoints();
        let node = self.append_node(parent, "Polygon");
        let begin = self.append_node(node, "PolyBegin");
        self.add_xy(begin, pts[0], None);
        self.add_step_run(node, pts);
        if fill == FillType::NoFill && width > 0 {
            self.add_line_desc(node, width, dash, true);
        }
        self.add_fill_desc(node, fill, false);
        true
    }

    pub(super) fn add_polygon_cutouts(&mut self, parent: NodeId, polygon: &Polygon) {
        for hole in polygon.iter().skip(1) {
            if hole.point_count() < 3 {
                continue;
            }
            let pts = hole.cpoints();
            let cutout = self.append_node(parent, "Cutout");
            let begin = self.append_node(cutout, "PolyBegin");
            self.add_xy(begin, pts[0], None);
            self.add_step_run(cutout, pts);
        }
    }

    pub(super) fn add_outline_node(&mut self, parent: NodeId, poly_set: &ShapePolySet, width: i32, dash: LineStyle) -> bool {
        if poly_set.outline_count() == 0 {
            return false;
        }
        let outline = self.append_node(parent, "Outline");
        let mut merged = poly_set.clone();
        if poly_set.outline_count() > 1 {
            merged.simplify();
            if merged.outline_count() == 0 {
                merged = poly_set.clone();
            }
        }
        for index in 0..merged.outline_count() {
            self.add_polygon_node(outline, merged.coutline(index), FillType::FilledShape, 0, LineStyle::Solid);
        }
        if !self.doc.has_children(outline) {
            self.doc.remove_child(parent, outline);
            return false;
        }
        self.add_line_desc(outline, width, dash, false);
        true
    }

    pub(super) fn add_contour_node(
        &mut self,
        parent: NodeId,
        poly_set: &ShapePolySet,
        outline: i32,
        fill: FillType,
        width: i32,
        dash: LineStyle,
    ) -> bool {
        if poly_set.outline_count() < outline + 1 {
            return false;
        }
        let contour = self.append_node(parent, "Contour");
        if self.add_polygon_node(contour, poly_set.coutline(outline), fill, width, dash) {
            if fill != FillType::NoFill {
                self.add_polygon_cutouts(contour, poly_set.cpolygon(outline));
            }
            true
        } else {
            self.doc.remove_child(parent, contour);
            false
        }
    }
}
