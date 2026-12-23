use std::path::PathBuf;

use kelvin_engine::core::Engine;
use serde_json::{Value, json};

use crate::{Mode, Outcome, Script, run};

pub(crate) const BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(net 1 "VCC")
	(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
	(footprint "R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222222") (at 110 110)
		(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333333") (effects (font (size 1 1))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444444") (effects (font (size 1 1))))
		(pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "VCC") (uuid "55555555-5555-5555-5555-555555555551"))
		(pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "VCC") (uuid "55555555-5555-5555-5555-555555555552"))
	)
)
"#;

pub(crate) fn engine(name: &str) -> Engine {
    let dir = crate::testing::scratch(name);
    let file: PathBuf = dir.join("t.kicad_pcb");
    std::fs::write(&file, BOARD).unwrap();
    Engine::open(&file).unwrap()
}

pub(crate) fn go(engine: &mut Engine, source: &str) -> Outcome {
    run(engine, Script::agent(source, crate::Caller::User), Mode::Apply)
}

fn value(outcome: Outcome) -> Value {
    match outcome.result {
        Ok(value) => value.unwrap_or(Value::Null),
        Err(failure) => panic!("{failure}"),
    }
}

fn error(outcome: Outcome) -> String {
    match outcome.result {
        Ok(value) => panic!("the script succeeded with {value:?}"),
        Err(failure) => failure.to_string(),
    }
}

#[test]
fn a_promise_chain_on_a_synchronous_call_says_what_to_do() {
    let mut engine = engine("chain");
    let text = error(go(&mut engine, "return kelvin.pads(['R1']).then(p => p.length)"));
    assert!(text.contains("synchronous") && text.contains(".catch") && text.contains("try/catch"), "{text}");
    let sliced = value(go(&mut engine, "const found = kelvin.find({kind: 'part'});\nreturn [found.length, found.slice(0, 2).map(p => p.ref), found.parts]"));
    assert_eq!((&sliced[0], &sliced[1], sliced[2][0]["ref"].as_str()), (&json!(1), &json!(["R1"]), Some("R1")));
}

#[test]
fn the_names_an_agent_guesses_for_a_kind_or_a_column_are_taken() {
    let mut engine = engine("aliases");
    let by_footprint = value(go(&mut engine, "return kelvin.find({kind: 'footprint'}).parts.map(p => p.ref)"));
    assert_eq!(by_footprint, json!(["R1"]));
    let rows = value(go(&mut engine, "return kelvin.find({kind: 'part', fields: ['ref', 'rotation']}).parts"));
    assert_eq!(rows, json!([{ "ref": "R1", "rot": 0 }]));
}

#[test]
fn board_text_selectors_can_remove_a_note_without_touching_the_back_or_a_part_field() {
    let file = crate::testing::scratch("board-text-selector").join("t.kicad_pcb");
    std::fs::write(&file, BOARD.replace("(25 ", r#"(5 "F.SilkS" user) (7 "B.SilkS" user) (25 "#)).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let rows = value(go(&mut engine, r#"
        for (const layer of ["F.SilkS","B.SilkS"])
            kelvin.apply("board.add_text",{text:"R1",at:[120000000,110000000],layer});
        const front = kelvin.find({kind:"text",text:"R*",layer:"F.SilkS"});
        if (front.length !== 1) throw Error(JSON.stringify(front));
        kelvin.apply("item.delete",{ids:[front[0].id]});
        return [kelvin.find("text","R*").map(r=>[r.text,r.layer,r.x]), kelvin.find("part").map(r=>r.ref)];
    "#));
    assert_eq!(rows, json!([[["R1","B.Silkscreen",120]], ["R1"]]));
}

#[test]
fn help_describes_the_script_api_as_well_as_the_engine() {
    let mut engine = engine("help");
    let found = value(go(&mut engine, "return kelvin.help('find')"));
    assert_eq!(found["kind"], "script api");
    assert!(found["about"].as_str().unwrap().contains("kind?:"), "{found}");
    let help = value(go(&mut engine, r#"return ["kelvin.footprints()", "Footprint", "type:Footprint", "footprint"].map(name=>{const d=kelvin.help(name); return [d.kind,d.name]})"#));
    assert_eq!(help,json!([["script api","kelvin.footprints"],["type","Footprint"],["type","Footprint"],["script api","kelvin.footprint"]]));
    let engine_name = value(go(&mut engine, "return kelvin.help('item.move').kind"));
    assert_eq!(engine_name, "command");
}

#[test]
fn a_route_takes_pad_names_and_a_wrong_pad_lists_the_pads() {
    let mut engine = engine("route");
    let text = error(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.9', to: 'R1.2', net: 'VCC'})"));
    assert!(text.contains("R1 has no pad 9") && text.contains("the pads of R1 are 1, 2"), "{text}");
    let text = error(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.1', to: 'R1.2', net: 'VCC', mode: 'sideways'})"));
    assert!(!text.contains("is not [x, y]") && !text.contains("not a length"), "{text}");
}

const MANY_PARTS: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(footprint "R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 100 100)
		(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333331") (effects (font (size 1 1))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444441") (effects (font (size 1 1))))
	)
	(footprint "R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222222") (at 110 100)
		(property "Reference" "R2" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333332") (effects (font (size 1 1))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444442") (effects (font (size 1 1))))
	)
	(footprint "R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222223") (at 120 100)
		(property "Reference" "R10" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333333") (effects (font (size 1 1))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444443") (effects (font (size 1 1))))
	)
)
"#;

#[test]
fn find_pages_the_distinct_union_once_even_when_identity_is_projected_out() {
    let file = crate::testing::scratch("find-pages").join("t.kicad_pcb");
    let board = MANY_PARTS.replace("(net 0 \"\")", "(net 0 \"\") (net 1 \"GND\") (net 2 \"+1V8\")");
    let extra: String = (3..=65).map(|n| format!("(net {n} \"N{n}\")")).collect();
    std::fs::write(&file, board.replacen("(footprint", &format!("{extra}(footprint"), 1)).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let pages = value(go(&mut engine, r#"
        const page = (ref, from) => {
            const p = kelvin.find({ref, from, limit: 2, fields: ["ref"]});
            return [p.slice(), p.matches, p.next_from];
        };
        const refs = ["R2", "R*", "R1"];
        const nets = net => kelvin.find({kind: "net", net, fields: ["vias"]}).slice();
        return [page("R*", 0), page(refs, 0), page(refs, 2), page(refs, 3), page([], 0),
            nets(["N*", "N3"]).length, nets(["GND", "+1V8", "GND"]), kelvin.find({kind: "net", net: ["GND", "+1V8"]}).map(n => n.net)];
    "#));
    assert_eq!(pages, json!([
        [[{"ref":"R1"},{"ref":"R2"}],3,2], [[{"ref":"R2"},{"ref":"R1"}],3,2],
        [[{"ref":"R10"}],3,null], [[],3,null], [[],0,null],
        63, [{"vias":0},{"vias":0}], ["GND","+1V8"]
    ]));
}

#[test]
fn a_find_by_two_overlapping_globs_lists_each_part_once() {
    let file = crate::testing::scratch("find-list").join("t.kicad_pcb");
    std::fs::write(&file, MANY_PARTS).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let both = value(go(&mut engine, r#"const found = kelvin.find({ref: ["R*", "R1"]}); return [found.length, found.matches, found.parts.map(p => p.ref)]"#));
    assert_eq!((&both[0], &both[1]), (&json!(3), &json!(3)), "{both}");
    let mut refs: Vec<&str> = both[2].as_array().unwrap().iter().map(|ref_| ref_.as_str().unwrap()).collect();
    refs.sort_unstable();
    assert_eq!(refs, ["R1", "R10", "R2"]);
    let one = value(go(&mut engine, r#"const found = kelvin.find({ref: "R*"}); return [found.length, found.matches]"#));
    assert_eq!(both[0], one[0]);
    assert_eq!(both[1], one[1]);
    let limited = value(go(&mut engine, r#"const found = kelvin.find({ref: ["R*", "R1"], limit: 2}); return [found.length, found.matches]"#));
    assert_eq!(limited, json!([2, 3]));
    let mut text = String::from("(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(generator_version \"10.0\")\n\t(general (thickness 1.6))\n\t(paper \"A4\")\n\t(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n\t(net 0 \"\")\n");
    for n in 1..=60 {
        text.push_str(&format!("\t(footprint \"R\" (layer \"F.Cu\") (uuid \"22222222-2222-2222-2222-{:012x}\") (at {} 100)\n\t\t(property \"Reference\" \"R{n}\" (at 0 0 0) (layer \"F.SilkS\") (uuid \"33333333-3333-3333-3333-{:012x}\") (effects (font (size 1 1))))\n\t\t(property \"Value\" \"10k\" (at 0 1 0) (layer \"F.Fab\") (uuid \"44444444-4444-4444-4444-{:012x}\") (effects (font (size 1 1))))\n\t)\n", 0x2200 + n, 100 + n, 0x3300 + n, 0x4400 + n));
    }
    text.push_str(")\n");
    let many_file = crate::testing::scratch("find-list-many").join("t.kicad_pcb");
    std::fs::write(&many_file, text).unwrap();
    let mut many_engine = Engine::open(&many_file).unwrap();
    let wide = value(go(&mut many_engine, r#"const found = kelvin.find({ref: ["R*", "R1"]}); return [found.length, found.matches]"#));
    assert_eq!(wide, json!([60, 60]), "without a limit the script receives every distinct part");
    let page = value(go(&mut many_engine, r#"const found = kelvin.find({ref: ["R*", "R1"], limit: 50}); return [found.length, found.matches, found.next_from]"#));
    assert_eq!(page, json!([50, 60, 50]));
}

#[test]
fn a_failed_query_names_itself_and_suggests_the_call_that_answers() {
    let mut engine = engine("query-guess");
    let text = error(go(&mut engine, "kelvin.query('net.list', {})"));
    assert!(text.contains("net.list") && text.contains("did you mean kelvin.find({kind: \"net\"})") && text.contains("use it directly"), "{text}");
    let caught = value(go(&mut engine, r#"try { kelvin.query("board.tracks",{net:"GND"}) } catch(e) { return [e.reason, e.effects.memory, e.next] }"#));
    assert_eq!(caught, json!(["unknown_name","unchanged",r#"kelvin.find({kind: "track", net: "GND"})"#]));
    let plain = error(go(&mut engine, "kelvin.query('zzz_nope', {})"));
    assert!(!plain.contains("did you mean"), "{plain}");
}

#[test]
fn board_add_track_net_is_checked_against_the_net_at_its_start() {
    let mut engine = engine("track-net");
    let wrong = error(go(&mut engine, "kelvin.apply('board.add_track', {layer: 'F.Cu', start: [109000000, 110000000], end: [109000000, 105000000], net: 'GND'})"));
    assert!(wrong.contains("wrong net") && wrong.contains("VCC") && wrong.contains("GND"), "{wrong}");
    value(go(&mut engine, "kelvin.apply('board.add_track', {layer: 'F.Cu', start: [109000000, 110000000], end: [109000000, 105000000], net: 'VCC'})"));
    value(go(&mut engine, "kelvin.apply('board.add_track', {layer: 'F.Cu', start: 'R1.1', end: [109000000, 104000000], net: 'VCC'})"));
    value(go(&mut engine, "kelvin.apply('board.add_track', {layer: 'F.Cu', start: ['109mm', '110mm'], end: [109000000, 103000000], net: 'VCC'})"));
    let tracks = value(go(&mut engine, "return kelvin.find({kind: 'track'}).length"));
    assert_eq!(tracks, json!(3));
}

#[test]
fn board_route_waypoints_lay_straight_segments_through_them() {
    let mut engine = engine("route-waypoints");
    value(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.1', to: 'R1.2', layer: 'F.Cu', waypoints: [[110000000, 105000000]]})"));
    let lines = value(go(&mut engine, "return kelvin.find({kind: 'track', fields: ['x1', 'y1', 'x2', 'y2']}).tracks.map(t => [t.x1, t.y1, t.x2, t.y2])"));
    assert_eq!(lines.as_array().unwrap().len(), 2, "{lines}");
    let touches = |point: f64| lines.as_array().unwrap().iter().any(|line| line.as_array().unwrap().iter().any(|value| value.as_f64() == Some(point)));
    assert!(touches(105.0), "{lines}");
    let wrong_net = error(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.1', to: 'R1.2', layer: 'F.Cu', waypoints: [[110000000, 105000000]], net: 'GND'})"));
    assert!(wrong_net.contains("wrong net") && wrong_net.contains("VCC"), "{wrong_net}");
    let no_layer = error(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.1', to: 'R1.2', waypoints: [[110000000, 105000000]]})"));
    assert!(no_layer.contains("waypoint route takes") && no_layer.contains("layer"), "{no_layer}");
    let extra = error(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.1', to: 'R1.2', layer: 'F.Cu', waypoints: [[110000000, 105000000]], mode: 'shove'})"));
    assert!(extra.contains("waypoint route takes") && extra.contains("mode"), "{extra}");
}

#[test]
fn a_plain_integer_under_a_micrometre_names_mm() {
    let mut engine = engine("tiny-length");
    let refused = error(go(&mut engine, "kelvin.apply('item.move', {ids: ['R1'], dx: 500})"));
    assert!(refused.contains("under a micrometre") && refused.contains("did you mean mm(500)?"), "{refused}");
    value(go(&mut engine, "kelvin.apply('item.move', {ids: ['R1'], dx: '500nm'})"));
    value(go(&mut engine, "kelvin.apply('item.move', {ids: ['R1'], dx: 1000})"));
}

#[test]
fn a_bad_argument_shows_the_signature_of_the_command() {
    let mut engine = engine("usage");
    let text = error(go(&mut engine, "kelvin.apply('item.delete', {document: 'x.kicad_pcb', ids: ['id:22222222-2222-2222-2222-222222222222']})"));
    assert!(text.contains(r#"kelvin.apply("item.delete", {ids: id[]"#), "{text}");
}

const WALLED: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(net 1 "GND")
	(net 2 "A")
	(gr_rect (start 100 96) (end 120 114) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111401"))
	(zone (net "GND") (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111402") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 100) (xy 120 100) (xy 120 110) (xy 100 110))))
	(footprint "P" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111407") (at 103 105)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "11111111-1111-1111-1111-111111111408")))
	(footprint "P" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111409") (at 117 105)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "11111111-1111-1111-1111-111111111410")))
	(footprint "P" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111403") (at 110 98)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "11111111-1111-1111-1111-111111111404")))
	(footprint "P" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111405") (at 110 112)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "11111111-1111-1111-1111-111111111406")))
)
"#;

#[test]
fn an_autoroute_that_fails_some_connections_says_which_even_if_the_script_returns_nothing() {
    let file = crate::testing::scratch("autoroute-left").join("t.kicad_pcb");
    std::fs::write(&file, WALLED).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let outcome = go(&mut engine, "kelvin.apply('board.autoroute', {nets: ['A'], vias: false}); return 1;");
    match &outcome.result {
        Ok(Some(returned)) => assert_eq!(*returned, json!(1), "the script returned only 1"),
        Ok(None) => panic!("the script returned nothing"),
        Err(failure) => panic!("the script failed: {failure}"),
    }
    let report = crate::reply(&outcome);
    let autoroute = &report["autoroute"];
    assert_eq!((autoroute["routed"].as_u64(), autoroute["of"].as_u64(), report["left_undone"].as_u64()), (Some(0), Some(1), Some(1)), "{report}");
    let open = &autoroute["failed"][0];
    assert_eq!(open["net"], "A", "{report}");
    assert_eq!(open["kind"], "plane_split", "{report}");
    assert_eq!(autoroute["failed_cursor"], Value::Null, "{report}");
    let at = open["at_mm"].as_array().unwrap();
    assert_eq!(at[0].as_f64(), Some(110.0), "{report}");
    assert!(matches!(at[1].as_f64(), Some(98.0) | Some(112.0)), "{report}");
    assert!(open["why"].as_str().unwrap().contains("zone"), "{report}");
    assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
}

const TWO_CONNECTIONS: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 1 "GND")
	(net 2 "A")
	(net 3 "B")
	(gr_rect (start 100 96) (end 140 130) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111401"))
	(zone (net "GND") (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111402") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 100) (xy 140 100) (xy 140 110) (xy 100 110))))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000001") (at 101.2 105)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "22222222-0000-4000-8000-000000000002")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000003") (at 138.8 105)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "22222222-0000-4000-8000-000000000004")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000005") (at 110 98)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "22222222-0000-4000-8000-000000000006")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000007") (at 110 112)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "22222222-0000-4000-8000-000000000008")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000009") (at 125 120)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 3 "B") (uuid "22222222-0000-4000-8000-00000000000a")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-00000000000b") (at 135 120)
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 3 "B") (uuid "22222222-0000-4000-8000-00000000000c")))
)
"#;

#[test]
fn a_dry_route_survives_until_the_next_script_accepts_it() {
    let file = crate::testing::scratch("autoroute-held").join("t.kicad_pcb");
    std::fs::write(&file, TWO_CONNECTIONS).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let before = kelvin_engine::pcb::write_board(engine.design().pcb());
    let preview = value(go(&mut engine, "return kelvin.apply('board.autoroute', {nets:['B'], dry_run:true, vias:false});"));
    let id = preview["output"][0]["run_id"].as_str().unwrap();
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
    let kept = value(go(&mut engine, &format!("return kelvin.apply('board.autoroute_accept', {{run_id:'{id}', mode:'all'}});")));
    assert_eq!(kept["output"][0]["kept"], json!(["B"]));
    assert_ne!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
    engine.undo().unwrap();
    assert_eq!(kelvin_engine::pcb::write_board(engine.design().pcb()), before);
}

#[test]
fn a_do_that_autoroutes_shows_what_stayed_open() {
    let file = crate::testing::scratch("autoroute-digest").join("t.kicad_pcb");
    std::fs::write(&file, TWO_CONNECTIONS).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let outcome = go(&mut engine, "kelvin.apply('board.autoroute', {nets: ['A', 'B'], vias: false}); return 1;");
    let report = crate::reply(&outcome);
    let autoroute = &report["autoroute"];
    assert_eq!((autoroute["routed"].as_u64(), autoroute["of"].as_u64(), autoroute["failed_total"].as_u64()), (Some(1), Some(2), Some(1)), "{report}");
    assert_eq!(autoroute["failed"][0]["net"], "A", "{report}");
    assert_eq!(autoroute["open_by"]["next"]["args"]["nets"], json!(["A"]), "{report}");
    assert_eq!(autoroute["open_by"]["next"]["args"]["vias"], false, "{report}");
    assert!(autoroute["failed"][0]["why"].as_str().unwrap().contains("zone"), "{report}");
    assert!(autoroute["failed"][0]["from"].as_str().is_some_and(|name| !name.is_empty()), "{report}");
    assert_eq!(report["left_undone"].as_u64(), Some(1), "{report}");
    assert!(report.get("reports").is_none() && report.get("left").is_none(), "{report}");
}

const POWER_SCH: &str = r##"(kicad_sch (version 20260306) (generator "eeschema") (generator_version "10.0")
(uuid "aaaaaaaa-0000-4000-8000-0000000000ff") (paper "A4")
(lib_symbols
(symbol "Lib:R" (exclude_from_sim no) (in_bom yes) (on_board yes)
(property "Reference" "R" (at 2.032 0 90) (effects (font (size 1.27 1.27)))) (property "Value" "R" (at 0 0 90) (effects (font (size 1.27 1.27))))
(symbol "R_1_1" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none)))
(pin passive line (at 0 3.81 270) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
(pin passive line (at 0 -3.81 90) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))
(symbol "Lib:+3V3" (power global) (exclude_from_sim no) (in_bom yes) (on_board yes)
(property "Reference" "#PWR" (at 0 -3.81 0) (effects (font (size 1.27 1.27)))) (property "Value" "+3V3" (at 0 3.81 0) (effects (font (size 1.27 1.27))))
(symbol "+3V3_1_1" (pin power_in line (at 0 0 0) (length 1.27) (name "+3V3" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))))
(symbol "Lib:PWR_FLAG" (power global) (exclude_from_sim no) (in_bom yes) (on_board yes)
(property "Reference" "#FLG" (at 0 -3.81 0) (effects (font (size 1.27 1.27)))) (property "Value" "PWR_FLAG" (at 0 3.81 0) (effects (font (size 1.27 1.27))))
(symbol "PWR_FLAG_1_1" (pin power_in line (at 0 0 0) (length 1.27) (name "PWR_FLAG" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27))))))))
(symbol (lib_id "Lib:R") (at 50.8 93.98 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)
(uuid "aaaaaaaa-0000-4000-8000-000000000001") (property "Reference" "R1" (at 0 0 0) (effects (font (size 1.27 1.27)))) (property "Value" "R" (at 0 0 0) (effects (font (size 1.27 1.27))))
(pin "1" (uuid "aaaaaaaa-0000-4000-8000-000000000002")) (pin "2" (uuid "aaaaaaaa-0000-4000-8000-000000000003"))
(instances (project "t" (path "/aaaaaaaa-0000-4000-8000-0000000000ff" (reference "R1") (unit 1)))))
(symbol (lib_id "Lib:+3V3") (at 101.6 25.4 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)
(uuid "aaaaaaaa-0000-4000-8000-000000000004") (property "Reference" "#PWR01" (at 0 0 0) (effects (font (size 1.27 1.27)))) (property "Value" "+3V3" (at 0 0 0) (effects (font (size 1.27 1.27))))
(pin "1" (uuid "aaaaaaaa-0000-4000-8000-000000000005"))
(instances (project "t" (path "/aaaaaaaa-0000-4000-8000-0000000000ff" (reference "#PWR01") (unit 1)))))
(symbol (lib_id "Lib:PWR_FLAG") (at 101.6 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)
(uuid "aaaaaaaa-0000-4000-8000-000000000006") (property "Reference" "#FLG01" (at 0 0 0) (effects (font (size 1.27 1.27)))) (property "Value" "PWR_FLAG" (at 0 0 0) (effects (font (size 1.27 1.27))))
(pin "1" (uuid "aaaaaaaa-0000-4000-8000-000000000007"))
(instances (project "t" (path "/aaaaaaaa-0000-4000-8000-0000000000ff" (reference "#FLG01") (unit 1)))))
(wire (pts (xy 101.6 25.4) (xy 101.6 97.79)) (stroke (width 0) (type default)) (uuid "aaaaaaaa-0000-4000-8000-000000000008"))
(junction (at 101.6 50.8) (diameter 0) (color 0 0 0 0) (uuid "aaaaaaaa-0000-4000-8000-000000000009"))
(wire (pts (xy 50.8 97.79) (xy 101.6 97.79)) (stroke (width 0) (type default)) (uuid "aaaaaaaa-0000-4000-8000-00000000000a"))
(embedded_fonts no))
"##;

#[test]
fn a_rename_that_leaves_a_power_flag_says_so_in_the_script_reply() {
    let file = crate::testing::scratch("rename-left").join("t.kicad_sch");
    std::fs::write(&file, POWER_SCH).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let outcome = go(&mut engine, "kelvin.apply('net.rename', {from: '+3V3', to: '+5V'}); return 1;");
    let report = crate::reply(&outcome);
    let renamed = &report["reports"][0];
    assert_eq!(renamed["command"], "net.rename", "{report}");
    assert_eq!(renamed["changed"].as_u64(), Some(1), "{report}");
    assert_eq!(report["left_undone"].as_u64(), Some(1), "{report}");
    assert_eq!(renamed["left"][0]["why"], "its name is the library's", "{report}");
}

#[test]
fn a_script_reads_by_id_or_name_only_from_a_document_it_may_read() {
    let dir = crate::testing::scratch("reads-by-id");
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("t.kicad_sch"), "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"aaaaaaaa-0000-4000-8000-000000000001\") (paper \"A4\"))\n").unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), BOARD.replace("\"R1\"", "\"C1\"")).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    let mut with = |permission: crate::Permission, source: &str| {
        let mut script = Script::agent(source, crate::Caller::User);
        script.permissions = crate::Permissions::of(&[permission]);
        run(&mut engine, script, Mode::Apply)
    };
    use crate::Permission::{BoardRead, SchematicRead};

    assert!(error(with(BoardRead, "return kelvin.connections()")).contains("schematic.read"));
    assert!(error(with(SchematicRead, "return kelvin.connections({source:'board'})")).contains("board.read"));
    let zone_free = "return kelvin.query('items', {ids: ['22222222-2222-2222-2222-222222222222']}).document";
    assert_eq!(value(with(BoardRead, zone_free)), json!("t.kicad_pcb"));
    assert!(error(with(SchematicRead, zone_free)).contains("board.read"));
    assert!(error(with(BoardRead, "return kelvin.query('items', {kind: 'text'})")).contains("schematic.read"));
    assert_eq!(value(with(BoardRead, "return kelvin.properties('C1').Reference")), json!("C1"));
    assert!(error(with(SchematicRead, "return kelvin.properties('C1')")).contains("board.read"));
}

#[test]
fn the_deprecated_datasheet_alias_still_runs_and_help_names_the_new_call() {
    let mut engine = engine("part-spec-help");
    let reply = crate::tests::value(crate::tests::go(
        &mut engine,
        "return {help: kelvin.help('kelvin.parts.create'), same: kelvin.parts.datasheet === kelvin.parts.specFromDatasheet, listed: Object.keys(kelvin.parts).includes('datasheet'), old: kelvin.help('kelvin.parts.datasheet')}",
        crate::Mode::Apply,
    ));
    let spec = reply["help"]["spec"].as_str().unwrap_or_default();
    for field in ["name, mpn", "reference", "package", "pins", "Example:"] {
        assert!(spec.contains(field), "{field} is missing: {reply}");
    }
    assert_eq!(reply["same"], serde_json::json!(true), "{reply}");
    assert_eq!(reply["listed"], serde_json::json!(false), "{reply}");
    assert_eq!(reply["old"]["name"], serde_json::json!("kelvin.parts.specFromDatasheet"), "{reply}");
    let web = error(go(&mut engine, "return kelvin.parts.specFromDatasheet({file: 'https://example.com/a.pdf'})"));
    assert!(web.contains("web address") && web.contains("save the PDF into the project"), "{web}");
}

#[test]
fn a_length_no_board_holds_is_refused_and_the_last_one_that_fits_passes() {
    let mut engine = engine("unit-range");
    assert_eq!(value(go(&mut engine, "return [mm(2000), mm(2147.483647), mm(-2147.483647), kelvin.mil(84546)]")), json!([2_000_000_000, 2_147_483_647, -2_147_483_647, 2_147_468_400]));
    for (code, hint) in [
        ("return mm(3000)", "mm takes millimetres; 3000 mm is beyond a board"),
        ("return kelvin.mm(-2147.483648)", "mm takes millimetres; -2147.483648 mm is beyond a board"),
        ("return mil(84547)", "mil takes thousandths of an inch; 84547 mil is beyond a board"),
    ] {
        let refused = error(go(&mut engine, code));
        assert!(refused.contains(hint), "{code}: {refused}");
    }
}

#[test]
fn millimetres_given_as_nanometres_are_refused_and_not_divided_again() {
    let mut engine = engine("unit-nanometres");
    assert_eq!(value(go(&mut engine, "return [toMm(1270000), kelvin.toMil(1270000), toMm(-25400)]")), json!([1.27, 50, -0.0254]));
    for (code, hint) in [
        ("return toMm(1.27)", "toMm takes nanometres; this looks like millimetres already"),
        ("return kelvin.toMil(0.5)", "toMil takes nanometres; this looks like mil or millimetres already"),
        ("return toMm('1270000')", "hint: toMm takes nanometres"),
    ] {
        let refused = error(go(&mut engine, code));
        assert!(refused.contains(hint), "{code}: {refused}");
    }
}

#[test]
fn warnings_and_errors_are_listed_apart_from_the_log_that_keeps_them() {
    let mut engine = engine("warnings");
    let outcome = go(&mut engine, "console.log('warning: only text'); console.warn('x', {n: 1}); console.error('y'); console.warn('z'.repeat(2001)); return 1");
    let reply = crate::reply(&outcome);
    let long = format!("{}… (2001 characters)", "z".repeat(2000));
    assert_eq!(reply["warnings"], json!(["x {\"n\":1}", "error: y", long]), "{reply}");
    assert_eq!(reply["logs"].as_array().unwrap()[..3], [json!("warning: only text"), json!("warning: x {\"n\":1}"), json!("error: y")], "{reply}");
    assert!(reply.get("warnings_dropped").is_none(), "{reply}");
    let failed = crate::reply(&go(&mut engine, "console.warn('before the throw'); throw new Error('stop')"));
    assert_eq!(failed["warnings"], json!(["before the throw"]), "{failed}");
}

#[test]
fn a_connection_list_groups_shared_nets_once_and_keeps_the_requested_ends_first_when_capped() {
    let file = crate::testing::scratch("connection-list").join("t.kicad_pcb");
    let extra = r#"(footprint "J" (layer "F.Cu") (at 100 120)
        (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "VCC"))
        (pad "2" smd rect (at 0 2) (size 1 1) (layers "F.Cu") (net 2 "OUT"))
        (pad "3" smd rect (at 0 4) (size 1 1) (layers "F.Cu")))"#;
    let board = BOARD.replace("(net 0 \"\")", "(net 0 \"\") (net 2 \"OUT\")");
    std::fs::write(&file, format!("{}{extra})", board.trim_end().strip_suffix(')').unwrap())).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let all = value(go(&mut engine, r#"return kelvin.connections({source:"board", ref:["R1","R*","J1"]})"#));
    assert_eq!(all, json!([{"net":"VCC","ends":["R1.1","R1.2","J1.1"]},{"net":"OUT","ends":["J1.2"]}]));
    let capped = value(go(&mut engine, r#"return kelvin.connections({source:"board",ref:"j1",net:["V*","VCC"],max_ends:1})"#));
    assert_eq!(capped, json!([{"net":"VCC","ends":["J1.1"],"more":2}]));
    let one = value(go(&mut engine, r#"return kelvin.connections({source:"board", ref:"R1"})"#));
    assert_eq!(one, json!([all[0]]));
    for bad in [r#"ref:[]"#, r#"net:[""]"#, "max_ends:0", "max_ends:1.5", "ref:3", "limit:1"] {
        let cause = error(go(&mut engine, &format!("return kelvin.connections({{source:'board',{bad}}})")));
        assert!(cause.contains("kelvin.connections"), "{cause}");
    }
}
