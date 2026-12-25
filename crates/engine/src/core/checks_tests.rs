use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;

fn open(name: &str) -> (Engine, PathBuf) {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/demos/pic_programmer");
    let dir = crate::test_ref::scratch(&format!("checks-{name}"));
    crate::test_ref::copy_dir(&source, &dir);
    (Engine::open(&dir.join("pic_programmer.kicad_pro")).unwrap(), dir)
}

fn apply(engine: &mut Engine, command: &str, args: Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap_or_else(|error| panic!("{command}: {error:?}"));
}

fn add_small_silk(engine: &mut Engine) {
    apply(engine, "board.add_text", json!({ "layer": "F.SilkS", "at": [75_000_000, 43_000_000], "text": "T", "size": [500_000, 500_000] }));
}

fn add_dangling_label(engine: &mut Engine) {
    apply(engine, "label.add", json!({ "document": "pic_programmer.kicad_sch", "text": "UNCONNECTED_TEST", "at": [0, 0] }));
}

fn first_marker(markers: &Value) -> &Value {
    &markers["pages"][0]["markers"][0]
}

#[test]
fn drc_exclusion_with_comment_undoes_and_saves() {
    let dir = crate::test_ref::scratch("checks-drc-exclude");
    fs::copy(crate::test_ref::reference("kicad/demos/pic_programmer/pic_programmer.kicad_pro"), dir.join("pic_programmer.kicad_pro")).unwrap();
    fs::write(dir.join("pic_programmer.kicad_pcb"), "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user)) (gr_rect (start 1 1) (end 250 200) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000a1\")))\n").unwrap();
    let mut engine = Engine::open(&dir.join("pic_programmer.kicad_pro")).unwrap();
    let all = json!({ "severities": ["error", "warning", "exclusion"] });
    add_small_silk(&mut engine);
    let before = engine.query("drc.markers", &all).unwrap();
    let marker = before["pages"][0]["markers"].as_array().unwrap().iter().find(|m| m["key"].as_str().is_some_and(|k| k.starts_with("text_height|"))).expect("0.5 mm silk is below the 0.8 mm minimum");
    assert!(marker["text"].as_str().unwrap().starts_with("Warning: "), "{marker}");
    assert!(before["pages"][0]["title"].as_str().unwrap().starts_with("Violations ("));
    let key = marker["key"].as_str().unwrap().to_string();

    apply(&mut engine, "drc.exclude", json!({ "marker": key, "comment": "checked by hand" }));
    let after = engine.query("drc.markers", &all).unwrap();
    let excluded = after["pages"][0]["markers"].as_array().unwrap().iter().find(|m| m["key"] == key.as_str()).unwrap().clone();
    assert_eq!(excluded["severity"], "exclusion");
    assert!(excluded["text"].as_str().unwrap().starts_with("Excluded warning: "));
    assert_eq!(excluded["comment"], "checked by hand");
    assert_eq!(after["exclusions"], json!(before["exclusions"].as_u64().unwrap() + 1));
    assert_eq!(after["warnings"], json!(before["warnings"].as_u64().unwrap() - 1));
    let shown = engine.query("drc.markers", &json!({})).unwrap();
    assert!(shown["pages"][0]["markers"].as_array().unwrap().iter().all(|m| m["key"] != key.as_str()));

    engine.undo();
    assert_eq!(engine.query("drc.markers", &all).unwrap(), before);
    engine.redo();
    engine.save().unwrap();
    let project: Value = serde_json::from_str(&fs::read_to_string(dir.join("pic_programmer.kicad_pro")).unwrap()).unwrap();
    assert_eq!(project["board"]["design_settings"]["drc_exclusions"], json!([[key, "checked by hand"]]));

    let reopened = Engine::open(&dir.join("pic_programmer.kicad_pro")).unwrap();
    assert_eq!(reopened.query("drc.markers", &all).unwrap(), after);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn drc_ignored_test_leaves_the_lists() {
    let (mut engine, dir) = open("drc-ignore");
    let before = engine.query("drc.markers", &json!({})).unwrap();
    let ignored = before["ignored"]["tests"].as_array().unwrap().len();
    apply(&mut engine, "drc.set_severity", json!({ "code": "lib_footprint_issues", "severity": "ignore" }));
    let after = engine.query("drc.markers", &json!({ "severities": ["error", "warning", "exclusion"] })).unwrap();
    assert!(after["pages"][0]["markers"].as_array().unwrap().iter().all(|m| !m["key"].as_str().unwrap().starts_with("lib_footprint_issues|")));
    let tests = after["ignored"]["tests"].as_array().unwrap();
    assert_eq!(tests.len(), ignored + 1);
    assert!(tests.iter().any(|t| t["code"] == "lib_footprint_issues" && t["text"].as_str().unwrap().starts_with(" \u{2022} ")));
    assert_eq!(after["ignored"]["title"], format!("Ignored Tests ({})", ignored + 1));
    engine.save().unwrap();
    let project: Value = serde_json::from_str(&fs::read_to_string(dir.join("pic_programmer.kicad_pro")).unwrap()).unwrap();
    assert_eq!(project["board"]["design_settings"]["rule_severities"]["lib_footprint_issues"], "ignore");
    let refused = engine.apply_batch(&[Call { command: "drc.set_severity".to_string(), args: json!({ "code": "no_such_test", "severity": "error" }) }]);
    assert!(refused.is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_rule_matches_the_items_of_its_constraint_that_its_condition_accepts() {
    let (engine, dir) = open("rule-matches");
    let board = engine.design().pcb();
    let gnd = board.nets.iter().position(|name| name == "GND").expect("pic_programmer has a GND net") as i32;
    let tracks = board.tracks.iter().filter(|track| match track {
        crate::pcb::track::BoardTrack::Track(track) => track.net == gnd,
        crate::pcb::track::BoardTrack::Via(via) => via.net == gnd,
    });
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == gnd);
    let routing = tracks.count() + pads.count();
    let rules = |constraint: &str| format!("(version 1)\n(rule \"gnd\"\n    (constraint {constraint})\n    (condition \"A.NetName == 'GND'\"))\n");
    let matches = |text: String, index: i64| engine.query("drc_rules.matches", &json!({ "text": text, "index": index }));
    let found = matches(rules("track_width (min 0.2mm)"), 0).unwrap();
    assert_eq!((found["rule"].clone(), found["count"].as_u64()), (json!("gnd"), Some(routing as u64)));
    assert_eq!(found["items"].as_array().unwrap().len(), routing);
    let vias = board.tracks.iter().filter(|track| matches!(track, crate::pcb::track::BoardTrack::Via(via) if via.net == gnd)).count();
    let pad_holes = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == gnd && pad.padstack.drill.size.x > 0).count();
    let holes = matches(rules("hole_size (min 0.2mm)"), 0).unwrap();
    assert_eq!(holes["count"].as_u64(), Some((vias + pad_holes) as u64));
    assert!(matches(rules("track_width (min 0.2mm)"), 1).is_err());
    assert!(matches("(version 1)\n(rule \"broken\" (condition \"A.NetName ==\") (constraint track_width (min 1mm)))".to_string(), 0).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_rules_file_refuses_the_run() {
    let (_engine, dir) = open("broken-rules");
    fs::write(dir.join("pic_programmer.kicad_dru"), "(version 1)(rule \"x\" (constraint clearance (min 0.2mm)) (condition \"A.NetClass == 'HV'\"").unwrap();
    let engine = Engine::open(&dir.join("pic_programmer.kicad_pro")).unwrap();
    let refused = engine.query("drc.markers", &json!({})).unwrap_err().to_string();
    assert!(refused.starts_with("DRC incomplete: could not compile custom design rules."), "{refused}");
    let report = engine.query("drc.report", &json!({})).unwrap_err().to_string();
    assert!(report.starts_with("DRC incomplete"), "{report}");
    let listed = engine.ax().listed_check(false).expect_err("a script gets no empty list").cause;
    assert!(listed.starts_with("DRC incomplete"), "{listed}");
    let numbered = engine.ax().violation(1, crate::ax::Checked::Drc).err().expect("no violation is numbered").cause;
    assert!(numbered.starts_with("DRC incomplete"), "{numbered}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parity_uses_the_open_schematic_and_refuses_when_it_cannot_read_one() {
    let (mut engine, dir) = open("parity-open");
    let reference = engine.design().pcb().footprints[0].reference().to_owned();
    apply(&mut engine, "symbol.assign_footprints", json!({ "assignments": [{ "reference": reference, "footprint": "Device:R" }] }));
    let markers = engine.query("drc.markers", &json!({ "parity": true })).unwrap();
    let parity = markers["pages"][2]["markers"].as_array().unwrap();
    assert!(parity.iter().any(|marker| marker["text"].as_str().unwrap().contains("doesn't match footprint given by symbol (Device:R)")), "{parity:?}");
    fs::remove_file(dir.join("pic_programmer.kicad_sch")).unwrap();
    engine.design.schematic = None;
    let refused = engine.query("drc.markers", &json!({ "parity": true })).unwrap_err().to_string();
    assert!(refused.starts_with("parity: cannot read"), "{refused}");
    assert!(refused.contains("pic_programmer.kicad_sch"), "{refused}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_exclusion_key_must_parse() {
    let (mut engine, dir) = open("key-parse");
    add_dangling_label(&mut engine);
    add_small_silk(&mut engine);
    let revision = engine.revision();
    let erc = format!("{:?}", engine.apply_batch(&[Call { command: "erc.exclude".to_string(), args: json!({ "marker": "pin_not_connected|garbage" }) }]).unwrap_err());
    assert!(erc.contains("not a marker key; use a key listed by erc.markers"), "{erc}");
    let drc = format!("{:?}", engine.apply_batch(&[Call { command: "drc.exclude".to_string(), args: json!({ "marker": "clearance|garbage" }) }]).unwrap_err());
    assert!(drc.contains("not the key of a DRC marker"), "{drc}");
    let markers = engine.query("erc.markers", &json!({})).unwrap();
    let key = first_marker(&markers)["key"].as_str().unwrap().to_string();
    let trailing = format!("{:?}", engine.apply_batch(&[Call { command: "erc.exclude".to_string(), args: json!({ "marker": format!("{key}|garbage") }) }]).unwrap_err());
    assert!(trailing.contains("not a marker key"), "{trailing}");
    assert_eq!(engine.revision(), revision, "a rejected key changes nothing");
    for (query, command) in [("erc.markers", "erc.exclude"), ("drc.markers", "drc.exclude")] {
        let listed = engine.query(query, &json!({})).unwrap();
        for key in listed["pages"].as_array().into_iter().flatten().flat_map(|page| page["markers"].as_array().into_iter().flatten()).filter_map(|marker| marker["key"].as_str()) {
            engine.apply_batch(&[Call { command: command.to_string(), args: json!({ "marker": key }) }]).unwrap_or_else(|refused| panic!("{command} takes the listed key {key}: {refused:?}"));
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
