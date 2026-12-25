// Port of KiCad 10.0.8 include/tool/edit_table_tool_base.h (doAddRowAbove, doAddRowBelow, doAddColumnBefore, doAddColumnAfter, doDeleteRows, doDeleteColumns, doMergeCells, doUnmergeCells) and eeschema/tools/sch_edit_table_tool.cpp (ExportTableToCSV, copyCell).

use crate::core::FileArg;
use crate::core::Effect;
use std::collections::BTreeSet;

use crate::geom::V2;
use crate::design_block::FileOp;
use crate::kiid::Kiid;
use crate::sch::items::Table;
use crate::sch::screen::SchItem;
use crate::sch::text::TextBox;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::sch_edit::Work;
use super::sch_item::move_text_box;
use super::CommandError;

const CELLS: ArgDef = ArgDef::new("ids", ArgKind::Ids, "The selected table cells; they must belong to one table.");

pub(super) const ADD_ROW_ABOVE: CommandDef = CommandDef {
    name: "table.add_row_above",
    effects: &[],
    title: "Add Row Above",
    description: "Inserts a row above the topmost selected cell of a schematic table, as KiCad's Add Row Above does. The new \
                  cells copy the format of the cells of that row and have no text; the rows below keep their heights.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addRowAbove"],
    run: |commit, args| change(commit, args, |table, cells| insert_row(table, top_row(table, cells), false)),
};

pub(super) const ADD_ROW_BELOW: CommandDef = CommandDef {
    name: "table.add_row_below",
    effects: &[],
    title: "Add Row Below",
    description: "Inserts a row below the bottommost selected cell of a schematic table, as KiCad's Add Row Below does. The \
                  new cells copy the format of the cells of that row and have no text.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addRowBelow"],
    run: |commit, args| change(commit, args, |table, cells| insert_row(table, bottom_row(table, cells), true)),
};

pub(super) const ADD_COLUMN_BEFORE: CommandDef = CommandDef {
    name: "table.add_column_before",
    effects: &[],
    title: "Add Column Before",
    description: "Inserts a column before the leftmost selected cell of a schematic table, as KiCad's Add Column Before \
                  does. The new cells copy the format of the cells of that column and have no text.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addColBefore"],
    run: |commit, args| change(commit, args, |table, cells| insert_column(table, left_column(table, cells), false)),
};

pub(super) const ADD_COLUMN_AFTER: CommandDef = CommandDef {
    name: "table.add_column_after",
    effects: &[],
    title: "Add Column After",
    description: "Inserts a column after the rightmost selected cell of a schematic table, as KiCad's Add Column After \
                  does. The new cells copy the format of the cells of that column and have no text.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.addColAfter"],
    run: |commit, args| change(commit, args, |table, cells| insert_column(table, right_column(table, cells), true)),
};

pub(super) const DELETE_ROWS: CommandDef = CommandDef {
    name: "table.delete_rows",
    effects: &[],
    title: "Delete Rows",
    description: "Deletes every row of a schematic table that holds a selected cell. When every row is deleted, the table goes too.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.deleteRows"],
    run: |commit, args| delete_lines(commit, args, true),
};

pub(super) const DELETE_COLUMNS: CommandDef = CommandDef {
    name: "table.delete_columns",
    effects: &[],
    title: "Delete Columns",
    description: "Deletes every column of a schematic table that holds a selected cell. When every column is deleted, the table goes too.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.deleteColumns"],
    run: |commit, args| delete_lines(commit, args, false),
};

pub(super) const MERGE_CELLS: CommandDef = CommandDef {
    name: "table.merge_cells",
    effects: &[],
    title: "Merge Cells",
    description: "Turns the selected cells of a schematic table into one cell, as KiCad's Merge Cells does: the texts join \
                  with a line break in the top left cell, which spans the block. KiCad offers the action only when two or \
                  more cells form a full rectangle; the command refuses any other selection.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.mergeCells"],
    run: |commit, args| change(commit, args, merge_cells),
};

pub(super) const UNMERGE_CELLS: CommandDef = CommandDef {
    name: "table.unmerge_cells",
    effects: &[],
    title: "Unmerge Cells",
    description: "Turns the merged cells of the selection of a schematic table back into separate cells, as KiCad's Unmerge \
                  Cells does. KiCad offers the action only when a selected cell is merged; the command refuses any other \
                  selection.",
    args: &[CELLS.required()],
    kicad_actions: &["common.TableEditor.unmergeCell"],
    run: |commit, args| change(commit, args, unmerge_cells),
};

pub(super) const EXPORT_TABLE_CSV: CommandDef = CommandDef {
    name: "table.export_csv",
    effects: &[Effect::StagesFiles, Effect::ExportsCsv],
    title: "Export Table to CSV",
    description: "Writes the shown text of every cell of a schematic table, row by row, to a CSV file, as KiCad's Export \
                  Table to CSV does: a text variable is resolved on the sheet of the table, and a field with a comma, a \
                  quote or a line break is wrapped in quotes with each quote doubled. The extension .csv is added when \
                  the path lacks it.",
    args: &[CELLS.required(), ArgDef::new("path", ArgKind::Text, "The file to write.").file(FileArg::Path).required()],
    kicad_actions: &["common.TableEditor.exportTableCSV"],
    run: export_table_csv,
};

pub(super) fn selected_table(commit: &Commit, args: &Args) -> Result<(DocId, Table, Vec<usize>), CommandError> {
    let design = commit.design();
    let ids = args.ids("ids");
    let not_cells = || CommandError::bad_argument("ids", "select cells of a table");
    let Some(Err(CommandError::InsideItem { parent, .. })) = ids.first().map(|id| design.find_one(*id)) else { return Err(not_cells()) };
    let (doc @ DocId::Screen(_), _) = design.find_one(parent)? else { return Err(not_cells()) };
    let Some(SchItem::Table(table)) = design.sch_item(doc, parent) else { return Err(not_cells()) };
    let mut cells = Vec::new();
    for id in ids {
        let Some(at) = table.cells.iter().position(|cell| cell.uuid == *id) else {
            return Err(CommandError::argument("ids", format!("{id} is not a cell of the table that the other cells belong to")));
        };
        cells.push(at);
    }
    Ok((doc, table.clone(), cells))
}

fn change(commit: &mut Commit, args: &Args, edit: impl FnOnce(&mut Table, &[usize]) -> Result<(), CommandError>) -> Result<(), CommandError> {
    let (doc, table, cells) = selected_table(commit, args)?;
    let mut edited = table;
    edit(&mut edited, &cells)?;
    replace_table(commit, doc, edited)
}

fn replace_table(commit: &mut Commit, doc: DocId, table: Table) -> Result<(), CommandError> {
    commit.modify(doc, table.uuid, |item| *item = Item::Sch(SchItem::Table(table)))
}

fn columns(table: &Table) -> usize {
    usize::try_from(table.column_count).unwrap_or(0)
}

fn column_of(table: &Table, at: usize) -> usize {
    at % columns(table)
}

fn row_of(table: &Table, at: usize) -> usize {
    at / columns(table)
}

fn rows(table: &Table) -> usize {
    usize::try_from(table.row_count()).unwrap_or(0)
}

fn width(table: &Table, column: usize) -> i32 {
    table.column_width(column as i32)
}

fn height(table: &Table, row: usize) -> i32 {
    table.row_height(row as i32)
}

fn span(cell: &TextBox) -> (usize, usize) {
    let (columns, rows) = cell.span.unwrap_or((1, 1));
    (usize::try_from(columns).unwrap_or(0), usize::try_from(rows).unwrap_or(0))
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

fn position(table: &Table) -> V2 {
    table.cells.first().map_or(V2::ZERO, |cell| cell.start)
}

fn set_position(table: &mut Table, wanted: V2) {
    let delta = wanted - position(table);
    for cell in &mut table.cells {
        move_text_box(cell, delta);
    }
}

fn copy_cell(source: &TextBox) -> TextBox {
    let mut cell = source.clone();
    cell.uuid = Kiid::random();
    cell.text.text.clear();
    cell
}

fn set_row_height(table: &mut Table, row: usize, height: i32) {
    table.row_heights.insert(row as i32, height);
}

fn set_column_width(table: &mut Table, column: usize, width: i32) {
    table.column_widths.insert(column as i32, width);
}

fn insert_row(table: &mut Table, row: usize, below: bool) -> Result<(), CommandError> {
    let columns = columns(table);
    let origin = position(table);
    let sources: Vec<TextBox> = (0..columns).map(|column| table.cells[row * columns + column].clone()).collect();
    let target = if below { row + 1 } else { row };
    for (column, source) in sources.iter().enumerate() {
        table.cells.insert(target * columns + column, copy_cell(source));
    }
    for after in (row + 1..rows(table)).rev() {
        let above = height(table, after - 1);
        set_row_height(table, after, above);
    }
    set_position(table, origin);
    table.normalize();
    Ok(())
}

fn insert_column(table: &mut Table, column: usize, after: bool) -> Result<(), CommandError> {
    let origin = position(table);
    let old_columns = columns(table);
    let sources: Vec<TextBox> = (0..rows(table)).map(|row| table.cells[row * old_columns + column].clone()).collect();
    table.column_count += 1;
    let columns = columns(table);
    let target = if after { column + 1 } else { column };
    for (row, source) in sources.iter().enumerate() {
        table.cells.insert(row * columns + target, copy_cell(source));
    }
    for later in (column + 1..columns).rev() {
        let before = width(table, later - 1);
        set_column_width(table, later, before);
    }
    set_position(table, origin);
    table.normalize();
    Ok(())
}

pub(super) fn old_index(line: usize, deleted: &[usize]) -> usize {
    let mut old = line;
    for &gone in deleted {
        if gone <= old {
            old += 1;
        }
    }
    old
}

fn delete_lines(commit: &mut Commit, args: &Args, by_row: bool) -> Result<(), CommandError> {
    let (doc, table, selected) = selected_table(commit, args)?;
    let selected: BTreeSet<usize> = selected.into_iter().collect();
    let columns = columns(&table);
    let line_count = if by_row { rows(&table) } else { columns };
    let line_of = |at: usize| if by_row { at / columns } else { at % columns };
    let deleted: Vec<usize> = (0..line_count).filter(|&line| selected.iter().any(|&at| line_of(at) == line)).collect();
    if deleted.len() == line_count {
        return commit.remove(doc, table.uuid);
    }
    let mut edited = table.clone();
    let origin = position(&edited);
    let mut at = 0;
    edited.cells.retain(|_| {
        at += 1;
        !deleted.contains(&line_of(at - 1))
    });
    if by_row {
        for row in 0..rows(&edited) {
            let kept = table.row_heights.get(&(old_index(row, &deleted) as i32)).copied().unwrap_or(0);
            set_row_height(&mut edited, row, kept);
        }
    } else {
        edited.column_count -= deleted.len() as i32;
        for column in 0..self::columns(&edited) {
            let kept = table.column_widths.get(&(old_index(column, &deleted) as i32)).copied().unwrap_or(0);
            set_column_width(&mut edited, column, kept);
        }
    }
    set_position(&mut edited, origin);
    edited.normalize();
    replace_table(commit, doc, edited)
}

fn block_bounds(table: &Table, cells: &[usize]) -> (usize, usize, usize, usize, usize) {
    let (mut column_min, mut column_max, mut row_min, mut row_max, mut area) = (usize::MAX, 0, usize::MAX, 0, 0);
    for &at in cells {
        let (column, row) = (column_of(table, at), row_of(table, at));
        let (column_span, row_span) = span(&table.cells[at]);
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
        extents.y += height(table, row);
        extents.x = 0;
        for column in column_min..column_max {
            extents.x += width(table, column);
            let cell = &mut table.cells[row * columns + column];
            if !cell.text.text.is_empty() {
                if !content.is_empty() {
                    content.push('\n');
                }
                content.push_str(&cell.text.text);
            }
            cell.span = Some((0, 0));
            cell.text.text.clear();
        }
    }
    let top_left = &mut table.cells[row_min * columns + column_min];
    top_left.span = Some(((column_max - column_min) as i32, (row_max - row_min) as i32));
    top_left.text.text = content;
    top_left.end = top_left.start + extents;
    table.normalize();
    Ok(())
}

fn unmerge_cells(table: &mut Table, cells: &[usize]) -> Result<(), CommandError> {
    if !cells.iter().any(|&at| span(&table.cells[at]).0 > 1 || span(&table.cells[at]).1 > 1) {
        return Err(CommandError::Refused("None of the selected cells is merged.".to_string()));
    }
    let columns = columns(table);
    for &at in cells {
        let (row, column) = (row_of(table, at), column_of(table, at));
        let (column_span, row_span) = span(&table.cells[at]);
        for target_row in row..row + row_span {
            for target_column in column..column + column_span {
                let extents = V2::new(width(table, target_column), height(table, target_row));
                let target = &mut table.cells[target_row * columns + target_column];
                target.span = Some((1, 1));
                target.end = target.start + extents;
            }
        }
    }
    table.normalize();
    Ok(())
}

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_string() }
}

pub(super) fn save_csv(commit: &mut Commit, args: &Args, rows: Vec<Vec<String>>) -> Result<(), CommandError> {
    let mut text = String::new();
    for row in rows {
        let fields: Vec<String> = row.iter().map(|field| csv_field(field)).collect();
        text.push_str(&fields.join(","));
        text.push('\n');
    }
    let mut path = args.text("path").to_string();
    if !path.to_lowercase().ends_with(".csv") {
        path.push_str(".csv");
    }
    if std::path::Path::new(&path).parent().is_some_and(|folder| !folder.as_os_str().is_empty() && !folder.is_dir()) {
        return Err(CommandError::Refused(format!("Failed to open file: {path}")));
    }
    commit.stage_files(vec![FileOp::Write { path: path.into(), text }]);
    Ok(())
}

fn export_table_csv(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, table, _) = selected_table(commit, args)?;
    let columns = columns(&table);
    let work = Work::new(commit.design(), doc);
    let rows = table.cells.chunks(columns).map(|row| row.iter().map(|cell| work.text(&cell.text.text)).collect()).collect();
    save_csv(commit, args, rows)
}
