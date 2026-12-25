use std::collections::HashSet;
use std::sync::mpsc::Receiver;

use kelvin_engine::core::{Author, Call, Transaction};
use serde_json::{Value, json};

use super::tests::{ask, in_mode, move_step, one_part, pic_programmer, u1_x, wait_for_script};
use super::*;
use crate::shell::open;

fn trusted(project: std::path::PathBuf) -> (State, std::path::PathBuf) {
    let mut s = State::blank();
    s.install(open::open(&project, s.look(), None).unwrap());
    s.agents.seat(1, "Probe");
    in_mode(&mut s, AgentMode::TrustedLive);
    (s, project)
}

fn u1(s: &State) -> kelvin_engine::kiid::Kiid {
    let engine = s.engine.as_ref().unwrap();
    engine.design().board.as_ref().unwrap().1.footprints[engine.ax().names().part("U1").unwrap() as usize].uuid
}

fn the_user_moves_u1(s: &mut State) {
    let uuid = u1(s);
    let call = Call { command: "item.move".into(), args: json!({ "ids": [uuid.to_string()], "dx": 5_000_000 }) };
    s.engine.as_mut().unwrap().apply(Transaction { label: "user move".into(), author: Author::Human, calls: vec![call] }).unwrap();
}

fn nudge(s: &mut State, extra: Value) -> Receiver<Result<Value, String>> {
    let mut args = json!({ "calls": [{ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "1mm" } }] });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    ask(s, "edit", args)
}

fn refused(answer: &Receiver<Result<Value, String>>) -> Value {
    let said = answer.try_recv().expect("the call was answered at once").expect_err("the call was refused");
    serde_json::from_str(&said).unwrap_or_else(|_| panic!("a structured refusal, not {said}"))
}

#[test]
fn a_person_edit_after_the_agents_read_refuses_its_write_names_the_change_and_loses_nothing() {
    let (mut s, project) = trusted(one_part("stale-person"));
    ask(&mut s, "summary", json!({})).recv().unwrap().unwrap();
    the_user_moves_u1(&mut s);
    let (moved, revision) = (u1_x(&s), s.engine.as_ref().unwrap().revision());
    let refusal = refused(&nudge(&mut s, json!({})));
    assert_eq!(refusal["error"], "stale_revision");
    assert_eq!(refusal["applied"], false);
    assert_eq!((refusal["changed"][0]["by"].as_str(), refusal["changed"][0]["items"][0].as_str()), (Some("the user"), Some("U1")), "{refusal}");
    assert_eq!((u1_x(&s), s.engine.as_ref().unwrap().revision()), (moved, revision), "the refusal changed the design");
    ask(&mut s, "summary", json!({})).recv().unwrap().unwrap();
    let applied = nudge(&mut s, json!({})).recv_timeout(std::time::Duration::from_secs(5)).unwrap().unwrap();
    assert!(applied["text"].as_str().unwrap().contains("applied: true"), "{applied}");
    assert_eq!(u1_x(&s), moved + 1_000_000, "after reading again the write lands on the person's position");
    kelvin_engine::fs_retry::remove_dir_all(project.parent().unwrap()).unwrap();
}

fn script_step(s: &mut State) {
    let code = "const u = kelvin.footprint('U1'); kelvin.apply('item.move', {ids:[u.id], dx:mm(1)})";
    let answer = ask(s, "execute", json!({ "code": code }));
    wait_for_script(s);
    answer.recv_timeout(std::time::Duration::from_secs(5)).unwrap().unwrap();
}

#[test]
fn an_agents_own_committed_runs_in_a_row_are_not_stale() {
    let (mut s, project) = trusted(one_part("stale-own"));
    ask(&mut s, "summary", json!({})).recv().unwrap().unwrap();
    let start = u1_x(&s);
    script_step(&mut s);
    move_step(&mut s);
    assert_eq!(u1_x(&s), start + 2_000_000);
    kelvin_engine::fs_retry::remove_dir_all(project.parent().unwrap()).unwrap();
}

#[test]
fn a_drag_in_progress_refuses_a_trusted_write_and_the_write_lands_when_it_ends() {
    let (mut s, project) = trusted(pic_programmer("stale-drag"));
    let uuid = u1(&s);
    s.set_selection(HashSet::from([uuid]));
    crate::shell::tools::edit::start(&mut s, [0.0, 0.0], true);
    assert!(crate::shell::tools::gesture_active(&s), "the test needs a drag in progress");
    let (start, revision) = (u1_x(&s), s.engine.as_ref().unwrap().revision());
    let refusal = refused(&nudge(&mut s, json!({})));
    assert_eq!((refusal["error"].as_str(), refusal["applied"].as_bool()), (Some("user_is_dragging"), Some(false)), "{refusal}");
    assert_eq!((u1_x(&s), s.engine.as_ref().unwrap().revision()), (start, revision));
    s.tools.active = None;
    move_step(&mut s);
    assert_eq!(u1_x(&s), start + 1_000_000);
    kelvin_engine::fs_retry::remove_dir_all(project.parent().unwrap()).unwrap();
}

#[test]
fn an_explicit_if_revision_is_enforced_in_review_mode_and_a_review_proposal_is_not_guarded_without_it() {
    let project = pic_programmer("stale-explicit");
    let mut s = State::blank();
    s.install(open::open(&project, s.look(), None).unwrap());
    s.agents.seat(1, "Probe");
    let saw = s.engine.as_ref().unwrap().revision();
    the_user_moves_u1(&mut s);
    let refusal = refused(&nudge(&mut s, json!({ "if_revision": saw })));
    assert_eq!((refusal["error"].as_str(), refusal["you_saw"].as_u64()), (Some("stale_revision"), Some(saw)), "{refusal}");
    ask(&mut s, "summary", json!({})).recv().unwrap().unwrap();
    the_user_moves_u1(&mut s);
    let proposal = nudge(&mut s, json!({}));
    assert!(proposal.try_recv().is_err(), "a proposal in review mode is shown to the person, not refused");
    kelvin_engine::fs_retry::remove_dir_all(project.parent().unwrap()).unwrap();
}
