use std::path::Path;

use serde_json::{Value, json};

use super::super::Engine;
use super::projection_tests::{assert_page_written_back_changes_nothing, page, refused};
use super::tests::{apply, open_copy, saved_board};
use crate::pcb::zone::HatchStyle;
use crate::project::project_file::ProjectFile;
use crate::settings::bom_settings::{BomFmtPreset, BomPreset};
use crate::settings::params::ParamValue;

fn project(engine: &Engine) -> ProjectFile {
    engine.project.as_ref().unwrap().file.clone()
}

fn refused_without_change(engine: &mut Engine, command: &str, args: Value, at: &str) -> String {
    let before = project(engine);
    let error = refused(engine, command, args);
    assert!(error.starts_with(&format!("The argument '{at}':")), "{command}: {error}");
    assert_eq!(project(engine), before, "{command} changed the project although it refused");
    error
}

fn store(pro: &Path, key: &str, value: Value) {
    let mut file = ProjectFile::parse(&std::fs::read_to_string(pro).unwrap()).unwrap();
    file.set(key, value);
    std::fs::write(pro, file.write()).unwrap();
}

fn save_and_reopen(mut engine: Engine, pro: &Path) -> Engine {
    engine.save().unwrap();
    Engine::open(pro).unwrap()
}

fn preset(name: &str) -> Value {
    let mut preset = BomPreset::grouped_by_value().to_json();
    preset["name"] = json!(name);
    preset
}

fn with(mut value: Value, pointer: &str, key: &str, field: Value) -> Value {
    value.pointer_mut(pointer).unwrap().as_object_mut().unwrap().insert(key.to_string(), field);
    value
}

fn new_zone(engine: &mut Engine) -> crate::pcb::zone::Zone {
    let square = json!([[0, 0], [5_000_000, 0], [5_000_000, 5_000_000], [0, 5_000_000]]);
    apply(engine, "board.add_zone", json!({ "layer": "F.Cu", "points": square }));
    crate::pcb::zone::Zone::clone(engine.design().pcb().zones.last().unwrap())
}

#[test]
fn a_bom_preset_without_columns_is_refused_because_it_cannot_be_loaded_again() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "bom-no-columns");
    apply(&mut engine, "bom_presets.set", json!({ "bom_presets": [preset("Assembly")], "bom_settings": preset("") }));
    for columns in [json!([]), json!("Value"), Value::Null] {
        let broken = with(preset("Broken"), "", "fields_ordered", columns);
        refused_without_change(&mut engine, "bom_presets.set", json!({ "bom_presets": [preset("Assembly"), broken], "bom_export_filename": "x.csv" }), "bom_presets[1].fields_ordered");
        refused_without_change(&mut engine, "bom_presets.set", json!({ "bom_settings": broken }), "bom_settings.fields_ordered");
    }
    let engine = save_and_reopen(engine, &pro);
    assert_eq!(page(&engine, "bom_presets")["bom_presets"], json!([preset("Assembly")]));
    assert_eq!(project(&engine).get("schematic.bom_settings"), Some(&preset("")));
}

#[test]
fn a_stored_bom_preset_that_cannot_be_read_is_not_erased_by_writing_the_page_back() {
    let (engine, pro, _) = open_copy("pic_programmer", "bom-unreadable");
    drop(engine);
    let mut legacy = preset("Legacy");
    legacy.as_object_mut().unwrap().remove("fields_ordered");
    let stored = json!([legacy, preset("Kept")]);
    store(&pro, "schematic.bom_presets", stored.clone());
    let mut engine = Engine::open(&pro).unwrap();
    assert_eq!(page(&engine, "bom_presets")["bom_presets"], json!([]), "KiCad's reader takes the whole list or none of it");

    assert_page_written_back_changes_nothing(&mut engine, "bom_presets");
    assert_eq!(project(&engine).get("schematic.bom_presets"), Some(&stored));
    let error = refused_without_change(&mut engine, "bom_presets.set", json!({ "bom_presets": [preset("New")] }), "bom_presets");
    assert!(error.contains("\"Legacy\", \"Kept\""), "{error}");
    refused_without_change(&mut engine, "bom_presets.set", json!({ "bom_presets": [preset("Kept")] }), "bom_presets");

    let repaired = json!([preset("Legacy"), preset("Kept"), preset("New")]);
    apply(&mut engine, "bom_presets.set", json!({ "bom_presets": repaired }));
    let engine = save_and_reopen(engine, &pro);
    assert_eq!(page(&engine, "bom_presets")["bom_presets"], repaired);
}

#[test]
fn a_misspelled_or_mistyped_nested_field_is_refused_instead_of_dropped() {
    let (mut engine, _, _) = open_copy("pic_programmer", "nested-fields");
    let track = json!({ "signal_layer": "F.Cu", "bottom_reference_layer": "B.Cu" });
    let via = json!({ "signal_layer_from": "F.Cu", "signal_layer_to": "B.Cu", "via_layer_from": "F.Cu", "via_layer_to": "B.Cu" });
    let profile = json!({ "name": "P", "tracks": [track], "via_overrides": [via] });
    let profiles = |pointer: &str, key: &str, value: Value| json!({ "profiles": [with(profile.clone(), pointer, key, value)] });
    let class = json!({ "component_class": "HV", "conditions": [{ "type": "REFERENCE", "primary": "R1" }] });
    let classes = |pointer: &str, key: &str, value: Value| json!({ "assignments": [with(class.clone(), pointer, key, value)] });
    let column = |key: &str, value: Value| json!({ "bom_presets": [with(preset("A"), "/fields_ordered/0", key, value)] });
    let cases = [
        ("teardrops.set", json!({ "round": { "max_length": 1_500_000 }, "rect": { "max_lenght": 1 } }), "rect.max_lenght"),
        ("tuning_patterns.set", json!({ "single_track": { "spacing": 700_000, "amplitude": 1 } }), "single_track.amplitude"),
        ("component_classes.set", classes("", "match_any", json!(true)), "assignments[0].match_any"),
        ("component_classes.set", classes("", "match_all", json!("false")), "assignments[0]"),
        ("component_classes.set", classes("/conditions/0", "value", json!("R1")), "assignments[0].conditions[0].value"),
        ("tuning_profiles.set", profiles("", "impedance", json!(50)), "profiles[0].impedance"),
        ("tuning_profiles.set", profiles("", "type", json!(1)), "profiles[0]"),
        ("tuning_profiles.set", profiles("", "enable_time_domain_tuning", json!("true")), "profiles[0]"),
        ("tuning_profiles.set", profiles("/tracks/0", "gap", json!(1)), "profiles[0].tracks[0].gap"),
        ("tuning_profiles.set", profiles("/via_overrides/0", "delay_ps", json!(1)), "profiles[0].via_overrides[0].delay_ps"),
        ("bom_presets.set", json!({ "bom_presets": [with(preset("A"), "", "sort_ascending", json!(false))] }), "bom_presets[0].sort_ascending"),
        ("bom_presets.set", json!({ "bom_presets": [with(preset("A"), "", "include_excluded_from_bom", json!("true"))] }), "bom_presets[0]"),
        ("bom_presets.set", column("width", json!(100)), "bom_presets[0].fields_ordered[0].width"),
        ("bom_presets.set", json!({ "bom_fmt_settings": with(BomFmtPreset::csv().to_json(), "", "quote", json!("'")) }), "bom_fmt_settings.quote"),
        ("viewports_2d.set", json!({ "viewports": [{ "name": "A", "width": 1.0 }] }), "viewports[0].width"),
        ("viewports_3d.set", json!({ "viewports": [{ "name": "A", "XX": 2.0 }] }), "viewports[0].XX"),
        ("layer_presets.set", json!({ "presets": [{ "name": "A", "activeLayer": 0, "flipBoard": false, "layers": [], "renderLayers": [], "flip": true }] }), "presets[0].flip"),
        ("field_name_templates.set", json!({ "templates": [{ "name": "MPN", "Visible": true }] }), "templates[0].Visible"),
        ("bus_aliases.set", json!({ "aliases": [{ "name": "D", "members": ["D0"], "member": ["D1"] }] }), "aliases[0].member"),
        ("zone_hatch_offsets.set", json!({ "layers": [{ "layer": "F.Cu", "ofset": [1, 1] }] }), "layers[0].ofset"),
    ];
    let hatch = page(&engine, "zone_hatch_offsets");
    for (command, args, at) in cases {
        refused_without_change(&mut engine, command, args, at);
    }
    assert_eq!(page(&engine, "zone_hatch_offsets"), hatch);
    let error = refused_without_change(&mut engine, "tuning_patterns.set", json!({ "diff_pair": { "corner_radius_percentage": 80.5 } }), "diff_pair");
    assert!(error.contains("whole number of percent") && !error.contains("nanometres"), "{error}");
}

#[test]
fn setup_settings_survive_reload_except_for_the_reported_kicad_hatch_default_loss() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "strict-reload");
    apply(&mut engine, "teardrops.set", json!({ "rect": { "max_width": 1_700_000, "prefer_zone_connection": false }, "track": { "prefer_zone_connection": true, "curved_edges": true } }));
    apply(&mut engine, "tuning_patterns.set", json!({ "diff_pair_skew": { "corner_radius_percentage": 55, "single_sided": true } }));
    apply(&mut engine, "component_classes.set", json!({ "assignments": [{
        "component_class": "HV",
        "match_all": false,
        "conditions": [{ "type": "FOOTPRINT_FIELD", "primary": "MPN", "secondary": "X1" }, { "type": "REFERENCE", "primary": "R1,R2" }],
    }] }));
    apply(&mut engine, "tuning_profiles.set", json!({ "profiles": [{
        "name": "USB", "type": "differential", "target_impedance": 90.0, "enable_time_domain_tuning": true, "via_prop_delay": 7_000,
        "tracks": [{ "signal_layer": "F.Cu", "bottom_reference_layer": "B.Cu", "width": 200_000, "diff_pair_gap": 150_000, "delay": 6_000 }],
        "via_overrides": [{ "signal_layer_from": "F.Cu", "signal_layer_to": "B.Cu", "via_layer_from": "F.Cu", "via_layer_to": "B.Cu", "delay": 2_000 }],
    }] }));
    apply(&mut engine, "viewports_2d.set", json!({ "viewports": [{ "name": "J1", "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0 }] }));
    apply(&mut engine, "viewports_3d.set", json!({ "viewports": [{ "name": "Low", "wz": -80.5 }] }));
    apply(&mut engine, "layer_presets.set", json!({ "presets": [{ "name": "Front", "activeLayer": 0, "flipBoard": true, "layers": [0], "renderLayers": ["tracks"] }] }));
    apply(&mut engine, "field_name_templates.set", json!({ "templates": [{ "name": "MPN", "visible": true, "url": false }] }));
    apply(&mut engine, "bus_aliases.set", json!({ "aliases": [{ "name": "D", "members": ["D0", "D1"] }] }));
    let applied = engine.apply_batch(&[super::super::Call {
        command: "zone_hatch_offsets.set".to_string(),
        args: json!({ "layers": [{ "layer": "B.Cu", "offset": [100_000, -250_000] }] }),
    }]).unwrap();
    assert_eq!(applied.output[0]["layers"], json!(["B.Cu"]));
    assert!(applied.output[0]["warning"].as_str().unwrap().contains("ignore them after reopening"));
    assert_eq!(page(&engine, "zone_hatch_offsets")["layers"][1]["offset"], json!([100_000, -250_000]));

    let names = ["teardrops", "tuning_patterns", "component_classes", "tuning_profiles", "viewports", "layer_presets", "field_name_templates", "bus_aliases"];
    let before = names.map(|name| page(&engine, name));
    let mut engine = save_and_reopen(engine, &pro);
    let board = saved_board(&pro.with_extension("kicad_pcb"));
    assert!(board.split_whitespace().collect::<String>().contains("(zone_defaults(property(layer\"B.Cu\")(hatch_position(xy0.1-0.25)))"));
    assert_eq!(page(&engine, "zone_hatch_offsets")["layers"][1]["offset"], Value::Null);
    assert_eq!(names.map(|name| page(&engine, name)), before);
    assert_eq!(page(&engine, "component_classes")["assignments"][0]["match_all"], false);
    for name in ["teardrops", "tuning_patterns", "component_classes", "layer_presets", "field_name_templates", "bus_aliases"] {
        assert_page_written_back_changes_nothing(&mut engine, name);
    }
    let viewports = page(&engine, "viewports");
    for (command, args) in [
        ("viewports_2d.set", json!({ "viewports": viewports["viewports_2d"] })),
        ("viewports_3d.set", json!({ "viewports": viewports["viewports_3d"] })),
        ("tuning_profiles.set", json!({ "profiles": page(&engine, "tuning_profiles")["profiles"] })),
    ] {
        let before = project(&engine);
        apply(&mut engine, command, args);
        assert_eq!(project(&engine), before, "{command}");
    }
}

#[test]
fn a_zone_default_the_project_cannot_load_is_refused_and_one_kicad_loads_reads_back() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "zone-reals");
    for (arg, value) in [
        ("zone_hatch_smoothing_value", json!(1.5)),
        ("zone_hatch_smoothing_value", json!(-0.1)),
        ("zone_min_island_area", json!(-1.0)),
        ("zone_min_island_area", json!(2_000_000.0)),
        ("dimension_arrow_length", json!(3_000_000_000_i64)),
    ] {
        refused_without_change(&mut engine, "board_defaults.set", with(json!({ "zone_min_clearance": 300_000 }), "", arg, value), arg);
    }
    apply(&mut engine, "board_defaults.set", json!({ "zone_hatch_orientation": 270.0, "zone_hatch_smoothing_value": 1.0 }));
    let mut engine = save_and_reopen(engine, &pro);
    let shown = page(&engine, "board_defaults");
    assert_eq!((&shown["zone_hatch_orientation"], &shown["zone_hatch_smoothing_value"]), (&json!(270.0), &json!(1.0)));
    assert_eq!(new_zone(&mut engine).hatch_orientation, 270.0);

    drop(engine);
    store(&pro, "board.design_settings.defaults.zones.min_island_area", json!(2_000_000.0));
    let mut engine = Engine::open(&pro).unwrap();
    assert_eq!(page(&engine, "board_defaults")["zone_min_island_area"], json!(2_000_000.0));
    assert_page_written_back_changes_nothing(&mut engine, "board_defaults");
}

#[test]
fn a_new_invisible_zone_border_is_refused_and_a_stored_one_is_kept() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "zone-border");
    refused_without_change(&mut engine, "board_defaults.set", json!({ "zone_border_display_style": 3, "zone_min_clearance": 300_000 }), "zone_border_display_style");
    drop(engine);
    store(&pro, "board.design_settings.defaults.zones.border_display_style", json!(3));
    let mut engine = Engine::open(&pro).unwrap();
    assert_eq!(page(&engine, "board_defaults")["zone_border_display_style"], 3);
    assert_page_written_back_changes_nothing(&mut engine, "board_defaults");
    let id = new_zone(&mut engine).uuid;
    let engine = save_and_reopen(engine, &pro);
    assert!(saved_board(&pro.with_extension("kicad_pcb")).contains("(hatch none "));
    assert_eq!(engine.design().pcb().zones.iter().find(|zone| zone.uuid == id).unwrap().hatch_style, HatchStyle::NoHatch);
    assert_eq!(page(&engine, "board_defaults")["zone_border_display_style"], 3);
}

#[test]
fn a_text_ratio_that_kicad_would_drop_is_refused_and_its_limits_survive_a_reload() {
    let (mut engine, pro, _) = open_copy("complex_hierarchy", "text-ratios");
    for (arg, value) in [("text_offset_ratio", 2.5), ("text_offset_ratio", -0.1), ("label_size_ratio", 2.01)] {
        refused_without_change(&mut engine, "schematic_formatting.set", with(json!({ "default_text_size": 15_240 }), "", arg, json!(value)), arg);
    }
    apply(&mut engine, "schematic_formatting.set", json!({ "text_offset_ratio": 2.0, "label_size_ratio": 0.0 }));
    let engine = save_and_reopen(engine, &pro);
    let shown = page(&engine, "schematic_formatting");
    assert_eq!((&shown["text_offset_ratio"], &shown["label_size_ratio"]), (&json!(2.0), &json!(0.0)));
}
