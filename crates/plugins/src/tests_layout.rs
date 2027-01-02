use serde_json::json;

use crate::Mode;
use crate::tests::{go, value};
use crate::tests_build::project;

const PARTS: &str = r##"const built = kelvin.build({
  parts: [
    {ref: "J1", symbol: "Connector_Generic:Conn_01x04", footprint: "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical"},
    {ref: "C1", pick: "cap 10uF 0805"},
  ],
  rails: ["+3V3", "GND"],
  nets: {"+3V3": ["J1.2", "C1.1"], "GND": ["J1.4", "C1.2"]},
  board: {place: "auto", size_mm: [25, 20]},
  FINISH
});
"##;

fn spec(finish: &str) -> String {
    PARTS.replace("FINISH", finish)
}

const ROUTED: &str = r#"finish: {pour: {net: "GND", layers: ["F.Cu"]}},"#;

#[test]
fn a_reroute_that_opens_a_connection_adds_a_drc_error_or_loses_ground_is_rolled_back_whole() {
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

    let mut draft = engine.begin_draft().unwrap();
    let mark = draft.mark();
    let route = kelvin_engine::core::Call { command: "board.autoroute".into(), args: json!({}) };
    engine.extend_draft(&mut draft, &[route]).unwrap();
    let job = engine.run_job();
    job.restart(Some(std::time::Duration::ZERO));
    assert!(job.cancelled());
    engine.rewind_draft(&mut draft, mark);
    assert_eq!(job.stopped_because(), None);
    assert!(!job.cancelled());
    engine.abort_draft(draft);

    let file = crate::testing::scratch("pair-detour").join("detour.kicad_pcb");
    let copper = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6))
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
(gr_rect (start 5 4) (end 35 16) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts"))
(net 0 "") (net 1 "D+") (net 2 "D-") (net 3 "GND")
(segment (start 10 10) (end 13 7) (width 0.2) (layer "F.Cu") (net "D+"))
(segment (start 13 7) (end 27 7) (width 0.2) (layer "F.Cu") (net "D+"))
(segment (start 27 7) (end 30 10) (width 0.2) (layer "F.Cu") (net "D+"))
(segment (start 10 11) (end 30 11) (width 0.2) (layer "F.Cu") (net "D-"))"#;
    let plane = r#"(zone (net "GND") (layer "B.Cu") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.15) (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3) (island_removal_mode 1)) (polygon (pts (xy 6 5)(xy 34 5)(xy 34 9)(xy 6 9)))))"#;
    let retry = r#"return kelvin.board.tune({nets:["D+","D-"],reroute:true})"#;
    for ground in ["", plane] {
        let mut board = copper.to_owned();
        for (i, x) in [(1, 10), (2, 30)] {
            board.push_str(&format!(r#"(footprint "Pair" (layer "F.Cu") (at {x} 10) (property "Reference" "U{i}" (at 0 2) (layer "F.SilkS"))
(pad "1" smd circle (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net "D+"))
(pad "2" smd circle (at 0 1) (size 0.5 0.5) (layers "F.Cu") (net "D-")))"#));
        }
        if ground.is_empty() {
            for i in 0..210 {
                let (x, y) = (6 + i % 28, 5 + i / 28);
                board.push_str(&format!(r#"(gr_text "x" (at {x} {y}) (layer "F.SilkS") (effects (font (size 0.2 0.2) (thickness 0.03))))"#));
            }
            board.push_str(r#"(footprint "Stub" (layer "F.Cu") (at 33 11) (property "Reference" "U3" (at 0 2) (layer "F.SilkS"))
(pad "1" smd circle (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net "D-")))
(segment (locked yes) (start 30 11) (end 33 11) (width 0.2) (layer "F.Cu") (net "D-"))"#);
        }
        std::fs::write(&file, format!("{board}{ground})")).unwrap();
        let mut engine = kelvin_engine::core::Engine::open(&file).unwrap();
        let before = kelvin_engine::pcb::write_board(engine.design().pcb());
        let result = value(go(&mut engine, retry, Mode::Apply));
        if ground.is_empty() {
            assert_eq!(result["lengths_mm"]["D-"], 20, "{result}");
            assert_eq!(result["lengths_mm"]["D+"], json!([22.485, 20]), "{result}");
            assert_eq!(result["rerouted"], true, "{result}");
        } else {
            assert_eq!(result["rerouted"], false, "{result}");
            assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
        }
    }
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

#[test]
fn moving_a_connector_reroutes_the_pad_instead_of_passing_a_pour_to_the_router() {
    let file = crate::testing::scratch("move-beside-pour").join("t.kicad_pcb");
    std::fs::write(&file, r#"
    (kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4")
    (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user "F.Silkscreen") (25 "Edge.Cuts" user))
    (net 0 "") (net 1 "GND")
    (gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "33333333-0000-4000-8000-000000000001"))
    (footprint "Pad" (layer "F.Cu") (uuid "33333333-0000-4000-8000-00000000000a") (at 131 115) (property "Reference" "J1" (at 0 2) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-00000000000b")) (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net "GND") (uuid "33333333-0000-4000-8000-00000000000c")))
    (footprint "Pad" (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000014") (at 115 115) (property "Reference" "J2" (at 0 2) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000015")) (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net "GND") (uuid "33333333-0000-4000-8000-000000000016")))
    (footprint "Pad" (layer "F.Cu") (uuid "33333333-0000-4000-8000-00000000001e") (at 111 115) (property "Reference" "J3" (at 0 2) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-00000000001f")) (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net "GND") (uuid "33333333-0000-4000-8000-000000000020")))
    (segment (start 115 115) (end 111 115) (width 0.25) (layer "F.Cu") (net "GND") (uuid "33333333-0000-4000-8000-000000000002"))
    (zone (net "GND") (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000003") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1)) (polygon (pts (xy 138 106) (xy 119 106) (xy 119 124) (xy 138 124))))
    )
"#).unwrap();
    let mut engine = kelvin_engine::core::Engine::open(&file).unwrap();
    let moved = value(go(&mut engine, r#"
        kelvin.apply("zone.fill", {});
        kelvin.patch([{ref: "J2", pos: [106, 122]}]);
        const part = kelvin.find({kind: "part", ref: "J2", fields: ["x", "y"]})[0];
        return [part.x, part.y, kelvin.find({kind: "zone", fields: ["id"]})[0].id];
    "#, Mode::Apply));
    assert_eq!(moved, json!([106, 122, "33333333-0000-4000-8000-000000000003"]));
}

#[test]
fn arrange_keeps_the_try_that_routes_best_and_leaves_no_trial_copper() {
    let (_dir, mut engine) = project("layout-tries");
    value(go(&mut engine, &format!("{}return built.placed", spec("")), Mode::Apply));
    let script = r#"const done = kelvin.layout.arrange({parts: "all", tries: 3, route_seconds: 5});
const why = (tries) => { try { kelvin.layout.arrange({parts: "all", tries}); return "accepted"; } catch (error) { return String(error.message + " " + (error.cause ?? "")); } };
const more = kelvin.layout.arrange({parts: "all", tries: 2, from: 3, route_seconds: 5, max_seconds: 1});
return {done, more, tracks: [...kelvin.find({kind: "track", fields: ["id"], limit: 1000})].length, none: why(0), half: why(1.5)};"#;
    let reply = value(go(&mut engine, script, Mode::Apply));
    let tried = reply["done"]["tried"].as_array().unwrap();
    assert_eq!(tried.len(), 3, "{reply}");
    let chosen = &tried[reply["done"]["chosen"].as_u64().unwrap() as usize];
    assert!(tried.iter().all(|one| chosen["open"].as_u64() <= one["open"].as_u64()), "the best one is kept: {reply}");
    assert_eq!(reply["done"]["wire_mm"][1], chosen["wire_mm"], "the board has the placement that was chosen: {reply}");
    let went_on: Vec<_> = reply["more"]["tried"].as_array().unwrap().iter().map(|one| one["attempt"].clone()).collect();
    assert_eq!(went_on, [serde_json::json!("now"), serde_json::json!(3)], "{reply}");
    assert!(reply["more"]["continue"].as_str().unwrap().contains("from: 4, tries: 1"), "{reply}");
    assert_eq!(reply["tracks"], 0, "{reply}");
    assert!(reply["none"].as_str().unwrap().contains("tries is 0") && reply["half"].as_str().unwrap().contains("tries is 1.5"), "{reply}");
}

#[test]
fn arrange_keeps_fixed_parts_and_areas_and_names_what_a_rule_gets_wrong() {
    let (_dir, mut engine) = project("layout-rules");
    value(go(&mut engine, &format!("{}return built.placed", spec("")), Mode::Apply));
    let script = r#"const at = () => Object.fromEntries(kelvin.parts().map(p => [p.ref, [p.x, p.y]]));
const before = at(); const [x, y] = before.C1; const box = [x - 3, y - 3, x + 3, y + 3];
const done = kelvin.layout.arrange({parts: "all", fixed: ["J1"], areas: [{parts: ["C1"], box}], together: [["J1", "C1"]], nets: {"+3V3": 4}});
const why = (rules) => { try { kelvin.layout.arrange({parts: "all", ...rules}); return "accepted"; } catch (error) { return String(error.message + " " + (error.cause ?? "")); } };
return {before, after: at(), box, done, part: why({together: [["C1", "U9"]]}), net: why({nets: {NOPE: 2}}), weight: why({nets: {"+3V3": 99}}), shape: why({areas: [{parts: ["C1"], box: [1, 2]}]})};"#;
    let reply = value(go(&mut engine, script, Mode::Apply));
    assert_eq!(reply["before"]["J1"], reply["after"]["J1"], "a fixed part stays: {reply}");
    assert_eq!(reply["done"]["placed"], 1, "{reply}");
    let number = |value: &serde_json::Value| value.as_f64().unwrap();
    for axis in 0..2 {
        let at = number(&reply["after"]["C1"][axis]);
        assert!(at > number(&reply["box"][axis]) && at < number(&reply["box"][axis + 2]), "C1 stays in its area: {reply}");
    }
    for (rule, word) in [("part", "U9"), ("net", "NOPE"), ("weight", "99"), ("shape", "box")] {
        assert!(reply[rule].as_str().unwrap().contains(word), "{rule} names {word}: {reply}");
    }
}
