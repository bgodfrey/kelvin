use super::*;

fn stale_autosave_copy(name: &str) -> PathBuf {
    let directory = copied_pic(name);
    let text = std::fs::read_to_string(directory.join(SCHEMATIC)).unwrap();
    std::fs::write(directory.join("_autosave-pic_programmer.kicad_sch"), format!("{text} ")).unwrap();
    std::fs::remove_file(directory.join(SCHEMATIC)).unwrap();
    directory
}

#[test]
fn cancel_open_ends_on_the_welcome_screen_with_no_lock_held() {
    crate::project_manager::TEST_LOCKING.set(true);
    let directory = stale_autosave_copy("cancel-open-launch");
    let project = directory.join("pic_programmer.kicad_pro");
    let lock = directory.join("~pic_programmer.kicad_pro.lck");
    let mut s = State::blank();
    assert!(crate::project_manager::claim_at_launch(&mut s, &project), "the launch claims the project it was started with");
    assert!(lock.is_file(), "the lock of the asked project is held");
    s.open_project(project, std::sync::Arc::new(|| {}));
    assert!(s.confirm.is_open(), "the recovery dialog comes before the editor loads");
    answer(&mut s, Reply::Cancel);
    assert!(!lock.exists(), "no lock stays on the project that was not opened");
    assert!(s.manager.files.is_none(), "the project that was not opened is not the current one");
    assert!(crate::project_manager::welcome_shown(&s), "the welcome screen shows");
    crate::project_manager::TEST_LOCKING.set(false);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn cancelling_an_open_from_the_project_manager_ends_on_the_welcome_screen_with_no_lock_on_the_new_project() {
    crate::project_manager::TEST_LOCKING.set(true);
    let first = copied_pic("cancel-open-first");
    let directory = stale_autosave_copy("cancel-open-second");
    let project = directory.join("pic_programmer.kicad_pro");
    let lock = directory.join("~pic_programmer.kicad_pro.lck");
    let mut s = opened(&first);
    crate::project_manager::open_in_place(&mut s, project.clone(), false);
    assert!(lock.is_file(), "opening the second project took its lock");
    s.open_project(project, std::sync::Arc::new(|| {}));
    assert!(s.confirm.is_open(), "the recovery dialog comes before the editor loads");
    answer(&mut s, Reply::Cancel);
    assert!(!lock.exists(), "no lock stays on the project that was not opened");
    assert!(s.manager.files.is_none(), "the project that was not opened is not the current one");
    assert!(crate::project_manager::welcome_shown(&s), "the welcome screen shows");
    crate::project_manager::TEST_LOCKING.set(false);
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&first);
}

#[test]
fn a_changed_board_invalidates_both_answers_without_losing_the_schematic_draft() {
    let directory = copied_pic("stale-history-answer");
    let config = HistoryConfig::load();
    let history = LocalHistory::with_config(&directory, config.clone());
    let mut editor = opened(&directory);
    let saved = schematic(&directory);
    retitle(&mut editor, "Draft before crash");
    assert!(editor.run_autosave(&config));
    std::mem::forget(editor);
    let head = history.head_hash();
    let board = directory.join(BOARD);
    let modified = board.metadata().unwrap().modified().unwrap();
    for (index, reply) in [Some(Reply::Yes), Some(Reply::No), None].into_iter().enumerate() {
        let (mut s, ended) = asked_on_open(&directory);
        assert!(s.confirm.is_open());
        let outside = format!("{}\n; external edit {index}\n", std::fs::read_to_string(&board).unwrap());
        std::fs::write(&board, &outside).unwrap();
        std::fs::File::options().write(true).open(&board).unwrap().set_modified(modified).unwrap();
        match reply {
            Some(button) => answer(&mut s, button),
            None => press_enter(&mut s),
        }
        assert_eq!(std::fs::read_to_string(&board).unwrap(), outside);
        assert_eq!(schematic(&directory), saved);
        assert_eq!(ended.get(), Some(true));
        assert_eq!(history.recovery_offer().unwrap().head, head);
    }
    let (mut s, ended) = asked_on_open(&directory);
    answer(&mut s, Reply::Yes);
    assert_eq!(ended.get(), Some(false));
    assert!(schematic(&directory).contains("Draft before crash"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn inside_a_host_the_project_opens_first_and_an_unanswered_question_comes_back() {
    let directory = copied_pic("ask-after-opening");
    let config = HistoryConfig::load();
    let history = LocalHistory::with_config(&directory, config.clone());
    let mut editor = opened(&directory);
    let saved = schematic(&directory);
    retitle(&mut editor, "Draft before crash");
    assert!(editor.run_autosave(&config));
    std::mem::forget(editor);
    let mut s = State::blank();
    s.open_and_then_ask(directory.join("pic_programmer.kicad_pro"), &directory, std::sync::Arc::new(|| {}));
    assert!(matches!(s.opening, open::Opening::Loading { .. }), "the project does not wait for the answer");
    assert!(s.confirm.is_open(), "the question is asked over it");
    let mut left = opened(&directory);
    left.autosave.unanswered = s.autosave.unanswered;
    left.close_autosave(false);
    assert!(history.recovery_offer().is_some(), "closing without an answer drops nothing");
    answer(&mut s, Reply::No);
    assert!(!s.autosave.unanswered && history.recovery_offer().is_none());
    assert_eq!(schematic(&directory), saved);
    std::fs::remove_dir_all(directory).unwrap();
}
