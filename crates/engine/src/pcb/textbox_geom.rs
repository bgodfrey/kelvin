// Port of KiCad 10.0.8 pcbnew/pcb_textbox.cpp (GetDrawPos, TransformShapeToPolygon) and common/eda_shape.cpp
// (GetCornersInSequence).

use crate::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;

use super::board::Board;
use super::footprint::Footprint;
use super::plot::brditems_textbox::textbox_text;
use super::text_polygons::effective_shown_text_shape;
use super::text_vars::textbox_shown_text;
use super::shape::{EdaShape, ShapeType};
use super::text::{HAlign, VAlign};
use super::textbox::TextBox;
use super::trigo::{rotate_point, EdaAngle, ANGLE_180, ANGLE_270, ANGLE_90};

pub fn corners_in_sequence(shape: &EdaShape, max_error: i32, angle: EdaAngle) -> [V2; 4] {
    let angle = angle.normalized();
    let bbox = shape.bounding_box(max_error);
    let (left, top, right, bottom) = (bbox.left(), bbox.top(), bbox.right(), bbox.bottom());
    if angle.0 == 0.0 {
        return [V2::new(left, top), V2::new(right, top), V2::new(right, bottom), V2::new(left, bottom)];
    } else if angle == ANGLE_90 {
        return [V2::new(left, bottom), V2::new(left, top), V2::new(right, top), V2::new(right, bottom)];
    } else if angle == ANGLE_180 {
        return [V2::new(right, bottom), V2::new(left, bottom), V2::new(left, top), V2::new(right, top)];
    } else if angle == ANGLE_270 {
        return [V2::new(right, top), V2::new(right, bottom), V2::new(left, bottom), V2::new(left, top)];
    }
    let mut corners: Vec<V2> = shape.poly.iter().filter_map(|polygon| polygon.first()).flat_map(|chain| chain.points.iter().copied()).collect();
    while corners.len() < 4 {
        let last = corners.last().copied().unwrap_or_default();
        corners.push(last + V2::new(10, 10));
    }
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (corners[0], corners[0], corners[0], corners[0]);
    for &corner in &corners {
        if corner.x < min_x.x {
            min_x = corner;
        }
        if corner.x > max_x.x {
            max_x = corner;
        }
        if corner.y < min_y.y {
            min_y = corner;
        }
        if corner.y > max_y.y {
            max_y = corner;
        }
    }
    if angle < ANGLE_90 {
        [min_x, min_y, max_x, max_y]
    } else if angle < ANGLE_180 {
        [max_y, min_x, min_y, max_x]
    } else if angle < ANGLE_270 {
        [max_x, max_y, min_x, min_y]
    } else {
        [min_y, max_x, max_y, min_x]
    }
}

fn mid(a: V2, b: V2) -> V2 {
    V2::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

pub fn textbox_draw_pos(board: &Board, textbox: &TextBox, is_flipped: bool) -> V2 {
    let text = &textbox.text;
    let corners = corners_in_sequence(&textbox.shape, board.design.max_error, text.angle);
    let mut h_align = text.h_align;
    if text.mirrored != is_flipped {
        h_align = h_align.flipped();
    }
    let center = V2::new(
        (corners[0].x + corners[1].x + corners[2].x + corners[3].x) / 4,
        (corners[0].y + corners[1].y + corners[2].y + corners[3].y) / 4,
    );
    let anchor = match (h_align, text.v_align) {
        (HAlign::Left, VAlign::Top) => corners[0],
        (HAlign::Center, VAlign::Top) => mid(corners[0], corners[1]),
        (HAlign::Right, VAlign::Top) => corners[1],
        (HAlign::Left, VAlign::Center) => mid(corners[0], corners[3]),
        (HAlign::Center, VAlign::Center) => center,
        (HAlign::Right, VAlign::Center) => mid(corners[1], corners[2]),
        (HAlign::Left, VAlign::Bottom) => corners[3],
        (HAlign::Center, VAlign::Bottom) => mid(corners[3], corners[2]),
        (HAlign::Right, VAlign::Bottom) => corners[2],
    };
    let mut offset = V2::default();
    match h_align {
        HAlign::Left => offset.x = textbox.margin_left,
        HAlign::Right => offset.x = -textbox.margin_right,
        HAlign::Center => {}
    }
    match text.v_align {
        VAlign::Top => offset.y = textbox.margin_top,
        VAlign::Bottom => offset.y = -textbox.margin_bottom,
        VAlign::Center => {}
    }
    anchor + rotate_point(offset, text.angle)
}

pub fn textbox_shape_to_polygon(textbox: &TextBox, buffer: &mut ShapePolySet, clearance: i32, max_error: i32, error_loc: ErrorLoc) {
    let width = textbox.shape.width() + 2 * clearance;
    let (points, closed) = match textbox.shape.shape {
        ShapeType::Rectangle => (textbox.shape.rect_corners().to_vec(), true),
        ShapeType::Poly => match textbox.shape.poly.first().and_then(|polygon| polygon.first()) {
            Some(outline) => (outline.points.clone(), outline.closed),
            None => (Vec::new(), false),
        },
        _ => return,
    };
    buffer.new_outline();
    for &point in &points {
        buffer.append(point, -1, -1);
    }
    if textbox.border_enabled && width > 0 {
        let segment_count = if closed { points.len() } else { points.len().saturating_sub(1) };
        for ii in 0..segment_count {
            transform_oval_to_polygon(buffer, points[ii], points[(ii + 1) % points.len()], width, max_error, error_loc, 0);
        }
    }
}

pub fn textbox_effective_shape(board: &Board, footprint: Option<&Footprint>, textbox: &TextBox) -> ShapeCompound {
    textbox_shown_effective_shape(board, textbox, &textbox_shown_text(board, footprint, textbox, 0))
}

pub fn textbox_shown_effective_shape(board: &Board, textbox: &TextBox, shown: &str) -> ShapeCompound {
    let text = textbox_text(board, textbox);
    let mut compound = effective_shown_text_shape(&text.base, shown, textbox.text.angle);
    if textbox.shape.stroke.width >= 0 {
        for shape in textbox.shape.make_effective_shapes(false, false, board.design.max_error) {
            compound.add_shape(shape);
        }
    }
    compound
}
