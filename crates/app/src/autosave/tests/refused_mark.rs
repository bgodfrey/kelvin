use super::*;

pub(super) fn tiny_pic(name: &str) -> PathBuf {
    let directory = crate::test_ref::scratch(name);
    std::fs::write(directory.join("pic_programmer.kicad_pro"), "{}").unwrap();
    std::fs::write(directory.join(SCHEMATIC), "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols)\n)\n").unwrap();
    std::fs::write(directory.join(BOARD), "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 0 \"\"))\n").unwrap();
    directory
}

fn saved_board_mark(directory: &Path) -> String {
    history_git(directory, &["show", &format!("refs/tags/Last_Save_pcb:{SCHEMATIC}")]).unwrap()
}

#[test]
fn a_save_whose_baseline_mark_the_left_over_lock_refused_does_not_mark_old_content_of_an_unwritten_sheet_as_saved() {
    let directory = tiny_pic("orphan-lock");
    drop(opened(&directory));
    assert!(LocalHistory::with_config(&directory, HistoryConfig::load()).commit_full_project_snapshot("Saved files"));
    std::fs::write(directory.join(SCHEMATIC), schematic(&directory).replacen('\n', "\n\n", 1)).unwrap();
    let mut s = opened(&directory);
    std::fs::write(directory.join(".history/.repo.lock"), "").unwrap();
    super::kill_point::THE_HISTORY_LOCK_IS_FREED_AFTER_THE_BASELINE.lock().unwrap().push(s.engine.as_ref().unwrap().design().dir.clone());
    board_retitled(&mut s, "Board saved after the crash");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    assert!(schematic(&directory).contains("\n\n"), "the save did not write the sheet");
    assert_eq!(saved_board_mark(&directory), schematic(&directory).trim());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_save_after_a_refused_baseline_autosave_does_not_mark_old_content_of_an_unwritten_sheet_as_saved() {
    let directory = tiny_pic("refused-then-save");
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
    assert!(schematic(&directory).contains("\n\n"), "the save did not write the sheet");
    assert_eq!(saved_board_mark(&directory), schematic(&directory).trim());
    let _ = std::fs::remove_dir_all(&directory);
}
