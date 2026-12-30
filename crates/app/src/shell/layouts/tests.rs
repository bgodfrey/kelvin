use std::collections::BTreeMap;

use super::changes::run;
use super::*;
use crate::shell::confirm::{self, Reply};
use crate::shell::{open, plot_board_tests::board_copy};
use kelvin_engine::core::{Call, DocId, Engine};

fn load(s: &mut State) {
    let path = s.pending.take().unwrap();
    s.install(open::open(&path, s.look(), None).unwrap());
    s.set_view(View::Board);
}

fn layout_of(dir: &Path) -> PathBuf {
    dir.join("pic_programmer.kicad_pro")
}

fn small_copy(tag: &str) -> (PathBuf, State, PathBuf) {
    let dir = crate::test_ref::scratch(tag);
    crate::shell::scene_dir::copy_files(crate::test_ref::reference("kicad/demos/ecc83"), &dir).unwrap();
    let project = dir.join("ecc83-pp.kicad_pro");
    let mut s = crate::shell::test_support::opened(&project);
    s.set_view(View::Board);
    (dir, s, project)
}

fn files_of(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir).unwrap().flatten()
        .filter(|entry| entry.path().is_file() && !entry.file_name().to_string_lossy().starts_with('~'))
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), fs::read(entry.path()).unwrap()))
        .collect()
}

#[test]
fn layouts_share_sheets_and_keep_boards_and_rules_separate() {
    let (dir, mut state, project) = small_copy("shared-layouts");
    let sheet = project.with_extension("kicad_sch");
    let before = fs::read(project.with_extension("kicad_pcb")).unwrap();
    let schematic = fs::read(&sheet).unwrap();
    let rules = project.with_extension("kicad_dru");
    fs::write(&rules, "(version 1)\n").unwrap();
    state.engine.as_ref().unwrap().accept_disk_changes();
    run(&mut state, Action::Duplicate, &project, "debug").unwrap();
    load(&mut state);
    let debug = dir.join("debug.kicad_pro");
    assert_eq!(state.pcb_layouts.len(), 2);
    assert!(kelvin_engine::project::lockfile::project_lock_files(&debug).contains(&sheet));
    assert!(!debug.with_extension("kicad_sch").exists());
    assert_eq!(fs::read(debug.with_extension("kicad_dru")).unwrap(), fs::read(&rules).unwrap());
    assert_eq!(source(&state), Some((debug.as_path(), sheet.as_path())));
    state.engine.as_mut().unwrap().mark_unsaved(DocId::Board);
    assert!(state.save_now());
    run(&mut state, Action::Duplicate, &debug, "production").unwrap();
    load(&mut state);
    let reopened = Engine::open(&dir.join("production.kicad_pro")).unwrap();
    assert_eq!(reopened.project.unwrap().root_schematics, vec![sheet.clone()]);
    assert_eq!(fs::read(project.with_extension("kicad_pcb")).unwrap(), before);
    assert_eq!(fs::read(&sheet).unwrap(), schematic);
    state.engine.as_mut().unwrap().mark_unsaved(DocId::Screen(0));
    switch(&mut state, project.clone());
    assert!(state.confirm.is_open(), "unsaved work asks before a switch");
    confirm::answer(&mut state, Reply::Cancel);
    assert_eq!(source(&state).unwrap().0, dir.join("production.kicad_pro"));
    state.wait_for_the_history();
    drop(state);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_rename_or_delete_keeps_the_schematic_and_a_recoverable_board() {
    let (dir, mut s) = board_copy("manage-layout");
    let project = layout_of(&dir);
    let root = project.with_extension("kicad_sch");
    let original = fs::read(&root).unwrap();
    let board = fs::read(project.with_extension("kicad_pcb")).unwrap();
    assert!(run(&mut s, Action::Delete, &project, "").is_err(), "the only board cannot be deleted");
    let plan = compatible().then_some(&b"{ \"notes\": [] }"[..]);
    if let Some(plan) = plan {
        fs::write(project.with_extension("kicad_plan"), plan).unwrap();
        s.engine.as_ref().unwrap().accept_disk_changes();
    }
    run(&mut s, Action::Duplicate, &project, "Debug").unwrap();
    load(&mut s);
    let debug = dir.join("Debug.kicad_pro");
    let next = dir.join("Rev.2.kicad_pro");
    run(&mut s, Action::Rename, &debug, "Rev.2").unwrap();
    load(&mut s);
    assert!(!debug.exists() && !debug.with_extension("kicad_plan").exists());
    assert_eq!(fs::read(next.with_extension("kicad_pcb")).unwrap(), board);
    assert_eq!(fs::read(next.with_extension("kicad_plan")).ok().as_deref(), plan);
    assert_eq!(source(&s), Some((next.as_path(), root.as_path())));
    super::menu::choose(&mut s, &Choose::Manage);
    confirm::pick_list_row(&mut s, 0);
    confirm::answer(&mut s, Reply::No);
    confirm::answer(&mut s, Reply::Yes);
    assert!(!project.with_extension("kicad_pcb").exists());
    assert!(project.is_file(), "the project file of the schematic stays");
    assert_eq!(fs::read(&root).unwrap(), original);
    assert!(fs::read_dir(dir.join(RECOVERY_FOLDER)).unwrap().flatten()
        .any(|entry| fs::read(entry.path().join("pic_programmer.kicad_pcb")).ok().as_ref() == Some(&board)));
    assert_eq!(siblings(&s), vec![next]);
    s.wait_for_the_history();
    drop(s);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_rename_of_a_board_with_unsaved_edits_saves_them_into_the_renamed_board() {
    let (dir, mut s, project) = small_copy("layout-rename-unsaved");
    run(&mut s, Action::Duplicate, &project, "Debug").unwrap();
    load(&mut s);
    let engine = s.engine.as_mut().unwrap();
    let id = engine.design().pcb().footprints[0].uuid;
    let call = Call { command: "item.move".into(), args: serde_json::json!({ "ids": [id.to_string()], "dx": 2_540_000, "dy": 0 }) };
    engine.apply_batch(&[call]).unwrap();
    let moved = engine.design().pcb().footprints[0].pos;
    run(&mut s, Action::Rename, &dir.join("Debug.kicad_pro"), "Compact").unwrap();
    load(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().design().pcb().footprints[0].pos, moved);
    s.wait_for_the_history();
    drop(s);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_copy_that_fails_half_way_leaves_no_file_behind() {
    let (dir, mut s) = board_copy("layout-half-copy");
    let project = layout_of(&dir);
    fs::write(project.with_extension("kicad_prl"), "not json").unwrap();
    s.engine.as_ref().unwrap().accept_disk_changes();
    let before = files_of(&dir);
    assert!(run(&mut s, Action::Duplicate, &project, "Debug").is_err());
    assert_eq!(files_of(&dir), before);
    s.wait_for_the_history();
    drop(s);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_delete_that_fails_half_way_puts_every_file_back() {
    let (dir, mut s) = board_copy("layout-half-delete");
    let project = layout_of(&dir);
    run(&mut s, Action::Duplicate, &project, "Debug").unwrap();
    load(&mut s);
    switch(&mut s, project.clone());
    load(&mut s);
    fs::create_dir(dir.join("Debug.kicad_dru")).unwrap();
    let before = files_of(&dir);
    assert!(run(&mut s, Action::Delete, &dir.join("Debug.kicad_pro"), "").is_err());
    assert_eq!(files_of(&dir), before);
    s.wait_for_the_history();
    drop(s);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn layout_names_that_windows_or_another_file_would_refuse_are_refused() {
    let dir = crate::test_ref::scratch("layout-names");
    let project = dir.join("main.kicad_pro");
    fs::write(dir.join("Debug.kicad_pcb"), "").unwrap();
    for name in ["", "..", "a/b", "a:b", "CON", "com3.v2", "Lpt9 ", "Debug.", "debug", "DEBUG", "x.kicad_pro", &"n".repeat(101)] {
        assert!(changes::target(&project, name).is_err(), "{name:?}");
    }
    for name in ["Console", "Rev.2", "Платa", "debug 2"] {
        assert_eq!(changes::target(&project, name).unwrap(), dir.join(format!("{name}.kicad_pcb")));
    }
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_second_tab_on_the_folder_neither_offers_nor_drops_the_draft_of_the_first() {
    let (dir, mut s, project) = small_copy("layout-two-tabs");
    run(&mut s, Action::Duplicate, &project, "Debug").unwrap();
    load(&mut s);
    s.engine.as_mut().unwrap().mark_unsaved(DocId::Board);
    assert!(s.save_now());
    s.wait_for_the_history();
    let engine = s.engine.as_mut().unwrap();
    let id = engine.design().pcb().footprints[0].uuid;
    engine.apply_batch(&[Call { command: "item.move".into(), args: serde_json::json!({ "ids": [id.to_string()], "dx": 2_540_000, "dy": 0 }) }]).unwrap();
    let config = kelvin_engine::vcs::HistoryConfig::load();
    assert!(s.run_autosave(&config));
    s.wait_for_the_history();
    let history = kelvin_engine::vcs::LocalHistory::with_config(&dir, config);
    assert!(history.recovery_offer().is_some(), "the draft of the first tab");
    crate::shell::workspace::open_project(&mut s, project.clone(), false);
    let next = s.pending.take().unwrap();
    s.open_project(next, std::sync::Arc::new(|| {}));
    assert_eq!(s.confirm.asking(), None, "a live tab's draft is not a crash");
    s.install(open::open(&project, s.look(), None).unwrap());
    crate::shell::workspace::close_active(&mut s);
    assert!(history.recovery_offer().is_some(), "closing the second tab keeps the draft of the first");
    s.wait_for_the_history();
    drop(s);
    let _ = fs::remove_dir_all(dir);
}
