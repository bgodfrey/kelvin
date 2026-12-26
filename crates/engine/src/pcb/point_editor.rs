// Port of KiCad 10.0.8 common/tool/point_editor_behavior.cpp, the contour walk of common/tool/edit_points.cpp, and the
// RECTANGLE_POINT_EDIT_BEHAVIOR of pcbnew/tools/pcb_point_editor.cpp.

use crate::geom::seg::Seg;
use crate::geom::vector2d::{V2D, ECOORD_MAX};
use crate::geom::V2;

use super::barcode::Barcode;
use super::edit_constraints::EditConstraint;
use super::image::ReferenceImage;
use super::layer::PcbLayerId;
use super::pad::Pad;
use super::padstack::PadShape;
use super::polyline::{LineChain, SHAPE_IS_PT};
use super::shape::{EdaShape, ShapeType};
use super::textbox::TextBox;
use super::trigo::{ANGLE_180, ANGLE_270, ANGLE_90, rotate_point};
use super::units::{ki_round, mils_to_iu};
use crate::geom::util::sign;
use crate::properties::acc_image::{reference_image_size, set_image_scale};
use crate::properties::item::ItemMut;

const DRAW_ARC_CENTER_MAX_ANGLE: f64 = 50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditLine {
    pub origin: usize,
    pub end: usize,
    pub has_center_point: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditPoints {
    pub points: Vec<V2>,
    pub lines: Vec<EditLine>,
    contours: Vec<usize>,
    swap_x: bool,
    swap_y: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edited {
    Point(usize),
    Line(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcEditMode {
    KeepCenterAdjustAngleRadius,
    KeepCenterEndsAdjustAngle,
    KeepEndpointsOrStartDirection,
}

impl EditPoints {
    pub(crate) fn add_point(&mut self, point: V2) {
        self.points.push(point);
    }

    pub(crate) fn add_line(&mut self, origin: usize, end: usize) {
        self.lines.push(EditLine { origin, end, has_center_point: true });
    }

    pub(crate) fn add_indicator_line(&mut self, origin: usize, end: usize) {
        self.lines.push(EditLine { origin, end, has_center_point: false });
    }

    fn add_break(&mut self) {
        self.contours.push(self.points.len() - 1);
    }

    fn contour_start_idx(&self, point: usize) -> usize {
        let mut last = 0;
        for &index in &self.contours {
            if index >= point {
                return last;
            }
            last = index + 1;
        }
        last
    }

    fn is_contour_end(&self, point: usize) -> bool {
        for &index in &self.contours {
            if index == point {
                return true;
            }
            if index > point {
                break;
            }
        }
        point + 1 == self.points.len()
    }

    pub fn has(&self, edited: Edited) -> bool {
        match edited {
            Edited::Point(index) => index < self.points.len(),
            Edited::Line(index) => self.lines.get(index).is_some_and(|line| line.has_center_point),
        }
    }

    pub fn position(&self, edited: Edited) -> V2 {
        match edited {
            Edited::Point(index) => self.points[index],
            Edited::Line(index) => {
                let line = self.lines[index];
                self.points[line.origin] / 2.0 + self.points[line.end] / 2.0
            }
        }
    }

    pub fn set_position(&mut self, edited: Edited, position: V2) {
        match edited {
            Edited::Point(index) => self.points[index] = position,
            Edited::Line(index) => {
                let difference = position - self.position(edited);
                let line = self.lines[index];
                self.points[line.origin] = self.points[line.origin] + difference;
                self.points[line.end] = self.points[line.end] + difference;
            }
        }
    }
}

pub fn build_for_poly_outline<'a>(contours: impl Iterator<Item = &'a LineChain>) -> EditPoints {
    let mut points = EditPoints::default();
    for chain in contours {
        for (index, &point) in chain.points.iter().enumerate() {
            points.add_point(point);
            if index + 1 == chain.points.len() {
                points.add_break();
            }
        }
    }
    let count = points.points.len();
    if count == 0 {
        return points;
    }
    for i in 0..count - 1 {
        if points.is_contour_end(i) {
            points.add_line(i, points.contour_start_idx(i));
        } else {
            points.add_line(i, i + 1);
        }
    }
    points.add_line(count - 1, points.contour_start_idx(count - 1));
    points
}

pub fn update_outline_from_points<'a>(contours: impl Iterator<Item = &'a mut LineChain>, points: &EditPoints) {
    let mut global = 0;
    for chain in contours {
        for index in 0..chain.points.len() {
            set_point(chain, index, points.points[global]);
            global += 1;
        }
    }
}

fn set_point(chain: &mut LineChain, index: usize, position: V2) {
    chain.points[index] = position;
    let first = chain.shapes[index].0;
    if first != SHAPE_IS_PT {
        convert_arc(chain, first);
    }
    let second = chain.shapes[index].1;
    if second != SHAPE_IS_PT {
        convert_arc(chain, second);
    }
}

fn convert_arc(chain: &mut LineChain, arc: isize) {
    if arc as usize >= chain.arcs.len() {
        return;
    }
    for shape in chain.shapes.arc_entries_mut() {
        for index in [&mut shape.0, &mut shape.1] {
            if *index == arc {
                *index = SHAPE_IS_PT;
            }
            if *index > arc {
                *index -= 1;
            }
        }
        if shape.1 != SHAPE_IS_PT && shape.0 == SHAPE_IS_PT {
            std::mem::swap(&mut shape.0, &mut shape.1);
        }
    }
    chain.arcs.remove(arc as usize);
    if chain.arcs.is_empty() {
        chain.shapes.compact();
    }
}

const SEGMENT_START: usize = 0;
const SEGMENT_END: usize = 1;
const CIRC_CENTER: usize = 0;
const CIRC_END: usize = 1;
const BEZIER_START: usize = 0;
const BEZIER_CTRL_PT1: usize = 1;
const BEZIER_CTRL_PT2: usize = 2;
const BEZIER_END: usize = 3;
const ARC_START: usize = 0;
const ARC_MID: usize = 1;
const ARC_END: usize = 2;
const ARC_CENTER: usize = 3;
const RECT_TOP_LEFT: usize = 0;
const RECT_TOP_RIGHT: usize = 1;
const RECT_BOT_RIGHT: usize = 2;
const RECT_BOT_LEFT: usize = 3;
const RECT_CENTER: usize = 4;
const RECT_RADIUS: usize = 5;
const RECT_TOP: usize = 0;
const RECT_RIGHT: usize = 1;
const RECT_BOT: usize = 2;
const RECT_LEFT: usize = 3;

pub fn shape_45_degree_constrainer(shape: &EdaShape, points: &EditPoints, edited: usize) -> Option<V2> {
    match shape.shape {
        ShapeType::Segment => points.points.get((edited + 1) % points.points.len()).copied(),
        ShapeType::Circle => points.points.get(CIRC_CENTER).copied(),
        ShapeType::Arc => points.points.get(ARC_CENTER).copied(),
        _ => None,
    }
}

pub fn make_shape_points(shape: &EdaShape, max_error: i32) -> EditPoints {
    let mut points = EditPoints::default();
    match shape.shape {
        ShapeType::Segment => {
            points.add_point(shape.start);
            points.add_point(shape.end);
        }
        ShapeType::Rectangle => return make_rectangle_points(shape.start, shape.end, shape, max_error),
        ShapeType::Arc => {
            points.add_point(shape.start);
            points.add_point(shape.arc_mid());
            points.add_point(shape.end);
            points.add_point(shape.arc_center);
            points.add_indicator_line(ARC_CENTER, ARC_START);
            points.add_indicator_line(ARC_CENTER, ARC_END);
        }
        ShapeType::Circle => {
            points.add_point(shape.shape_center(max_error));
            points.add_point(shape.end);
        }
        ShapeType::Poly => return build_for_poly_outline(shape.poly.iter().flatten()),
        ShapeType::Ellipse | ShapeType::EllipseArc => points.add_point(shape.ellipse.center),
        ShapeType::Bezier => {
            points.add_point(shape.start);
            points.add_point(shape.bezier_c1);
            points.add_point(shape.bezier_c2);
            points.add_point(shape.end);
            points.add_indicator_line(BEZIER_START, BEZIER_CTRL_PT1);
            points.add_indicator_line(BEZIER_CTRL_PT2, BEZIER_END);
        }
    }
    points
}

fn make_rectangle_points(mut top_left: V2, mut bot_right: V2, shape: &EdaShape, max_error: i32) -> EditPoints {
    let mut points = EditPoints::default();
    points.swap_x = top_left.x > bot_right.x;
    points.swap_y = top_left.y > bot_right.y;
    if points.swap_x {
        std::mem::swap(&mut top_left.x, &mut bot_right.x);
    }
    if points.swap_y {
        std::mem::swap(&mut top_left.y, &mut bot_right.y);
    }
    points.add_point(top_left);
    points.add_point(V2::new(bot_right.x, top_left.y));
    points.add_point(bot_right);
    points.add_point(V2::new(top_left.x, bot_right.y));
    points.add_point(shape.shape_center(max_error));
    points.add_point(V2::new(bot_right.x - shape.corner_radius, top_left.y));
    points.add_line(RECT_TOP_LEFT, RECT_TOP_RIGHT);
    points.add_line(RECT_TOP_RIGHT, RECT_BOT_RIGHT);
    points.add_line(RECT_BOT_RIGHT, RECT_BOT_LEFT);
    points.add_line(RECT_BOT_LEFT, RECT_TOP_LEFT);
    points
}

pub fn update_shape(shape: &mut EdaShape, edited: Edited, points: &mut EditPoints, cursor: V2, arc_mode: ArcEditMode, max_error: i32, mil: i32) {
    let p = |index: usize| points.points[index];
    match shape.shape {
        ShapeType::Segment => {
            if edited == Edited::Point(SEGMENT_START) {
                shape.start = p(SEGMENT_START);
            } else if edited == Edited::Point(SEGMENT_END) {
                shape.end = p(SEGMENT_END);
            }
        }
        ShapeType::Rectangle => {
            update_rectangle(shape, edited, points, max_error, V2::new(mil, mil), (false, false));
        }
        ShapeType::Arc => update_arc(shape, edited, [p(ARC_START), p(ARC_MID), p(ARC_END), p(ARC_CENTER)], cursor, arc_mode, mil),
        ShapeType::Circle => {
            if edited == Edited::Point(CIRC_CENTER) {
                shape.start = p(CIRC_CENTER);
            } else {
                shape.end = p(CIRC_END);
            }
        }
        ShapeType::Poly => update_outline_from_points(shape.poly.iter_mut().flatten(), points),
        ShapeType::Bezier => match edited {
            Edited::Point(BEZIER_START) => shape.start = p(BEZIER_START),
            Edited::Point(BEZIER_CTRL_PT1) => shape.bezier_c1 = p(BEZIER_CTRL_PT1),
            Edited::Point(BEZIER_CTRL_PT2) => shape.bezier_c2 = p(BEZIER_CTRL_PT2),
            Edited::Point(BEZIER_END) => shape.end = p(BEZIER_END),
            _ => {}
        },
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            shape.ellipse.center = p(0);
            shape.update_ellipse_ends();
        }
    }
}

fn pad_is_vertical(pad: &Pad) -> bool {
    let orientation = pad.padstack.orientation.normalized();
    orientation == ANGLE_90 || orientation == ANGLE_270
}

fn pad_rectangle_shape(shape: PadShape) -> bool {
    matches!(shape, PadShape::Oval | PadShape::Trapezoid | PadShape::Rectangle | PadShape::RoundRect | PadShape::ChamferedRect)
}

pub fn make_pad_points(pad: &Pad, layer: PcbLayerId, locked: bool) -> EditPoints {
    let mut points = EditPoints::default();
    if locked {
        return points;
    }
    let shape_pos = pad.shape_pos(layer);
    let size = pad.size(layer);
    let mut half = V2::new(size.x / 2, size.y / 2);
    let shape = pad.shape(layer);
    if shape == PadShape::Circle {
        points.add_point(V2::new(shape_pos.x + half.x, shape_pos.y));
    } else if pad_rectangle_shape(shape) && pad.padstack.orientation.is_cardinal() {
        if pad_is_vertical(pad) {
            half = V2::new(half.y, half.x);
        }
        points.add_point(shape_pos - half);
        points.add_point(V2::new(shape_pos.x + half.x, shape_pos.y - half.y));
        points.add_point(shape_pos + half);
        points.add_point(V2::new(shape_pos.x - half.x, shape_pos.y + half.y));
    }
    points
}

pub fn update_pad(pad: &mut Pad, layer: PcbLayerId, edited: Edited, points: &EditPoints) {
    let shape = pad.shape(layer);
    if shape == PadShape::Circle {
        let end = points.points[0];
        let diameter = 2 * (end - pad.pos).euclidean_norm();
        pad.padstack.set_size(V2::new(diameter, diameter), layer);
        return;
    }
    if !pad_rectangle_shape(shape) {
        return;
    }
    let corner = |index: usize| points.points[index];
    let (mut top_left, mut top_right, mut bot_left, mut bot_right) = (corner(RECT_TOP_LEFT), corner(RECT_TOP_RIGHT), corner(RECT_BOT_LEFT), corner(RECT_BOT_RIGHT));
    let (hole_center, hole_size) = (pad.pos, pad.padstack.drill.size);
    let min = mils_to_iu(1.0);
    pin_edited_corner_around_hole(edited, &mut top_left, &mut top_right, &mut bot_left, &mut bot_right, min, min, hole_center, hole_size);
    let first_diagonal = edited == Edited::Point(RECT_TOP_LEFT) || edited == Edited::Point(RECT_BOT_RIGHT);
    let offset = pad.padstack.copper_layer(layer).shape.offset;
    if offset != V2::ZERO || (hole_size.x != 0 && hole_size.y != 0) {
        let center = pad.pos;
        let dist = if first_diagonal {
            [center.x - top_left.x, center.y - top_left.y, bot_right.x - center.x, bot_right.y - center.y]
        } else {
            [center.x - bot_left.x, center.y - top_right.y, top_right.x - center.x, bot_left.y - center.y]
        };
        let mut pad_size = V2::new(dist[0] + dist[2], dist[1] + dist[3]);
        let delta_offset = V2::new(pad_size.x / 2 - dist[2], pad_size.y / 2 - dist[3]);
        if pad_is_vertical(pad) {
            pad_size = V2::new(pad_size.y, pad_size.x);
        }
        let delta_offset = rotate_point(delta_offset, -pad.padstack.orientation);
        pad.padstack.set_size(pad_size, layer);
        pad.padstack.copper_layer_mut(layer).shape.offset = -delta_offset;
    } else {
        let (left, top, right, bottom) = if first_diagonal {
            (top_left.x, top_left.y, bot_right.x, bot_right.y)
        } else {
            (bot_left.x, top_right.y, top_right.x, bot_left.y)
        };
        let mut pad_size = V2::new((right - left).abs(), (bottom - top).abs());
        if pad_is_vertical(pad) {
            pad_size = V2::new(pad_size.y, pad_size.x);
        }
        pad.padstack.set_size(pad_size, layer);
        pad.pos = V2::new((left + right) / 2, (top + bottom) / 2);
    }
}

const REFIMG_ORIGIN: usize = RECT_CENTER;

fn reference_image_corners(image: &ReferenceImage) -> (V2, V2) {
    let size = reference_image_size(image);
    let half = V2::new(size.x / 2, size.y / 2);
    (image.pos - half, image.pos + half)
}

pub fn make_reference_image_points(image: &ReferenceImage) -> EditPoints {
    let (top_left, bot_right) = reference_image_corners(image);
    let mut points = EditPoints::default();
    points.add_point(top_left);
    points.add_point(V2::new(bot_right.x, top_left.y));
    points.add_point(bot_right);
    points.add_point(V2::new(top_left.x, bot_right.y));
    points.add_point(image.pos + image.transform_origin_offset);
    points
}

pub fn update_reference_image(image: &mut ReferenceImage, edited: Edited, points: &EditPoints) {
    let corner = |index: usize| points.points[index];
    let (top_left, top_right, bot_left, bot_right) = (corner(RECT_TOP_LEFT), corner(RECT_TOP_RIGHT), corner(RECT_BOT_LEFT), corner(RECT_BOT_RIGHT));
    let transform_origin = corner(REFIMG_ORIGIN);
    if edited == Edited::Point(REFIMG_ORIGIN) {
        let middle = top_left + bot_right;
        image.transform_origin_offset = transform_origin - V2::new(middle.x / 2, middle.y / 2);
        return;
    }
    let old_origin = image.pos + image.transform_origin_offset;
    let old_size = reference_image_size(image);
    let half = |v: V2| V2::new(v.x / 2, v.y / 2);
    let mut old_corner = image.pos;
    let new_corner = match edited {
        Edited::Point(RECT_TOP_LEFT) => {
            old_corner = old_corner - half(old_size);
            Some(top_left)
        }
        Edited::Point(RECT_TOP_RIGHT) => {
            old_corner = old_corner - half(V2::new(-old_size.x, old_size.y));
            Some(top_right)
        }
        Edited::Point(RECT_BOT_LEFT) => {
            old_corner = old_corner - half(V2::new(old_size.x, -old_size.y));
            Some(bot_left)
        }
        Edited::Point(RECT_BOT_RIGHT) => {
            old_corner = old_corner + half(old_size);
            Some(bot_right)
        }
        _ => None,
    };
    let Some(mut new_corner) = new_corner else { return };
    new_corner = new_corner - transform_origin;
    old_corner = old_corner - old_origin;
    if sign(new_corner.x) != sign(old_corner.x) || sign(new_corner.y) != sign(old_corner.y) {
        new_corner = V2::ZERO;
    }
    let new_length = f64::from(new_corner.euclidean_norm());
    let old_length = f64::from(old_corner.euclidean_norm());
    let mut ratio = if old_length > 0.0 { new_length / old_length } else { 1.0 };
    let min = f64::from(mils_to_iu(50.0));
    let new_width = (f64::from(old_size.x) * ratio).max(min);
    let new_height = (f64::from(old_size.y) * ratio).max(min);
    ratio = (new_width / f64::from(old_size.x)).min(new_height / f64::from(old_size.y));
    let scale = image.scale * ratio;
    set_image_scale(&mut ItemMut::ReferenceImage(image), scale);
}

fn barcode_rectangle(barcode: &Barcode, max_error: i32) -> EdaShape {
    let mut dummy = EdaShape::new(ShapeType::Rectangle);
    dummy.start = barcode.pos - V2::new(barcode.width / 2, barcode.height / 2);
    dummy.end = dummy.start + V2::new(barcode.width, barcode.height);
    dummy.rotate(barcode.pos, barcode.angle, max_error);
    dummy
}

pub fn make_barcode_points(barcode: &Barcode, max_error: i32) -> Option<EditPoints> {
    if !barcode.angle.is_cardinal() {
        return None;
    }
    let dummy = barcode_rectangle(barcode, max_error);
    Some(make_rectangle_points(dummy.start, dummy.end, &dummy, max_error))
}

pub fn barcode_constraint(barcode: &Barcode, points: &EditPoints, edited: Edited) -> Option<EditConstraint> {
    if !barcode.keep_square() {
        return None;
    }
    let opposite = match edited {
        Edited::Point(RECT_TOP_LEFT) => RECT_BOT_RIGHT,
        Edited::Point(RECT_TOP_RIGHT) => RECT_BOT_LEFT,
        Edited::Point(RECT_BOT_RIGHT) => RECT_TOP_LEFT,
        Edited::Point(RECT_BOT_LEFT) => RECT_TOP_RIGHT,
        _ => return None,
    };
    Some(EditConstraint::Deg45 { constrainer: points.points[opposite] })
}

pub fn update_barcode(barcode: &mut Barcode, edited: Edited, points: &mut EditPoints, max_error: i32, mil: i32) {
    if !barcode.angle.is_cardinal() {
        return;
    }
    let mut dummy = barcode_rectangle(barcode, max_error);
    update_rectangle(&mut dummy, edited, points, max_error, V2::new(mil, mil), (false, false));
    let center = dummy.shape_center(max_error);
    dummy.rotate(center, -barcode.angle, max_error);
    barcode.pos = dummy.shape_center(max_error);
    barcode.width = dummy.end.x - dummy.start.x;
    barcode.height = dummy.end.y - dummy.start.y;
}

pub fn textbox_corners(textbox: &TextBox) -> (V2, V2) {
    let (start, end) = (textbox.shape.start, textbox.shape.end);
    let rotation = textbox.text.angle;
    if rotation == ANGLE_90 {
        (V2::new(start.x, end.y), V2::new(end.x, start.y))
    } else if rotation == ANGLE_180 {
        (end, start)
    } else if rotation == ANGLE_270 {
        (V2::new(end.x, start.y), V2::new(start.x, end.y))
    } else {
        (start, end)
    }
}

fn textbox_flips(textbox: &TextBox) -> (bool, bool) {
    let rotation = textbox.text.angle;
    (rotation == ANGLE_180 || rotation == ANGLE_270, rotation == ANGLE_90 || rotation == ANGLE_180)
}

pub fn make_textbox_points(textbox: &TextBox, max_error: i32) -> Option<EditPoints> {
    if textbox.shape.shape != ShapeType::Rectangle {
        return None;
    }
    let (top_left, bot_right) = textbox_corners(textbox);
    Some(make_rectangle_points(top_left, bot_right, &textbox.shape, max_error))
}

pub fn update_textbox(textbox: &mut TextBox, edited: Edited, points: &mut EditPoints, max_error: i32, min_size: V2, mil: i32) {
    if textbox.shape.shape != ShapeType::Rectangle {
        return;
    }
    let flips = textbox_flips(textbox);
    let moved = update_rectangle(&mut textbox.shape, edited, points, max_error, V2::new(mil.max(min_size.x), mil.max(min_size.y)), flips);
    textbox.text.pos = textbox.text.pos + moved;
}

fn update_rectangle(shape: &mut EdaShape, edited: Edited, points: &mut EditPoints, max_error: i32, min: V2, (flip_x, flip_y): (bool, bool)) -> V2 {
    let (swap_x, swap_y) = (points.swap_x, points.swap_y);
    let put_left = |shape: &mut EdaShape, value: i32| if flip_x { shape.end.x = value } else { shape.start.x = value };
    let put_right = |shape: &mut EdaShape, value: i32| if flip_x { shape.start.x = value } else { shape.end.x = value };
    let put_top = |shape: &mut EdaShape, value: i32| if flip_y { shape.end.y = value } else { shape.start.y = value };
    let put_bottom = |shape: &mut EdaShape, value: i32| if flip_y { shape.start.y = value } else { shape.end.y = value };
    let set_left = |shape: &mut EdaShape, left: i32| if swap_x { put_right(shape, left) } else { put_left(shape, left) };
    let set_right = |shape: &mut EdaShape, right: i32| if swap_x { put_left(shape, right) } else { put_right(shape, right) };
    let set_top = |shape: &mut EdaShape, top: i32| if swap_y { put_bottom(shape, top) } else { put_top(shape, top) };
    let set_bottom = |shape: &mut EdaShape, bottom: i32| if swap_y { put_top(shape, bottom) } else { put_bottom(shape, bottom) };
    let mut moved = V2::ZERO;

    let mut top_left = points.points[RECT_TOP_LEFT];
    let mut top_right = points.points[RECT_TOP_RIGHT];
    let mut bot_left = points.points[RECT_BOT_LEFT];
    let mut bot_right = points.points[RECT_BOT_RIGHT];
    pin_edited_corner(edited, &mut top_left, &mut top_right, &mut bot_left, &mut bot_right, min.x, min.y);

    let corner = [RECT_TOP_LEFT, RECT_TOP_RIGHT, RECT_BOT_RIGHT, RECT_BOT_LEFT].map(Edited::Point).contains(&edited);
    if corner {
        set_top(shape, top_left.y);
        set_left(shape, top_left.x);
        set_right(shape, bot_right.x);
        set_bottom(shape, bot_right.y);
    } else if edited == Edited::Point(RECT_CENTER) {
        let move_vector = points.points[RECT_CENTER] - shape.shape_center(max_error);
        shape.move_by(move_vector);
        moved = move_vector;
    } else if edited == Edited::Point(RECT_RADIUS) {
        let width = (bot_right.x - top_left.x).abs();
        let height = (bot_right.y - top_left.y).abs();
        let max_radius = width.min(height) / 2;
        let x = points.points[RECT_RADIUS].x.clamp(bot_right.x - max_radius, bot_right.x);
        points.points[RECT_RADIUS] = V2::new(x, top_left.y);
        shape.set_corner_radius(bot_right.x - x);
    } else if edited == Edited::Line(RECT_TOP) {
        set_top(shape, top_left.y);
    } else if edited == Edited::Line(RECT_LEFT) {
        set_left(shape, top_left.x);
    } else if edited == Edited::Line(RECT_BOT) {
        set_bottom(shape, bot_right.y);
    } else if edited == Edited::Line(RECT_RIGHT) {
        set_right(shape, bot_right.x);
    }
    moved
}

pub(crate) fn pin_edited_corner(edited: Edited, top_left: &mut V2, top_right: &mut V2, bot_left: &mut V2, bot_right: &mut V2, min_width: i32, min_height: i32) {
    pin_edited_corner_around_hole(edited, top_left, top_right, bot_left, bot_right, min_width, min_height, V2::ZERO, V2::ZERO);
}

pub(crate) fn pin_edited_corner_around_hole(
    edited: Edited,
    top_left: &mut V2,
    top_right: &mut V2,
    bot_left: &mut V2,
    bot_right: &mut V2,
    min_width: i32,
    min_height: i32,
    hole: V2,
    hole_size: V2,
) {
    let (half_x, half_y) = (hole_size.x / 2, hole_size.y / 2);
    let has_hole = hole_size.x != 0;
    match edited {
        Edited::Point(RECT_TOP_LEFT) => {
            if has_hole {
                top_left.x = top_left.x.min(hole.x - half_x - min_width);
                top_left.y = top_left.y.min(hole.y - half_y - min_height);
            } else {
                top_left.x = top_left.x.min(bot_right.x - min_width);
                top_left.y = top_left.y.min(bot_right.y - min_height);
            }
            top_right.y = top_left.y;
            bot_left.x = top_left.x;
        }
        Edited::Point(RECT_TOP_RIGHT) => {
            if has_hole {
                top_right.x = top_right.x.max(hole.x + half_x + min_width);
                top_right.y = top_right.y.min(hole.y - half_y - min_height);
            } else {
                top_right.x = top_right.x.max(bot_left.x + min_width);
                top_right.y = top_right.y.min(bot_left.y - min_height);
            }
            top_left.y = top_right.y;
            bot_right.x = top_right.x;
        }
        Edited::Point(RECT_BOT_LEFT) => {
            if has_hole {
                bot_left.x = bot_left.x.min(hole.x - half_x - min_width);
                bot_left.y = bot_left.y.max(hole.y + half_y + min_height);
            } else {
                bot_left.x = bot_left.x.min(top_right.x - min_width);
                bot_left.y = bot_left.y.max(top_right.y + min_height);
            }
            bot_right.y = bot_left.y;
            top_left.x = bot_left.x;
        }
        Edited::Point(RECT_BOT_RIGHT) => {
            if has_hole {
                bot_right.x = bot_right.x.max(hole.x + half_x + min_width);
                bot_right.y = bot_right.y.max(hole.y + half_y + min_height);
            } else {
                bot_right.x = bot_right.x.max(top_left.x + min_width);
                bot_right.y = bot_right.y.max(top_left.y + min_height);
            }
            bot_left.y = bot_right.y;
            top_right.x = bot_right.x;
        }
        Edited::Line(RECT_TOP) => top_left.y = top_left.y.min(bot_right.y - min_height),
        Edited::Line(RECT_LEFT) => top_left.x = top_left.x.min(bot_right.x - min_width),
        Edited::Line(RECT_BOT) => bot_right.y = bot_right.y.max(top_left.y + min_height),
        Edited::Line(RECT_RIGHT) => bot_right.x = bot_right.x.max(top_left.x + min_width),
        _ => {}
    }
}

fn update_arc(arc: &mut EdaShape, edited: Edited, [start, mid, end, center]: [V2; 4], cursor: V2, mode: ArcEditMode, mil: i32) {
    match edited {
        Edited::Point(ARC_CENTER) => match mode {
            ArcEditMode::KeepEndpointsOrStartDirection => edit_arc_center_keep_endpoints(arc, center, start, end),
            ArcEditMode::KeepCenterAdjustAngleRadius | ArcEditMode::KeepCenterEndsAdjustAngle => {
                let move_vector = center - arc.arc_center;
                let (start, mid, end) = (arc.start + move_vector, arc.arc_mid() + move_vector, arc.end + move_vector);
                arc.set_arc_geometry(start, mid, end);
            }
        },
        Edited::Point(ARC_MID) => match mode {
            ArcEditMode::KeepEndpointsOrStartDirection => edit_arc_mid_keep_endpoints(arc, start, end, cursor),
            ArcEditMode::KeepCenterEndsAdjustAngle | ArcEditMode::KeepCenterAdjustAngleRadius => {
                edit_arc_mid_keep_center(arc, center, start, end, cursor, mil)
            }
        },
        Edited::Point(ARC_START) | Edited::Point(ARC_END) => match mode {
            ArcEditMode::KeepCenterAdjustAngleRadius => edit_arc_endpoint_keep_center(arc, center, start, end, mil),
            ArcEditMode::KeepCenterEndsAdjustAngle => edit_arc_endpoint_keep_center_and_radius(arc, center, start, end),
            ArcEditMode::KeepEndpointsOrStartDirection => edit_arc_endpoint_keep_tangent(arc, center, start, mid, end),
        },
        _ => {}
    }
}

fn d(v: V2) -> V2D {
    V2D::new(f64::from(v.x), f64::from(v.y))
}

fn edit_arc_endpoint_keep_tangent(arc: &mut EdaShape, center: V2, start: V2, mid: V2, end: V2) {
    let (p1, p2, p3, moving_start) = if start != arc.start {
        (end, start, mid, true)
    } else if end != arc.end {
        (start, end, mid, false)
    } else {
        return;
    };
    let mut v1 = d(p1 - center);
    let mut v2 = d(p2 - center);
    let v3 = d(p3 - center);
    if v1.euclidean_norm() == 0.0 || v2.euclidean_norm() == 0.0 {
        return;
    }
    let u1 = v1 / v1.euclidean_norm();
    let mut u2 = v3 - u1 * (u1.x * v3.x + u1.y * v3.y);
    u2 = u2 / u2.euclidean_norm();
    let det = u1.x * u2.y - u2.x * u1.y;
    if det == 0.0 {
        return;
    }
    v1 = V2D::new(v1.x * u2.y - v1.y * u2.x, -v1.x * u1.y + v1.y * u1.x) / det;
    v2 = V2D::new(v2.x * u2.y - v2.y * u2.x, -v2.x * u1.y + v2.y * u1.x) / det;
    let r = v1.euclidean_norm();
    if v2.x == r {
        return;
    }
    let mut arc_valid = true;
    let transform_circle = v2.x > r;
    if transform_circle {
        v2.x = 2.0 * r - v2.x;
    }
    let delta = (r * r - v2.x * v2.x - v2.y * v2.y) / (2.0 * v2.x - 2.0 * r);
    if (v2.y / (r - v2.x)).abs() > DRAW_ARC_CENTER_MAX_ANGLE {
        arc_valid = false;
    }
    if !delta.is_finite() {
        arc_valid = false;
    }
    let v4 = if transform_circle { V2D::new(2.0 * r + delta, 0.0) } else { V2D::new(-delta, 0.0) };
    let v4 = V2D::new(v4.x * u1.x + v4.y * u2.x, v4.x * u1.y + v4.y * u2.y);
    let new_center = (v4 + d(center)).to_v2();
    if arc_valid {
        arc.arc_center = new_center;
        if moving_start {
            arc.start = start;
        } else {
            arc.end = end;
        }
    }
}

fn edit_arc_center_keep_endpoints(arc: &mut EdaShape, center: V2, start: V2, end: V2) {
    const SNAP_EPSILON_SQ: i64 = 4;
    let m = start / 2.0 + end / 2.0;
    let perp = (end - start).perpendicular().resize(i32::MAX / 2);
    let legal = Seg::new(m - perp, m + perp);
    let tests = [Seg::new(center, center + V2::new(1, 0)), Seg::new(center, center + V2::new(0, 1))];
    let mut candidates = vec![legal.a, legal.b];
    for test in &tests {
        if let Some(vec) = legal.intersect_lines(test) {
            if legal.squared_distance(vec) <= SNAP_EPSILON_SQ {
                candidates.push(vec);
            }
        }
    }
    let mut nearest = None;
    let mut min_d_sq = ECOORD_MAX;
    for pt in candidates {
        let d_sq = (pt - center).squared_euclidean_norm();
        if d_sq < min_d_sq - SNAP_EPSILON_SQ {
            min_d_sq = d_sq;
            nearest = Some(pt);
        }
    }
    if let Some(nearest) = nearest {
        arc.arc_center = nearest;
    }
}

fn edit_arc_endpoint_keep_center(arc: &mut EdaShape, center: V2, start: V2, end: V2, min_radius: i32) {
    let (prev_p1, mut p1, mut p2, moving_start) = if start != arc.start { (arc.start, start, end, true) } else { (arc.end, end, start, false) };
    p1 = p1 - center;
    p2 = p2 - center;
    if p1 == V2::ZERO {
        p1 = prev_p1 - center;
    }
    if p2 == V2::ZERO {
        p2 = V2::new(1, 0);
    }
    let radius = f64::from(p1.euclidean_norm()).max(f64::from(min_radius));
    p1 = center + p1.resize(ki_round(radius));
    p2 = center + p2.resize(ki_round(radius));
    arc.arc_center = center;
    if moving_start {
        arc.start = p1;
        arc.end = p2;
    } else {
        arc.start = p2;
        arc.end = p1;
    }
}

fn edit_arc_endpoint_keep_center_and_radius(arc: &mut EdaShape, center: V2, start: V2, end: V2) {
    let (p1, moving_start) = if start != arc.start { (start, true) } else { (end, false) };
    let p1 = center + (p1 - center).resize(arc.radius());
    if moving_start {
        arc.start = p1;
    } else {
        arc.end = p1;
    }
}

fn edit_arc_mid_keep_center(arc: &mut EdaShape, center: V2, start: V2, end: V2, cursor: V2, min_radius: i32) {
    let radius = ki_round(f64::from((cursor - center).euclidean_norm()).max(f64::from(min_radius)));
    arc.start = (start - center).resize(radius) + center;
    arc.end = (end - center).resize(radius) + center;
}

fn edit_arc_mid_keep_endpoints(arc: &mut EdaShape, start: V2, end: V2, cursor: V2) {
    let m = (start + end) / 2.0;
    let just_off = (start - end).euclidean_norm() / 100;
    let v = arc.arc_mid() - m;
    let legal = Seg::new(m + v.resize(just_off), m + v.resize(i32::MAX / 2));
    let mid = legal.nearest_point(cursor);
    arc.set_arc_geometry(start, mid, end);
}
