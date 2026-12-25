// Port of KiCad 10.0.8 eeschema/sch_field.cpp: SCH_FIELD::IsHorizJustifyFlipped, IsVertJustifyFlipped, and the effective justification accessors.

use crate::geom::V2;
use crate::sch::common::{HAlign, VAlign};
use crate::sch::field::Field;
use crate::sch::plot::eda_text::{rotate_point, text_angle, text_box};
use crate::sch::plot::{inverse_transform, transform_coordinate};

use super::symbol_view::Owner;

fn is_vertical(angle: f64) -> bool {
    let normalized = angle.rem_euclid(180.0);
    (normalized - 90.0).abs() < 1e-9
}

fn draw_rotation_is_vertical(field: &Field, owner: &Owner) -> bool {
    let vertical = is_vertical(field.text.angle);
    if owner.transform.y1 != 0 { !vertical } else { vertical }
}

fn center_and_position(field: &Field, owner: &Owner) -> (V2, V2) {
    let mut text = field.text.clone();
    text.pos = transform_coordinate(&inverse_transform(&owner.transform), field.text.pos - owner.position) + owner.position;
    let bbox = text_box(&text, &field.text.text, "", -1, &crate::font::Metrics::DEFAULT);
    let origin = owner.position;
    let pos = text.pos - origin;
    let angle = text_angle(&field.text);
    let begin = transform_coordinate(&owner.transform, rotate_point(bbox.origin() - origin, pos, angle));
    let end = transform_coordinate(&owner.transform, rotate_point(bbox.end() - origin, pos, angle));
    let (low_x, high_x) = (begin.x.min(end.x), begin.x.max(end.x));
    let (low_y, high_y) = (begin.y.min(end.y), begin.y.max(end.y));
    let center = V2 { x: low_x + (high_x - low_x) / 2 + origin.x, y: low_y + (high_y - low_y) / 2 + origin.y };
    (center, field.text.pos)
}

pub fn horiz_flipped(field: &Field, owner: &Owner) -> bool {
    let (center, pos) = center_and_position(field, owner);
    let vertical = draw_rotation_is_vertical(field, owner);
    match field.text.h_align {
        HAlign::Left => {
            if vertical { center.y > pos.y } else { center.x < pos.x }
        }
        HAlign::Right => {
            if vertical { center.y < pos.y } else { center.x > pos.x }
        }
        HAlign::Center => false,
    }
}

pub fn vert_flipped(field: &Field, owner: &Owner) -> bool {
    let (center, pos) = center_and_position(field, owner);
    let vertical = draw_rotation_is_vertical(field, owner);
    match field.text.v_align {
        VAlign::Top => {
            if vertical { center.x < pos.x } else { center.y < pos.y }
        }
        VAlign::Bottom => {
            if vertical { center.x > pos.x } else { center.y > pos.y }
        }
        VAlign::Center => false,
    }
}

pub fn effective_horiz(field: &Field, owner: &Owner) -> HAlign {
    match field.text.h_align {
        HAlign::Left => if horiz_flipped(field, owner) { HAlign::Right } else { HAlign::Left },
        HAlign::Right => if horiz_flipped(field, owner) { HAlign::Left } else { HAlign::Right },
        HAlign::Center => HAlign::Center,
    }
}

pub fn effective_vert(field: &Field, owner: &Owner) -> VAlign {
    match field.text.v_align {
        VAlign::Top => if vert_flipped(field, owner) { VAlign::Bottom } else { VAlign::Top },
        VAlign::Bottom => if vert_flipped(field, owner) { VAlign::Top } else { VAlign::Bottom },
        VAlign::Center => VAlign::Center,
    }
}

pub fn set_effective_horiz(field: &mut Field, owner: &Owner, align: HAlign) {
    field.text.h_align = align;
    if horiz_flipped(field, owner) {
        field.text.h_align = align.flipped();
    }
}

pub fn set_effective_vert(field: &mut Field, owner: &Owner, align: VAlign) {
    field.text.v_align = align;
    if vert_flipped(field, owner) {
        field.text.v_align = align.flipped();
    }
}
