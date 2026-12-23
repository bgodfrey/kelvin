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

fn open_board(name: &str, text: &str) -> Engine {
    let file = crate::testing::scratch(name).join("t.kicad_pcb");
    std::fs::write(&file, text).unwrap();
    Engine::open(&file).unwrap()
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
fn contract_a_hole_find_needs_board_read_and_not_schematic_read() {
    let mut engine = open_board("find-holes-permission", DRILLED);
    let mut script = Script::agent(r#"kelvin.find({kind: "hole"})"#, crate::Caller::User);
    script.permissions = Permissions::of(&[Permission::SchematicRead]);
    assert!(crate::tests::error(run(&mut engine, script, Mode::Apply)).contains("board.read"));
    let mut script = Script::agent(r#"return kelvin.find({kind: "hole"}).matches"#, crate::Caller::User);
    script.permissions = Permissions::of(&[Permission::BoardRead]);
    assert_eq!(run(&mut engine, script, Mode::Apply).result.unwrap(), Some(json!(3)));
}
