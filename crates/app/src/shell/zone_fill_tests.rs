use std::sync::Arc;
use std::time::Instant;

use kelvin_engine::core::Call;
use serde_json::json;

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
