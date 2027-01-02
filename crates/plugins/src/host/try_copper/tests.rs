use kelvin_engine::core::Engine;
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::{Value, json};

use crate::policy::Permission;
use crate::tests_agent::{go, returned as value};
use crate::{Mode, Permissions, Script, run};

const BLOCKER: &str = "bbbbbbbb-0000-4000-8000-000000000001";
const OLD: &str = "bbbbbbbb-0000-4000-8000-000000000002";

const DIRECT: &str = "[{command: 'board.add_track', args: {layer: 'F.Cu', start: [mm(110), mm(115)], end: [mm(130), mm(115)]}}]";
const AROUND: &str = "[
    {command: 'board.add_track', args: {layer: 'F.Cu', start: [mm(110), mm(115)], end: [mm(115), mm(124)]}},
    {command: 'board.add_track', args: {layer: 'F.Cu', start: [mm(115), mm(124)], end: [mm(125), mm(124)]}},
    {command: 'board.add_track', args: {layer: 'F.Cu', start: [mm(125), mm(124)], end: [mm(130), mm(115)]}},
]";

fn part(n: u32, reference: &str, (x, y): (u32, u32), net: &str) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-{n:012}\") (at {x} {y}) (property \"Reference\" \"{reference}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"aaaaaaaa-0001-4000-8000-{n:012}\") (effects (font (size 1 1) (thickness 0.15)))) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"aaaaaaaa-0002-4000-8000-{n:012}\")))"
    )
}

fn segment(id: &str, (x1, y1): (u32, u32), (x2, y2): (u32, u32), locked: bool, net: &str) -> String {
    let locked = if locked { " (locked yes)" } else { "" };
    format!("(segment (start {x1} {y1}) (end {x2} {y2}) (width 0.25){locked} (layer \"F.Cu\") (net \"{net}\") (uuid \"{id}\"))")
}

fn engine(name: &str, items: &[String]) -> Engine {
    let dir = crate::testing::scratch(name);
    let board = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (7 \"B.SilkS\" user) (25 \"Edge.Cuts\" user)) (gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\")) {})",
        items.join(" ")
    );
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    Engine::open(&dir.join("t.kicad_pro")).unwrap()
}

fn blocked(name: &str) -> Engine {
    engine(name, &[part(1, "J1", (110, 115), "SIG"), part(2, "J2", (130, 115), "SIG"), segment(BLOCKER, (120, 110), (120, 120), true, "BLK")])
}

fn tracks(engine: &Engine) -> Vec<BoardTrack> {
    engine.design().pcb().tracks.to_vec()
}

#[test]
fn a_crossing_candidate_is_rejected_with_the_obstruction_and_the_alternate_is_one_undo_step() {
    let mut items = vec![part(1, "J1", (110, 115), "SIG"), part(2, "J2", (130, 115), "SIG"), part(3, "J3", (120, 115), "BLK")];
    for i in 0..210 {
        let (x, y) = (105 + i % 30, 102 + i / 30);
        items.push(format!(r#"(gr_text "x" (at {x} {y}) (layer "F.SilkS") (effects (font (size 0.2 0.2) (thickness 0.03))))"#));
    }
    let mut engine = engine("try-alternate", &items);
    let original = tracks(&engine);
    let outcome = go(&mut engine, &format!("return kelvin.tryCopper({{candidates: [{DIRECT}, {AROUND}]}})"));
    let result = value(&outcome);
    assert_eq!((&result["accepted"], &result["applied"]), (&json!(1), &json!(true)), "{result}");
    let first = &result["tried"][0];
    assert_eq!((&first["ok"], &first["reason"]), (&json!(false), &json!("checks_failed")), "{result}");
    let obstructed = first["violations"].as_array().unwrap().iter().any(|violation| violation["existing"].as_array().unwrap().contains(&json!("aaaaaaaa-0002-4000-8000-000000000003")) && (violation["at"][0].as_f64().unwrap() - 120.0).abs() < 1.0);
    assert!(obstructed, "{result}");
    assert_eq!(tracks(&engine).len(), 3);
    engine.undo().unwrap();
    assert_eq!(tracks(&engine), original);
}

#[test]
fn rejected_and_previewed_candidates_leave_no_change_and_earlier_edits_stay() {
    let mut engine = blocked("try-rollback");
    let (original, revision) = (tracks(&engine), engine.revision());
    let outcome = go(&mut engine, &format!("return kelvin.tryCopper({{candidates: [{DIRECT}]}})"));
    assert_eq!(value(&outcome)["accepted"], Value::Null);
    assert!(outcome.diff.is_empty(), "{:?}", outcome.diff);
    let preview = go(&mut engine, &format!("return kelvin.tryCopper({{candidates: [{AROUND}], preview: true}})"));
    let result = value(&preview);
    assert_eq!((&result["accepted"], &result["applied"]), (&json!(0), &json!(false)), "{result}");
    assert!(preview.diff.is_empty(), "{:?}", preview.diff);
    assert_eq!((tracks(&engine), engine.revision()), (original, revision));
    let after = go(&mut engine, &format!("kelvin.apply('board.add_track', {{layer: 'F.Cu', start: [mm(105), mm(105)], end: [mm(106), mm(105)]}}); return kelvin.tryCopper({{candidates: [{DIRECT}]}})"));
    assert_eq!(value(&after)["accepted"], Value::Null);
    assert_eq!(tracks(&engine).len(), 2);
}

#[test]
fn a_candidate_that_separates_joined_pads_is_rejected() {
    let mut engine = engine("try-disconnect", &[part(1, "J1", (110, 115), "SIG"), part(2, "J2", (130, 115), "SIG"), segment(OLD, (110, 115), (130, 115), false, "SIG")]);
    let remove = format!("{{command: 'item.delete', args: {{ids: ['{OLD}']}}}}");
    let moved = format!("[{remove}, ...{AROUND}]");
    let outcome = go(&mut engine, &format!("return kelvin.tryCopper({{candidates: [[{remove}], {moved}]}})"));
    let result = value(&outcome);
    assert_eq!(result["accepted"], json!(1), "{result}");
    assert_eq!(result["tried"][0]["disconnected"][0]["pads"], json!(["J1.1", "J2.1"]), "{result}");
    assert_eq!(tracks(&engine).len(), 3);
}

#[test]
fn a_refused_zone_never_approves_copper_against_a_stale_fill() {
    let zone = r#"(zone (net "GND") (layer "F.Cu") (uuid "99999999-0000-4000-8000-000000000001") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (fill yes (mode hatch) (thermal_gap 0.5) (thermal_bridge_width 0.5) (hatch_thickness 0.3) (hatch_gap -0.3) (hatch_orientation 0)) (polygon (pts (xy 102 102) (xy 110 102) (xy 110 108) (xy 102 108))))"#;
    let mut engine = engine("try-refused", &[part(1,"J1",(110,115),"SIG"), part(2,"J2",(130,115),"SIG"), zone.into()]);
    let before = kelvin_engine::pcb::write_board(engine.design().pcb());
    let outcome = go(&mut engine, &format!("return kelvin.tryCopper({{candidates: [{DIRECT}]}})"));
    let error = outcome.result.expect_err("invalid hatch grid").to_string();
    assert!(error.contains("99999999-0000-4000-8000-000000000001") && error.contains("cannot verify copper"), "{error}");
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
    assert_eq!(engine.undo_depth(), 0);
}

#[test]
fn the_zones_are_refilled_before_the_connections_are_compared() {
    let zone = "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000001\") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.25) (filled_areas_thickness no) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 105 105) (xy 135 105) (xy 135 125) (xy 105 125))))";
    let items = [part(1, "G1", (110, 115), "GND"), part(2, "G2", (130, 115), "GND"), part(3, "S1", (120, 103), "SIG"), part(4, "S2", (120, 127), "SIG"), zone.to_string()];
    let mut engine = engine("try-zone", &items);
    let line = |from: (u32, u32), to: (u32, u32)| format!("{{command: 'board.add_track', args: {{layer: 'F.Cu', start: [mm({}), mm({})], end: [mm({}), mm({})]}}}}", from.0, from.1, to.0, to.1);
    let through = format!("[{}]", line((120, 103), (120, 127)));
    let outside = format!("[{}, {}, {}]", line((120, 103), (137, 103)), line((137, 103), (137, 127)), line((137, 127), (120, 127)));
    let outcome = go(&mut engine, &format!("return kelvin.tryCopper({{candidates: [{through}, {outside}]}})"));
    let result = value(&outcome);
    assert_eq!(result["accepted"], json!(1), "{result}");
    assert_eq!(result["tried"][0]["disconnected"][0]["pads"], json!(["G1.1", "G2.1"]), "{result}");
    assert_eq!(tracks(&engine).len(), 3);
    assert!(engine.design().pcb().zones[0].fills.values().any(|fill| !fill.outlines.is_empty()));
}

#[test]
fn splitting_locked_copper_is_rejected() {
    let mut engine = blocked("try-locked-split");
    let original = tracks(&engine);
    let outcome = go(&mut engine, "return kelvin.tryCopper({candidates: [[{command: 'board.add_track', args: {layer: 'F.Cu', start: [mm(120), mm(115)], end: [mm(124), mm(115)]}}]]})");
    let result = value(&outcome);
    assert_eq!((&result["tried"][0]["reason"], &result["tried"][0]["items"][0]["id"]), (&json!("locked_copper"), &json!(BLOCKER)), "{result}");
    assert_eq!(tracks(&engine), original);
}

#[test]
fn a_bad_later_candidate_stops_the_call_before_the_first_edit() {
    let mut engine = blocked("try-preflight");
    let original = tracks(&engine);
    let bad = [
        format!("[{{command: 'item.delete', args: {{ids: ['{BLOCKER}']}}}}]"),
        "[{command: 'board.add_via', args: {}}]".to_string(),
        "[{command: 'item.move', args: {ids: ['J1'], dx: mm(1)}}]".to_string(),
    ];
    for (second, said) in bad.iter().zip(["is locked", "board.add_via", "item.move"]) {
        let outcome = go(&mut engine, &format!("return kelvin.tryCopper({{candidates: [{AROUND}, {second}]}})"));
        let failure = outcome.result.expect_err("the second candidate is refused").to_string();
        assert!(failure.contains("candidates[1]") && failure.contains(said), "{failure}");
        assert_eq!(tracks(&engine), original);
    }
}

#[test]
fn a_reader_can_preview_candidates_but_not_keep_one() {
    let mut engine = blocked("try-reader");
    let original = tracks(&engine);
    let reader = |engine: &mut Engine, preview: bool| {
        let mut script = Script::agent(format!("return kelvin.tryCopper({{candidates: [{AROUND}], preview: {preview}}})"), crate::Caller::User);
        script.permissions = Permissions::of(&[Permission::BoardRead]);
        run(engine, script, Mode::Apply)
    };
    assert_eq!(value(&reader(&mut engine, true))["accepted"], json!(0));
    let denied = reader(&mut engine, false).result.expect_err("a reader cannot keep copper").to_string();
    assert!(denied.contains("permission"), "{denied}");
    assert_eq!(tracks(&engine), original);
}

#[test]
fn a_rejected_label_layout_leaves_no_text_and_the_winner_is_one_undo() {
    let mut engine = engine("try-labels", &[]);
    let before = kelvin_engine::pcb::write_board(engine.design().pcb());
    let script = r#"
        const text = x => ({at:[mm(x),mm(112)],layer:"F.SilkS",text:"IN"});
        const candidates = [[text(106),text(106)], [text(115),text(125)]];
        return kelvin.tryLabels({candidates});
    "#;
    let preview = value(&go(&mut engine, &script.replace("{candidates}", "{candidates,preview:true}")));
    assert_eq!(preview["accepted"], 1, "{preview}");
    assert_eq!(preview["applied"], false);
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
    let result = value(&go(&mut engine, script));
    assert_eq!(result["accepted"], 1, "{result}");
    assert_eq!(result["tried"][0]["reason"], "checks_failed");
    assert_eq!(result["diff"]["added"].as_array().unwrap().len(), 2);
    assert_eq!(engine.design().pcb().drawings.len(), 3);
    engine.undo().unwrap();
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
    for invalid in [script.replace("F.SilkS","F.Cu"), script.replace("text:\"IN\"", "document:'lib:R',text:'IN'")] {
        assert!(go(&mut engine, &invalid).result.is_err());
        assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
    }
}
