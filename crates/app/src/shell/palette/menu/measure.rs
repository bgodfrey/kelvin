use super::{Row, ROW_H, RULE_H, WIDEST, WIDTH};
use crate::theme::radius;

const CHAR_W: f32 = 7.4;
const DENSE_ROW_H: f32 = 24.0;
const REASON_H: f32 = 16.0;

pub(super) fn width(rows: &[Row]) -> f32 {
    let wanted = rows.iter().map(|r| match r {
        Row::Item { label, keys, disabled, .. } => label.chars().count().max(disabled.map_or(0, |reason| reason.chars().count())) as f32 * CHAR_W + 52.0 + keys.iter().map(|k| k.chars().count() as f32 * CHAR_W + 14.0).sum::<f32>(),
        Row::Project(project) => (project.title.chars().count() + project.note.as_ref().map_or(0, |note| note.chars().count())) as f32 * CHAR_W + 96.0,
        _ => 0.0,
    });
    wanted.fold(WIDTH, f32::max).min(WIDEST)
}

pub(super) fn item_h(row: &Row, row_h: f32) -> f32 {
    match row {
        Row::Separator => RULE_H,
        Row::Item { disabled: Some(_), .. } => row_h + REASON_H,
        _ => row_h,
    }
}

pub(super) fn height(rows: &[Row], row_h: f32) -> f32 {
    rows.iter().map(|r| item_h(r, row_h)).sum::<f32>() + 2.0 * radius::SHEET_INSET
}

pub(super) fn row_h(rows: &[Row], room: f32) -> f32 {
    if height(rows, ROW_H) > room { DENSE_ROW_H } else { ROW_H }
}
