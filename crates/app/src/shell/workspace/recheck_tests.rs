use std::path::PathBuf;

use kelvin_engine::core::Call;
use serde_json::json;

use super::*;
use crate::shell::confirm::{self, Reply};
use crate::shell::open;

fn copy_demo(name: &str, tag: &str) -> PathBuf {
    let source = crate::test_ref::reference("kicad/demos").join(name);
    let copy = crate::test_ref::scratch(&format!("critic-recheck-{tag}-{name}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
    }
    open::project_file(&copy).unwrap()
}

fn open_here(s: &mut State, file: &std::path::Path) {
    s.install(open::open(file, s.look(), None).unwrap());
}

fn answer(s: &mut State, index: usize) {
    let stamp = s.workspace.tabs[index].parked.as_deref().unwrap().work_stamp();
    s.workspace.tabs[index].resolved = Some(stamp);
}

fn toasts(s: &State) -> Vec<String> {
    s.ui.toasts.iter().map(|toast| format!("{} | {}", toast.title, toast.detail)).collect()
}

fn set_field(s: &mut State, reference: &str, field: &str, value: &str) {
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": reference, "field": field, "value": value }] }) });
}

fn fp_dnp(s: &State, reference: &str) -> bool {
    s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|fp| fp.reference() == reference).unwrap().is_dnp()
}

fn shared_pair(tag: &str) -> (State, PathBuf, PathBuf) {
    let root = crate::test_ref::scratch(&format!("critic-recheck-shared-{tag}"));
    let (a, b) = (root.join("A"), root.join("B"));
    for dir in [&a, &b] {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
        for entry in std::fs::read_dir(crate::test_ref::reference("kicad/demos/complex_hierarchy")).unwrap().flatten() {
            if entry.path().is_file() {
                std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
            }
        }
    }
    std::fs::remove_file(b.join("ampli_ht.kicad_sch")).unwrap();
    let top = b.join("complex_hierarchy.kicad_sch");
    let text = std::fs::read_to_string(&top).unwrap().replace("(property \"Sheetfile\" \"ampli_ht.kicad_sch\"", "(property \"Sheetfile\" \"../A/ampli_ht.kicad_sch\"");
    std::fs::write(&top, text).unwrap();
    let mut s = State::blank();
    open_here(&mut s, &a.join("complex_hierarchy.kicad_pro"));
    park_and_add(&mut s);
    open_here(&mut s, &b.join("complex_hierarchy.kicad_pro"));
    poll(&mut s, 0.0);
    (s, a, b)
}

#[test]
fn recheck_b2_cancel_in_save_changes_then_save_does_not_overwrite_silently() {
    let (mut s, a, _b) = shared_pair("cancel");
    set_field(&mut s, "C201", "Value", "from-B");
    assert!(activate(&mut s, 0));
    set_field(&mut s, "C201", "Value", "from-A");
    assert!(s.save_now());
    poll(&mut s, 1.0);
    assert!(activate(&mut s, 1));
    poll(&mut s, 2.0);
    confirm::answer(&mut s, Reply::Yes);
    confirm::answer(&mut s, Reply::Cancel);
    poll(&mut s, 3.0);
    while s.confirm.is_open() {
        confirm::answer(&mut s, Reply::No);
    }
    let _saved = s.save_now();
    let disk = std::fs::read_to_string(a.join("ampli_ht.kicad_sch")).unwrap();
    assert!(s.confirm.is_open() || disk.contains("from-A"), "after Reload then Cancel, B's save asks before it writes over A's change");
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

#[test]
fn recheck_b2_cancel_with_only_board_work_then_edit_the_sheet_and_save() {
    let (mut s, a, _b) = shared_pair("cancel2");
    let id = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    s.engine_call(Call { command: "item.delete".into(), args: json!({ "ids": [id.to_string()] }) });
    assert!(activate(&mut s, 0));
    set_field(&mut s, "C201", "Value", "from-A");
    assert!(s.save_now());
    poll(&mut s, 1.0);
    assert!(activate(&mut s, 1));
    poll(&mut s, 2.0);
    confirm::answer(&mut s, Reply::Yes);
    confirm::answer(&mut s, Reply::Cancel);
    poll(&mut s, 3.0);
    set_field(&mut s, "C202", "Value", "from-B-later");
    let _saved = s.save_now();
    let disk = std::fs::read_to_string(a.join("ampli_ht.kicad_sch")).unwrap();
    assert!(s.confirm.is_open() || disk.contains("from-A"), "after Reload then Cancel, B's stale copy of the sheet is written over A's saved change without a question");
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

fn shared_two(tag: &str) -> (State, PathBuf, PathBuf) {
    let root = crate::test_ref::scratch(&format!("critic-recheck-two-{tag}"));
    let (a, b) = (root.join("A"), root.join("B"));
    let source = crate::test_ref::reference("kicad/demos/kit-dev-coldfire-xilinx_5213");
    for dir in [&a, &b] {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
        for entry in std::fs::read_dir(&source).unwrap().flatten() {
            if entry.path().is_file() {
                std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
            }
        }
    }
    let top = b.join("kit-dev-coldfire-xilinx_5213.kicad_sch");
    let mut text = std::fs::read_to_string(&top).unwrap();
    for sheet in ["in_out_conn.kicad_sch", "xilinx.kicad_sch"] {
        std::fs::remove_file(b.join(sheet)).unwrap();
        text = text.replace(&format!("(property \"Sheetfile\" \"{sheet}\""), &format!("(property \"Sheetfile\" \"../A/{sheet}\""));
    }
    std::fs::write(&top, text).unwrap();
    let mut s = State::blank();
    open_here(&mut s, &a.join("kit-dev-coldfire-xilinx_5213.kicad_pro"));
    park_and_add(&mut s);
    open_here(&mut s, &b.join("kit-dev-coldfire-xilinx_5213.kicad_pro"));
    poll(&mut s, 0.0);
    (s, a, b)
}

#[test]
fn recheck_b2_two_sheets_shared() {
    let (mut s, a, _b) = shared_two("two");
    set_field(&mut s, "R304", "Value", "from-B");
    assert!(activate(&mut s, 0));
    set_field(&mut s, "MCU_PORT201", "Value", "from-A1");
    set_field(&mut s, "R304", "Value", "from-A2");
    assert!(s.save_now());
    poll(&mut s, 1.0);
    assert!(activate(&mut s, 1));
    poll(&mut s, 2.0);
    let question = confirm::shown_texts(&s).unwrap();
    let over: Vec<String> = shared::unsaved(&s).iter().filter(|file| s.workspace.tabs[1].changed.iter().any(|changed| &changed.file == *file)).map(|file| file.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(over.len(), 1, "B's unsaved sheet is one of the two that A saved");
    assert!(question.message.contains(&format!("saving {} there", over[0])), "the question names the sheet whose save writes over A's change: {}", question.message);
    assert!(question.title.starts_with("2 files"), "{}", question.title);
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}


#[test]
fn recheck_i3_legacy_footprint_id_hides_a_real_dnp_change() {
    let mut s = State::blank();
    open_here(&mut s, &copy_demo("pic_programmer", "legacy"));
    let r1 = s.doc.components.iter().find(|component| component.reference == "R1").unwrap().symbols[0].id;
    s.engine_call(Call { command: "item.set_attribute".into(), args: json!({ "ids": [r1.to_string()], "attribute": "dnp", "value": true }) });
    s.engine_call(Call { command: sync::COMMAND.into(), args: json!({}) });
    assert!(fp_dnp(&s, "R1"), "the board's R1 took Do not place from its symbol");
    let item = s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|fp| fp.reference() == "R1").unwrap().fpid.item.clone();
    set_field(&mut s, "R1", "Footprint", &item);
    s.engine_call(Call { command: "item.set_attribute".into(), args: json!({ "ids": [r1.to_string()], "attribute": "dnp", "value": false }) });
    let options = json!({ "replace_footprints": false });
    let answer = s.engine.as_ref().unwrap().update_check().run(&options).unwrap();
    let checked = sync::changes_of(&answer);
    let before = fp_dnp(&s, "R1");
    s.engine_call(Call { command: sync::COMMAND.into(), args: options.clone() });
    let after = fp_dnp(&s, "R1");
    let shown_rows: usize = checked.changes.iter().filter(|c| !matches!(c.kind, sync::Kind::Refused | sync::Kind::Warning)).map(sync::Change::count).sum();
    assert!(before == after || shown_rows > 0, "the badge hid a real Do-not-place change: the update removes R1's DNP, yet the check shows nothing pending");
}

#[test]
#[ignore = "release: 33 s: release run; locked footprint under defaults settles with no self-cancelling Remove DNP row so paste goes through"]
fn recheck_i3_locked_footprint_under_default_options_settles_and_paste_goes_through() {
    let mut s = State::blank();
    open_here(&mut s, &copy_demo("video", "lockcycle"));
    s.set_view(View::Board);
    sync::poll(&mut s, 0.0);
    set_field(&mut s, "P1", "Footprint", "Connector_PinHeader_2.54mm:PinHeader_1x03_P2.54mm_Vertical");
    for t in [1.0, 2.0, 3.0] {
        sync::poll(&mut s, t);
    }
    sync::apply(&mut s);
    for t in [4.0, 5.0, 6.0] {
        sync::poll(&mut s, t);
    }
    let _before = fp_dnp(&s, "P1");
    s.engine_call(Call { command: sync::COMMAND.into(), args: json!({}) });
    s.ui.view = View::Schematic;
    s.workspace.circuit = None;
    let page = s.engine.as_ref().unwrap().design().schematic().screens[0].file.to_string_lossy().into_owned();
    let _result = s.engine.as_mut().unwrap().apply_batch(&[Call { command: "circuit.paste".into(), args: json!({ "document": page, "schematic": "" }) }]);
    let changes: Vec<String> = s.sync.changes.iter().map(sync::Change::shown).collect();
    assert!(!changes.iter().any(|row| row.starts_with("Remove P1 'Do not place'")), "the badge offers a Remove-DNP row that the update undoes at once: {changes:?}");
}

#[test]
fn recheck_i1_agent_edit_while_the_project_is_still_opening() {
    let mut s = State::blank();
    open_here(&mut s, &copy_demo("pic_programmer", "early"));
    s.set_view(View::Schematic);
    set_field(&mut s, "R1", "Value", "critic-early");
    sync::poll(&mut s, 0.0);
    s.set_view(View::Board);
    for t in [1.0, 2.0, 3.0, 4.0] {
        sync::poll(&mut s, t);
    }
    assert_eq!(sync::pending(&s), 1, "an edit made before the first poll is counted too");
}

#[test]
fn a_quit_refused_because_this_tab_is_busy_says_why() {
    let mut s = State::blank();
    open_here(&mut s, &copy_demo("pic_programmer", "quitwhy"));
    set_field(&mut s, "R1", "Value", "unsaved");
    park_and_add(&mut s);
    open_here(&mut s, &copy_demo("video", "quitwhy"));
    s.workspace.tabs[1].asked = true;
    s.workspace.tabs[1].resolved = Some(Resolved { project: 0, jobset: 0 });
    confirm::show(&mut s, confirm::Dialog::new("Busy", "A question", |_: &mut State, _| {}));
    ask_next(&mut s, Box::new(|_: &mut State| panic!("Kelvin quit with an unsaved tab")));
    let last = toasts(&s).last().cloned().unwrap_or_default();
    assert!(last.starts_with("Kelvin did not quit") && last.contains("pic_programmer") && last.contains("dialog is open"), "{last}");
}

#[test]
fn recheck_i2_bom_of_two_projects_in_one_folder_placed_value() {
    let first = copy_demo("ecc83", "bomfolder");
    let second = first.with_file_name("ecc83-pp_v2.kicad_pro");
    let sheet = second.with_extension("kicad_sch");
    let text = std::fs::read_to_string(&sheet).unwrap();
    let placed = text.find("(lib_id ").unwrap();
    let at = placed + text[placed..].find("(property \"Value\" \"").unwrap() + "(property \"Value\" \"".len();
    std::fs::write(&sheet, format!("{}critic-{}", &text[..at], &text[at..])).unwrap();
    let mut s = State::blank();
    open_here(&mut s, &first);
    bom::toggle(&mut s);
    poll(&mut s, 0.0);
    let first_shown: Vec<String> = s.workspace.bom.lines().iter().map(|line| format!("{line:?}")).collect();
    park_and_add(&mut s);
    open_here(&mut s, &second);
    poll(&mut s, 1.0);
    let shown: Vec<String> = s.workspace.bom.lines().iter().map(|line| format!("{line:?}")).collect();
    eprintln!("CRITIC i2: first {} lines critic {}; second {} lines critic {}", first_shown.len(), first_shown.iter().any(|l| l.contains("critic-")), shown.len(), shown.iter().any(|line| line.contains("critic-")));
    assert!(!first_shown.iter().any(|l| l.contains("critic-")));
    assert!(shown.iter().any(|line| line.contains("critic-")), "{shown:?}");
    assert!(activate(&mut s, 0));
    poll(&mut s, 2.0);
    let back: Vec<String> = s.workspace.bom.lines().iter().map(|line| format!("{line:?}")).collect();
    eprintln!("CRITIC i2 back: critic {}", back.iter().any(|l| l.contains("critic-")));
    assert!(!back.iter().any(|l| l.contains("critic-")), "back on the first tab, its own BOM again");
}

#[test]
fn a_forced_shutdown_installs_nothing_while_a_parked_tab_has_unsaved_work_that_was_only_asked_about() {
    let dirty_beside_a_clean_tab = |tag: &str| {
        let mut s = State::blank();
        open_here(&mut s, &copy_demo("pic_programmer", tag));
        set_field(&mut s, "R1", "Value", "unsaved");
        park_and_add(&mut s);
        open_here(&mut s, &copy_demo("video", tag));
        s.updates.ready = Some(crate::update_notice::ready_for_tests("99.0.0"));
        s
    };
    let mut s = dirty_beside_a_clean_tab("parked-forced");
    s.workspace.tabs[0].asked = true;
    assert!(unresolved(&s), "a prompt that was shown and never answered does not settle the tab");
    crate::shell::leaving::left(&mut s, &mut rune::Tx::default());
    assert_eq!(crate::update_notice::installed(), Vec::new(), "the dirty parked tab keeps the update from installing");
    assert!(s.updates.ready.is_none(), "the update is spent, as with any forced shutdown");

    let mut s = dirty_beside_a_clean_tab("parked-answered");
    s.workspace.tabs[0].asked = true;
    answer(&mut s, 0);
    assert!(!unresolved(&s));
    crate::shell::leaving::left(&mut s, &mut rune::Tx::default());
    assert_eq!(crate::update_notice::installed().len(), 1, "once the user answered for every tab the update installs");
}

#[test]
fn a_cancelled_quit_forgets_what_it_asked_and_what_the_user_answered() {
    let mut s = State::blank();
    open_here(&mut s, &copy_demo("pic_programmer", "forget-quit"));
    park_and_add(&mut s);
    s.workspace.tabs[0].asked = true;
    answer(&mut s, 0);
    s.workspace.tabs[1].asked = true;
    crate::shell::leaving::cancel(&mut s);
    assert!(s.workspace.tabs.iter().all(|tab| !tab.asked && tab.resolved.is_none()), "a later quit starts again and an earlier discard does not count");
}

#[test]
fn an_edit_made_after_a_tab_was_answered_makes_it_unresolved_again_keeps_its_recovery_files_and_asks_again_before_the_quit_goes_on() {
    let mut s = State::blank();
    open_here(&mut s, &copy_demo("pic_programmer", "after-answer"));
    set_field(&mut s, "R1", "Value", "first");
    park_and_add(&mut s);
    open_here(&mut s, &copy_demo("video", "after-answer"));
    s.updates.ready = Some(crate::update_notice::ready_for_tests("99.0.0"));
    s.workspace.tabs[0].asked = true;
    answer(&mut s, 0);
    assert!(!unresolved(&s), "the answer covers the edits that were there when it was given");
    let parked = s.workspace.tabs[0].parked.as_deref_mut().unwrap();
    set_field(parked, "R2", "Value", "edited after the answer");
    assert!(unresolved(&s), "an edit after the answer is not covered by it");

    let quit = std::rc::Rc::new(std::cell::Cell::new(false));
    let went = quit.clone();
    s.workspace.tabs[1].asked = true;
    ask_next(&mut s, Box::new(move |_: &mut State| went.set(true)));
    assert!(!quit.get(), "the quit does not go on past a tab whose work changed after it was answered");
    assert!(s.workspace.tabs[0].resolved.is_none(), "the tab is asked again");

    crate::shell::leaving::left(&mut s, &mut rune::Tx::default());
    assert_eq!(crate::update_notice::installed(), Vec::new(), "the edit that nobody answered for keeps the update from installing");
}

fn recovery_copy_appears(directory: &std::path::Path) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(10) {
        if std::fs::read_dir(directory).unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("_autosave-")) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

#[test]
fn a_parked_tab_that_was_edited_after_its_answer_keeps_its_recovery_copy_when_kelvin_quits() {
    let project = copy_demo("pic_programmer", "recovery-parked");
    let directory = project.parent().unwrap().to_path_buf();
    let mut s = State::blank();
    open_here(&mut s, &project);
    s.autosave.as_files_for_tests();
    set_field(&mut s, "R1", "Value", "first");
    park_and_add(&mut s);
    open_here(&mut s, &copy_demo("video", "recovery-parked"));
    answer(&mut s, 0);
    set_field(s.workspace.tabs[0].parked.as_deref_mut().unwrap(), "R2", "Value", "edited after the answer");
    crate::shell::leaving::left(&mut s, &mut rune::Tx::default());
    assert!(recovery_copy_appears(&directory), "the edit that nobody answered for is kept as a recovery copy");
}

#[test]
fn an_edit_made_after_the_user_discarded_the_open_document_keeps_its_recovery_copy_when_kelvin_quits() {
    let project = copy_demo("pic_programmer", "recovery-open");
    let directory = project.parent().unwrap().to_path_buf();
    let mut s = State::blank();
    open_here(&mut s, &project);
    s.autosave.as_files_for_tests();
    set_field(&mut s, "R1", "Value", "discarded");
    s.workspace.ensure_first();
    let active = s.workspace.active;
    s.workspace.tabs[active].resolved = Some(s.work_stamp());
    set_field(&mut s, "R2", "Value", "edited after the answer");
    crate::shell::leaving::left(&mut s, &mut rune::Tx::default());
    assert!(recovery_copy_appears(&directory), "the edit that came after the discard is kept as a recovery copy");
}

#[test]
fn a_jobset_that_changed_after_its_answer_is_not_covered_by_it() {
    let mut s = State::blank();
    crate::project_manager::jobset::scene_unsaved(&mut s);
    s.manager.prompt = None;
    let answer = s.work_stamp();
    assert!(s.answered(Some(answer)), "the answer covers the jobset that was there");
    s.manager.editor.as_mut().unwrap().jobset.jobs.pop();
    assert!(!s.answered(Some(answer)), "a jobset that changed after the answer is asked about again");
    assert!(!s.answered(None), "no answer covers nothing");
}

#[test]
fn an_edit_made_while_the_question_is_open_is_not_covered_by_the_answer_to_it() {
    let mut s = State::blank();
    open_here(&mut s, &copy_demo("pic_programmer", "first-question"));
    set_field(&mut s, "R1", "Value", "unsaved");
    let quit = std::rc::Rc::new(std::cell::Cell::new(false));
    let went = quit.clone();
    ask_before_quit(&mut s, move |_: &mut State| went.set(true));
    assert!(confirm::shown_texts(&s).is_some(), "the project is asked");
    set_field(&mut s, "R2", "Value", "an agent edit made while the question is open");
    confirm::answer(&mut s, Reply::No);
    assert!(!quit.get(), "the answer was given for what the question showed, and the edit came after it");
    assert!(confirm::shown_texts(&s).is_some(), "the project is asked again");
}
