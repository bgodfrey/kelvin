use super::*;
use std::cell::Cell;
use std::rc::Rc;

use crate::shell::confirm::{Reply, answer};
use crate::shell::{View, open};

mod cancel_open;
mod library_save_kill;

#[test]
fn a_time_reads_as_year_month_day_and_the_recovered_name_counts_up_when_it_exists() {
    assert_eq!(written(LocalTime { year: 2023, month: 11, day: 4, hour: 2, minute: 3, second: 9 }), "2023-11-04 02:03:09");
    let moment = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    assert_eq!(stamp(Some(moment)), written(local_time(moment)), "the dialog shows the clock of the user, as KiCad does");
    assert_eq!(stamp(None), "(missing)");
    let dir = crate::test_ref::scratch("names");
    let source = dir.join("board.kicad_pcb");
    let first = recovered_file_name(&source, "2023-11-14_221320");
    assert_eq!(first.file_name().unwrap().to_string_lossy(), "board.recovered.2023-11-14_221320.kicad_pcb");
    std::fs::write(&first, "x").unwrap();
    assert_eq!(recovered_file_name(&source, "2023-11-14_221320").file_name().unwrap().to_string_lossy(), "board.recovered.2023-11-14_221320.1.kicad_pcb");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restore_copies_the_autosave_over_the_file_keep_current_drops_it_and_keep_both_writes_a_recovered_copy() {
    let dir = crate::test_ref::scratch("choices");
    let (source, autosave) = (dir.join("a.kicad_sch"), dir.join("_autosave-a.kicad_sch"));
    let pair = vec![(autosave.clone(), source.clone())];
    std::fs::write(&source, "old").unwrap();
    std::fs::write(&autosave, "new").unwrap();
    assert!(restore(&pair).is_empty());
    assert_eq!((std::fs::read_to_string(&source).unwrap(), autosave.exists()), ("new".to_owned(), false));
    std::fs::write(&autosave, "newer").unwrap();
    keep_current(&pair);
    assert_eq!((std::fs::read_to_string(&source).unwrap(), autosave.exists()), ("new".to_owned(), false));
    std::fs::write(&autosave, "newest").unwrap();
    assert!(keep_both(&pair).is_empty());
    let recovered: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.contains(".recovered.")).collect();
    assert_eq!(recovered.len(), 1);
    assert_eq!(std::fs::read_to_string(dir.join(&recovered[0])).unwrap(), "newest");
    assert_eq!((std::fs::read_to_string(&source).unwrap(), autosave.exists()), ("new".to_owned(), false));
    let _ = std::fs::remove_dir_all(&dir);
}

use crate::test_ref::pic_project as pic_path;

fn opened(directory: &Path) -> State {
    opened_file(&directory.join("pic_programmer.kicad_pro"))
}

#[test]
fn an_edit_is_written_as_an_autosave_file_and_the_next_open_offers_it_and_restore_brings_it_back() {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch("recovery");
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = opened(&directory);
    let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": "Edited before the crash" }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let config = HistoryConfig::from_settings(true, 1, 0, directory.join("settings"));
    assert!(s.run_autosave(&config));
    let autosave = directory.join("_autosave-pic_programmer.kicad_sch");
    assert!(autosave.is_file(), "the autosave file stands beside the schematic");
    drop(s);

    let mut s = State::blank();
    let ended = Rc::new(Cell::new(None));
    let seen = ended.clone();
    s.check_autosave(&directory, move |_, cancelled| seen.set(Some(cancelled)));
    assert!(s.confirm.is_open() && ended.get().is_none(), "the dialog comes before the editor loads the file");
    answer(&mut s, Reply::Yes);
    assert!(!autosave.exists());
    assert!(std::fs::read_to_string(directory.join("pic_programmer.kicad_sch")).unwrap().contains("Edited before the crash"));
    assert_eq!(ended.get(), Some(false), "the open goes on after the restore");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn enter_on_the_auto_saved_files_dialog_keeps_the_current_files() {
    let directory = copied_pic("enter-keeps");
    let mut s = opened(&directory);
    retitle(&mut s, "Edited before the crash");
    let config = HistoryConfig::from_settings(true, 1, 0, directory.join("settings"));
    assert!(s.run_autosave(&config));
    let autosave = directory.join("_autosave-pic_programmer.kicad_sch");
    assert!(autosave.is_file());
    drop(s);
    let saved = schematic(&directory);
    let (mut s, ended) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the auto-saved file is offered");
    assert_eq!(shown.buttons, ["Restore Auto-saved", "Keep Current", "Keep Both", "Cancel Open"]);
    press_enter(&mut s);
    assert_eq!((schematic(&directory), autosave.exists(), ended.get()), (saved, false, Some(false)));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_half_loaded_sheet_gets_no_recovery_copy_and_the_app_save_leaves_its_file_and_says_so() {
    let head = "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols)\n";
    let sheet = "(sheet (at 127 76.2) (size 12.7 12.7) (uuid \"55555555-5555-4555-8555-555555555555\") (property \"Sheetname\" \"SUB\" (at 127 75 0)) (property \"Sheetfile\" \"sub.kicad_sch\" (at 127 90 0)))\n";
    let directory = crate::test_ref::scratch("app-half");
    std::fs::write(directory.join("t.kicad_sch"), format!("{head}{sheet})\n")).unwrap();
    std::fs::write(directory.join("sub.kicad_sch"), format!("{head}(not_a_schematic_item))\n")).unwrap();
    let before = std::fs::read(directory.join("sub.kicad_sch")).unwrap();
    let mut s = opened_file(&directory.join("t.kicad_sch"));
    assert!(s.ui.toasts.iter().any(|toast| toast.detail.contains("sub.kicad_sch")), "the open warns");
    s.engine.as_mut().unwrap().mark_unsaved(DocId::Screen(1));

    let taken = snapshot(s.engine.as_ref().unwrap());
    assert!(taken.files.iter().all(|(relative, ..)| relative != "sub.kicad_sch") && taken.kept_back);

    s.save_now();
    assert_eq!(std::fs::read(directory.join("sub.kicad_sch")).unwrap(), before);
    assert!(s.ui.toasts.iter().any(|toast| toast.title == "Sheet not saved" && toast.detail.contains("sub.kicad_sch")));
    assert!(s.unsaved_work(), "the edit of the sheet is still unsaved");
    let _ = std::fs::remove_dir_all(&directory);
}

fn copied_pic(name: &str) -> PathBuf {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch(name);
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    directory
}

fn retitle(s: &mut State, title: &str) {
    let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": title }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
}

fn schematic(directory: &Path) -> String {
    std::fs::read_to_string(directory.join("pic_programmer.kicad_sch")).unwrap()
}

fn asked_on_open(directory: &Path) -> (State, Rc<Cell<Option<bool>>>) {
    let mut s = State::blank();
    let ended = Rc::new(Cell::new(None));
    let seen = ended.clone();
    s.check_autosave(directory, move |_, cancelled| seen.set(Some(cancelled)));
    (s, ended)
}

#[test]
fn with_the_local_history_of_kicad_unsaved_work_of_a_killed_session_is_offered_and_comes_back() {
    let directory = copied_pic("history");
    let config = HistoryConfig::load();
    assert!(config.enabled, "the default of KiCad is the local history");
    let mut s = opened(&directory);
    retitle(&mut s, "Saved by hand");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    let (second, ended) = asked_on_open(&directory);
    assert!(!second.confirm.is_open(), "right after a save there is nothing to recover");
    assert_eq!(ended.get(), Some(false));

    retitle(&mut s, "Edited before the kill");
    assert!(s.run_autosave(&config));
    std::mem::forget(s);
    assert!(!schematic(&directory).contains("Edited before the kill"));

    let (mut s, ended) = asked_on_open(&directory);
    assert!(s.confirm.is_open() && ended.get().is_none(), "the next open offers the work before the editor loads the files");
    answer(&mut s, Reply::Yes);
    assert!(schematic(&directory).contains("Edited before the kill"));
    assert_eq!(ended.get(), Some(false));
    let (again, _) = asked_on_open(&directory);
    assert!(!again.confirm.is_open(), "a restore is not offered twice");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_edit_made_while_a_save_is_still_writing_is_autosaved_again_and_offered_after_a_kill() {
    let directory = copied_pic("history-during-save");
    let mut s = opened(&directory);
    retitle(&mut s, "Being saved");
    assert!(s.save_in_background_for_test(), "the write is still in the background");
    retitle(&mut s, "Edited during the save");
    autosave_now(&mut s, 0.0);
    s.finish_saving();
    s.finish_autosave_for_test();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    autosave_now(&mut s, 10_000.0);
    std::mem::forget(s);

    let (mut s, _) = asked_on_open(&directory);
    assert!(s.confirm.is_open(), "the edit that the save did not hold is offered");
    answer(&mut s, Reply::Yes);
    assert!(schematic(&directory).contains("Edited during the save"));
    let _ = std::fs::remove_dir_all(&directory);
}

fn autosave_now(s: &mut State, now: f64) {
    s.autosave_tick(now);
    s.autosave_tick(now + 5_000.0);
    s.finish_autosave_for_test();
}

#[test]
fn discard_keeps_the_saved_files_and_the_offer_does_not_come_back() {
    let directory = copied_pic("history-discard");
    let mut s = opened(&directory);
    let saved = schematic(&directory);
    retitle(&mut s, "Not wanted");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, ended) = asked_on_open(&directory);
    answer(&mut s, Reply::No);
    assert_eq!((schematic(&directory), ended.get()), (saved, Some(false)));
    let (again, _) = asked_on_open(&directory);
    assert!(!again.confirm.is_open());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_close_with_unsaved_work_asks_first_and_each_answer_leaves_nothing_to_recover() {
    for (reply, written) in [(Reply::Yes, true), (Reply::No, false)] {
        let directory = copied_pic(&format!("close-{written}"));
        let mut s = opened(&directory);
        assert!(!crate::shell::leaving::holds(&s), "an unchanged project closes at once");
        retitle(&mut s, "Edited before the close");
        assert!(s.run_autosave(&HistoryConfig::load()));
        assert!(crate::shell::leaving::holds(&s));
        let left = Rc::new(Cell::new(false));
        let seen = left.clone();
        s.before_leaving_the_project(move |_| seen.set(true));
        assert!(s.confirm.is_open() && !left.get());
        answer(&mut s, Reply::Cancel);
        assert!(!left.get() && crate::shell::leaving::holds(&s), "Cancel keeps the project and the edit");
        let seen = left.clone();
        s.before_leaving_the_project(move |_| seen.set(true));
        answer(&mut s, reply);
        assert!(left.get());
        s.finish_autosave_for_test();
        assert_eq!(schematic(&directory).contains("Edited before the close"), written);
        let (again, _) = asked_on_open(&directory);
        assert!(!again.confirm.is_open(), "a close that was answered is not a crash");
        drop(s);
        let _ = std::fs::remove_dir_all(&directory);
    }
}

#[test]
fn a_session_that_ends_without_asking_leaves_the_unsaved_work_to_be_offered() {
    let directory = copied_pic("session-end");
    let mut s = opened(&directory);
    retitle(&mut s, "Edited before the logoff");
    s.close_autosave(true);
    drop(s);
    let (mut s, _) = asked_on_open(&directory);
    assert!(s.confirm.is_open());
    answer(&mut s, Reply::Yes);
    assert!(schematic(&directory).contains("Edited before the logoff"));
    let _ = std::fs::remove_dir_all(&directory);
}

const SCHEMATIC: &str = "pic_programmer.kicad_sch";

fn as_v01_autosaved(directory: &Path, text: String) {
    let mut manager = HistoryManager::new(LocalHistory::with_config(directory, HistoryConfig::load()));
    let saver = move |_: &Path, data: &mut Vec<HistoryFileData>| data.push(HistoryFileData { relative_path: SCHEMATIC.to_owned(), content: text.clone().into_bytes(), source_path: None, prettify: None });
    manager.register_saver(1, Box::new(saver), Default::default());
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    manager.wait_for_pending_save();
    std::thread::sleep(std::time::Duration::from_millis(1100));
}

fn written_outside(directory: &Path, file: &str, marker: &str) -> String {
    let path = directory.join(file);
    let text = format!("{}\n; {marker}\n", std::fs::read_to_string(&path).unwrap_or_default());
    std::fs::write(&path, &text).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    text
}

fn press_enter(s: &mut State) {
    let event = crate::shell::test_keys::event_of("enter");
    crate::shell::confirm::on_key(s, &event, &mut rune::Tx::default());
}

#[test]
fn a_history_of_version_01_that_never_marked_a_save_is_not_offered_over_the_work_saved_since() {
    let directory = copied_pic("upgrade");
    as_v01_autosaved(&directory, format!("{}\n; autosaved by 0.1", schematic(&directory)));
    let saved_by_hand = written_outside(&directory, SCHEMATIC, "saved by hand after that");
    let (mut s, ended) = asked_on_open(&directory);
    press_enter(&mut s);
    assert_eq!(schematic(&directory), saved_by_hand, "Enter on the first open of the upgrade keeps the newer files");
    assert_eq!(ended.get(), Some(false), "nothing is asked");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_history_without_save_marks_is_not_offered_even_when_it_is_newer_than_the_files() {
    let directory = copied_pic("unmarked");
    let files = schematic(&directory);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    as_v01_autosaved(&directory, format!("{files}\n; autosaved by 0.1"));
    let (s, ended) = asked_on_open(&directory);
    assert!(!s.confirm.is_open());
    assert_eq!((ended.get(), schematic(&directory)), (Some(false), files));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn after_the_upgrade_a_killed_session_offers_its_own_work_over_the_files_as_it_found_them() {
    let directory = copied_pic("upgrade-then-kill");
    as_v01_autosaved(&directory, format!("{}\n; autosaved by 0.1", schematic(&directory)));
    let board_before = written_outside(&directory, "pic_programmer.kicad_pcb", "saved by hand after the autosave of 0.1");
    let mut s = opened(&directory);
    retitle(&mut s, "Edited in 0.2");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work of 0.2 is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "nothing on disk is newer than the work: {:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Edited in 0.2"));
    assert_eq!(std::fs::read_to_string(directory.join("pic_programmer.kicad_pcb")).unwrap(), board_before, "the board that was saved by hand stays");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn autosave_outside_change_cases() {
    let cases: &[(&str, fn())] = &[
        ("a_file_changed_outside_after_the_autosave_makes_keeping_the_default_and_both_times_are_named", || {
    let directory = copied_pic("changed-since");
    let mut s = opened(&directory);
    retitle(&mut s, "Edited before the kill");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let pulled = written_outside(&directory, "pic_programmer.kicad_pcb", "pulled from git");
    let saved = schematic(&directory);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the schematic work is still offered");
    assert_eq!(shown.buttons, ["Keep Current Files", "Restore Auto-save"]);
    let extra = shown.extra.unwrap();
    assert!(extra.contains("Auto-saved   ") && extra.contains("pic_programmer.kicad_pcb\n      changed "), "{extra}");
    press_enter(&mut s);
    assert_eq!((schematic(&directory), std::fs::read_to_string(directory.join("pic_programmer.kicad_pcb")).unwrap()), (saved, pulled));
    let (again, _) = asked_on_open(&directory);
    assert!(!again.confirm.is_open());
    let _ = std::fs::remove_dir_all(&directory);
}),
        ("a_file_changed_outside_before_a_later_autosave_makes_keeping_the_default", || {
    let directory = copied_pic("changed-between");
    let mut s = opened(&directory);
    retitle(&mut s, "First edit");
    assert!(s.run_autosave(&HistoryConfig::load()));
    let pulled = written_outside(&directory, SCHEMATIC, "pulled from git");
    retitle(&mut s, "Second edit");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
    assert_eq!(shown.buttons, ["Keep Current Files", "Restore Auto-save"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert_eq!(schematic(&directory), pulled);
    let _ = std::fs::remove_dir_all(&directory);
}),
        ("a_file_changed_outside_before_the_first_autosave_makes_keeping_the_default", || {
    let directory = copied_pic("changed-before-first");
    let mut s = opened(&directory);
    let pulled = written_outside(&directory, SCHEMATIC, "pulled from git");
    retitle(&mut s, "Edited over what was opened");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
    assert_eq!(shown.buttons, ["Keep Current Files", "Restore Auto-save"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert_eq!(schematic(&directory), pulled);
    let _ = std::fs::remove_dir_all(&directory);
}),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(*case)) {
            let message = if let Some(text) = payload.downcast_ref::<String>() {
                text.clone()
            } else if let Some(text) = payload.downcast_ref::<&str>() {
                (*text).to_owned()
            } else {
                String::new()
            };
            panic!("{label}: {message}");
        }
    }
}

const BOARD: &str = "pic_programmer.kicad_pcb";

fn board_retitled(s: &mut State, title: &str) {
    let call = kelvin_engine::core::Call { command: "board.set_page_settings".into(), args: serde_json::json!({ "title": title }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
}


#[test]
fn a_save_before_the_first_autosave_does_not_take_in_a_file_changed_outside() {
    let directory = copied_pic("save-before-first");
    let mut s = opened(&directory);
    let pulled = written_outside(&directory, BOARD, "pulled from git");
    retitle(&mut s, "Saved by hand");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    board_retitled(&mut s, "Board edited over what was opened");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the board work is offered");
    assert_eq!(shown.buttons, ["Keep Current Files", "Restore Auto-save"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert_eq!(std::fs::read_to_string(directory.join(BOARD)).unwrap(), pulled);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_autosave_that_every_file_has_passed_is_not_offered_and_the_next_session_starts_from_the_files() {
    let directory = copied_pic("superseded");
    let mut s = opened(&directory);
    retitle(&mut s, "Superseded");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let by_another_program = written_outside(&directory, SCHEMATIC, "saved by KiCad with its history off");
    let (second, _) = asked_on_open(&directory);
    assert!(!second.confirm.is_open());

    let mut s = opened(&directory);
    let call = kelvin_engine::core::Call { command: "board.set_page_settings".into(), args: serde_json::json!({ "title": "Edited in the next session" }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the board work is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert_eq!(schematic(&directory), by_another_program, "the superseded schematic does not come back");
    assert!(std::fs::read_to_string(directory.join("pic_programmer.kicad_pcb")).unwrap().contains("Edited in the next session"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_sheet_deleted_outside_is_named_and_restore_is_not_the_default_that_brings_it_back() {
    for before_the_autosave in [false, true] {
        let directory = copied_pic(&format!("deleted-{before_the_autosave}"));
        let sheet = directory.join("pic_sockets.kicad_sch");
        let library = directory.join("parts.kicad_sym");
        std::fs::write(&library, "(kicad_symbol_lib)").unwrap();
        assert!(LocalHistory::with_config(&directory, HistoryConfig::load()).mark_the_files_on_disk_as_saved("Earlier session"));
        let mut s = opened(&directory);
        if before_the_autosave {
            std::fs::remove_file(&sheet).unwrap();
            std::fs::remove_file(&library).unwrap();
        }
        retitle(&mut s, "Edited before the kill");
        assert!(s.run_autosave(&HistoryConfig::load()));
        std::mem::forget(s);
        if !before_the_autosave {
            std::fs::remove_file(&sheet).unwrap();
            std::fs::remove_file(&library).unwrap();
        }
        let (mut s, _) = asked_on_open(&directory);
        let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
        assert_eq!(shown.buttons, ["Keep Current Files", "Restore Auto-save"], "deleted before the auto-save: {before_the_autosave}, {:?}", shown.extra);
        let extra = shown.extra.unwrap();
        assert!(extra.contains("pic_sockets.kicad_sch\n      deleted") && extra.contains("parts.kicad_sym\n      deleted"), "{extra}");
        press_enter(&mut s);
        assert!(!sheet.exists() && !library.exists());
        let _ = std::fs::remove_dir_all(&directory);
    }
}

fn deleted_in_an_earlier_session(directory: &Path, gone: &[&str]) {
    for name in gone {
        std::fs::write(directory.join(name), name).unwrap();
    }
    let mut s = opened(directory);
    retitle(&mut s, "Session one");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    drop(s);
    for name in gone {
        std::fs::remove_file(directory.join(name)).unwrap();
    }
}

#[test]
fn a_file_deleted_in_an_earlier_session_is_neither_named_nor_restored() {
    let directory = copied_pic("deleted-earlier");
    let gone = ["a.kicad_sch", "b.kicad_sym", "c.kicad_dru"];
    deleted_in_an_earlier_session(&directory, &gone);
    let mut s = opened(&directory);
    retitle(&mut s, "Session two");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    std::fs::write(directory.join("b.kicad_sym"), "made again by someone else").unwrap();
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "an old deletion does not move the default: {:?}", shown.extra);
    assert!(gone.iter().all(|name| !shown.extra.as_deref().unwrap().contains(name)), "{:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Session two"));
    assert!(!directory.join("a.kicad_sch").exists() && !directory.join("c.kicad_dru").exists());
    assert_eq!(std::fs::read_to_string(directory.join("b.kicad_sym")).unwrap(), "made again by someone else");
    let (again, _) = asked_on_open(&directory);
    assert!(!again.confirm.is_open(), "a restore is not offered twice");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_restore_chosen_over_keep_brings_back_only_files_that_the_session_opened_with() {
    let directory = copied_pic("restore-over-keep");
    deleted_in_an_earlier_session(&directory, &["old.kicad_sch"]);
    let mut s = opened(&directory);
    retitle(&mut s, "Session two");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    std::fs::remove_file(directory.join("pic_sockets.kicad_sch")).unwrap();
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
    assert_eq!(shown.buttons, ["Keep Current Files", "Restore Auto-save"], "{:?}", shown.extra);
    let extra = shown.extra.unwrap();
    assert!(extra.contains("pic_sockets.kicad_sch") && !extra.contains("old.kicad_sch"), "{extra}");
    answer(&mut s, Reply::Yes);
    assert!(directory.join("pic_sockets.kicad_sch").is_file() && !directory.join("old.kicad_sch").exists());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_library_the_rules_and_the_project_file_changed_after_the_autosave_are_named() {
    let directory = copied_pic("changed-others");
    let others = ["parts.kicad_sym", "pic_programmer.kicad_dru", "pic_programmer.kicad_pro"];
    for name in &others[..2] {
        std::fs::write(directory.join(name), "(version 1)").unwrap();
    }
    let mut s = opened(&directory);
    retitle(&mut s, "Edited before the kill");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let changed: Vec<String> = others.iter().map(|name| written_outside(&directory, name, "pulled")).collect();
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
    assert_eq!(shown.buttons, ["Keep Current Files", "Restore Auto-save"], "{:?}", shown.extra);
    let extra = shown.extra.unwrap();
    for name in others {
        assert!(extra.contains(&format!("{name}\n      changed ")), "{name} is not named: {extra}");
    }
    press_enter(&mut s);
    assert!(others.iter().zip(changed).all(|(name, text)| std::fs::read_to_string(directory.join(name)).unwrap() == text));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_new_sheet_that_was_never_saved_is_not_taken_for_a_deleted_one() {
    let directory = copied_pic("never-saved");
    let mut s = opened(&directory);
    retitle(&mut s, "Edited before the kill");
    assert!(s.run_autosave(&HistoryConfig::load()));
    let mut manager = HistoryManager::new(LocalHistory::with_config(&directory, HistoryConfig::load()));
    let saver = |_: &Path, data: &mut Vec<HistoryFileData>| data.push(HistoryFileData { relative_path: "new.kicad_sch".to_owned(), content: b"(kicad_sch)".to_vec(), source_path: None, prettify: None });
    manager.register_saver(1, Box::new(saver), Default::default());
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    manager.wait_for_pending_save();
    retitle(&mut s, "Edited after the new sheet");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert!(directory.join("new.kicad_sch").is_file());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn files_whose_times_alone_moved_after_the_autosave_still_leave_the_work_offered() {
    let directory = copied_pic("touched");
    let mut s = opened(&directory);
    retitle(&mut s, "Edited before the sync");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let later = LocalHistory::with_config(&directory, HistoryConfig::load()).recovery_offer().unwrap().autosaved + std::time::Duration::from_secs(60);
    for file in [SCHEMATIC, BOARD, "pic_sockets.kicad_sch"] {
        std::fs::File::options().write(true).open(directory.join(file)).unwrap().set_modified(later).unwrap();
    }
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the bytes did not change, so the work is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Edited before the sync"));
    let _ = std::fs::remove_dir_all(&directory);
}

fn opened_file(file: &Path) -> State {
    let mut s = State::blank();
    s.install(open::open(file, s.look(), Some(Arc::new(|| {}))).unwrap());
    s.set_view(View::Schematic);
    s
}

fn history_git(directory: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").arg("--git-dir").arg(directory.join(".history/.git")).args(args).current_dir(directory).output().unwrap();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[test]
fn the_documents_as_opened_go_into_the_history_store_at_the_open_without_a_commit() {
    let directory = copied_pic("stored-at-open");
    let as_found = schematic(&directory);
    drop(opened(&directory));
    let blob = history_git(&directory, &["hash-object", "--no-filters", SCHEMATIC]).unwrap();
    assert_eq!(history_git(&directory, &["cat-file", "blob", &blob]).as_deref(), Some(as_found.trim()), "the store holds the sheet as the open found it");
    assert_eq!(history_git(&directory, &["rev-parse", "--verify", "-q", "HEAD"]), None, "an open commits nothing");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_crash_between_the_writes_of_a_save_keeps_what_was_written_and_offers_the_rest() {
    let directory = copied_pic("mid-save");
    let mut s = opened(&directory);
    retitle(&mut s, "An earlier save, so that the first-save backup is taken");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    retitle(&mut s, "Sheet before the save");
    board_retitled(&mut s, "Board not yet written");
    assert!(s.run_autosave(&HistoryConfig::load()));
    retitle(&mut s, "Sheet the save wrote");
    let board = directory.join("pic_programmer.kicad_pcb");
    let writable = std::fs::metadata(&board).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&board, read_only).unwrap();
    assert!(!s.save_now());
    assert!(schematic(&directory).contains("Sheet the save wrote"));
    s.finish_autosave_for_test();
    std::mem::forget(s);
    std::fs::set_permissions(&board, writable).unwrap();
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the board that the save did not reach is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Sheet the save wrote"));
    let restored = std::fs::read_to_string(&board).unwrap();
    assert!(restored.contains("Board not yet written"), "{:?}", restored.lines().filter(|line| line.contains("title") || line.contains("Board")).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_save_of_the_rules_alone_is_a_saved_state_and_not_a_change_from_outside() {
    let directory = copied_pic("rules-save");
    std::fs::write(directory.join("pic_programmer.kicad_dru"), "(version 1)\n").unwrap();
    let mut s = opened(&directory);
    retitle(&mut s, "Saved by hand");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    let rules = "(version 1)\n(rule \"wider\"\n  (constraint clearance (min 0.3mm)))\n";
    let call = kelvin_engine::core::Call { command: "drc_rules.set".into(), args: serde_json::json!({ "text": rules }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    s.save_now();
    s.finish_autosave_for_test();
    retitle(&mut s, "Edited after the rules save");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Edited after the rules save"));
    assert!(std::fs::read_to_string(directory.join("pic_programmer.kicad_dru")).unwrap().contains("wider"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_library_save_marks_the_library_and_keeps_the_unsaved_sheet_offered() {
    let directory = copied_pic("library-save");
    let library = directory.join("parts.kicad_sym");
    std::fs::write(&library, "(version one)").unwrap();
    let mut s = opened(&directory);
    retitle(&mut s, "Not yet saved");
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::fs::write(&library, "(saved by the library editor)").unwrap();
    s.autosave_saved(std::slice::from_ref(&library));
    s.finish_autosave_for_test();
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the sheet that the library save did not write is still offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Not yet saved"));
    assert_eq!(std::fs::read_to_string(&library).unwrap(), "(saved by the library editor)");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_save_by_another_project_of_the_folder_is_not_marked_over_with_older_bytes_nor_undone() {
    let directory = copied_pic("two-projects");
    std::fs::copy(directory.join(SCHEMATIC), directory.join("b.kicad_sch")).unwrap();
    let project = std::fs::read_to_string(directory.join("pic_programmer.kicad_pro")).unwrap();
    std::fs::write(directory.join("b.kicad_pro"), project.replace("pic_programmer.kicad_sch", "b.kicad_sch").replace("pic_programmer.kicad_pro", "b.kicad_pro")).unwrap();
    let mut a = opened_file(&directory.join("pic_programmer.kicad_pro"));
    let mut b = opened_file(&directory.join("b.kicad_pro"));
    retitle(&mut a, "Saved in tab A");
    assert!(a.save_now());
    a.finish_autosave_for_test();
    let saved_by_a = schematic(&directory);
    retitle(&mut b, "Edited in tab B");
    assert!(b.run_autosave(&HistoryConfig::load()));
    std::mem::forget(a);
    std::mem::forget(b);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the work of tab B is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "the save of tab A is the session's own: {:?}", shown.extra);
    press_enter(&mut s);
    assert_eq!(schematic(&directory), saved_by_a, "a restore does not undo the save of the other tab");
    assert!(std::fs::read_to_string(directory.join("b.kicad_sch")).unwrap().contains("Edited in tab B"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_kill_in_the_same_second_as_the_save_still_offers_the_edit() {
    let directory = copied_pic("same-second");
    let mut s = opened(&directory);
    retitle(&mut s, "Saved by hand");
    assert!(s.save_now());
    s.finish_autosave_for_test();
    let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": "Edited at once" }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    assert!(s.run_autosave(&HistoryConfig::load()));
    std::mem::forget(s);
    let autosaved = LocalHistory::with_config(&directory, HistoryConfig::load()).recovery_offer().unwrap().autosaved;
    std::fs::File::options().write(true).open(directory.join(SCHEMATIC)).unwrap().set_modified(autosaved).unwrap();
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the edit is offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "the save of that second is not a change from outside: {:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Edited at once"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_file_that_is_unchecked_in_the_recovery_list_keeps_its_autosave_copy() {
    let source = Path::new(pic_path()).parent().unwrap();
    let directory = crate::test_ref::scratch("unchecked");
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let autosave = directory.join("_autosave-pic_programmer.kicad_sch");
    let mut text = std::fs::read_to_string(directory.join("pic_programmer.kicad_sch")).unwrap();
    text.push(' ');
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(&autosave, text).unwrap();
    let mut s = State::blank();
    s.check_autosave(&directory, |_, _| {});
    assert!(s.confirm.is_open());
    crate::shell::confirm::mark_rows(&mut s, Some(0), false);
    answer(&mut s, Reply::No);
    assert!(s.confirm.is_open(), "with no row checked the three actions do nothing");
    answer(&mut s, Reply::Cancel);
    assert!(autosave.exists(), "the unchecked file is left alone by the choices");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn cancel_open_ends_the_open_and_a_directory_without_autosave_files_opens_at_once() {
    let directory = crate::test_ref::scratch("cancel");
    let source = directory.join("a.kicad_sch");
    let autosave = directory.join("_autosave-a.kicad_sch");
    std::fs::write(&source, "old").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(&autosave, "new").unwrap();
    let mut s = State::blank();
    let ended = Rc::new(Cell::new(None));
    let seen = ended.clone();
    s.check_autosave(&directory, move |_, cancelled| seen.set(Some(cancelled)));
    answer(&mut s, Reply::Cancel);
    assert_eq!((ended.get(), autosave.exists(), std::fs::read_to_string(&source).unwrap()), (Some(true), true, "old".to_owned()));
    std::fs::remove_file(&autosave).unwrap();
    let seen = ended.clone();
    s.check_autosave(&directory, move |_, cancelled| seen.set(Some(cancelled)));
    assert!(!s.confirm.is_open());
    assert_eq!(ended.get(), Some(false));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "release: frame must not read settings file"]
fn the_frame_reads_no_settings_file_and_the_refresh_runs_beside_it() {
    let directory = copied_pic("settings-off-frame");
    let mut s = opened(&directory);
    s.waker = Some(Arc::new(|| {}));
    let here = std::thread::current().id();
    SETTINGS_READ_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": "Edited" }) };
    s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    s.autosave_tick(0.0);
    s.autosave_tick(1.0);
    s.finish_autosave_for_test();
    assert!(s.save_now());
    s.finish_autosave_for_test();
    let reads = || SETTINGS_READ_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    assert!(!reads().contains(&here), "a tick and a save read the settings file on the frame");
    let started = std::time::Instant::now();
    while !reads().iter().any(|thread| *thread != here) {
        s.autosave_tick(100.0 + started.elapsed().as_secs_f64());
        assert!(started.elapsed().as_secs() < 20, "the refresh never ran");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!reads().contains(&here), "the refresh ran on the frame");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_search_for_a_crash_runs_beside_the_frame_and_the_newest_request_wins() {
    let directory = copied_pic("check-beside-the-frame");
    let mut s = State::blank();
    s.waker = Some(Arc::new(|| {}));
    let (first, second) = (Rc::new(Cell::new(None)), Rc::new(Cell::new(None)));
    let (a, b) = (first.clone(), second.clone());
    s.check_autosave(&directory, move |_, cancelled| a.set(Some(cancelled)));
    assert!(first.get().is_none(), "nothing ran on the frame");
    s.check_autosave(&directory, move |_, cancelled| b.set(Some(cancelled)));
    let started = std::time::Instant::now();
    while second.get().is_none() {
        s.autosave_tick(0.0);
        assert!(started.elapsed().as_secs() < 20, "the search did not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!((first.get(), second.get()), (None, Some(false)), "an older request is dropped");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_autosave_that_fails_says_so_once_until_one_succeeds() {
    let directory = copied_pic("autosave-fails");
    let mut s = opened(&directory);
    let failing = |s: &mut State, written: bool| {
        s.autosave.writing = Some(s.autosave.history().queue(move || written));
        s.autosave.writing_for_tick = true;
        let started = std::time::Instant::now();
        while s.autosave.writing.is_some() || s.autosave.failed {
            s.autosave_tick(0.0);
            assert!(started.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let before = s.ui.next_toast;
    let told = |s: &State| s.ui.next_toast - before;
    failing(&mut s, false);
    assert_eq!(told(&s), 1);
    let save = if cfg!(target_os = "macos") { "\u{2318}S" } else { "Ctrl+S" };
    let detail = format!("{}", s.ui.toasts.last().unwrap().detail);
    assert!(detail.contains(&format!("Save with {save} ")), "{detail}");
    failing(&mut s, false);
    assert_eq!(told(&s), 1, "the second failure of a run says nothing new");
    failing(&mut s, true);
    failing(&mut s, false);
    assert_eq!(told(&s), 2, "a failure after a success says so again");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_failed_timed_autosave_is_written_one_interval_later_without_another_edit() {
    let directory = copied_pic("autosave-retry");
    let mut s = opened(&directory);
    let mut config = HistoryConfig::load();
    config.enabled = false;
    config.backup_enabled = true;
    let copy = directory.join("_autosave-pic_programmer.kicad_sch");
    std::fs::create_dir_all(copy.join("in the way")).unwrap();
    retitle(&mut s, "kept after the retry");
    let tick = |s: &mut State, now: f64| {
        s.autosave.settings = Some(Loaded { config: config.clone(), interval: 10 });
        s.autosave.read_at = now;
        s.autosave_tick(now);
        s.finish_autosave_for_test();
    };
    tick(&mut s, 0.0);
    tick(&mut s, 11.0);
    tick(&mut s, 12.0);
    assert!(s.ui.toasts.iter().any(|toast| toast.title == "Autosave failed"), "the first write failed");
    std::fs::remove_dir_all(&copy).unwrap();
    for now in [13.0, 21.0, 24.0] {
        tick(&mut s, now);
    }
    assert!(std::fs::read_to_string(&copy).is_ok_and(|text| text.contains("kept after the retry")), "the recovery copy is written by a later tick");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_edit_that_autosave_does_not_cover_is_not_reported_as_a_failed_autosave() {
    let directory = copied_pic("autosave-footprint-only");
    let mut s = opened(&directory);
    let footprint = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid.to_string();
    s.engine_apply(kelvin_engine::core::Call { command: "footprint.load_from_board".into(), args: serde_json::json!({ "footprint": footprint }) }).unwrap();
    assert!(!s.engine.as_ref().unwrap().modified().is_empty());
    let before = s.ui.next_toast;
    let started = std::time::Instant::now();
    s.autosave.due = Some(0.0);
    loop {
        s.autosave_tick(1.0);
        if s.autosave.due.is_none() && s.autosave.writing.is_none() && !s.autosave.failed {
            break;
        }
        assert!(started.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    s.autosave_tick(1.0);
    assert_eq!(s.ui.next_toast, before, "{:?}", s.ui.toasts.last().map(|toast| toast.title.to_string()));
    let _ = std::fs::remove_dir_all(&directory);
}

fn newer_autosave_after_the_save(enabled: bool) -> (bool, bool) {
    let directory = copied_pic(if enabled { "late-on" } else { "late-off" });
    let mut s = opened(&directory);
    s.waker = Some(Arc::new(|| {}));
    s.engine.as_mut().unwrap().backup_before_first_save().unwrap();
    let mut config = HistoryConfig::load();
    config.enabled = enabled;
    s.autosave.settings = Some(Loaded { config: config.clone(), interval: 1 });
    retitle(&mut s, "saved state");
    s.autosave.writer().queue(|| std::thread::sleep(std::time::Duration::from_millis(1500)));
    assert!(s.save_in_background_for_test());
    retitle(&mut s, "newer than the save");
    s.autosave_tick(0.0);
    s.autosave_tick(5.0);
    s.finish_autosave_for_test();
    s.finish_saving();
    s.finish_autosave_for_test();
    let saved = std::fs::metadata(directory.join(SCHEMATIC)).unwrap().modified().unwrap();
    let file = std::fs::read_dir(&directory).unwrap().filter_map(Result::ok).any(|e| e.file_name().to_string_lossy().starts_with("_autosave-pic_programmer.kicad_sch") && e.metadata().unwrap().modified().unwrap() > saved);
    let offer = LocalHistory::with_config(&directory, config).recovery_offer().is_some();
    let _ = std::fs::remove_dir_all(&directory);
    (file, offer)
}

#[test]
fn the_autosave_of_edits_made_after_ctrl_s_survives_the_save_that_ends_after_it() {
    assert!(newer_autosave_after_the_save(false).0, "with the history off the autosave file stays and is newer than the saved file, so recovery sees it");
    assert!(newer_autosave_after_the_save(true).1, "with the history on the newer edit is offered for recovery");
}

#[test]
fn an_edit_that_reaches_the_revision_of_the_last_autosave_is_autosaved_after_a_reload() {
    let directory = copied_pic("reload-revision");
    let mut s = opened(&directory);
    let tick = |s: &mut State, now: f64| {
        s.autosave.settings = Some(Loaded { config: HistoryConfig::load(), interval: 1 });
        retitle(s, "an edit");
        s.autosave_tick(now);
        s.autosave_tick(now + 5.0);
        let wrote = s.autosave.writing.is_some();
        s.finish_autosave_for_test();
        wrote
    };
    assert!(tick(&mut s, 0.0));
    s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
    assert!(tick(&mut s, 10.0), "the same revision number of the reloaded project is not taken as done");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_poisoned_engine_never_replaces_the_recovery_copy() {
    let label = "a_poisoned_engine_never_replaces_the_recovery_copy";
    let directory = copied_pic("poisoned-recovery");
    let mut s = opened(&directory);
    retitle(&mut s, "The last good recovery copy");
    let config = HistoryConfig::from_settings(true, 1, 0, directory.join("settings"));
    assert!(s.run_autosave(&config), "{label}");
    let autosave = directory.join("_autosave-pic_programmer.kicad_sch");
    let kept = std::fs::read(&autosave).unwrap();
    assert!(!kept.is_empty(), "{label}");
    s.engine.as_mut().unwrap().poison("test: the design may be damaged".into());
    retitle(&mut s, "An edit made after the failure");
    assert!(!s.run_autosave(&config), "{label}: no new recovery copy is written");
    assert!(!s.autosave_tick(1.0e9), "{label}");
    s.finish_autosave_for_test();
    assert_eq!(std::fs::read(&autosave).unwrap(), kept, "{label}");
    let _ = std::fs::remove_dir_all(&directory);
}

mod refused_mark;
