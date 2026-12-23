use kelvin_engine::core::Engine;
use kelvin_engine::pcb::footprint::FP_BOARD_ONLY;
use serde_json::{Value, json};

use super::{Mode, go, project, value};

const HOLE_FOOTPRINT: &str = "MountingHole:MountingHole_2.2mm_M2";

const SCHEMATIC_HOLES: &str = r#"[...kelvin.find({kind: "symbol", fields: ["ref", "lib", "id", "x", "y"], limit: 200})]
  .filter((symbol) => /^H[0-9]/.test(symbol.ref))
  .map((symbol) => {
    const text = kelvin.query("item", {id: symbol.id}).text;
    return {
      ref: symbol.ref, lib: symbol.lib, x: symbol.x, y: symbol.y,
      out_of_bom: text.includes("(in_bom no)"), out_of_pos_files: text.includes("(in_pos_files no)"), on_board: text.includes("(on_board yes)"),
      footprint: (text.match(/\(property "Footprint" "([^"]*)"/) || [])[1],
      pins: [...kelvin.find({kind: "pin", ref: symbol.ref, fields: ["pin"], limit: 5})].length,
    };
  })"#;

fn spec(parts: &str, nets: &str, board: &str, rest: &str) -> String {
    format!(
        r##"const r = kelvin.build({{
  parts: [{parts}],
  nets: {{{nets}}},
  board: {{place: "auto", size_mm: [30, 20], {board}}},
  {rest}
}});
const holes = {SCHEMATIC_HOLES};
return {{r, holes}};"##
    )
}

const TWO_PINS: &str = r#"{ref: "J1", symbol: "Connector_Generic:Conn_01x02", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical"}, {ref: "R1", pick: "res 1k 0603"}"#;
const TWO_NETS: &str = r#""+5V": ["J1.1", "R1.1"], "GND": ["J1.2", "R1.2"]"#;

fn build(engine: &mut Engine, board: &str, rest: &str) -> Value {
    value(go(engine, &spec(TWO_PINS, TWO_NETS, board, rest), Mode::Apply))
}

fn footprint(engine: &Engine, reference: &str) -> Option<(i32, f64, f64)> {
    engine.design().pcb().footprints.iter().find(|fp| fp.reference() == reference).map(|fp| (fp.attributes, fp.pos.x as f64 / 1e6, fp.pos.y as f64 / 1e6))
}

fn symbol_refs(reply: &Value) -> Vec<String> {
    reply["holes"].as_array().unwrap().iter().map(|hole| hole["ref"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_repeat_build_with_holes_and_finish_changes_no_byte_and_adds_no_second_symbol() {
    let (_dir, mut engine) = project("holes-repeat");
    let finish = r#"finish: {pour: {net: "GND", layers: ["F.Cu"]}},"#;
    let first = build(&mut engine, "holes: 4", finish);
    assert_eq!(first["r"]["finish"]["applied"], true, "{first}");
    assert_eq!(first["r"]["finish"]["unconnected"]["total"], 0, "{first}");
    assert_eq!(symbol_refs(&first), ["H1", "H2", "H3", "H4"]);
    let board = kelvin_engine::pcb::write_board(engine.design().pcb());
    let again = build(&mut engine, "holes: 4", finish);
    assert_eq!(symbol_refs(&again), ["H1", "H2", "H3", "H4"], "a repeat must not stack a second symbol on a hole: {again}");
    assert!(again["r"]["board"].get("holes").is_none(), "{again}");
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), board);
    assert_eq!(engine.undo_depth(), 1);
}

#[test]
fn board_only_holes_already_on_the_board_are_kept_as_they_are_and_only_the_missing_ones_get_symbols() {
    let (_dir, mut engine) = project("holes-legacy");
    let script = format!(
        r#"kelvin.apply("board.place_footprint", {{footprint: "{HOLE_FOOTPRINT}", at: [110000000, 110000000], reference: "H1"}});
kelvin.apply("board.set_footprint_properties", {{selection: ["H1"], board_only: true, exclude_from_position_files: true, exclude_from_bom: true}});
return 0"#
    );
    value(go(&mut engine, &script, Mode::Apply));
    let legacy = footprint(&engine, "H1").unwrap();
    assert_ne!(legacy.0 & FP_BOARD_ONLY, 0);
    let reply = build(&mut engine, "holes: 3", "");
    assert_eq!(reply["r"]["board"]["holes"], json!({"symbols": ["H2", "H3"]}), "{reply}");
    assert_eq!(symbol_refs(&reply), ["H2", "H3"], "the board-only hole has no schematic symbol and gets none: {reply}");
    assert_eq!(footprint(&engine, "H1").unwrap(), legacy, "the existing hole keeps its position and its board-only setting");
    for reference in ["H2", "H3"] {
        assert_eq!(footprint(&engine, reference).unwrap().0 & FP_BOARD_ONLY, 0, "{reference}");
    }
}

#[test]
fn a_dry_run_reports_the_holes_and_keeps_no_symbol_or_footprint() {
    let (_dir, mut engine) = project("holes-dry");
    let reply = build(&mut engine, "holes: 2", "dry_run: true,");
    assert_eq!(reply["r"]["board"]["holes"], json!({"symbols": ["H1", "H2"]}), "{reply}");
    assert_eq!(symbol_refs(&reply), Vec::<String>::new(), "{reply}");
    assert_eq!(engine.design().pcb().footprints.len(), 0);
    assert_eq!(engine.undo_depth(), 0);
}
