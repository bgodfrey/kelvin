use serde_json::Value;

use super::saved::identities;
use super::*;
use crate::ax::check::ENGINE_RUNS;

fn small(name: &str, items: &str) -> PathBuf {
    let path = scratch(name).join("b.kicad_pcb");
    let text = format!("(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n{items}\n)\n");
    std::fs::write(&path, text).unwrap();
    path
}

fn track(y: &str, net: u8, last: u8) -> String {
    format!("(segment (start 100 {y}) (end 110 {y}) (width 0.25) (layer \"F.Cu\") (net {net}) (uuid \"ffffffff-0000-4000-8000-0000000000{last:02}\"))")
}

fn between_two(name: &str) -> PathBuf {
    small(name, &[track("100", 1, 21), track("100.3", 2, 22), track("99.7", 2, 23)].join("\n"))
}

fn found(report: &Report, rule: &str) -> usize {
    report.rules.iter().filter(|group| group.rule == rule).map(|group| group.count).sum()
}

fn details(report: &Report) -> Vec<&str> {
    report.rules.iter().flat_map(|group| group.violations.iter().map(|spot| spot.detail.as_str())).collect()
}

#[test]
fn a_track_between_two_others_counts_two_errors_only_where_the_report_says_all_tracks() {
    let engine = Engine::open(&between_two("two-errors")).unwrap();
    let first = checked(&engine, CheckArgs::default());
    let every = checked(&engine, identities(false, false));
    assert_eq!((found(&first, "clearance"), first.coverage.unwrap().tracks), (1, Some("first_per_track")));
    assert_eq!((found(&every, "clearance"), every.coverage.unwrap().tracks), (2, Some("all")));
}

fn parity_project() -> PathBuf {
    let dir = scratch("parity");
    let root = "eeeeeeee-0000-4000-8000-0000000000ff";
    let sheet = format!("(kicad_sch (version 20250114) (generator \"eeschema\") (generator_version \"9.0\") (uuid \"{root}\") (paper \"A4\")\n  (lib_symbols (symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0)) (property \"Value\" \"R\" (at 0 0 0))))\n  (symbol (lib_id \"Device:R\") (at 50 50 0) (unit 1) (in_bom yes) (on_board yes) (uuid \"eeeeeeee-0000-4000-8000-000000000001\") (property \"Reference\" \"R1\" (at 50 48 0)) (property \"Value\" \"7805\" (at 50 52 0)) (instances (project \"p\" (path \"/{root}\" (reference \"R1\") (unit 1)))))\n  (sheet_instances (path \"/\" (page \"1\")))\n)\n");
    let board = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (footprint \"R\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-000000000001\") (at 100 100)\n    (property \"Reference\" \"R1\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"aaaaaaaa-0000-4000-8000-000000000002\") (effects (font (size 1 1) (thickness 0.15))))\n    (property \"Value\" \"7806\" (at 0 2 0) (layer \"F.SilkS\") (uuid \"aaaaaaaa-0000-4000-8000-000000000003\") (effects (font (size 1 1) (thickness 0.15))))\n    (path \"/eeeeeeee-0000-4000-8000-000000000001\")\n  )\n)\n";
    std::fs::write(dir.join("p.kicad_pro"), "{}").unwrap();
    std::fs::write(dir.join("p.kicad_sch"), sheet).unwrap();
    std::fs::write(dir.join("p.kicad_pcb"), board).unwrap();
    dir.join("p.kicad_pro")
}

#[test]
fn a_board_value_that_left_the_schematic_behind_is_reported_only_where_parity_is_said_to_be_compared() {
    let project = parity_project();
    let engine = Engine::open(&project).unwrap();
    let stale = |report: &Report| details(report).iter().any(|detail| detail.contains("doesn't match symbol value (7806)"));
    let plain = checked(&engine, CheckArgs::default());
    assert_eq!((plain.coverage.unwrap().parity, stale(&plain)), (Some(Parity::Skipped), false));
    assert_eq!(engine.ax().listed_check(false).unwrap()["coverage"]["parity"], Value::from("compared"));
    for saved in [false, true] {
        let compared = checked(&engine, identities(false, saved));
        let coverage = compared.coverage.unwrap();
        assert_eq!((coverage.parity, coverage.input, stale(&compared)), (Some(Parity::Compared), if saved { "saved" } else { "live" }, true));
    }
}

#[test]
fn a_fill_that_a_via_has_made_stale_is_checked_as_filled_and_says_so() {
    let square = "(pts (xy 100 95) (xy 110 95) (xy 110 105) (xy 100 105))";
    let zone = format!("(zone (net 2) (net_name \"B\") (layer \"F.Cu\") (uuid \"ffffffff-0000-4000-8000-000000000031\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (filled_areas_thickness no) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {square}) (filled_polygon (layer \"F.Cu\") {square}))");
    let via = "(via (at 105 100) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-000000000032\"))";
    let anchor = r#"(footprint "P" (layer "B.Cu") (at 105 100) (pad "1" smd circle (at 0 0) (size 0.8 0.8) (layers "B.Cu") (net 1 "A")))"#;
    let engine = Engine::open(&small("stale-fill", &format!("{zone}\n{via}\n{anchor}"))).unwrap();
    let report = checked(&engine, CheckArgs::default());
    assert!(found(&report, "clearance") + found(&report, "shorting_items") > 0, "{:?}", details(&report));
    assert_eq!(report.coverage.unwrap().zones, Some("as_filled"));
}

#[test]
fn the_saved_check_sees_a_footprint_library_that_changed_beside_unchanged_design_files() {
    let footprint = "(footprint \"kelvinstale:R\" (layer \"F.Cu\") (uuid \"ffffffff-0000-4000-8000-000000000041\") (at 105 100) (property \"Reference\" \"R1\" (at 0 0 0) (layer \"F.SilkS\") (uuid \"ffffffff-0000-4000-8000-000000000042\")))";
    let board = small("stale-library", footprint);
    let folder = board.parent().unwrap();
    std::fs::write(folder.join("fp-lib-table"), "(fp_lib_table\n\t(version 7)\n\t(lib (name \"kelvinstale\") (type \"KiCad\") (uri \"${KIPRJMOD}/stale.pretty\") (options \"\") (descr \"\"))\n)\n").unwrap();
    std::fs::create_dir(folder.join("stale.pretty")).unwrap();
    let engine = Engine::open(&board).unwrap();
    let library = |report: &Report| report.rules.iter().filter(|group| group.rule == "lib_footprint_issues").flat_map(|group| group.violations.iter().map(|spot| spot.detail.clone())).collect::<Vec<_>>();
    let before = library(&checked(&engine, identities(false, true)));
    assert!(before.len() == 1 && before[0].contains("Footprint 'R' not found in library 'kelvinstale'"), "{before:?}");
    std::fs::remove_dir(folder.join("stale.pretty")).unwrap();
    let after = library(&checked(&engine, identities(false, true)));
    assert_ne!(after, before, "the saved check answered from before the library went");
}

fn runs(action: impl FnOnce()) -> usize {
    let before = ENGINE_RUNS.get();
    action();
    ENGINE_RUNS.get() - before
}

#[test]
fn every_asked_live_check_runs_the_engine_and_a_violation_number_runs_none() {
    let engine = Engine::open(&between_two("runs")).unwrap();
    let listed = runs(|| {
        engine.ax().listed_check(false).unwrap();
        engine.ax().listed_check(false).unwrap();
    });
    let numbered = runs(|| {
        engine.ax().violation(1, Checked::Drc).unwrap();
    });
    assert_eq!((listed, numbered), (2, 0));
}

fn stale_fill(name: &str) -> PathBuf {
    let square = "(pts (xy 100 95) (xy 110 95) (xy 110 105) (xy 100 105))";
    let zone = format!("(zone (net 2) (net_name \"B\") (layer \"F.Cu\") (uuid \"ffffffff-0000-4000-8000-000000000031\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (filled_areas_thickness no) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {square}) (filled_polygon (layer \"F.Cu\") {square}))");
    let via = "(via (at 105 100) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-000000000032\"))";
    let anchor = r#"(footprint "P" (layer "B.Cu") (at 105 100) (pad "1" smd circle (at 0 0) (size 0.8 0.8) (layers "B.Cu") (net 1 "A")))"#;
    let feed = r#"(footprint "Q" (layer "F.Cu") (at 102 98) (pad "1" smd circle (at 0 0) (size 0.8 0.8) (layers "F.Cu") (net 2 "B")))"#;
    small(name, &format!("{zone}\n{via}\n{anchor}\n{feed}"))
}

fn clashes(listed: &Value) -> usize {
    let keys = listed["pages"][0]["markers"].as_array().unwrap().iter().map(|marker| marker["key"].as_str().unwrap());
    keys.filter(|key| key.starts_with("clearance|") || key.starts_with("shorting_items|")).count()
}

fn files_in(dir: &std::path::Path) -> Vec<std::ffi::OsString> {
    let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    names.sort();
    names
}

#[test]
fn refill_true_checks_fresh_fills_and_reports_the_fill_while_the_open_board_and_the_files_stay_as_they_were() {
    let path = stale_fill("refill-fresh");
    let dir = path.parent().unwrap().to_path_buf();
    let engine = Engine::open(&path).unwrap();
    let (revision, board, names, text) = (engine.revision(), engine.design().board.as_ref().unwrap().1.clone(), files_in(&dir), std::fs::read(&path).unwrap());
    let stale = engine.query("drc.markers", &serde_json::json!({})).unwrap();
    assert!(clashes(&stale) > 0, "the stale fill still covers the via: {stale}");
    assert!(stale.get("zone_fill").is_none());
    let fresh = engine.query("drc.markers", &serde_json::json!({ "refill": true })).unwrap();
    assert_eq!(clashes(&fresh), 0, "a refill knocks the fill out around the via: {fresh}");
    let said = serde_json::json!({ "refilled": true, "complete": true, "zones": 1, "filled": 1, "empty": [], "refused": [], "refill_converged": true, "footprint_zones_as_filled": 0 });
    assert_eq!(fresh["zone_fill"], said);
    assert_eq!(engine.revision(), revision);
    assert!(std::sync::Arc::ptr_eq(&engine.design().board.as_ref().unwrap().1, &board), "the refill filled a copy");
    assert_eq!(files_in(&dir), names);
    assert_eq!(std::fs::read(&path).unwrap(), text);
}

#[test]
fn a_cancelled_refill_is_an_error_and_never_a_check_of_the_stale_fills() {
    let mut engine = Engine::open(&stale_fill("refill-cancelled")).unwrap();
    let stopped = std::sync::Arc::new(crate::progress_reporter::ProgressReporter::new(crate::pcb::zone_fill::REFILL_PHASES));
    stopped.cancel();
    engine.set_interrupt(Some(stopped));
    let error = engine.query("drc.markers", &serde_json::json!({ "refill": true })).unwrap_err().to_string();
    assert!(error.contains("zone refill was stopped"), "{error}");
}

#[test]
fn a_refill_does_not_hide_that_the_parity_of_the_board_could_not_be_tested() {
    let engine = Engine::open(&stale_fill("refill-parity")).unwrap();
    let error = engine.query("drc.markers", &serde_json::json!({ "refill": true, "parity": true })).unwrap_err().to_string();
    assert!(error.contains("parity"), "{error}");
}
