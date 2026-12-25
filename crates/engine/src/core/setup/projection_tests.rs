use std::path::Path;

use serde_json::{Value, json};

use super::super::{Call, Engine};
use super::tests::{apply, open_copy, saved_board};
use crate::project::project_file::ProjectFile;

pub(super) fn page(engine: &Engine, name: &str) -> Value {
    engine.query("setup", &json!({ "page": name })).unwrap()
}

pub(super) fn refused(engine: &mut Engine, command: &str, args: Value) -> String {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap_err().error.to_string()
}

pub(super) fn assert_page_written_back_changes_nothing(engine: &mut Engine, name: &str) {
    let args = page(engine, name);
    let outcome = engine.apply_batch(&[Call { command: format!("{name}.set"), args }]).unwrap();
    assert!(outcome.diff.is_empty(), "{name} written back unchanged changes the design");
}

fn replace_in(path: &Path, old: &str, new: &str) {
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains(old), "{old} is in {}", path.display());
    std::fs::write(path, text.replacen(old, new, 1)).unwrap();
}

fn without_stackup(path: &Path) {
    let text = std::fs::read_to_string(path).unwrap();
    let Some(start) = text.find("(stackup") else { return };
    let mut depth = 0;
    let end = text[start..]
        .char_indices()
        .find(|&(_, c)| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })
        .map(|(at, _)| start + at + 1)
        .unwrap();
    std::fs::write(path, format!("{}{}", &text[..start], &text[end..])).unwrap();
}

#[test]
fn a_four_layer_drill_setup_in_millimetres_is_saved_exactly_and_reads_back_without_a_change() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "four-layer-drill");
    let dielectric = |id: i32, mm: f64| json!({ "dielectric_id": id, "sublayers": [{ "thickness_mm": mm }] });
    apply(&mut engine, "board_stackup.set", json!({ "copper_layers": 4, "items": [dielectric(1, 0.2104), dielectric(2, 1.065), dielectric(3, 0.2104)] }));
    apply(&mut engine, "constraints.set", json!({ "min_via_drill_mm": 0.35 }));
    apply(&mut engine, "net_classes.merge", json!({ "classes": [{ "name": "Default", "via_mm": 0.9, "via_drill_mm": 0.45 }] }));
    apply(&mut engine, "predefined_sizes.set", json!({ "via_dimensions": [{ "diameter_mm": 1.1, "drill_mm": 0.55 }], "track_widths": [300_000] }));
    engine.save().unwrap();

    let board = saved_board(&pro.with_extension("kicad_pcb"));
    for text in ["\"In1.Cu\"", "\"In2.Cu\"", "(thickness 0.2104)", "(thickness 1.065)"] {
        assert!(board.contains(text), "{text}");
    }
    let project: Value = serde_json::from_str(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    let settings = &project["board"]["design_settings"];
    assert_eq!(settings["rules"]["min_through_hole_diameter"], json!(0.35));
    assert_eq!(settings["via_dimensions"][1], json!({ "diameter": 1.1, "drill": 0.55 }));
    let default = project["net_settings"]["classes"].as_array().unwrap().iter().find(|class| class["name"] == "Default").unwrap();
    assert_eq!((&default["via_diameter"], &default["via_drill"]), (&json!(0.9), &json!(0.45)));

    let mut reopened = Engine::open(&pro).unwrap();
    for name in ["board_stackup", "constraints", "net_classes", "predefined_sizes", "board_finish"] {
        assert_page_written_back_changes_nothing(&mut reopened, name);
    }
}

#[test]
fn an_unchanged_write_adds_no_stackup_keeps_a_custom_finish_and_passes_an_out_of_range_minimum() {
    let (engine, pro, _) = open_copy("pic_programmer", "unchanged-odd");
    drop(engine);
    let board = pro.with_extension("kicad_pcb");
    without_stackup(&board);
    let mut file = ProjectFile::parse(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    file.set("board.design_settings.rules.min_through_hole_diameter", json!(0.0));
    std::fs::write(&pro, file.write()).unwrap();
    let mut engine = Engine::open(&pro).unwrap();
    assert_eq!(page(&engine, "constraints")["min_through_hole_diameter"], json!(0));
    assert_page_written_back_changes_nothing(&mut engine, "constraints");
    assert_page_written_back_changes_nothing(&mut engine, "board_stackup");

    apply(&mut engine, "board_finish.set", json!({ "finish": "ENIG" }));
    engine.save().unwrap();
    replace_in(&board, "(copper_finish \"ENIG\")", "(copper_finish \"ENIG RoHS\")");
    let mut engine = Engine::open(&pro).unwrap();
    assert_eq!(page(&engine, "board_finish")["finish"], "User defined");
    assert_page_written_back_changes_nothing(&mut engine, "board_finish");
}

#[test]
fn a_pattern_edit_keeps_the_via_gap_the_class_table_cannot_display() {
    let (mut engine, _, _) = open_copy("pic_programmer", "class-via-gap");
    apply(&mut engine, "net_classes.merge", json!({ "classes": [{ "name": "USB", "diff_pair_via_gap": 275_000 }] }));
    let file = &mut engine.project.as_mut().unwrap().file;
    let mut classes = file.get("net_settings.classes").unwrap().clone();
    let row = classes.as_array_mut().unwrap().iter_mut().find(|row| row["name"] == "USB").unwrap();
    row["vendor"] = json!({"group":7});
    file.set("net_settings.classes", classes);
    let mut settings = page(&engine, "net_classes");
    settings["patterns"] = json!([{ "pattern": "USB_*", "netclass": "USB" }]);
    apply(&mut engine, "net_classes.set", settings);
    let saved = engine.project.as_ref().unwrap().file.net_settings();
    let usb = saved.classes.iter().find(|class| class.name == "USB").unwrap();
    assert_eq!(usb.diff_pair_via_gap, Some(0.275));
    assert_eq!(usb.extra["vendor"], json!({"group":7}));
    assert_eq!(saved.netclass_patterns[0].pattern, "USB_*");
    let mut renamed = page(&engine, "net_classes");
    let rows = renamed["classes"].as_array_mut().unwrap();
    rows.iter_mut().find(|row| row["name"] == "USB").unwrap()["name"] = json!("Usb");
    renamed["patterns"][0]["netclass"] = json!("Usb");
    apply(&mut engine, "net_classes.set", renamed);
    let saved = engine.project.as_ref().unwrap().file.net_settings();
    let usb = saved.classes.iter().find(|class| class.name == "Usb").unwrap();
    assert_eq!(usb.diff_pair_via_gap, Some(0.275));
    assert_eq!(usb.extra["vendor"], json!({"group":7}));
}

#[test]
fn a_net_class_patch_keeps_the_priority_and_refuses_mixed_units_and_unknown_fields() {
    let (mut engine, _, _) = open_copy("pic_programmer", "class-patch");
    apply(&mut engine, "net_classes.set", json!({ "classes": [{ "name": "Default" }, { "name": "Power" }, { "name": "Signal" }] }));
    apply(&mut engine, "net_classes.merge", json!({ "classes": [{ "name": "Signal", "track_mm": 0.7 }] }));
    let signal = |engine: &Engine| {
        let classes = engine.project.as_ref().unwrap().file.net_settings().classes;
        classes.into_iter().find(|class| class.name == "Signal").map(|class| (class.priority, class.track_width))
    };
    assert_eq!(signal(&engine), Some((Some(1), Some(0.7))));

    let merge = |fields: Value| {
        let mut entry = json!({ "name": "Signal" });
        entry.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        json!({ "classes": [entry] })
    };
    assert_eq!(
        refused(&mut engine, "net_classes.merge", merge(json!({ "track_width": 500_000, "track_mm": 0.7 }))),
        "The argument 'classes[0].track_mm': 0.7 mm is 700000 nm, but track_width is 500000 nm; give one of the two."
    );
    assert!(refused(&mut engine, "net_classes.merge", merge(json!({ "track_width": 0.5 }))).starts_with("The argument 'classes[0].track_width':"));
    assert!(refused(&mut engine, "net_classes.merge", merge(json!({ "drill": 300_000 }))).starts_with("The argument 'classes[0].drill':"));
    let mixed = json!({ "classes": [{ "name": "Default", "via_drill": 300_000, "via_drill_mm": 0.4 }] });
    assert!(refused(&mut engine, "net_classes.set", mixed).starts_with("The argument 'classes[0].via_drill_mm':"));
    assert_eq!(signal(&engine), Some((Some(1), Some(0.7))));
}

#[test]
fn a_thickness_or_drill_in_the_wrong_place_or_unit_is_refused_and_changes_nothing() {
    let (mut engine, _, _) = open_copy("pic_programmer", "wrong-unit");
    let before = (page(&engine, "board_stackup"), page(&engine, "predefined_sizes"));
    let sublayer = |fields: Value| json!({ "items": [{ "dielectric_id": 1, "sublayers": [fields] }] });
    for (args, at) in [
        (sublayer(json!({ "thickness": 1.51 })), "items[0].sublayers[0].thickness"),
        (sublayer(json!({ "thickness": 1_510_000, "thickness_mm": 1.6 })), "items[0].sublayers[0].thickness_mm"),
        (json!({ "items": [{ "dielectric_id": 1, "thickness_mm": 1.51 }] }), "items[0].thickness_mm"),
    ] {
        let error = refused(&mut engine, "board_stackup.set", args);
        assert!(error.starts_with(&format!("The argument '{at}':")), "{error}");
    }
    let error = refused(&mut engine, "predefined_sizes.set", json!({ "via_dimensions": [{ "diameter": 600_000, "hole": 300_000 }] }));
    assert!(error.starts_with("The argument 'via_dimensions[0].hole':"), "{error}");
    assert_eq!((page(&engine, "board_stackup"), page(&engine, "predefined_sizes")), before);
}

#[test]
fn a_merge_never_adds_a_class_beside_one_that_differs_only_in_case() {
    let (mut engine, _, _) = open_copy("pic_programmer", "merge-case");
    let read = |engine: &Engine| page(engine, "net_classes");
    let before = read(&engine);
    for (classes, existing) in [
        (json!([{ "name": "Power", "track_mm": 0.1 }]), "POWER"),
        (json!([{ "name": "default" }]), "Default"),
        (json!([{ "name": "Bus" }, { "name": "BUS" }]), "Bus"),
    ] {
        let error = refused(&mut engine, "net_classes.merge", json!({ "classes": classes }));
        assert!(error.contains(&format!("the net class {existing:?} exists")), "{error}");
        assert_eq!(read(&engine), before);
    }
    apply(&mut engine, "net_classes.merge", json!({ "classes": [{ "name": "POWER", "track_mm": 0.9 }] }));
    let after = read(&engine);
    let power = after["classes"].as_array().unwrap().iter().find(|class| class["name"] == "POWER").unwrap();
    assert_eq!((&power["track_width"], after["classes"].as_array().unwrap().len()), (&json!(900_000), before["classes"].as_array().unwrap().len()), "{after}");
}
