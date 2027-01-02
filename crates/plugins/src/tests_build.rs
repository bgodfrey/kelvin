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
    let create = |foo: &str| format!("try {{ {foo}; return \"created\"; }} catch (e) {{ return e.cause; }}");
    let wider = CREATE_LOCAL_FOO.replace("columns:2", "columns:3").replace(r#"name:"B",type:"passive"}"#, r#"name:"B",type:"passive"},{number:3,name:"C",type:"passive"}"#);
    let footprint = engine.design().dir.join("libs/Local.pretty/Foo.kicad_mod");
    let written = || std::fs::read_to_string(&footprint).unwrap();
    assert_eq!(value(go(&mut engine, &create(CREATE_LOCAL_FOO), Mode::Apply)), "created");
    let first = written();
    assert_eq!(value(go(&mut engine, &create(&wider), Mode::Apply)), "created", "a part that this session created and nothing uses can be created again");
    let second = written();
    assert_ne!(first, second);
    std::fs::write(&footprint, second.replace("1.7 1.7", "1.8 1.8")).unwrap();
    let changed = value(go(&mut engine, &create(CREATE_LOCAL_FOO), Mode::Apply));
    assert!(changed.as_str().unwrap().contains("already exists") && written().contains("1.8 1.8"), "a file that the user changed since stays: {changed}");
    std::fs::write(&footprint, &second).unwrap();
    go(&mut engine, BUILD_FOO, Mode::Apply);
    let used = value(go(&mut engine, &create(CREATE_LOCAL_FOO), Mode::Apply));
    assert!(used.as_str().unwrap().contains("already exists") && written() == second, "a part on the design stays: {used}");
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
    let mut numbers: Vec<&str> = pins.as_array().unwrap().iter().map(|row| row["number"].as_str().unwrap()).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, ["1", "2"], "{pins}");
    for kind in ["pin", "symbol"] {
        let refused = error(go(&mut engine, &format!(r#"return kelvin.find({{kind: "{kind}", ref: "R1", fields: ["bogus"]}})"#), Mode::Apply));
        assert!(refused.contains("\"bogus\" is not a field of a") && refused.contains(&format!("{kind} row")), "{refused}");
    }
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
    assert_eq!(reply["unresolved"], json!([]), "{reply}");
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
fn a_schematic_drawn_from_the_board_joins_the_same_pads_and_links_to_it() {
    let (dir, mut engine) = project("build-from-board");
    let with_box = SPEC.replace("parts: [", r#"parts: [{ref: "U1", symbol: "Connector_Generic:Conn_01x02", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical", value: "MYSTERY"},"#)
        .replace(r#""GND": ["#, r#""GND": ["U1.1", "#)
        .replace("nets: {", r#"board: {place: "auto", size_mm: [50, 40]}, nets: {"#);
    value(go(&mut engine, &with_box, Mode::Apply));
    engine.save().unwrap();
    std::fs::remove_file(dir.join("t.kicad_sch")).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    let reply = value(go(&mut engine, r#"return kelvin.build({from: "board", link: true})"#, Mode::Apply));
    assert_eq!(reply["library"], "t-board.kicad_sym", "{reply}");
    assert_eq!(spec_nets(&engine), expected_nets());
    assert!(nets_of(&netlist(&engine))["GND"].contains("U1.1"));
    let rows = value(go(&mut engine, r#"return kelvin.apply("board.update_from_schematic", {dry_run: true}).output[0].report.filter(row => row.severity === "action" && row.kind !== "blank")"#, Mode::Apply));
    assert_eq!(rows, json!([]));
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

const WROOM_SPEC: &str = r##"return kelvin.build({
  parts: [{ref: "U1", symbol: "RF_Module:ESP32-WROOM-32E"}, {ref: "U2", symbol: "Amplifier_Operational:LM358"}, {ref: "C1", pick: "cap 100nF 0603"}],
  nets: {"GND": ["U1.1", "U1.15", "U2.4", "C1.2"], "+3V3": ["U1.2", "U2.8", "C1.1"]},
  board: {place: "auto", size_mm: [80, 60]},
})"##;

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
    value(go(&mut engine, WROOM_SPEC, Mode::Apply));
    let moved = error(go(&mut engine, r#"return kelvin.wiring({"U1.1": "GND", "U1.15": "+3V3"}, {fix: true})"#, Mode::Apply));
    assert!(moved.contains("one drawn pin"), "a fix moves a whole drawn pin for one of its numbers: {moved}");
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
fn a_custom_symbol_refuses_shared_pads_and_joins_every_pin_of_one_name() {
    let (_dir, mut engine) = custom_project("build-stacked-custom");
    let spec = |nets: &str| format!("return kelvin.build({{parts: [{{ref: \"U1\", symbol: \"Custom:Tie\"}}], rails: [\"X\", \"Y\"], unused: \"leave\", nets: {nets}}})");
    for (nets, why) in [
        ("{X: [\"U1.A\"], Y: [\"U1.B\"]}", "pad 2 of U1 is already in net X"),
        ("{X: [\"U1.2\"]}", "U1.2 matches pins"),
    ] {
        let reply = value(go(&mut engine, &spec(nets), Mode::Apply));
        assert_eq!(reply["error"], json!("spec"), "{reply}");
        assert!(reply["problems"][0]["why"].as_str().unwrap().contains(why), "{why}: {reply}");
        assert!(!engine.can_undo(), "a refused spec changes nothing");
    }
    let reply = value(go(&mut engine, &spec("{X: [\"U1.SAME\"]}"), Mode::Apply));
    assert_eq!(reply["joined_pins"], json!("U1.SAME 3,4"), "{reply}");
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
      board:{place:"auto",size_mm:[5,2.4],anchors_mm:{R1:[102.5,101],R2:[102.5,101.4]}},finish:true
    })"#, Mode::Apply));
    let conflict = &clash["board"]["conflicts"][0];
    assert_eq!(conflict["rule"], "courtyards_overlap", "{clash}");
    assert_eq!(conflict["parts"], json!(["R1", "R2"]));
    assert_eq!(clash["finish"]["applied"], false);
    assert!(engine.design().pcb().footprints.is_empty() && !engine.can_undo());
    let shifted = value(go(&mut engine, r#"return kelvin.build({
      parts:[{ref:"R1",pick:"res 10k 0603"},{ref:"R2",pick:"res 1k 0603"}],
      board:{place:"auto",size_mm:[20,20],anchors_mm:{R1:[110,110],R2:[110,110.5]}},finish:true
    })"#, Mode::Apply));
    assert_eq!(shifted["finish"]["applied"], true, "{shifted}");
    assert_eq!(shifted["board"]["anchors_moved"].as_array().map(Vec::len), Some(1), "{shifted}");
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
const faults = () => kelvin.board.opens({limit: 0}).total + kelvin.drc().errors;
const before = faults();
const needless = [...kelvin.find({kind: "track", fields: ["id", "net"], limit: 1000})].filter((track) => track.net === "GND" && kelvin.attempt(() => {
  kelvin.apply("item.delete", {ids: [track.id]});
  kelvin.apply("zone.fill", {});
  return faults() <= before;
}).ok);
return {needless: needless.length, open: kelvin.board.opens({limit: 0}).total};"##;

const SECOND_POUR: &str = r##"const first = [...kelvin.find({kind: "zone", fields: ["id"], limit: 5})][0].id;
const r = kelvin.board.pour({net: "GND", layers: ["F.Cu", "B.Cu"], clearance_mm: 0.3});
const text = kelvin.query("item", {id: first}).text;
return {kept: r.kept, added: r.added, reused: r.zones.some(zone => zone.id === first), clearance: text.match(/\(clearance ([\d.]+)\)/)?.[1], zones: [...kelvin.find({kind: "zone", fields: ["id"], limit: 10})].length};"##;

const ZONES_OF_TWO_NETS: &str = r##"const rows = () => [...kelvin.find({kind: "zone", fields: ["id", "net", "layers", "priority", "x1", "y1", "x2", "y2"], limit: 10})];
const other = [...kelvin.find({kind: "pad", fields: ["net"], limit: 100})].map((pad) => pad.net).find((net) => net && net !== "GND" && !net.startsWith("unconnected-("));
const [front, back] = ["F.Cu", "B.Cu"].map((layer) => rows().find((zone) => zone.layers === layer));
const small = (layer) => ({kind: "zone", layer, net: other, x1: front.x1 + 2, y1: front.y1 + 2, x2: front.x1 + 6, y2: front.y1 + 6});
kelvin.apply("item.delete", {ids: [back.id]});
kelvin.add(small("B.Cu"));
kelvin.board.pour({net: "GND", layers: ["B.Cu"]});
kelvin.patch([front.id], {priority: 5});
kelvin.add(small("F.Cu"));
const above = (layer) => rows().find((zone) => zone.layers === layer && zone.net === other).priority > rows().find((zone) => zone.layers === layer && zone.net === "GND").priority;
const reply = {poured_under: above("B.Cu"), added_over: above("F.Cu")};
const clear = (layer) => kelvin.apply("item.delete", {ids: rows().filter((zone) => zone.layers === layer).map((zone) => zone.id)});
const [midx, midy] = [(front.x1 + front.x2) / 2, (front.y1 + front.y2) / 2];
clear("B.Cu");
kelvin.add({kind: "zone", layer: "B.Cu", net: other, points: [[midx, front.y1], [front.x2, midy], [midx, front.y2], [front.x1, midy]]});
kelvin.board.pour({net: "GND", layers: ["B.Cu"]});
reply.poured_under_diamond = above("B.Cu");
clear("B.Cu");
kelvin.add(small("B.Cu"));
const highest = rows().find((zone) => zone.layers === "F.Cu" && zone.net === other).id;
kelvin.patch([highest], {priority: 4294967295});
kelvin.board.pour({net: "GND", layers: ["B.Cu"]});
reply.poured_beside_highest = above("B.Cu");
reply.highest = rows().find((zone) => zone.id === highest).priority;
return reply;"##;

#[test]
fn a_second_pour_keeps_the_zone_it_finds_and_adds_only_the_missing_layer() {
    let (_dir, mut engine) = project("build-pour-upsert");
    value(go(&mut engine, FINISH_SPEC, Mode::Apply));
    let reply = value(go(&mut engine, SECOND_POUR, Mode::Apply));
    assert_eq!((&reply["kept"], &reply["added"], &reply["reused"], &reply["zones"]), (&json!(["F.Cu"]), &json!(["B.Cu"]), &json!(true), &json!(2)), "{reply}");
    assert_eq!(reply["clearance"], json!("0.3"), "{reply}");
    let order = value(go(&mut engine, ZONES_OF_TWO_NETS, Mode::Apply));
    assert_eq!(order, json!({"poured_under": true, "added_over": true, "poured_under_diamond": true, "poured_beside_highest": true, "highest": 4294967295u32}), "a zone of another net inside a pour keeps its copper");
}

#[test]
fn a_pour_connects_every_ground_pad_and_leaves_no_ground_track_it_makes_needless() {
    let (_dir, mut engine) = project("build-pour-keeps");
    let reply = value(go(&mut engine, LAMP_SPEC, Mode::Apply));
    assert_eq!(reply["open"], json!(0), "a refill leaves a pad unconnected: {reply}");
    assert_eq!(reply["needless"], json!(0), "ground tracks beside the pour that makes them needless: {reply}");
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
