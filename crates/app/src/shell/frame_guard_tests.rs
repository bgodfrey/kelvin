use std::sync::Arc;
use std::time::Instant;

use kelvin_engine::frame_guard::watching;

use super::keymap::Action;
use super::plot_board_tests::board_copy;
use super::{State, find_bar, history, library_load};

fn drain_save(s: &mut State) -> Vec<String> {
    let mut touches = Vec::new();
    let started = Instant::now();
    while s.saving.is_some() {
        let ((), found) = watching(|| {
            s.take_saved();
        });
        touches.extend(found);
        assert!(started.elapsed().as_secs() < 60, "the save did not end");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    touches
}

fn move_first_footprint(s: &mut State) {
    let engine = s.engine.as_mut().unwrap();
    let footprint = engine.design().pcb().footprints[0].uuid.to_string();
    engine.apply_batch(&[kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint], "dx": 1_270_000 }) }]).unwrap();
}

#[test]
#[ignore = "release: 58 s: release run"]
fn the_frame_touches_no_file_process_settings_file_or_whole_board_query_for_the_actions_of_this_lane() {
    let (directory, mut s) = board_copy("pf-ux-guard");
    s.waker = Some(Arc::new(|| {}));
    s.first_frame = true;
    s.start_first_save_backup();
    s.engine.as_mut().unwrap().wait_for_first_save_backup();
    let mut touched: Vec<(&str, Vec<String>)> = Vec::new();

    move_first_footprint(&mut s);
    let (_, found) = watching(|| s.save());
    touched.push(("save", found));
    touched.push(("the frames that finish the save", drain_save(&mut s)));

    move_first_footprint(&mut s);
    let (_, found) = watching(|| {
        s.autosave_tick(0.0);
        s.autosave_tick(1.0e9)
    });
    touched.push(("autosave", found));
    s.finish_autosave_for_test();

    let (_, found) = watching(|| {
        s.run(Action::Find);
        s.find_bar.as_mut().unwrap().edit = rune::TextEdit::new("R1");
        find_bar::search(&mut s, true);
    });
    touched.push(("find", found));

    let (_, found) = watching(|| library_load::start(&mut s, library_load::Then::Chooser));
    touched.push(("libraries", found));
    s.finish_library_load();

    let (_, found) = watching(|| {
        history::last_action(&s);
        s.scrub_to(0);
    });
    touched.push(("history", found));

    let faults: Vec<String> = touched.into_iter().filter(|(_, found)| !found.is_empty()).map(|(action, found)| format!("{action}: {found:?}")).collect();
    assert!(faults.is_empty(), "the frame thread touched:\n{}", faults.join("\n"));
    let _ = std::fs::remove_dir_all(&directory);
}
