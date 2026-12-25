use serde_json::{Value, json};

use super::only_off_copper_differs;
use crate::core::checks::DrcInput;
use crate::core::{Author, Call, Engine, Refill};
use crate::geom::vector2d::V2;
use crate::pcb::layer::{F_CU, F_PASTE, Lset};
use crate::pcb::pad::PadAttrib;
use crate::pcb::units::mm_to_iu;
use crate::progress_reporter::ProgressReporter;

const POUR: &str = "eeeeeeee-0000-4000-8000-0000000000a1";
const UNDER: &str = "eeeeeeee-0000-4000-8000-0000000000a2";
const VIA: &str = "cccccccc-0000-4000-8000-000000000001";
const PART: &str = "22222222-2222-2222-2222-222222222222";

fn zone(id: &str, net: &str, priority: u32, [left, top, right, bottom]: [u32; 4]) -> String {
    format!("(zone (net \"{net}\") (layer \"F.Cu\") (uuid \"{id}\") (hatch edge 0.5) (priority {priority}) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy {left} {top}) (xy {right} {top}) (xy {right} {bottom}) (xy {left} {bottom}))))")
}

fn square() -> String {
    zone(POUR, "", 0, [100, 100, 120, 120])
}

fn via(x: f64) -> String {
    format!("(via (at {x} 110) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"A\") (uuid \"{VIA}\"))")
}

fn part(x: f64, net: &str, pad_extra: &str) -> String {
    format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"{PART}\") (at {x} 110) (property \"Reference\" \"P1\" (at 6 0 0) (layer \"F.SilkS\") (uuid \"33333333-3333-3333-3333-333333333333\")) (pad \"1\" smd rect (at 0 0) (size 2 2) (layers \"F.Cu\") (net \"{net}\") {pad_extra} (uuid \"55555555-5555-5555-5555-555555555555\")))")
}

fn engine(name: &str, items: &str, rules: Option<&str>) -> Engine {
    let file = crate::test_ref::scratch(&format!("zone-damage-{name}")).join("t.kicad_pcb");
    std::fs::write(&file, board_text(items)).unwrap();
    if let Some(rules) = rules {
        std::fs::write(file.with_extension("kicad_dru"), rules).unwrap();
    }
    filled(&file)
}

fn board_text(items: &str) -> String {
    format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {items})")
}

fn filled(file: &std::path::Path) -> Engine {
    let mut engine = Engine::open(file).unwrap();
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    engine
}

fn call(command: &str, args: Value) -> Call {
    Call { command: command.to_string(), args }
}

fn shift(id: &str, dx: f64) -> Call {
    call("item.move", json!({ "ids": [id], "dx": mm_to_iu(dx) }))
}

fn agent(engine: &mut Engine, edit: Call) -> Refill {
    let mut draft = engine.begin_draft().unwrap();
    engine.extend_draft(&mut draft, &[edit]).unwrap();
    let done = engine.refill_damaged(&mut draft, &ProgressReporter::watching(|| false)).unwrap();
    engine.commit_draft(draft, "Edit", Author::Human);
    done
}

fn pours(engine: &Engine, id: &str, x: f64) -> bool {
    let zone = engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == id).unwrap();
    zone.hit_test_filled_area(F_CU, V2 { x: mm_to_iu(x), y: mm_to_iu(110.0) }, 0)
}

#[test]
fn a_via_just_outside_the_outline_refills_the_pour_it_now_crowds() {
    let board = format!("{} {}", via(130.0), square());
    let mut by_hand = engine("via-hand", &board, None);
    by_hand.apply_batch(&[shift(VIA, -9.4)]).unwrap();
    assert!(pours(&by_hand, POUR, 119.8), "the pour is stale");
    assert!(by_hand.dirty_zones().is_empty(), "KiCad's box test misses the via");

    let mut scripted = engine("via-agent", &board, None);
    assert!(pours(&scripted, POUR, 119.8));
    assert_eq!(agent(&mut scripted, shift(VIA, -9.4)).filled.len(), 1);
    assert!(!pours(&scripted, POUR, 119.8));
    assert!(scripted.dirty_zones().is_empty());

    let mut control = engine("via-far", &board, None);
    let before = control.design().pcb().zones[0].clone();
    assert_eq!(agent(&mut control, shift(VIA, -5.0)), Refill::default());
    assert_eq!(control.design().pcb().zones[0], before);
    assert!(control.dirty_zones().is_empty());
}

#[test]
fn a_pad_just_outside_the_outline_refills_the_pour_it_now_crowds() {
    let mut engine = engine("pad", &format!("{} {}", part(130.0, "A", ""), square()), None);
    assert!(pours(&engine, POUR, 119.8));
    assert_eq!(agent(&mut engine, shift(PART, -8.8)).filled.len(), 1);
    assert!(!pours(&engine, POUR, 119.8));
}

#[test]
fn a_custom_rule_clearance_reaches_past_the_zone_clearance() {
    let board = format!("{} {}", via(130.0), square());
    let rules = "(version 1)\n(rule wide (constraint clearance (min 3mm)) (condition \"A.NetName == 'A'\"))\n";
    let mut ruled = engine("rule", &board, Some(rules));
    assert!(pours(&ruled, POUR, 119.5));
    assert_eq!(agent(&mut ruled, shift(VIA, -8.0)).filled.len(), 1);
    assert!(!pours(&ruled, POUR, 119.5));

    let mut plain = engine("no-rule", &board, None);
    assert_eq!(agent(&mut plain, shift(VIA, -8.0)), Refill::default());
}

#[test]
fn removing_a_pad_with_its_own_clearance_gives_the_pour_its_copper_back() {
    let mut engine = engine("removed", &format!("{} {}", part(122.0, "A", "(clearance 3)"), square()), None);
    assert!(!pours(&engine, POUR, 119.5));
    assert_eq!(agent(&mut engine, call("item.delete", json!({ "ids": [PART] }))).filled.len(), 1);
    assert!(pours(&engine, POUR, 119.5));
}

#[test]
fn a_pour_that_loses_an_island_refills_the_lower_pour_beneath_it() {
    let track = format!("(segment (start 130 99) (end 130 121) (width 0.25) (layer \"F.Cu\") (net \"A\") (uuid \"{VIA}\"))");
    let zones = format!("{} {}", zone(POUR, "B", 1, [100, 100, 120, 120]), zone(UNDER, "", 0, [101, 105, 103, 115]));
    let mut engine = engine("island", &format!("{} {track} {zones}", part(117.0, "B", "")), None);
    assert!(!pours(&engine, UNDER, 102.0));
    assert_eq!(agent(&mut engine, shift(VIA, -20.0)).filled.len(), 2);
    assert!(pours(&engine, UNDER, 102.0));
}

#[test]
fn a_change_of_silkscreen_or_solder_paste_is_not_a_copper_change() {
    let engine = engine("silk", &format!("{} {}", part(110.0, "A", ""), square()), None);
    let before = (*engine.design().pcb().footprints[0]).clone();

    let mut label = before.clone();
    label.fields[0].text.base.pos.x += mm_to_iu(1.0);
    assert!(only_off_copper_differs(&before, &label));

    label.fields[0].text.base.text = "P2".to_string();
    assert!(!only_off_copper_differs(&before, &label), "a rule can read a field");

    let mut stencil = before.clone();
    let mut opening = stencil.pads[0].clone();
    opening.attribute = PadAttrib::Smd;
    opening.padstack.layer_set = Lset::of(&[F_PASTE]);
    stencil.pads.push(opening);
    stencil.pads[0].padstack.solder_paste_margin_ratio = Some(-0.2);
    assert!(only_off_copper_differs(&before, &stencil));

    let mut copper = before.clone();
    copper.pads[0].pos.x += mm_to_iu(1.0);
    assert!(!only_off_copper_differs(&before, &copper));
}

fn crowded(name: &str) -> (Engine, std::path::PathBuf) {
    let file = crate::test_ref::scratch(&format!("zone-live-{name}")).join("t.kicad_pcb");
    std::fs::write(&file, board_text(&format!("{} {}", via(110.0), square()))).unwrap();
    let project = file.with_extension("kicad_pro");
    std::fs::write(&project, "{}").unwrap();
    let engine = filled(&file);
    assert!(pours(&engine, POUR, 112.0));
    (engine, project)
}

fn wider_clearance() -> Call {
    call("constraints.set", json!({ "min_clearance_mm": 3.0 }))
}

#[test]
fn an_agent_rule_change_refills_the_pour_before_anything_is_saved() {
    let edits = [
        ("constraint", wider_clearance()),
        ("net-class", call("net_classes.set", json!({ "classes": [{ "name": "Default", "clearance": 3_000_000 }] }))),
        ("custom-rule", call("drc_rules.set", json!({ "text": "(version 1)\n(rule wide (constraint clearance (min 3mm)))\n" }))),
    ];
    for (name, edit) in edits {
        let (mut engine, project) = crowded(name);
        let mut draft = engine.begin_draft().unwrap();
        engine.extend_draft(&mut draft, &[edit]).unwrap();
        assert!(draft.has_stale_pour(engine.design()), "{name}: a check inside the run must not call the pour fresh");
        assert_eq!(engine.refill_damaged(&mut draft, &ProgressReporter::watching(|| false)).unwrap().filled.len(), 1, "{name}");
        assert!(!draft.has_stale_pour(engine.design()), "{name}");
        engine.commit_draft(draft, "Edit", Author::Human);
        assert!(!pours(&engine, POUR, 112.0), "{name}");
        assert!(engine.dirty_zones().is_empty(), "{name}");
        assert_eq!(std::fs::read_to_string(project).unwrap(), "{}", "{name}");
    }
}

#[test]
fn every_explicit_fill_uses_the_unsaved_project_settings() {
    let fills = [
        ("fill", call("zone.fill", json!({}))),
        ("fill-selected", call("zone.fill_selected", json!({ "zones": [POUR] }))),
        ("fill-dirty", call("zone.fill_dirty", json!({}))),
    ];
    for (name, fill) in fills {
        let (mut engine, _) = crowded(name);
        engine.apply_batch(&[wider_clearance()]).unwrap();
        assert!(pours(&engine, POUR, 112.0), "a hand edit leaves the pour until it is filled");
        assert_eq!(engine.dirty_zones().len(), 1, "{name}");
        engine.apply_batch(&[fill]).unwrap();
        assert!(!pours(&engine, POUR, 112.0), "{name}");
    }
}

#[test]
fn drc_refill_and_background_fill_use_the_unsaved_project_settings() {
    let (mut engine, _) = crowded("jobs");
    engine.apply_batch(&[wider_clearance()]).unwrap();
    let progress = ProgressReporter::watching(|| false);
    let (checked, _) = DrcInput::new(&engine).unwrap().refill_zones(&progress).unwrap();
    let (background, _) = engine.zone_fill_input().unwrap().run(&progress).unwrap().unwrap();
    for board in [checked, background] {
        assert!(!board.zones[0].hit_test_filled_area(F_CU, V2 { x: mm_to_iu(112.0), y: mm_to_iu(110.0) }, 0));
    }
}

#[test]
fn undo_and_redo_never_call_a_pour_fresh_that_the_returned_board_left_stale() {
    let mut engine = engine("undo-stale", &format!("{} {}", via(110.0), square()), None);
    let stale = |engine: &Engine| engine.dirty_zones().len();
    engine.apply_batch(&[shift(VIA, 0.0)]).unwrap();
    assert_eq!(stale(&engine), 0, "a zero move changes no copper");

    engine.apply_batch(&[shift(VIA, 1.0)]).unwrap();
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    engine.undo().unwrap();
    assert_eq!(stale(&engine), 1, "the undone fill leaves the pour stale again");
    engine.undo().unwrap();
    assert_eq!(stale(&engine), 0, "the board is the one that was filled");
    engine.redo().unwrap();
    assert_eq!(stale(&engine), 1);

    engine.apply_without_undo(&[call("zone.fill", json!({}))]).unwrap();
    assert_eq!(stale(&engine), 0);
    engine.undo().unwrap();
    assert_eq!(stale(&engine), 1, "the fill outside the history was for the moved via");
}

#[test]
fn each_undo_step_of_a_checkpointed_run_returns_its_own_stale_pours() {
    let mut engine = engine("undo-run", &format!("{} {}", via(110.0), square()), None);
    let mut draft = engine.begin_draft().unwrap();
    engine.extend_draft(&mut draft, &[shift(VIA, 1.0)]).unwrap();
    engine.checkpoint_draft(&mut draft, "moved");
    engine.extend_draft(&mut draft, &[call("zone.fill", json!({}))]).unwrap();
    engine.commit_draft(draft, "Edit", Author::Human);
    engine.undo().unwrap();
    assert_eq!(engine.dirty_zones().len(), 1, "only the fill is undone");
    engine.undo().unwrap();
    assert!(engine.dirty_zones().is_empty());
}
