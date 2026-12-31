use kelvin_engine::core::Engine;
use kelvin_engine::pcb::footprint::FP_BOARD_ONLY;
use serde_json::{Value, json};

use super::{Mode, error, go, project, value};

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
fn an_existing_hole_stays_unless_board_holes_is_told_to_move_it_and_a_wired_locked_or_cut_hole_never_moves() {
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
    value(go(&mut engine, r#"kelvin.apply("board.place_footprint", {footprint: "MountingHole:MountingHole_4.3mm_M4_Pad_Via", at: [120000000, 110000000], reference: "J9", nets: {1: "GND"}});
kelvin.apply("board.set_footprint_properties", {selection: ["H2"], locked: true});
return kelvin.board.holes([{at_mm: [130, 118], drill_mm: 7.2}])"#, Mode::Apply));
    let cut = engine.design().pcb().footprints.iter().find(|fp| fp.fpid.item == "Hole_7.2mm").unwrap().reference().to_owned();
    let existing = ["H1", "H2", "H3", "J9", &cut];
    let before = existing.map(|reference| footprint(&engine, reference).unwrap());
    let added = value(go(&mut engine, r#"return kelvin.board.holes({at_mm: [[104, 116], [108, 116], [112, 116], [116, 116], [104, 116]], size: "M2"})"#, Mode::Apply));
    assert_eq!((added["refs"].as_array().unwrap().len(), added.get("moved")), (4, None), "{added}");
    assert_eq!(existing.map(|reference| footprint(&engine, reference).unwrap()), before, "without move nothing moves: {added}");
    let (_, x, y) = before[1];
    let refused = error(go(&mut engine, r#"return kelvin.board.holes({at_mm: [[130, 118]], size: "M3"})"#, Mode::Apply));
    assert!(refused.contains(&format!("{cut} (")) && refused.contains("already has a hole at 130, 118"), "{refused}");
    let resized = value(go(&mut engine, &format!(r#"const reply = kelvin.board.holes({{at_mm: [[110, 110], [120, 110], [{x}, {y}]], size: "M5"}});
return {{reply, footprints: ["H1", "H2", "J9"].map((ref) => kelvin.find({{kind: "part", ref, fields: ["footprint"]}})[0].footprint)}}"#), Mode::Apply));
    let names: Vec<&str> = resized["footprints"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect();
    assert!(names[0].contains("5.3mm_M5") && names[1].contains("2.2mm_M2") && names[2].contains("4.3mm_M4"), "only the loose hole is resized: {resized}");
    assert_eq!((&resized["reply"]["locked_kept"], &resized["reply"]["wired_not_resized"]), (&json!(["H2"]), &json!(["J9"])), "{resized}");
    let moved = value(go(&mut engine, &format!(r#"return kelvin.board.holes({{at_mm: [[121, 110], [{}, {y}], [131, 118]], size: "M2", move: true}})"#, x + 1.0), Mode::Apply));
    assert_eq!((moved["moved"].as_array().unwrap().len(), moved["locked_kept"].clone()), (3, json!(["H2"])), "{moved}");
    assert_eq!(["H2", "J9", &cut].map(|reference| footprint(&engine, reference).unwrap()), [before[1], before[3], before[4]], "a locked, wired or cut hole never moves: {moved}");
}
