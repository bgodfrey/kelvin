// Port of KiCad 10.0.8 pcbnew/pcb_dimension.cpp (updateGeometry of each kind, drawAnArrow, segPolyIntersection,
// segCircleIntersection, CollectKnockedOutSegments) and pcbnew/pcb_painter.cpp (draw PCB_DIMENSION_BASE).

use kelvin_engine::font::attributes::Metrics;
use kelvin_engine::font::text::TextItem;
use kelvin_engine::geom::circle::Circle;
use kelvin_engine::geom::eda_angle::EdaAngle as GeomAngle;
use kelvin_engine::geom::seg::Seg;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::dimension::{ArrowDirection, Dimension, DimensionKind};
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::trigo::EdaAngle;
use kelvin_engine::settings::layer_ids::*;

use super::geometry::*;
use super::shape::line_thickness;
use super::text::text_attributes;
use super::{deps, Painter, LOD_HIDE};
use crate::pcb::color::ItemClass;

const INWARD_ARROW_LENGTH_TO_HEAD_RATIO: i32 = 2;
const ARROW_ANGLE: f64 = 27.5;

#[derive(Clone, Debug, PartialEq)]
pub enum DimShape {
    Segment(V2, V2),
    Circle(V2, i32),
}

fn resize(v: V2, length: i32) -> V2 {
    if v.x == 0 && v.y == 0 {
        return V2::ZERO;
    }
    let (x_sq, y_sq) = (i64::from(v.x).pow(2), i64::from(v.y).pow(2));
    let (nx, ny) = if v.x.abs() == v.y.abs() {
        let side = f64::from(length.abs()) * std::f64::consts::FRAC_1_SQRT_2;
        (side, side)
    } else {
        let l_sq = (x_sq + y_sq) as f64;
        let len_sq = f64::from(length).powi(2);
        ((len_sq * x_sq as f64 / l_sq).round().sqrt(), (len_sq * y_sq as f64 / l_sq).round().sqrt())
    };
    let s = |c: i32, m: f64| if c < 0 { -ki_round(m) } else { ki_round(m) };
    let r = V2::new(s(v.x, nx), s(v.y, ny));
    if length < 0 { V2::new(-r.x, -r.y) } else { r }
}

fn vec_angle(v: V2) -> f64 {
    f64::from(v.y).atan2(f64::from(v.x)).to_degrees()
}

fn dist_sq(a: V2, b: V2) -> i64 {
    i64::from(a.x - b.x).pow(2) + i64::from(a.y - b.y).pow(2)
}

fn seg_poly_intersection(poly: &ShapePolySet, seg: (V2, V2), from_start: bool) -> Option<V2> {
    let (start, mut end) = if from_start { (seg.0, seg.1) } else { (seg.1, seg.0) };
    if poly.contains(start, -1, 0, false) {
        return None;
    }
    let s = Seg::new(seg.0, seg.1);
    let pts = poly.coutline(0).cpoints();
    for i in 0..pts.len() {
        let edge = Seg::new(pts[i], pts[(i + 1) % pts.len()]);
        if let Some(p) = edge.intersect(&s, false, false) {
            if dist_sq(p, start) < dist_sq(end, start) {
                end = p;
            }
        }
    }
    if start == end { None } else { Some(end) }
}

fn seg_circle_intersection(circle: &Circle, seg: (V2, V2)) -> Option<V2> {
    let (start, mut end) = seg;
    if circle.contains(start) {
        return None;
    }
    for p in circle.intersect_seg(&Seg::new(seg.0, seg.1)) {
        if dist_sq(p, start) < dist_sq(end, start) {
            end = p;
        }
    }
    if start == end { None } else { Some(end) }
}

fn knocked_out(poly: &ShapePolySet, seg: (V2, V2), out: &mut Vec<DimShape>) {
    let contains_a = poly.contains(seg.0, -1, 0, false);
    let contains_b = poly.contains(seg.1, -1, 0, false);
    let end_a = seg_poly_intersection(poly, seg, true);
    let end_b = seg_poly_intersection(poly, seg, false);
    if let Some(a) = end_a {
        out.push(DimShape::Segment(seg.0, a));
    }
    if let Some(b) = end_b {
        let blocked = end_a.is_some_and(|a| (b == seg.0 && a == seg.1) || (a == b && seg.0 == seg.1));
        if !blocked {
            out.push(DimShape::Segment(b, seg.1));
        }
    }
    if !contains_a && !contains_b && end_a.is_none() && end_b.is_none() {
        out.push(DimShape::Segment(seg.0, seg.1));
    }
}

fn arrow(out: &mut Vec<DimShape>, start: V2, angle: f64, length: i32, arrow_length: i32) {
    if length != 0 {
        out.push(DimShape::Segment(start, start + rot(V2::new(length, 0), EdaAngle(-angle))));
    }
    out.push(DimShape::Segment(start, start + rot(V2::new(arrow_length, 0), EdaAngle(-angle + ARROW_ANGLE))));
    out.push(DimShape::Segment(start, start + rot(V2::new(arrow_length, 0), EdaAngle(-angle - ARROW_ANGLE))));
}

fn text_poly_box(dim: &Dimension, text: &str, dx: i32, dy: i32) -> (ShapePolySet, V2, i64) {
    let t = &dim.text.base;
    let item = TextItem { shown_text: text.to_owned(), draw_pos: t.pos, attributes: text_attributes(t, t.angle) };
    let mut b = item.text_box(-1, &Metrics::DEFAULT);
    b.pos = V2::new(b.pos.x - dx, b.pos.y - dy);
    b.width += 2 * i64::from(dx);
    b.height += 2 * i64::from(dy);
    let (o, e) = (b.pos, V2::new(b.pos.x + b.width as i32, b.pos.y + b.height as i32));
    let center = V2::new(o.x + (b.width / 2) as i32, o.y + (b.height / 2) as i32);
    let mut poly = ShapePolySet::from_outline(&ShapeLineChain::from_points(&[o, V2::new(o.x, e.y), e, V2::new(e.x, o.y)], true));
    poly.rotate(GeomAngle::degrees(t.angle.0), center);
    (poly, center, b.width)
}

pub fn dimension_shapes(dim: &Dimension, text: &str) -> Vec<DimShape> {
    let mut out = Vec::new();
    let t = &dim.text.base;
    let pen = t.effective_pen_width();
    let width = t.size.x;
    let al = dim.arrow_length;
    let crossbar = |out: &mut Vec<DimShape>, cs: V2, ce: V2, angle: f64, dy: i32| {
        let (poly, _, _) = text_poly_box(dim, text, width / 2, dy);
        knocked_out(&poly, (cs, ce), out);
        if dim.arrow_direction == ArrowDirection::Inward {
            arrow(out, cs, angle + 180.0, al * INWARD_ARROW_LENGTH_TO_HEAD_RATIO, al);
            arrow(out, ce, angle, al * INWARD_ARROW_LENGTH_TO_HEAD_RATIO, al);
        } else {
            arrow(out, cs, angle, 0, al);
            arrow(out, ce, angle + 180.0, 0, al);
        }
    };
    match dim.kind {
        DimensionKind::Aligned { height, extension_height } => {
            let d = dim.end - dim.start;
            let ext = if height > 0 { V2::new(-d.y, d.x) } else { V2::new(d.y, -d.x) };
            let h = height.abs() - dim.extension_offset + extension_height;
            for p in [dim.start, dim.end] {
                let s = p + resize(ext, dim.extension_offset);
                out.push(DimShape::Segment(s, s + resize(ext, h)));
            }
            let dist = resize(ext, height);
            let dist = if height < 0 { V2::new(-dist.x, -dist.y) } else if height == 0 { V2::ZERO } else { dist };
            crossbar(&mut out, dim.start + dist, dim.end + dist, vec_angle(d), -pen);
        }
        DimensionKind::Orthogonal { height, extension_height, vertical } => {
            let mut ext = if vertical { V2::new(height, 0) } else { V2::new(0, height) };
            let h = height.abs() - dim.extension_offset + extension_height;
            let s = dim.start + resize(ext, dim.extension_offset);
            out.push(DimShape::Segment(s, s + resize(ext, h)));
            let dist = resize(ext, height);
            let dist = if height < 0 { V2::new(-dist.x, -dist.y) } else if height == 0 { V2::ZERO } else { dist };
            let cs = dim.start + dist;
            let ce = if vertical { V2::new(cs.x, dim.end.y) } else { V2::new(dim.end.x, cs.y) };
            ext = if vertical { V2::new(dim.end.x - ce.x, 0) } else { V2::new(0, dim.end.y - ce.y) };
            let h2 = ki_round(len(ext)) - dim.extension_offset + extension_height;
            let s = ce - resize(ext, extension_height);
            out.push(DimShape::Segment(s, s + resize(ext, h2)));
            crossbar(&mut out, cs, ce, vec_angle(ce - cs), pen);
        }
        DimensionKind::Leader { text_border } => {
            let (poly, center, bw) = text_poly_box(dim, text, width / 2, pen * 2);
            let first = dim.end - dim.start;
            let start = dim.start + resize(first, dim.extension_offset);
            let arrow_seg = (dim.start, dim.end);
            let text_seg = (dim.end, t.pos);
            let radius = (bw as f64 / 2.0 - f64::from(pen) / 2.0) as i32;
            let circle = Circle { center, radius };
            let (arrow_end, text_end) = if text_border == 2 {
                (seg_circle_intersection(&circle, arrow_seg), seg_circle_intersection(&circle, text_seg))
            } else {
                (seg_poly_intersection(&poly, arrow_seg, true), seg_poly_intersection(&poly, text_seg, true))
            };
            let arrow_end = arrow_end.unwrap_or(dim.end);
            out.push(DimShape::Segment(start, arrow_end));
            arrow(&mut out, start, vec_angle(first), 0, al);
            if !dim.text.base.text.is_empty() {
                if text_border == 1 {
                    let p = poly.coutline(0).cpoints();
                    for i in 0..p.len() {
                        out.push(DimShape::Segment(p[i], p[(i + 1) % p.len()]));
                    }
                } else if text_border == 2 {
                    out.push(DimShape::Circle(center, radius));
                }
            }
            if let Some(e) = text_end.filter(|_| arrow_end == dim.end) {
                out.push(DimShape::Segment(dim.end, e));
            }
        }
        DimensionKind::Radial { leader_length } => {
            let c = dim.start;
            let arm = V2::new(0, al);
            out.push(DimShape::Segment(c - arm, c + arm));
            let arm = rot(arm, EdaAngle(-90.0));
            out.push(DimShape::Segment(c - arm, c + arm));
            let (poly, _, _) = text_poly_box(dim, text, width / 2, pen);
            let radial = resize(dim.end - dim.start, leader_length);
            let arrow_seg = (dim.end, dim.end + radial);
            knocked_out(&poly, arrow_seg, &mut out);
            knocked_out(&poly, (arrow_seg.1, t.pos), &mut out);
            arrow(&mut out, dim.end, vec_angle(radial), 0, al);
        }
        DimensionKind::Center => {
            let c = dim.start;
            let arm = dim.end - dim.start;
            out.push(DimShape::Segment(c - arm, c + arm));
            let arm = rot(arm, EdaAngle(-90.0));
            out.push(DimShape::Segment(c - arm, c + arm));
        }
    }
    out
}

impl Painter<'_> {
    pub fn paint_dimension(&mut self, dim: &Dimension, fp: Option<&Footprint>) {
        self.class = ItemClass::Other;
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        let layer = dim.text.layer;
        let mut layers = vec![layer.0];
        if dim.text.locked || fp.is_some_and(|f| f.locked) {
            layers.push(LAYER_LOCKED_ITEM_SHADOW);
        }
        let shown = self.shown_text(&dim.text.base.text, layer, fp);
        let shapes = dimension_shapes(dim, &shown);
        for view_layer in layers {
            if !self.is_layer_visible(layer.0) {
                continue;
            }
            if view_layer == LAYER_LOCKED_ITEM_SHADOW && self.high_contrast() && layer.0 != self.st.active_layer {
                continue;
            }
            let lod = fp.map_or(0.0, |fp| self.footprint_side_lod(layer.0, fp));
            if lod == LOD_HIDE {
                continue;
            }
            self.on(view_layer, view_layer, lod);
            self.draw_dimension(dim, &shapes, &shown, view_layer);
        }
    }

    fn draw_dimension(&mut self, dim: &Dimension, shapes: &[DimShape], shown: &str, layer: i32) {
        if layer == LAYER_LOCKED_ITEM_SHADOW {
            let m = f64::from(self.locked_shadow_margin);
            self.set_fill(true, true);
            self.gal.line_width = m;
            for s in shapes {
                match *s {
                    DimShape::Segment(a, b) => self.gal.draw_segment(a, b, m),
                    DimShape::Circle(c, r) => self.gal.draw_circle(c, f64::from(r)),
                }
            }
            return;
        }
        let outline_mode = !self.st.display.graphics_fill;
        self.set_fill(false, true);
        self.gal.line_width = if outline_mode { 1.0 } else { f64::from(line_thickness(dim.line_thickness)) };
        for s in shapes {
            match *s {
                DimShape::Segment(a, b) => self.gal.draw_line(a, b),
                DimShape::Circle(c, r) => self.gal.draw_circle(c, f64::from(r)),
            }
        }
        let t = &dim.text.base;
        let mut attrs = text_attributes(t, t.angle);
        if self.st.flipped && !(dim.text.layer.is_copper() || crate::pcb::layers::is_front_layer(dim.text.layer.0) || crate::pcb::layers::is_back_layer(dim.text.layer.0)) {
            attrs.mirrored = !attrs.mirrored;
        }
        attrs.stroke_width = if outline_mode { 1 } else { line_thickness(t.effective_pen_width()) };
        self.stroke_text(shown, t.pos, &attrs);
    }
}
