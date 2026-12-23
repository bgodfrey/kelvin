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
fn a_route_takes_pad_names_and_a_wrong_pad_lists_the_pads() {
    let mut engine = engine("route");
    let text = error(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.9', to: 'R1.2', net: 'VCC'})"));
    assert!(text.contains("R1 has no pad 9") && text.contains("the pads of R1 are 1, 2"), "{text}");
    let text = error(go(&mut engine, "kelvin.apply('board.route', {from: 'R1.1', to: 'R1.2', net: 'VCC', mode: 'sideways'})"));
    assert!(!text.contains("is not [x, y]") && !text.contains("not a length"), "{text}");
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
