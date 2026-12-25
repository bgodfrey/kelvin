use std::path::{Path, PathBuf};

use serde_json::json;

use crate::geom::V2;
use crate::pcb::footprint::Footprint;

use super::super::{Call, DocId, Engine};

mod library_copy;
mod package;
mod pad_commands;

pub(super) const R: &str = "(footprint \"R\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
     (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000001\") \
     (effects (font (size 1 1) (thickness 0.15)))) \
     (property \"Value\" \"R\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000002\") \
     (effects (font (size 1 1) (thickness 0.15)))) \
     (attr smd) \
     (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000003\")) \
     (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000004\")))";
const REFERENCE: &str = "dddddddd-0000-4000-8000-000000000001";
const PAD_1: &str = "dddddddd-0000-4000-8000-000000000003";
const PAD_2: &str = "dddddddd-0000-4000-8000-000000000004";

fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.to_string(), args }
}

fn project(name: &str) -> (Engine, PathBuf) {
    project_with(name, R)
}

pub(in crate::core) fn write_library_project(dir: &Path, footprint_text: &str) {
    std::fs::create_dir_all(dir.join("test.pretty")).unwrap();
    std::fs::write(dir.join("p.kicad_pro"), "{}").unwrap();
    std::fs::write(
        dir.join("fp-lib-table"),
        "(fp_lib_table (version 7) (lib (name \"Test\") (type \"KiCad\") (uri \"${KIPRJMOD}/test.pretty\") (options \"\") (descr \"\")))",
    )
    .unwrap();
    std::fs::write(dir.join("test.pretty").join("R.kicad_mod"), footprint_text).unwrap();
}

fn project_with(name: &str, footprint_text: &str) -> (Engine, PathBuf) {
    let dir = crate::test_ref::scratch(&format!("fp-edit-{name}"));
    write_library_project(&dir, footprint_text);
    let engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    (engine, dir.join("test.pretty"))
}

fn apply(engine: &mut Engine, command: &str, args: serde_json::Value) {
    engine.apply_batch(&[call(command, args)]).unwrap_or_else(|error| panic!("{command}: {error:?}"));
}

fn refused(engine: &mut Engine, command: &str, args: serde_json::Value) -> String {
    format!("{:?}", engine.apply_batch(&[call(command, args)]).expect_err(command))
}

fn doc(engine: &Engine, name: &str) -> DocId {
    engine.design().document(name).unwrap()
}

fn footprint<'a>(engine: &'a Engine, name: &str) -> &'a Footprint {
    engine.design().footprint(doc(engine, name))
}

fn read(path: &Path) -> Footprint {
    crate::pcb::parse_footprint(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn edit_place_pads_save_and_undo() {
    let (mut engine, library) = project("place");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let opened = engine.design().render(doc(&engine, "Test:R"));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 3_000_000] }));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 5_000_000] }));
    let numbers: Vec<&str> = footprint(&engine, "Test:R").pads.iter().map(|pad| pad.number.as_str()).collect();
    assert_eq!(numbers, ["1", "2", "3", "4"]);
    let placed = &footprint(&engine, "Test:R").pads[2];
    assert_eq!((placed.pos, placed.size(crate::pcb::layer::F_CU)), (V2::new(0, 3_000_000), V2::new(2_540_000, 1_270_000)));
    let edited = engine.design().render(doc(&engine, "Test:R"));
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(doc(&engine, "Test:R")), opened);
    engine.redo().unwrap();
    engine.redo().unwrap();
    assert_eq!(engine.design().render(doc(&engine, "Test:R")), edited);
    let written = engine.save().unwrap();
    assert_eq!(written, [library.join("R.kicad_mod")]);
    assert_eq!(read(&library.join("R.kicad_mod")).pads.len(), 4);
    assert!(engine.save().unwrap().is_empty());
}

#[test]
fn library_operations_write_only_on_save() {
    let (mut engine, library) = project("library");
    apply(&mut engine, "footprint.new", json!({ "library": "Test", "name": "C" }));
    assert!(!library.join("C.kicad_mod").exists());
    let new = footprint(&engine, "Test:C");
    assert_eq!((new.reference(), new.value(), new.attributes), ("REF**", "C", crate::pcb::footprint::FP_SMD));
    apply(&mut engine, "footprint.rename", json!({ "footprint": "Test:R", "name": "R2" }));
    assert!(refused(&mut engine, "footprint.rename", json!({ "footprint": "Test:R2", "name": "" })).contains("Footprint must have a name."));
    apply(&mut engine, "footprint.duplicate", json!({ "footprint": "Test:R2" }));
    engine.save().unwrap();
    let mut files: Vec<String> = std::fs::read_dir(&library).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files, ["C.kicad_mod", "R2.kicad_mod", "R2_1.kicad_mod"]);
    assert_eq!(read(&library.join("R2.kicad_mod")).value(), "R2");
    apply(&mut engine, "footprint.delete", json!({ "footprint": "Test:C" }));
    engine.undo().unwrap();
    engine.redo().unwrap();
    engine.save().unwrap();
    assert!(!library.join("C.kicad_mod").exists());
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_footprint_renamed_to_its_own_name_in_another_case_survives_the_save() {
    for overwrite in [true, false] {
        let dir = crate::test_ref::scratch(&format!("fp-case-{overwrite}"));
        let library = dir.join("test.pretty");
        std::fs::create_dir_all(&library).unwrap();
        std::fs::write(dir.join("p.kicad_pro"), "{}").unwrap();
        std::fs::write(
            dir.join("fp-lib-table"),
            "(fp_lib_table (version 7) (lib (name \"Test\") (type \"KiCad\") (uri \"${KIPRJMOD}/test.pretty\") (options \"\") (descr \"\")))",
        )
        .unwrap();
        let text = R.replace("\"R\"", "\"R_0402\"");
        std::fs::write(library.join("R_0402.kicad_mod"), &text).unwrap();
        let mut engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
        apply(&mut engine, "footprint.rename", json!({ "footprint": "Test:R_0402", "name": "r_0402", "overwrite": overwrite }));
        engine.save().unwrap();
        let mut names: Vec<String> =
            std::fs::read_dir(&library).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["r_0402.kicad_mod"], "overwrite={overwrite}");
        assert_eq!(read(&library.join("r_0402.kicad_mod")).value(), "r_0402", "overwrite={overwrite}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_dropped_footprint_is_read_from_its_file_again_and_leaves_no_undo() {
    let (mut engine, library) = project("drop");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 3_000_000] }));
    let open = doc(&engine, "Test:R");
    engine.drop_library(open);
    assert!(engine.design().document("Test:R").is_err());
    assert!(!engine.has_unsaved_changes());
    assert!(engine.undo().is_none());
    assert_eq!(std::fs::read_to_string(library.join("R.kicad_mod")).unwrap(), R);
    std::fs::write(library.join("R.kicad_mod"), R.replace("(pad \"2\"", "(pad \"7\"")).unwrap();
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let numbers: Vec<&str> = footprint(&engine, "Test:R").pads.iter().map(|pad| pad.number.as_str()).collect();
    assert_eq!(numbers, ["1", "7"]);
    assert!(!engine.has_unsaved_changes());
}

#[test]
fn delete_hides_a_field_and_removes_a_pad() {
    let (mut engine, _) = project("delete");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let applied = engine.apply_batch(&[call("footprint_item.delete", json!({ "ids": [REFERENCE, PAD_2] }))]).unwrap();
    let modified: Vec<&str> = applied.diff.modified.iter().map(|change| change.kind).collect();
    let removed: Vec<&str> = applied.diff.removed.iter().map(|change| change.kind).collect();
    assert!(modified.contains(&"property") && removed == ["pad"], "{:?}", applied.diff);
    let fp = footprint(&engine, "Test:R");
    assert!(!fp.fields[0].text.base.visible);
    assert_eq!(fp.pads.len(), 1);
}

#[test]
fn pad_tools() {
    let (mut engine, _) = project("pads");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint.renumber_pads", json!({ "ids": [PAD_2, PAD_1], "start": 5, "prefix": "A" }));
    let numbers: Vec<&str> = footprint(&engine, "Test:R").pads.iter().map(|pad| pad.number.as_str()).collect();
    assert_eq!(numbers, ["A6", "A5"]);
    apply(&mut engine, "footprint.copy_pad_settings", json!({ "id": PAD_1 }));
    assert_eq!(engine.design().footprint_editor.pad_master.size(crate::pcb::layer::F_CU), V2::new(1_000_000, 1_000_000));
    engine.undo().unwrap();
    assert_eq!(engine.design().footprint_editor.pad_master.size(crate::pcb::layer::F_CU), V2::new(2_540_000, 1_270_000));
    apply(&mut engine, "footprint_item.duplicate", json!({ "ids": [PAD_1], "dx": 0, "dy": 2_000_000, "increment": true }));
    let copy = footprint(&engine, "Test:R").pads.last().unwrap();
    assert_eq!((copy.number.as_str(), copy.pos), ("1", V2::new(-1_000_000, 2_000_000)));
}

#[test]
fn rotate_flip_and_mirror_pads() {
    let (mut engine, _) = project("transform");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint_item.rotate", json!({ "ids": [PAD_1, PAD_2], "center": [0, 0], "angle": 90 }));
    let positions: Vec<V2> = footprint(&engine, "Test:R").pads.iter().map(|pad| pad.pos).collect();
    assert_eq!(positions, [V2::new(0, 1_000_000), V2::new(0, -1_000_000)]);
    apply(&mut engine, "footprint_item.flip", json!({ "ids": [PAD_1] }));
    assert!(footprint(&engine, "Test:R").pads[0].padstack.layer_set.contains(crate::pcb::layer::B_CU));
    apply(&mut engine, "footprint_item.mirror", json!({ "ids": [PAD_2], "flip": "top_bottom", "center": [0, 0] }));
    assert_eq!(footprint(&engine, "Test:R").pads[1].pos, V2::new(0, 1_000_000));
}

#[test]
fn properties_check_jumper_pads() {
    let (mut engine, _) = project("properties");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let error = refused(&mut engine, "footprint.set_properties", json!({ "document": "Test:R", "jumper_pad_groups": ["1, 3"] }));
    assert!(error.contains("Pad '3' in jumper pad group 1 does not exist in this footprint."), "{error}");
    apply(
        &mut engine,
        "footprint.set_properties",
        json!({ "document": "Test:R", "description": "A resistor", "type": "through_hole", "dnp": true, "jumper_pad_groups": ["1 2"] }),
    );
    let fp = footprint(&engine, "Test:R");
    assert_eq!(fp.lib_description, "A resistor");
    assert_eq!(fp.attributes, crate::pcb::footprint::FP_THROUGH_HOLE | crate::pcb::footprint::FP_DNP);
    assert_eq!(fp.jumper_pad_groups.len(), 1);
}

#[test]
fn the_properties_name_renames_the_file_on_save_keeps_the_value_and_refuses_a_name_in_use_without_overwrite() {
    let (mut engine, library) = project("properties_name");
    apply(&mut engine, "footprint.new", json!({ "library": "Test", "name": "C" }));
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let value = footprint(&engine, "Test:R").value().to_string();
    assert!(refused(&mut engine, "footprint.set_properties", json!({ "document": "Test:R", "name": "" })).contains("Footprint must have a name."));
    let error = refused(&mut engine, "footprint.set_properties", json!({ "document": "Test:R", "name": "C" }));
    assert!(error.contains("Footprint 'C' already exists in library 'Test'."), "{error}");
    apply(&mut engine, "footprint.set_properties", json!({ "document": "Test:R", "name": "R3" }));
    let renamed = footprint(&engine, "Test:R3");
    assert_eq!((renamed.fpid.item.as_str(), renamed.value()), ("R3", value.as_str()));
    engine.save().unwrap();
    assert!(library.join("R3.kicad_mod").exists() && !library.join("R.kicad_mod").exists());
    engine.undo().unwrap();
    assert_eq!(footprint(&engine, "Test:R").fpid.item, "R");
}

#[test]
fn private_layers_take_user_layers_only_and_custom_layers_take_user_defined_layers_only() {
    let (mut engine, _) = project("properties_layers");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let tech = refused(&mut engine, "footprint.set_properties", json!({ "document": "Test:R", "private_layers": ["F.SilkS"] }));
    assert!(tech.contains("F.SilkS cannot be a private layer"), "{tech}");
    let custom = refused(&mut engine, "footprint.set_properties", json!({ "document": "Test:R", "custom_layers": { "copper_layers": 2, "user_layers": ["F.Fab"] } }));
    assert!(custom.contains("F.Fab is not a user layer"), "{custom}");
    apply(
        &mut engine,
        "footprint.set_properties",
        json!({ "document": "Test:R", "private_layers": ["Dwgs.User", "User.3"], "custom_layers": { "copper_layers": 4, "user_layers": ["User.1"] } }),
    );
    let fp = footprint(&engine, "Test:R");
    assert_eq!(fp.private_layers.count(), 2);
    assert_eq!(fp.stackup_mode, crate::pcb::footprint::StackupMode::CustomLayers);
}

#[test]
fn the_field_table_lists_the_fields_and_edit_fields_adds_changes_and_removes_them_in_one_step() {
    let (mut engine, _) = project("field_table");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let table = engine.query("footprint.field_table", &json!({ "document": "Test:R" })).unwrap();
    let rows = table["fields"].as_array().unwrap().clone();
    let names: Vec<&str> = rows.iter().map(|row| row["name"].as_str().unwrap()).collect();
    assert_eq!(&names[..4], ["Reference", "Value", "Datasheet", "Description"]);
    assert!(rows[..4].iter().all(|row| row["mandatory"] == json!(true)));

    let mut edited = rows.clone();
    edited[1]["text"] = json!("10k");
    edited.push(json!({ "name": "Maker", "text": "Acme", "shown": false, "width": 1_000_000, "height": 1_000_000, "thickness": 150_000, "italic": true, "layer": "F.Fab", "orientation": 90.0, "upright": false, "x": 2_000_000, "y": -1_000_000, "knockout": false, "mirrored": false }));
    apply(&mut engine, "footprint.edit_fields", json!({ "document": "Test:R", "rows": edited }));
    let held = footprint(&engine, "Test:R");
    assert_eq!(held.value(), "10k");
    let added = held.fields.last().unwrap();
    assert_eq!((added.name(), added.text.base.text.as_str(), added.text.base.visible), ("Maker".to_string(), "Acme", false));
    assert_eq!((added.text.base.pos, added.text.base.angle.0, added.text.layer), (V2::new(2_000_000, -1_000_000), 90.0, crate::pcb::layer::F_FAB));

    let table = engine.query("footprint.field_table", &json!({ "document": "Test:R" })).unwrap();
    let mut rows = table["fields"].as_array().unwrap().clone();
    assert_eq!(rows.last().unwrap()["name"], json!("Maker"));
    rows.pop();
    apply(&mut engine, "footprint.edit_fields", json!({ "document": "Test:R", "rows": rows.clone() }));
    assert_eq!(footprint(&engine, "Test:R").fields.len(), 4, "a field without a row is removed");
    engine.undo().unwrap();
    assert_eq!(footprint(&engine, "Test:R").fields.len(), 5);

    let mut missing = rows.clone();
    missing.remove(0);
    assert!(refused(&mut engine, "footprint.edit_fields", json!({ "document": "Test:R", "rows": missing })).contains("The first 4 fields are mandatory."));
    let mut unnamed = rows.clone();
    unnamed.push(json!({ "name": " ", "text": "", "shown": true, "width": 1_000_000, "height": 1_000_000, "thickness": 150_000, "italic": false, "layer": "F.Fab", "orientation": 0.0, "upright": false, "x": 0, "y": 0, "knockout": false, "mirrored": false }));
    assert!(refused(&mut engine, "footprint.edit_fields", json!({ "document": "Test:R", "rows": unnamed })).contains("Fields must have a name."));
    let mut thick = rows;
    thick[0]["thickness"] = json!(900_000);
    assert!(refused(&mut engine, "footprint.edit_fields", json!({ "document": "Test:R", "rows": thick })).contains("The text thickness is too large"));
}

#[test]
fn an_edited_field_cell_is_checked_as_field_validator_does_and_an_untouched_one_is_not() {
    let (mut engine, _) = project("field_validator");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let table = engine.query("footprint.field_table", &json!({ "document": "Test:R" })).unwrap();
    let rows = table["fields"].as_array().unwrap().clone();
    let with = |index: usize, text: &str| {
        let mut edited = rows.clone();
        edited[index]["text"] = json!(text);
        json!({ "document": "Test:R", "rows": edited })
    };
    assert!(refused(&mut engine, "footprint.edit_fields", with(0, "")).contains("The value of the field cannot be empty."));
    assert!(refused(&mut engine, "footprint.edit_fields", with(0, "R 1")).contains("The reference designator cannot contain space character(s)."));
    assert!(refused(&mut engine, "footprint.edit_fields", with(0, "R\t 1")).contains("The reference designator cannot contain tab or space character(s)."));
    assert!(refused(&mut engine, "footprint.edit_fields", with(0, "${X}1")).contains("The reference designator cannot contain text variable references"));
    assert!(refused(&mut engine, "footprint.edit_fields", with(0, "12")).contains("References must start with a letter."));
    assert!(refused(&mut engine, "footprint.edit_fields", with(1, "1\n2")).contains("The value field cannot contain line feed character(s)."));
    assert!(refused(&mut engine, "footprint.edit_fields", with(2, "a\tb")).contains("The datasheet field cannot contain tab character(s)."));
    assert!(refused(&mut engine, "footprint.edit_fields", with(3, "a\r\nb")).contains("The field cannot contain carriage return or line feed character(s)."));
    apply(&mut engine, "footprint.edit_fields", with(0, "R1"));
    assert_eq!(footprint(&engine, "Test:R").reference(), "R1");
}

#[test]
fn checker_reports_shorting_pads_and_type_mismatch() {
    let (mut engine, _) = project("check");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint_item.move", json!({ "ids": [PAD_2], "dx": -1_500_000 }));
    let checked = engine.query("footprint.check", &json!({ "document": "Test:R" })).unwrap();
    let codes: Vec<&str> = checked["markers"].as_array().unwrap().iter().map(|marker| marker["code"].as_str().unwrap()).collect();
    assert!(codes.contains(&"shorting_items"), "{checked}");
}

#[test]
fn an_opened_footprint_is_not_modified_until_an_edit_and_saves_alone() {
    let (mut engine, library) = project("modified");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let opened = doc(&engine, "Test:R");
    assert!(!engine.modified().contains(&opened));
    apply(&mut engine, "footprint_item.delete", json!({ "ids": [PAD_2] }));
    assert!(engine.modified().contains(&opened));
    assert_eq!(engine.save_footprint(opened).unwrap(), [library.join("R.kicad_mod")]);
    assert!(!engine.modified().contains(&opened));
    assert_eq!(read(&library.join("R.kicad_mod")).pads.len(), 1);
}

#[test]
fn a_pad_is_recombined_with_the_shape_over_it_and_exploded_again() {
    let with_shape = R.replace(
        "(attr smd)",
        "(attr smd) (fp_rect (start -1.2 -0.2) (end -0.3 0.2) (stroke (width 0.1) (type solid)) (fill yes) (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000005\"))",
    );
    let (mut engine, _library) = project_with("recombine", &with_shape);
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let opened = engine.design().render(doc(&engine, "Test:R"));
    assert_eq!(footprint(&engine, "Test:R").drawings.len(), 1);

    apply(&mut engine, "footprint.recombine_pad", json!({ "id": PAD_1 }));
    let combined = footprint(&engine, "Test:R");
    let pad = combined.pads.iter().find(|pad| pad.uuid.to_string() == PAD_1).unwrap();
    assert_eq!(pad.shape(crate::pcb::layer::F_CU), crate::pcb::padstack::PadShape::Custom);
    assert_eq!(pad.padstack.copper_layer(crate::pcb::layer::F_CU).shape.anchor_shape, crate::pcb::padstack::PadShape::Rectangle);
    assert_eq!(pad.padstack.copper_layer(crate::pcb::layer::F_CU).custom_shapes.len(), 1);
    assert!(combined.drawings.is_empty() && !pad.entered);
    let other = combined.pads.iter().find(|pad| pad.uuid.to_string() == PAD_2).unwrap();
    assert_eq!(other.shape(crate::pcb::layer::F_CU), crate::pcb::padstack::PadShape::Rectangle);

    apply(&mut engine, "footprint.explode_pad", json!({ "id": PAD_1 }));
    assert!(footprint(&engine, "Test:R").pads.iter().any(|pad| pad.entered));
    let exploded = footprint(&engine, "Test:R");
    let pad = exploded.pads.iter().find(|pad| pad.uuid.to_string() == PAD_1).unwrap();
    assert_eq!(pad.shape(crate::pcb::layer::F_CU), crate::pcb::padstack::PadShape::Rectangle);
    assert!(pad.padstack.copper_layer(crate::pcb::layer::F_CU).custom_shapes.is_empty());
    assert_eq!(exploded.drawings.len(), 1);
    let crate::pcb::item::Drawing::Shape(shape) = &exploded.drawings[0] else { panic!("no shape") };
    assert_eq!(shape.layer, crate::pcb::layer::F_CU);
    assert_eq!((shape.base.start, shape.base.end), (V2::new(-1_200_000, -200_000), V2::new(-300_000, 200_000)));

    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(engine.design().render(doc(&engine, "Test:R")), opened);
}

#[test]
fn load_from_board_opens_a_clean_front_copy_with_new_ids_and_keeps_the_board_ids() {
    use super::super::pcb_tests::board;
    const ID: &str = "dddddddd-0000-4000-8000-000000000a01";
    const BOARD_PAD: &str = "dddddddd-0000-4000-8000-000000000a02";
    let text = format!(
        "(footprint \"Test:Q\" (layer \"B.Cu\") (uuid \"{ID}\") (at 20 10 90) (locked yes)          (property \"Reference\" \"Q1\" (at 0 -2 0) (layer \"B.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000a03\") (effects (font (size 1 1) (thickness 0.15))))          (pad \"1\" smd rect (at 1 0) (size 1 1) (layers \"B.Cu\") (net \"N1\") (uuid \"{BOARD_PAD}\")))"
    );
    let mut engine = board("load-from-board", &text);
    let before = engine.design().render(DocId::Board);
    apply(&mut engine, "footprint.load_from_board", json!({ "footprint": ID }));
    let copy = footprint(&engine, "Test:Q");
    assert_eq!((copy.pos, copy.orient.0, copy.layer, copy.locked), (V2::new(0, 0), 0.0, crate::pcb::layer::F_CU, false));
    assert_eq!(copy.pads[0].net, 0);
    assert_ne!((copy.uuid.to_string().as_str(), copy.pads[0].uuid.to_string().as_str()), (ID, BOARD_PAD));
    let origin = engine.design().library_footprint(doc(&engine, "Test:Q")).board_origin.clone().expect("the document remembers the board");
    assert!(origin.uuids.contains(&(crate::kiid::Kiid::parse(BOARD_PAD).unwrap(), copy.pads[0].uuid)));
    assert_eq!(engine.design().render(DocId::Board), before, "the board is not changed");
    assert!(refused(&mut engine, "footprint.load_from_board", json!({ "footprint": ID })).contains("open already"));
    engine.undo().unwrap();
    assert!(engine.design().document("Test:Q").is_err());
}

#[test]
fn set_anchor_moves_the_children_and_keeps_the_footprint_position_in_one_undo_step() {
    let (mut engine, _) = project("anchor");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let pads = |engine: &Engine| footprint(engine, "Test:R").pads.iter().map(|pad| pad.pos).collect::<Vec<_>>();
    let position = footprint(&engine, "Test:R").pos;
    assert_eq!(pads(&engine), [V2::new(-1_000_000, 0), V2::new(1_000_000, 0)]);
    apply(&mut engine, "footprint.set_anchor", json!({ "document": "Test:R", "at": [1_000_000, 500_000] }));
    assert_eq!(pads(&engine), [V2::new(-2_000_000, -500_000), V2::new(0, -500_000)], "the vector is the footprint position minus the point");
    assert_eq!(footprint(&engine, "Test:R").pos, position);
    engine.undo().unwrap();
    assert_eq!(pads(&engine), [V2::new(-1_000_000, 0), V2::new(1_000_000, 0)]);
}

#[test]
fn paste_appends_copy_to_a_name_the_library_holds_and_opens_the_footprint() {
    let (mut engine, library) = project("paste");
    apply(&mut engine, "footprint.paste", json!({ "library": "Test", "text": R }));
    assert_eq!(footprint(&engine, "Test:R_copy").pads.len(), 2);
    apply(&mut engine, "footprint.paste", json!({ "library": "Test", "text": R }));
    assert_eq!(footprint(&engine, "Test:R_copy_copy").pads.len(), 2, "each paste adds _copy until the name is free");
    assert!(!library.join("R_copy.kicad_mod").exists(), "a paste writes only on save");
    engine.save().unwrap();
    assert_eq!(read(&library.join("R_copy.kicad_mod")).pads.len(), 2);
    engine.undo().unwrap();
    assert!(engine.design().document("Test:R_copy_copy").is_err(), "one undo step takes the paste back");
    assert!(refused(&mut engine, "footprint.paste", json!({ "library": "Nowhere", "text": R })).contains("Nowhere"));
}

#[test]
fn import_reads_a_kicad_mod_file_at_the_origin_and_refuses_a_taken_name_without_overwrite() {
    let (mut engine, library) = project("import");
    let outside = library.parent().unwrap().join("Imported.kicad_mod");
    std::fs::write(&outside, R.replace("(layer \"F.Cu\")", "(layer \"F.Cu\") (at 5 5)")).unwrap();
    let file = outside.to_string_lossy().into_owned();
    apply(&mut engine, "footprint.import", json!({ "library": "Test", "file": file }));
    assert_eq!(footprint(&engine, "Test:Imported").pos, V2::new(0, 0), "an import sits at the origin");
    engine.save().unwrap();
    assert_eq!(read(&library.join("Imported.kicad_mod")).pads.len(), 2);
    assert!(refused(&mut engine, "footprint.import", json!({ "library": "Test", "file": file })).contains("Imported"));
    apply(&mut engine, "footprint.import", json!({ "library": "Test", "file": file, "overwrite": true }));
    let text = library.parent().unwrap().join("Other.txt");
    std::fs::write(&text, "x").unwrap();
    assert!(refused(&mut engine, "footprint.import", json!({ "library": "Test", "file": text.to_string_lossy() })).contains("kicad_mod"));
}

#[test]
fn copy_returns_the_footprint_with_its_unsaved_edits_and_paste_takes_it_back() {
    let (mut engine, library) = project("copy");
    let plain = engine.query("footprint.copy", &json!({ "footprint": "Test:R" })).unwrap();
    assert_eq!(crate::pcb::parse_footprint(plain["text"].as_str().unwrap()).unwrap().pads.len(), 2, "a library footprint that is not open is read from its file");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint_item.delete", json!({ "ids": [PAD_2] }));
    let edited = engine.query("footprint.copy", &json!({ "footprint": "Test:R" })).unwrap();
    assert_eq!(crate::pcb::parse_footprint(edited["text"].as_str().unwrap()).unwrap().pads.len(), 1, "an open footprint is copied with its edits");
    assert_eq!(read(&library.join("R.kicad_mod")).pads.len(), 2, "a copy writes nothing");
    apply(&mut engine, "footprint.paste", json!({ "library": "Test", "text": edited["text"] }));
    assert_eq!(footprint(&engine, "Test:R_copy").pads.len(), 1);
    assert!(engine.query("footprint.copy", &json!({ "footprint": "Test:Missing" })).is_err());
}

#[test]
fn the_pad_table_lists_the_pads_and_the_edit_sets_every_row_in_one_undo_step() {
    use crate::pcb::layer::F_CU;
    use crate::pcb::pad::PadAttrib;
    use crate::pcb::padstack::PadShape;
    let (mut engine, library) = project("pad-table");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let table = engine.query("footprint.pad_table", &json!({ "document": "Test:R" })).unwrap();
    let rows = table["pads"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0]["number"].as_str(), rows[0]["type"].as_str(), rows[0]["shape"].as_str()), (Some("1"), Some("smd"), Some("rectangle")));
    assert_eq!((rows[0]["x"].as_i64(), rows[0]["size_x"].as_i64()), (Some(-1_000_000), Some(1_000_000)));
    assert!(rows[0].get("drill_x").is_none());
    let edits = json!([
        { "id": PAD_1, "number": "A", "type": "through_hole", "shape": "oval", "x": -2_000_000, "y": 0, "size_x": 2_000_000, "size_y": null, "drill_x": 800_000 },
        { "id": PAD_2, "number": "B", "type": "smd", "shape": null, "x": 1_000_000, "y": 0, "pad_to_die_length": 5_000 },
    ]);
    apply(&mut engine, "footprint.edit_pads", json!({ "document": "Test:R", "rows": edits }));
    let pads = &footprint(&engine, "Test:R").pads;
    assert_eq!((pads[0].number.as_str(), pads[0].attribute, pads[0].shape(F_CU)), ("A", PadAttrib::Pth, PadShape::Oval));
    assert_eq!((pads[0].size(F_CU), pads[0].pos, pads[0].padstack.drill.size), (V2::new(2_000_000, 1_000_000), V2::new(-2_000_000, 0), V2::new(800_000, 800_000)));
    assert_eq!((pads[1].number.as_str(), pads[1].shape(F_CU), pads[1].pad_to_die_length), ("B", PadShape::Rectangle, 5_000));
    assert!(refused(&mut engine, "footprint.edit_pads", json!({ "document": "Test:R", "rows": [{ "id": REFERENCE }] })).contains("not a pad"));
    engine.undo().unwrap();
    assert_eq!(footprint(&engine, "Test:R").pads[0].number, "1");
    let _ = std::fs::remove_dir_all(library.parent().unwrap());
}

#[test]
fn save_to_board_updates_the_footprint_the_editor_loaded_and_inserts_a_new_one_with_new_ids() {
    use super::super::pcb_tests::board;
    const ID: &str = "dddddddd-0000-4000-8000-000000000b01";
    const BOARD_PAD: &str = "dddddddd-0000-4000-8000-000000000b02";
    let text = format!(
        "(footprint \"Test:Q\" (layer \"F.Cu\") (uuid \"{ID}\") (at 20 10 90)          (property \"Reference\" \"Q1\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000b03\") (effects (font (size 1 1) (thickness 0.15))))          (pad \"1\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{BOARD_PAD}\")))"
    );
    let mut engine = board("save-to-board", &text);
    apply(&mut engine, "footprint.load_from_board", json!({ "footprint": ID }));
    let pad = footprint(&engine, "Test:Q").pads[0].uuid.to_string();
    apply(&mut engine, "footprint.set_pad_properties", json!({ "selection": [pad], "size_x": 2_000_000 }));
    let board_footprint = |engine: &Engine, id: &str| engine.design().pcb().footprints.iter().find(|candidate| candidate.uuid.to_string() == id).cloned();
    apply(&mut engine, "footprint.save_to_board", json!({ "document": "Test:Q", "add_new": false }));
    let updated = board_footprint(&engine, ID).expect("the footprint keeps its id");
    assert_eq!((updated.pos, updated.orient.0, updated.reference()), (V2::new(20_000_000, 10_000_000), 90.0, "Q1"));
    assert_eq!(updated.pads[0].uuid.to_string(), BOARD_PAD, "the pad keeps its board id");
    assert_eq!(updated.pads[0].size(crate::pcb::layer::F_CU).x, 2_000_000);
    assert_eq!(engine.design().pcb().nets[updated.pads[0].net as usize], "N1", "the connection stays");
    engine.undo().unwrap();
    assert_eq!(board_footprint(&engine, ID).unwrap().pads[0].size(crate::pcb::layer::F_CU).x, 1_000_000, "one undo step");
    apply(&mut engine, "footprint.save_to_board", json!({ "document": "Test:Q" }));
    assert_eq!(engine.design().pcb().footprints.len(), 2);
    let inserted = engine.design().pcb().footprints.iter().find(|candidate| candidate.uuid.to_string() != ID).unwrap();
    assert_eq!(inserted.pos, V2::new(0, 0));
    assert_ne!(inserted.pads[0].uuid.to_string(), BOARD_PAD, "an inserted footprint has new ids");
    apply(&mut engine, "board_item.delete", json!({ "ids": [ID] }));
    assert!(refused(&mut engine, "footprint.save_to_board", json!({ "document": "Test:Q", "add_new": false })).contains("Unable to find"));
}

#[test]
fn a_save_to_a_read_only_footprint_file_is_an_error_and_not_a_silent_skip() {
    let (mut engine, library) = project("read-only");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 3_000_000] }));
    let file = library.join("R.kicad_mod");
    let mut permissions = std::fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&file, permissions.clone()).unwrap();
    let saved = engine.save();
    permissions.set_readonly(false);
    std::fs::set_permissions(&file, permissions).unwrap();
    assert!(saved.is_err(), "the editor must not report success when the file stays as it was");
    assert_eq!(read(&file).pads.len(), 2, "the file kept its two pads");
    assert_eq!(engine.save().unwrap(), [file.clone()], "the edit is still waiting and a save to the writable file writes it");
    assert_eq!(read(&file).pads.len(), 3);
}

#[test]
fn graphics_drawn_with_a_document_go_into_the_footprint_and_undo_removes_them() {
    let (mut engine, _) = project("draw-graphics");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let drawings = |engine: &Engine| engine.design().footprint(engine.design().document("Test:R").unwrap()).drawings.len();
    let before = drawings(&engine);
    apply(&mut engine, "board.add_line", json!({ "document": "Test:R", "layer": "F.SilkS", "start": [-1_000_000, -2_000_000], "end": [1_000_000, -2_000_000] }));
    apply(&mut engine, "board.add_rectangle", json!({ "document": "Test:R", "layer": "F.CrtYd", "start": [1_000_000, 1_000_000], "end": [-1_000_000, -1_000_000] }));
    apply(&mut engine, "board.add_circle", json!({ "document": "Test:R", "layer": "F.Fab", "center": [0, 0], "point": [500_000, 0] }));
    apply(&mut engine, "board.add_arc", json!({ "document": "Test:R", "layer": "F.SilkS", "center": [0, 0], "start": [1_000_000, 0], "end": [0, 1_000_000], "clockwise": true }));
    apply(&mut engine, "board.add_bezier", json!({ "document": "Test:R", "layer": "F.SilkS", "start": [0, 0], "c1": [500_000, 1_000_000], "c2": [1_000_000, 1_000_000], "end": [1_500_000, 0] }));
    apply(&mut engine, "board.add_polygon", json!({ "document": "Test:R", "layer": "F.SilkS", "points": [[0, 0], [1_000_000, 0], [1_000_000, 1_000_000], [0, 1_500_000]] }));
    assert_eq!(drawings(&engine), before + 6);
    let rect = engine.design().footprint(engine.design().document("Test:R").unwrap()).drawings.iter().find_map(|drawing| match drawing {
        crate::pcb::item::Drawing::Shape(shape) if shape.base.shape == crate::pcb::shape::ShapeType::Rectangle => Some(shape.base.start),
        _ => None,
    });
    assert_eq!(rect, Some(V2::new(-1_000_000, -1_000_000)), "the rectangle is normalized");
    let message = refused(&mut engine, "board.add_line", json!({ "document": "Test:R", "layer": "Nope.Cu", "start": [0, 0], "end": [1, 1_000_000] }));
    assert!(message.contains("not an enabled layer"), "{message}");
    for _ in 0..6 {
        engine.undo().unwrap();
    }
    assert_eq!(drawings(&engine), before);
}

#[test]
fn a_copy_of_footprint_items_pastes_into_the_open_footprint_with_new_ids_and_one_undo_step() {
    let (mut engine, _) = project("clipboard");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "board.add_line", json!({ "document": "Test:R", "layer": "F.SilkS", "start": [0, -2_000_000], "end": [1_000_000, -2_000_000] }));
    let line = footprint(&engine, "Test:R").drawings.last().unwrap().uuid();
    let copied = engine.query("clipboard.copy", &json!({ "ids": [PAD_1, REFERENCE, line.to_string()], "reference": [-1_000_000, 0] })).unwrap();
    let text = copied["text"].as_str().unwrap().to_string();
    assert!(text.starts_with("(footprint \"clipboard:"), "{text}");
    let clip = crate::pcb::parse_footprint(&text).unwrap();
    assert_eq!(clip.pads.len(), 1, "only the selected pad is copied");
    assert_eq!(clip.pads[0].pos, V2::new(0, 0), "the pad is moved by the reference point");
    assert_eq!(clip.drawings.len(), 1);
    assert!(clip.fields.iter().all(|field| field.text.base.text.is_empty() && field.text.base.pos == V2::new(0, 0)), "the mandatory fields are the new footprint's own");
    let pads = |engine: &Engine| footprint(engine, "Test:R").pads.len();
    let drawings = |engine: &Engine| footprint(engine, "Test:R").drawings.len();
    let (pads_before, drawings_before) = (pads(&engine), drawings(&engine));
    let fields_before = footprint(&engine, "Test:R").fields.len();
    apply(&mut engine, "clipboard.paste", json!({ "document": "Test:R", "text": text, "at": [5_000_000, 0] }));
    assert_eq!((pads(&engine), drawings(&engine)), (pads_before + 1, drawings_before + 1));
    let pasted = footprint(&engine, "Test:R").pads.last().unwrap().clone();
    assert_eq!((pasted.number.as_str(), pasted.pos, pasted.net), ("1", V2::new(5_000_000, 0), 0));
    assert!(pasted.uuid.to_string() != PAD_1, "the pasted pad has a new id");
    assert_eq!(footprint(&engine, "Test:R").fields.len(), fields_before, "the mandatory fields of the clipboard are not added");
    engine.undo().unwrap();
    assert_eq!((pads(&engine), drawings(&engine)), (pads_before, drawings_before));
}

#[test]
fn a_rotated_clipboard_footprint_turns_its_graphics_about_themselves_as_the_editor_paste_does() {
    let (mut engine, _) = project("clipboard-rotated");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let text = "(footprint \"X\" (layer \"F.Cu\") (at 0 0 90)         (fp_line (start 1 0) (end 2 0) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\")))";
    let before = footprint(&engine, "Test:R").drawings.len();
    apply(&mut engine, "clipboard.paste", json!({ "document": "Test:R", "text": text }));
    let drawings = &footprint(&engine, "Test:R").drawings;
    assert_eq!(drawings.len(), before + 1);
    let crate::pcb::item::Drawing::Shape(line) = drawings.last().unwrap() else { panic!("a line") };
    assert_eq!((line.base.start, line.base.end), (V2::new(1_000_000, 0), V2::new(2_000_000, 0)));
}

#[test]
fn repair_footprint_reports_none_on_an_open_footprint_and_replaces_a_repeated_id_in_the_order_of_claiming() {
    let (mut engine, _) = project("repair");
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let applied = engine.apply_batch(&[call("footprint.repair_footprint", json!({ "document": "Test:R" }))]).unwrap();
    assert_eq!(applied.output, vec![json!({ "duplicates": 0 })]);

    let mut repeated = crate::pcb::parse_footprint(&R.replace(PAD_2, REFERENCE)).unwrap();
    assert_eq!(super::super::pcb_repair::repair_footprint_ids(&mut repeated), 1);
    assert_eq!(repeated.pads[1].uuid.to_string(), REFERENCE, "the pad claims the id before the reference");
    assert_ne!(repeated.fields[0].text.uuid.to_string(), REFERENCE);
    assert_eq!(super::super::pcb_repair::repair_footprint_ids(&mut repeated), 0);
}

#[test]
fn the_default_styles_of_the_board_apply_to_an_inserted_footprint_only_for_the_kinds_that_are_switched_on() {
    use super::super::pcb_tests::board_with_project;
    use crate::pcb::item::Drawing;
    const ID: &str = "dddddddd-0000-4000-8000-000000000c01";
    let text = format!(
        "(footprint \"Test:S\" (layer \"F.Cu\") (uuid \"{ID}\") (at 5 5)          (property \"Reference\" \"S1\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000c02\") (effects (font (size 2 2) (thickness 0.3))))          (fp_line (start 0 0) (end 3 0) (stroke (width 0.4) (type solid)) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000c03\"))          (fp_text user \"note\" (at 0 3 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000c04\") (effects (font (size 2 2) (thickness 0.3)))))"
    );
    let mut engine = board_with_project("style-insert", &text);
    apply(&mut engine, "footprint.load_from_board", json!({ "footprint": ID }));
    let inserted = |engine: &Engine| engine.design().pcb().footprints.iter().find(|candidate| candidate.uuid.to_string() != ID).cloned().expect("the inserted footprint");
    let seen = |footprint: &crate::pcb::footprint::Footprint| {
        let line = footprint.drawings.iter().find_map(|drawing| if let Drawing::Shape(shape) = drawing { Some(shape.base.stroke.width) } else { None }).unwrap();
        let note = footprint.drawings.iter().find_map(|drawing| if let Drawing::Text(text) = drawing { Some(text.base.size.x) } else { None }).unwrap();
        (footprint.fields[0].text.base.size.x, line, note)
    };
    apply(&mut engine, "footprint.save_to_board", json!({ "document": "Test:S" }));
    assert_eq!(seen(&inserted(&engine)), (2_000_000, 400_000, 2_000_000), "with every switch off the footprint keeps its own styles");
    engine.undo().unwrap();
    apply(&mut engine, "board_formatting.set", json!({ "style_fp_fields": true, "style_fp_shapes": true }));
    apply(&mut engine, "footprint.save_to_board", json!({ "document": "Test:S" }));
    assert_eq!(seen(&inserted(&engine)), (1_000_000, 100_000, 2_000_000), "fields and shapes take the defaults of their layer, text keeps its size");
    engine.undo().unwrap();
    apply(&mut engine, "board_formatting.set", json!({ "style_fp_text": true }));
    apply(&mut engine, "footprint.save_to_board", json!({ "document": "Test:S" }));
    assert_eq!(seen(&inserted(&engine)).2, 1_000_000, "text takes the default of the fab layer");
}

#[test]
fn cleanup_graphics_of_a_library_footprint_removes_redundant_shapes_and_merges_the_shape_over_a_pad_in_one_undo_step() {
    let line = |n: u32, (x1, y1): (f64, f64), (x2, y2): (f64, f64)| {
        format!("(fp_line (start {x1} {y1}) (end {x2} {y2}) (layer \"F.SilkS\") (stroke (width 0.2) (type default)) (uuid \"dddddddd-0000-4000-8000-0000000001{n:02}\"))")
    };
    let with_shapes = R.replace(
        "(attr smd)",
        &format!(
            "(attr smd) (fp_rect (start -1.2 -0.2) (end -0.3 0.2) (stroke (width 0.1) (type solid)) (fill yes) (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000005\")) {} {} {}",
            line(1, (4.0, 4.0), (4.0, 4.0)),
            line(2, (2.0, 3.0), (3.0, 3.0)),
            line(3, (2.0, 3.0), (3.0, 3.0))
        ),
    );
    let (mut engine, _library) = project_with("cleanup", &with_shapes);
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let opened = engine.design().render(doc(&engine, "Test:R"));
    let clean = |engine: &mut Engine, args: serde_json::Value| engine.apply_batch(&[call("footprint.cleanup_graphics", args)]).unwrap();

    let dry = clean(&mut engine, json!({ "document": "Test:R", "delete_redundant": true, "merge_pads": true, "dry_run": true }));
    let messages: Vec<&str> = dry.output[0]["report"].as_array().unwrap().iter().map(|row| row["message"].as_str().unwrap()).collect();
    assert_eq!(messages, ["Remove zero-size graphic", "Remove duplicated graphic", "Merge overlapping shapes into pad"]);
    assert_eq!(dry.output[0]["report"][2]["items"].as_array().map(Vec::len), Some(2), "the shape and the pad");
    assert_eq!(engine.design().render(doc(&engine, "Test:R")), opened, "a dry run changes nothing");

    clean(&mut engine, json!({ "document": "Test:R", "delete_redundant": true, "merge_pads": true }));
    let cleaned = footprint(&engine, "Test:R");
    assert_eq!(cleaned.drawings.len(), 1, "the zero-size line, the duplicate and the merged rectangle are gone");
    let pad = cleaned.pads.iter().find(|pad| pad.uuid.to_string() == PAD_1).unwrap();
    assert_eq!(pad.shape(crate::pcb::layer::F_CU), crate::pcb::padstack::PadShape::Custom);
    assert_eq!(pad.padstack.copper_layer(crate::pcb::layer::F_CU).custom_shapes.len(), 1);

    engine.undo().unwrap();
    assert_eq!(engine.design().render(doc(&engine, "Test:R")), opened, "one undo takes the whole cleanup back");
}

#[test]
fn a_footprint_library_folder_is_added_to_the_project_table_and_a_new_one_is_created_with_its_row() {
    let (mut engine, _library) = project("library-add");
    let dir = engine.design().dir.clone();
    let extra = dir.join("extra.pretty");
    std::fs::create_dir_all(&extra).unwrap();
    std::fs::write(extra.join("R.kicad_mod"), R).unwrap();
    let table = dir.join("fp-lib-table");
    let run = |engine: &mut Engine, command: &str, args: serde_json::Value| engine.apply_batch(&[call(command, args)]);
    run(&mut engine, "footprint_library.add", json!({ "path": "extra.pretty" })).unwrap();
    let text = std::fs::read_to_string(&table).unwrap();
    assert!(text.contains("(name \"extra\")") && text.contains("${KIPRJMOD}/extra.pretty"), "{text}");
    assert!(engine.design().library_manager.row(crate::library::LibraryKind::Footprint, "extra").is_ok(), "the manager reads the new row");
    let refused = run(&mut engine, "footprint_library.add", json!({ "path": "extra.pretty" })).unwrap_err();
    assert!(refused.to_string().contains("Library 'extra' already exists."), "{refused}");
    let missing = run(&mut engine, "footprint_library.add", json!({ "path": "nothing.pretty" })).unwrap_err();
    assert!(missing.to_string().contains("is not a folder"), "{missing}");

    run(&mut engine, "footprint_library.create", json!({ "path": "fresh" })).unwrap();
    assert!(dir.join("fresh.pretty").is_dir(), "the folder gets the .pretty extension");
    assert!(std::fs::read_to_string(&table).unwrap().contains("${KIPRJMOD}/fresh.pretty"));
    assert!(engine.design().library_manager.row(crate::library::LibraryKind::Footprint, "fresh").is_ok());
    run(&mut engine, "footprint_library.create", json!({ "path": "other" })).unwrap();
    std::fs::write(dir.join("other.pretty").join("x.kicad_mod"), R).unwrap();
    let exists = run(&mut engine, "footprint_library.create", json!({ "path": "other.pretty" })).unwrap_err();
    assert!(exists.to_string().contains("already exists"), "{exists}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_footprint_wizard_builds_a_footprint_of_the_library_that_a_save_writes() {
    let (mut engine, library) = project("wizard");
    let listed = engine.query("footprint.wizards", &json!({})).unwrap();
    let wizards = listed["wizards"].as_array().unwrap();
    let soic = wizards.iter().find(|wizard| wizard["name"] == "SOIC").unwrap();
    assert!(soic["parameters"].as_array().unwrap().iter().any(|parameter| parameter["key"] == "Pads/pad count"));
    let applied = engine.apply_batch(&[call("footprint.wizard", json!({ "wizard": "SOIC", "library": "Test", "values": { "Pads/pad count": "10" } }))]).unwrap();
    let report = applied.output[0]["report"].as_array().unwrap();
    assert!(report.iter().any(|row| row["message"].as_str().unwrap().contains("pad count: 10")), "{report:?}");
    let built = footprint(&engine, "Test:SOIC-10");
    assert_eq!(built.pads.len(), 10);
    assert!(!library.join("SOIC-10.kicad_mod").exists());
    engine.save().unwrap();
    assert_eq!(read(&library.join("SOIC-10.kicad_mod")).pads.len(), 10);
    let again = refused(&mut engine, "footprint.wizard", json!({ "wizard": "SOIC", "library": "Test", "values": { "Pads/pad count": "10" } }));
    assert!(again.contains("Footprint 'SOIC-10' already exists in library 'Test'."), "{again}");
    apply(&mut engine, "footprint.wizard", json!({ "wizard": "SOIC", "library": "Test", "values": { "Pads/pad count": "10" }, "overwrite": true }));
}

#[test]
fn a_footprint_wizard_with_a_parameter_in_error_builds_nothing_and_lists_the_errors() {
    let (mut engine, _) = project("wizard_errors");
    let error = refused(&mut engine, "footprint.wizard", json!({ "wizard": "Circular Pad Array", "library": "Test", "values": { "Pads/count": "0" } }));
    assert!(error.contains("Cannot build footprint: Parameters have errors:") && error.contains("['Pads']['count']:"), "{error}");
    let unknown = refused(&mut engine, "footprint.wizard", json!({ "wizard": "SOIC", "library": "Test", "values": { "Pads/nothing": "1" } }));
    assert!(unknown.contains("has no parameter"), "{unknown}");
}

#[test]
fn the_handles_of_a_pad_in_an_open_library_footprint_resize_it_around_its_hole_and_undo() {
    const DRILLED: &str = "dddddddd-0000-4000-8000-0000000000b1";
    const ROUND: &str = "dddddddd-0000-4000-8000-0000000000b2";
    let text = format!(
        "{} (pad \"3\" thru_hole rect (at 5 0) (size 2 2) (drill 1) (layers \"*.Cu\") (uuid \"{DRILLED}\")) \
         (pad \"4\" smd circle (at 0 5) (size 1 1) (layers \"F.Cu\") (uuid \"{ROUND}\")))",
        &R[..R.len() - 1]
    );
    let (mut engine, _) = project_with("pad-handles", &text);
    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    let pad = |engine: &Engine, id: &str| footprint(engine, "Test:R").pads.iter().find(|pad| pad.uuid.to_string() == id).unwrap().clone();
    let handles = |engine: &Engine, id: &str| engine.query("board_item.edit_points", &json!({ "id": id })).unwrap()["points"].clone();

    assert_eq!(handles(&engine, PAD_1), json!([[-1_500_000, -500_000], [-500_000, -500_000], [-500_000, 500_000], [-1_500_000, 500_000]]));
    apply(&mut engine, "board_item.move_point", json!({ "id": PAD_1, "point": 2, "to": [500_000, 2_000_000] }));
    let resized = pad(&engine, PAD_1);
    assert_eq!((resized.size(crate::pcb::layer::F_CU), resized.pos), (V2::new(2_000_000, 2_500_000), V2::new(-500_000, 750_000)));
    engine.undo().unwrap();
    assert_eq!(pad(&engine, PAD_1).size(crate::pcb::layer::F_CU), V2::new(1_000_000, 1_000_000));

    apply(&mut engine, "board_item.move_point", json!({ "id": DRILLED, "point": 0, "to": [3_000_000, -3_000_000] }));
    let drilled = pad(&engine, DRILLED);
    assert_eq!(drilled.pos, V2::new(5_000_000, 0), "the hole stays");
    assert_eq!(drilled.size(crate::pcb::layer::F_CU), V2::new(3_000_000, 4_000_000));
    assert_eq!(drilled.padstack.copper_layer(crate::pcb::layer::F_CU).shape.offset, V2::new(-500_000, -1_000_000));
    apply(&mut engine, "board_item.move_point", json!({ "id": DRILLED, "point": 0, "to": [5_200_000, -200_000] }));
    let pinned = handles(&engine, DRILLED);
    assert_eq!(pinned[0], json!([4_474_600, -525_400]), "a corner cannot cross the hole");

    apply(&mut engine, "board_item.move_point", json!({ "id": ROUND, "point": 0, "to": [2_000_000, 5_000_000] }));
    assert_eq!(pad(&engine, ROUND).size(crate::pcb::layer::F_CU), V2::new(4_000_000, 4_000_000));
}

#[test]
fn a_manual_pin_one_mark_is_refused_on_a_pad_mask_or_without_pin_one() {
    let (mut engine, _) = project("pin-one-mark");
    let land = |number: &str, x: f64| json!({ "library": "Test", "name": "M", "pads": [{ "number": number, "at_mm": [0, 0], "size_mm": [1, 1] }], "pin1_mark_mm": [x, 0] });
    assert!(refused(&mut engine, "footprint.new", land("1", 0.74)).contains("clearance"));
    assert!(refused(&mut engine, "footprint.new", land("2", 2.0)).contains("no pad is numbered 1"));
    apply(&mut engine, "footprint.new", land("1", 0.76));
    let made = footprint(&engine, "Test:M");
    let edges: Vec<_> = made.drawings.iter().filter_map(|drawing| match drawing {
        crate::pcb::item::Drawing::Shape(shape) if shape.layer == crate::pcb::layer::F_SILKS => Some((shape.base.start, shape.base.end)),
        _ => None,
    }).collect();
    assert_eq!(edges, [(V2::new(760_000, 0), V2::new(860_000, 0))]);
}
