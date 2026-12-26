// Port of KiCad 10.0.8 the Rotate, Rotate90, MirrorHorizontally, MirrorVertically and MirrorSpinStyle methods of
// eeschema/sch_symbol.cpp, sch_field.cpp, sch_text.cpp, sch_textbox.cpp, sch_label.cpp, sch_sheet.cpp, sch_sheet_pin.cpp,
// sch_line.cpp, sch_junction.cpp, sch_no_connect.cpp, sch_bus_entry.cpp, sch_shape.cpp and sch_table.cpp, with
// common/eda_shape.cpp (rotate, flip), SCH_TABLE::Normalize, and the AutoplaceFields of sch_label.cpp and sch_sheet.cpp.

use crate::geom::V2;
use crate::geom::eda_angle::{ANGLE_90, ANGLE_270, EdaAngle};
use crate::geom::shape::FlipDirection;
use crate::geom::trigo::rotate_point_around;
use crate::geom::util::ki_round;

use super::bounding_box::{DrawingSettings, field_drawn_pos, field_text_pos, label_body_bbox, label_pen_width, sheet_pen_width, text_offset};
use super::common::{EdaText, HAlign, VAlign};
use super::field::{Field, FieldId};
use super::items::{BusEntry, Line, Table};
use super::label::{Label, LabelKind, LabelShape, SpinStyle, set_spin_style, spin_style};
use super::shape::{Shape, ShapeKind};
use super::sheet::{Sheet, SheetPin, SheetSide};
use super::symbol::{SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ROTATE_CLOCKWISE, SYM_ROTATE_COUNTERCLOCKWISE, Symbol};
use super::text::TextBox;

fn rotation(ccw: bool) -> EdaAngle {
    if ccw { ANGLE_90 } else { ANGLE_270 }
}

fn rotated(point: V2, centre: V2, ccw: bool) -> V2 {
    let mut point = point;
    rotate_point_around(&mut point, centre, rotation(ccw));
    point
}

fn mirror_val(value: i32, reference: i32) -> i32 {
    -value + 2 * reference
}

fn mirror_point(point: &mut V2, centre: i32, direction: FlipDirection) {
    match direction {
        FlipDirection::LeftRight => point.x = mirror_val(point.x, centre),
        FlipDirection::TopBottom => point.y = mirror_val(point.y, centre),
    }
}

fn is_horizontal(degrees: f64) -> bool {
    degrees == 0.0 || degrees == 180.0
}

fn is_vertical(degrees: f64) -> bool {
    degrees == 90.0 || degrees == 270.0
}

fn flip_h_justify(text: &mut EdaText) {
    text.h_align = text.h_align.flipped();
}

fn toggled_angle(degrees: f64) -> f64 {
    if degrees == 90.0 { 0.0 } else { 90.0 }
}

fn reorient_symbol(symbol: &mut Symbol, position: V2, orientation: i32) {
    let text_positions: Vec<V2> = symbol.fields.iter().map(|field| field_text_pos(symbol, field.text.pos)).collect();
    let delta = position - symbol.position;
    symbol.position = position;
    symbol.transform.set_orientation(orientation);
    let drawn: Vec<V2> = text_positions.into_iter().map(|text_pos| field_drawn_pos(symbol, text_pos + delta)).collect();
    for (field, pos) in symbol.fields.iter_mut().zip(drawn) {
        field.text.pos = pos;
    }
}

pub fn symbol_rotate(symbol: &mut Symbol, centre: V2, ccw: bool) {
    let position = rotated(symbol.position, centre, ccw);
    reorient_symbol(symbol, position, if ccw { SYM_ROTATE_COUNTERCLOCKWISE } else { SYM_ROTATE_CLOCKWISE });
}

pub fn symbol_mirror(symbol: &mut Symbol, centre: i32, direction: FlipDirection) {
    let mut position = symbol.position;
    mirror_point(&mut position, centre, direction);
    let orientation = match direction {
        FlipDirection::LeftRight => SYM_MIRROR_Y,
        FlipDirection::TopBottom => SYM_MIRROR_X,
    };
    reorient_symbol(symbol, position, orientation);
}

pub fn symbol_set_orientation(symbol: &mut Symbol, orientation: i32) {
    reorient_symbol(symbol, symbol.position, orientation);
}

pub fn field_rotate(field: &mut Field, centre: V2, ccw: bool) {
    let text = &mut field.text;
    if is_vertical(text.angle) {
        if ccw {
            flip_h_justify(text);
        }
        text.angle = 0.0;
    } else if is_horizontal(text.angle) {
        if !ccw {
            flip_h_justify(text);
        }
        text.angle = 90.0;
    }
    text.pos = rotated(text.pos, centre, ccw);
}

pub fn text_rotate90(text: &mut EdaText, clockwise: bool) {
    if (text.angle == 0.0 && clockwise) || (text.angle == 90.0 && !clockwise) {
        flip_h_justify(text);
    }
    text.angle = toggled_angle(text.angle);
}

pub fn text_rotate(text: &mut EdaText, centre: V2, ccw: bool) {
    let offset = rotated(text.pos, centre, ccw) - text.pos;
    text_rotate90(text, !ccw);
    text.pos += offset;
}

pub fn text_mirror(text: &mut EdaText, centre: i32, direction: FlipDirection) {
    let flips = match direction {
        FlipDirection::LeftRight => text.angle == 0.0,
        FlipDirection::TopBottom => text.angle == 90.0,
    };
    if flips {
        flip_h_justify(text);
    }
    mirror_point(&mut text.pos, centre, direction);
}

pub fn text_mirror_spin_style(text: &mut EdaText, left_right: bool) {
    if (text.angle == 0.0 && left_right) || (text.angle == 90.0 && !left_right) {
        flip_h_justify(text);
    }
}

pub fn label_autoplace_fields(label: &mut Label, shown: &str, settings: &DrawingSettings) {
    if label.kind == LabelKind::Directive {
        directive_autoplace_fields(label, settings);
    } else {
        label_base_autoplace_fields(label, shown, settings);
    }
    label.fields_autoplaced = true;
}

fn label_base_autoplace_fields(label: &mut Label, shown: &str, settings: &DrawingSettings) {
    let margin = text_offset(&label.text, settings) * 2;
    let label_len = label_body_bbox(label, shown, settings).size_max();
    let mut accumulated = label.text.size.y / 2;
    if label.kind == LabelKind::Global {
        accumulated += margin + label_pen_width(label, settings) + margin;
    }
    let spin = spin_style(&label.text);
    let text_pos = label.text.pos;
    for field in &mut label.fields {
        let isr = field.id == FieldId::IntersheetRefs;
        let height = field.text.size.y;
        let mut offset = V2::ZERO;
        let (angle, h_align) = match spin {
            SpinStyle::Left => {
                if isr { offset.x = -(label_len + margin) } else { offset.y = accumulated + height / 2 }
                (0.0, HAlign::Right)
            }
            SpinStyle::Up => {
                if isr { offset.y = -(label_len + margin) } else { offset.x = accumulated + height / 2 }
                (90.0, HAlign::Left)
            }
            SpinStyle::Right => {
                if isr { offset.x = label_len + margin } else { offset.y = accumulated + height / 2 }
                (0.0, HAlign::Left)
            }
            SpinStyle::Bottom => {
                if isr { offset.y = label_len + margin } else { offset.x = accumulated + height / 2 }
                (90.0, HAlign::Right)
            }
        };
        field.text.angle = angle;
        field.text.h_align = h_align;
        field.text.pos = text_pos + offset;
        if isr {
            accumulated += height + margin;
        }
    }
}

fn directive_autoplace_fields(label: &mut Label, settings: &DrawingSettings) {
    let mut margin = text_offset(&label.text, settings);
    let mut symbol_width = super::format::mils_to_iu(20.0);
    let mut origin = label.pin_length;
    if matches!(label.shape, LabelShape::Diamond | LabelShape::Rectangle) {
        symbol_width *= 2;
    }
    if label.text.italic {
        margin = ki_round(f64::from(margin) * 1.5);
    }
    let spin = spin_style(&label.text);
    let position = label.text.pos;
    for field in label.fields.iter_mut().filter(|field| !field.text.text.is_empty()) {
        let (angle, offset) = match spin {
            SpinStyle::Left => (0.0, V2::new(symbol_width + margin, origin)),
            SpinStyle::Up => (90.0, V2::new(-origin, -(symbol_width + margin))),
            SpinStyle::Right => (0.0, V2::new(symbol_width + margin, -origin)),
            SpinStyle::Bottom => (90.0, V2::new(origin, -(symbol_width + margin))),
        };
        field.text.angle = angle;
        field.text.h_align = HAlign::Left;
        field.text.pos = position + offset;
        origin -= field.text.size.y + margin;
    }
}

pub fn label_rotate90(label: &mut Label, clockwise: bool, shown: &str, settings: &DrawingSettings) {
    text_rotate90(&mut label.text, clockwise);
    if label.fields_autoplaced {
        label_autoplace_fields(label, shown, settings);
    } else {
        let position = label.text.pos;
        for field in &mut label.fields {
            field_rotate(field, position, !clockwise);
        }
    }
}

pub fn label_rotate(label: &mut Label, centre: V2, ccw: bool, shown: &str, settings: &DrawingSettings) {
    let offset = rotated(label.text.pos, centre, ccw) - label.text.pos;
    label_rotate90(label, !ccw, shown, settings);
    label.text.pos += offset;
    for field in &mut label.fields {
        field.text.pos += offset;
    }
}

pub fn label_mirror_spin_style(label: &mut Label, left_right: bool) {
    let directive = label.kind == LabelKind::Directive;
    text_mirror_spin_style(&mut label.text, if directive { !left_right } else { left_right });
    let position = label.text.pos;
    for field in &mut label.fields {
        if (left_right && is_horizontal(field.text.angle)) || (!left_right && is_vertical(field.text.angle)) {
            field.text.h_align = if field.text.h_align == HAlign::Left { HAlign::Right } else { HAlign::Left };
        }
        let delta = position - field.text.pos;
        if left_right {
            field.text.pos.x = position.x + delta.x;
        } else {
            field.text.pos.y = position.y + delta.y;
        }
    }
}

pub fn label_mirror(label: &mut Label, centre: i32, direction: FlipDirection) {
    let old_pos = label.text.pos;
    let directive = label.kind == LabelKind::Directive;
    if directive {
        let spin = spin_style(&label.text);
        let spin = match direction {
            FlipDirection::LeftRight => spin_mirror_x(spin),
            FlipDirection::TopBottom => spin_mirror_y(spin),
        };
        set_spin_style(&mut label.text, spin, false);
        mirror_point(&mut label.text.pos, centre, direction);
    } else {
        text_mirror(&mut label.text, centre, direction);
    }
    let position = label.text.pos;
    for field in &mut label.fields {
        match direction {
            FlipDirection::LeftRight => {
                if directive || field.text.angle == 0.0 {
                    flip_h_justify(&mut field.text);
                }
                field.text.pos.x = position.x + (old_pos.x - field.text.pos.x);
            }
            FlipDirection::TopBottom => {
                if !directive && field.text.angle == 90.0 {
                    flip_h_justify(&mut field.text);
                }
                field.text.pos.y = position.y + (old_pos.y - field.text.pos.y);
            }
        }
    }
}

pub(crate) fn spin_mirror_x(spin: SpinStyle) -> SpinStyle {
    match spin {
        SpinStyle::Up => SpinStyle::Bottom,
        SpinStyle::Bottom => SpinStyle::Up,
        other => other,
    }
}

pub(crate) fn spin_mirror_y(spin: SpinStyle) -> SpinStyle {
    match spin {
        SpinStyle::Left => SpinStyle::Right,
        SpinStyle::Right => SpinStyle::Left,
        other => other,
    }
}

pub fn sheet_autoplace_fields(sheet: &mut Sheet, settings: &DrawingSettings) {
    let border_margin = ki_round(f64::from(sheet_pen_width(sheet, settings)) / 2.0) + 4;
    let vertical = sheet.is_vertical_orientation();
    let (position, size) = (sheet.position, sheet.size);
    for field in &mut sheet.fields {
        let text_size = field.text.size.x.max(field.text.size.y);
        let (offset, v_align) = match field.id {
            FieldId::SheetName => {
                let margin = border_margin + ki_round(f64::from(text_size) * 0.5);
                (if vertical { V2::new(-margin, size.y) } else { V2::new(0, -margin) }, VAlign::Bottom)
            }
            FieldId::SheetFilename => {
                let margin = border_margin + ki_round(f64::from(text_size) * 0.4);
                (if vertical { V2::new(size.x + margin, size.y) } else { V2::new(0, size.y + margin) }, VAlign::Top)
            }
            _ => continue,
        };
        field.text.pos = position + offset;
        field.text.h_align = HAlign::Left;
        field.text.v_align = v_align;
        field.text.angle = if vertical { 90.0 } else { 0.0 };
    }
    sheet.fields_autoplaced = true;
}

pub fn sheet_rotate(sheet: &mut Sheet, centre: V2, ccw: bool, settings: &DrawingSettings) {
    let prev = sheet.position;
    sheet.position = rotated(sheet.position, centre, ccw);
    sheet.size = rotated(sheet.size, V2::ZERO, ccw);
    if sheet.size.x < 0 {
        sheet.position.x += sheet.size.x;
        sheet.size.x = -sheet.size.x;
    }
    if sheet.size.y < 0 {
        sheet.position.y += sheet.size.y;
        sheet.size.y = -sheet.size.y;
    }
    let mut pins = std::mem::take(&mut sheet.pins);
    for pin in &mut pins {
        sheet_pin_rotate(sheet, pin, centre, ccw);
    }
    sheet.pins = pins;
    if sheet.fields_autoplaced {
        sheet_autoplace_fields(sheet, settings);
    } else {
        let delta = sheet.position - prev;
        for field in &mut sheet.fields {
            field.text.pos += delta;
        }
    }
}

pub fn sheet_mirror(sheet: &mut Sheet, centre: i32, direction: FlipDirection) {
    let prev = sheet.position;
    mirror_point(&mut sheet.position, centre, direction);
    match direction {
        FlipDirection::LeftRight => sheet.position.x -= sheet.size.x,
        FlipDirection::TopBottom => sheet.position.y -= sheet.size.y,
    }
    let mut pins = std::mem::take(&mut sheet.pins);
    for pin in &mut pins {
        sheet_pin_mirror(sheet, pin, centre, direction);
    }
    sheet.pins = pins;
    let delta = sheet.position - prev;
    for field in &mut sheet.fields {
        field.text.pos += delta;
    }
}

pub fn sheet_pin_mirror(sheet: &Sheet, pin: &mut SheetPin, centre: i32, direction: FlipDirection) {
    mirror_point(&mut pin.text.pos, centre, direction);
    let side = match (direction, pin.side) {
        (FlipDirection::LeftRight, SheetSide::Left) => SheetSide::Right,
        (FlipDirection::LeftRight, SheetSide::Right) => SheetSide::Left,
        (FlipDirection::TopBottom, SheetSide::Top) => SheetSide::Bottom,
        (FlipDirection::TopBottom, SheetSide::Bottom) => SheetSide::Top,
        _ => return,
    };
    sheet.set_side(pin, side);
}

fn opposite_side(side: SheetSide) -> SheetSide {
    match side {
        SheetSide::Left => SheetSide::Right,
        SheetSide::Right => SheetSide::Left,
        SheetSide::Top => SheetSide::Bottom,
        SheetSide::Bottom => SheetSide::Top,
    }
}

pub fn sheet_pin_rotate(sheet: &Sheet, pin: &mut SheetPin, centre: V2, ccw: bool) {
    let delta = pin.text.pos - centre;
    let point = rotated(pin.text.pos, centre, ccw);
    let old_side = pin.side;
    sheet.constrain_on_edge(pin, point);
    let sign = if pin.side == old_side {
        -1
    } else if pin.side == opposite_side(old_side) {
        1
    } else {
        return;
    };
    match pin.side {
        SheetSide::Top | SheetSide::Bottom => pin.text.pos.x = centre.x + sign * delta.x,
        SheetSide::Left | SheetSide::Right => pin.text.pos.y = centre.y + sign * delta.y,
    }
}

pub fn line_rotate(line: &mut Line, centre: V2, ccw: bool, start: bool, end: bool) {
    if start {
        line.start = rotated(line.start, centre, ccw);
    }
    if end {
        line.end = rotated(line.end, centre, ccw);
    }
}

pub fn line_mirror(line: &mut Line, centre: i32, direction: FlipDirection, start: bool, end: bool) {
    if start {
        mirror_point(&mut line.start, centre, direction);
    }
    if end {
        mirror_point(&mut line.end, centre, direction);
    }
}

pub fn point_rotate(position: &mut V2, centre: V2, ccw: bool) {
    *position = rotated(*position, centre, ccw);
}

pub fn point_mirror(position: &mut V2, centre: i32, direction: FlipDirection) {
    mirror_point(position, centre, direction);
}

pub fn bus_entry_rotate(entry: &mut BusEntry, centre: V2, ccw: bool) {
    entry.position = rotated(entry.position, centre, ccw);
    entry.size = rotated(entry.size, V2::ZERO, ccw);
}

pub fn bus_entry_mirror(entry: &mut BusEntry, centre: i32, direction: FlipDirection) {
    mirror_point(&mut entry.position, centre, direction);
    match direction {
        FlipDirection::LeftRight => entry.size.x = -entry.size.x,
        FlipDirection::TopBottom => entry.size.y = -entry.size.y,
    }
}

pub fn shape_move(shape: &mut Shape, delta: V2) {
    match shape.kind {
        ShapeKind::Arc => {
            shape.arc_center += delta;
            if let Some(cache) = &mut shape.arc_mid {
                cache.start += delta;
                cache.end += delta;
                cache.mid += delta;
                cache.center += delta;
            }
            shape.start += delta;
            shape.end += delta;
        }
        ShapeKind::Circle | ShapeKind::Rectangle => {
            shape.start += delta;
            shape.end += delta;
        }
        ShapeKind::Poly => shape.points.iter_mut().for_each(|point| *point += delta),
        ShapeKind::Bezier => {
            shape.start += delta;
            shape.end += delta;
            shape.bezier_c1 += delta;
            shape.bezier_c2 += delta;
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            shape.ellipse.center += delta;
            shape.update_ellipse_ends();
        }
    }
}

pub fn shape_rotate(shape: &mut Shape, centre: V2, ccw: bool) {
    let angle = rotation(ccw);
    let turn = |point: &mut V2| rotate_point_around(point, centre, angle);
    match shape.kind {
        ShapeKind::Circle | ShapeKind::Rectangle => {
            turn(&mut shape.start);
            turn(&mut shape.end);
        }
        ShapeKind::Arc => {
            turn(&mut shape.start);
            turn(&mut shape.end);
            turn(&mut shape.arc_center);
            if let Some(cache) = &mut shape.arc_mid {
                turn(&mut cache.start);
                turn(&mut cache.end);
                turn(&mut cache.mid);
                turn(&mut cache.center);
            }
        }
        ShapeKind::Poly => shape.points.iter_mut().for_each(turn),
        ShapeKind::Bezier => {
            turn(&mut shape.start);
            turn(&mut shape.end);
            turn(&mut shape.bezier_c1);
            turn(&mut shape.bezier_c2);
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            turn(&mut shape.ellipse.center);
            shape.ellipse.rotation -= angle.as_degrees();
            shape.update_ellipse_ends();
        }
    }
}

pub fn shape_mirror(shape: &mut Shape, centre: i32, direction: FlipDirection) {
    let flip = |point: &mut V2| mirror_point(point, centre, direction);
    match shape.kind {
        ShapeKind::Circle | ShapeKind::Rectangle => {
            flip(&mut shape.start);
            flip(&mut shape.end);
        }
        ShapeKind::Arc => {
            flip(&mut shape.start);
            flip(&mut shape.end);
            flip(&mut shape.arc_center);
            std::mem::swap(&mut shape.start, &mut shape.end);
            shape.endings.swap(0, 1);
        }
        ShapeKind::Poly => shape.points.iter_mut().for_each(flip),
        ShapeKind::Bezier => {
            flip(&mut shape.start);
            flip(&mut shape.end);
            flip(&mut shape.bezier_c1);
            flip(&mut shape.bezier_c2);
        }
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            let left_right = direction == FlipDirection::LeftRight;
            let mirrored = if left_right { V2::new(centre, 0) } else { V2::new(0, centre) };
            shape.ellipse.mirror(mirrored, left_right);
            shape.update_ellipse_ends();
        }
    }
}

pub fn text_box_rotate(text_box: &mut TextBox, centre: V2, ccw: bool) {
    text_box.start = rotated(text_box.start, centre, ccw);
    text_box.end = rotated(text_box.end, centre, ccw);
    text_box.text.angle = toggled_angle(text_box.text.angle);
}

pub fn text_box_mirror(text_box: &mut TextBox, centre: i32, direction: FlipDirection) {
    mirror_point(&mut text_box.start, centre, direction);
    mirror_point(&mut text_box.end, centre, direction);
    let flips = match direction {
        FlipDirection::LeftRight => text_box.text.angle == 0.0,
        FlipDirection::TopBottom => text_box.text.angle == 90.0,
    };
    if flips {
        flip_h_justify(&mut text_box.text);
    }
}

pub fn table_rotate(table: &mut Table, centre: V2, ccw: bool) {
    for cell in &mut table.cells {
        text_box_rotate(cell, centre, ccw);
    }
    table_normalize(table);
}

pub fn table_normalize(table: &mut Table) {
    let Some(first) = table.cells.first() else { return };
    let origin = first.start;
    let columns = table.column_count;
    let width = |col: i32| table.column_widths.get(&col).copied().unwrap_or(0);
    let height = |row: i32| table.row_heights.get(&row).copied().unwrap_or(0);
    let mut placements = Vec::new();
    let mut y = origin.y;
    for row in 0..table.row_count() {
        let mut x = origin.x;
        let row_height = height(row);
        for col in 0..columns {
            let col_width = width(col);
            let index = (row * columns + col) as usize;
            if let Some(cell) = table.cells.get(index) {
                let angle = EdaAngle::degrees(cell.text.angle);
                let mut pos = V2::new(x, y);
                rotate_point_around(&mut pos, origin, angle);
                let (col_span, row_span) = cell.span.unwrap_or((1, 1));
                let mut end = V2::new(x + col_width, y + row_height);
                if col_span > 1 || row_span > 1 {
                    end.x += (col + 1..col + col_span).map(width).sum::<i32>();
                    end.y += (row + 1..row + row_span).map(height).sum::<i32>();
                }
                rotate_point_around(&mut end, origin, angle);
                placements.push((index, pos, end));
            }
            x += col_width;
        }
        y += row_height;
    }
    for (index, pos, end) in placements {
        let cell = &mut table.cells[index];
        cell.start = pos;
        cell.end = end;
    }
}


pub fn symbol_field_toggle_angle(symbol: &mut Symbol, index: usize) {
    let Some(field) = symbol.fields.get_mut(index) else { return };
    field.text.angle = if is_horizontal(field.text.angle) { 90.0 } else { 0.0 };
    symbol.fields_autoplaced = false;
}

pub fn symbol_field_rotate(symbol: &mut Symbol, index: usize, centre: V2, ccw: bool, parent_selected: bool) {
    let Some(drawn) = symbol.fields.get(index).map(|field| field_drawn_pos(symbol, field.text.pos)) else { return };
    let pos = field_text_pos(symbol, rotated(drawn, centre, ccw));
    let field = &mut symbol.fields[index];
    let text = &mut field.text;
    if is_vertical(text.angle) {
        if ccw {
            flip_h_justify(text);
        }
        text.angle = 0.0;
    } else if is_horizontal(text.angle) {
        if !ccw {
            flip_h_justify(text);
        }
        text.angle = 90.0;
    }
    text.pos = pos;
    if !parent_selected {
        symbol.fields_autoplaced = false;
    }
}

pub fn symbol_field_mirror(symbol: &mut Symbol, index: usize, vertical: bool) {
    let Some(field) = symbol.fields.get_mut(index) else { return };
    if vertical {
        field.text.v_align = field.text.v_align.flipped();
    } else {
        flip_h_justify(&mut field.text);
    }
    symbol.fields_autoplaced = false;
}

pub fn symbol_field_move(symbol: &mut Symbol, index: usize, delta: V2) {
    let inverse = field_text_pos(symbol, symbol.position + delta) - symbol.position;
    let Some(field) = symbol.fields.get_mut(index) else { return };
    field.text.pos += inverse;
    symbol.fields_autoplaced = false;
}
