use serde_json::json;

use crate::pcb::item::Drawing;
use crate::pcb::table::Table;

use super::pcb_tests::{board, call, footprint};

fn tables(engine: &super::Engine) -> Vec<Table> {
    engine.design().pcb().drawings.iter().filter_map(|drawing| if let Drawing::Table(table) = drawing { Some(crate::pcb::table::Table::clone(table)) } else { None }).collect()
}

fn lettered_table(name: &str) -> (super::Engine, Table) {
    let mut engine = board(name, &footprint(""));
    engine.apply_batch(&[call("board.add_table", json!({ "layer": "F.SilkS", "start": [0, 0], "end": [60_000_000, 12_000_000] }))]).unwrap();
    let table = tables(&engine).pop().unwrap();
    let cells: Vec<String> = (0..table.cells.len()).map(|at| format!("c{at}")).collect();
    engine.apply_batch(&[call("board.edit_table", json!({ "id": table.uuid.to_string(), "cells": cells }))]).unwrap();
    let table = tables(&engine).pop().unwrap();
    (engine, table)
}

fn ids(table: &Table, cells: &[usize]) -> Vec<String> {
    cells.iter().map(|&at| table.cells[at].textbox.uuid.to_string()).collect()
}

fn run(engine: &mut super::Engine, command: &str, table: &Table, cells: &[usize]) -> Result<(), String> {
    engine.apply_batch(&[call(command, json!({ "ids": ids(table, cells) }))]).map(|_| ()).map_err(|error| error.to_string())
}

fn texts(table: &Table) -> Vec<String> {
    table.cells.iter().map(|cell| cell.textbox.text.text.clone()).collect()
}

fn corner(table: &Table) -> (i32, i32) {
    let start = table.cells[0].textbox.shape.start;
    (start.x, start.y)
}

#[test]
fn table_insert_row_cases() {
    let cases: [(&str, fn()); 2] = [("a_row_goes_above_the_topmost_selected_cell_with_the_format_of_its_row_and_no_text", || {
                let (mut engine, before) = lettered_table("table-row-above");
                assert_eq!((before.row_count(), before.col_count), (4, 4));
                run(&mut engine, "board.table_add_row_above", &before, &[9, 6]).unwrap();
                let after = tables(&engine).pop().unwrap();
                assert_eq!(after.row_count(), 5);
                assert_eq!(&texts(&after)[..4], ["c0", "c1", "c2", "c3"]);
                assert!(texts(&after)[4..8].iter().all(String::is_empty));
                assert_eq!(&texts(&after)[8..12], ["c4", "c5", "c6", "c7"]);
                assert_eq!((0..5).map(|row| after.row_height(row)).collect::<Vec<_>>(), vec![before.row_height(0); 5]);
                assert_eq!(corner(&after), corner(&before));
                assert_eq!(after.cells[8].textbox.shape.start.y, after.cells[4].textbox.shape.start.y + before.row_height(1));
                assert_ne!(after.cells[4].textbox.uuid, before.cells[4].textbox.uuid);
                engine.undo().unwrap();
                assert_eq!(texts(&tables(&engine).pop().unwrap()), texts(&before));
                        }),
        ("a_row_goes_below_the_bottommost_selected_cell", || {
                let (mut engine, before) = lettered_table("table-row-below");
                run(&mut engine, "board.table_add_row_below", &before, &[1, 6]).unwrap();
                let after = tables(&engine).pop().unwrap();
                assert_eq!(after.row_count(), 5);
                assert_eq!(&texts(&after)[4..8], ["c4", "c5", "c6", "c7"]);
                assert!(texts(&after)[8..12].iter().all(String::is_empty));
                assert_eq!(&texts(&after)[12..16], ["c8", "c9", "c10", "c11"]);
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}


#[test]
fn a_column_goes_before_the_leftmost_and_after_the_rightmost_selected_cell() {
    let (mut engine, before) = lettered_table("table-columns");
    run(&mut engine, "board.table_add_column_before", &before, &[6, 11]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.col_count, 5);
    assert_eq!(&texts(&after)[..5], ["c0", "c1", "", "c2", "c3"]);
    assert_eq!(&texts(&after)[5..10], ["c4", "c5", "", "c6", "c7"]);
    assert_eq!((0..5).map(|column| after.col_width(column)).collect::<Vec<_>>(), vec![before.col_width(0); 5]);
    let (mut engine, before) = lettered_table("table-columns-after");
    run(&mut engine, "board.table_add_column_after", &before, &[5, 2]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.col_count, 5);
    assert_eq!(&texts(&after)[..5], ["c0", "c1", "c2", "", "c3"]);
    assert_eq!(corner(&after), corner(&before));
}

#[test]
fn every_row_and_every_column_that_holds_a_selected_cell_is_deleted_and_the_last_ones_remove_the_table() {
    let (mut engine, before) = lettered_table("table-delete");
    run(&mut engine, "board.table_delete_rows", &before, &[1, 9]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.row_count(), 2);
    assert_eq!(texts(&after), ["c4", "c5", "c6", "c7", "c12", "c13", "c14", "c15"]);
    engine.undo().unwrap();
    let restored = tables(&engine).pop().unwrap();
    run(&mut engine, "board.table_delete_columns", &restored, &[0, 6]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.col_count, 2);
    assert_eq!(&texts(&after)[..4], ["c1", "c3", "c5", "c7"]);
    assert_eq!(after.cells.len(), 8);
    engine.undo().unwrap();
    let table = tables(&engine).pop().unwrap();
    run(&mut engine, "board.table_delete_rows", &table, &[0, 4, 8, 12]).unwrap();
    assert!(tables(&engine).is_empty());
    engine.undo().unwrap();
    run(&mut engine, "board.table_delete_columns", &table, &[0, 1, 2, 3]).unwrap();
    assert!(tables(&engine).is_empty());
}

#[test]
fn a_block_of_cells_merges_with_its_texts_joined_and_unmerges_again() {
    let (mut engine, before) = lettered_table("table-merge");
    run(&mut engine, "board.table_merge_cells", &before, &[0, 1, 4, 5]).unwrap();
    let merged = tables(&engine).pop().unwrap();
    assert_eq!((merged.cells[0].col_span, merged.cells[0].row_span), (2, 2));
    assert_eq!(merged.cells[0].textbox.text.text, "c0\nc1\nc4\nc5");
    assert_eq!([1, 4, 5].map(|at| (merged.cells[at].col_span, merged.cells[at].row_span, merged.cells[at].textbox.text.text.is_empty())), [(0, 0, true); 3]);
    let width = before.col_width(0) + before.col_width(1);
    let height = before.row_height(0) + before.row_height(1);
    let shape = &merged.cells[0].textbox.shape;
    assert_eq!((shape.end.x - shape.start.x, shape.end.y - shape.start.y), (width, height));
    run(&mut engine, "board.table_unmerge_cells", &merged, &[0]).unwrap();
    let separate = tables(&engine).pop().unwrap();
    assert!(separate.cells.iter().all(|cell| (cell.col_span, cell.row_span) == (1, 1)));
    let shape = &separate.cells[5].textbox.shape;
    assert_eq!((shape.end.x - shape.start.x, shape.end.y - shape.start.y), (before.col_width(1), before.row_height(1)));
    assert_eq!(separate.cells[0].textbox.text.text, "c0\nc1\nc4\nc5");
}

#[test]
fn merge_and_unmerge_refuse_the_selections_that_kicad_does_not_offer_them_for() {
    let (mut engine, table) = lettered_table("table-merge-refused");
    for cells in [vec![0], vec![0, 1, 4]] {
        let error = run(&mut engine, "board.table_merge_cells", &table, &cells).unwrap_err();
        assert!(error.contains("fill a rectangle"), "{error}");
    }
    let error = run(&mut engine, "board.table_unmerge_cells", &table, &[0, 1]).unwrap_err();
    assert!(error.contains("is merged"), "{error}");
    let error = engine.apply_batch(&[call("board.table_add_row_above", json!({ "ids": [crate::kiid::Kiid::random().to_string()] }))]).unwrap_err().to_string();
    assert!(error.contains("select cells of a table"), "{error}");
}

#[test]
fn the_table_goes_to_a_csv_file_with_quotes_where_a_field_needs_them() {
    let (mut engine, table) = lettered_table("table-csv");
    let mut cells: Vec<String> = texts(&table);
    cells[1] = "a,b".to_string();
    cells[2] = "say \"hi\"".to_string();
    cells[5] = "two\nlines".to_string();
    engine.apply_batch(&[call("board.edit_table", json!({ "id": table.uuid.to_string(), "cells": cells }))]).unwrap();
    let table = tables(&engine).pop().unwrap();
    let directory = crate::test_ref::scratch("table-csv");
    let path = directory.join("table");
    engine.apply_batch(&[call("board.export_table_csv", json!({ "ids": ids(&table, &[0]), "path": path.to_string_lossy() }))]).unwrap();
    let written = std::fs::read_to_string(directory.join("table.csv")).unwrap();
    let lines: Vec<&str> = written.split('\n').collect();
    assert_eq!(lines[0], "c0,\"a,b\",\"say \"\"hi\"\"\",c3");
    assert_eq!(lines[1], "c4,\"two");
    assert_eq!(lines[2], "lines\",c6,c7");
    assert_eq!(lines.len(), 6);
    std::fs::remove_dir_all(&directory).unwrap();
}
