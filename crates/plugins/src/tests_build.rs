use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use kelvin_engine::core::Engine;
use serde_json::json;

use crate::Mode;
use crate::tests::{error, go, value};

const SCHEMATIC: &str = "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"eeeeeeee-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))\n";

#[test]
fn a_connected_pin_without_a_copper_pad_refuses_the_whole_board_before_placement() {
    let (_dir, mut engine) = project("build-pin-without-pad");
    let script = r#"return kelvin.build({
      parts:[{ref:"J1",symbol:"Connector_Generic:Conn_01x03",footprint:"Resistor_SMD:R_0603_1608Metric"},
             {ref:"R2",pick:"res 1k 0603"}],
      nets:{BUS:["J1.3","R2.1"]},board:{place:"auto",size_mm:[25,25]}
    })"#;
    let reply = value(go(&mut engine, script, Mode::Apply));
    assert_eq!(reply["error"], "spec", "{reply}");
    assert_eq!(reply["problems"][0]["part"], "J1");
    assert_eq!(reply["problems"][0]["net"], "BUS");
    assert_eq!(reply["problems"][0]["missing_pad"], "3");
    assert_eq!(engine.design().pcb().footprints.len(), 0);
    let valid = script.replace("Resistor_SMD:R_0603_1608Metric", "Connector_PinHeader_2.54mm:PinHeader_1x03_P2.54mm_Vertical");
    let fixed = value(go(&mut engine, &valid, Mode::Apply));
    assert_eq!(fixed["placed"], 2, "{fixed}");
}

const CREATE_LOCAL_FOO: &str = r#"kelvin.lib.create({library:"Local", register:true, brief:true, name:"Foo", reference:"J",
  package:{type:"connector", rows:1, columns:2, pitch:2.54, body:[5.08,2.54], pad:[1.7,1.7], drill:1.0},
  pins:[{number:1,name:"A",type:"passive"},{number:2,name:"B",type:"passive"}]})"#;
const CREATE_LOCAL_BAR: &str = r#"kelvin.lib.create({library:"Local", register:true, brief:true, name:"Bar", reference:"J",
  package:{type:"connector", rows:1, columns:3, pitch:2.54, body:[7.62,2.54], pad:[1.7,1.7], drill:1.0},
  pins:[{number:1,name:"A",type:"passive"},{number:2,name:"B",type:"passive"},{number:3,name:"C",type:"passive"}]})"#;
const BUILD_FOO: &str = r#"kelvin.build({parts: [{ref: "J1", symbol: "Local:Foo", footprint: "Local:Foo"}]})"#;

fn files_under(dir: &std::path::Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

#[test]
fn issue_40_a_preview_builds_from_the_library_it_created_and_a_second_create_adds_to_it() {
    let (_dir, mut engine) = project("build-own-library-preview");
    let script = format!(
        r#"const foo = {CREATE_LOCAL_FOO};
        const bar = {CREATE_LOCAL_BAR};
        const again = (() => {{ try {{ {CREATE_LOCAL_FOO}; return "created twice"; }} catch (e) {{ return e.cause; }} }})();
        const built = kelvin.build({{parts: [{{ref: "J1", symbol: "Local:Foo", footprint: "Local:Foo"}}, {{ref: "J2", symbol: "Local:Bar", footprint: "Local:Bar"}}]}});
        return {{foo_created: foo.library_created, bar_created: bar.library_created, notes: bar.notes, again, placed: built.placed, local: kelvin.lib.libraries({{kind: "symbol", match: "Local"}}).libraries.map(row => row.count)}}"#
    );
    let reply = value(go(&mut engine, &script, Mode::Preview));
    assert_eq!(reply["foo_created"], true, "{reply}");
    assert_eq!(reply["bar_created"], false, "{reply}");
    assert!(reply["again"].as_str().unwrap().contains("Local:Foo already exists"), "{reply}");
    assert_eq!(reply["placed"], 2, "{reply}");
    assert_eq!(reply["local"], json!([2]), "{reply}");
    assert!(!reply["notes"].to_string().contains("preview writes nothing"), "{reply}");
}

#[test]
fn issue_40_a_preview_leaves_the_project_folder_byte_identical_and_its_library_ends_with_the_run() {
    let (dir, mut engine) = project("build-own-library-leaves-nothing");
    let before = files_under(&dir);
    let preview = value(go(&mut engine, &format!("{CREATE_LOCAL_FOO}; return {BUILD_FOO}"), Mode::Preview));
    assert_eq!(preview["placed"], 1, "{preview}");
    assert_eq!(files_under(&dir), before);

    let later = value(go(&mut engine, &format!("return {BUILD_FOO}"), Mode::Preview));
    assert!(later["problems"][0]["why"].as_str().unwrap().contains("no symbol library is named \"Local\""), "{later}");
    assert_eq!(files_under(&dir), before);
}

#[test]
fn issue_42_a_pin_row_has_the_pin_number_and_an_unknown_field_is_refused_as_for_a_symbol_row() {
    let (_dir, mut engine) = project("find-pin-fields");
    value(go(&mut engine, r#"return kelvin.build({parts: [{ref: "R1", symbol: "Device:R"}], unused: "leave"})"#, Mode::Apply));
    let pins = value(go(&mut engine, r#"return kelvin.find({kind: "pin", ref: "R1", fields: ["ref", "number", "name"]})"#, Mode::Apply));
    let mut numbers: Vec<&str> = pins["pins"].as_array().unwrap().iter().map(|row| row["number"].as_str().unwrap()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, ["1", "2"], "{pins}");
    for kind in ["pin", "symbol"] {
        let refused = error(go(&mut engine, &format!(r#"return kelvin.find({{kind: "{kind}", ref: "R1", fields: ["bogus"]}})"#), Mode::Apply));
        assert!(refused.contains("\"bogus\" is not a field of a") && refused.contains(&format!("{kind} row")), "{refused}");
    }
}

#[test]
fn resolving_parts_keeps_pin_65_and_flags_a_wrong_package_without_guessing() {
    let (_dir, mut engine) = project("resolve-parts");
    let reply = value(go(&mut engine, r#"return kelvin.lib.resolve([
      "ESP32-S3-MINI-1", "Device:Missing_Kelvin_Test", "LP5907",
      {symbol:"Connector_Generic:Conn_01x03", footprint:"Resistor_SMD:R_0603_1608Metric"},
      {pick:"cap 100nF 0603"}
    ])"#, Mode::Apply));
    assert_eq!(reply[0]["symbol"], "RF_Module:ESP32-S3-MINI-1");
    assert_eq!(reply[0]["footprint"], "RF_Module:ESP32-S2-MINI-1");
    assert_eq!(reply[0]["footprint_source"], "symbol");
    assert_eq!(reply[0]["keepouts"][0]["box_mm"], json!([-22.7, -24.75, 22.7, -5.25]));
    assert!(reply[0]["keepouts"][0]["forbids"].as_array().unwrap().contains(&json!("tracks")));
    assert_eq!(reply[3]["footprint_source"], "request");
    assert!(reply[3].get("keepouts").is_none());
    assert!(reply[0]["pins"].as_array().unwrap().iter().any(|p| p["name"] == "GND" && p["number"] == "65"));
    assert_eq!(reply[1]["status"], "error");
    assert_eq!(reply[2]["status"], "choose");
    assert!(reply[2].get("symbol").is_none());
    assert_eq!(reply[3]["missing_pads"], json!(["3"]));
    assert_eq!(reply[4]["symbol"], "Device:C");
    assert_eq!(reply[4]["status"], "numbers_match");
    let selected = value(go(&mut engine, r#"return kelvin.lib.resolve([
        {symbol:"Connector_Generic:Conn_01x03", footprint:"Resistor_SMD:R_0603_1608Metric"}
    ], {pins:["1","missing"]})"#, Mode::Apply));
    assert_eq!(selected[0]["pin_count"], 3);
    assert_eq!(selected[0]["pins"].as_array().unwrap().len(), 1);
    assert_eq!(selected[0]["pins"][0]["number"], "1");
    assert_eq!(selected[0]["unmatched"], json!(["missing"]));
    assert_eq!(selected[0]["missing_pads"], json!(["3"]));
}

const BOARD: &str = "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(generator_version \"10.0\")\n\t(general (thickness 1.6))\n\t(paper \"A4\")\n\t(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n\t(net 0 \"\")\n)\n";

pub(crate) fn project(name: &str) -> (PathBuf, Engine) {
    let dir = crate::testing::scratch(name);
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("t.kicad_sch"), SCHEMATIC).unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
    let engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    (dir, engine)
}

const SPEC: &str = r##"return kelvin.build({
  parts: [
    {ref: "J1", symbol: "Connector:USB_C_Receptacle_PowerOnly_6P", footprint: "Connector_USB:USB_C_Receptacle_GCT_USB4125-xx-x_6P_TopMnt_Horizontal"},
    {ref: "SW1", pick: "button"},
    {ref: "R1", pick: "res 330 0603"},
    {ref: "R2", pick: "res 10k 0603"},
    {ref: "D1", pick: "led 0603"},
    {ref: "C1", pick: "cap 100nF 0603"},
  ],
  nets: {
    "+5V": ["J1.A9", "J1.B9", "C1.1", "R1.1", "R2.1"],
    "GND": ["J1.A12", "J1.B12", "C1.2", "SW1.2"],
    "LED_A": ["R1.2", "D1.A"],
    "LED_K": ["D1.K", "SW1.1", "R2.2"],
  },
})"##;

fn netlist(engine: &Engine) -> String {
    let reply = engine.query("schematic.kicad_netlist", &json!({})).unwrap();
    reply["text"].as_str().unwrap().lines().filter(|line| !line.trim_start().starts_with("(date ")).collect::<Vec<_>>().join("\n")
}

fn value_after(text: &str, marker: &str) -> Option<String> {
    let rest = &text[text.find(marker)? + marker.len()..];
    if let Some(quoted) = rest.strip_prefix('"') {
        let end = quoted.find('"')?;
        Some(quoted[..end].to_owned())
    } else {
        let token: String = rest.chars().take_while(|c| !c.is_whitespace() && *c != ')' && *c != '(').collect();
        (!token.is_empty()).then_some(token)
    }
}

fn nets_of(text: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut nets: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    let mut from = text.find("(nets").unwrap_or(0);
    while from < text.len() {
        let name_at = text[from..].find("(name ").map(|at| from + at);
        let node_at = text[from..].find("(node").map(|at| from + at);
        match (name_at, node_at) {
            (Some(at), Some(node)) if at < node => {
                let Some(name) = value_after(&text[at..], "(name ") else { break };
                current = Some(name.trim_start_matches('/').to_owned());
                from = at + 6;
            }
            (_, Some(node)) => {
                if let (Some(net_name), Some(reference), Some(pin)) = (&current, value_after(&text[node..], "(ref "), value_after(&text[node..], "(pin ")) {
                    nets.entry(net_name.clone()).or_default().insert(format!("{reference}.{pin}"));
                }
                from = node + 5;
            }
            _ => break,
        }
    }
    nets
}

fn expected_nets() -> BTreeMap<String, BTreeSet<String>> {
    let pairs: [(&str, &[&str]); 4] = [
        ("+5V", &["J1.A9", "J1.B9", "C1.1", "R1.1", "R2.1"]),
        ("GND", &["J1.A12", "J1.B12", "C1.2", "SW1.2"]),
        ("LED_A", &["R1.2", "D1.2"]),
        ("LED_K", &["D1.1", "SW1.1", "R2.2"]),
    ];
    pairs.into_iter().map(|(name, pins)| (name.to_owned(), pins.iter().map(|pin| (*pin).to_owned()).collect())).collect()
}

fn spec_nets(engine: &Engine) -> BTreeMap<String, BTreeSet<String>> {
    let spec_refs = ["J1", "SW1", "R1", "R2", "D1", "C1"];
    let mut nets = nets_of(&netlist(engine));
    for pins in nets.values_mut() {
        pins.retain(|pin| spec_refs.iter().any(|reference| pin.starts_with(&format!("{reference}."))));
    }
    nets.retain(|name, pins| expected_nets().contains_key(name) && !pins.is_empty());
    nets
}

#[test]
fn build_gives_exactly_the_nets_of_the_spec_as_kicad_reads_them() {
    let (_dir, mut engine) = project("build-nets");
    let dry = value(go(&mut engine, &SPEC.replace("kelvin.build({", "kelvin.build({dry_run: true, "), Mode::Apply));
    assert_eq!(dry["parts"], json!(6), "{dry}");
    assert_eq!(dry["placed"], json!(6), "{dry}");
    assert!(!engine.can_undo(), "dry_run changes nothing");
    assert_eq!(value(go(&mut engine, "return kelvin.find({kind: \"symbol\"}).length", Mode::Apply)), json!(0));
    let reply = value(go(&mut engine, SPEC, Mode::Apply));
    assert_eq!(reply["parts"], json!(6), "{reply}");
    assert_eq!(reply["placed"], json!(6), "{reply}");
    assert_eq!(reply["kept"], json!(0), "{reply}");
    assert_eq!(reply["labels"], json!(5), "signal pins only: {reply}");
    assert_eq!(reply["power_symbols"], json!(9), "one per rail pin place and one flag per rail: {reply}");
    assert_eq!(reply["no_connects"], json!(3), "J1 A5, B5 and SH: {reply}");
    assert_eq!(reply["nets"], json!(4), "{reply}");
    assert_eq!(reply["rails"], json!(["+5V", "GND"]), "{reply}");
    assert_eq!(reply["unresolved"], json!(["SW1"]), "the button pick has no footprint: {reply}");
    assert_eq!(reply["board_net_names"], json!({"LED_A": "/LED_A", "LED_K": "/LED_K"}), "{reply}");
    assert_eq!(spec_nets(&engine), expected_nets());
}

#[test]
fn changing_a_kept_value_or_package_never_reports_a_successful_rebuild() {
    let (_dir, mut engine) = project("kept-values");
    value(go(&mut engine, SPEC, Mode::Apply));
    let before = netlist(&engine);
    let depth = engine.undo_depth();
    let script = SPEC.replace("res 330 0603", "res 1k 0805");
    let clash = value(go(&mut engine, &script, Mode::Apply));
    assert_eq!(clash["error"], "spec", "{clash}");
    let fields = clash["problems"].as_array().unwrap();
    assert_eq!(fields.len(), 2, "{clash}");
    assert_eq!(fields[0]["part"], "R1");
    assert_eq!(fields[0]["field"], "value");
    assert_eq!(fields[0]["current"], "330");
    assert_eq!(fields[0]["requested"], "1k");
    assert_eq!(fields[1]["field"], "footprint");
    assert_eq!(fields[1]["current"], "Resistor_SMD:R_0603_1608Metric");
    assert_eq!(fields[1]["requested"], "Resistor_SMD:R_0805_2012Metric");
    let explicit = SPEC.replace("pick: \"res 330 0603\"", "symbol:\"Device:R\", value:\"22k\"");
    let changed = value(go(&mut engine, &explicit, Mode::Apply));
    assert_eq!(changed["problems"][0]["requested"], "22k");
    let no_fields = SPEC.replace("pick: \"res 330 0603\"", "symbol:\"Device:R\"");
    let same = value(go(&mut engine, &no_fields, Mode::Apply));
    assert_eq!(same["kept"], 6, "{same}");
    assert_eq!(netlist(&engine), before);
    assert_eq!(engine.undo_depth(), depth);
}

#[test]
fn build_collects_misspelled_fields_and_stops_before_placing_parts() {
    let (_dir, mut engine) = project("build-keys");
    let before = netlist(&engine);
    let script = SPEC.replace("parts: [", "dryRun:true, finsh:true, parts: [").replace("ref: \"R1\"", "ref:\"R1\", valeu:\"1k\", package:\"0805\"");
    let failed = value(go(&mut engine, &script, Mode::Apply));
    assert_eq!(failed["error"], "spec", "{failed}");
    let keys: Vec<_> = failed["problems"].as_array().unwrap().iter().map(|r| r["field"].as_str().unwrap()).collect();
    assert_eq!(keys, ["dryRun","finsh","valeu","package"]);
    assert_eq!(failed["problems"][2]["part"], "R1");
    assert_eq!(netlist(&engine), before);
    assert_eq!(engine.undo_depth(), 0);
}

#[test]
fn a_structured_value_cannot_write_object_object_to_the_schematic() {
    let (_dir, mut engine) = project("build-text-fields");
    let bad = SPEC.replace("ref: \"R1\"", "ref:\"R1\", value:{ohms:330}").replace("ref: \"R2\"", "ref:\"R2\", symbol:true");
    let failed = value(go(&mut engine, &bad, Mode::Apply));
    assert_eq!(failed["error"], "spec", "{failed}");
    assert_eq!(failed["problems"][0]["field"], "value");
    assert_eq!(failed["problems"][0]["part"], "R1");
    assert_eq!(failed["problems"][1]["field"], "symbol");
    assert_eq!(failed["problems"][1]["part"], "R2");
    assert_eq!(engine.undo_depth(), 0);
    let ok = SPEC.replace("ref: \"R1\"", "ref:\"R1\", value:0");
    assert_eq!(value(go(&mut engine, &ok, Mode::Apply))["placed"], 6);
    let zero = value(go(&mut engine, "return kelvin.find('symbol',{ref:'R1'}).symbols[0].value", Mode::Apply));
    assert_eq!(zero, "0");
}

#[test]
fn build_twice_changes_nothing() {
    let (_dir, mut engine) = project("build-twice");
    value(go(&mut engine, SPEC, Mode::Apply));
    let before = netlist(&engine);
    assert_eq!(engine.undo_depth(), 1);
    let second = value(go(&mut engine, SPEC, Mode::Apply));
    assert_eq!(second["placed"], json!(0), "{second}");
    assert_eq!(second["kept"], json!(6), "{second}");
    assert_eq!(second["labels"], json!(0), "{second}");
    assert_eq!(second["power_symbols"], json!(0), "{second}");
    assert_eq!(second["no_connects"], json!(0), "{second}");
    assert_eq!(netlist(&engine), before);
    assert_eq!(engine.undo_depth(), 1, "the second build is not an undo step");
}

#[test]
fn a_spec_with_an_unknown_pin_name_lists_every_problem_at_once() {
    let (_dir, mut engine) = project("build-problems");
    let bad = SPEC.replace("\"D1.A\"", "\"D1.ZZ\"").replace("\"SW1.1\"", "\"SW1.9\"").replace("\"R2.1\"]", "\"R2.1\", \"R2.2\"]");
    let reply = value(go(&mut engine, &bad, Mode::Apply));
    assert_eq!(reply["error"], json!("spec"), "{reply}");
    let problems = reply["problems"].as_array().unwrap();
    assert!(problems.len() >= 3, "{reply}");
    let whys: Vec<&str> = problems.iter().filter_map(|problem| problem["why"].as_str()).collect();
    assert!(whys.iter().any(|why| why.contains("ZZ")), "{reply}");
    assert!(whys.iter().any(|why| why.contains("SW1") && why.contains("9")), "{reply}");
    assert!(whys.iter().any(|why| why.contains("already in net")), "{reply}");
    assert!(problems.iter().all(|problem| problem["fix"].as_str().is_some_and(|fix| !fix.is_empty())), "{reply}");
    assert!(!engine.can_undo(), "a refused spec changes nothing");
}

#[test]
fn a_failing_build_changes_nothing() {
    let (_dir, mut engine) = project("build-failing");
    value(go(&mut engine, SPEC, Mode::Apply));
    let before = netlist(&engine);
    let depth = engine.undo_depth();
    let conflict = SPEC.replace("{ref: \"R1\", pick: \"res 330 0603\"}", "{ref: \"R1\", symbol: \"Device:C\"}");
    let reply = value(go(&mut engine, &conflict, Mode::Apply));
    assert_eq!(reply["error"], json!("spec"), "{reply}");
    assert_eq!(reply["problems"][0]["part"], json!("R1"), "{reply}");
    assert_eq!(netlist(&engine), before);
    assert_eq!(engine.undo_depth(), depth);
}

#[test]
fn adding_a_subcircuit_to_powered_rails_keeps_one_driver_per_net() {
    let (_dir, mut engine) = project("build-add-on");
    value(go(&mut engine, SPEC, Mode::Apply));
    let add = r#"return kelvin.build({parts: [{ref:"C2", pick:"cap 1uF 0603"}, {ref:"C3", pick:"cap 1uF 0603"}],
        nets: {"+5V":["C2.1"], "GND":["C2.2","C3.2"], "+3V3":["C3.1"]}})"#;
    let reply = value(go(&mut engine, add, Mode::Apply));
    assert_eq!(reply["power_symbols"], json!(5), "{reply}");
    let erc = value(go(&mut engine, "return kelvin.erc()", Mode::Apply));
    assert_eq!(erc["errors"], json!(0), "{erc}");
    let flags = value(go(&mut engine, "return [...kelvin.find({kind:'pin', ref:'#FLG*'})].map(p=>p.net).sort()", Mode::Apply));
    assert_eq!(flags, json!(["+3V3", "+5V", "GND"]));
}

#[test]
fn a_built_schematic_has_one_name_per_rail_and_no_erc_error() {
    let (_dir, mut engine) = project("build-flag");
    value(go(&mut engine, SPEC, Mode::Apply));
    let grown = SPEC
        .replace("{ref: \"C1\", pick: \"cap 100nF 0603\"},", "{ref: \"C1\", pick: \"cap 100nF 0603\"}, {ref: \"C2\", pick: \"cap 100nF 0603\"},")
        .replace("\"R2.1\"]", "\"R2.1\", \"C2.1\"]")
        .replace("\"SW1.2\"]", "\"SW1.2\", \"C2.2\"]");
    for spec in [None, Some(&grown)] {
        if let Some(spec) = spec {
            let reply = value(go(&mut engine, spec, Mode::Apply));
            assert_eq!(reply["placed"], json!(1), "{reply}");
        }
        let erc = value(go(&mut engine, "return kelvin.erc()", Mode::Apply));
        assert_eq!(erc["errors"], json!(0), "{erc}");
        let rules: Vec<&str> = erc["rules"].as_array().unwrap().iter().filter_map(|rule| rule["rule"].as_str()).collect();
        assert!(!rules.contains(&"same_local_global_label") && !rules.contains(&"power_pin_not_driven"), "{erc}");
    }
    let nets = nets_of(&netlist(&engine));
    assert!(nets["+5V"].contains("C2.1") && nets["+5V"].contains("R1.1"), "{nets:?}");
    let gap = value(go(&mut engine, "const pins = kelvin.find({kind: \"pin\", fields: [\"ref\", \"y\"], limit: 1000}); const ys = (added) => pins.filter((pin) => (pin.ref === \"C2\") === added).map((pin) => pin.y); return [Math.min(...ys(false)), Math.max(...ys(false)), Math.min(...ys(true))]", Mode::Apply));
    assert!(gap[0].as_f64().unwrap() > 0.0, "the first parts are on the sheet: {gap}");
    assert!(gap[2].as_f64().unwrap() > gap[1].as_f64().unwrap(), "the added part is below the earlier ones: {gap}");
}

const BOARD_SPEC: &str = r##"const r = kelvin.build({
  parts: [
    {ref: "J1", symbol: "Connector:USB_C_Receptacle_PowerOnly_6P", footprint: "Connector_USB:USB_C_Receptacle_GCT_USB4125-xx-x_6P_TopMnt_Horizontal"},
    {ref: "U1", symbol: "Regulator_Linear:AP2112K-3.3"},
    {ref: "C1", pick: "cap 100nF 0603"},
    {ref: "C2", pick: "cap 100nF 0603"},
    {ref: "R1", pick: "res 10k 0603"},
  ],
  nets: {
    "+5V": ["J1.A9", "J1.B9", "U1.1", "C1.1", "R1.1"],
    "GND": ["J1.A12", "J1.B12", "U1.2", "C2.2"],
    "+3V3": ["U1.5", "C2.1"],
    "EN": ["U1.3", "R1.2"],
  },
  board: {place: "auto", size_mm: [40, 30], holes: 4},
});
const pads = kelvin.pads(["U1"]);
const at = (number) => pads.find((pad) => String(pad.number) === number);
const dist = (cap, pad) => Math.hypot(cap.x - pad.x, cap.y - pad.y) / 1e6;
return {board: r.board, unresolved: r.unresolved, c1_vin: dist(kelvin.footprint("C1"), at("1")), c2_gnd: dist(kelvin.footprint("C2"), at("2")), c2_vout: dist(kelvin.footprint("C2"), at("5"))};"##;

#[test]
fn the_first_placement_puts_decoupling_near_its_pin() {
    let (_dir, mut engine) = project("build-placement");
    let reply = value(go(&mut engine, BOARD_SPEC, Mode::Apply));
    assert_eq!(reply["board"]["footprints"], json!(5), "{reply}");
    use kelvin_engine::pcb::footprint::{FP_BOARD_ONLY, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES};
    let excluded = FP_EXCLUDE_FROM_BOM | FP_EXCLUDE_FROM_POS_FILES;
    for reference in ["H1", "H2", "H3", "H4"] {
        let hole = engine.design().pcb().footprints.iter().find(|fp| fp.reference() == reference).unwrap();
        assert_eq!(hole.attributes & (excluded | FP_BOARD_ONLY), excluded, "{reference} must take part in parity and stay out of assembly files");
    }
    assert_eq!(reply["board"]["outside_outline"], json!([]), "{reply}");
    assert_eq!(reply["board"]["courtyard_overlaps"], json!(0), "{reply}");
    assert_eq!(reply["unresolved"], json!([]), "{reply}");
    let vin = reply["c1_vin"].as_f64().unwrap();
    let gnd = reply["c2_gnd"].as_f64().unwrap();
    let vout = reply["c2_vout"].as_f64().unwrap();
    assert!(vin <= 6.0, "C1 ends {vin} mm from U1.1");
    assert!(gnd.min(vout) <= 6.0, "C2 ends {} mm from its U1 pin", gnd.min(vout));
}

#[test]
fn a_pin_one_anchor_keeps_the_whole_header_inside_the_outline() {
    let (_dir, mut engine) = project("build-pin-one");
    let reply = value(go(&mut engine, r#"const result = kelvin.build({
      parts:[{ref:"J1",symbol:"Connector_Generic:Conn_01x06",footprint:"Connector_PinHeader_2.54mm:PinHeader_1x06_P2.54mm_Vertical"}],
      board:{place:"auto",size_mm:[22,24],holes:4}
    });
    return {board:result.board, ys:kelvin.pads(["J1"]).map(p=>p.y/1e6)}"#, Mode::Apply));
    assert_eq!(reply["board"]["outside_outline"], json!([]), "{reply}");
    let ys = reply["ys"].as_array().unwrap();
    assert_eq!(ys.len(), 6);
    assert!(ys.iter().all(|y| (102.0..122.0).contains(&y.as_f64().unwrap())), "{reply}");
    assert_eq!(reply["board"]["courtyard_overlaps"], 0, "{reply}");
}

#[test]
fn an_explicit_board_anchor_reserves_space_and_invalid_anchors_prevent_partial_builds() {
    let (_dir, mut engine) = project("build-anchors");
    let script = r#"return kelvin.build({
      parts:[{ref:"R1",pick:"res 10k 0603"},{ref:"R2",pick:"res 1k 0603"}],
      board:{place:"auto",size_mm:[20,20],holes:1,anchors_mm:{H1:[116,116],R2:[103.55,102.8]}}
    })"#;
    for bad in ["R5:[110,110]", "R1:[12]", "R2:[500,110]"] {
        let reply = value(go(&mut engine, &script.replace("R2:[103.55,102.8]", bad), Mode::Apply));
        assert_eq!(reply["error"], "spec", "{reply}");
        assert_eq!(engine.design().pcb().footprints.len(), 0);
    }
    let reply = value(go(&mut engine, script, Mode::Apply));
    assert_eq!(reply["board"]["outside_outline"], json!([]), "{reply}");
    assert_eq!(reply["board"]["courtyard_overlaps"], 0, "{reply}");
    let fp = engine.design().pcb().footprints.iter().find(|fp| fp.reference() == "R2").unwrap();
    assert_eq!((fp.pos.x, fp.pos.y), (103550000, 102800000));
    let hole = engine.design().pcb().footprints.iter().find(|fp| fp.reference() == "H1").unwrap();
    assert_eq!((hole.pos.x, hole.pos.y), (116000000, 116000000));
}

#[test]
fn a_rotated_anchor_reserves_its_actual_courtyard_and_names_the_two_open_pads() {
    let (_dir, mut engine) = project("build-angle");
    let script = r#"return kelvin.build({
      parts:[{ref:"R1",pick:"res 10k 0603"},{ref:"R2",pick:"res 1k 0603"}],
      nets:{SIG:["R1.1","R2.2"]},
      board:{place:"auto",size_mm:[20,20],anchors_mm:{R1:[105,110,90]}}
    })"#;
    let bad = value(go(&mut engine, &script.replace("110,90","110,45"), Mode::Apply));
    assert_eq!(bad["error"], "spec");
    assert_eq!(engine.design().pcb().footprints.len(), 0);
    let reply = value(go(&mut engine, script, Mode::Apply));
    assert_eq!(reply["board"]["courtyard_overlaps"], 0, "{reply}");
    let pads = value(go(&mut engine, r#"return kelvin.find({kind:"pad",ref:"R1",fields:["x","y"]}).pads"#, Mode::Apply));
    assert_eq!(pads[0]["x"].as_f64(), Some(105.0));
    assert_eq!(pads[1]["x"].as_f64(), Some(105.0));
    let mut y = [pads[0]["y"].as_f64().unwrap(), pads[1]["y"].as_f64().unwrap()];
    y.sort_by(f64::total_cmp);
    assert_eq!(y, [109.175, 110.825]);
    let opens = value(go(&mut engine, "return kelvin.board.opens()", Mode::Apply));
    assert_eq!(opens["nets"], json!({"/SIG":1}));
    let edge = &opens["edges"][0];
    let mut names = [edge["source"]["pad"].as_str().unwrap(), edge["target"]["pad"].as_str().unwrap()];
    names.sort();
    assert_eq!(names, ["R1.1", "R2.2"]);
    let counts = value(go(&mut engine, "return kelvin.board.opens({limit:0})", Mode::Apply));
    assert_eq!(counts["edges"], json!([]));
    assert_eq!(counts["total"], 1);
    let page = value(go(&mut engine, "return kelvin.board.opens({nets:['/SIG'],limit:1})", Mode::Apply));
    assert_eq!(page, opens);
    assert!(go(&mut engine, "return kelvin.board.opens({nets:['/SIG','missing']})", Mode::Apply).result.is_err());
    assert!(go(&mut engine, "return kelvin.board.opens({limit:-1})", Mode::Apply).result.is_err());
}

#[test]
fn a_second_build_leaves_moved_footprints_where_they_are() {
    let (_dir, mut engine) = project("build-moved");
    value(go(&mut engine, BOARD_SPEC, Mode::Apply));
    value(go(&mut engine, "kelvin.apply(\"board.set_footprint_properties\", {selection: [\"R1\"], x: 128000000, y: 121000000}); return 0", Mode::Apply));
    let again = value(go(&mut engine, BOARD_SPEC, Mode::Apply));
    assert_eq!(again["board"]["footprints"], json!(5), "{again}");
    let at = value(go(&mut engine, "const r = kelvin.footprint(\"R1\"); return [r.x, r.y]", Mode::Apply));
    assert_eq!(at, json!([128000000, 121000000]), "R1 was moved back");
}

const STACKED_SPEC: &str = r##"kelvin.build({
  parts: [{ref: "U1", symbol: "RF_Module:ESP32-S3-MINI-1"}, {ref: "C1", pick: "cap 100nF 0603"}],
  nets: {"GND": ["U1.1", "C1.2"], "+3V3": ["U1.3", "C1.1"]},
});
const at = (x, y) => `${Math.round(x * 100)},${Math.round(y * 100)}`;
const wired = new Set(kelvin.find({kind: "pin", fields: ["net", "x", "y"], limit: 1000}).filter((pin) => pin.net === "GND" || pin.net === "+3V3").map((pin) => at(pin.x, pin.y)));
const marks = kelvin.items({kind: "no_connect"}).map((mark) => at(mark.x / 1e6, mark.y / 1e6));
return {marks: marks.length, spots: new Set(marks).size, on_wired: marks.filter((mark) => wired.has(mark)).length};"##;

#[test]
fn a_pin_stacked_under_a_connected_pin_gets_no_no_connect() {
    let (_dir, mut engine) = project("build-stacked");
    let reply = value(go(&mut engine, STACKED_SPEC, Mode::Apply));
    assert_eq!(reply["on_wired"], json!(0), "{reply}");
    assert!(reply["marks"].as_u64().unwrap() > 30, "{reply}");
    assert_eq!(reply["marks"], reply["spots"], "one mark per place: {reply}");
}

const WROOM_SPEC: &str = r##"return kelvin.build({
  parts: [{ref: "U1", symbol: "RF_Module:ESP32-WROOM-32E"}, {ref: "U2", symbol: "Amplifier_Operational:LM358"}, {ref: "C1", pick: "cap 100nF 0603"}],
  nets: {"GND": ["U1.1", "U1.15", "U2.4", "C1.2"], "+3V3": ["U1.2", "U2.8", "C1.1"]},
  board: {place: "auto", size_mm: [80, 60]},
})"##;

#[test]
fn a_pad_number_of_a_stacked_pin_names_it_and_reaches_every_pad() {
    let (_dir, mut engine) = project("build-stacked-pad");
    let reply = value(go(&mut engine, WROOM_SPEC, Mode::Apply));
    assert_eq!(reply["parts"], json!(3), "{reply}");
    let gnd: BTreeSet<String> = ["U1.1", "U1.15", "U1.38", "U1.39", "U2.4", "C1.2"].into_iter().map(str::to_owned).collect();
    assert_eq!(nets_of(&netlist(&engine))["GND"], gnd);
    let pads = value(go(&mut engine, "return kelvin.pads([\"U1\"]).filter((pad) => [\"1\", \"15\", \"38\", \"39\"].includes(String(pad.number))).map((pad) => `${pad.number}=${pad.net}`)", Mode::Apply));
    let pads: BTreeSet<&str> = pads.as_array().unwrap().iter().filter_map(|pad| pad.as_str()).collect();
    assert_eq!(pads, BTreeSet::from(["1=GND", "15=GND", "38=GND", "39=GND"]));
}

#[test]
fn a_stacked_pin_cannot_be_split_between_nets() {
    let (_dir, mut engine) = project("build-stacked-split");
    let split = WROOM_SPEC.replace("\"+3V3\": [\"U1.2\",", "\"+3V3\": [\"U1.15\", \"U1.2\",").replace("\"U1.1\", \"U1.15\",", "\"U1.1\",");
    let repeated = WROOM_SPEC.replace("\"U1.15\",", "\"U1.1\",");
    let lone = WROOM_SPEC.replace("\"U1.1\", \"U1.15\",", "").replace("nets: {", "nets: {\"SIG\": [\"U1.1\", \"U1.15\"], ");
    for (spec, why) in [(split, "U1.[1,15,38,39] is already in net GND"), (repeated, "listed twice"), (lone, "net SIG has one pin")] {
        let reply = value(go(&mut engine, &spec, Mode::Apply));
        assert_eq!(reply["error"], json!("spec"), "{reply}");
        assert!(reply["problems"][0]["why"].as_str().unwrap().contains(why), "{why}: {reply}");
        assert!(!engine.can_undo(), "a refused spec changes nothing");
    }
}

fn custom_project(name: &str) -> (PathBuf, Engine) {
    let (dir, _) = project(name);
    let pin = |number: &str, pin_name: &str, y: &str| format!("(pin passive line (at -5.08 {y} 0) (length 2.54) (name \"{pin_name}\") (number \"{number}\"))");
    let pins = [pin("[1-2]", "A", "5.08"), pin("2", "B", "2.54"), pin("3", "SAME", "0"), pin("4", "SAME", "-2.54")].join(" ");
    let library = format!("(kicad_symbol_lib (version 20251024) (generator \"kicad_symbol_editor\") (symbol \"Tie\" (property \"Reference\" \"U\" (at 0 7.62 0)) (property \"Value\" \"Tie\" (at 0 -7.62 0)) (symbol \"Tie_1_1\" {pins})))\n");
    std::fs::write(dir.join("custom.kicad_sym"), library).unwrap();
    std::fs::write(dir.join("sym-lib-table"), "(sym_lib_table (version 7) (lib (name \"Custom\") (type \"KiCad\") (uri \"${KIPRJMOD}/custom.kicad_sym\") (options \"\") (descr \"\")))\n").unwrap();
    let engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    (dir, engine)
}

#[test]
fn a_custom_symbol_refuses_shared_pads_and_shared_names() {
    let (_dir, mut engine) = custom_project("build-stacked-custom");
    let spec = |nets: &str| format!("return kelvin.build({{parts: [{{ref: \"U1\", symbol: \"Custom:Tie\"}}], rails: [\"X\", \"Y\"], unused: \"leave\", nets: {nets}}})");
    for (nets, why) in [
        ("{X: [\"U1.A\"], Y: [\"U1.B\"]}", "pad 2 of U1 is already in net X"),
        ("{X: [\"U1.2\"]}", "U1.2 matches pins"),
        ("{X: [\"U1.SAME\"]}", "U1.SAME matches pins 3, 4"),
    ] {
        let reply = value(go(&mut engine, &spec(nets), Mode::Apply));
        assert_eq!(reply["error"], json!("spec"), "{reply}");
        assert!(reply["problems"][0]["why"].as_str().unwrap().contains(why), "{why}: {reply}");
        assert!(!engine.can_undo(), "a refused spec changes nothing");
    }
}

const TIED_SPEC: &str = r##"return kelvin.build({
  parts: [{ref: "U1", symbol: "Regulator_Switching:MIC2207"}],
  nets: {"+3V3": ["U1.2"], "GND": ["U1.3", "U1.4", "U1.13"]},
  board: {place: "auto", size_mm: [60, 40]},
})"##;

#[test]
fn a_passive_goes_beside_the_pad_of_a_stacked_pin() {
    let (_dir, mut engine) = project("build-stacked-near");
    value(go(&mut engine, TIED_SPEC, Mode::Apply));
    value(go(&mut engine, "kelvin.apply(\"board.set_footprint_properties\", {selection: [\"U1\"], x: 130000000, y: 120000000}); return 0", Mode::Apply));
    let grown = TIED_SPEC
        .replace("symbol: \"Regulator_Switching:MIC2207\"}", "symbol: \"Regulator_Switching:MIC2207\"}, {ref: \"C1\", pick: \"cap 100nF 0603\"}")
        .replace("[\"U1.2\"]", "[\"U1.2\", \"C1.1\"]")
        .replace("\"U1.13\"]", "\"U1.13\", \"C1.2\"]");
    value(go(&mut engine, &grown, Mode::Apply));
    let distance = value(go(&mut engine, "const pad = kelvin.pads([\"U1\"]).find((one) => String(one.number) === \"2\"); const cap = kelvin.footprint(\"C1\"); return Math.hypot(cap.x - pad.x, cap.y - pad.y) / 1e6", Mode::Apply));
    let distance = distance.as_f64().unwrap();
    assert!(distance <= 6.0, "C1 ends {distance} mm from U1 pad 2");
}

#[test]
fn the_published_build_example_resolves_every_footprint() {
    let (_dir, mut engine) = project("build-published");
    let example = crate::reference::TYPES.lines().find_map(|line| line.trim_start().strip_prefix("* kelvin.build(")).unwrap();
    let reply = value(go(&mut engine, &format!("return kelvin.build({example}"), Mode::Apply));
    assert_eq!(reply["unresolved"], json!([]), "{reply}");
    assert_eq!(reply["board"]["footprints"], json!(6), "{reply}");
}

const FINISH_SPEC: &str = r##"return kelvin.build({
  parts: [
    {ref: "J1", symbol: "Connector_Generic:Conn_01x02", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical"},
    {ref: "R1", pick: "res 1k 0603"},
    {ref: "D1", pick: "led 0603"},
  ],
  nets: {"+5V": ["J1.1", "R1.1"], "LED_A": ["R1.2", "D1.A"], "GND": ["D1.K", "J1.2"]},
  board: {place: "auto", size_mm: [30, 20], holes: 2},
  finish: {pour: {net: "GND", layers: ["F.Cu"]}},
})"##;

#[test]
fn the_four_lamp_bank_routes_without_a_board_wide_detour_or_moving_an_existing_design() {
    let (_dir, mut engine) = project("build-near-links");
    let bank = r#"const parts = [{ref:"J1",symbol:"Connector_Generic:Conn_01x05",footprint:"Connector_PinHeader_2.54mm:PinHeader_1x05_P2.54mm_Vertical"}];
        const nets = {GND:["J1.5"]};
        for (let i = 1; i <= 4; i++) {
          parts.push({ref:"R"+i,pick:"res 1k 0603"}, {ref:"D"+i,pick:"led 0603"});
          nets["IN"+i] = ["J1."+i, "R"+i+".1"];
          nets["OUT"+i] = ["R"+i+".2", "D"+i+".A"];
          nets.GND.push("D"+i+".K");
        }
        const built = kelvin.build({parts,nets,board:{place:"auto",size_mm:[32,25],holes:2},finish:{pour:{net:"GND",layers:["F.Cu","B.Cu"]}}});
        const tracks = kelvin.find({kind:"track",fields:["length"],limit:1000});
        return {built, mm:tracks.reduce((sum,part) => sum+part.length,0), vias:kelvin.find({kind:"via"}).matches}"#;
    let result = value(go(&mut engine, bank, Mode::Apply));
    assert_eq!(result["built"]["finish"]["unconnected"]["total"], 0, "{result}");
    assert!((0.0..100.0).contains(&result["mm"].as_f64().unwrap()), "the original routes used 143 mm: {result}");
    assert!(result["vias"].as_u64().unwrap() < 5, "{result}");
    let board = kelvin_engine::pcb::write_board(engine.design().pcb());
    let repeat = value(go(&mut engine, bank, Mode::Apply));
    assert_eq!(repeat["built"]["finish"]["unconnected"]["total"], 0, "{repeat}");
    assert!(repeat["built"]["finish"].get("repositioned").is_none());
    assert!(board == kelvin_engine::pcb::write_board(engine.design().pcb()));
}

#[test]
fn finish_connects_every_net_in_one_call_and_a_repeat_changes_nothing() {
    let (_dir, mut engine) = project("build-finish");
    let reply = value(go(&mut engine, FINISH_SPEC, Mode::Apply));
    assert_eq!(reply["finish"]["applied"], true, "{reply}");
    assert_eq!(reply["finish"]["unconnected"]["total"], 0, "{reply}");
    assert_eq!(reply["next"], json!([]), "only the save gate knows whether another save is needed: {reply}");
    assert_eq!(reply["finish"]["pour"]["added"], json!(["F.Cu"]), "{reply}");
    assert!(!engine.design().pcb().tracks.is_empty());
    assert_eq!(engine.design().pcb().zones.len(), 1);
    let board = kelvin_engine::pcb::write_board(engine.design().pcb());
    let again = value(go(&mut engine, FINISH_SPEC, Mode::Apply));
    assert_eq!(again["finish"]["pour"]["kept"], json!(["F.Cu"]), "{again}");
    assert!(again["finish"].get("route").is_none() && again["finish"].get("silk").is_none(), "{again}");
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), board);
    assert_eq!(engine.undo_depth(), 1);
}

#[test]
fn finish_refuses_to_hide_a_whole_unwired_part_behind_no_connect_flags() {
    let (_dir, mut engine) = project("build-missing-net");
    let script = r#"return kelvin.build({
      parts:[{ref:"R1",pick:"res 1k 0603"},{ref:"C8",pick:"cap 100nF 0603"},{ref:"C9",pick:"cap 100nF 0603"}],
      nets:{A:["R1.1","C8.1"], B:["R1.2","C8.2"]}, board:{place:"auto",size_mm:[25,25]}, finish:true
    })"#;
    let reply = value(go(&mut engine, script, Mode::Apply));
    assert_eq!(reply["error"], "spec", "{reply}");
    assert_eq!(reply["problems"][0]["part"], "C9", "{reply}");
    assert!(engine.design().pcb().footprints.is_empty() && !engine.can_undo());
    let connected = script.replace("\"C8.1\"", "\"C8.1\",\"C9.1\"").replace("\"C8.2\"", "\"C8.2\",\"C9.2\"");
    let fixed = value(go(&mut engine, &connected, Mode::Apply));
    assert_eq!(fixed["finish"]["unconnected"]["total"], 0, "{fixed}");
    assert_eq!(fixed["no_connects"], 0, "{fixed}");
    assert_eq!(engine.design().pcb().footprints.len(), 3);
    let again = value(go(&mut engine, script, Mode::Apply));
    assert_eq!(again["kept"], 3, "{again}");
    assert_eq!(again["no_connects"], 0, "{again}");
}

#[test]
fn finish_keeps_nothing_when_a_part_does_not_fit() {
    let (_dir, mut engine) = project("build-finish-small");
    let script = r#"return kelvin.build({
      parts:[{ref:"J1",symbol:"Connector_Generic:Conn_01x06",footprint:"Connector_PinHeader_2.54mm:PinHeader_1x06_P2.54mm_Vertical"}],
      board:{place:"auto",size_mm:[8,8]}, finish:true
    })"#;
    let reply = value(go(&mut engine, script, Mode::Apply));
    assert_eq!(reply["finish"]["applied"], false, "{reply}");
    assert_eq!(reply["board"]["outside_outline"], json!(["J1"]), "{reply}");
    assert!(engine.design().pcb().footprints.is_empty() && engine.design().pcb().drawings.is_empty());
    assert!(!engine.can_undo());
    let clash = value(go(&mut engine, r#"return kelvin.build({
      parts:[{ref:"R1",pick:"res 10k 0603"},{ref:"R2",pick:"res 1k 0603"}],
      board:{place:"auto",size_mm:[20,20],anchors_mm:{R1:[110,110],R2:[110,110.5]}},finish:true
    })"#, Mode::Apply));
    let conflict = &clash["board"]["conflicts"][0];
    assert_eq!(conflict["rule"], "courtyards_overlap", "{clash}");
    assert_eq!(conflict["parts"], json!(["R1", "R2"]));
    assert_eq!(clash["finish"]["applied"], false);
    assert!(engine.design().pcb().footprints.is_empty() && !engine.can_undo());
}

#[test]
fn a_dry_run_that_fails_part_way_says_why_instead_of_returning_nothing() {
    let (_dir, mut engine) = project("build-finish-dry");
    let dry = FINISH_SPEC.replace("kelvin.build({", "kelvin.build({dry_run: true, ");
    let planned = value(go(&mut engine, &dry, Mode::Apply));
    assert_eq!(planned["finish"]["route"]["run"], false, "{planned}");
    assert!(!engine.can_undo());
    let broken = dry.replace("layers: [\"F.Cu\"]", "layers: [\"F.Cu\"], wrong_mm: 1");
    for script in [broken.clone(), broken.replace("dry_run: true, ", "")] {
        let failed = crate::tests::error(go(&mut engine, &script, Mode::Apply));
        assert!(failed.contains("wrong_mm"), "{failed}");
        assert!(!engine.can_undo());
    }
}

#[test]
fn bad_finish_options_are_refused_before_anything_changes() {
    let (_dir, mut engine) = project("build-finish-options");
    for (from, to, part) in [
        ("net: \"GND\"", "net: \"GDN\"", "finish"),
        ("layers: [\"F.Cu\"]", "layers: [\"In1.Cu\"]", "finish"),
        ("finish: {pour", "finish: {route: true, pour", "finish"),
        ("finish: {pour", "finish: {max_seconds: 0, pour", "finish"),
        ("place: \"auto\", ", "", "finish"),
        ("finish: {pour", "dry_run: \"true\", finish: {pour", "spec"),
    ] {
        let reply = value(go(&mut engine, &FINISH_SPEC.replace(from, to), Mode::Apply));
        assert_eq!(reply["error"], "spec", "{to}: {reply}");
        assert!(reply["problems"].as_array().unwrap().iter().any(|problem| problem["part"] == part), "{to}: {reply}");
        assert!(!engine.can_undo());
    }
}

#[test]
fn finish_leaves_the_users_labels_and_copper_alone() {
    use kelvin_engine::pcb::text::FieldId;
    let (_dir, mut engine) = project("build-finish-kept");
    value(go(&mut engine, &FINISH_SPEC.replace("finish: {pour: {net: \"GND\", layers: [\"F.Cu\"]}},", ""), Mode::Apply));
    let (label, pad) = {
        let r1 = engine.design().pcb().footprints.iter().find(|fp| fp.reference() == "R1").unwrap();
        (r1.fields.iter().find(|field| field.id == FieldId::Reference).unwrap().text.uuid, r1.pads[0].pos)
    };
    let user = format!(
        "kelvin.apply('item.set', {{id: '{label}', property: 'Position X', value: {}}}); kelvin.apply('item.set', {{id: '{label}', property: 'Position Y', value: {}}}); kelvin.apply('board.add_track', {{start: [115000000, 118500000], end: [118000000, 118500000], layer: 'B.Cu'}}); return 0",
        pad.x, pad.y
    );
    value(go(&mut engine, &user, Mode::Apply));
    let grown = FINISH_SPEC
        .replace("{ref: \"D1\", pick: \"led 0603\"},", "{ref: \"D1\", pick: \"led 0603\"}, {ref: \"C1\", pick: \"cap 100nF 0603\"},")
        .replace("\"R1.1\"]", "\"R1.1\", \"C1.1\"]")
        .replace("\"J1.2\"]", "\"J1.2\", \"C1.2\"]");
    let reply = value(go(&mut engine, &grown, Mode::Apply));
    assert_eq!(reply["finish"]["route"]["shove"], false, "{reply}");
    let board = engine.design().pcb();
    let kept = board.footprints.iter().flat_map(|fp| &fp.fields).find(|field| field.text.uuid == label).unwrap();
    assert_eq!((kept.text.base.pos.x, kept.text.base.pos.y), (pad.x, pad.y));
}

const LAMP_SPEC: &str = r##"const r = kelvin.build({
  parts: [
    {ref: "J1", symbol: "Connector_Generic:Conn_01x04", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical"},
    {ref: "U1", symbol: "Regulator_Linear:AMS1117-3.3", footprint: "Package_TO_SOT_SMD:SOT-223-3_TabPin2"},
    {ref: "C1", pick: "cap 10uF 0805"}, {ref: "C2", pick: "cap 10uF 0805"},
    {ref: "R1", pick: "res 1k 0603"}, {ref: "D1", pick: "led 0603"}, {ref: "R2", pick: "res 10k 0603"},
    {ref: "SW1", symbol: "Switch:SW_Push", footprint: "Button_Switch_SMD:SW_Push_1TS009xxxx-xxxx-xxxx_6x6x5mm"},
  ],
  rails: ["+5V", "+3V3", "GND"],
  nets: {"+5V": ["J1.1", "U1.3", "C1.1"], "+3V3": ["U1.2", "C2.1", "R1.1", "R2.1", "J1.2"], "LED_A": ["R1.2", "D1.A"],
    "BTN": ["R2.2", "SW1.1", "J1.3"], "GND": ["J1.4", "U1.1", "C1.2", "C2.2", "D1.K", "SW1.2"]},
  board: {place: "auto", size_mm: [40, 30]},
  finish: {pour: {net: "GND", layers: ["F.Cu"]}},
});
kelvin.apply("zone.fill", {});
const ground = [...kelvin.find({kind: "track", fields: ["net"], limit: 1000})].filter((track) => track.net === "GND").length;
return {replaced: r.finish.pour.replaced, ground, open: kelvin.board.opens({limit: 0}).total};"##;

const SECOND_POUR: &str = r##"const first = [...kelvin.find({kind: "zone", fields: ["id"], limit: 5})][0].id;
const r = kelvin.board.pour({net: "GND", layers: ["F.Cu", "B.Cu"], clearance_mm: 0.3});
const text = kelvin.query("item", {id: first}).text;
return {kept: r.kept, added: r.added, reused: r.zones.some(zone => zone.id === first), clearance: text.match(/\(clearance ([\d.]+)\)/)?.[1], zones: [...kelvin.find({kind: "zone", fields: ["id"], limit: 10})].length};"##;

#[test]
fn a_second_pour_keeps_the_zone_it_finds_and_adds_only_the_missing_layer() {
    let (_dir, mut engine) = project("build-pour-upsert");
    value(go(&mut engine, FINISH_SPEC, Mode::Apply));
    let reply = value(go(&mut engine, SECOND_POUR, Mode::Apply));
    assert_eq!((&reply["kept"], &reply["added"], &reply["reused"], &reply["zones"]), (&json!(["F.Cu"]), &json!(["B.Cu"]), &json!(true), &json!(2)), "{reply}");
    assert_eq!(reply["clearance"], json!("0.3"), "{reply}");
}

#[test]
fn a_pour_replaces_ground_tracks_but_keeps_those_its_fill_needs() {
    let (_dir, mut engine) = project("build-pour-keeps");
    let reply = value(go(&mut engine, LAMP_SPEC, Mode::Apply));
    assert_eq!(reply["open"], json!(0), "a refill leaves a pad unconnected: {reply}");
    assert!(reply["replaced"]["tracks"].as_u64().unwrap() > 0, "{reply}");
    assert!(reply["ground"].as_u64().unwrap() > 0, "this pour is split without some tracks: {reply}");
}

#[test]
fn a_pour_never_replaces_ground_copper_the_user_drew() {
    let (_dir, mut engine) = project("build-pour-user");
    value(go(&mut engine, &FINISH_SPEC.replace("finish: {pour: {net: \"GND\", layers: [\"F.Cu\"]}},", ""), Mode::Apply));
    let pad = {
        let j1 = engine.design().pcb().footprints.iter().find(|fp| fp.reference() == "J1").unwrap();
        j1.pads[1].pos
    };
    let draw = format!("kelvin.apply('board.add_track', {{start: [{x}, {y}], end: [{x}, {end}], layer: 'F.Cu'}}); return 0", x = pad.x, y = pad.y, end = pad.y + 2_000_000);
    value(go(&mut engine, &draw, Mode::Apply));
    let drawn = engine.design().pcb().tracks.iter().next().unwrap().clone();
    assert_eq!(engine.design().pcb().net_name(drawn.net()), "GND");
    let reply = value(go(&mut engine, FINISH_SPEC, Mode::Apply));
    assert_eq!(reply["finish"]["unconnected"]["total"], 0, "{reply}");
    assert!(engine.design().pcb().tracks.iter().any(|track| track.uuid() == drawn.uuid()), "the user's track is gone: {reply}");
}

#[path = "tests_sheet_fit.rs"]
mod sheet_fit;

#[path = "tests_keepouts.rs"]
mod keepouts;

#[path = "tests_preferred.rs"]
mod preferred;

#[path = "tests_holes.rs"]
mod holes;

#[test]
fn a_rolled_back_route_never_claims_the_draft_has_connected_the_board() {
    let (_dir, mut engine) = project("build-trial");
    let js = format!("return kelvin.attempt(() => {{ const built = {}; if (built.finish.unconnected.total) throw Error('fixture failed'); return false; }});", FINISH_SPEC.trim_start_matches("return "));
    let outcome = go(&mut engine, &js, Mode::Apply);
    let routes = outcome.outputs.autoroute.len();
    assert_eq!(value(outcome), json!({"ok":false,"value":false}));
    assert_eq!(engine.undo_depth(), 0);
    assert_eq!(routes, 0, "the abandoned attempt announced a route on an empty board");
}

#[path = "tests_pin_names.rs"]
mod pin_names;

#[test]
fn resolve_uses_the_schematic_assignment_for_a_reference_and_keeps_failed_rows_in_order() {
    let (_dir, mut engine) = project("resolve-assigned");
    let made = value(go(&mut engine, SPEC, Mode::Apply));
    assert_eq!(made["placed"], 6, "{made}");
    let rows = value(go(&mut engine, r#"return [
      kelvin.lib.resolve({ref:"R1"}, {pins:["1"]}),
      kelvin.lib.resolve("Device:R", {pins:[]}),
      kelvin.lib.resolve([{ref:"R987"}, {ref:"R*"}, {ref:"R1",symbol:"Device:C"}, {ref:"D1"}], {pins:[]})
    ]"#, Mode::Apply));
    let first = &rows[0][0];
    assert_eq!(first["symbol"], "Device:R", "{first}");
    assert_eq!(first["footprint"], "Resistor_SMD:R_0603_1608Metric");
    assert_eq!(first["footprint_source"], "schematic");
    assert_eq!(first["status"], "numbers_match");
    assert_eq!(first["pins"].as_array().unwrap().len(), 1);
    assert_eq!(first["pins"][0]["number"], "1");
    assert_eq!(rows[1][0]["symbol"], "Device:R");
    for i in 0..3 {
        assert_eq!(rows[2][i]["status"], "error", "{rows}");
    }
    assert_eq!(rows[2][3]["symbol"], "Device:LED");
    assert_eq!(engine.undo_depth(), 1);
}
