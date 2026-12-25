// Port of KiCad 10.0.8 eeschema/tools/sch_point_editor.cpp: the points and the update of a schematic shape, text box and sheet (RECTANGLE_POINT_EDIT_BEHAVIOR, TEXTBOX_POINT_EDIT_BEHAVIOR, SHEET_POINT_EDIT_BEHAVIOR with SCH_SHEET::GetMinWidth, GetMinHeight and Resize; the arc, circle, polygon and Bezier behaviours of common/tool/point_editor_behavior.cpp run with the schematic unit scale).

use crate::geom::V2;
use crate::geom::util::ki_round;
use crate::geom::seg::Seg;
use crate::pcb::point_editor::{ArcEditMode, EditPoints, Edited, build_for_poly_outline, make_shape_points, pin_edited_corner, update_shape};
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{ArcMidData, EdaShape, ShapeType};

use super::bounding_box::{DrawingSettings, bitmap_size, sheet_pin_bbox};
use super::items::{Bitmap, Line};
use super::sheet::{Sheet, SheetSide};
use super::shape::{ArcMidCache, Shape, ShapeKind};
use super::transform::sheet_autoplace_fields;
use super::text::TextBox;

pub const MIL: i32 = 254;
const MAX_ERROR: i32 = 200;

const RECT_TOP_LEFT: usize = 0;
const RECT_TOP_RIGHT: usize = 1;
const RECT_BOT_LEFT: usize = 2;
const RECT_BOT_RIGHT: usize = 3;
const RECT_CENTER: usize = 4;
const RECT_RADIUS: usize = 5;
const RECT_TOP: usize = 0;
const RECT_RIGHT: usize = 1;
const RECT_BOT: usize = 2;
const RECT_LEFT: usize = 3;

pub fn edit_points(shape: &Shape) -> EditPoints {
    match shape.kind {
        ShapeKind::Rectangle => rectangle_points(&normalized(shape)),
        ShapeKind::Poly => polygon_points(&shape.points),
        _ => make_shape_points(&to_eda(shape), MAX_ERROR),
    }
}

pub fn polygon_points(points: &[V2]) -> EditPoints {
    build_for_poly_outline(std::iter::once(&chain(points)))
}

pub fn move_point(shape: &mut Shape, edited: Edited, to: V2, mode: ArcEditMode) -> bool {
    let mut points = edit_points(shape);
    if !points.has(edited) {
        return false;
    }
    points.set_position(edited, to);
    match shape.kind {
        ShapeKind::Rectangle => {
            *shape = normalized(shape);
            update_rectangle(shape, edited, &mut points);
        }
        ShapeKind::Poly => shape.points.clone_from(&points.points),
        _ => {
            let mut eda = to_eda(shape);
            update_shape(&mut eda, edited, &mut points, to, mode, MAX_ERROR, MIL);
            from_eda(shape, &eda);
        }
    }
    true
}

pub fn rectangle_edge_drag(before: &Shape, after: &Shape, edited: Edited) -> Option<(Seg, V2)> {
    let Edited::Line(side) = edited else { return None };
    let (old_top_left, old_bot_right) = normalized_corners(before.start, before.end);
    let (new_top_left, new_bot_right) = normalized_corners(after.start, after.end);
    let (edge, move_vector) = match side {
        RECT_TOP => (Seg::new(old_top_left, V2::new(old_bot_right.x, old_top_left.y)), V2::new(0, new_top_left.y - old_top_left.y)),
        RECT_LEFT => (Seg::new(old_top_left, V2::new(old_top_left.x, old_bot_right.y)), V2::new(new_top_left.x - old_top_left.x, 0)),
        RECT_BOT => (Seg::new(V2::new(old_top_left.x, old_bot_right.y), old_bot_right), V2::new(0, new_bot_right.y - old_bot_right.y)),
        RECT_RIGHT => (Seg::new(V2::new(old_bot_right.x, old_top_left.y), old_bot_right), V2::new(new_bot_right.x - old_bot_right.x, 0)),
        _ => return None,
    };
    (move_vector != V2::ZERO).then_some((edge, move_vector))
}

fn chain(points: &[V2]) -> LineChain {
    LineChain { points: points.to_vec(), shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), arcs: Vec::new(), closed: true }
}

fn normalized_corners(start: V2, end: V2) -> (V2, V2) {
    (V2::new(start.x.min(end.x), start.y.min(end.y)), V2::new(start.x.max(end.x), start.y.max(end.y)))
}

fn normalized(shape: &Shape) -> Shape {
    let mut out = shape.clone();
    (out.start, out.end) = normalized_corners(shape.start, shape.end);
    out
}

fn rectangle_points(rect: &Shape) -> EditPoints {
    rectangle_corners(rect.start, rect.end, rect.corner_radius)
}

fn rectangle_corners(top_left: V2, bot_right: V2, corner_radius: i32) -> EditPoints {
    let mut points = EditPoints::default();
    points.add_point(top_left);
    points.add_point(V2::new(bot_right.x, top_left.y));
    points.add_point(V2::new(top_left.x, bot_right.y));
    points.add_point(bot_right);
    points.add_point(V2::new(top_left.x.wrapping_add(bot_right.x) / 2, top_left.y.wrapping_add(bot_right.y) / 2));
    points.add_point(V2::new(bot_right.x - corner_radius, top_left.y));
    points.add_line(RECT_TOP_LEFT, RECT_TOP_RIGHT);
    points.add_line(RECT_TOP_RIGHT, RECT_BOT_RIGHT);
    points.add_line(RECT_BOT_RIGHT, RECT_BOT_LEFT);
    points.add_line(RECT_BOT_LEFT, RECT_TOP_LEFT);
    points
}

fn update_rectangle(rect: &mut Shape, edited: Edited, points: &mut EditPoints) {
    match edited {
        Edited::Point(RECT_CENTER) => {
            let old_center = V2::new(rect.start.x + (rect.end.x - rect.start.x) / 2, rect.start.y + (rect.end.y - rect.start.y) / 2);
            let move_vector = points.points[RECT_CENTER] - old_center;
            rect.start = rect.start + move_vector;
            rect.end = rect.end + move_vector;
        }
        Edited::Point(RECT_RADIUS) => {
            let (top_left, bot_right) = (points.points[RECT_TOP_LEFT], points.points[RECT_BOT_RIGHT]);
            let width = (bot_right.x - top_left.x).abs();
            let height = (bot_right.y - top_left.y).abs();
            let max_radius = width.min(height) / 2;
            let x = points.points[RECT_RADIUS].x.clamp(bot_right.x - max_radius, bot_right.x);
            points.points[RECT_RADIUS] = V2::new(x, top_left.y);
            rect.set_corner_radius(bot_right.x - x);
        }
        _ => update_edges(&mut rect.start, &mut rect.end, edited, points, V2::ZERO),
    }
}

fn pinned_corners(edited: Edited, points: &EditPoints, min_width: i32, min_height: i32) -> [V2; 4] {
    let mut top_left = points.points[RECT_TOP_LEFT];
    let mut top_right = points.points[RECT_TOP_RIGHT];
    let mut bot_left = points.points[RECT_BOT_LEFT];
    let mut bot_right = points.points[RECT_BOT_RIGHT];
    let pinned = match edited {
        Edited::Point(RECT_BOT_LEFT) => Edited::Point(3),
        Edited::Point(RECT_BOT_RIGHT) => Edited::Point(2),
        other => other,
    };
    pin_edited_corner(pinned, &mut top_left, &mut top_right, &mut bot_left, &mut bot_right, min_width, min_height);
    [top_left, top_right, bot_left, bot_right]
}

fn update_edges(start: &mut V2, end: &mut V2, edited: Edited, points: &EditPoints, min_size: V2) {
    let [top_left, _, _, bot_right] = pinned_corners(edited, points, MIL.max(min_size.x), MIL.max(min_size.y));
    match edited {
        Edited::Point(RECT_TOP_LEFT | RECT_TOP_RIGHT | RECT_BOT_RIGHT | RECT_BOT_LEFT) => {
            *start = top_left;
            *end = bot_right;
        }
        Edited::Line(RECT_TOP) => start.y = top_left.y,
        Edited::Line(RECT_LEFT) => start.x = top_left.x,
        Edited::Line(RECT_BOT) => end.y = bot_right.y,
        Edited::Line(RECT_RIGHT) => end.x = bot_right.x,
        _ => {}
    }
}

const MIN_SHEET_WIDTH: i32 = 500 * MIL;
const MIN_SHEET_HEIGHT: i32 = 150 * MIL;
const SHEET_GRID: i32 = 50 * MIL;

fn bump_to_next_grid(value: i32, direction: i32) -> i32 {
    let base = value / SHEET_GRID;
    let excess = (value % SHEET_GRID).abs();
    if direction > 0 {
        (base + 1) * SHEET_GRID
    } else if excess > 0 {
        base * SHEET_GRID
    } else {
        (base - 1) * SHEET_GRID
    }
}

fn pin_span(sheet: &Sheet, along_top_and_bottom: bool, settings: &DrawingSettings) -> (i32, i32) {
    let (mut low, mut high) = if along_top_and_bottom { (sheet.position.x + sheet.size.x, sheet.position.x) } else { (sheet.position.y + sheet.size.y, sheet.position.y) };
    for pin in &sheet.pins {
        let on_top_or_bottom = matches!(pin.side, SheetSide::Top | SheetSide::Bottom);
        if on_top_or_bottom == along_top_and_bottom {
            let bbox = sheet_pin_bbox(pin, settings);
            let (first, last) = if along_top_and_bottom { (bbox.left(), bbox.right()) } else { (bbox.top(), bbox.bottom()) };
            low = low.min(first);
            high = high.max(last);
        }
    }
    (bump_to_next_grid(low, -1), bump_to_next_grid(high, 1))
}

pub fn sheet_min_width(sheet: &Sheet, from_left: bool, settings: &DrawingSettings) -> i32 {
    let (pins_left, pins_right) = pin_span(sheet, true, settings);
    let pin_min_width = if pins_left >= pins_right {
        0
    } else if from_left {
        pins_right - sheet.position.x
    } else {
        sheet.position.x + sheet.size.x - pins_left
    };
    pin_min_width.max(MIN_SHEET_WIDTH)
}

pub fn sheet_min_height(sheet: &Sheet, from_top: bool, settings: &DrawingSettings) -> i32 {
    let (pins_top, pins_bottom) = pin_span(sheet, false, settings);
    let pin_min_height = if pins_top >= pins_bottom {
        0
    } else if from_top {
        pins_bottom - sheet.position.y
    } else {
        sheet.position.y + sheet.size.y - pins_top
    };
    pin_min_height.max(MIN_SHEET_HEIGHT)
}

pub fn sheet_points(sheet: &Sheet) -> EditPoints {
    let (top_left, bot_right) = (sheet.position, sheet.position + sheet.size);
    let mut points = EditPoints::default();
    points.add_point(top_left);
    points.add_point(V2::new(bot_right.x, top_left.y));
    points.add_point(V2::new(top_left.x, bot_right.y));
    points.add_point(bot_right);
    points.add_line(RECT_TOP_LEFT, RECT_TOP_RIGHT);
    points.add_line(RECT_TOP_RIGHT, RECT_BOT_RIGHT);
    points.add_line(RECT_BOT_RIGHT, RECT_BOT_LEFT);
    points.add_line(RECT_BOT_LEFT, RECT_TOP_LEFT);
    points
}

pub fn move_sheet_point(sheet: &mut Sheet, edited: Edited, to: V2, settings: &DrawingSettings) -> bool {
    let mut points = sheet_points(sheet);
    if !points.has(edited) {
        return false;
    }
    points.set_position(edited, to);
    let edited_top_right = edited == Edited::Point(RECT_TOP_RIGHT) || edited == Edited::Line(RECT_RIGHT);
    let edited_bot_left = edited == Edited::Point(RECT_BOT_LEFT) || edited == Edited::Line(RECT_BOT);
    let edited_bot_right = edited == Edited::Point(RECT_BOT_RIGHT);
    let min_width = sheet_min_width(sheet, edited_top_right || edited_bot_right, settings);
    let min_height = sheet_min_height(sheet, edited_bot_left || edited_bot_right, settings);
    let [top_left, _, _, bot_right] = pinned_corners(edited, &points, min_width, min_height);
    let (mut new_position, mut new_size) = (sheet.position, sheet.size);
    match edited {
        Edited::Point(RECT_TOP_LEFT | RECT_TOP_RIGHT | RECT_BOT_RIGHT | RECT_BOT_LEFT) => {
            new_position = top_left;
            new_size = V2::new(bot_right.x - top_left.x, bot_right.y - top_left.y);
        }
        Edited::Line(RECT_TOP) => {
            new_position = V2::new(sheet.position.x, top_left.y);
            new_size = V2::new(sheet.size.x, bot_right.y - top_left.y);
        }
        Edited::Line(RECT_LEFT) => {
            new_position = V2::new(top_left.x, sheet.position.y);
            new_size = V2::new(bot_right.x - top_left.x, sheet.size.y);
        }
        Edited::Line(RECT_BOT) => new_size = V2::new(sheet.size.x, bot_right.y - top_left.y),
        Edited::Line(RECT_RIGHT) => new_size = V2::new(bot_right.x - top_left.x, sheet.size.y),
        _ => {}
    }
    if sheet.position != new_position {
        let delta = new_position - sheet.position;
        sheet.position = new_position;
        for field in &mut sheet.fields {
            field.text.pos = field.text.pos + delta;
        }
    }
    if sheet.size != new_size {
        sheet.size = new_size;
        if sheet.fields_autoplaced {
            sheet_autoplace_fields(sheet, settings);
        }
        let mut pins = std::mem::take(&mut sheet.pins);
        for pin in &mut pins {
            let at = pin.text.pos;
            sheet.constrain_on_edge_keeping_side(pin, at);
        }
        sheet.pins = pins;
    }
    true
}

pub fn text_box_points(text_box: &TextBox) -> EditPoints {
    let (start, end) = normalized_corners(text_box.start, text_box.end);
    rectangle_corners(start, end, 0)
}

pub fn move_text_box_point(text_box: &mut TextBox, edited: Edited, to: V2, min_size: V2) -> bool {
    let mut points = text_box_points(text_box);
    if !points.has(edited) {
        return false;
    }
    points.set_position(edited, to);
    (text_box.start, text_box.end) = normalized_corners(text_box.start, text_box.end);
    update_edges(&mut text_box.start, &mut text_box.end, edited, &points, min_size);
    true
}

pub fn line_points(line: &Line) -> EditPoints {
    let mut points = EditPoints::default();
    points.add_point(line.start);
    points.add_point(line.end);
    points
}

pub fn move_line_point(line: &mut Line, edited: Edited, to: V2) -> bool {
    match edited {
        Edited::Point(0) => line.start = to,
        Edited::Point(1) => line.end = to,
        Edited::Point(_) | Edited::Line(_) => return false,
    }
    true
}

const BITMAP_TOP_LEFT: usize = 0;
const BITMAP_TOP_RIGHT: usize = 1;
const BITMAP_BOT_LEFT: usize = 2;
const BITMAP_BOT_RIGHT: usize = 3;
const BITMAP_ORIGIN: usize = 4;
const BITMAP_MINIMUM_SIZE: i32 = 12700;

fn bitmap_size_i32(bitmap: &Bitmap) -> V2 {
    let size = bitmap_size(bitmap);
    V2::new(size.x as i32, size.y as i32)
}

pub fn bitmap_points(bitmap: &Bitmap) -> EditPoints {
    let size = bitmap_size_i32(bitmap);
    let top_left = V2::new(bitmap.position.x - size.x / 2, bitmap.position.y - size.y / 2);
    let bot_right = V2::new(bitmap.position.x + size.x / 2, bitmap.position.y + size.y / 2);
    let mut points = EditPoints::default();
    points.add_point(top_left);
    points.add_point(V2::new(bot_right.x, top_left.y));
    points.add_point(V2::new(top_left.x, bot_right.y));
    points.add_point(bot_right);
    points.add_point(V2::new(bitmap.position.x + bitmap.transform_origin_offset.x, bitmap.position.y + bitmap.transform_origin_offset.y));
    points
}

fn sign(value: i32) -> i32 {
    i32::from(value > 0) - i32::from(value < 0)
}

fn scale_bitmap_by(bitmap: &mut Bitmap, ratio: f64) {
    if ratio <= 0.0 {
        return;
    }
    let size = bitmap_size_i32(bitmap);
    let current_origin = (f64::from(bitmap.position.x) + f64::from(bitmap.transform_origin_offset.x), f64::from(bitmap.position.y) + f64::from(bitmap.transform_origin_offset.y));
    let new_offset = (f64::from(bitmap.transform_origin_offset.x) * ratio, f64::from(bitmap.transform_origin_offset.y) * ratio);
    let new_center = (current_origin.0 - new_offset.0, current_origin.1 - new_offset.1);
    let new_size = (f64::from(size.x) * ratio, f64::from(size.y) * ratio);
    let limit = f64::from(i32::MAX);
    if !(new_size.0 > f64::from(i32::MIN) && new_size.0 < limit && new_size.1 > f64::from(i32::MIN) && new_size.1 < limit) {
        return;
    }
    let (left, top) = (new_center.0 - new_size.0 / 2.0, new_center.1 - new_size.1 / 2.0);
    let (right, bottom) = (left + new_size.0, top + new_size.1);
    if !(left >= -limit && top >= -limit && right <= limit && bottom <= limit) {
        return;
    }
    bitmap.scale *= ratio;
    bitmap.transform_origin_offset = V2::new(ki_round(new_offset.0), ki_round(new_offset.1));
    bitmap.position = V2::new(ki_round(new_center.0), ki_round(new_center.1));
}

pub fn move_bitmap_point(bitmap: &mut Bitmap, edited: Edited, to: V2) -> bool {
    let points = bitmap_points(bitmap);
    let Edited::Point(index) = edited else { return false };
    if index > BITMAP_ORIGIN {
        return false;
    }
    let top_left = points.points[BITMAP_TOP_LEFT];
    let bot_right = points.points[BITMAP_BOT_RIGHT];
    if index == BITMAP_ORIGIN {
        bitmap.transform_origin_offset = V2::new(to.x - (top_left.x + bot_right.x) / 2, to.y - (top_left.y + bot_right.y) / 2);
        return true;
    }
    let old_origin = points.points[BITMAP_ORIGIN];
    let old_size = bitmap_size_i32(bitmap);
    let half = V2::new(old_size.x / 2, old_size.y / 2);
    let mut old_corner = bitmap.position;
    match index {
        BITMAP_TOP_LEFT => (old_corner.x -= half.x, old_corner.y -= half.y),
        BITMAP_TOP_RIGHT => (old_corner.x += half.x, old_corner.y -= half.y),
        BITMAP_BOT_LEFT => (old_corner.x -= half.x, old_corner.y += half.y),
        _ => (old_corner.x += half.x, old_corner.y += half.y),
    };
    let mut new_corner = V2::new(to.x - old_origin.x, to.y - old_origin.y);
    let old_corner = V2::new(old_corner.x - old_origin.x, old_corner.y - old_origin.y);
    if sign(new_corner.x) != sign(old_corner.x) || sign(new_corner.y) != sign(old_corner.y) {
        new_corner = V2::ZERO;
    }
    let new_length = f64::from(new_corner.euclidean_norm());
    let old_length = f64::from(old_corner.euclidean_norm());
    let mut ratio = if old_length > 0.0 { new_length / old_length } else { 1.0 };
    let new_size = (f64::from(old_size.x) * ratio, f64::from(old_size.y) * ratio);
    let new_width = new_size.0.trunc().max(f64::from(BITMAP_MINIMUM_SIZE));
    let new_height = new_size.1.trunc().max(f64::from(BITMAP_MINIMUM_SIZE));
    ratio = (new_width / f64::from(old_size.x)).min(new_height / f64::from(old_size.y));
    let scale = bitmap.scale * ratio;
    if scale > 0.0 {
        scale_bitmap_by(bitmap, scale / bitmap.scale);
    }
    true
}

fn to_eda(shape: &Shape) -> EdaShape {
    let kind = match shape.kind {
        ShapeKind::Rectangle => ShapeType::Rectangle,
        ShapeKind::Arc => ShapeType::Arc,
        ShapeKind::Circle => ShapeType::Circle,
        ShapeKind::Poly => ShapeType::Poly,
        ShapeKind::Bezier => ShapeType::Bezier,
    };
    let mut eda = EdaShape::new(kind);
    eda.start = shape.start;
    eda.end = shape.end;
    eda.arc_center = shape.arc_center;
    eda.bezier_c1 = shape.bezier_c1;
    eda.bezier_c2 = shape.bezier_c2;
    eda.corner_radius = shape.corner_radius;
    if let Some(cache) = shape.arc_mid {
        eda.arc_mid_data = ArcMidData { start: cache.start, end: cache.end, center: cache.center, mid: cache.mid };
    }
    eda
}

fn from_eda(shape: &mut Shape, eda: &EdaShape) {
    shape.start = eda.start;
    shape.end = eda.end;
    shape.arc_center = eda.arc_center;
    shape.bezier_c1 = eda.bezier_c1;
    shape.bezier_c2 = eda.bezier_c2;
    let data = eda.arc_mid_data;
    shape.arc_mid = (data != ArcMidData::default()).then_some(ArcMidCache { start: data.start, end: data.end, center: data.center, mid: data.mid });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kiid::Kiid;

    fn v(x: i32, y: i32) -> V2 {
        V2::new(x, y)
    }

    fn rect(start: V2, end: V2) -> Shape {
        let mut shape = Shape::new(ShapeKind::Rectangle, Kiid::random());
        shape.start = start;
        shape.end = end;
        shape
    }

    #[test]
    fn point_editor_rectangle_cases() {
        let cases: [(&str, fn()); 2] = [
            ("a_rectangle_follows_its_corners_pins_them_at_a_mil_and_a_side_moves_one_edge", || {
                let mut shape = rect(v(0, 0), v(1000, 500));
                let before = edit_points(&shape);
                assert_eq!(before.points[..4], [v(0, 0), v(1000, 0), v(0, 500), v(1000, 500)]);
                assert_eq!(before.points[4], v(500, 250));

                assert!(move_point(&mut shape, Edited::Point(RECT_BOT_RIGHT), v(1200, 800), ArcEditMode::KeepCenterAdjustAngleRadius));
                assert_eq!((shape.start, shape.end), (v(0, 0), v(1200, 800)));

                assert!(move_point(&mut shape, Edited::Point(RECT_TOP_LEFT), v(5000, 5000), ArcEditMode::KeepCenterAdjustAngleRadius));
                assert_eq!((shape.start, shape.end), (v(1200 - MIL, 800 - MIL), v(1200, 800)), "the corner stops one mil from the opposite corner");

                let mut shape = rect(v(0, 0), v(1000, 500));
                assert!(move_point(&mut shape, Edited::Line(RECT_RIGHT), v(1400, 123), ArcEditMode::KeepCenterAdjustAngleRadius));
                assert_eq!((shape.start, shape.end), (v(0, 0), v(1400, 500)), "the right side moves the right edge only");
                assert!(move_point(&mut shape, Edited::Point(RECT_CENTER), v(800, 400), ArcEditMode::KeepCenterAdjustAngleRadius));
                assert_eq!((shape.start, shape.end), (v(100, 150), v(1500, 650)), "the centre moves the whole rectangle");
                assert!(move_point(&mut shape, Edited::Point(RECT_RADIUS), v(1500 - 90, 150), ArcEditMode::KeepCenterAdjustAngleRadius));
                assert_eq!(shape.corner_radius, 90);
                assert!(!move_point(&mut shape, Edited::Point(9), v(0, 0), ArcEditMode::KeepCenterAdjustAngleRadius));
            }),
            ("a_reversed_rectangle_is_normalized_before_its_points_are_listed", || {
                let shape = rect(v(1000, 500), v(0, 0));
                assert_eq!(edit_points(&shape).points[RECT_TOP_LEFT], v(0, 0));
                let mut shape = shape;
                assert!(move_point(&mut shape, Edited::Point(RECT_BOT_RIGHT), v(1100, 600), ArcEditMode::KeepCenterAdjustAngleRadius));
                assert_eq!((shape.start, shape.end), (v(0, 0), v(1100, 600)));
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn a_circle_an_arc_a_bezier_curve_and_a_polyline_move_the_point_that_is_dragged() {
        let mut circle = Shape::new(ShapeKind::Circle, Kiid::random());
        circle.start = v(0, 0);
        circle.end = v(500, 0);
        assert!(move_point(&mut circle, Edited::Point(1), v(0, 700), ArcEditMode::KeepCenterAdjustAngleRadius));
        assert_eq!((circle.start, circle.end), (v(0, 0), v(0, 700)));

        let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
        arc.set_arc_geometry(v(1000, 0), v(0, 1000), v(-1000, 0));
        assert_eq!(arc.arc_center, v(0, 0));
        let points = edit_points(&arc).points;
        assert_eq!(points, [v(1000, 0), v(0, 1000), v(-1000, 0), v(0, 0)], "start, midpoint, end and centre");
        assert!(move_point(&mut arc, Edited::Point(1), v(0, 2000), ArcEditMode::KeepCenterAdjustAngleRadius));
        assert_eq!(arc.arc_center, v(0, 0));
        assert_eq!((arc.start, arc.end), (v(2000, 0), v(-2000, 0)), "the mode that keeps the centre grows the radius to the cursor");
        assert!(move_point(&mut arc, Edited::Point(3), v(10, 20), ArcEditMode::KeepCenterAdjustAngleRadius));
        assert_eq!((arc.start, arc.end), (v(2010, 20), v(-1990, 20)));

        let mut bezier = Shape::new(ShapeKind::Bezier, Kiid::random());
        (bezier.start, bezier.bezier_c1, bezier.bezier_c2, bezier.end) = (v(0, 0), v(100, 300), v(400, 300), v(500, 0));
        assert!(move_point(&mut bezier, Edited::Point(2), v(450, 350), ArcEditMode::KeepCenterAdjustAngleRadius));
        assert_eq!(bezier.bezier_c2, v(450, 350));

        let mut poly = Shape::new(ShapeKind::Poly, Kiid::random());
        poly.points = vec![v(0, 0), v(1000, 0), v(1000, 1000), v(0, 1000)];
        assert_eq!(edit_points(&poly).lines.len(), 4, "a side joins the last corner to the first");
        assert!(move_point(&mut poly, Edited::Point(2), v(1200, 1100), ArcEditMode::KeepCenterAdjustAngleRadius));
        assert_eq!(poly.points[2], v(1200, 1100));
        assert!(move_point(&mut poly, Edited::Line(0), v(500, 100), ArcEditMode::KeepCenterAdjustAngleRadius));
        assert_eq!(poly.points[..2], [v(0, 100), v(1000, 100)], "a side moves both its corners");
    }

    #[test]
    fn a_text_box_keeps_the_height_of_its_text_and_has_no_centre_or_radius_effect() {
        use super::super::text::TextBoxLayer;
        let mut text_box = TextBox::new(TextBoxLayer::Notes, Kiid::random());
        text_box.start = v(1000, 500);
        text_box.end = v(0, 0);
        let min = v(0, 800);
        assert_eq!(text_box_points(&text_box).points[RECT_TOP_LEFT], v(0, 0), "the corners are normalized");
        assert!(move_text_box_point(&mut text_box, Edited::Point(RECT_BOT_RIGHT), v(1200, 300), min));
        assert_eq!((text_box.start, text_box.end), (v(0, 0), v(1200, 800)), "the box stays as high as its text");
        assert!(move_text_box_point(&mut text_box, Edited::Point(RECT_CENTER), v(300, 300), min));
        assert!(move_text_box_point(&mut text_box, Edited::Point(RECT_RADIUS), v(300, 300), min));
        assert_eq!((text_box.start, text_box.end), (v(0, 0), v(1200, 800)), "the centre and the radius move nothing");
        assert!(move_text_box_point(&mut text_box, Edited::Line(RECT_LEFT), v(300, 100), min));
        assert_eq!(text_box.start, v(300, 0));
    }
}
