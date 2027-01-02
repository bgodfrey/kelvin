use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Call, DocId, Editor, Engine, TextKind};
use crate::pcb::plan::BoardPlan;

fn opened(name: &str) -> Option<(Engine, PathBuf)> {
    if !crate::backplane::compatible() {
        return None;
    }
    let dir = crate::test_ref::scratch(&format!("save-beside-{name}"));
    fs::write(dir.join("t.kicad_pro"), "{\"meta\":{\"filename\":\"t.kicad_pro\",\"version\":3}}").unwrap();
    fs::write(dir.join("t.kicad_pcb"), "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))").unwrap();
    fs::write(dir.join("t.kicad_sch"), "(kicad_sch (version 20260101) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"ffffffff-0000-4000-8000-000000000001\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))))").unwrap();
    fs::write(dir.join("t.kicad_plan"), plan("first").text_for(&dir.join("t.kicad_pcb")).unwrap().unwrap().1).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    engine.skip_first_save_backup();
    Some((engine, dir))
}

fn plan(note: &str) -> BoardPlan {
    BoardPlan::from_json(&json!({ "notes": [{ "id": "n-1", "at": [1, 2], "text": note }] })).unwrap()
}

fn set_plan(engine: &mut Engine, note: &str) {
    let plan = std::sync::Arc::new(plan(note));
    engine.design.swap_board_plan(plan);
    engine.modified.insert(DocId::Board);
}

fn lock(file: &Path, locked: bool) {
    let folder = file.with_extension("locked");
    if !folder.exists() {
        fs::create_dir(&folder).unwrap();
        let held = folder.join("held");
        if file.exists() { fs::rename(file, &held).unwrap() } else { fs::write(&held, "").unwrap() }
        symlink(&held, file).unwrap();
    }
    fs::set_permissions(&folder, fs::Permissions::from_mode(if locked { 0o555 } else { 0o755 })).unwrap();
}

#[test]
fn a_routing_plan_that_changed_on_disk_is_not_overwritten() {
    let Some((mut engine, dir)) = opened("changed") else { return };
    set_plan(&mut engine, "mine");
    let theirs = fs::read_to_string(dir.join("t.kicad_plan")).unwrap().replace("first", "written by another program");
    fs::write(dir.join("t.kicad_plan"), &theirs).unwrap();
    assert_eq!(engine.disk_changes(), [dir.join("t.kicad_plan")]);
    let refused = engine.save().unwrap_err();
    assert_eq!(refused.changed_on_disk().unwrap(), [dir.join("t.kicad_plan")]);
    assert_eq!(fs::read_to_string(dir.join("t.kicad_plan")).unwrap(), theirs);
    engine.accept_disk_changes();
    engine.save().unwrap();
    assert!(fs::read_to_string(dir.join("t.kicad_plan")).unwrap().contains("mine") && engine.disk_changes().is_empty(), "its own write is no change on disk");
    set_plan(&mut engine, "mine again");
    let board = fs::read(dir.join("t.kicad_pcb")).unwrap();
    let writes = engine.save_board_later(Editor::Board).unwrap().1.unwrap();
    fs::write(dir.join("t.kicad_plan"), &theirs).unwrap();
    assert_eq!(writes.write().unwrap_err().changed_on_disk().unwrap(), [dir.join("t.kicad_plan")]);
    assert_eq!(fs::read_to_string(dir.join("t.kicad_plan")).unwrap(), theirs, "a plan that changed after the save was queued stays");
    assert!(fs::read(dir.join("t.kicad_pcb")).unwrap() == board, "the board waits for its plan");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_board_whose_routing_plan_could_not_be_written_stays_unsaved() {
    for now in [true, false] {
        let Some((mut engine, dir)) = opened(&format!("failed-{now}")) else { return };
        set_plan(&mut engine, "mine");
        let file = dir.join("t.kicad_plan");
        lock(&file, true);
        engine.accept_disk_changes();
        let refused = if now {
            engine.save().unwrap_err()
        } else {
            let (_, writes) = engine.save_board_later(Editor::Board).unwrap();
            let writes = writes.unwrap();
            assert_eq!(writes.plan_pair(), Some((dir.join("t.kicad_pcb").as_path(), file.as_path())));
            let refused = writes.write().unwrap_err();
            writes.documents().into_iter().for_each(|doc| engine.mark_unsaved(doc));
            refused
        };
        assert_eq!(refused.path, file, "the folder of the plan takes no new file");
        assert!(fs::read_to_string(dir.join("t.kicad_pcb")).unwrap().contains("10.99"), "the board itself is written");
        assert!(engine.modified().contains(&DocId::Board), "the board is still unsaved, so the next save writes the plan");
        lock(&file, false);
        engine.save().unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("mine"));
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_routing_plan_is_written_with_its_board_when_a_later_file_fails() {
    for now in [true, false] {
        let Some((mut engine, dir)) = opened(&format!("later-failed-{now}")) else { return };
        set_plan(&mut engine, "mine");
        let file = if now { dir.join("t.kicad_dru") } else { dir.join("t.kicad_pro") };
        if now {
            engine.design.drc_rules = Some("(version 1)".to_owned());
            engine.drc_rules_modified = true;
        } else {
            engine.project_modified = true;
        }
        lock(&file, true);
        engine.accept_disk_changes();
        let refused = if now { engine.save().unwrap_err() } else { engine.save_board_later(Editor::Board).unwrap().1.unwrap().write().unwrap_err() };
        assert_eq!(refused.path, file);
        let written = fs::read_to_string(dir.join("t.kicad_plan")).unwrap().contains("mine");
        assert!(written || engine.modified().contains(&DocId::Board), "the board is saved, so its plan is too");
        assert!(fs::read_to_string(dir.join("t.kicad_pcb")).unwrap().contains("10.99") == written);
        lock(&file, false);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_board_that_could_not_be_written_keeps_the_routing_plan_it_had() {
    for now in [true, false] {
        let Some((mut engine, dir)) = opened(&format!("board-failed-{now}")) else { return };
        set_plan(&mut engine, "mine");
        let file = dir.join("t.kicad_pcb");
        lock(&file, true);
        engine.accept_disk_changes();
        let refused = if now { engine.save().unwrap_err() } else { engine.save_board_later(Editor::Board).unwrap().1.unwrap().write().unwrap_err() };
        assert_eq!(refused.path, file);
        assert!(fs::read_to_string(dir.join("t.kicad_plan")).unwrap().contains("first"), "the plan on disk belongs to the board on disk");
        lock(&file, false);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn design_rules_are_not_written_for_a_design_that_is_only_viewed_and_the_first_time_after_a_backup() {
    let Some((_, dir)) = opened("rules") else { return };
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    let file = dir.join("t.kicad_dru");
    let backup = || [".history", "t-backups"].iter().any(|name| dir.join(name).exists());
    engine.set_view_only(true).unwrap();
    assert!(engine.write_drc_rules("(version 1)").is_err() && !file.exists());
    engine.set_view_only(false).unwrap();
    assert!(!backup());
    engine.write_drc_rules("(version 1)").unwrap();
    assert!(file.exists() && backup());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_project_file_that_was_not_written_does_not_count_as_the_settings_on_disk() {
    let Some((mut engine, dir)) = opened("project") else { return };
    let file = dir.join("t.kicad_pro");
    let set = |engine: &mut Engine, key: &str, value: &str| {
        engine.project.as_mut().unwrap().file.set(key, json!(value));
        engine.project_modified = true;
    };
    engine.project_modified = true;
    engine.save().unwrap();
    set(&mut engine, "text_variables.MINE", "a");
    let (_, writes) = engine.save_board_later(Editor::Board).unwrap();
    assert!(writes.is_some(), "the write is handed out, and it fails");
    engine.mark_text_unsaved(TextKind::Project);
    let theirs = fs::read_to_string(&file).unwrap().replacen('{', "{ \"theirs\": \"b\",", 1);
    fs::write(&file, theirs).unwrap();
    engine.save().unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("MINE") && saved.contains("theirs"), "{saved}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_agent_that_saves_one_document_leaves_open_library_edits_unsaved() {
    let Some((mut engine, dir)) = opened("library") else { return };
    engine.apply_batch(&[Call { command: "symbol_library.create".to_owned(), args: json!({ "path": "half.kicad_sym" }) }]).unwrap();
    let edited: Vec<DocId> = engine.modified().iter().copied().filter(|doc| matches!(doc, DocId::SymbolLib(_))).collect();
    assert_eq!(edited.len(), 1, "{:?}", engine.modified());
    engine.mark_unsaved(DocId::Screen(0));
    engine.save_every_sheet().unwrap();
    engine.mark_unsaved(DocId::Board);
    engine.save_only_board().unwrap();
    assert!(!dir.join("half.kicad_sym").exists());
    assert_eq!(engine.modified().iter().copied().collect::<Vec<_>>(), edited, "only the library is still unsaved");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_recovery_copy_of_a_board_holds_its_routing_plan() {
    let Some((mut engine, dir)) = opened("recovery") else { return };
    set_plan(&mut engine, "unsaved");
    let files = crate::vcs::autosave_snapshot(&engine).rendered();
    let copy = files.iter().find(|(relative, ..)| relative == "t.kicad_plan").map(|(.., text)| text.as_str());
    assert!(copy.is_some_and(|text| text.contains("unsaved")), "{:?}", files.iter().map(|(relative, ..)| relative).collect::<Vec<_>>());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_draft_with_a_changed_routing_plan_is_loaded_whole() {
    let Some((mut engine, dir)) = opened("draft-plan") else { return };
    set_plan(&mut engine, "drafted");
    let files = crate::vcs::autosave_snapshot(&engine).rendered();
    let whole: std::collections::BTreeMap<PathBuf, Vec<u8>> = files.into_iter().map(|(_, file, text)| (file, text.into_bytes())).collect();
    let plan_alone = whole.iter().filter(|(file, _)| file.ends_with("t.kicad_plan")).map(|(file, bytes)| (file.clone(), bytes.clone())).collect();
    for draft in [whole, plan_alone] {
        let loaded = Engine::open_draft(&dir.join("t.kicad_pro"), &draft).unwrap();
        assert_eq!(loaded.design().pcb().plan.notes[0].text, "drafted", "of {} files", draft.len());
        assert!(loaded.modified().contains(&DocId::Board));
    }
    let broken = [(dir.join("t.kicad_plan"), b"{".to_vec())].into();
    assert!(Engine::open_draft(&dir.join("t.kicad_pro"), &broken).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn work_kept_beside_goes_on_after_a_file_that_cannot_be_written() {
    let Some((mut engine, dir)) = opened("kept") else { return };
    set_plan(&mut engine, "mine");
    let titled = |command: &str| Call { command: command.into(), args: json!({ "title": "mine" }) };
    engine.apply_batch(&[titled("board.set_page_settings"), titled("schematic.set_page_settings")]).unwrap();
    let beside = |name: &str| dir.join(format!("kept-{name}"));
    for blocked in ["t.kicad_pcb", "t.kicad_sch"] {
        fs::create_dir_all(beside(blocked).join("in the way")).unwrap();
        let failures = crate::vcs::keep_beside(crate::vcs::autosave_snapshot(&engine), |file| beside(&file.file_name().unwrap().to_string_lossy()));
        assert!(failures.len() == 1 && failures[0].contains(blocked), "{failures:?}");
        let other = if blocked == "t.kicad_pcb" { "t.kicad_sch" } else { "t.kicad_pcb" };
        assert!(fs::read_to_string(beside(other)).unwrap().contains("mine"), "{other} is kept");
        for name in [blocked, other] {
            let _ = fs::remove_dir_all(beside(name));
            let _ = fs::remove_file(beside(name));
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
