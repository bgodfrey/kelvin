use serde_json::json;

use crate::sch::items::Table;
use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::root_items;
use super::sch_import_tests::{call, project};
use super::Engine;

fn tables(engine: &Engine) -> Vec<Table> {
    root_items(engine)
        .into_iter()
        .filter_map(|item| if let SchItem::Table(table) = item { Some(table) } else { None })
        .collect()
}

fn table_with(name: &str, cells: &[String]) -> (Engine, Table) {
    let (_dir, mut engine) = project(name);
    engine
        .apply_batch(&[call("table.add", json!({ "document": "p.kicad_sch", "start": [0, 0], "end": [80_000_000, 12_000_000], "cells": cells }))])
        .unwrap();
    let table = tables(&engine).pop().unwrap();
    (engine, table)
}

fn lettered_table(name: &str) -> (Engine, Table) {
    table_with(name, &(0..16).map(|at| format!("c{at}")).collect::<Vec<_>>())
}

fn ids(table: &Table, cells: &[usize]) -> Vec<String> {
    cells.iter().map(|&at| table.cells[at].uuid.to_string()).collect()
}

fn run(engine: &mut Engine, command: &str, table: &Table, cells: &[usize]) -> Result<(), String> {
    engine.apply_batch(&[call(command, json!({ "ids": ids(table, cells) }))]).map(|_| ()).map_err(|error| error.to_string())
}

fn texts(table: &Table) -> Vec<String> {
    table.cells.iter().map(|cell| cell.text.text.clone()).collect()
}

#[test]
fn a_row_goes_above_the_topmost_and_below_the_bottommost_selected_cell_with_the_format_of_its_row_and_no_text() {
    let (mut engine, before) = lettered_table("sch-table-rows");
    assert_eq!((before.row_count(), before.column_count), (4, 4));
    run(&mut engine, "table.add_row_above", &before, &[9, 6]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.row_count(), 5);
    assert_eq!(&texts(&after)[..4], ["c0", "c1", "c2", "c3"]);
    assert!(texts(&after)[4..8].iter().all(String::is_empty));
    assert_eq!(&texts(&after)[8..12], ["c4", "c5", "c6", "c7"]);
    assert_eq!((0..5).map(|row| after.row_height(row)).collect::<Vec<_>>(), vec![before.row_height(0); 5]);
    assert_eq!(after.cells[0].start, before.cells[0].start);
    assert_eq!(after.cells[8].start.y, after.cells[4].start.y + before.row_height(1));
    assert_ne!(after.cells[4].uuid, before.cells[4].uuid);
    engine.undo().unwrap();
    assert_eq!(texts(&tables(&engine).pop().unwrap()), texts(&before));
    run(&mut engine, "table.add_row_below", &before, &[1, 6]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(&texts(&after)[4..8], ["c4", "c5", "c6", "c7"]);
    assert!(texts(&after)[8..12].iter().all(String::is_empty));
    assert_eq!(&texts(&after)[12..16], ["c8", "c9", "c10", "c11"]);
}

#[test]
fn a_column_goes_before_the_leftmost_and_after_the_rightmost_selected_cell() {
    let (mut engine, before) = lettered_table("sch-table-columns");
    run(&mut engine, "table.add_column_before", &before, &[6, 11]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.column_count, 5);
    assert_eq!(&texts(&after)[..5], ["c0", "c1", "", "c2", "c3"]);
    assert_eq!(&texts(&after)[5..10], ["c4", "c5", "", "c6", "c7"]);
    assert_eq!((0..5).map(|column| after.column_width(column)).collect::<Vec<_>>(), vec![before.column_width(0); 5]);
    engine.undo().unwrap();
    run(&mut engine, "table.add_column_after", &before, &[5, 2]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(&texts(&after)[..5], ["c0", "c1", "c2", "", "c3"]);
    assert_eq!(after.cells[0].start, before.cells[0].start);
}

#[test]
fn every_row_and_every_column_that_holds_a_selected_cell_is_deleted_and_the_last_ones_remove_the_table() {
    let (mut engine, before) = lettered_table("sch-table-delete");
    run(&mut engine, "table.delete_rows", &before, &[1, 9]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.row_count(), 2);
    assert_eq!(texts(&after), ["c4", "c5", "c6", "c7", "c12", "c13", "c14", "c15"]);
    engine.undo().unwrap();
    let restored = tables(&engine).pop().unwrap();
    run(&mut engine, "table.delete_columns", &restored, &[0, 6]).unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(after.column_count, 2);
    assert_eq!(&texts(&after)[..4], ["c1", "c3", "c5", "c7"]);
    assert_eq!(after.cells.len(), 8);
    engine.undo().unwrap();
    let table = tables(&engine).pop().unwrap();
    run(&mut engine, "table.delete_rows", &table, &[0, 4, 8, 12]).unwrap();
    assert!(tables(&engine).is_empty());
    engine.undo().unwrap();
    run(&mut engine, "table.delete_columns", &table, &[0, 1, 2, 3]).unwrap();
    assert!(tables(&engine).is_empty());
}

#[test]
fn a_block_of_cells_merges_with_its_texts_joined_and_unmerges_again() {
    let (mut engine, before) = lettered_table("sch-table-merge");
    run(&mut engine, "table.merge_cells", &before, &[0, 1, 4, 5]).unwrap();
    let merged = tables(&engine).pop().unwrap();
    assert_eq!(merged.cells[0].span, Some((2, 2)));
    assert_eq!(merged.cells[0].text.text, "c0\nc1\nc4\nc5");
    assert_eq!([1, 4, 5].map(|at| (merged.cells[at].span, merged.cells[at].text.text.is_empty())), [(Some((0, 0)), true); 3]);
    let (width, height) = (before.column_width(0) + before.column_width(1), before.row_height(0) + before.row_height(1));
    assert_eq!((merged.cells[0].end.x - merged.cells[0].start.x, merged.cells[0].end.y - merged.cells[0].start.y), (width, height));
    run(&mut engine, "table.unmerge_cells", &merged, &[0]).unwrap();
    let separate = tables(&engine).pop().unwrap();
    assert!(separate.cells.iter().all(|cell| cell.span == Some((1, 1))));
    let cell = &separate.cells[5];
    assert_eq!((cell.end.x - cell.start.x, cell.end.y - cell.start.y), (before.column_width(1), before.row_height(1)));
    assert_eq!(separate.cells[0].text.text, "c0\nc1\nc4\nc5");
}

#[test]
fn merge_and_unmerge_refuse_the_selections_that_kicad_does_not_offer_them_for() {
    let (mut engine, table) = lettered_table("sch-table-refused");
    for cells in [vec![0], vec![0, 1, 4]] {
        let error = run(&mut engine, "table.merge_cells", &table, &cells).unwrap_err();
        assert!(error.contains("fill a rectangle"), "{error}");
    }
    let error = run(&mut engine, "table.unmerge_cells", &table, &[0, 1]).unwrap_err();
    assert!(error.contains("is merged"), "{error}");
    let error = engine.apply_batch(&[call("table.add_row_above", json!({ "ids": [crate::kiid::Kiid::random().to_string()] }))]).unwrap_err().to_string();
    assert!(error.contains("select cells of a table"), "{error}");
}

#[test]
fn the_table_goes_to_a_csv_file_with_quotes_where_a_field_needs_them() {
    let directory = crate::test_ref::scratch("sch-table-csv");
    let mut cells: Vec<String> = (0..16).map(|at| format!("c{at}")).collect();
    cells[1] = "a,b".to_string();
    cells[2] = "say \"hi\"".to_string();
    cells[5] = "two\nlines".to_string();
    let (mut engine, table) = table_with("sch-table-csv", &cells);
    let path = directory.join("table");
    engine.apply_batch(&[call("table.export_csv", json!({ "ids": ids(&table, &[0]), "path": path.to_string_lossy() }))]).unwrap();
    let written = std::fs::read_to_string(directory.join("table.csv")).unwrap();
    let lines: Vec<&str> = written.split('\n').collect();
    assert_eq!(lines[0], "c0,\"a,b\",\"say \"\"hi\"\"\",c3");
    assert_eq!(lines[1], "c4,\"two");
    assert_eq!(lines[2], "lines\",c6,c7");
    assert_eq!(lines.len(), 6);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn edit_table_sets_the_cell_texts_and_the_lines_as_the_table_properties_dialog_does() {
    let (mut engine, before) = lettered_table("sch-table-edit");
    assert_eq!((before.border_stroke.width, before.stroke_external), (0, true));
    let cells: Vec<String> = (0..16).map(|at| format!("t{at}")).collect();
    engine
        .apply_batch(&[call("table.edit", json!({ "ids": ids(&before, &[5]), "cells": cells, "external_border": false, "header_border": false, "row_lines": true, "separators_width": 300_000, "separators_style": "dash", "border_color": "#ff0000" }))])
        .unwrap();
    let after = tables(&engine).pop().unwrap();
    assert_eq!(texts(&after)[..3], ["t0", "t1", "t2"]);
    assert_eq!((after.border_stroke.width, after.stroke_external, after.stroke_header_separator), (-1, false, false), "no border line is -1");
    assert_eq!((after.separators_stroke.width, after.separators_stroke.style, after.stroke_rows), (300_000, crate::sch::common::LineStyle::Dash, true));
    assert_eq!(after.border_stroke.color.r, 1.0);
    engine.undo().unwrap();
    assert_eq!(tables(&engine).pop().unwrap(), before);
    let error = engine.apply_batch(&[call("table.edit", json!({ "ids": ids(&before, &[0]), "cells": ["only one"] }))]).unwrap_err().to_string();
    assert!(error.contains("16 texts are needed"), "{error}");
    run(&mut engine, "table.merge_cells", &before, &[0, 1]).unwrap();
    let merged = tables(&engine).pop().unwrap();
    let cells: Vec<String> = (0..16).map(|at| format!("t{at}")).collect();
    engine.apply_batch(&[call("table.edit", json!({ "ids": ids(&merged, &[0]), "cells": cells }))]).unwrap();
    assert_eq!(texts(&tables(&engine).pop().unwrap())[..3], ["t0", "", "t2"], "a covered cell keeps no text");
}

#[test]
fn a_cross_reference_of_a_cell_is_stored_with_the_symbol_id_and_shown_with_the_reference_again() {
    let (_dir, mut engine) = project("sch-table-cross");
    engine
        .apply_batch(&[
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000] })),
            call("table.add", json!({ "document": "p.kicad_sch", "start": [60_000_000, 0], "end": [140_000_000, 12_000_000] })),
        ])
        .unwrap();
    let table = tables(&engine).pop().unwrap();
    let mut cells = vec![String::new(); table.cells.len()];
    let doc = engine.design().documents()[0];
    let reference = root_items(&engine).iter().find_map(|item| if let SchItem::Symbol(symbol) = item { Some(super::sch_create::shown_reference(engine.design(), doc, symbol)) } else { None }).unwrap();
    cells[0] = format!("v=${{{reference}:VALUE}}");
    engine.apply_batch(&[call("table.edit", json!({ "ids": ids(&table, &[0]), "cells": cells }))]).unwrap();
    let stored = texts(&tables(&engine).pop().unwrap())[0].clone();
    assert!(stored.starts_with("v=${/") && stored.ends_with(":VALUE}"), "{stored}");
    assert_eq!(super::sch_properties::convert_kiids_to_refs(engine.design(), &stored), format!("v=${{{reference}:VALUE}}"));
}

#[test]
fn a_covered_cell_that_holds_text_is_empty_in_the_saved_file_after_table_edit() {
    let (mut engine, before) = lettered_table("sch-table-saved");
    run(&mut engine, "table.merge_cells", &before, &[0, 1]).unwrap();
    engine.save().unwrap();
    let dir = std::env::temp_dir().join(format!("kelvin-import-sch-table-saved-{}", std::process::id()));
    let file = dir.join("p.kicad_sch");
    let written = std::fs::read_to_string(&file).unwrap();
    let marker = "(table_cell \"\"";
    let covered = written.find(marker).expect("the merge leaves the covered cell without text");
    std::fs::write(&file, format!("{}(table_cell \"stale\"{}", &written[..covered], &written[covered + marker.len()..])).unwrap();
    let mut engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    let merged = tables(&engine).pop().unwrap();
    assert_eq!(merged.cells[1].span, Some((0, 0)));
    assert_eq!(merged.cells[1].text.text, "stale");
    let cells: Vec<String> = (0..16).map(|at| format!("t{at}")).collect();
    engine.apply_batch(&[call("table.edit", json!({ "ids": ids(&merged, &[0]), "cells": cells }))]).unwrap();
    engine.save().unwrap();
    let saved = std::fs::read_to_string(&file).unwrap();
    let cells: Vec<&str> = saved.lines().filter(|line| line.trim_start().starts_with("(table_cell ")).collect();
    assert_eq!(cells.len(), 16);
    assert!(cells[0].contains("(table_cell \"t0\""), "{}", cells[0]);
    assert!(cells[1].contains("(table_cell \"\""), "{}", cells[1]);
    assert!(cells[2].contains("(table_cell \"t2\""), "{}", cells[2]);
    assert_eq!(saved.matches("rgb(").count() + saved.matches("stale").count(), 0);
}

#[test]
fn the_edge_handles_of_a_schematic_table_cell_set_the_width_of_its_column_and_the_height_of_its_row_and_undo_in_one_step() {
    let (mut engine, before) = lettered_table("sch-table-point");
    let cell = before.cells[5].uuid.to_string();
    let (start, end) = (before.cells[5].start, before.cells[5].end);
    let nm = |value: i32| i64::from(value) * 100;
    let listed = engine.query("sch_item.edit_points", &json!({ "id": cell })).unwrap();
    assert_eq!(listed["points"], json!([[nm(end.x), nm(end.y - (end.y - start.y) / 2)], [nm(end.x - (end.x - start.x) / 2), nm(end.y)]]));
    engine.apply_batch(&[call("sch_item.move_point", json!({ "id": cell, "point": 0, "to": [nm(end.x + 20_000), nm(end.y - (end.y - start.y) / 2)] }))]).unwrap();
    let wider = tables(&engine).pop().unwrap();
    assert_eq!(wider.column_width(1), before.column_width(1) + 20_000);
    assert_eq!(wider.row_height(1), before.row_height(1));
    assert_eq!(wider.cells[6].start.x, before.cells[6].start.x + 20_000);
    let moved = wider.cells[5].end;
    engine.apply_batch(&[call("sch_item.move_point", json!({ "id": cell, "point": 1, "to": [nm(moved.x - (moved.x - start.x) / 2), nm(moved.y - 10_000)] }))]).unwrap();
    let shorter = tables(&engine).pop().unwrap();
    assert_eq!(shorter.row_height(1), before.row_height(1) - 10_000);
    assert_eq!(shorter.cells[9].start.y, before.cells[9].start.y - 10_000);
    engine.undo().unwrap();
    assert_eq!(tables(&engine).pop().unwrap(), wider);
    engine.undo().unwrap();
    assert_eq!(tables(&engine).pop().unwrap(), before);
}
