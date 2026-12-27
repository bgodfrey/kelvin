use kelvin_engine::core::Engine;

use super::{SCHEMATIC, project};
use crate::Mode;
use crate::tests::{go, value};

const LAYOUT: &str = r#"const pins = [...kelvin.find({kind: "pin", fields: ["sheet", "ref", "x", "y"], limit: 100000})].map((p) => [p.sheet, p.ref, p.x, p.y]);
const labels = [...kelvin.find({kind: "label", fields: ["text", "x", "y"], limit: 100000})].map((l) => [l.text, l.x, l.y]);
return {pins, labels};"#;

fn layout(engine: &mut Engine) -> (Vec<(String, String, f64, f64)>, Vec<(String, f64, f64)>) {
    let reply = value(go(engine, LAYOUT, Mode::Apply));
    let rows = |key: &str| reply[key].clone();
    (serde_json::from_value(rows("pins")).unwrap(), serde_json::from_value(rows("labels")).unwrap())
}

#[test]
fn a_build_in_a_project_with_a_child_sheet_places_on_the_root_below_the_sheet_symbol() {
    let (dir, _) = project("sheet-fit-hierarchy");
    let sheet = "(sheet (at 25.4 25.4) (size 25.4 12.7) (stroke (width 0.15) (type default)) (fill (color 0 0 0 0)) (uuid \"dddddddd-0000-4000-8000-000000000001\") (property \"Sheetname\" \"Child\" (at 25.4 24.7 0)) (property \"Sheetfile\" \"child.kicad_sch\" (at 25.4 38.6 0)) (instances (project \"t\" (path \"/eeeeeeee-0000-4000-8000-0000000000ff\" (page \"2\"))))) (sheet_instances";
    std::fs::write(dir.join("t.kicad_sch"), SCHEMATIC.replace("(sheet_instances", sheet)).unwrap();
    std::fs::write(dir.join("child.kicad_sch"), SCHEMATIC.replace("0000000000ff", "0000000000fe")).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    let built = value(go(&mut engine, r#"return kelvin.build({parts: [{ref: "R1", symbol: "Device:R"}, {ref: "C1", symbol: "Device:C"}], nets: {A: ["R1.1", "C1.1"], B: ["R1.2", "C1.2"]}})"#, Mode::Apply));
    assert_eq!(built["placed"], 2, "{built}");
    let (pins, _) = layout(&mut engine);
    assert_eq!(pins.len(), 4, "{pins:?}");
    assert!(pins.iter().all(|(sheet, _, _, y)| sheet == "/" && *y > 38.1), "{pins:?}");
    value(go(&mut engine, r#"return kelvin.build({parts: ["R7", "R8", "R9"].map((ref) => ({ref, symbol: "Device:R", sheet: "Child"})), nets: {C: ["R7.1", "R8.1", "R9.1"], D: ["R7.2", "R8.2", "R9.2"]}})"#, Mode::Apply));
    let root = |engine: &mut Engine| layout(engine).0.into_iter().filter(|(sheet, ..)| sheet == "/").collect::<Vec<_>>();
    let before = root(&mut engine);
    let tidied = value(go(&mut engine, r#"return kelvin.tidy_schematic({sheet: "/Child/"})"#, Mode::Apply));
    assert_eq!(tidied["arranged"], 3, "the three parts of the child sheet are arranged, not the two of the root: {tidied}");
    assert_eq!(root(&mut engine), before, "the root sheet stays as it was");
}
