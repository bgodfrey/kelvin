// Port of KiCad 10.0.8 common/eda_shape.cpp (makeEffectiveShapes, TransformShapeToPolygon, getBoundingBox, computeArcBBox, GetRadius, getCenter, GetRectCorners) and pcbnew/pcb_shape.cpp (GetConnectionPoints, GetEffectiveShape, GetWidth).

use std::collections::BTreeSet;

use crate::font::bezier;
use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::{
    transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon, transform_ring_to_polygon,
    transform_round_chamfered_rect_to_polygon,
};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::roundrect::RoundRect;
use crate::geom::shape::{ErrorLoc, Shape as GeomShape};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::util::ki_round;
use crate::geom::V2;

use super::line_ending::Body;
use super::polyline::LineChain;
use super::shape::{EdaShape, FillType, Shape, ShapeType};
use super::trigo::{EdaAngle, ANGLE_0, ANGLE_180, ANGLE_270, ANGLE_90};

pub fn geom_angle(angle: EdaAngle) -> GeomAngle {
    GeomAngle::degrees(angle.0)
}

pub fn geom_chain(chain: &LineChain) -> ShapeLineChain {
    ShapeLineChain::from_points(&chain.points, chain.closed)
}

impl EdaShape {
    pub fn width(&self) -> i32 {
        self.stroke.width.max(0)
    }

    pub fn is_solid_fill(&self) -> bool {
        matches!(self.fill, FillType::FilledShape | FillType::FilledWithColor | FillType::FilledWithBgBodyColor)
    }

    pub fn is_hatched_fill(&self) -> bool {
        matches!(self.fill, FillType::Hatch | FillType::ReverseHatch | FillType::CrossHatch)
    }

    pub fn radius(&self) -> i32 {
        let mut radius = match self.shape {
            ShapeType::Arc => self.arc_center.distance(self.start),
            ShapeType::Circle => self.start.distance(self.end),
            _ => 0.0,
        };
        if radius > f64::from(i32::MAX) / 2.0 {
            radius = f64::from(i32::MAX) / 2.0;
        }
        ki_round(radius).max(1)
    }

    pub fn shape_center(&self, max_error: i32) -> V2 {
        match self.shape {
            ShapeType::Arc => self.arc_center,
            ShapeType::Circle => self.start,
            ShapeType::Segment => (self.start + self.end) / 2.0,
            ShapeType::Poly | ShapeType::Rectangle | ShapeType::Bezier => self.bounding_box(max_error).centre(),
            ShapeType::Ellipse | ShapeType::EllipseArc => self.ellipse.center,
        }
    }

    pub fn rect_corners(&self) -> [V2; 4] {
        let (top_left, bot_right) = (self.start, self.end);
        [top_left, V2::new(bot_right.x, top_left.y), bot_right, V2::new(top_left.x, bot_right.y)]
    }

    pub fn bezier_points(&self, max_error: i32) -> Vec<V2> {
        bezier::cubic_points([self.start, self.bezier_c1, self.bezier_c2, self.end], max_error)
    }

    pub fn ellipse_points(&self, max_error: i32) -> Vec<V2> {
        self.ellipse.polyline(self.shape == ShapeType::EllipseArc, max_error)
    }

    fn ellipse_outline(&self, max_error: i32) -> Vec<V2> {
        let mut points = self.ellipse_points(max_error);
        if self.shape == ShapeType::Ellipse {
            points.extend(points.first().copied());
        }
        points
    }

    pub fn bounding_box(&self, max_error: i32) -> Box2I {
        let mut bbox = Box2I::default();
        match self.shape {
            ShapeType::Rectangle => {
                for pt in self.rect_corners() {
                    bbox.merge_point(pt);
                }
            }
            ShapeType::Segment => {
                bbox.set_origin(self.start);
                bbox.set_end(self.end);
            }
            ShapeType::Circle => {
                bbox.set_origin(self.start);
                bbox.inflate_by(self.radius());
            }
            ShapeType::Arc => self.compute_arc_bbox(&mut bbox),
            ShapeType::Poly => {
                for pt in self.poly.iter().flatten().flat_map(|chain| chain.points.iter()) {
                    bbox.merge_point(*pt);
                }
            }
            ShapeType::Bezier => {
                let points = self.stored_bezier_points.clone().unwrap_or_else(|| self.bezier_points(max_error));
                for pt in points {
                    bbox.merge_point(pt);
                }
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => bbox = self.ellipse.bounding_box(self.shape == ShapeType::EllipseArc),
        }
        bbox.inflate_by(self.width().max(0) / 2);
        if let Some(endings) = self.endings_bounding_box(self.width(), max_error) {
            bbox.merge_point(endings.origin());
            bbox.merge_point(endings.end());
        }
        bbox.normalize();
        bbox
    }

    fn compute_arc_bbox(&self, bbox: &mut Box2I) {
        bbox.set_origin(self.start);
        bbox.merge_point(self.end);
        if self.is_any_fill() {
            bbox.merge_point(self.arc_center);
        }
        let radius = self.radius();
        let (mut t1, mut t2) = self.arc_angles();
        t1.normalize();
        t2.normalize();
        let c = self.arc_center;
        let right = V2::new(c.x.wrapping_add(radius), c.y);
        let down = V2::new(c.x, c.y.wrapping_add(radius));
        let left = V2::new(c.x.wrapping_sub(radius), c.y);
        let up = V2::new(c.x, c.y.wrapping_sub(radius));
        if t2 > t1 {
            if t1 < ANGLE_0 && t2 > ANGLE_0 {
                bbox.merge_point(right);
            }
            if t1 < ANGLE_90 && t2 > ANGLE_90 {
                bbox.merge_point(down);
            }
            if t1 < ANGLE_180 && t2 > ANGLE_180 {
                bbox.merge_point(left);
            }
            if t1 < ANGLE_270 && t2 > ANGLE_270 {
                bbox.merge_point(up);
            }
        } else {
            if t1 < ANGLE_0 || t2 > ANGLE_0 {
                bbox.merge_point(right);
            }
            if t1 < ANGLE_90 || t2 > ANGLE_90 {
                bbox.merge_point(down);
            }
            if t1 < ANGLE_180 || t2 > ANGLE_180 {
                bbox.merge_point(left);
            }
            if t1 < ANGLE_270 || t2 > ANGLE_270 {
                bbox.merge_point(up);
            }
        }
    }

    pub fn make_effective_shapes(&self, edge_only: bool, proxy: bool, max_error: i32) -> Vec<GeomShape> {
        if !self.has_line_endings() {
            return self.make_body_shapes(edge_only, proxy, max_error);
        }
        let mut shapes = self.make_stroking_shapes(edge_only, proxy, max_error);
        shapes.extend(self.ending_shapes(self.width(), max_error));
        shapes
    }

    pub fn make_stroking_shapes(&self, edge_only: bool, proxy: bool, max_error: i32) -> Vec<GeomShape> {
        match self.open_body(self.width(), max_error).filter(|_| self.has_line_endings()) {
            Some(body) => self.body_shapes(&body, self.width(), max_error),
            None => self.make_body_shapes(edge_only, proxy, max_error),
        }
    }

    fn make_body_shapes(&self, edge_only: bool, proxy: bool, max_error: i32) -> Vec<GeomShape> {
        let mut shapes = Vec::new();
        let width = self.width();
        let solid_fill = !edge_only && (self.is_solid_fill() || self.is_hatched_fill() || proxy);
        match self.shape {
            ShapeType::Arc => {
                shapes.push(GeomShape::Arc(Box::new(ShapeArc::from_center(
                    self.arc_center,
                    self.start,
                    geom_angle(self.arc_angle()),
                    width,
                ))));
            }
            ShapeType::Segment => shapes.push(GeomShape::Segment(ShapeSegment::new(self.start, self.end, width))),
            ShapeType::Rectangle if self.corner_radius > 0 => {
                let rect = ShapeRect::from_pos_size(self.start, self.end.x - self.start.x, self.end.y - self.start.y);
                let rr = RoundRect::new(rect, self.corner_radius, false);
                let mut poly = ShapePolySet::new();
                rr.transform_to_polygon(&mut poly, max_error);
                let outline = poly.coutline(0).clone();
                if solid_fill {
                    shapes.push(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(&outline))));
                }
                if width > 0 || !solid_fill {
                    let mut arcs_handled = BTreeSet::new();
                    for ii in 0..outline.segment_count() {
                        if outline.is_arc_segment(ii as usize) {
                            let arc_index = outline.arc_index(ii as usize) as usize;
                            if arcs_handled.insert(arc_index) {
                                shapes.push(GeomShape::Arc(Box::new(ShapeArc::with_width(outline.arc(arc_index), width))));
                            }
                        } else {
                            shapes.push(GeomShape::Segment(ShapeSegment::from_seg(outline.csegment(ii), width)));
                        }
                    }
                }
            }
            ShapeType::Rectangle => {
                let pts = self.rect_corners();
                if solid_fill {
                    shapes.push(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(&ShapeLineChain::from_points(&pts, true)))));
                }
                if width > 0 || !solid_fill {
                    for i in 0..4 {
                        shapes.push(GeomShape::Segment(ShapeSegment::new(pts[i], pts[(i + 1) % 4], width)));
                    }
                }
            }
            ShapeType::Circle => {
                let center = self.shape_center(max_error);
                if solid_fill {
                    shapes.push(GeomShape::Circle(ShapeCircle::new(center, self.radius())));
                }
                if width > 0 || !solid_fill {
                    shapes.push(GeomShape::Arc(Box::new(ShapeArc::from_center(center, self.end, GeomAngle::degrees(360.0), width))));
                }
            }
            ShapeType::Bezier => {
                let points = self.bezier_points(max_error);
                for pair in points.windows(2) {
                    shapes.push(GeomShape::Segment(ShapeSegment::new(pair[0], pair[1], width)));
                }
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                let filled = solid_fill && self.shape == ShapeType::Ellipse;
                if filled {
                    let outline = ShapeLineChain::from_points(&self.ellipse_points(max_error), true);
                    shapes.push(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(&outline))));
                }
                if width > 0 || !filled {
                    for pair in self.ellipse_outline(max_error).windows(2) {
                        shapes.push(GeomShape::Segment(ShapeSegment::new(pair[0], pair[1], width)));
                    }
                }
            }
            ShapeType::Poly => {
                for polygon in &self.poly {
                    let Some(outline) = polygon.first() else { continue };
                    let l = geom_chain(outline);
                    if solid_fill {
                        shapes.push(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(&l))));
                    }
                    if width > 0 || !self.is_solid_fill() || edge_only {
                        for jj in 0..l.segment_count() {
                            shapes.push(GeomShape::Segment(ShapeSegment::from_seg(l.csegment(jj), width)));
                        }
                    }
                }
            }
        }
        shapes
    }

    pub fn transform_shape_to_polygon(&self, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc, proxy: bool) {
        self.transform_shape_to_polygon_with_fill(buffer, clearance, error, error_loc, proxy, false);
    }

    pub fn transform_shape_to_polygon_with_fill(&self, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc, proxy: bool, include_fill: bool) {
        if !self.has_line_endings() {
            return self.body_to_polygon(buffer, clearance, error, error_loc, proxy, include_fill);
        }
        let width = self.width() + 2 * clearance;
        match self.open_body(self.width(), error) {
            None => self.body_to_polygon(buffer, clearance, error, error_loc, proxy, include_fill),
            Some(Body::Segment(start, end)) => transform_oval_to_polygon(buffer, start, end, width, error, error_loc, 0),
            Some(body) => {
                for shape in self.body_shapes(&body, width, error) {
                    match shape {
                        GeomShape::Arc(arc) => transform_arc_to_polygon(buffer, arc.p0(), arc.arc_mid(), arc.p1(), width, error, error_loc),
                        GeomShape::Segment(segment) => transform_oval_to_polygon(buffer, segment.get_seg().a, segment.get_seg().b, width, error, error_loc, 0),
                        _ => {}
                    }
                }
            }
        }
        self.endings_to_polygon(buffer, clearance, error, error_loc, self.width());
    }

    fn body_to_polygon(&self, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc, proxy: bool, include_fill: bool) {
        let solid_fill = self.is_solid_fill() || (self.is_hatched_fill() && !include_fill) || proxy;
        let width = self.width() + 2 * clearance;
        match self.shape {
            ShapeType::Circle => {
                let r = self.radius();
                if solid_fill {
                    transform_circle_to_polygon(buffer, self.shape_center(error), r + width / 2, error, error_loc);
                } else {
                    transform_ring_to_polygon(buffer, self.shape_center(error), r, width, error, error_loc);
                }
            }
            ShapeType::Rectangle if self.corner_radius > 0 => {
                let (w, h) = (self.end.x - self.start.x, self.end.y - self.start.y);
                if solid_fill {
                    let position = self.bounding_box(error).centre();
                    transform_round_chamfered_rect_to_polygon(
                        buffer,
                        position,
                        V2::new(w.abs(), h.abs()),
                        GeomAngle::degrees(0.0),
                        self.corner_radius,
                        0.0,
                        0,
                        width / 2,
                        error,
                        error_loc,
                    );
                } else {
                    let rr = RoundRect::new(ShapeRect::from_pos_size(self.start, w, h), self.corner_radius, false);
                    let mut poly = ShapePolySet::new();
                    rr.transform_to_polygon(&mut poly, error);
                    let mut outline = poly.coutline(0).clone();
                    outline.set_closed(true);
                    let mut arcs_handled = BTreeSet::new();
                    for ii in 0..outline.segment_count() {
                        if outline.is_arc_segment(ii as usize) {
                            let arc_index = outline.arc_index(ii as usize) as usize;
                            if arcs_handled.insert(arc_index) {
                                let arc = outline.arc(arc_index);
                                transform_arc_to_polygon(buffer, arc.p0(), arc.arc_mid(), arc.p1(), width, error, error_loc);
                            }
                        } else {
                            let seg = outline.csegment(ii);
                            transform_oval_to_polygon(buffer, seg.a, seg.b, width, error, error_loc, 0);
                        }
                    }
                }
            }
            ShapeType::Rectangle => {
                let pts = self.rect_corners();
                if solid_fill {
                    buffer.new_outline();
                    for pt in pts {
                        buffer.append(pt, -1, -1);
                    }
                }
                if width > 0 || !solid_fill {
                    for i in 0..4 {
                        transform_oval_to_polygon(buffer, pts[i], pts[(i + 1) % 4], width, error, error_loc, 0);
                    }
                }
            }
            ShapeType::Arc => transform_arc_to_polygon(buffer, self.start, self.arc_mid(), self.end, width, error, error_loc),
            ShapeType::Segment => transform_oval_to_polygon(buffer, self.start, self.end, width, error, error_loc, 0),
            ShapeType::Poly => {
                if !self.is_poly_shape_valid() {
                    return;
                }
                for outline in self.poly.iter().filter_map(|p| p.first()) {
                    if solid_fill {
                        let mut tmp = ShapePolySet::new();
                        tmp.new_outline();
                        for &pt in &outline.points {
                            tmp.append(pt, -1, -1);
                        }
                        if width > 0 {
                            let mut inflate = width / 2;
                            if error_loc == ErrorLoc::Outside {
                                inflate += error;
                            }
                            tmp.inflate(inflate, CornerStrategy::RoundAllCorners, error, false);
                        }
                        buffer.append_set(&tmp);
                    } else {
                        let chain = geom_chain(outline);
                        for jj in 0..chain.segment_count() {
                            let seg = chain.csegment(jj);
                            transform_oval_to_polygon(buffer, seg.a, seg.b, width, error, error_loc, 0);
                        }
                    }
                }
            }
            ShapeType::Bezier => {
                for pair in self.bezier_points(error).windows(2) {
                    transform_oval_to_polygon(buffer, pair[0], pair[1], width, error, error_loc, 0);
                }
            }
            ShapeType::Ellipse if solid_fill => {
                let mut tmp = ShapePolySet::new();
                tmp.new_outline();
                for pt in self.ellipse_points(error) {
                    tmp.append(pt, -1, -1);
                }
                if width > 0 {
                    let mut inflate = width / 2;
                    if error_loc == ErrorLoc::Outside {
                        inflate += error;
                    }
                    tmp.inflate(inflate, CornerStrategy::RoundAllCorners, error, false);
                }
                buffer.append_set(&tmp);
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                for pair in self.ellipse_outline(error).windows(2) {
                    transform_oval_to_polygon(buffer, pair[0], pair[1], width, error, error_loc, 0);
                }
            }
        }
    }

    fn arc_angles(&self) -> (EdaAngle, EdaAngle) {
        let c = self.shape_center_simple();
        let start = EdaAngle::from_vector(f64::from(self.start.x.wrapping_sub(c.x)), f64::from(self.start.y.wrapping_sub(c.y)));
        let mut end = EdaAngle::from_vector(f64::from(self.end.x.wrapping_sub(c.x)), f64::from(self.end.y.wrapping_sub(c.y)));
        if end == start {
            end = start + super::trigo::ANGLE_360;
        }
        while end < start {
            end = end + super::trigo::ANGLE_360;
        }
        (start, end)
    }

    fn shape_center_simple(&self) -> V2 {
        match self.shape {
            ShapeType::Arc => self.arc_center,
            _ => self.start,
        }
    }
}

impl Shape {
    pub fn connection_points(&self, max_error: i32) -> Vec<V2> {
        let s = &self.base;
        if s.is_solid_fill() {
            return vec![s.shape_center(max_error)];
        }
        match s.shape {
            ShapeType::Ellipse => {
                let e = s.ellipse;
                let (sin, cos) = e.rotation.to_radians().sin_cos();
                let at = |x: f64, y: f64| V2::new(e.center.x + ki_round(x), e.center.y + ki_round(y));
                let (a, b) = (f64::from(e.major), f64::from(e.minor));
                vec![at(a * cos, a * sin), at(-a * cos, -a * sin), at(-b * sin, b * cos), at(b * sin, -b * cos)]
            }
            ShapeType::EllipseArc => {
                let e = s.ellipse;
                let (start, mut end) = (e.start, e.end);
                if end < start {
                    end += 360.0;
                }
                vec![e.point_at(start), e.point_at(end), e.point_at(0.5 * (start + end))]
            }
            ShapeType::Circle => {
                let (c, r) = (s.shape_center(max_error), s.radius());
                vec![V2::new(c.x, c.y + r), V2::new(c.x + r, c.y), V2::new(c.x, c.y - r), V2::new(c.x - r, c.y)]
            }
            ShapeType::Arc => vec![s.arc_mid(), s.start, s.end],
            ShapeType::Segment | ShapeType::Bezier => vec![s.start, s.end],
            ShapeType::Poly => s.poly.iter().flatten().flat_map(|chain| chain.points.iter().copied()).collect(),
            ShapeType::Rectangle => s.rect_corners().to_vec(),
        }
    }

    pub fn effective_shape(&self, max_error: i32) -> ShapeCompound {
        ShapeCompound::from_shapes(self.base.make_effective_shapes(false, false, max_error))
    }
}
