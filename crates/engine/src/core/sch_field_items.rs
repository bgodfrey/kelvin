// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (SCH_EDIT_TOOL::Rotate, Mirror and DoDelete for SCH_FIELD_T) and eeschema/tools/sch_move_tool.cpp (SCH_MOVE_TOOL::moveItem for SCH_FIELD_T): the field of a symbol as a selectable item.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::field_drawn_pos;
use crate::sch::field::symbol_field_item_id;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::transform as tf;

use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_edit::nearest_half_grid;
use super::CommandError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FieldRef {
    pub doc: DocId,
    pub symbol: Kiid,
    pub index: usize,
}

fn resolve(design: &Design, id: Kiid) -> Option<FieldRef> {
    design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).find_map(|doc| {
        design.screen(doc).items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) => (0..symbol.fields.len()).find(|&index| symbol_field_item_id(symbol.uuid, index) == id).map(|index| FieldRef { doc, symbol: symbol.uuid, index }),
            _ => None,
        })
    })
}

pub(super) fn split(design: &Design, ids: &[Kiid]) -> (Vec<Kiid>, Vec<FieldRef>) {
    let mut rest = Vec::new();
    let mut fields = Vec::new();
    for &id in ids {
        if !matches!(design.find_one(id), Err(CommandError::UnknownItem(_))) {
            rest.push(id);
            continue;
        }
        match resolve(design, id) {
            Some(field) if !fields.contains(&field) => fields.push(field),
            Some(_) => {}
            None => rest.push(id),
        }
    }
    fields.retain(|field| !rest.contains(&field.symbol));
    (rest, fields)
}

fn modify(commit: &mut Commit, field: FieldRef, change: impl FnOnce(&mut Symbol)) -> Result<(), CommandError> {
    commit.modify(field.doc, field.symbol, |item| {
        if let Item::Sch(SchItem::Symbol(symbol)) = item {
            change(symbol);
        }
    })
}

pub(super) fn move_by(commit: &mut Commit, fields: &[FieldRef], delta: V2) -> Result<(), CommandError> {
    for &field in fields {
        modify(commit, field, |symbol| tf::symbol_field_move(symbol, field.index, delta))?;
    }
    Ok(())
}

pub(super) fn hide(commit: &mut Commit, fields: &[FieldRef]) -> Result<(), CommandError> {
    for &field in fields {
        modify(commit, field, |symbol| {
            if let Some(shown) = symbol.fields.get_mut(field.index) {
                shown.text.visible = false;
            }
        })?;
    }
    Ok(())
}

pub(super) fn rotate(commit: &mut Commit, fields: &[FieldRef], only_selected: bool, clockwise: bool) -> Result<(), CommandError> {
    if only_selected && fields.len() == 1 {
        let field = fields[0];
        return modify(commit, field, |symbol| tf::symbol_field_toggle_angle(symbol, field.index));
    }
    let drawn: Vec<V2> = fields
        .iter()
        .filter_map(|field| match commit.design().sch_item(field.doc, field.symbol) {
            Some(SchItem::Symbol(symbol)) => symbol.fields.get(field.index).map(|shown| field_drawn_pos(symbol, shown.text.pos)),
            _ => None,
        })
        .collect();
    if drawn.is_empty() {
        return Ok(());
    }
    let (x, y) = drawn.iter().fold((0i64, 0i64), |sum, at| (sum.0 + i64::from(at.x), sum.1 + i64::from(at.y)));
    let count = drawn.len() as i64;
    let centre = nearest_half_grid(V2::new((x / count) as i32, (y / count) as i32));
    for &field in fields {
        modify(commit, field, |symbol| tf::symbol_field_rotate(symbol, field.index, centre, !clockwise, false))?;
    }
    Ok(())
}

pub(super) fn mirror(commit: &mut Commit, fields: &[FieldRef], vertical: bool) -> Result<(), CommandError> {
    for &field in fields {
        modify(commit, field, |symbol| tf::symbol_field_mirror(symbol, field.index, vertical))?;
    }
    Ok(())
}
