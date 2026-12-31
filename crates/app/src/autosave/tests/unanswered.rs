use super::*;

fn left_open(name: &str) -> (PathBuf, State, PathBuf) {
    let directory = one_sheet(name);
    let copy = directory.join("_autosave-t.kicad_sch");
    let sheet = std::fs::File::options().write(true).open(directory.join("t.kicad_sch")).unwrap();
    sheet.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(10)).unwrap();
    std::fs::write(&copy, "the draft of the session that ended").unwrap();
    let mut s = opened_file(&directory.join("t.kicad_pro"));
    s.autosave.as_files_for_tests();
    s.autosave.unanswered = true;
    retitle_now(&mut s, "Edited before the answer");
    (directory, s, copy)
}

#[test]
fn closing_or_an_auto_save_before_the_answer_keeps_the_recovery_copy() {
    for keep in [false, true] {
        let (directory, mut s, copy) = left_open(&format!("unanswered-close-{keep}"));
        s.close_autosave(keep);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "the draft of the session that ended", "closed with keep {keep}");
        let _ = std::fs::remove_dir_all(&directory);
    }
    let (directory, mut s, copy) = left_open("unanswered-tick");
    let paused = |s: &State| s.ui.toasts.iter().filter(|toast| toast.title == "Auto-save is paused").count();
    assert!(!s.autosave_tick(0.0) && s.autosave_tick(1e6), "the pause is told when a copy is due");
    retitle_now(&mut s, "Edited again");
    assert!(!s.autosave_tick(1e6) && !s.autosave_tick(2e6), "and only once");
    s.autosave.finish();
    assert_eq!((paused(&s), std::fs::read_to_string(&copy).unwrap().as_str()), (1, "the draft of the session that ended"));
    s.autosave.unanswered = false;
    s.autosave.as_files_for_tests();
    let config = s.autosave.config();
    assert!(s.run_autosave(&config));
    assert!(std::fs::read_to_string(&copy).unwrap().contains("Edited again"), "after the answer the copies go on");
    let _ = std::fs::remove_dir_all(&directory);
}

fn crashed(name: &str) -> (PathBuf, State) {
    let directory = copied_pic(name);
    let mut editor = opened(&directory);
    retitle(&mut editor, "Draft before the crash");
    assert!(editor.run_autosave(&HistoryConfig::load()));
    std::mem::forget(editor);
    let mut s = State::blank();
    s.open_and_then_ask(directory.join("pic_programmer.kicad_pro"), &directory, std::sync::Arc::new(|| {}));
    assert!(s.confirm.is_open());
    s.opening = open::Opening::Ready;
    s.engine = opened(&directory).engine.take();
    (directory, s)
}

fn recovered(directory: &Path) -> Vec<String> {
    let names = std::fs::read_dir(directory).unwrap().filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned());
    names.filter(|name| name.contains(".recovered.")).collect()
}

#[test]
fn a_save_before_the_answer_leaves_the_draft_to_be_offered() {
    let (directory, mut s) = crashed("unanswered-save");
    answer(&mut s, Reply::Cancel);
    for title in ["Saved without an answer", "Saved again"] {
        retitle(&mut s, title);
        assert!(s.save_now());
        s.finish_autosave_for_test();
    }
    s.close_autosave(false);
    let (mut next, _) = asked_on_open(&directory);
    assert!(next.confirm.is_open(), "the question comes back after a save");
    assert!(schematic(&directory).contains("Saved again"));
    answer(&mut next, Reply::Yes);
    assert!(schematic(&directory).contains("Draft before the crash"));
    let _ = std::fs::remove_dir_all(&directory);

    let (directory, mut s, copy) = left_open("unanswered-save-files");
    s.check_autosave_files(&directory, |_, _| {});
    assert!(s.confirm.is_open());
    answer(&mut s, Reply::Cancel);
    retitle(&mut s, "Saved without an answer");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    assert!(std::fs::read_to_string(directory.join("t.kicad_sch")).unwrap().contains("Saved without an answer"));
    let manager = HistoryManager::new(LocalHistory::with_config(&directory, s.autosave.config()));
    assert_eq!(manager.find_stale_autosave_files(&RECOVERED_EXTENSIONS), [(copy, directory.join("t.kicad_sch"))]);
    let mut next = State::blank();
    next.check_autosave_files(&directory, |_, _| {});
    assert!(crate::shell::confirm::shown_texts(&next).unwrap().message.contains("Saved again after the copy was made"));
    answer(&mut next, Reply::Yes);
    assert_eq!(std::fs::read_to_string(directory.join("t.kicad_sch")).unwrap(), "the draft of the session that ended");
    let kept = recovered(&directory);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(std::fs::read_to_string(directory.join(&kept[0])).unwrap().contains("Saved without an answer"), "the later save is kept");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn unsaved_work_at_a_close_before_the_answer_is_kept_beside_the_draft_and_named_with_it() {
    let (directory, mut s) = crashed("unanswered-unsaved");
    retitle(&mut s, "Never saved");
    s.close_autosave(true);
    let kept = recovered(&directory);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(std::fs::read_to_string(directory.join(&kept[0])).unwrap().contains("Never saved"));
    std::fs::create_dir(directory.join("sub")).unwrap();
    std::fs::write(directory.join("sub/x.recovered.1.kicad_sch"), "").unwrap();
    let (next, _) = asked_on_open(&directory);
    let named = crate::shell::confirm::shown_texts(&next).unwrap().extra.unwrap();
    assert!(named.contains(&kept[0]) && named.contains("sub/x.recovered.1.kicad_sch"), "{named}");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_edit_made_before_the_answer_is_autosaved_after_it() {
    let (directory, mut s) = crashed("unanswered-then-answered");
    retitle(&mut s, "Edited before the answer");
    autosave_now(&mut s, 0.0);
    answer(&mut s, Reply::No);
    autosave_now(&mut s, 10_000.0);
    std::mem::forget(s);
    let (mut next, _) = asked_on_open(&directory);
    assert!(next.confirm.is_open(), "the edit has a copy");
    answer(&mut next, Reply::Yes);
    assert!(schematic(&directory).contains("Edited before the answer"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_save_of_the_board_ends_the_copy_of_a_routing_plan_that_is_gone() {
    if !kelvin_engine::backplane::compatible() {
        return;
    }
    let directory = copied_pic("plan-gone");
    let mut s = opened(&directory);
    s.autosave.as_files_for_tests();
    let copy = directory.join("_autosave-pic_programmer.kicad_plan");
    std::fs::write(&copy, "{}").unwrap();
    let call = kelvin_engine::core::Call { command: "board.set_page_settings".into(), args: serde_json::json!({ "title": "Saved" }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    assert!(s.save_now());
    s.finish_autosave_for_test();
    assert!(!copy.exists());
    let _ = std::fs::remove_dir_all(&directory);
}
