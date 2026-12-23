use std::path::PathBuf;

use kelvin_engine::core::Call;
use serde_json::json;

use super::*;
use crate::shell::open;

fn demo_copy(name: &str, tag: &str) -> PathBuf {
    let source = crate::test_ref::reference("kicad/demos").join(name);
    assert!(source.is_dir(), "{} is missing: KELVIN_REF must hold the KiCad demos", source.display());
    let copy = crate::test_ref::scratch(&format!("workspace-{tag}-{name}"));
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_file() {
            std::fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
    }
    open::project_file(&copy).unwrap()
}

fn open_here(s: &mut State, file: &std::path::Path) {
    s.install(open::open(file, s.look(), None).unwrap());
}

fn two_projects(tag: &str) -> (State, PathBuf, PathBuf) {
    let (first, second) = (demo_copy("pic_programmer", tag), demo_copy("ecc83", tag));
    let mut s = State::blank();
    open_here(&mut s, &first);
    park_and_add(&mut s);
    open_here(&mut s, &second);
    (s, first, second)
}

fn footprint_count(s: &State) -> usize {
    s.engine.as_ref().unwrap().design().pcb().footprints.len()
}

fn delete_first_footprint(s: &mut State) {
    let id = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    s.engine_call(Call { command: "item.delete".into(), args: json!({ "ids": [id.to_string()] }) });
}

fn recovery_copies(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("_autosave-"))
        .collect()
}

#[test]
fn each_tab_keeps_its_own_engine_undo_and_dirty_state() {
    let (mut s, first, second) = two_projects("own");
    assert_eq!(tabs(&s).len(), 2);
    assert_eq!(s.workspace.active(), 1);
    let ecc83 = footprint_count(&s);
    delete_first_footprint(&mut s);
    assert_eq!(footprint_count(&s), ecc83 - 1);
    assert!(s.unsaved_work());
    assert!(activate(&mut s, 0));
    assert_eq!(tab_of(&s, &first), Some(0));
    assert_eq!(tab_of(&s, &second), Some(1));
    let pic = footprint_count(&s);
    assert!(!s.unsaved_work(), "the edit in the other tab does not mark this project");
    assert!(!s.engine.as_ref().unwrap().can_undo(), "this tab has its own empty undo history");
    assert!(tabs(&s)[1].unsaved, "the parked tab still reports its unsaved edit");
    assert!(holds(&s), "a parked tab with an unsaved edit holds the quit");
    assert!(activate(&mut s, 1));
    assert_eq!(footprint_count(&s), ecc83 - 1, "switching back finds the edit in place, without a reload");
    s.run(super::super::keymap::Action::Undo);
    assert_eq!(footprint_count(&s), ecc83);
    assert!(activate(&mut s, 0));
    assert_eq!(footprint_count(&s), pic);
}

#[test]
fn closing_a_tab_with_unsaved_work_asks_and_a_clean_tab_closes_at_once() {
    let (mut s, _, second) = two_projects("close");
    delete_first_footprint(&mut s);
    close_tab(&mut s, 1);
    assert!(s.confirm.is_open(), "a dirty tab asks before it closes, as KiCad's close does");
    assert_eq!(tabs(&s).len(), 2);
    s.confirm = Default::default();
    close_tab(&mut s, 0);
    assert!(!s.confirm.is_open());
    assert_eq!(tabs(&s).len(), 1);
    assert_eq!(tab_of(&s, &second), Some(0));
    assert_eq!(s.workspace.active(), 0);
}

#[test]
fn a_quit_cancelled_on_a_later_tab_keeps_the_recovery_copy_of_an_earlier_discard() {
    use kelvin_engine::vcs::HistoryConfig;
    use std::cell::Cell;
    use std::rc::Rc;

    use super::super::confirm::{Reply, answer};

    let (mut s, first, second) = two_projects("quit-cancel");
    let first_dir = first.parent().unwrap().to_path_buf();
    let second_dir = second.parent().unwrap().to_path_buf();
    let copies_as_files = HistoryConfig::from_settings(true, 1, 0, first_dir.join("settings"));
    delete_first_footprint(&mut s);
    assert!(s.run_autosave(&copies_as_files), "the recovery copy of the second tab is written");
    assert!(activate(&mut s, 0));
    delete_first_footprint(&mut s);
    assert!(s.run_autosave(&copies_as_files), "the recovery copy of the first tab is written");
    assert!(!recovery_copies(&first_dir).is_empty() && !recovery_copies(&second_dir).is_empty(), "both tabs hold a recovery copy");
    assert!(activate(&mut s, 1));
    let quits = Rc::new(Cell::new(0));
    let ask_quit = |s: &mut State| {
        let counted = quits.clone();
        ask_before_quit(s, move |_| counted.set(counted.get() + 1));
    };
    ask_quit(&mut s);
    assert!(s.confirm.is_open(), "the quit asks about the active tab");
    answer(&mut s, Reply::No);
    assert!(s.confirm.is_open(), "the quit asks about the other tab");
    answer(&mut s, Reply::Cancel);
    assert_eq!(quits.get(), 0, "a cancelled quit does not quit");
    assert!(
        !recovery_copies(&first_dir).is_empty() && !recovery_copies(&second_dir).is_empty(),
        "the discarded tab keeps its recovery copy while the quit is cancelled"
    );
    ask_quit(&mut s);
    assert!(s.confirm.is_open() && quits.get() == 0, "the next quit asks again instead of taking the earlier answers as settled");
    answer(&mut s, Reply::Cancel);
    assert!(!recovery_copies(&first_dir).is_empty() && !recovery_copies(&second_dir).is_empty(), "the recovery copies survive the second cancel too");
    ask_quit(&mut s);
    answer(&mut s, Reply::No);
    answer(&mut s, Reply::No);
    assert_eq!(quits.get(), 1, "discarding both tabs lets the quit go ahead");
    s.close_autosave(false);
    left(&mut s);
    assert!(recovery_copies(&first_dir).is_empty() && recovery_copies(&second_dir).is_empty(), "the quit that goes ahead removes every recovery copy");
    let _ = std::fs::remove_dir_all(&first_dir);
    let _ = std::fs::remove_dir_all(&second_dir);
}

#[test]
fn a_schematic_change_offers_the_board_update_and_applies_it_as_one_undo_step() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "sync"));
    s.ui.view = View::Board;
    sync::poll(&mut s, 0.0);
    assert_eq!(sync::pending(&s), 0, "opening shows no badge: {:?}", s.sync.changes);
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": "4k7" }] }) });
    let depth = s.engine.as_ref().unwrap().undo_depth();
    assert!(sync::poll(&mut s, 1.0), "the first look after an edit waits for the edits to settle");
    assert_eq!(sync::pending(&s), 0);
    assert!(sync::poll(&mut s, 2.0));
    assert!(!sync::poll(&mut s, 3.0), "no second look without a new edit");
    assert!(sync::pending(&s) >= 1, "the value change reaches the board: {:?}", s.sync.changes);
    assert!(s.sync.changes.iter().any(|change| change.shown().contains("4k7")), "{:?}", s.sync.changes);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth, "the preview changes nothing");
    sync::apply(&mut s);
    let value = |s: &State| s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|f| f.reference() == "R1").unwrap().value().to_owned();
    assert_eq!(value(&s), "4k7");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth + 1, "the update is one undo step");
    sync::poll(&mut s, 4.0);
    sync::poll(&mut s, 5.0);
    assert_eq!(sync::pending(&s), 0);
    s.run(super::super::keymap::Action::Undo);
    assert_ne!(value(&s), "4k7");
}

#[test]
fn a_symbol_moved_to_another_sheet_is_named_and_the_promise_drops_placement_stays() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "moved"));
    s.set_view(View::Board);
    sync::poll(&mut s, 0.0);
    let design = s.engine.as_ref().unwrap().design();
    let schematic = design.schematic();
    let sheet = schematic.screens[schematic.hierarchy[0].screen].screen.items.iter().find_map(|item| match item {
        kelvin_engine::sch::screen::SchItem::Sheet(sheet) => Some(sheet.uuid),
        _ => None,
    });
    let r1 = s.doc.components.iter().find(|component| component.reference == "R1").unwrap().symbols[0].id;
    s.engine_call(Call { command: "item.move_to_sheet".into(), args: json!({ "ids": [r1.to_string()], "sheet": sheet.unwrap().to_string(), "dx": 0, "dy": 0 }) });
    sync::poll(&mut s, 1.0);
    sync::poll(&mut s, 2.0);
    let moved = s.sync.changes.iter().find(|change| change.kind == sync::Kind::Danger).expect("the move is listed apart");
    assert!(moved.shown().starts_with("R1 moved to sheet") && moved.shown().contains("unplaced and unrouted"), "{}", moved.shown());
    assert!(!sync::promise(&s).contains("Placement and routing stay"), "{}", sync::promise(&s));
}

fn shared_sheet(tag: &str) -> (State, PathBuf, PathBuf) {
    let root = crate::test_ref::scratch(&format!("workspace-shared-{tag}"));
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
    (s, root, a)
}

#[test]
fn a_save_of_a_sheet_that_another_tab_holds_asks_that_tab_before_it_writes() {
    let (mut s, root, a) = shared_sheet("save");
    assert!(s.ui.toasts.iter().any(|toast| toast.title == "Shared with another tab"), "opening says that the sheet is shared");
    assert!(activate(&mut s, 0));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "C201", "field": "Value", "value": "from-A" }] }) });
    assert!(s.save_now());
    let sheet = a.join("ampli_ht.kicad_sch");
    assert!(std::fs::read_to_string(&sheet).unwrap().contains("from-A"));
    assert!(activate(&mut s, 1));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R203", "field": "Value", "value": "from-B" }] }) });
    assert!(!s.save_now(), "B's save waits for an answer");
    assert!(s.confirm.is_open(), "B is told that A saved the sheet");
    assert!(!std::fs::read_to_string(&sheet).unwrap().contains("from-B"), "nothing was written over A's change");
    super::super::confirm::answer(&mut s, super::super::confirm::Reply::No);
    assert!(s.save_now(), "Keep this copy lets B save its version");
    let after = std::fs::read_to_string(&sheet).unwrap();
    assert!(after.contains("from-B") && !after.contains("from-A"), "the user chose B's copy");
    poll(&mut s, 1.0);
    assert!(activate(&mut s, 0));
    poll(&mut s, 2.0);
    assert!(s.confirm.is_open(), "A is told in turn");
    super::super::confirm::answer(&mut s, super::super::confirm::Reply::Yes);
    let reopened = s.pending.take().expect("Reload opens the project again");
    open_here(&mut s, &reopened);
    let netlist = s.engine.as_ref().unwrap().query("schematic.kicad_netlist", &json!({})).unwrap();
    assert!(netlist["text"].as_str().unwrap().contains("from-B"), "Reload takes B's version");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_open_dialog_stays_with_its_tab_and_applies_to_its_own_project() {
    let (mut s, _, _) = two_projects("dialog");
    assert!(activate(&mut s, 0));
    s.set_view(View::Board);
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": "4k7" }] }) });
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::UPDATE_PCB);
    assert!(s.palette.form.is_some());
    let pic_depth = s.engine.as_ref().unwrap().undo_depth();
    assert!(activate(&mut s, 1));
    assert!(s.palette.form.is_none(), "the dialog of the other tab is hidden");
    assert!(!s.ui.palette_open);
    let ecc83_depth = s.engine.as_ref().unwrap().undo_depth();
    crate::shell::palette::form::apply(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), ecc83_depth, "nothing applies to the shown project");
    assert!(activate(&mut s, 0));
    assert_eq!(s.palette.form.as_ref().map(|form| form.name), Some("board.update_from_schematic"), "the dialog shows again in its tab");
    assert!(s.ui.palette_open);
    crate::shell::palette::form::apply(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), pic_depth + 1, "its apply changes its own project");
}

#[test]
fn two_projects_of_one_folder_open_in_two_tabs() {
    let first = demo_copy("ecc83", "samefolder");
    let second = first.with_file_name("ecc83-pp_v2.kicad_pro");
    assert!(second.is_file());
    let mut s = State::blank();
    open_here(&mut s, &first);
    assert_eq!(tab_of(&s, &first), Some(0));
    assert_eq!(tab_of(&s, &second), None, "the other project of the folder is not this tab");
    assert_eq!(tab_of(&s, &first.with_extension("kicad_pcb")), Some(0), "the board of the open project shows its tab");
    assert!(open_project(&mut s, second.clone(), false));
    assert_eq!(tabs(&s).len(), 2, "ecc83-pp_v2 opens in a tab of its own");
    assert_eq!(s.workspace.active(), 1);
}

#[test]
fn a_quit_while_the_shown_tab_has_a_window_of_its_own_and_a_parked_tab_is_dirty_stops_with_the_bell() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "quit"));
    delete_first_footprint(&mut s);
    park_and_add(&mut s);
    open_here(&mut s, &demo_copy("ecc83", "quit"));
    s.open_image_converter();
    let rung = super::super::bell::RUNG.get();
    let quit = std::rc::Rc::new(std::cell::Cell::new(false));
    let ran = quit.clone();
    ask_before_quit(&mut s, move |_| ran.set(true));
    assert!(!quit.get(), "the quit waits for the parked tab's unsaved work");
    assert_eq!(super::super::bell::RUNG.get(), rung + 1, "the bell says why nothing happens");
    assert_eq!(s.workspace.active, 1, "the shown tab stays");
    assert!(s.workspace.tabs[0].parked.as_deref().is_some_and(State::unsaved_work), "the parked tab keeps its work");
    s.image_converter = None;
    let ran = quit.clone();
    ask_before_quit(&mut s, move |_| ran.set(true));
    assert!(!quit.get(), "the quit switches to the dirty parked tab and asks");
    assert_eq!(s.workspace.active, 0, "the dirty parked tab is shown");
}

#[test]
fn reload_after_a_shared_save_asks_before_it_drops_the_tabs_other_unsaved_work() {
    use super::super::confirm::{self, Reply};
    let (mut s, root, _) = shared_sheet("reload");
    let before = footprint_count(&s);
    delete_first_footprint(&mut s);
    assert!(activate(&mut s, 0));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "C201", "field": "Value", "value": "from-A" }] }) });
    assert!(s.save_now());
    poll(&mut s, 1.0);
    assert!(activate(&mut s, 1));
    poll(&mut s, 2.0);
    let shown = confirm::shown_texts(&s).expect("B is asked");
    assert!(shown.message.contains("unsaved changes to complex_hierarchy.kicad_pcb"), "{}", shown.message);
    assert_eq!(shown.default, Some(Reply::No), "Keep this copy is the default while the tab holds unsaved work");
    confirm::answer(&mut s, Reply::Yes);
    let save = confirm::shown_texts(&s).expect("Reload asks about the unsaved work first");
    assert_eq!(save.title, "Save Changes?");
    confirm::answer(&mut s, Reply::Yes);
    let reopened = s.pending.take().expect("Reload opens the project again after the save");
    open_here(&mut s, &reopened);
    assert_eq!(footprint_count(&s), before - 1, "the board edit was saved, not dropped");
    let netlist = s.engine.as_ref().unwrap().query("schematic.kicad_netlist", &json!({})).unwrap();
    assert!(netlist["text"].as_str().unwrap().contains("from-A"), "the reload takes A's sheet");
    let _ = std::fs::remove_dir_all(&root);
}

fn retitle_board_from_outside(project: &std::path::Path) {
    let mut outside = kelvin_engine::core::Engine::open(project).unwrap();
    outside.apply_batch(&[Call { command: "board.set_page_settings".into(), args: json!({ "title": "theirs" }) }]).unwrap();
    outside.save().unwrap();
}

fn retitle_board(s: &mut State, title: &str) {
    s.engine_call(Call { command: "board.set_page_settings".into(), args: json!({ "title": title }) });
}

#[test]
fn an_outside_change_to_the_board_is_offered_for_reload_and_blocks_a_silent_overwrite() {
    use super::super::confirm::{self, Reply};
    let project = demo_copy("pic_programmer", "outside");
    let board = project.with_extension("kicad_pcb");
    let mut s = State::blank();
    open_here(&mut s, &project);
    retitle_board_from_outside(&project);
    poll(&mut s, 2.0);
    let shown = confirm::shown_texts(&s).expect("the outside change is offered");
    assert_eq!(shown.title, "pic_programmer.kicad_pcb changed on disk");
    assert!(shown.message.contains("Another program saved pic_programmer.kicad_pcb"), "{}", shown.message);
    assert_eq!(shown.buttons, ["Reload", "Keep this copy"]);
    assert_eq!(shown.default, Some(Reply::Yes), "a clean tab defaults to Reload");
    assert_eq!(tabs(&s).len(), 1, "a one-tab window stays one project row");
    let rows = crate::shell::project_menu::rows(&s).into_iter().filter(|row| matches!(row, crate::shell::palette::menu::Row::Project(_))).count();
    assert_eq!(rows, 1, "the project menu lists one project");
    retitle_board(&mut s, "ours");
    let written_outside = std::fs::read(&board).unwrap();
    assert!(!s.save_now(), "the save waits for the answer");
    assert_eq!(std::fs::read(&board).unwrap(), written_outside, "nothing is overwritten");
    confirm::answer(&mut s, Reply::Yes);
    let ask_save = confirm::shown_texts(&s).expect("reload asks about the unsaved work first");
    assert_eq!(ask_save.title, "Save Changes?");
    confirm::answer(&mut s, Reply::No);
    let reopened = s.pending.take().expect("reload opens the project again");
    open_here(&mut s, &reopened);
    assert!(s.engine.as_ref().unwrap().design().render(kelvin_engine::core::DocId::Board).contains("(title \"theirs\")"), "reload loads the outside change");
    let _ = std::fs::remove_dir_all(project.parent().unwrap());
}

#[test]
fn keep_this_copy_lets_the_next_save_write_once() {
    use super::super::confirm::{self, Reply};
    let project = demo_copy("pic_programmer", "keep-copy");
    let board = project.with_extension("kicad_pcb");
    let mut s = State::blank();
    open_here(&mut s, &project);
    retitle_board_from_outside(&project);
    poll(&mut s, 2.0);
    let shown = confirm::shown_texts(&s).expect("the outside change is offered");
    assert_eq!(shown.title, "pic_programmer.kicad_pcb changed on disk");
    confirm::answer(&mut s, Reply::No);
    assert!(!s.confirm.is_open());
    retitle_board(&mut s, "ours");
    assert!(s.save_now(), "keep this copy lets the next save write");
    let written = std::fs::read(&board).unwrap();
    assert!(String::from_utf8_lossy(&written).contains("(title \"ours\")"), "the user's version is written");
    assert!(s.save_now());
    assert_eq!(std::fs::read(&board).unwrap(), written, "the next save writes nothing again");
    assert!(!s.confirm.is_open());
    let _ = std::fs::remove_dir_all(project.parent().unwrap());
}

#[test]
fn a_tab_with_a_running_fill_cannot_be_left() {
    let (mut s, _, _) = two_projects("fill-busy");
    assert!(activate(&mut s, 0));
    s.waker = Some(std::sync::Arc::new(|| {}));
    s.fill_all_zones();
    assert!(s.checks.fill.is_some(), "the fill runs in the active tab");
    assert!(!show(&mut s, 1));
    assert_eq!(s.workspace.active(), 0);
    let toast = s.ui.toasts.last().expect("the refusal is told");
    assert_eq!(toast.title, "Not now");
    assert_eq!(toast.detail, "A zone fill still runs in this tab. Try again when it ends.");
    s.cancel_zone_fill();
    s.finish_zone_fill_for_test();
}

#[test]
fn a_parked_jobset_holds_quit_and_a_failed_save_keeps_the_tab_and_edits() {
    use crate::project_manager::jobset;
    use crate::shell::confirm::{self, Reply, answer};

    let (mut s, _, second) = two_projects("jobset-quit");
    let file = second.with_file_name("release.kicad_jobset");
    jobset::create(&mut s, &file);
    jobset::add(&mut s, "pcb_drc");
    assert!(super::super::hud::unsaved(&s) && super::super::leaving::holds(&s));
    assert!(activate(&mut s, 0));
    assert!(!s.unsaved_work() && tabs(&s)[1].unsaved && holds(&s));
    ask_before_quit(&mut s, |_| panic!("quit without saving the jobset"));
    assert_eq!(s.workspace.active(), 1);
    assert_eq!(confirm::shown_texts(&s).unwrap().message, "Save changes to \"release.kicad_jobset\" before closing?");
    answer(&mut s, Reply::Cancel);
    let original = std::fs::read(&file).unwrap();
    s.manager.editor.as_mut().unwrap().path = file.parent().unwrap().to_owned();
    close_active(&mut s);
    answer(&mut s, Reply::Yes);
    assert_eq!(tabs(&s).len(), 2);
    assert!(s.unsaved_work());
    assert_eq!(std::fs::read(&file).unwrap(), original);
    s.manager.editor.as_mut().unwrap().path = file.clone();
    close_active(&mut s);
    answer(&mut s, Reply::Yes);
    assert_eq!(tabs(&s).len(), 1);
    let saved = kelvin_engine::jobs::jobset::Jobset::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(saved.jobs[0].job_type, "pcb_drc");
}

#[test]
fn saving_the_board_still_asks_about_the_jobset_before_replacement() {
    use crate::project_manager::jobset;
    use crate::shell::confirm::{self, Reply, answer};

    let (mut s, _, second) = two_projects("jobset-replace");
    let file = second.with_file_name("assembly.kicad_jobset");
    jobset::create(&mut s, &file);
    let original = std::fs::read(&file).unwrap();
    jobset::add(&mut s, "pcb_drc");
    delete_first_footprint(&mut s);
    s.before_leaving_the_project(|_| panic!("cancel must keep the project"));
    answer(&mut s, Reply::Yes);
    assert_eq!(confirm::shown_texts(&s).unwrap().message, "Save changes to \"assembly.kicad_jobset\" before closing?");
    answer(&mut s, Reply::Cancel);
    assert!(!s.unsaved_project() && s.unsaved_work());
    assert_eq!(s.manager.editor.as_ref().unwrap().jobset.jobs[0].job_type, "pcb_drc");
    close_active(&mut s);
    answer(&mut s, Reply::No);
    assert_eq!(tabs(&s).len(), 1);
    assert_eq!(std::fs::read(file).unwrap(), original);
}

mod agent;
