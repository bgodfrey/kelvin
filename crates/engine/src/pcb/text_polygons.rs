// Port of KiCad 10.0.8 pcbnew/pcb_text.cpp (GetDrawRotation, TransformTextToPolySet, buildBoundingHull,
// TransformShapeToPolygon) and common/eda_text.cpp (GetEffectiveTextShape).

use crate::font::{get_font, Angle, Glyph, HAlign as FontHAlign, Metrics, TextAttributes, VAlign as FontVAlign};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ErrorLoc, Shape};
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::{ShapePolySet, Threads};
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::V2;

use super::board::Board;
use super::footprint::Footprint;
use super::item_polygons::geom_angle;
use super::plot::brditems_text::rendered_text_shape;
use super::text::{EdaText, HAlign, Text, VAlign};
use super::text_vars::shown_text;
use super::trigo::{rotate_point_about, EdaAngle, ANGLE_180, ANGLE_90};
use super::units::ki_round;

pub fn draw_rotation(text: &EdaText, in_footprint: bool) -> EdaAngle {
    let mut rotation = text.angle;
    if in_footprint && text.keep_upright {
        while rotation > ANGLE_90 {
            rotation = rotation - ANGLE_180;
        }
        while rotation <= -ANGLE_90 {
            rotation = rotation + ANGLE_180;
        }
    } else {
        rotation = rotation.normalized();
    }
    rotation
}

pub fn attributes(text: &EdaText, rotation: EdaAngle) -> TextAttributes {
    TextAttributes {
        font_name: text.font_name.clone(),
        halign: match text.h_align {
            HAlign::Left => FontHAlign::Left,
            HAlign::Center => FontHAlign::Center,
            HAlign::Right => FontHAlign::Right,
        },
        valign: match text.v_align {
            VAlign::Top => FontVAlign::Top,
            VAlign::Center => FontVAlign::Center,
            VAlign::Bottom => FontVAlign::Bottom,
        },
        angle: Angle::from_degrees(rotation.degrees()),
        line_spacing: text.line_spacing,
        stroke_width: if text.widened { crate::kicad11::base_width(text.stroke_width) } else { text.stroke_width },
        italic: text.italic,
        bold: text.bold,
        underlined: false,
        mirrored: text.mirrored,
        multiline: text.multiline,
        size: text.size,
        keep_upright: text.keep_upright,
    }
}

fn append_outline(buffer: &mut ShapePolySet, points: &[V2]) {
    if points.len() < 3 {
        return;
    }
    let outline = buffer.new_outline();
    for &p in points {
        buffer.append(p, outline, -1);
    }
}

fn rendered_text(text: &EdaText, shown: &str, rotation: EdaAngle, max_error: i32, error_loc: ErrorLoc) -> ShapePolySet {
    rendered_text_shape(text, shown, rotation, max_error, error_loc)
}

pub fn simplified_text_shape(text: &EdaText, shown: &str, rotation: EdaAngle, max_error: i32) -> ShapePolySet {
    let mut shape = rendered_text(text, shown, rotation, max_error, ErrorLoc::Inside);
    shape.simplify();
    shape
}

fn glyph_poly_set(polygons: impl IntoIterator<Item = Vec<Vec<V2>>>) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for chains in polygons {
        let Some((outline, holes)) = chains.split_first() else { continue };
        let index = set.add_outline(&ShapeLineChain::from_points(outline, true));
        for hole in holes {
            set.add_hole(&ShapeLineChain::from_points(hole, true), index);
        }
    }
    set
}

fn add_glyph_triangles(compound: &mut ShapeCompound, mut glyph: ShapePolySet) {
    glyph.cache_triangulation_with(false, false, Threads::Caller);
    for poly in 0..glyph.triangulated_poly_count() as i32 {
        let triangles = glyph.triangulated_polygon(poly);
        for index in 0..triangles.get_triangle_count() {
            let (a, b, c) = triangles.get_triangle(index);
            let mut triangle = ShapeSimple::new();
            for point in [a, b, c] {
                triangle.append(point);
            }
            compound.add_shape(Shape::Simple(Box::new(triangle)));
        }
    }
}

pub fn effective_text_shape(board: &Board, footprint: Option<&Footprint>, text: &Text) -> ShapeCompound {
    let shown = shown_text(board, footprint, text, 0);
    let rotation = draw_rotation(&text.base, footprint.is_some());
    effective_shown_text_shape(&text.base, &shown, rotation)
}

pub fn effective_shown_text_shape(base: &EdaText, shown: &str, rotation: EdaAngle) -> ShapeCompound {
    let pen_width = base.effective_pen_width();
    let mut compound = ShapeCompound::new();
    let cache = base.render_cache.as_ref().filter(|c| base.is_outline_font() && c.text == shown && c.angle == rotation);
    if let Some(cache) = cache {
        for glyph in &cache.glyphs {
            let polygons = glyph.iter().map(|polygon| polygon.iter().map(|chain| chain.points.clone()).collect());
            add_glyph_triangles(&mut compound, glyph_poly_set(polygons));
        }
        return compound;
    }
    let font = get_font(&base.font_name, base.bold, base.italic, &[]);
    for glyph in font.draw(shown, base.pos, V2::ZERO, &attributes(base, rotation), &Metrics::DEFAULT) {
        match &glyph {
            Glyph::Stroke(_) => {
                for segment in glyph.stroke_segments() {
                    compound.add_shape(Shape::Segment(ShapeSegment::new(segment.start, segment.end, pen_width)));
                }
            }
            Glyph::Outline(outline) => {
                let polygons = outline
                    .polygons
                    .iter()
                    .map(|polygon| std::iter::once(polygon.outline.clone()).chain(polygon.holes.iter().cloned()).collect());
                add_glyph_triangles(&mut compound, glyph_poly_set(polygons));
            }
        }
    }
    compound
}

pub fn text_effective_shape(board: &Board, footprint: Option<&Footprint>, text: &Text, max_error: i32) -> Shape {
    if text.knockout {
        let mut shape = ShapePolySet::new();
        text_to_poly_set(board, footprint, text, true, &mut shape, 0, max_error, ErrorLoc::Inside);
        return Shape::PolySet(Box::new(shape));
    }
    Shape::Compound(effective_text_shape(board, footprint, text))
}

fn build_bounding_hull(buffer: &mut ShapePolySet, rendered: &ShapePolySet, clearance: i32, rotation: EdaAngle, draw_pos: V2) {
    let mut poly = rendered.clone();
    poly.rotate(geom_angle(-rotation), draw_pos);
    let rect = poly.bbox(clearance);
    let origin = rect.origin();
    let (right, bottom) = (rect.right(), rect.bottom());
    let corners = [origin, V2::new(right, origin.y), V2::new(right, bottom), V2::new(origin.x, bottom)];
    let corners: Vec<V2> = corners.iter().map(|&c| rotate_point_about(c, draw_pos, rotation)).collect();
    append_outline(buffer, &corners);
}

pub fn knockout_text_margin(size: V2, thickness: i32) -> i32 {
    ki_round(thickness as f64 / 2.0).max(ki_round(size.y as f64 / 9.0))
}

#[allow(clippy::too_many_arguments)]
pub fn text_to_poly_set(
    board: &Board,
    footprint: Option<&Footprint>,
    text: &Text,
    knockout: bool,
    buffer: &mut ShapePolySet,
    clearance: i32,
    max_error: i32,
    error_loc: ErrorLoc,
) {
    let shape = simplified_rendered_text(board, footprint, text, max_error, error_loc);
    rendered_text_to_poly_set(text, footprint.is_some(), shape, knockout, buffer, clearance, max_error, error_loc);
}

pub fn simplified_rendered_text(board: &Board, footprint: Option<&Footprint>, text: &Text, max_error: i32, error_loc: ErrorLoc) -> ShapePolySet {
    let shown = shown_text(board, footprint, text, 0);
    let rotation = draw_rotation(&text.base, footprint.is_some());
    let mut shape = rendered_text(&text.base, &shown, rotation, max_error, error_loc);
    shape.simplify();
    shape
}

#[allow(clippy::too_many_arguments)]
pub fn rendered_text_to_poly_set(
    text: &Text,
    in_footprint: bool,
    mut shape: ShapePolySet,
    knockout: bool,
    buffer: &mut ShapePolySet,
    mut clearance: i32,
    max_error: i32,
    error_loc: ErrorLoc,
) {
    if knockout {
        let rotation = draw_rotation(&text.base, in_footprint);
        let margin = knockout_text_margin(text.base.size, text.base.effective_pen_width());
        let mut hull = ShapePolySet::new();
        build_bounding_hull(&mut hull, &shape, margin + clearance, rotation, text.base.pos);
        hull.boolean_subtract(&shape);
        buffer.append_set(&hull);
    } else {
        if clearance > 0 || error_loc == ErrorLoc::Outside {
            if error_loc == ErrorLoc::Outside {
                clearance += max_error;
            }
            shape.inflate(clearance, CornerStrategy::RoundAllCorners, max_error, false);
        }
        buffer.append_set(&shape);
    }
}

pub fn transform_text_to_poly_set(
    board: &Board,
    footprint: Option<&Footprint>,
    text: &Text,
    buffer: &mut ShapePolySet,
    clearance: i32,
    max_error: i32,
    error_loc: ErrorLoc,
) {
    let shown = shown_text(board, footprint, text, 0);
    let rotation = draw_rotation(&text.base, footprint.is_some());
    let mut rendered = rendered_text(&text.base, &shown, rotation, max_error, error_loc);
    rendered.simplify();
    if text.knockout {
        let margin = knockout_text_margin(text.base.size, text.base.effective_pen_width());
        let mut hull = ShapePolySet::new();
        build_bounding_hull(&mut hull, &rendered, margin + clearance, rotation, text.base.pos);
        hull.boolean_subtract(&rendered);
        buffer.append_set(&hull);
    } else {
        let mut shape = rendered;
        if clearance > 0 || error_loc == ErrorLoc::Outside {
            let amount = if error_loc == ErrorLoc::Outside { clearance + max_error } else { clearance };
            shape.inflate(amount, CornerStrategy::RoundAllCorners, max_error, false);
        }
        buffer.append_set(&shape);
    }
}

pub fn text_to_polygon(
    board: &Board,
    footprint: Option<&Footprint>,
    text: &Text,
    buffer: &mut ShapePolySet,
    clearance: i32,
    max_error: i32,
    error_loc: ErrorLoc,
) {
    let mut poly = ShapePolySet::new();
    transform_text_to_poly_set(board, footprint, text, &mut poly, 0, max_error, error_loc);
    let rotation = draw_rotation(&text.base, footprint.is_some());
    build_bounding_hull(buffer, &poly, clearance, rotation, text.base.pos);
}
