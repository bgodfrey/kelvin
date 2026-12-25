// Port of KiCad 10.0.8 include/tool/edit_table_tool_base.h (doAddRowAbove, doAddRowBelow, doAddColumnBefore, doAddColumnAfter, doDeleteRows, doDeleteColumns, doMergeCells, doUnmergeCells) and pcbnew/tools/pcb_edit_table_tool.cpp (ExportTableToCSV).

use crate::core::FileArg;
use crate::core::Effect;
use std::collections::BTreeSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::table::{Table, TableCell};
use crate::pcb::text_vars::table_cell_shown_text;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::{BoardItem, move_text_box, shape_position};
use super::sch_table_cells::{old_index, save_csv};
use super::CommandError;

const CELLS: ArgDef = ArgDef::new("ids", ArgKind::Ids, "The selected table cells; they must belong to one table.");

pub(super) const ADD_ROW_ABOVE: CommandDef = CommandDef {
    name: "board.table_add_row_above",
    effects: &[],
    title: "Add Row Above",
    description: "Inserts a row above the topmost selected cell, as KiCad's Add Row Above does. The new cells copy the \
                  format of the cells of that row and have no text; the rows below keep their heights.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addRowAbove"],
    run: |commit, args| change(commit, args, |table, cells| {
        let at = top_row(table, cells);
        insert_row(table, at, false)
    }),
};

pub(super) const ADD_ROW_BELOW: CommandDef = CommandDef {
    name: "board.table_add_row_below",
    effects: &[],
    title: "Add Row Below",
    description: "Inserts a row below the bottommost selected cell, as KiCad's Add Row Below does. The new cells copy the \
                  format of the cells of that row and have no text.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addRowBelow"],
    run: |commit, args| change(commit, args, |table, cells| {
        let at = bottom_row(table, cells);
        insert_row(table, at, true)
    }),
};

pub(super) const ADD_COLUMN_BEFORE: CommandDef = CommandDef {
    name: "board.table_add_column_before",
    effects: &[],
    title: "Add Column Before",
    description: "Inserts a column before the leftmost selected cell, as KiCad's Add Column Before does. The new cells \
                  copy the format of the cells of that column and have no text.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addColBefore"],
    run: |commit, args| change(commit, args, |table, cells| {
        let at = left_column(table, cells);
        insert_column(table, at, false)
    }),
};

pub(super) const ADD_COLUMN_AFTER: CommandDef = CommandDef {
    name: "board.table_add_column_after",
    effects: &[],
    title: "Add Column After",
    description: "Inserts a column after the rightmost selected cell, as KiCad's Add Column After does. The new cells \
                  copy the format of the cells of that column and have no text.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addColAfter"],
    run: |commit, args| change(commit, args, |table, cells| {
        let at = right_column(table, cells);
        insert_column(table, at, true)
    }),
};

pub(super) const DELETE_ROWS: CommandDef = CommandDef {
    name: "board.table_delete_rows",
    effects: &[],
    title: "Delete Rows",
    description: "Deletes every row that holds a selected cell. When every row is deleted, the table goes too.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.deleteRows"],
    run: |commit, args| delete_lines(commit, args, true),
};

pub(super) const DELETE_COLUMNS: CommandDef = CommandDef {
    name: "board.table_delete_columns",
    effects: &[],
    title: "Delete Columns",
    description: "Deletes every column that holds a selected cell. When every column is deleted, the table goes too.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.deleteColumns"],
    run: |commit, args| delete_lines(commit, args, false),
};

pub(super) const MERGE_CELLS: CommandDef = CommandDef {
    name: "board.table_merge_cells",
    effects: &[],
    title: "Merge Cells",
    description: "Turns the selected cells into one cell, as KiCad's Merge Cells does: the texts join with a line break \
                  in the top left cell, which spans the block. KiCad offers the action only when two or more cells form \
                  a full rectangle; the command refuses any other selection.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.mergeCells"],
    run: |commit, args| change(commit, args, merge_cells),
};

pub(super) const UNMERGE_CELLS: CommandDef = CommandDef {
    name: "board.table_unmerge_cells",
    effects: &[],
    title: "Unmerge Cells",
    description: "Turns the merged cells of the selection back into separate cells, as KiCad's Unmerge Cells does. KiCad \
                  offers the action only when a selected cell is merged; the command refuses any other selection.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.unmergeCell"],
    run: |commit, args| change(commit, args, unmerge_cells),
};

pub(super) const EXPORT_TABLE_CSV: CommandDef = CommandDef {
    name: "board.export_table_csv",
    effects: &[Effect::StagesFiles, Effect::ExportsCsv],
    title: "Export Table to CSV",
    description: "Writes the shown text of every cell of the table, row by row, to a CSV file, as KiCad's Export Table to \
                  CSV does: a text variable is resolved, and a field with a comma, a quote or a line break is wrapped in \
                  quotes with each quote doubled. The extension .csv is added when the path lacks it.",
    args: &[CELLS.required(), ArgDef::new("path", ArgKind::Text, "The file to write.").file(FileArg::Path).required()],
    kicad_actions: &["common.TableEditor.exportTableCSV"],
    run: export_table_csv,
};

fn selected_table(commit: &Commit, args: &Args) -> Result<(Table, Vec<usize>), CommandError> {
    let ids = args.ids("ids");
    let table = commit
        .design()
        .pcb()
        .drawings
        .iter()
        .find_map(|drawing| match drawing {
            Drawing::Table(table) if ids.iter().any(|id| table.cells.iter().any(|cell| cell.textbox.uuid == *id)) => Some(table),
            _ => None,
        })
        .ok_or_else(|| CommandError::bad_argument("ids", "select cells of a table"))?;
    let mut cells = Vec::new();
    for id in ids {
        let Some(at) = table.cells.iter().position(|cell| cell.textbox.uuid == *id) else {
            return Err(CommandError::argument("ids", format!("{id} is not a cell of the table that the other cells belong to")));
        };
        cells.push(at);
    }
    Ok((Table::clone(table), cells))
}

fn change(commit: &mut Commit, args: &Args, edit: impl FnOnce(&mut Table, &[usize]) -> Result<(), CommandError>) -> Result<(), CommandError> {
    let (mut table, cells) = selected_table(commit, args)?;
    edit(&mut table, &cells)?;
    replace_table(commit, table)
}

pub(super) fn replace_table(commit: &mut Commit, table: Table) -> Result<(), CommandError> {
    commit.modify(DocId::Board, table.uuid, |item| *item = Item::Board(BoardItem::Drawing(Drawing::Table(Box::new(table)))))
}

pub(super) fn columns(table: &Table) -> usize {
    usize::try_from(table.col_count).unwrap_or(0)
}

pub(super) fn column_of(table: &Table, at: usize) -> usize {
    at % columns(table)
}

pub(super) fn row_of(table: &Table, at: usize) -> usize {
    at / columns(table)
}

fn top_row(table: &Table, cells: &[usize]) -> usize {
    cells.iter().map(|&at| row_of(table, at)).min().unwrap_or(0)
}

fn bottom_row(table: &Table, cells: &[usize]) -> usize {
    cells.iter().map(|&at| row_of(table, at)).max().unwrap_or(0)
}

fn left_column(table: &Table, cells: &[usize]) -> usize {
    cells.iter().map(|&at| column_of(table, at)).min().unwrap_or(0)
}

fn right_column(table: &Table, cells: &[usize]) -> usize {
    cells.iter().map(|&at| column_of(table, at)).max().unwrap_or(0)
}

pub(super) fn position(table: &Table) -> V2 {
    table.cells.first().and_then(|cell| shape_position(&cell.textbox.shape)).unwrap_or_default()
}

pub(super) fn set_position(table: &mut Table, wanted: V2) {
    let delta = wanted - position(table);
    for cell in &mut table.cells {
        move_text_box(&mut cell.textbox, delta);
    }
}

pub(super) fn copy_cell(source: &TableCell) -> TableCell {
    let mut cell = source.clone();
    cell.textbox.uuid = Kiid::random();
    cell.textbox.text.text.clear();
    cell.textbox.text.render_cache = None;
    cell
}

fn insert_row(table: &mut Table, row: usize, below: bool) -> Result<(), CommandError> {
    let columns = columns(table);
    let origin = position(table);
    let sources: Vec<TableCell> = (0..columns).map(|column| table.cells[row * columns + column].clone()).collect();
    let target = if below { row + 1 } else { row };
    for (column, source) in sources.iter().enumerate() {
        let mut cell = copy_cell(source);
        cell.textbox.layer = table.layer;
        table.cells.insert(target * columns + column, cell);
    }
    for after in (row + 1..table.row_count()).rev() {
        let height = table.row_height(after - 1);
        table.set_row_height(after, height);
    }
    set_position(table, origin);
    table.normalize();
    Ok(())
}

fn insert_column(table: &mut Table, column: usize, after: bool) -> Result<(), CommandError> {
    let rows = table.row_count();
    let origin = position(table);
    let sources: Vec<TableCell> = (0..rows).map(|row| table.cells[row * columns(table) + column].clone()).collect();
    table.col_count += 1;
    let columns = columns(table);
    let target = if after { column + 1 } else { column };
    for (row, source) in sources.iter().enumerate() {
        let mut cell = copy_cell(source);
        cell.textbox.layer = table.layer;
        table.cells.insert(row * columns + target, cell);
    }
    for later in (column + 1..columns).rev() {
        let width = table.col_width(later - 1);
        table.set_col_width(later, width);
    }
    set_position(table, origin);
    table.normalize();
    Ok(())
}

fn delete_lines(commit: &mut Commit, args: &Args, rows: bool) -> Result<(), CommandError> {
    let (table, selected) = selected_table(commit, args)?;
    let selected: BTreeSet<usize> = selected.into_iter().collect();
    let line_count = if rows { table.row_count() } else { columns(&table) };
    let columns = columns(&table);
    let line_of = |at: usize| if rows { at / columns } else { at % columns };
    let deleted: Vec<usize> = (0..line_count).filter(|&line| selected.iter().any(|&at| line_of(at) == line)).collect();
    if deleted.len() == line_count {
        return commit.remove(DocId::Board, table.uuid);
    }
    let mut edited = table.clone();
    let origin = position(&edited);
    let old_heights: Vec<i32> = (0..table.row_count()).map(|row| table.row_height(row)).collect();
    let old_widths: Vec<i32> = (0..columns).map(|column| table.col_width(column)).collect();
    let mut at = 0;
    edited.cells.retain(|_| {
        at += 1;
        !deleted.contains(&line_of(at - 1))
    });
    if rows {
        for row in 0..edited.row_count() {
            edited.set_row_height(row, old_heights.get(old_index(row, &deleted)).copied().unwrap_or(0));
        }
    } else {
        edited.col_count -= i32::try_from(deleted.len()).unwrap_or(0);
        for column in 0..self::columns(&edited) {
            edited.set_col_width(column, old_widths.get(old_index(column, &deleted)).copied().unwrap_or(0));
        }
    }
    set_position(&mut edited, origin);
    edited.normalize();
    replace_table(commit, edited)
}

pub(super) fn block_bounds(table: &Table, cells: &[usize]) -> (usize, usize, usize, usize, usize) {
    let (mut column_min, mut column_max, mut row_min, mut row_max, mut area) = (usize::MAX, 0, usize::MAX, 0, 0);
    for &at in cells {
        let (column, row) = (column_of(table, at), row_of(table, at));
        let (column_span, row_span) = (usize::try_from(table.cells[at].col_span).unwrap_or(0), usize::try_from(table.cells[at].row_span).unwrap_or(0));
        column_min = column_min.min(column);
        column_max = column_max.max(column + column_span);
        row_min = row_min.min(row);
        row_max = row_max.max(row + row_span);
        area += column_span * row_span;
    }
    (column_min, column_max, row_min, row_max, area)
}

fn merge_cells(table: &mut Table, cells: &[usize]) -> Result<(), CommandError> {
    let (column_min, column_max, row_min, row_max, area) = block_bounds(table, cells);
    if cells.len() < 2 || area != (column_max - column_min) * (row_max - row_min) {
        return Err(CommandError::Refused("Select two or more cells that fill a rectangle.".to_string()));
    }
    let columns = columns(table);
    let mut content = String::new();
    let mut extents = V2::new(0, 0);
    for row in row_min..row_max {
        extents.y += table.row_height(row);
        extents.x = 0;
        for column in column_min..column_max {
            extents.x += table.col_width(column);
            let cell = &mut table.cells[row * columns + column];
            if !cell.textbox.text.text.is_empty() {
                if !content.is_empty() {
                    content.push('\n');
                }
                content.push_str(&cell.textbox.text.text);
            }
            cell.col_span = 0;
            cell.row_span = 0;
            cell.textbox.text.text.clear();
            cell.textbox.text.render_cache = None;
        }
    }
    let top_left = &mut table.cells[row_min * columns + column_min];
    top_left.col_span = i32::try_from(column_max - column_min).unwrap_or(1);
    top_left.row_span = i32::try_from(row_max - row_min).unwrap_or(1);
    top_left.textbox.text.text = content;
    top_left.textbox.shape.end = top_left.textbox.shape.start + extents;
    table.normalize();
    Ok(())
}

fn unmerge_cells(table: &mut Table, cells: &[usize]) -> Result<(), CommandError> {
    if !cells.iter().any(|&at| table.cells[at].col_span > 1 || table.cells[at].row_span > 1) {
        return Err(CommandError::Refused("None of the selected cells is merged.".to_string()));
    }
    let columns = columns(table);
    for &at in cells {
        let (row, column) = (row_of(table, at), column_of(table, at));
        let (row_span, column_span) = (usize::try_from(table.cells[at].row_span).unwrap_or(0), usize::try_from(table.cells[at].col_span).unwrap_or(0));
        for target_row in row..row + row_span {
            for target_column in column..column + column_span {
                let extents = V2::new(table.col_width(target_column), table.row_height(target_row));
                let target = &mut table.cells[target_row * columns + target_column];
                target.col_span = 1;
                target.row_span = 1;
                target.textbox.shape.end = target.textbox.shape.start + extents;
            }
        }
    }
    table.normalize();
    Ok(())
}

fn export_table_csv(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (table, _) = selected_table(commit, args)?;
    let columns = columns(&table);
    let board = commit.design().pcb();
    let shown = |row: usize| (0..columns).map(|column| table_cell_shown_text(board, None, &table, row * columns + column, 0)).collect();
    let rows = (0..table.row_count()).map(shown).collect();
    save_csv(commit, args, rows)
}
