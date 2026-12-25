// Port of KiCad 10.0.8 include/tool/edit_table_tool_base.h (validatePasteIntoSelection, pasteCellsIntoSelection), pcbnew/tools/pcb_edit_table_tool.cpp (copyCell)
// and pcbnew/kicad_clipboard.cpp (deleteUnselectedCells of CLIPBOARD_IO::SaveSelection).

use std::collections::BTreeSet;

use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::table::{Table, TableCell};
use crate::pcb::text::EdaText;

use super::commit::Commit;
use super::pcb_table_cells::{block_bounds, column_of, columns, copy_cell, position, replace_table, row_of, set_position};
use super::CommandError;

pub(super) fn table_of_cell(drawings: &[Drawing], cell: Kiid) -> Option<&Table> {
    drawings.iter().find_map(|drawing| match drawing {
        Drawing::Table(table) if table.cells.iter().any(|candidate| candidate.textbox.uuid == cell) => Some(&**table),
        _ => None,
    })
}

pub(super) fn delete_unselected_cells(table: &mut Table, selected: &BTreeSet<Kiid>) {
    let columns = columns(table);
    let (mut min_column, mut max_column, mut min_row, mut max_row) = (columns, None::<usize>, table.row_count(), None::<usize>);
    for (at, cell) in table.cells.iter().enumerate() {
        if selected.contains(&cell.textbox.uuid) {
            let (row, column) = (row_of(table, at), column_of(table, at));
            min_row = min_row.min(row);
            max_row = Some(max_row.map_or(row, |max| max.max(row)));
            min_column = min_column.min(column);
            max_column = Some(max_column.map_or(column, |max| max.max(column)));
        }
    }
    let (Some(max_row), Some(max_column)) = (max_row, max_column) else { return };
    let heights: Vec<i32> = (min_row..=max_row).map(|row| table.row_height(row)).collect();
    for (destination, height) in heights.into_iter().enumerate() {
        table.set_row_height(destination, height);
    }
    let widths: Vec<i32> = (min_column..=max_column).map(|column| table.col_width(column)).collect();
    for (destination, width) in widths.into_iter().enumerate() {
        table.set_col_width(destination, width);
    }
    table.cells.retain(|cell| selected.contains(&cell.textbox.uuid));
    table.col_count = i32::try_from(max_column - min_column + 1).unwrap_or(1);
    table.normalize();
}

pub(super) fn copy_text_attributes(target: &mut EdaText, source: &EdaText) {
    target.font_name.clone_from(&source.font_name);
    target.size = source.size;
    target.stroke_width = source.stroke_width;
    target.angle = source.angle;
    target.line_spacing = source.line_spacing;
    target.h_align = source.h_align;
    target.v_align = source.v_align;
    target.italic = source.italic;
    target.bold = source.bold;
    target.mirrored = source.mirrored;
    target.multiline = source.multiline;
    target.keep_upright = source.keep_upright;
    target.visible = source.visible;
    target.color = source.color;
}

fn set_attributes(target: &mut EdaText, source: &EdaText) {
    copy_text_attributes(target, source);
    target.render_cache = None;
}

fn selected_block(commit: &Commit, cells: &[Kiid]) -> Result<(Table, Vec<usize>), CommandError> {
    if cells.is_empty() {
        return Err(CommandError::Refused("No cells selected".to_string()));
    }
    let drawings = &commit.design().pcb().drawings;
    let mut found: Option<&Table> = None;
    let mut selected = Vec::new();
    for &id in cells {
        let Some(table) = table_of_cell(drawings, id) else {
            return Err(CommandError::Refused("Selection contains non-cell items".to_string()));
        };
        match found {
            None => found = Some(table),
            Some(first) if first.uuid != table.uuid => return Err(CommandError::Refused("Selected cells are from different tables".to_string())),
            Some(_) => {}
        }
        let at = table.cells.iter().position(|cell| cell.textbox.uuid == id).expect("the table holds the cell");
        if table.cells[at].col_span > 1 || table.cells[at].row_span > 1 {
            return Err(CommandError::Refused("Cannot paste into merged cells".to_string()));
        }
        selected.push(at);
    }
    let table = found.expect("a first cell was found").clone();
    let (column_min, column_max, row_min, row_max, area) = block_bounds(&table, &selected);
    if selected.len() > 1 && area != (column_max - column_min) * (row_max - row_min) {
        return Err(CommandError::Refused("Selected cells must form a contiguous block".to_string()));
    }
    Ok((table, selected))
}

pub(super) fn paste_cells(commit: &mut Commit, cells: &[Kiid], source: &Table) -> Result<usize, CommandError> {
    let (mut table, selected) = selected_block(commit, cells)?;
    let (column_min, _, row_min, _, _) = block_bounds(&table, &selected);
    let (source_rows, source_columns) = (source.row_count(), columns(source));
    let end_row = row_min + source_rows;
    let end_column = column_min + source_columns;
    let rows_to_add = end_row.saturating_sub(table.row_count());
    let columns_to_add = end_column.saturating_sub(columns(&table));
    let origin = position(&table);
    let source_cell = |row: usize, column: usize| &source.cells[row * source_columns + column];
    for _ in 0..rows_to_add {
        let insert_row = table.row_count();
        let clipboard_row = insert_row - row_min;
        let sources: Vec<&TableCell> = (0..source_columns).map(|column| source_cell(clipboard_row, column)).collect();
        let width = columns(&table);
        for column in 0..width {
            let copy = copy_cell(if column < source_columns { sources[column] } else { sources[0] });
            table.cells.insert(insert_row * width + column, copy);
        }
        for after_row in (insert_row + 1..table.row_count()).rev() {
            let height = table.row_height(after_row - 1);
            table.set_row_height(after_row, height);
        }
        table.set_row_height(insert_row, source.row_height(clipboard_row));
    }
    for _ in 0..columns_to_add {
        let insert_column = columns(&table);
        let clipboard_column = insert_column - column_min;
        let row_count = table.row_count();
        table.col_count += 1;
        let width = columns(&table);
        let sources: Vec<&TableCell> = (0..source_rows).map(|row| source_cell(row, clipboard_column)).collect();
        for row in 0..row_count {
            let copy = copy_cell(if row < source_rows { sources[row] } else { sources[0] });
            table.cells.insert(row * width + insert_column, copy);
        }
        for after_column in (insert_column + 1..width).rev() {
            let column_width = table.col_width(after_column - 1);
            table.set_col_width(after_column, column_width);
        }
        table.set_col_width(insert_column, source.col_width(clipboard_column));
    }
    if rows_to_add > 0 || columns_to_add > 0 {
        set_position(&mut table, origin);
        table.normalize();
    }
    let mut pasted = 0;
    for source_row in 0..source_rows {
        for source_column in 0..source_columns {
            let (row, column) = (row_min + source_row, column_min + source_column);
            if row >= table.row_count() || column >= columns(&table) {
                continue;
            }
            let from = source_cell(source_row, source_column);
            let width = columns(&table);
            let target = &mut table.cells[row * width + column].textbox;
            target.text.text.clone_from(&from.textbox.text.text);
            set_attributes(&mut target.text, &from.textbox.text);
            target.shape.stroke = from.textbox.shape.stroke.clone();
            target.shape.fill = from.textbox.shape.fill;
            target.shape.fill_color = from.textbox.shape.fill_color.clone();
            pasted += 1;
        }
    }
    table.normalize();
    replace_table(commit, table)?;
    Ok(pasted)
}
