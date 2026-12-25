use serde_json::json;

use super::super::super::keymap::Action;
use super::super::super::State;
use super::Checker;
use crate::test_ref::reference;

fn opened() -> State {
    crate::shell::test_support::opened(reference("kicad/demos/pic_programmer/pic_programmer.kicad_pro"))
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
  (zone (net 1) (net_name "N1") (layer "F.Cu") (uuid "eeeeeeee-0000-4000-8000-000000000001") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (filled_areas_thickness no) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 5 5) (xy 25 5) (xy 25 15) (xy 5 15)))))
"#;

fn opened_zoned() -> State {
    let dir = crate::test_ref::scratch("checks-zoned");
    std::fs::write(dir.join("z.kicad_pcb"), LINKED_BOARD).unwrap();
    std::fs::write(dir.join("z.kicad_pro"), "{}").unwrap();
    crate::shell::test_support::opened(dir.join("z.kicad_pro"))
}

fn finish(s: &mut State) {
    let result = s.checks.running.as_ref().expect("a check runs").result.recv().expect("the check thread answers");
    s.finish_check(result);
}

fn history_len(s: &State) -> usize {
    s.engine.as_ref().unwrap().query("history", &json!({})).unwrap()["entries"].as_array().unwrap().len()
}

#[test]
fn cancelling_a_run_during_its_zone_refill_keeps_the_fills_of_the_board_and_adds_no_step() {
    let mut s = opened();
    s.checks.refill_zones = true;
    s.run(Action::RunDrc);
    s.run(Action::CancelCheck);
    finish(&mut s);
    assert_eq!(s.checks.finished().map(|(_, cancelled)| cancelled), Some(true));
    assert_eq!(history_len(&s), 0, "a cancelled refill is dropped, as KiCad reverts the commit");
    assert!(!s.engine.as_ref().unwrap().can_undo());
}



#[test]
fn the_zone_refill_of_a_run_happens_on_the_check_thread_and_a_changed_board_drops_it() {
    use kelvin_engine::core::Call;
    let mut s = opened_zoned();
    s.checks.refill_zones = true;
    s.run(Action::RunDrc);
    assert_eq!(history_len(&s), 0, "the call returns before the fill is made: the fill belongs to the check thread");
    finish(&mut s);
    assert_eq!(history_len(&s), 1, "the finished run puts the fills into the board as one step");

    s.run(Action::RunDrc);
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "zone.unfill".into(), args: json!({}) }]).unwrap();
    assert_eq!(history_len(&s), 2);
    finish(&mut s);
    assert_eq!(history_len(&s), 2, "an edit during the run makes the fills stale and they are not kept");
}

#[test]
fn a_panic_on_a_zone_fill_thread_of_the_check_ends_in_the_drc_not_run_toast() {
    let mut s = State::blank();
    let result = super::spawn("kelvin-drc", None, || {
        std::thread::scope(|scope| {
            std::thread::Builder::new().name("kelvin-zone-fill".into()).spawn_scoped(scope, || panic!("a zone fill fails")).expect("the test thread starts");
        });
        Err("the scope did not pass the panic on".into())
    });
    s.start_check(Checker::Design, std::sync::Arc::new(kelvin_engine::progress_reporter::ProgressReporter::new(1)), result, 0);
    while s.checks.running.is_some() {
        s.ui.now += 1.0;
        s.take_check(&mut rune::Tx::default());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let toast = s.ui.toasts.last().expect("the run ends in a toast");
    assert_eq!((toast.title.as_str(), toast.detail.as_str()), ("DRC not run", "The check stopped before it finished."));
}

#[test]
fn a_broken_rules_file_leaves_a_shown_problem_and_no_markers() {
    use std::fs;
    let dir = crate::test_ref::scratch("checks-broken-rules");
    crate::test_ref::copy_dir(&reference("kicad/demos/pic_programmer"), &dir);
    fs::write(dir.join("pic_programmer.kicad_dru"), "(version 1)(rule \"x\" (constraint clearance (min 0.2mm)) (condition \"A.NetClass == 'HV'\"").unwrap();
    let mut s = crate::shell::test_support::opened(dir.join("pic_programmer.kicad_pro"));
    s.run(Action::RunDrc);
    finish(&mut s);
    let problem = s.checks.problem.as_ref().expect("the panel names the refusal");
    assert!(problem.rules);
    assert!(problem.text.starts_with("DRC incomplete: could not compile custom design rules."), "{}", problem.text);
    assert!(s.checks.drc.is_none());
    assert!(s.doc.violations.is_empty());
    assert!(s.ui.toasts.iter().all(|toast| toast.title != "DRC not run"), "the refusal is shown in the panel, not toasted");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stale_after_an_edit_and_never_after_a_run_of_the_same_revision() {
    use kelvin_engine::core::Call;
    let mut s = opened_zoned();
    assert!(s.checks.never_ran());
    let track = s.board().unwrap().tracks[0].uuid();
    s.run(Action::RunDrc);
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "item.delete".into(), args: json!({ "ids": [track.to_string()] }) }]).unwrap();
    finish(&mut s);
    let revision = s.engine.as_ref().unwrap().revision();
    assert!(!s.checks.never_ran());
    assert!(s.checks.stale(revision), "an edit during the run leaves the result out of date");
    s.run(Action::RunDrc);
    finish(&mut s);
    let revision = s.engine.as_ref().unwrap().revision();
    assert!(!s.checks.stale(revision), "a run of the current revision is fresh");
}
