use super::*;

fn saved_board_mark(directory: &Path) -> String {
    history_git(directory, &["show", &format!("refs/tags/Last_Save_pcb:{SCHEMATIC}")]).unwrap()
}

#[test]
fn a_save_whose_baseline_mark_the_left_over_lock_refused_does_not_mark_old_content_of_an_unwritten_sheet_as_saved() {
    let directory = copied_pic("orphan-lock");
    drop(opened(&directory));
    assert!(LocalHistory::with_config(&directory, HistoryConfig::load()).commit_full_project_snapshot("Saved files"));
    std::fs::write(directory.join(SCHEMATIC), schematic(&directory).replacen('\n', "\n\n", 1)).unwrap();
    let mut s = opened(&directory);
    std::fs::write(directory.join(".history/.repo.lock"), "").unwrap();
    super::kill_point::THE_HISTORY_LOCK_IS_FREED_AFTER_THE_BASELINE.lock().unwrap().push(s.engine.as_ref().unwrap().design().dir.clone());
    board_retitled(&mut s, "Board saved after the crash");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    assert_eq!(saved_board_mark(&directory), schematic(&directory).trim());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_save_after_a_refused_baseline_autosave_does_not_mark_old_content_of_an_unwritten_sheet_as_saved() {
    let directory = copied_pic("refused-then-save");
    drop(opened(&directory));
    assert!(LocalHistory::with_config(&directory, HistoryConfig::load()).commit_full_project_snapshot("Saved files"));
    std::fs::write(directory.join(SCHEMATIC), schematic(&directory).replacen('\n', "\n\n", 1)).unwrap();
    let mut s = opened(&directory);
    std::fs::write(directory.join(".history/.repo.lock"), "").unwrap();
    board_retitled(&mut s, "Board autosaved while the lock is busy");
    s.run_autosave(&HistoryConfig::load());
    super::kill_point::THE_HISTORY_LOCK_IS_FREED_AFTER_THE_BASELINE.lock().unwrap().push(s.engine.as_ref().unwrap().design().dir.clone());
    assert!(s.save_now());
    s.finish_autosave_for_test();
    assert_eq!(saved_board_mark(&directory), schematic(&directory).trim());
    let _ = std::fs::remove_dir_all(&directory);
}
