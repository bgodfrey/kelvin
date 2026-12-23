use serde_json::json;

use crate::Mode;
use crate::tests::{go, value};
use crate::tests_build::project;

const PARTS: &str = r##"const built = kelvin.build({
  parts: [
    {ref: "J1", symbol: "Connector_Generic:Conn_01x04", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical"},
    {ref: "U1", symbol: "Regulator_Linear:AMS1117-3.3", footprint: "Package_TO_SOT_SMD:SOT-223-3_TabPin2"},
    {ref: "C1", pick: "cap 10uF 0805"}, {ref: "C2", pick: "cap 10uF 0805"},
    {ref: "R1", pick: "res 1k 0603"}, {ref: "D1", pick: "led 0603"},
  ],
  rails: ["+5V", "+3V3", "GND"],
  nets: {"+5V": ["J1.1", "U1.3", "C1.1"], "+3V3": ["U1.2", "C2.1", "R1.1", "J1.2"], "LED_A": ["R1.2", "D1.A"], "GND": ["J1.4", "U1.1", "C1.2", "C2.2", "D1.K"]},
  board: {place: "auto", size_mm: [40, 30]},
  FINISH
});
"##;

fn spec(finish: &str) -> String {
    PARTS.replace("FINISH", finish)
}

const ROUTED: &str = r#"finish: {pour: {net: "GND", layers: ["F.Cu"]}},"#;

#[test]
fn a_reroute_that_opens_a_connection_or_adds_a_drc_error_is_rolled_back_whole() {
    let (_dir, mut engine) = project("layout-rollback");
    value(go(&mut engine, &format!("{}return built.finish.unconnected.total", spec(ROUTED)), Mode::Apply));
    let before = kelvin_engine::pcb::write_board(engine.design().pcb());
    let depth = engine.undo_depth();
    let script = r#"return kelvin.board.reroute({class: {name: "Fat", track_mm: 12, clearance_mm: 0.2, nets: ["+3V3"]}, nets: ["+3V3"]})"#;
    let reply = value(go(&mut engine, script, Mode::Apply));
    assert_eq!((reply["applied"].clone(), reply["rolled_back"].clone()), (json!(false), json!(true)), "{reply}");
    assert!(reply["opens_added"].as_u64().unwrap_or(0) > 0, "{reply}");
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before, "{reply}");
    assert_eq!(engine.undo_depth(), depth, "{reply}");
    assert!(reply["new_errors"].is_null(), "only connections were lost: {reply}");
    let roomy = r#"return kelvin.board.reroute({class: {name: "Roomy", track_mm: 4, clearance_mm: 6, nets: ["+3V3"]}, nets: ["+3V3"]})"#;
    let reply = value(go(&mut engine, roomy, Mode::Apply));
    assert_eq!((reply["applied"].clone(), reply["rolled_back"].clone()), (json!(false), json!(true)), "{reply}");
    assert!(reply["new_errors"]["clearance"].as_u64().unwrap_or(0) > 0, "{reply}");
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before, "{reply}");
    assert_eq!(engine.undo_depth(), depth, "{reply}");
}

const ZONE_TEXTS: &str = r##"const bare = (text) => { let out = text; for (;;) { const at = out.indexOf("(filled_polygon"); if (at < 0) return out; let depth = 0; let end = at; for (; end < out.length; end++) { if (out[end] === "(") depth++; else if (out[end] === ")" && --depth === 0) break; } out = out.slice(0, at) + out.slice(end + 1); } };
const zoneTexts = () => [...kelvin.find({kind: "zone", fields: ["id"], limit: 10})].map(z => bare(kelvin.query("item", {id: z.id}).text)).sort();
"##;

#[test]
fn a_pour_with_settings_of_its_own_comes_back_from_reroute_and_converge_as_the_same_zone() {
    let (_dir, mut engine) = project("layout-zone-kept");
    value(go(&mut engine, &format!("{}return built.placed", spec(ROUTED)), Mode::Apply));
    let custom = format!(
        r#"{ZONE_TEXTS}const ids = [...kelvin.find({{kind: "zone", fields: ["id"], limit: 10}})].map(z => z.id);
kelvin.apply("board.edit_zone", {{selection: ids, name: "gnd-main", locked: true, clearance: mm(0.3), min_width: mm(0.25), thermal_gap: mm(0.35), spoke_width: mm(0.4), island_removal: "area", min_island_area: 2.5, outline_style: "full", outline_hatch_pitch: mm(0.75)}});
return zoneTexts();"#
    );
    let before = value(go(&mut engine, &custom, Mode::Apply));
    let text = before[0].as_str().unwrap();
    for held in ["(name \"gnd-main\")", "(locked yes)", "(thermal_gap 0.35)", "(thermal_bridge_width 0.4)", "(min_thickness 0.25)", "(island_area_min 2.5)"] {
        assert!(text.contains(held), "the zone is edited away from the defaults: {held} in {text}");
    }
    let rerouted = format!(r#"{ZONE_TEXTS}const r = kelvin.board.reroute({{nets: ["+3V3"]}}); return {{r, zones: zoneTexts()}};"#);
    let reply = value(go(&mut engine, &rerouted, Mode::Apply));
    assert!(reply["r"].get("applied").is_none() && reply["r"]["refilled"] == json!(["GND"]), "{reply}");
    assert_eq!(reply["zones"], before, "reroute puts the zone back as it was");
    let opened = format!(
        r#"{ZONE_TEXTS}const ids = [...kelvin.find({{kind: "track", fields: ["id", "net"], limit: 1000}})].filter(t => t.net === "+3V3").map(t => t.id); kelvin.apply("item.delete", {{ids}});
const opens = kelvin.board.opens({{limit: 0}}).total; const r = kelvin.converge({{}}); return {{opens, r, after: kelvin.board.opens({{limit: 0}}).total, zones: zoneTexts()}};"#
    );
    let reply = value(go(&mut engine, &opened, Mode::Apply));
    assert!(reply["opens"].as_u64().unwrap() > 0 && reply["after"] == json!(0) && reply["r"]["converged"] == json!(true), "{reply}");
    assert_eq!(reply["zones"], before, "converge puts the zone back as it was");
}
