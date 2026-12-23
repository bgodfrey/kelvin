use std::fs;
use std::path::PathBuf;

use kelvin_engine::jobs::RPT_SEVERITY_EXCLUSION;
use serde_json::json;

use super::super::super::keymap::Action;
use super::super::super::open;
use super::super::super::{State, View};
use super::super::edit::{CheckPick, exclude, pick_now};
use super::{Checker, Section, Severity};
use crate::test_ref::reference;

fn opened(name: &str) -> (State, PathBuf) {
    let dir = crate::test_ref::scratch(&format!("checks-panel-{name}"));
    crate::test_ref::copy_dir(&reference("kicad/demos/pic_programmer"), &dir);
    let mut s = State::blank();
    s.install(open::open(&dir.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    (s, dir)
}

fn finish(s: &mut State) {
    let result = s.checks.running.as_ref().expect("a check runs").result.recv().expect("the check thread answers");
    s.finish_check(result);
}

fn counts(s: &State) -> [usize; 3] {
    let badges = s.checks.badges().unwrap();
    [badges[0].0, badges[1].0, badges[2].0]
}

fn first(s: &State) -> u32 {
    s.doc.violations.first().expect("the run lists a violation").id
}

#[test]
fn an_exclusion_with_a_comment_moves_the_badges_survives_undo_and_redo_and_is_in_the_project_file() {
    let (mut s, dir) = opened("exclude");
    super::super::remove_power_flags(&mut s);
    s.run(Action::RunErc);
    finish(&mut s);
    let before = counts(&s);
    let id = first(&s);
    let key = s.checks.subject(id).unwrap().key;
    let was_warning = s.doc.violations[0].severity == Severity::Warning;

    exclude(&mut s, id, "checked by hand");
    let after = counts(&s);
    assert_eq!(after[2], before[2] + 1);
    assert_eq!(after[0] + after[1] + 1, before[0] + before[1]);
    assert!(s.checks.severities() & RPT_SEVERITY_EXCLUSION == 0, "the default filter hides the exclusion");
    assert!(!s.doc.violations.iter().any(|v| v.id == id) || s.doc.violations.iter().find(|v| v.id == id).unwrap().severity != Severity::Exclusion);

    s.toggle_severity(RPT_SEVERITY_EXCLUSION);
    let marker = s.checks.erc.as_ref().unwrap().markers.markers.iter().find(|m| m.node.key == key).unwrap();
    assert!(marker.node.is_excluded());
    assert_eq!(marker.node.comment.as_deref(), Some("checked by hand"));
    assert!(marker.node.text.starts_with(if was_warning { "Excluded warning: " } else { "Excluded error: " }), "{}", marker.node.text);
    assert_eq!(s.checks.erc_screen().len(), s.checks.erc_drawn.iter().flatten().count());
    let drawn = s.sheets.as_ref().unwrap().markers.iter().filter(|m| m.marker.layer == kelvin_engine::settings::layer_ids::LAYER_ERC_EXCLUSION).count();
    assert_eq!(drawn, after[2], "the sheet draws each exclusion with the exclusion colour");

    let project = fs::read_to_string(dir.join("pic_programmer.kicad_pro")).unwrap();
    assert!(!project.contains("checked by hand"), "the project file changes on save");
    s.run(Action::Save);
    let project = fs::read_to_string(dir.join("pic_programmer.kicad_pro")).unwrap();
    assert!(project.contains("checked by hand") && project.contains("erc_exclusions"));

    s.run(Action::Undo);
    assert_eq!(counts(&s), before);
    let marker = s.checks.erc.as_ref().unwrap().markers.markers.iter().find(|m| m.node.key == key).unwrap();
    assert!(!marker.node.is_excluded() && marker.node.comment.is_none());
    s.run(Action::Redo);
    assert_eq!(counts(&s), after);

    let at_index = s.checks.erc.as_ref().unwrap().markers.markers.iter().position(|m| m.node.key == key).unwrap();
    let at = s.checks.id_at(Checker::Electrical, at_index).unwrap();
    pick_now(&mut s, CheckPick::RemoveExclusion(at));
    assert_eq!(counts(&s), before);
    let _ = fs::remove_dir_all(dir);
}

fn kux_drawn(s: &State) -> Vec<u64> {
    s.canvases[crate::shell::SHEET].scene.digest_drawn()
}

fn kux_built_new(s: &mut State) -> Vec<u64> {
    s.sheets.as_mut().unwrap().forget_visits();
    s.rebuild_sheet();
    kux_drawn(s)
}

#[test]
fn kux_after_every_marker_path_the_shown_sheet_equals_a_sheet_built_new() {
    let (mut s, dir) = opened("kux-fresh");
    super::super::remove_power_flags(&mut s);
    super::super::break_traces(&mut s);
    s.set_view(View::Schematic);
    kux_built_new(&mut s);
    let mut differing = Vec::new();
    let mut check = |s: &mut State, what: &str| {
        let kept = kux_drawn(s);
        if kept != kux_built_new(s) {
            differing.push(what.to_owned());
        }
    };
    s.run(Action::RunDrc);
    finish(&mut s);
    check(&mut s, "first DRC, no ERC yet");
    s.run(Action::RunErc);
    finish(&mut s);
    check(&mut s, "ERC");
    s.run(Action::RunErc);
    finish(&mut s);
    check(&mut s, "ERC again");
    let current = s.sheets.as_ref().unwrap().current;
    let symbol = s.doc.components.iter().flat_map(|c| &c.symbols).find(|r| r.sheet == current).unwrap().id;
    s.set_selection([symbol].into_iter().collect());
    s.run(Action::RunDrc);
    finish(&mut s);
    s.set_view(View::Schematic);
    s.catch_up_sheet_emphasis();
    check(&mut s, "DRC with a symbol selected");
    s.delete_board_markers();
    check(&mut s, "board markers deleted");
    s.show_checker(Checker::Electrical);
    let id = first(&s);
    exclude(&mut s, id, "kux");
    check(&mut s, "ERC exclusion");
    s.go_to_sheet(1);
    s.go_to_sheet(0);
    s.run(Action::RunDrc);
    finish(&mut s);
    s.go_to_sheet(1);
    check(&mut s, "visited sheet after a DRC");
    s.go_to_sheet(0);
    s.run(Action::RunErc);
    finish(&mut s);
    s.go_to_sheet(1);
    check(&mut s, "visited sheet after an ERC");
    s.set_view(View::Board);
    s.run(Action::RunErc);
    finish(&mut s);
    s.set_view(View::Schematic);
    s.catch_up_sheet_emphasis();
    check(&mut s, "ERC from the board, then the sheet");
    s.set_view(View::Board);
    s.run(Action::RunDrc);
    finish(&mut s);
    s.set_view(View::Schematic);
    s.catch_up_sheet_emphasis();
    check(&mut s, "DRC from the board, then the sheet");
    assert!(differing.is_empty(), "{differing:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_saved_report_is_the_report_of_the_checker_in_the_format_of_the_file() {
    let (mut s, dir) = opened("report");
    super::super::remove_power_flags(&mut s);
    s.run(Action::RunErc);
    finish(&mut s);
    assert!(!s.doc.violations.is_empty(), "the report has findings to list");
    s.show_checker(Checker::Electrical);
    let text = dir.join("ERC.rpt");
    let json = dir.join("ERC.json");
    s.save_report(Checker::Electrical, text.clone());
    s.save_report(Checker::Electrical, json.clone());
    s.wait_for_check();
    let engine = s.engine.as_ref().unwrap();
    let query = |format: &str| engine.query("erc.report", &json!({ "format": format, "severities": ["error", "warning"] })).unwrap()["text"].as_str().unwrap().to_owned();
    let mask = |text: &str| text.lines().filter(|l| !l.contains("\"date\"") && !l.contains("Created on") && !l.contains("report (20")).collect::<Vec<_>>().join("\n");
    assert_eq!(mask(&fs::read_to_string(&text).unwrap()), mask(&query("report")));
    assert_eq!(mask(&fs::read_to_string(&json).unwrap()), mask(&query("json")));
    s.save_report(Checker::Electrical, dir.join("ERC"));
    s.wait_for_check();
    assert!(dir.join("ERC.rpt").exists());
    assert_eq!(s.checks.page(), Section::Violations);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_reopen_clears_the_check_results() {
    let (mut s, dir) = opened("reopen");
    super::super::remove_power_flags(&mut s);
    s.checks.test_footprints = true;
    s.run(Action::RunErc);
    finish(&mut s);
    assert!(s.checks.erc.is_some() && !s.doc.violations.is_empty());
    s.reopen();
    assert!(s.doc.violations.is_empty(), "the reopened document carries no old markers");
    assert!(s.checks.erc.is_none() && s.checks.drc.is_none());
    assert!(s.checks.problem.is_none());
    assert_eq!(s.ui.selected_violation, None);
    assert!(s.checks.test_footprints, "the user's options survive the reopen");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_late_result_is_discarded_when_the_same_folder_was_opened_again_with_a_new_engine() {
    let (mut s, dir) = opened("late-result");
    super::super::remove_power_flags(&mut s);
    s.run(Action::RunErc);
    let late = s.checks.running.take().expect("a check runs");
    let nonce = s.engine_nonce;
    s.install(open::open(&dir.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    assert_ne!(s.engine_nonce, nonce, "the reopened folder has a new engine");
    assert!(s.checks.running.is_none());
    let result = late.result.recv().expect("the check thread answers");
    s.checks.running = Some(late);
    s.finish_check(result);
    assert!(s.checks.erc.is_none() && s.doc.violations.is_empty(), "the old engine's findings do not show on the new document");
    assert!(s.checks.running.is_none());
    assert!(s.ui.toasts.iter().any(|toast| toast.title == "ERC result discarded"), "{:?}", s.ui.toasts);

    super::super::remove_power_flags(&mut s);
    s.run(Action::RunErc);
    finish(&mut s);
    assert!(!s.doc.violations.is_empty(), "a run on the new engine lists its findings");
    let _ = fs::remove_dir_all(dir);
}
