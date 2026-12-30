use super::*;

fn left_open(name: &str) -> (PathBuf, State, PathBuf) {
    let directory = one_sheet(name);
    let copy = directory.join("_autosave-t.kicad_sch");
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
