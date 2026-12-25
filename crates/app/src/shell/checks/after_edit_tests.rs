use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::drc::marker_list::{DrcMarkers, DrcPage};
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::json;

use super::super::super::keymap::Action;
use super::super::super::{BOARD, State, tools};
use super::super::run::Checker;
use crate::test_ref::reference;

fn unconnected(s: &State) -> usize {
    s.checks.drc.as_ref().map_or(0, |finished| finished.markers.markers.iter().filter(|marker| marker.page == DrcPage::Unconnected).count())
}

fn delete(track: Kiid) -> Call {
    Call { command: "item.delete".into(), args: json!({ "ids": [track.to_string()] }) }
}

const LINKED_BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6) (legacy_teardrops no)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "") (net 1 "N1")
  (footprint "R" (layer "F.Cu") (uuid "cccccccc-0000-4000-8000-000000000001") (at 10 10)
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (net 1 "N1") (uuid "cccccccc-0000-4000-8000-000000000002")))
  (footprint "R" (layer "F.Cu") (uuid "cccccccc-0000-4000-8000-000000000003") (at 20 10)
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (net 1 "N1") (uuid "cccccccc-0000-4000-8000-000000000004")))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "dddddddd-0000-4000-8000-000000000001"))
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "dddddddd-0000-4000-8000-000000000002"))
)
"#;

#[test]
fn a_finished_edit_updates_the_design_checks_and_a_drag_or_draft_stops_and_holds_them() {
    let mut s = crate::shell::test_support::opened(reference("kicad/demos/pic_programmer/pic_programmer.kicad_pro"));
    s.canvases[BOARD].set_viewport([1440.0, 900.0]);
    s.run(Action::RunDrc);
    s.wait_for_check();
    assert!(s.checks.drc.is_some(), "the explicit run gives a result");
    let before = unconnected(&s);
    let engine = s.engine.as_mut().unwrap();
    let tracks: Vec<Kiid> = engine.design().board.as_ref().unwrap().1.tracks.iter().filter(|track| matches!(track, BoardTrack::Track(_))).map(BoardTrack::uuid).take(2).collect();
    engine.apply_batch(&[delete(tracks[0])]).unwrap();
    s.poll_after_edit();
    tools::bench_drag_scene(&mut s);
    s.poll_after_edit();
    assert!(!s.wait_for_check_after_edit(), "the drag stops the check that was running");
    assert!(s.checks_out_of_date());
    s.poll_after_edit();
    assert!(!s.wait_for_check_after_edit(), "no check starts during the drag");
    s.tools.active = None;
    let engine = s.engine.as_mut().unwrap();
    let mut draft = engine.begin_draft().unwrap();
    engine.extend_draft(&mut draft, &[delete(tracks[1])]).unwrap();
    s.poll_after_edit();
    assert!(!s.wait_for_check_after_edit(), "no check starts while a draft is open");
    s.engine.as_mut().unwrap().abort_draft(draft);
    s.poll_after_edit();
    assert!(s.wait_for_check_after_edit(), "the end of the edit in progress starts the check");
    assert!(!s.checks_out_of_date(), "the checks are of the edited board");
    assert!(unconnected(&s) > before, "the deleted track leaves items unconnected: {} then {}", before, unconnected(&s));
}

#[test]
fn a_result_updated_after_an_edit_never_reaches_a_saved_report_or_passes_the_check_before_a_fab_output() {
    let project = crate::test_ref::scratch("after-edit-linked");
    std::fs::write(project.join("l.kicad_pcb"), LINKED_BOARD).unwrap();
    std::fs::write(project.join("l.kicad_pro"), "{}").unwrap();
    let mut s = crate::shell::test_support::opened(project.join("l.kicad_pro"));
    s.run(Action::RunDrc);
    s.wait_for_check();
    let engine = s.engine.as_mut().unwrap();
    let track = engine.design().board.as_ref().unwrap().1.tracks.iter().find(|track| matches!(track, BoardTrack::Track(_))).map(BoardTrack::uuid).unwrap();
    engine.apply_batch(&[delete(track)]).unwrap();
    s.poll_after_edit();
    assert!(s.wait_for_check_after_edit(), "the edit is checked after it");
    assert!(s.checks.updated_after_edit());
    s.checks.drc.as_mut().unwrap().markers = DrcMarkers::empty();
    let revision = s.engine.as_ref().unwrap().revision();
    let notice = super::super::super::job_run::drc_notice(&s.checks, revision).expect("an updated result asks for a full check before a fab output");
    assert!(notice.run_drc);
    let dir = std::env::temp_dir().join(format!("kelvin-after-edit-report-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mask = |text: &str| text.lines().filter(|l| !l.contains("\"date\"") && !l.contains("Created on") && !l.contains("report (20")).collect::<Vec<_>>().join("\n");
    let save = |s: &mut State, name: &str| {
        let path = dir.join(name);
        s.save_report(Checker::Design, path.clone());
        s.wait_for_check();
        std::fs::read_to_string(path).expect("the report is written")
    };
    let after_edit = save(&mut s, "after-edit.rpt");
    s.run(Action::RunDrc);
    s.wait_for_check();
    assert!(!s.checks.updated_after_edit());
    let full = save(&mut s, "full.rpt");
    assert!(!full.contains("** Found 0 unconnected pads **"), "{full}");
    assert_eq!(mask(&after_edit), mask(&full), "the saved report is a full check, not the shown result");
    let _ = std::fs::remove_dir_all(dir);
}
