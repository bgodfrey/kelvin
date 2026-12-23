use serde_json::{Value, json};

use super::{Mode, go, project, value};

fn script(parts: &str, board: &str) -> String {
    format!(
        r##"const r = kelvin.build({{
  parts: [{parts}],
  board: {{place: "auto", size_mm: [20, 20], {board}}},
}});
const at = Object.fromEntries([...kelvin.find({{kind: "part", fields: ["ref", "x", "y", "angle"], limit: 100}})].map((p) => [p.ref, [p.x, p.y, p.angle]]));
return {{r, at}};"##
    )
}

const TRIO: &str = r#"{ref: "R1", pick: "res 10k 0603"}, {ref: "R2", pick: "res 1k 0603"}, {ref: "C1", pick: "cap 100nF 0603"}"#;

fn at(reply: &Value, reference: &str) -> [f64; 3] {
    let row = &reply["at"][reference];
    [row[0].as_f64().unwrap(), row[1].as_f64().unwrap(), row[2].as_f64().unwrap()]
}

#[test]
fn a_later_build_with_preferred_points_leaves_footprints_already_on_the_board_alone() {
    let (_dir, mut engine) = project("preferred-existing");
    let first = value(go(&mut engine, &script(r#"{ref: "R1", pick: "res 10k 0603"}, {ref: "R2", pick: "res 1k 0603"}"#, ""), Mode::Apply));
    let second = value(go(&mut engine, &script(TRIO, "preferred_mm: {R1: [115, 115], C1: [110, 110]}"), Mode::Apply));
    assert_eq!(at(&second, "R1"), at(&first, "R1"), "{second}");
    assert_eq!(at(&second, "R2"), at(&first, "R2"), "{second}");
    assert_eq!(at(&second, "C1"), [110.0, 110.0, 0.0], "{second}");
    assert_eq!(second["r"]["board"]["preferred"], json!({"placed": 1, "exact": 1, "kept": ["R1"]}), "{second}");
    assert!(second["r"]["next"][0].as_str().unwrap().contains("R1 (at"), "{second}");
}
