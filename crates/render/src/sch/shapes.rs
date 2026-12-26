// Port of KiCad 10.0.8 eeschema/sch_painter.cpp (draw( SCH_SHAPE )), eeschema/sch_shape.cpp (ViewGetLayers, Rotate,
// MirrorHorizontally, MirrorVertically) and common/eda_shape.cpp (getBoundingBox, computeArcBBox, rotate, flip, move,
// MakeEffectiveShapesForStroking).

use kelvin_engine::geom::shape_arc::ShapeArc;
use kelvin_engine::font;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::eda_angle::{EdaAngle, ANGLE_0, ANGLE_180, ANGLE_270, ANGLE_90};
use kelvin_engine::geom::roundrect::RoundRect;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::shape_rect::ShapeRect;
use kelvin_engine::geom::trigo::{calc_arc_center_d, rotate_point_around};
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::{FillType, LineStyle};
use kelvin_engine::sch::shape::{Shape, ShapeKind};
use kelvin_engine::settings::layer_ids::*;

use kelvin_engine::pcb::line_ending::{EndingStyle, PlacedEnding};
use kelvin_engine::settings::color4d::Color4d;
use super::gal::{Gal, Prim};
use super::painter::{color4d, ColorKey, Painter};
use super::stroke::{stroke, StrokeShape};

pub const SCH_MAX_ERROR: i32 = 200;

pub fn is_solid_fill(fill: FillType) -> bool {
    matches!(fill, FillType::Outline | FillType::Color | FillType::Background)
}

pub fn shape_view_layers(shape: &Shape, base_layer: i32) -> Vec<i32> {
    let first = if shape.private { LAYER_PRIVATE_NOTES } else { base_layer };
    let background = if base_layer == LAYER_DEVICE && shape.fill.kind == FillType::Background {
        LAYER_DEVICE_BACKGROUND
    } else {
        LAYER_SHAPES_BACKGROUND
    };
    vec![first, background, LAYER_SELECTION_SHADOWS]
}

fn bezier_points(shape: &Shape, max_error: i32) -> Vec<V2> {
    font::bezier::cubic_points([shape.start, shape.bezier_c1, shape.bezier_c2, shape.end], max_error)
}

fn ellipse_points(shape: &Shape) -> Vec<V2> {
    let mut points = shape.ellipse.polyline(shape.kind == ShapeKind::EllipseArc, SCH_MAX_ERROR);
    if shape.kind == ShapeKind::Ellipse {
        points.extend(points.first().copied());
    }
    points
}

fn rect_corners(shape: &Shape) -> [V2; 4] {
    [shape.start, V2::new(shape.end.x, shape.start.y), shape.end, V2::new(shape.start.x, shape.end.y)]
}

pub fn shape_bounding_box(shape: &Shape) -> Box2I {
    let mut bbox = Box2I::default();
    match shape.kind {
        ShapeKind::Rectangle => {
            for p in rect_corners(shape) {
                bbox.merge_point(p);
            }
        }
        ShapeKind::Circle => {
            bbox.set_origin(shape.start);
            bbox.inflate_by(shape.radius());
        }
        ShapeKind::Arc => {
            bbox.set_origin(shape.start);
            bbox.merge_point(shape.end);
            if shape.fill.kind != FillType::None {
                bbox.merge_point(shape.arc_center);
            }
            let radius = shape.radius();
            let (t1, t2) = shape.calc_arc_angles();
            let t1 = EdaAngle::degrees(t1).normalized();
            let t2 = EdaAngle::degrees(t2).normalized();
            let c = shape.arc_center;
            let marks = [(ANGLE_0, V2::new(c.x + radius, c.y)), (ANGLE_90, V2::new(c.x, c.y + radius)), (ANGLE_180, V2::new(c.x - radius, c.y)), (ANGLE_270, V2::new(c.x, c.y - radius))];
            for (angle, point) in marks {
                let crosses = if t2 > t1 { t1 < angle && t2 > angle } else { t1 < angle || t2 > angle };
                if crosses {
                    bbox.merge_point(point);
                }
            }
        }
        ShapeKind::Poly => {
            for &p in &shape.points {
                bbox.merge_point(p);
            }
        }
        ShapeKind::Bezier => {
            for p in bezier_points(shape, SCH_MAX_ERROR) {
                bbox.merge_point(p);
            }
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => bbox = shape.ellipse.bounding_box(shape.kind == ShapeKind::EllipseArc),
    }
    bbox.inflate_by(shape.stroke.width.max(0) / 2);
    bbox.normalize();
    bbox
}

pub fn rotate_shape_ccw(shape: &mut Shape, center: V2) {
    let rotate = |p: &mut V2| rotate_point_around(p, center, ANGLE_90);
    match shape.kind {
        ShapeKind::Rectangle | ShapeKind::Circle => {
            rotate(&mut shape.start);
            rotate(&mut shape.end);
        }
        ShapeKind::Arc => {
            rotate(&mut shape.start);
            rotate(&mut shape.end);
            rotate(&mut shape.arc_center);
            if let Some(cache) = &mut shape.arc_mid {
                rotate(&mut cache.start);
                rotate(&mut cache.end);
                rotate(&mut cache.mid);
                rotate(&mut cache.center);
            }
        }
        ShapeKind::Poly => shape.points.iter_mut().for_each(rotate),
        ShapeKind::Bezier => {
            rotate(&mut shape.start);
            rotate(&mut shape.end);
            rotate(&mut shape.bezier_c1);
            rotate(&mut shape.bezier_c2);
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            rotate(&mut shape.ellipse.center);
            shape.ellipse.rotation -= 90.0;
            shape.update_ellipse_ends();
        }
    }
}

pub fn mirror_shape(shape: &mut Shape, left_right: bool) {
    let mirror = |p: &mut V2| {
        if left_right {
            p.x = -p.x;
        } else {
            p.y = -p.y;
        }
    };
    match shape.kind {
        ShapeKind::Rectangle | ShapeKind::Circle => {
            mirror(&mut shape.start);
            mirror(&mut shape.end);
        }
        ShapeKind::Arc => {
            mirror(&mut shape.start);
            mirror(&mut shape.end);
            mirror(&mut shape.arc_center);
            std::mem::swap(&mut shape.start, &mut shape.end);
            shape.endings.swap(0, 1);
        }
        ShapeKind::Poly => shape.points.iter_mut().for_each(mirror),
        ShapeKind::Bezier => {
            mirror(&mut shape.start);
            mirror(&mut shape.end);
            mirror(&mut shape.bezier_c1);
            mirror(&mut shape.bezier_c2);
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            shape.ellipse.mirror(V2::ZERO, left_right);
            shape.update_ellipse_ends();
        }
    }
}

pub fn move_shape(shape: &mut Shape, offset: V2) {
    match shape.kind {
        ShapeKind::Arc => {
            shape.arc_center = shape.arc_center + offset;
            if let Some(cache) = &mut shape.arc_mid {
                cache.center = cache.center + offset;
                cache.start = cache.start + offset;
                cache.end = cache.end + offset;
                cache.mid = cache.mid + offset;
            }
            shape.start = shape.start + offset;
            shape.end = shape.end + offset;
        }
        ShapeKind::Rectangle | ShapeKind::Circle => {
            shape.start = shape.start + offset;
            shape.end = shape.end + offset;
        }
        ShapeKind::Poly => shape.points.iter_mut().for_each(|p| *p = *p + offset),
        ShapeKind::Bezier => {
            shape.start = shape.start + offset;
            shape.end = shape.end + offset;
            shape.bezier_c1 = shape.bezier_c1 + offset;
            shape.bezier_c2 = shape.bezier_c2 + offset;
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            shape.ellipse.center = shape.ellipse.center + offset;
            shape.update_ellipse_ends();
        }
    }
}

fn round_rect_polygon(shape: &Shape) -> ShapePolySet {
    let rect = ShapeRect::from_pos_size(shape.start, shape.end.x - shape.start.x, shape.end.y - shape.start.y);
    let mut poly = ShapePolySet::new();
    RoundRect::new(rect, shape.corner_radius, true).transform_to_polygon(&mut poly, SCH_MAX_ERROR);
    poly
}

pub fn draw_endings(gal: &mut Gal, endings: &[PlacedEnding], width: f64, color: &Color4d) {
    let line_width = width.round() as i32;
    for placed in endings {
        let polygon: Vec<V2D> = placed.ending.polygon(placed.point, placed.tangent, line_width).into_iter().map(V2D::from).collect();
        let stroke = f64::from(placed.ending.stroke_width);
        if placed.ending.style == EndingStyle::ArrowOpen {
            (gal.is_fill, gal.is_stroke) = (false, true);
            gal.stroke_color = color.clone();
            gal.line_width = if stroke > 0.0 { stroke } else { width };
            gal.draw_polyline(&polygon);
        } else {
            (gal.is_fill, gal.is_stroke) = (true, stroke > 0.0);
            gal.fill_color = color.clone();
            gal.stroke_color = color.clone();
            gal.line_width = stroke;
            gal.draw_polygon(&polygon);
        }
    }
}

pub fn draw_shape_geometry(gal: &mut Gal, shape: &Shape) {
    match shape.kind {
        ShapeKind::Arc => {
            let start = V2D::from(shape.start);
            let mid = V2D::from(shape.arc_mid());
            let end = V2D::from(shape.end);
            let center = calc_arc_center_d(start, mid, end);
            let start_angle = EdaAngle::from_vector_d(start - center);
            let mid_angle = EdaAngle::from_vector_d(mid - center);
            let end_angle = EdaAngle::from_vector_d(end - center);
            let angle = (mid_angle - start_angle).normalized180() + (end_angle - mid_angle).normalized180();
            gal.draw_arc(center, (start - center).euclidean_norm(), start_angle, angle);
        }
        ShapeKind::Circle => gal.draw_circle(V2D::from(shape.start), f64::from(shape.radius())),
        ShapeKind::Rectangle if shape.corner_radius > 0 => {
            let poly = round_rect_polygon(shape);
            for k in 0..poly.outline_count() {
                let outline = poly.coutline(k).cpoints().to_vec();
                let holes = (0..poly.hole_count(k)).map(|h| poly.chole(k, h).cpoints().to_vec()).collect();
                gal.draw_polygon_with_holes(outline, holes);
            }
        }
        ShapeKind::Rectangle => gal.draw_rectangle(V2D::from(shape.start), V2D::from(shape.end)),
        ShapeKind::Poly => {
            if shape.points.len() >= 2 {
                let points: Vec<V2D> = shape.points.iter().map(|&p| V2D::from(p)).collect();
                gal.draw_polygon(&points);
            }
        }
        ShapeKind::Bezier => gal.draw_curve(V2D::from(shape.start), V2D::from(shape.bezier_c1), V2D::from(shape.bezier_c2), V2D::from(shape.end), 0.0),
        ShapeKind::Ellipse => gal.draw_polygon(&ellipse_points(shape).into_iter().map(V2D::from).collect::<Vec<_>>()),
        ShapeKind::EllipseArc => gal.draw_polyline(&ellipse_points(shape).into_iter().map(V2D::from).collect::<Vec<_>>()),
    }
}

pub fn hatch_lines(shape: &Shape, effective_width: i32, curves: bool) -> Vec<(V2, V2)> {
    let slopes: &[f64] = match shape.fill.kind {
        FillType::CrossHatch => &[1.0, -1.0],
        FillType::Hatch => &[-1.0],
        FillType::ReverseHatch => &[1.0],
        _ => return Vec::new(),
    };
    let mut spacing = effective_width / 2 * 40;
    if spacing == 0 {
        return Vec::new();
    }
    let mut buffer = ShapePolySet::new();
    match shape.kind {
        ShapeKind::Arc | ShapeKind::Bezier | ShapeKind::EllipseArc if !curves => return Vec::new(),
        ShapeKind::Arc => {
            let mut chain = ShapeArc::new(shape.start, shape.arc_mid(), shape.end, 0).convert_to_polyline(SCH_MAX_ERROR, None);
            chain.append(shape.arc_center, false);
            chain.set_closed(true);
            buffer.add_outline(&chain);
        }
        ShapeKind::Bezier => {
            buffer.add_outline(&ShapeLineChain::from_points(&bezier_points(shape, SCH_MAX_ERROR), true));
        }
        ShapeKind::EllipseArc => {
            buffer.add_outline(&ShapeLineChain::from_points(&ellipse_points(shape), true));
        }
        ShapeKind::Ellipse => {
            buffer.add_outline(&ShapeLineChain::from_points(&shape.ellipse.polyline(false, SCH_MAX_ERROR), true));
        }
        ShapeKind::Rectangle => {
            let rect = ShapeRect::from_pos_size(shape.start, shape.end.x - shape.start.x, shape.end.y - shape.start.y);
            RoundRect::new(rect, shape.corner_radius, false).transform_to_polygon(&mut buffer, SCH_MAX_ERROR);
        }
        ShapeKind::Circle => transform_circle_to_polygon(&mut buffer, shape.start, shape.radius(), SCH_MAX_ERROR, ErrorLoc::Inside),
        ShapeKind::Poly => {
            if shape.points.is_empty() {
                return Vec::new();
            }
            buffer.add_outline(&ShapeLineChain::from_points(&shape.points, true));
        }
    }
    buffer.clear_arcs();
    let extents = buffer.bbox(0);
    let major_axis = extents.width().max(extents.height()) as i32;
    if major_axis / spacing > 100 {
        spacing = major_axis / 100;
    }
    buffer.generate_hatch_lines(slopes, spacing, -1).into_iter().map(|s| (s.a, s.b)).collect()
}

pub fn stroking_shapes(shape: &Shape) -> Vec<StrokeShape> {
    match shape.kind {
        ShapeKind::Arc => vec![StrokeShape::Arc { center: shape.arc_center, start: shape.start, end: shape.end }],
        ShapeKind::Circle => vec![StrokeShape::Arc { center: shape.start, start: shape.end, end: shape.end }],
        ShapeKind::Rectangle if shape.corner_radius > 0 => {
            let poly = round_rect_polygon(shape);
            let mut points = poly.coutline(0).cpoints().to_vec();
            if let Some(&first) = points.first() {
                points.push(first);
            }
            vec![StrokeShape::Chain(points)]
        }
        ShapeKind::Rectangle => {
            let c = rect_corners(shape);
            (0..4).map(|k| StrokeShape::Segment(c[k], c[(k + 1) % 4])).collect()
        }
        ShapeKind::Poly => shape.points.array_windows().map(|&[a, b]| StrokeShape::Segment(a, b)).collect(),
        ShapeKind::Bezier => vec![StrokeShape::Chain(bezier_points(shape, SCH_MAX_ERROR))],
        ShapeKind::Ellipse | ShapeKind::EllipseArc => vec![StrokeShape::Chain(ellipse_points(shape))],
    }
}

impl Painter<'_> {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_shape(&self, out: &mut Vec<Prim>, item: usize, shape: &Shape, uuid: Kiid, base_layer: i32, layer: i32, dimmed: bool) {
        if shape.private {
            return;
        }
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if self.settings.is_printing && shadows {
            return;
        }
        let line_style = if shape.stroke.style == LineStyle::Default { LineStyle::Solid } else { shape.stroke.style };
        let state = self.state(uuid);
        let symbol_child = base_layer == LAYER_DEVICE;
        let key = ColorKey::Shape {
            stroke: color4d(shape.stroke.color),
            fill: shape.fill.kind,
            fill_color: color4d(shape.fill.color),
            rule_area: base_layer == LAYER_RULE_AREAS,
            symbol_child,
        };
        let color = self.render_color(&key, layer, state, shadows, dimmed, false);
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        let pen = self.effective_pen_width(shape.stroke.width, symbol_child);
        let mut gal = self.gal(out, layer, item);
        if shadows {
            if self.settings.selection_fill_shapes {
                gal.is_fill = if shape.kind == ShapeKind::Arc { is_solid_fill(shape.fill.kind) } else { true };
                gal.fill_color = color.clone();
            } else {
                gal.is_fill = false;
            }
            gal.is_stroke = true;
            gal.line_width = self.line_width(pen, state, true);
            gal.stroke_color = color;
            draw_shape_geometry(&mut gal, shape);
        } else if matches!(layer, LAYER_DEVICE_BACKGROUND | LAYER_NOTES_BACKGROUND | LAYER_SHAPES_BACKGROUND) {
            let plotted_alone = self.settings.plotter_black_and_white && shape.fill.kind == FillType::Color && pen <= 0;
            if matches!(shape.fill.kind, FillType::Hatch | FillType::ReverseHatch | FillType::CrossHatch) {
                gal.is_fill = false;
                gal.is_stroke = true;
                gal.stroke_color = color.clone();
                let effective_width = match shape.stroke.width {
                    w if w > 0 => w,
                    w if w < 0 => 0,
                    _ => self.schematic.default_line_width,
                };
                gal.line_width = f64::from(effective_width / 2);
                for (a, b) in hatch_lines(shape, effective_width, self.sheet.screen.kicad11.is_some()) {
                    gal.draw_line(V2D::from(a), V2D::from(b));
                }
            }
            if matches!(shape.fill.kind, FillType::Color | FillType::Background) && (!self.settings.print_black_and_white || plotted_alone) {
                gal.is_fill = true;
                gal.is_stroke = false;
                gal.fill_color = color;
                draw_shape_geometry(&mut gal, shape);
            }
        } else if matches!(layer, LAYER_DEVICE | LAYER_NOTES | LAYER_PRIVATE_NOTES | LAYER_RULE_AREAS) {
            if shape.fill.kind == FillType::Outline {
                gal.is_fill = true;
                gal.is_stroke = false;
                gal.fill_color = color.clone();
                draw_shape_geometry(&mut gal, shape);
            }
            let line_width = self.line_width(pen, state, shadows);
            if line_width > 0.0 {
                gal.is_fill = false;
                gal.is_stroke = true;
                gal.line_width = line_width;
                gal.stroke_color = color.clone();
                let body = shape.ending_body(line_width.round() as i32);
                if line_style == LineStyle::Solid {
                    if let Some(body) = &body {
                        draw_shape_geometry(&mut gal, body);
                    }
                } else {
                    let ratios = self.settings.dash_ratios();
                    for part in body.iter().flat_map(stroking_shapes) {
                        stroke(&part, line_style, line_width.round() as i32, &ratios, &mut |a, b| {
                            if a == b {
                                gal.draw_line(V2D::from(a + V2::new(1, 1)), V2D::from(b));
                            } else {
                                gal.draw_line(V2D::from(a), V2D::from(b));
                            }
                        });
                    }
                }
                draw_endings(&mut gal, &shape.placed_endings(line_width.round() as i32), line_width, &color);
            }
        }
    }
}
