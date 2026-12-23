use std::sync::Arc;
use std::time::Instant;

use kelvin_engine::core::Call;
use serde_json::json;

use super::engine_away::{Preview, Returned};
use super::keymap::Action;
use super::plot_board_tests::board_copy;
use super::State;

fn unfill(s: &mut State) {
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "zone.unfill".into(), args: json!({}) }]).unwrap();
}

fn zones(s: &State) -> Vec<kelvin_engine::pcb::zone::Zone> {
    s.engine.as_ref().unwrap().design().pcb().zones.iter().map(|zone| kelvin_engine::pcb::zone::Zone::clone(zone)).collect()
}

fn settle(s: &mut State) {
    s.finish_zone_fill_for_test();
    s.finish_edit();
    s.finish_board_rebuild();
}

fn said(s: &State, needle: &str) -> bool {
    s.ui.toasts.iter().any(|toast| toast.title.contains(needle) || toast.detail.contains(needle))
}

#[test]
#[ignore = "release: background zone fill beside frame equals blocking zone.fill fills zone for zone on real board"]
fn the_zones_are_filled_beside_the_frame_with_the_fills_of_the_blocking_command_and_the_editor_stays_usable() {
    let (blocking_dir, mut blocking) = board_copy("pf-ux-fill-blocking");
    unfill(&mut blocking);
    blocking.engine.as_mut().unwrap().apply_batch(&[Call { command: "zone.fill".into(), args: json!({}) }]).unwrap();
    let wanted = zones(&blocking);
    assert!(wanted.iter().any(|zone| zone.fills.values().any(|fill| !fill.outlines.is_empty())), "the board has zones that fill");

    let (directory, mut s) = board_copy("pf-ux-fill-beside");
    unfill(&mut s);
    assert_ne!(zones(&s), wanted, "the zones start unfilled");
    s.waker = Some(Arc::new(|| {}));
    s.fill_all_zones();
    assert!(s.checks.fill.is_some() && s.engine.is_some(), "the fill runs beside the frame and the editor keeps its engine");
    let jobs = s.background_jobs.jobs();
    assert!(jobs.len() == 1 && jobs[0].name == "Fill all zones" && jobs[0].cancellable, "the status bar lists the fill with a cancel: {jobs:?}");
    s.fill_all_zones();
    assert!(said(&s, "being filled already"), "a second key says so");
    settle(&mut s);
    assert!(s.background_jobs.jobs().is_empty(), "the job ends with the fill");
    assert_eq!(zones(&s), wanted, "zone for zone, the fills equal those of the blocking command");
    assert!(s.engine.as_ref().unwrap().dirty_zones().is_empty(), "no filled zone waits for a refill");
    s.fill_all_zones();
    settle(&mut s);
    assert!(said(&s, super::words::NOTHING_CHANGED), "a fill that changes nothing says so, as the blocking command does");
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&blocking_dir);
}

#[test]
fn a_canceled_fill_leaves_the_zones_as_they_were_and_an_edit_during_the_fill_drops_its_result_with_a_message() {
    let (directory, mut s) = board_copy("pf-ux-fill-cancel");
    unfill(&mut s);
    let before = zones(&s);
    s.waker = Some(Arc::new(|| {}));
    s.fill_all_zones();
    s.run(Action::CancelCheck);
    settle(&mut s);
    assert_eq!(zones(&s), before, "the zones keep their state");
    assert!(said(&s, "Canceled"), "the toast says the fill was canceled");

    s.fill_all_zones();
    let footprint = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid.to_string();
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "item.move".into(), args: json!({ "ids": [footprint], "dx": 1_270_000 }) }]).unwrap();
    settle(&mut s);
    assert!(said(&s, "so the new fills were not kept"), "the toast says the board changed");
    assert!(zones(&s).iter().all(|zone| zone.fills.values().all(|fill| fill.outlines.is_empty())), "no stale fill landed");
    let _ = std::fs::remove_dir_all(&directory);
}

fn another_project(s: &mut State, tag: &str) -> std::path::PathBuf {
    let (directory, mut other) = board_copy(tag);
    let footprint = other.engine.as_ref().unwrap().design().pcb().footprints[0].uuid.to_string();
    other.engine.as_mut().unwrap().apply_batch(&[Call { command: "item.move".into(), args: json!({ "ids": [footprint], "dx": 5_080_000 }) }]).unwrap();
    assert!(other.save_now());
    s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
    unfill(s);
    directory
}

fn items(s: &State) -> (Vec<kelvin_engine::pcb::zone::Zone>, Vec<kelvin_engine::geom::V2>) {
    (zones(s), s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| footprint.pos).collect())
}

#[test]
fn a_fill_started_before_another_project_is_opened_does_not_land_on_it() {
    let (directory, mut s) = board_copy("pf-ux-fill-left");
    unfill(&mut s);
    s.waker = Some(Arc::new(|| {}));
    s.fill_all_zones();
    let other = another_project(&mut s, "pf-ux-fill-next");
    let opened = items(&s);
    settle(&mut s);
    assert_eq!(items(&s), opened, "the board that was opened keeps its zones and footprints");
    assert!(s.checks.fill.is_none() && s.background_jobs.jobs().is_empty(), "the fill of the project that was left is gone");
    assert!(said(&s, "was stopped"), "the user hears that the fill was stopped");
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn a_check_that_refills_zones_does_not_land_on_the_project_opened_during_it() {
    let (directory, mut s) = board_copy("pf-ux-drc-left");
    unfill(&mut s);
    s.waker = Some(Arc::new(|| {}));
    s.checks.refill_zones = true;
    s.run_drc();
    let other = another_project(&mut s, "pf-ux-drc-next");
    let opened = items(&s);
    s.wait_for_check();
    settle(&mut s);
    assert_eq!(items(&s), opened, "the board that was opened keeps its zones and footprints");
    assert!(s.checks.running.is_none() && s.checks.drc.is_none(), "the check of the project that was left lists nothing on this one");
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn a_fill_that_ends_while_an_edit_holds_the_engine_waits_for_it() {
    let (directory, mut s) = board_copy("pf-ux-fill-away");
    unfill(&mut s);
    let before = zones(&s);
    let woke = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let wake = woke.clone();
    s.waker = Some(Arc::new(move || { wake.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }));
    s.fill_all_zones();
    s.waker = Some(Arc::new(|| {}));
    s.send_away(Preview::None, None, |_| Returned::Scrubbed(None));
    let waited = Instant::now();
    while woke.load(std::sync::atomic::Ordering::SeqCst) == 0 && waited.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(woke.load(std::sync::atomic::Ordering::SeqCst) > 0, "the fill thread ended");
    assert!(s.engine.is_none() && !s.take_zone_fill() && s.checks.fill.is_some(), "the result is not thrown away");
    s.take_engine_back();
    settle(&mut s);
    assert_ne!(zones(&s), before, "the fills are kept");
    let _ = std::fs::remove_dir_all(&directory);
}


#[test]
fn a_fill_that_ends_during_a_drag_waits_for_the_drag_to_end() {
    let (directory, mut s) = board_copy("pf-ux-fill-drag");
    unfill(&mut s);
    let before = zones(&s);
    let woke = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let wake = woke.clone();
    s.waker = Some(Arc::new(move || { wake.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }));
    s.fill_all_zones();
    s.waker = Some(Arc::new(|| {}));
    let draft = s.engine.as_mut().unwrap().begin_draft().unwrap();
    let waited = Instant::now();
    while woke.load(std::sync::atomic::Ordering::SeqCst) == 0 && waited.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(woke.load(std::sync::atomic::Ordering::SeqCst) > 0, "the fill thread ended");
    assert!(!s.take_zone_fill() && s.checks.fill.is_some(), "the result waits while a tool holds a draft");
    s.engine.as_mut().unwrap().abort_draft(draft);
    settle(&mut s);
    assert_ne!(zones(&s), before, "the fills are kept after a drag that changed nothing");
    let _ = std::fs::remove_dir_all(&directory);
}
