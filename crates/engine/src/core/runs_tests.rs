use std::path::PathBuf;

use serde_json::{Value, json};

use crate::vcs::diff::{DocKind, Pair, resolve_pair};

use super::{Author, Call, DocId, Engine, Transaction};

const RUN: u64 = 7;

fn project(name: &str) -> (Engine, PathBuf) {
    let dir = crate::test_ref::scratch(&format!("runs-{name}"));
    crate::test_ref::copy_dir(&crate::test_ref::reference("kicad/demos/ecc83"), &dir);
    let board = dir.join("ecc83-pp.kicad_pcb");
    let mut engine = Engine::open(&board).unwrap();
    engine.set_agent_run(Some(RUN));
    (engine, board)
}

fn calls(engine: &Engine, command: &str, reference: &str, args: Value) -> Vec<Call> {
    let footprint = engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).unwrap().uuid;
    let mut args = args;
    args["ids"] = json!([footprint.to_string()]);
    vec![Call { command: command.to_string(), args }]
}

fn change(engine: &mut Engine, author: Author, command: &str, reference: &str, args: Value) {
    let calls = calls(engine, command, reference, args);
    engine.apply(Transaction { label: format!("{command} {reference}"), author, calls }).unwrap();
}

fn agent() -> Author {
    Author::Agent { name: "Claude".to_string() }
}

fn board_text(engine: &Engine) -> String {
    engine.design().render(DocId::Board)
}

fn position(engine: &Engine, reference: &str) -> (i32, i32) {
    let footprint = engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).unwrap();
    (footprint.pos.x, footprint.pos.y)
}

fn rows(pair: &Pair) -> Vec<(String, &'static str)> {
    let mut rows: Vec<(String, &'static str)> = pair.diff().unwrap().entries.iter().map(|entry| (entry.name.clone(), entry.status.word())).collect();
    rows.sort();
    rows
}

#[test]
fn changes_equal_the_diff_of_the_files_on_disk_after_a_save() {
    let (_, board) = project("changes");
    crate::core::footprint_edit::tests::write_library_project(board.parent().unwrap(), crate::core::footprint_edit::tests::R);
    let mut engine = Engine::open(&board).unwrap();
    engine.set_agent_run(Some(RUN));
    engine.apply(Transaction { label: "open".to_string(), author: Author::Human, calls: vec![Call { command: "footprint.edit".to_string(), args: json!({ "footprint": "Test:R" }) }] }).unwrap();
    let before = board.with_file_name("before.kicad_pcb");
    std::fs::copy(&board, &before).unwrap();
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 2_000_000 }));
    change(&mut engine, agent(), "item.delete", "R1", json!({}));
    let reported = crate::ax::changes::since(&engine, None, None).unwrap();
    engine.save().unwrap();
    let expected = rows(&resolve_pair(DocKind::Board, &[before.display().to_string(), board.display().to_string()], board.parent().unwrap()).unwrap());
    let mut listed: Vec<(String, &str)> = reported["board"].as_array().unwrap().iter().map(|row| (row["name"].as_str().unwrap().to_string(), row["status"].as_str().unwrap())).collect();
    listed.sort();
    assert!(expected.iter().any(|row| row.1 == "removed"), "the fixture removes a part: {expected:?}");
    assert_eq!(listed, expected);
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    engine.checkpoint("unsaved");
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    let partial = crate::ax::undo_run(&mut engine, Some("unsaved")).unwrap().0;
    assert!(!partial.warnings.iter().any(|warning| warning.contains("back past a save")), "the checkpoint is newer than the save");
    let warned = |engine: &mut Engine| crate::ax::undo_run(engine, None).unwrap().0.warnings.iter().any(|warning| warning.contains("back past a save") && warning.contains("ecc83-pp.kicad_pcb"));
    assert!(warned(&mut engine), "the files hold the saved design, not the one that undo all left");
    engine.save().unwrap();
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    assert!(!warned(&mut engine), "undo all back to the saved design passes no save");
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    engine.save().unwrap();
    engine.set_agent_run(Some(RUN + 1));
    engine.save().unwrap();
    engine.set_agent_run(Some(RUN));
    assert!(warned(&mut engine), "a save by another session does not hide the save that undo all passed");
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    change(&mut engine, agent(), "item.move", "C1", json!({ "dy": 1_000_000 }));
    engine.save().unwrap();
    engine.undo().unwrap();
    assert!(warned(&mut engine), "one undo before undo all does not hide the save");
    engine.save().unwrap();
    change(&mut engine, Author::Human, "item.move", "R2", json!({ "dx": 1_000_000 }));
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    let held = board.with_extension("held");
    std::fs::rename(&board, &held).unwrap();
    std::fs::create_dir(&board).unwrap();
    engine.accept_disk_changes();
    assert!(engine.save().is_err());
    std::fs::remove_dir(&board).unwrap();
    std::fs::rename(held, &board).unwrap();
    assert!(!warned(&mut engine), "a change of the user that is not saved is not a save that undo all passed");
}

#[test]
fn undo_all_stops_at_a_persons_change() {
    let (mut engine, _) = project("person");
    let start = position(&engine, "C1");
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    change(&mut engine, Author::Human, "item.move", "R2", json!({ "dx": 3_000_000 }));
    let person = position(&engine, "R2");
    let moved = position(&engine, "C1");
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    let undone = engine.undo_run(None).unwrap();
    assert_eq!(undone.steps, 1);
    assert_eq!(undone.stopped_at.as_deref(), Some("\"item.move R2\" by the user"));
    assert_eq!(position(&engine, "C1"), moved);
    assert_eq!(position(&engine, "R2"), person);
    assert_ne!(moved, start);
}

#[test]
fn a_checkpoint_returns_the_board_it_named_and_redo_returns_the_run() {
    let (mut engine, _) = project("checkpoint");
    change(&mut engine, agent(), "item.move", "C1", json!({ "dx": 1_000_000 }));
    let mut draft = engine.begin_draft().unwrap();
    let first = calls(&engine, "item.move", "R1", json!({ "dy": 1_000_000 }));
    engine.extend_draft(&mut draft, &first).unwrap();
    engine.checkpoint_draft(&mut draft, "placed");
    let marked = board_text(&engine);
    let second = calls(&engine, "item.move", "R2", json!({ "dy": 2_000_000 }));
    engine.extend_draft(&mut draft, &second).unwrap();
    engine.commit_draft(draft, "Agent script", agent());
    change(&mut engine, agent(), "item.delete", "C2", json!({}));
    let finished = board_text(&engine);
    let since = crate::ax::changes::since(&engine, Some("placed"), None).unwrap();
    assert_eq!(since["differences"], json!(2), "the move of R2 and the delete of C2: {since}");
    let undone = engine.undo_run(Some("placed")).unwrap();
    assert_eq!((undone.steps, undone.stopped_at), (2, None));
    assert_eq!(board_text(&engine), marked);
    engine.redo().unwrap();
    assert_eq!(board_text(&engine), finished);
}
