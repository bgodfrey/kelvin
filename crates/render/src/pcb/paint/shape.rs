// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (draw PCB_SHAPE), common/eda_shape.cpp (makeEffectiveShapes, GetRectCorners,
// bezier points), common/stroke_params.cpp (STROKE_PARAMS::Stroke), and pcbnew/pcb_shape.cpp (ViewGetLayers, ViewGetLOD).

use kelvin_engine::pcb::plot::stroke::stroke_ellipse;
use kelvin_engine::geom::shape::Shape as GeomShape;
use kelvin_engine::plot::RenderSettings;
use kelvin_engine::font::bezier::cubic_points;
use kelvin_engine::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::{B_CU, F_CU};
use kelvin_engine::pcb::shape::{EdaShape, FillType, LineStyle, Shape as PcbShape, ShapeType};
use kelvin_engine::pcb::trigo::EdaAngle;
use kelvin_engine::settings::layer_ids::*;

use super::geometry::*;
use super::{deps, Painter, LOD_HIDE, LOD_SHOW};
use crate::pcb::color::ItemClass;
use crate::pcb::layers::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Circle { c: V2, r: i32 },
    Segment { a: V2, b: V2, w: i32 },
    Rect { pos: V2, size: V2 },
    Simple(Vec<V2>),
    Arc { start: V2, mid: V2, end: V2, w: i32 },
}

impl Part {
    pub fn transform(&mut self, angle: EdaAngle, offset: V2) {
        let t = |p: &mut V2| *p = rot(*p, angle) + offset;
        match self {
            Part::Circle { c, .. } => t(c),
            Part::Segment { a, b, .. } => {
                t(a);
                t(b);
            }
            Part::Rect { pos, size } => {
                let corners = [*pos, *pos + V2::new(size.x, 0), *pos + *size, *pos + V2::new(0, size.y)];
                *self = Part::Simple(corners.iter().map(|&p| rot(p, angle) + offset).collect());
            }
            Part::Simple(points) => points.iter_mut().for_each(t),
            Part::Arc { start, mid, end, .. } => {
                t(start);
                t(mid);
                t(end);
            }
        }
    }

    pub fn to_polygon(&self, buffer: &mut ShapePolySet, clearance: i32, max_error: i32) {
        match *self {
            Part::Circle { c, r } => transform_circle_to_polygon(buffer, c, r + clearance, max_error, ErrorLoc::Inside),
            Part::Segment { a, b, w } => transform_oval_to_polygon(buffer, a, b, w + 2 * clearance, max_error, ErrorLoc::Inside, 0),
            Part::Arc { start, mid, end, w } => transform_arc_to_polygon(buffer, start, mid, end, w + 2 * clearance, max_error, ErrorLoc::Inside),
            Part::Rect { pos, size } => {
                let corners = [pos, pos + V2::new(size.x, 0), pos + size, pos + V2::new(0, size.y)];
                append_inflated(buffer, &corners, clearance, max_error);
            }
            Part::Simple(ref points) => append_inflated(buffer, points, clearance, max_error),
        }
    }
}

fn append_inflated(buffer: &mut ShapePolySet, points: &[V2], clearance: i32, max_error: i32) {
    let mut poly = ShapePolySet::from_outline(&ShapeLineChain::from_points(points, true));
    if clearance != 0 {
        poly.inflate(clearance, CornerStrategy::RoundAllCorners, max_error, false);
    }
    buffer.append_set(&poly);
}

pub fn rect_corners(shape: &EdaShape) -> [V2; 4] {
    [shape.start, V2::new(shape.end.x, shape.start.y), shape.end, V2::new(shape.start.x, shape.end.y)]
}

pub fn bezier_points(shape: &EdaShape, max_error: i32) -> Vec<V2> {
    cubic_points([shape.start, shape.bezier_c1, shape.bezier_c2, shape.end], max_error)
}

pub fn poly_outlines(shape: &EdaShape) -> Vec<(Vec<V2>, Vec<Vec<V2>>)> {
    shape
        .poly
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| (p[0].points.clone(), p[1..].iter().map(|h| h.points.clone()).collect()))
        .collect()
}

pub fn is_solid_fill(fill: FillType) -> bool {
    matches!(fill, FillType::FilledShape | FillType::FilledWithColor | FillType::FilledWithBgBodyColor)
}

pub fn is_hatched_fill(fill: FillType) -> bool {
    matches!(fill, FillType::Hatch | FillType::ReverseHatch | FillType::CrossHatch)
}

pub fn effective_parts(shape: &EdaShape, max_error: i32) -> Vec<Part> {
    let w = shape.stroke.width;
    let solid = is_solid_fill(shape.fill) || is_hatched_fill(shape.fill);
    let mut out = Vec::new();
    match shape.shape {
        ShapeType::Segment => out.push(Part::Segment { a: shape.start, b: shape.end, w }),
        ShapeType::Rectangle => {
            let pts = rect_corners(shape);
            if solid {
                out.push(Part::Simple(pts.to_vec()));
            }
            if w > 0 || !solid {
                for i in 0..4 {
                    out.push(Part::Segment { a: pts[i], b: pts[(i + 1) % 4], w });
                }
            }
        }
        ShapeType::Arc => out.push(Part::Arc { start: shape.start, mid: shape.arc_mid(), end: shape.end, w }),
        ShapeType::Circle => {
            let r = len(shape.end - shape.start).round() as i32;
            if solid {
                out.push(Part::Circle { c: shape.start, r });
            }
            if w > 0 || !solid {
                let p = shape.start + V2::new(r, 0);
                let q = shape.start - V2::new(r, 0);
                out.push(Part::Arc { start: p, mid: shape.start + V2::new(0, r), end: q, w });
                out.push(Part::Arc { start: q, mid: shape.start - V2::new(0, r), end: p, w });
            }
        }
        ShapeType::Poly => {
            for (outline, _) in poly_outlines(shape) {
                if solid {
                    out.push(Part::Simple(outline.clone()));
                }
                if w > 0 || !solid {
                    for i in 0..outline.len() {
                        out.push(Part::Segment { a: outline[i], b: outline[(i + 1) % outline.len()], w });
                    }
                }
            }
        }
        ShapeType::Bezier => {
            let pts = bezier_points(shape, max_error);
            for &[from, to] in pts.array_windows() {
                out.push(Part::Segment { a: from, b: to, w });
            }
        }
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            let mut pts = shape.ellipse_points(max_error);
            if shape.shape == ShapeType::Ellipse {
                if solid {
                    out.push(Part::Simple(pts.clone()));
                }
                pts.extend(pts.first().copied());
            }
            if w > 0 || !solid || shape.shape == ShapeType::EllipseArc {
                for &[from, to] in pts.array_windows() {
                    out.push(Part::Segment { a: from, b: to, w });
                }
            }
        }
    }
    out
}

pub fn stroke_pattern(style: LineStyle, width: i32) -> Vec<f64> {
    let w = f64::from(width);
    let dash = 11.0_f64.max(1.0) * w;
    let gap = 4.0 * w;
    let dot = 0.2 * w;
    match style {
        LineStyle::Dash => vec![dash, gap],
        LineStyle::Dot => vec![dot, gap],
        LineStyle::DashDot => vec![dash, gap, dot, gap],
        LineStyle::DashDotDot => vec![dash, gap, dot, gap, dot, gap],
        _ => vec![w; 6],
    }
}

pub fn stroke_segment(a: V2, b: V2, pattern: &[f64], out: &mut Vec<(V2, V2)>) {
    let (x0, y0, x1, y1) = (f64::from(a.x), f64::from(a.y), f64::from(b.x), f64::from(b.y));
    let total = (x1 - x0).hypot(y1 - y0);
    let theta = (y1 - y0).atan2(x1 - x0);
    let mut walked = 0.0;
    for i in 0..10000 {
        if walked >= total {
            break;
        }
        let step = pattern[i % pattern.len()];
        let next = (walked + step).min(total);
        if i % 2 == 0 {
            let p = v2(x0 + walked * theta.cos(), y0 + walked * theta.sin());
            let q = v2(x0 + next * theta.cos(), y0 + next * theta.sin());
            out.push((p, q));
        }
        walked += step;
    }
}

pub fn stroke_arc(center: V2, radius: f64, start: f64, sweep: f64, pattern: &[f64], dashed_arcs: bool, out: &mut Vec<(V2, V2)>) {
    let c = 2.0 * std::f64::consts::PI * radius;
    if c <= 0.0 {
        return;
    }
    let (mut a, end) = if sweep >= 0.0 { (start, start + sweep) } else { (start + sweep, start) };
    let at = |t: f64| v2(f64::from(center.x) + radius * t.cos(), f64::from(center.y) + radius * t.sin());
    let increment = 0.5_f64.to_radians();
    for i in 0..10000 {
        if a >= end {
            break;
        }
        let theta = std::f64::consts::TAU * pattern[i % pattern.len()] / c;
        let e = (a + theta).min(end);
        if i % 2 == 0 {
            if dashed_arcs && i % pattern.len() == 0 {
                let mut t = a;
                while t < e {
                    let n = (t + increment).min(e);
                    out.push((at(t), at(n)));
                    t += increment;
                }
            } else {
                out.push((at(a), at(e)));
            }
        }
        a = e;
    }
}

fn v2(x: f64, y: f64) -> V2 {
    V2::new(x.round() as i32, y.round() as i32)
}

pub fn dashed_outline(shape: &EdaShape, style: LineStyle, width: i32, max_error: i32) -> Vec<(V2, V2)> {
    let pattern = stroke_pattern(style, width);
    let arcs_dashed = matches!(style, LineStyle::Dash | LineStyle::DashDot | LineStyle::DashDotDot);
    let mut out = Vec::new();
    let closed = |pts: &[V2], out: &mut Vec<(V2, V2)>| {
        for i in 0..pts.len() {
            stroke_segment(pts[i], pts[(i + 1) % pts.len()], &pattern, out);
        }
    };
    match shape.shape {
        ShapeType::Segment => stroke_segment(shape.start, shape.end, &pattern, &mut out),
        ShapeType::Rectangle => closed(&rect_corners(shape), &mut out),
        ShapeType::Arc => {
            let (s, sw) = arc_sweep(shape.arc_center, shape.start, shape.arc_mid(), shape.end);
            stroke_arc(shape.arc_center, len(shape.start - shape.arc_center), s, sw, &pattern, arcs_dashed, &mut out);
        }
        ShapeType::Circle => {
            let r = len(shape.end - shape.start);
            stroke_arc(shape.start, r, 0.0, std::f64::consts::TAU, &pattern, arcs_dashed, &mut out);
        }
        ShapeType::Poly => {
            for (outline, _) in poly_outlines(shape) {
                closed(&outline, &mut out);
            }
        }
        ShapeType::Bezier => {
            let pts = bezier_points(shape, max_error);
            for &[a, b] in pts.array_windows() {
                stroke_segment(a, b, &pattern, &mut out);
            }
        }
        ShapeType::EllipseArc if shape.has_line_endings() => {
            for part in shape.open_body(shape.width(), max_error).iter().flat_map(|body| shape.body_shapes(body, shape.width(), max_error)) {
                if let GeomShape::Segment(segment) = part {
                    stroke_segment(segment.get_seg().a, segment.get_seg().b, &pattern, &mut out);
                }
            }
        }
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            stroke_ellipse(&shape.ellipse, shape.shape == ShapeType::EllipseArc, style, width, &RenderSettings::default(), &mut |a, b| out.push((a, b)));
        }
    }
    out
}

impl Painter<'_> {
    pub fn paint_shape(&mut self, shape: &PcbShape, fp: Option<&Footprint>) {
        self.class = if shape.base.is_any_fill() {
            ItemClass::FilledShape
        } else if shape.layer.is_copper() {
            ItemClass::CopperShape
        } else {
            ItemClass::Other
        };
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        let layer = shape.layer.0;
        let mut layers = vec![layer];
        if shape.layer.is_copper() {
            layers.push(netname_layer(layer));
            if shape.has_solder_mask {
                if shape.layer == F_CU {
                    layers.push(F_MASK);
                } else if shape.layer == B_CU {
                    layers.push(B_MASK);
                }
            }
        }
        if shape.locked || fp.is_some_and(|f| f.locked) {
            layers.push(LAYER_LOCKED_ITEM_SHADOW);
        }
        for view_layer in layers {
            if self.private_layer_hides(fp, shape.layer_set(), view_layer) {
                continue;
            }
            let lod = self.shape_lod(shape, fp, view_layer);
            if lod == LOD_HIDE {
                continue;
            }
            self.on(view_layer, view_layer, lod);
            self.draw_pcb_shape(shape, view_layer);
        }
    }

    fn shape_lod(&self, shape: &PcbShape, fp: Option<&Footprint>, layer: i32) -> f64 {
        if layer == LAYER_LOCKED_ITEM_SHADOW
            && (!self.is_layer_visible(shape.layer.0) || (self.high_contrast() && shape.layer.0 != self.st.active_layer))
        {
            return LOD_HIDE;
        }
        if let Some(fp) = fp {
            self.footprint_side_lod(shape.layer.0, fp)
        } else {
            LOD_SHOW
        }
    }

    pub fn footprint_side_lod(&self, layer: i32, fp: &Footprint) -> f64 {
        let check = if is_front_layer(layer) || is_back_layer(layer) { layer } else { fp.layer.0 };
        if is_front_layer(check) && !self.is_layer_visible(LAYER_FOOTPRINTS_FR) {
            return LOD_HIDE;
        }
        if is_back_layer(check) && !self.is_layer_visible(LAYER_FOOTPRINTS_BK) {
            return LOD_HIDE;
        }
        LOD_SHOW
    }

    fn draw_pcb_shape(&mut self, shape: &PcbShape, layer: i32) {
        let base = &shape.base;
        let outline_mode = !self.st.display.graphics_fill;
        let mut thickness = line_thickness(base.stroke.width);
        let mut style = base.stroke.style;
        let mut solid = is_solid_fill(base.fill);
        let mut hatched = is_hatched_fill(base.fill);
        if style == LineStyle::Default {
            style = LineStyle::Solid;
        }
        if is_solder_mask_layer(layer) && shape.has_solder_mask && shape.layer.is_external_copper() {
            style = LineStyle::Solid;
            thickness += shape.local_solder_mask_margin.unwrap_or(self.st.board.design.solder_mask_expansion) * 2;
            if hatched {
                solid = true;
                hatched = false;
            }
        }
        if is_netname_layer(layer) {
            if self.st.display.net_names < 2 || shape.net <= 0 || base.shape != ShapeType::Segment {
                return;
            }
            let name = kelvin_engine::font::strings::unescape_string(&self.net_name(shape.net));
            if !name.is_empty() {
                self.render_net_name_for_segment(base.start, base.end, base.stroke.width, &name);
            }
            return;
        }
        if layer == LAYER_LOCKED_ITEM_SHADOW {
            thickness += self.locked_shadow_margin;
            style = LineStyle::Solid;
        }
        if outline_mode {
            self.set_fill(false, true);
            self.gal.line_width = 1.0;
        }
        let t = f64::from(thickness);
        let fill_mode = |p: &mut Self| p.set_fill(true, false);
        if base.has_line_endings() {
            let mut set = ShapePolySet::new();
            if style == LineStyle::Solid {
                base.transform_shape_to_polygon(&mut set, (thickness - base.width()) / 2, self.max_error, ErrorLoc::Inside, false);
            } else {
                base.endings_to_polygon(&mut set, 0, self.max_error, ErrorLoc::Inside, thickness);
            }
            if outline_mode {
                for i in 0..set.outline_count() {
                    self.gal.draw_segment_chain(set.coutline(i).cpoints(), true, 1.0);
                }
            } else {
                fill_mode(self);
                self.gal.draw_poly_set(&set);
            }
            if style == LineStyle::Solid {
                return;
            }
        }
        if style == LineStyle::Solid || solid {
            match base.shape {
                ShapeType::Segment => {
                    if outline_mode {
                        self.gal.draw_segment(base.start, base.end, t);
                    } else if style == LineStyle::Solid {
                        fill_mode(self);
                        self.gal.draw_segment(base.start, base.end, t);
                    }
                }
                ShapeType::Rectangle => self.draw_rect_shape(base, outline_mode, style, solid, thickness),
                ShapeType::Arc => {
                    let (s, sw) = arc_sweep(base.arc_center, base.start, base.arc_mid(), base.end);
                    let r = len(base.start - base.arc_center);
                    if outline_mode {
                        self.gal.draw_arc_segment(base.arc_center, r, s, sw, t);
                    } else if style == LineStyle::Solid {
                        fill_mode(self);
                        self.gal.draw_arc_segment(base.arc_center, r, s, sw, t);
                    }
                }
                ShapeType::Circle => {
                    let radius = len(base.end - base.start).round() as i32;
                    if outline_mode {
                        self.gal.draw_circle(base.start, f64::from(radius) - t / 2.0);
                        self.gal.draw_circle(base.start, f64::from(radius) + t / 2.0);
                    } else {
                        let stroke = style == LineStyle::Solid && thickness > 0;
                        self.set_fill(solid, stroke);
                        self.gal.line_width = t;
                        if stroke {
                            self.gal.draw_circle(base.start, f64::from(radius));
                        } else if solid {
                            let mut r = radius;
                            if thickness < 0 {
                                r = (r + thickness / 2).max(0);
                            }
                            self.gal.draw_circle(base.start, f64::from(r));
                        }
                    }
                }
                ShapeType::Poly => {
                    let outlines = poly_outlines(base);
                    if outline_mode {
                        for (o, _) in &outlines {
                            self.gal.draw_segment_chain(o, true, t);
                        }
                    } else {
                        fill_mode(self);
                        if style == LineStyle::Solid && thickness > 0 {
                            for (o, _) in &outlines {
                                self.gal.draw_segment_chain(o, true, t);
                            }
                        }
                        if solid {
                            for (o, holes) in outlines {
                                if thickness < 0 {
                                    let mut set = ShapePolySet::from_outline(&ShapeLineChain::from_points(&o, true));
                                    for h in &holes {
                                        set.add_hole(&ShapeLineChain::from_points(h, true), 0);
                                    }
                                    set.inflate(thickness / 2, CornerStrategy::RoundAllCorners, self.max_error, false);
                                    self.gal.draw_poly_set(&set);
                                } else {
                                    self.gal.emit(crate::scene::Shape::Polygon { outline: o, holes });
                                }
                            }
                        }
                    }
                }
                ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => {
                    let pts = if base.is_ellipse() { base.ellipse_points(self.max_error) } else { bezier_points(base, self.max_error) };
                    let closed = base.shape == ShapeType::Ellipse;
                    let solid = solid && base.shape != ShapeType::EllipseArc;
                    if outline_mode {
                        self.gal.draw_segment_chain(&pts, closed, t);
                    } else {
                        let stroke = style == LineStyle::Solid && thickness > 0;
                        if solid && pts.len() > 2 {
                            fill_mode(self);
                            self.gal.draw_polygon_points(&pts);
                        }
                        if stroke {
                            fill_mode(self);
                            self.gal.draw_segment_chain(&pts, closed, t);
                        }
                    }
                }
            }
        }
        if style != LineStyle::Solid {
            if !outline_mode {
                fill_mode(self);
            }
            for (a, b) in dashed_outline(base, style, line_thickness(base.stroke.width), self.max_error) {
                self.gal.draw_segment(a, b, t);
            }
        }
        if hatched {
            self.set_fill(false, true);
            self.gal.line_width = f64::from(hatch_line_width(base));
            for (a, b) in super::zone::shape_hatch_lines(base, self.max_error) {
                self.gal.draw_line(a, b);
            }
        }
    }

    fn draw_rect_shape(&mut self, base: &EdaShape, outline_mode: bool, style: LineStyle, solid: bool, thickness: i32) {
        let t = f64::from(thickness);
        let pts = rect_corners(base);
        if base.corner_radius > 0 {
            let outline = rounded_rect_outline(base, self.max_error);
            if outline_mode {
                self.gal.draw_segment_chain(&outline, true, t);
                return;
            }
            self.set_fill(true, false);
            if style == LineStyle::Solid && thickness > 0 {
                self.gal.draw_segment_chain(&outline, true, t);
            }
            if solid {
                let mut set = ShapePolySet::from_outline(&ShapeLineChain::from_points(&outline, true));
                if thickness < 0 {
                    set.inflate(thickness / 2, CornerStrategy::RoundAllCorners, self.max_error, false);
                }
                self.gal.draw_poly_set(&set);
            }
            return;
        }
        if outline_mode {
            for i in 0..4 {
                self.gal.draw_segment(pts[i], pts[(i + 1) % 4], t);
            }
            return;
        }
        self.set_fill(true, false);
        if style == LineStyle::Solid && thickness > 0 {
            for i in 0..4 {
                self.gal.draw_segment(pts[i], pts[(i + 1) % 4], t);
            }
        }
        if solid {
            let mut set = ShapePolySet::from_outline(&ShapeLineChain::from_points(&pts, true));
            if thickness < 0 {
                set.inflate(thickness / 2, CornerStrategy::RoundAllCorners, self.max_error, false);
            }
            self.gal.draw_poly_set(&set);
        }
    }
}

pub fn rounded_rect_outline(base: &EdaShape, max_error: i32) -> Vec<V2> {
    use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_round_chamfered_rect_to_polygon;
    use kelvin_engine::geom::eda_angle::EdaAngle as GeomAngle;
    let (x0, x1) = (base.start.x.min(base.end.x), base.start.x.max(base.end.x));
    let (y0, y1) = (base.start.y.min(base.end.y), base.start.y.max(base.end.y));
    let center = V2::new(((i64::from(x0) + i64::from(x1)) / 2) as i32, ((i64::from(y0) + i64::from(y1)) / 2) as i32);
    let mut set = ShapePolySet::new();
    let radius = base.corner_radius.min((x1 - x0).min(y1 - y0) / 2);
    transform_round_chamfered_rect_to_polygon(&mut set, center, V2::new(x1 - x0, y1 - y0), GeomAngle::degrees(0.0), radius, 0.0, 0, 0, max_error, ErrorLoc::Inside);
    if set.outline_count() == 0 {
        return Vec::new();
    }
    set.coutline(0).cpoints().to_vec()
}

pub fn line_thickness(width: i32) -> i32 {
    if width == 0 { 1 } else { width }
}

pub fn hatch_line_width(base: &EdaShape) -> i32 {
    base.stroke.width
}
