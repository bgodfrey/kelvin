use kelvin_engine::core::Engine;
use serde_json::json;

use crate::{Mode, Permission, Permissions, Script, run};

const ROOT: &str = r#"(kicad_sch (version 20250114) (generator "eeschema") (generator_version "9.0") (uuid "eeeeeeee-0000-4000-8000-0000000000ff") (paper "A4")
  (lib_symbols)
  (sheet (at 100 100) (size 20 10) (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid "cccccccc-0000-4000-8000-000000000001")
    (property "Sheetname" "A" (at 100 100 0)) (property "Sheetfile" "child.kicad_sch" (at 100 111 0)))
  (sheet (at 140 100) (size 20 10) (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid "cccccccc-0000-4000-8000-000000000002")
    (property "Sheetname" "B" (at 140 100 0)) (property "Sheetfile" "child.kicad_sch" (at 140 111 0)))
  (sheet_instances (path "/" (page "1")))
)
"#;

const CHILD: &str = r#"(kicad_sch (version 20250114) (generator "eeschema") (generator_version "9.0") (uuid "ffffffff-0000-4000-8000-0000000000ff") (paper "A4")
  (lib_symbols)
  (wire (pts (xy 10.16 20.32) (xy 35.56 20.32)) (stroke (width 0) (type default)) (uuid "dddddddd-0000-4000-8000-000000000001"))
  (label "SIG" (at 10.16 20.32 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid "bbbbbbbb-0000-4000-8000-000000000002"))
)
"#;

#[test]
fn contract_a_script_find_of_wires_by_net_keeps_both_instances_of_a_shared_sheet() {
    let dir = crate::testing::scratch("find-wires");
    std::fs::write(dir.join("t.kicad_sch"), ROOT).unwrap();
    std::fs::write(dir.join("child.kicad_sch"), CHILD).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_sch")).unwrap();
    let source = r#"const both = kelvin.find("wires", {net: ["/A/SIG", "/B/SIG"], fields: ["x2"]});
        return [both.wires.map(w => [w.x2, w.sheet]), kelvin.find("wire", "/B/SIG").map(w => w.sheet)]"#;
    let outcome = run(&mut engine, Script::agent(source, crate::Caller::User), Mode::Apply);
    assert_eq!(outcome.result.unwrap(), Some(json!([[[35.56, "/A/"], [35.56, "/B/"]], ["/B/"]])));
}

fn board_with(lines: &str) -> String {
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\")\n\t(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user))\n\t(net 0 \"\")\n{lines})\n"
    )
}

fn drawn(layer: &str, from: [f64; 2], to: [f64; 2], width: f64, n: usize) -> String {
    format!("\t(gr_line (start {} {}) (end {} {}) (stroke (width {width}) (type default)) (layer \"{layer}\") (uuid \"77777777-7777-7777-7777-77777777777{n}\"))\n", from[0], from[1], to[0], to[1])
}

fn open_board(name: &str, text: &str) -> Engine {
    let file = crate::testing::scratch(name).join("t.kicad_pcb");
    std::fs::write(&file, text).unwrap();
    Engine::open(&file).unwrap()
}

#[test]
fn contract_a_graphic_find_shows_the_loose_ends_of_an_open_edge_cuts_outline() {
    let sides = [([0.0, 0.0], [10.0, 0.0]), ([10.0, 0.0], [10.0, 10.0]), ([10.0, 10.0], [0.0, 10.0]), ([0.0, 10.0], [0.0, 0.05])];
    let text = board_with(&sides.iter().enumerate().map(|(n, (from, to))| drawn("Edge.Cuts", *from, *to, 0.1, n)).collect::<String>());
    let mut engine = open_board("find-graphic-open", &text);
    let source = r#"const rows = kelvin.find({kind: "graphic", layer: "Edge.Cuts"});
        const named = kelvin.find("graphic", "Edge.Cuts");
        const loose = rows.filter(row => row.loose).map(row => [row.shape, row.loose, row.gap]);
        const whole = kelvin.find({kind: "graphic", layer: "Edge.Cuts", fields: ["*"]});
        const text = JSON.stringify;
        return {count: rows.length, named: named.length, kind: rows.kind, loose: text(loose), ends: text(whole[0].ends), points: text(whole[0].points), box: text([whole[0].x1, whole[0].y1, whole[0].x2, whole[0].y2])}"#;
    let reply = crate::tests::value(crate::tests::go(&mut engine, source, Mode::Apply));
    assert_eq!(reply["count"], json!(4), "{reply}");
    assert_eq!(reply["named"], json!(4), "{reply}");
    assert_eq!(reply["kind"], json!("shape"), "{reply}");
    assert_eq!(reply["loose"], json!(r#"[["line",[0,0],0.05],["line",[0,0.05],0.05]]"#), "{reply}");
    assert_eq!(reply["ends"], json!("[0,0,10,0]"), "{reply}");
    assert_eq!(reply["points"], json!("[0,0,10,0]"), "{reply}");
    assert_eq!(reply["box"], json!("[-0.05,-0.05,10.05,0.05]"), "the box is the stroke's box: {reply}");
}

#[test]
fn contract_a_graphic_find_keeps_only_the_shapes_whose_stroke_meets_the_box() {
    let text = board_with(&drawn("F.SilkS", [0.0, 0.0], [10.0, 10.0], 0.1, 0));
    let mut engine = open_board("find-graphic-box", &text);
    let source = r#"return JSON.stringify([
        kelvin.find({kind: "graphic", box: [8, 0, 10, 2]}).length,
        kelvin.find({kind: "graphic", box: [8, 8, 10, 10]}).length,
        kelvin.find({kind: "graphic", near: [8, 2], radius: 4.1}).length,
        kelvin.find({kind: "graphic", near: [8, 2], radius: 4.3, fields: ["dist"]})[0].dist,
      ])"#;
    let reply = crate::tests::value(crate::tests::go(&mut engine, source, Mode::Apply));
    assert_eq!(reply, json!("[0,1,0,4.1926]"), "the box of the line reaches the corner, its stroke does not");
}

#[test]
fn contract_a_ratsnest_find_points_to_the_opens() {
    let mut engine = open_board("find-ratsnest", &board_with(""));
    for source in [r#"kelvin.find({kind: "ratsnest"})"#, r#"kelvin.find("ratsnest", {net: "GND"})"#] {
        let refused = crate::tests::error(crate::tests::go(&mut engine, source, Mode::Apply));
        assert!(refused.contains("kelvin.board.opens") && !refused.contains("expected one of"), "{refused}");
    }
}

const DRILLED: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND")
  (footprint "Conn:H" (layer "F.Cu") (uuid "11111111-0000-4000-8000-000000000001") (at 10 10)
    (property "Reference" "J1" (at 0 0 0) (layer "F.SilkS") (uuid "11111111-0000-4000-8000-0000000000a1") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" thru_hole circle (at 0 0) (size 1.8 1.8) (drill 1) (layers "*.Cu" "*.Mask") (net 1 "GND") (uuid "11111111-0000-4000-8000-000000000011"))
    (pad "2" thru_hole oval (at 0 0) (size 1.6 3) (drill oval 1 2) (layers "*.Cu" "*.Mask") (uuid "11111111-0000-4000-8000-000000000012"))
  )
  (via (at 30 30) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "aaaaaaaa-0000-4000-8000-000000000001"))
)
"#;

#[test]
fn contract_a_hole_find_takes_the_pad_and_column_aliases_without_turning_into_a_pad_find() {
    let mut engine = open_board("find-holes", DRILLED);
    let source = r#"const slot = kelvin.find({kind: "holes", pad: "J1.2", fields: ["diameter", "layer", "length", "slot"]});
        const named = kelvin.find("hole", "J1");
        const grounded = kelvin.find({kind: "hole", net: "GND", fields: ["type", "from", "to", "id"]});
        return JSON.stringify({kind: slot.kind, slot: slot.map(row => [row.drill, row.layers, row.length, row.slot]), named: named.map(row => row.pad), grounded: grounded.map(row => [row.type, row.from, row.to, row.id]), matches: named.matches})"#;
    let reply = crate::tests::value(crate::tests::go(&mut engine, source, Mode::Apply));
    let reply: serde_json::Value = serde_json::from_str(reply.as_str().unwrap()).unwrap();
    assert_eq!(reply["kind"], json!("hole"), "{reply}");
    assert_eq!(reply["slot"], json!([[1, "F.Cu B.Cu", 2, [10, 9.5, 10, 10.5]]]), "{reply}");
    assert_eq!(reply["named"], json!(["J1.1", "J1.2"]), "{reply}");
    assert_eq!(reply["matches"], json!(2), "{reply}");
    assert_eq!(reply["grounded"], json!([
        ["pth", "F.Cu", "B.Cu", "11111111-0000-4000-8000-000000000011"],
        ["through", "F.Cu", "B.Cu", "aaaaaaaa-0000-4000-8000-000000000001"]
    ]), "{reply}");
}

#[test]
fn contract_a_hole_find_needs_board_read_and_not_schematic_read() {
    let mut engine = open_board("find-holes-permission", DRILLED);
    let mut script = Script::agent(r#"kelvin.find({kind: "hole"})"#, crate::Caller::User);
    script.permissions = Permissions::of(&[Permission::SchematicRead]);
    assert!(crate::tests::error(run(&mut engine, script, Mode::Apply)).contains("board.read"));
    let mut script = Script::agent(r#"return kelvin.find({kind: "hole"}).matches"#, crate::Caller::User);
    script.permissions = Permissions::of(&[Permission::BoardRead]);
    assert_eq!(run(&mut engine, script, Mode::Apply).result.unwrap(), Some(json!(3)));
}
