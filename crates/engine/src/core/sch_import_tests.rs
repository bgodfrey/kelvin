use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::{root_items, write_sheet};
use super::{Call, Engine};

pub(super) fn call(command: &str, args: Value) -> Call {
    Call { command: command.to_string(), args }
}

pub(super) fn project(name: &str) -> (PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!("kelvin-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.kicad_pro"), "{}\n").unwrap();
    write_sheet(&dir.join("p.kicad_sch"), "eeeeeeee-0000-4000-8000-0000000000ff", "", "(sheet_instances (path \"/\" (page \"1\")))");
    let engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    (dir, engine)
}

pub(super) fn source_file(dir: &std::path::Path, engine: &mut Engine) -> PathBuf {
    engine
        .apply_batch(&[
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000] })),
            call("wire.add", json!({ "document": "p.kicad_sch", "points": [[25_400_000, 20_320_000], [12_700_000, 20_320_000]] })),
            call("label.add", json!({ "document": "p.kicad_sch", "text": "IN", "at": [12_700_000, 20_320_000] })),
        ])
        .unwrap();
    engine.save().unwrap();
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let source = other.join("src.kicad_sch");
    std::fs::copy(dir.join("p.kicad_sch"), &source).unwrap();
    source
}

pub(super) fn references(engine: &Engine) -> Vec<String> {
    let doc = engine.design().documents()[0];
    root_items(engine)
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(super::sch_create::shown_reference(engine.design(), doc, symbol)),
            _ => None,
        })
        .collect()
}

fn unique_ids(engine: &Engine) {
    let mut seen = BTreeSet::new();
    for doc in engine.design().documents().into_iter().filter(|doc| matches!(doc, super::design::DocId::Screen(_))) {
        for item in &engine.design().screen(doc).items {
            for id in super::sch_item::reader_ids(item) {
                assert!(seen.insert(id), "uuid {id} is held twice");
            }
        }
    }
}

#[test]
fn importing_a_sheet_asks_about_another_project_then_adds_the_items_in_a_group() {
    let (dir, mut engine) = project("contents");
    let source = source_file(&dir, &mut engine);
    let import = json!({ "document": "p.kicad_sch", "file": source.to_string_lossy(), "at": [50_800_000, 50_800_000] });
    let refused = engine.apply_batch(&[call("sheet.import", import.clone())]).unwrap_err();
    assert!(refused.error.to_string().starts_with("The selected file was created as part of a different project."), "{}", refused.error);

    let mut answered = import;
    answered["continue_load"] = json!(true);
    engine.apply_batch(&[call("sheet.import", answered)]).unwrap();
    let items = root_items(&engine);
    let group = items
        .iter()
        .find_map(|item| match item {
            SchItem::Group(group) => Some(group.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!((group.name.as_str(), group.design_block.is_none(), group.members.len()), ("src", true, 3));
    unique_ids(&engine);
    let mut refs = references(&engine);
    refs.sort();
    assert_eq!(refs, ["R1", "R2"]);
    let labels: Vec<crate::geom::V2> = items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some(label.text.pos),
            _ => None,
        })
        .collect();
    assert!(labels.contains(&crate::geom::V2::new(508_000, 508_000)), "the anchor, the label's point, lands on `at`: {labels:?}");

    let beside = dir.join("beside.kicad_sch");
    std::fs::copy(&source, &beside).unwrap();
    let keep = json!({ "document": "p.kicad_sch", "file": "beside.kicad_sch", "place_as_group": false, "keep_annotations": true });
    engine.apply_batch(&[call("sheet.import", keep)]).unwrap();
    let mut refs = references(&engine);
    refs.sort();
    assert_eq!(refs, ["R1", "R1", "R2"], "a file beside the project needs no answer, and kept references stay");
}

#[test]
fn a_sheet_drawn_from_a_file_copies_it_and_a_file_with_sheets_comes_with_its_sheets() {
    let (dir, mut engine) = project("draw");
    let source = source_file(&dir, &mut engine);
    let draw = json!({
        "document": "p.kicad_sch", "source": source.to_string_lossy(), "at": [101_600_000, 25_400_000], "size": [25_400_000, 12_700_000]
    });
    engine.apply_batch(&[call("sheet.add_from_file", draw.clone())]).unwrap();
    let root = engine.design().documents()[0];
    let sheets: Vec<crate::sch::sheet::Sheet> = engine.design().screen(root).sheets().cloned().collect();
    assert_eq!(sheets.iter().map(|sheet| (sheet.name(), sheet.file_name())).collect::<Vec<_>>(), [("src", "src.kicad_sch")]);
    assert_eq!(std::fs::read(dir.join("src.kicad_sch")).unwrap(), std::fs::read(&source).unwrap(), "the copy has the source's bytes");
    unique_ids(&engine);
    let child = engine.design().document("src.kicad_sch").unwrap();
    let child_refs: Vec<String> = engine
        .design()
        .screen(child)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(super::sch_create::shown_reference(engine.design(), child, symbol)),
            _ => None,
        })
        .collect();
    assert_eq!(child_refs, ["R2"]);
    let again = engine.apply_batch(&[call("sheet.add_from_file", draw)]).unwrap_err();
    assert_eq!(again.error.to_string(), "'src.kicad_sch' already exists.");

    engine.save().unwrap();
    let again = json!({
        "document": "p.kicad_sch", "source": dir.join("p.kicad_sch").to_string_lossy(), "file": "copy.kicad_sch",
        "at": [101_600_000, 50_800_000], "size": [25_400_000, 12_700_000]
    });
    engine.apply_batch(&[call("sheet.add_from_file", again)]).unwrap();
    unique_ids(&engine);
    assert_eq!(engine.design().schematic().hierarchy.len(), 4, "the root, src, copy and the src below copy");
    engine.save().unwrap();
    let reopened = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    assert_eq!(reopened.design().schematic().hierarchy.len(), 4);
}

fn file_with_a_sheet(name: &str) -> PathBuf {
    let (dir, mut engine) = project(name);
    let source = source_file(&dir, &mut engine);
    let draw = json!({
        "document": "p.kicad_sch", "source": source.to_string_lossy(), "at": [101_600_000, 25_400_000], "size": [25_400_000, 12_700_000]
    });
    engine.apply_batch(&[call("sheet.add_from_file", draw)]).unwrap();
    engine.save().unwrap();
    let top = source.with_file_name("top.kicad_sch");
    std::fs::copy(dir.join("p.kicad_sch"), &top).unwrap();
    top
}

#[test]
fn an_imported_sheet_with_sub_sheets_adds_the_sheet_and_loads_its_file_where_the_source_keeps_it() {
    let top = file_with_a_sheet("import-source");
    let (_target, mut engine) = project("import-target");
    let import = json!({ "document": "p.kicad_sch", "file": top.to_string_lossy(), "place_as_group": false, "continue_load": true });
    engine.apply_batch(&[call("sheet.import", import)]).unwrap();
    let root = engine.design().documents()[0];
    let sheets: Vec<crate::sch::sheet::Sheet> = engine.design().screen(root).sheets().cloned().collect();
    assert_eq!(sheets.len(), 1);
    assert!(sheets[0].file_name().starts_with("../") && sheets[0].file_name().ends_with("/other/src.kicad_sch"), "{}", sheets[0].file_name());
    unique_ids(&engine);
    let hierarchy = &engine.design().schematic().hierarchy;
    assert_eq!(hierarchy.len(), 2);
    assert_eq!(hierarchy.iter().map(|path| path.page_number.as_str()).collect::<BTreeSet<_>>().len(), 2);
}

#[test]
fn a_sheet_drawn_from_a_file_of_another_folder_takes_its_sub_sheets_from_there_with_a_relative_file_name_and_new_page_numbers() {
    let top = file_with_a_sheet("nested-source");
    let (target, mut engine) = project("nested-target");
    let draw = json!({
        "document": "p.kicad_sch", "source": top.to_string_lossy(), "at": [101_600_000, 25_400_000], "size": [25_400_000, 12_700_000]
    });
    engine.apply_batch(&[call("sheet.add_from_file", draw)]).unwrap();
    let root = engine.design().documents()[0];
    let sheets: Vec<crate::sch::sheet::Sheet> = engine.design().screen(root).sheets().cloned().collect();
    assert_eq!(sheets.iter().map(|sheet| sheet.file_name()).collect::<Vec<_>>(), ["top.kicad_sch"]);
    let inner = engine.design().document("top.kicad_sch").unwrap();
    let inner_sheets: Vec<crate::sch::sheet::Sheet> = engine.design().screen(inner).sheets().cloned().collect();
    let relative = inner_sheets[0].file_name().to_string();
    assert!(relative.starts_with("../") && relative.ends_with("/other/src.kicad_sch"), "{relative}");
    assert_eq!(engine.design().schematic().screens.iter().filter(|loaded| loaded.file.ends_with("other/src.kicad_sch")).count(), 1);
    unique_ids(&engine);
    let pages: Vec<String> = engine.design().schematic().hierarchy.iter().map(|path| path.page_number.clone()).collect();
    assert_eq!(pages.len(), 3);
    assert_eq!(pages.iter().collect::<BTreeSet<_>>().len(), 3, "each sheet has its own page number: {pages:?}");
    let leaf = engine.design().schematic().hierarchy.iter().find(|path| path.path.0.len() == 3).unwrap().clone();
    let symbol_screen = leaf.screen;
    let references: Vec<String> = engine
        .design()
        .schematic()
        .screens[symbol_screen]
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => symbol.instances.iter().find(|instance| instance.path == leaf.path).map(|instance| instance.reference.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(references.len(), 1, "the symbol has an instance on the new path");
    engine.save().unwrap();
    let reopened = Engine::open(&target.join("p.kicad_pro")).unwrap();
    assert_eq!(reopened.design().schematic().hierarchy.len(), 3);
    engine.undo().unwrap();
    assert_eq!(engine.design().schematic().hierarchy.len(), 1, "undo removes the sheet and its sub-sheets");
}

#[test]
fn repeat_copies_sheets_tables_and_groups_with_new_uuids() {
    let (_dir, mut engine) = project("repeat");
    engine
        .apply_batch(&[
            call("sheet.add", json!({ "document": "p.kicad_sch", "name": "S", "file": "s.kicad_sch", "at": [25_400_000, 25_400_000], "size": [25_400_000, 12_700_000] })),
            call("table.add", json!({ "document": "p.kicad_sch", "start": [76_200_000, 25_400_000], "end": [120_000_000, 40_000_000], "cells": ["a", "b"] })),
        ])
        .unwrap();
    let items = root_items(&engine);
    let sheet = items.iter().find(|item| matches!(item, SchItem::Sheet(_))).unwrap().uuid();
    let table = items.iter().find(|item| matches!(item, SchItem::Table(_))).unwrap().uuid();
    engine.apply_batch(&[call("sheet_pin.add", json!({ "sheet": sheet.to_string(), "name": "P" }))]).unwrap_or_else(|_| panic!("a sheet pin"));
    engine.apply_batch(&[call("item.repeat", json!({ "ids": [sheet.to_string(), table.to_string()] }))]).unwrap();
    let items = root_items(&engine);
    let sheets: Vec<&crate::sch::sheet::Sheet> = items
        .iter()
        .filter_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .collect();
    assert_eq!(sheets.len(), 2);
    assert_eq!(sheets[1].file_name(), "s.kicad_sch");
    assert_eq!(sheets[1].position, crate::geom::V2::new(254_000, 254_000 + 25_400));
    assert_eq!(engine.design().schematic().hierarchy.len(), 3, "the copy is a second path to the same file");
    assert_eq!(items.iter().filter(|item| matches!(item, SchItem::Table(_))).count(), 2);
    unique_ids(&engine);

    write_sheet(
        &_dir.join("g.kicad_sch"),
        "eeeeeeee-0000-4000-8000-0000000000fe",
        "",
        "(label \"G\" (at 10.16 10.16 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"eeeeeeee-0000-4000-8000-000000000011\")) (sheet_instances (path \"/\" (page \"1\")))",
    );
    engine.apply_batch(&[call("sheet.import", json!({ "document": "p.kicad_sch", "file": "g.kicad_sch" }))]).unwrap();
    let group = root_items(&engine)
        .iter()
        .find_map(|item| match item {
            SchItem::Group(group) => Some(group.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(group.name, "g");
    engine.apply_batch(&[call("item.repeat", json!({ "ids": [group.uuid.to_string()] }))]).unwrap();
    let groups: Vec<crate::sch::items::Group> = root_items(&engine)
        .iter()
        .filter_map(|item| match item {
            SchItem::Group(group) => Some(group.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(groups.len(), 2);
    assert_ne!(groups[1].uuid, group.uuid);
    assert_eq!(groups[1].members.len(), group.members.len());
    assert!(groups[1].members.iter().all(|member| !group.members.contains(member)), "the copy holds new members");
    unique_ids(&engine);
}

#[test]
fn copy_as_text_of_a_label_resolves_the_net_tokens_with_the_connections_of_the_schematic() {
    let (_dir, mut engine) = project("text-net");
    engine
        .apply_batch(&[
            call("wire.add", json!({ "document": "p.kicad_sch", "points": [[25_400_000, 25_400_000], [50_800_000, 25_400_000]] })),
            call("label.add", json!({ "document": "p.kicad_sch", "text": "SIG", "at": [25_400_000, 25_400_000] })),
            call("label.add", json!({ "document": "p.kicad_sch", "text": "in ${NET_NAME} ${SHORT_NET_NAME}", "at": [50_800_000, 25_400_000] })),
        ])
        .unwrap();
    let shown = root_items(&engine).iter().find_map(|item| match item {
        SchItem::Label(label) if label.text.text.contains("${") => Some(label.uuid.to_string()),
        _ => None,
    });
    let text = engine.query("clipboard.copy_as_text", &json!({ "ids": [shown.unwrap()] })).unwrap();
    assert_eq!(text["text"], json!("in /SIG SIG"));
}

#[test]
fn drawing_a_sheet_loads_an_existing_file_and_takes_the_typed_page_number() {
    let (dir, mut engine) = project("draw-existing");
    write_sheet(
        &dir.join("g.kicad_sch"),
        "eeeeeeee-0000-4000-8000-0000000000fe",
        "",
        "(label \"G\" (at 10.16 10.16 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"eeeeeeee-0000-4000-8000-000000000011\")) (sheet_instances (path \"/\" (page \"1\")))",
    );
    let args = |page: &str| json!({ "document": "p.kicad_sch", "name": "G", "file": "g.kicad_sch", "page": page, "at": [25_400_000, 25_400_000], "size": [25_400_000, 12_700_000] });
    let refused = engine.apply_batch(&[call("sheet.add", args("7-A"))]).unwrap_err();
    assert!(refused.error.to_string().contains("not a letter or a digit"), "{}", refused.error);
    engine.apply_batch(&[call("sheet.add", args("7A"))]).unwrap();
    let design = engine.design();
    assert_eq!(design.schematic().hierarchy.len(), 2);
    let sheet = root_items(&engine).into_iter().find_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet) } else { None }).unwrap();
    assert_eq!(sheet.instances[0].page_number, "7A");
    let loaded = design.schematic().screens.iter().find(|screen| screen.file.ends_with("g.kicad_sch")).expect("the file is a screen of the schematic");
    assert!(loaded.screen.items.iter().any(|item| matches!(item, SchItem::Label(_))), "the labels of the file are the contents of the sheet");
    unique_ids(&engine);
}
