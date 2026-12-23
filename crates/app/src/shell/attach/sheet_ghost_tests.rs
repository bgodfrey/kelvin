use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use kelvin_engine::core::{Call, Transaction};
use serde_json::{Value, json};

use super::*;
use crate::shell::open;

fn project(name: &str) -> PathBuf {
    let source = crate::test_ref::reference("kicad/demos/pic_programmer");
    let copy = crate::test_ref::scratch(&format!("sheet-ghost-{name}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
    }
    copy.join("pic_programmer.kicad_pro")
}

fn opened(name: &str) -> State {
    let mut s = State::blank();
    s.install(open::open(&project(name), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    s
}

fn symbols(s: &State) -> Vec<Kiid> {
    let current = s.sheets.as_ref().unwrap().current;
    s.doc.components.iter().flat_map(|component| &component.symbols).filter(|symbol| symbol.sheet == current).map(|symbol| symbol.id).collect()
}

fn moving(symbol: Kiid) -> Call {
    Call { command: "item.move".into(), args: json!({ "ids": [symbol.to_string()], "dx": 2_540_000 }) }
}

fn until(s: &mut State, what: &str, done: impl Fn(&State) -> bool, tick: impl Fn(&mut State)) {
    let started = Instant::now();
    while !done(s) {
        assert!(started.elapsed() < Duration::from_secs(60), "{what} did not happen");
        tick(s);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn proposed(s: &mut State) -> (Call, Receiver<Result<Value, String>>) {
    let call = moving(symbols(s)[0]);
    let (reply, answer) = channel();
    s.propose(1, vec![call.clone()], None, None, reply);
    until(s, "the proposal", |s| s.agents.pending.is_some(), |s| {
        s.proposal_tick();
    });
    (call, answer)
}

fn finished(s: &State) {
    let job = s.agents.sheet_ghost.job.as_ref().expect("the sheet ghost is out");
    let started = Instant::now();
    while !job.run.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(60), "the sheet ghost did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn drawn(s: &State) -> Vec<u64> {
    s.canvases[SHEET].scene.digest_drawn()
}

#[test]
fn a_ghost_of_an_older_design_is_dropped() {
    let mut s = opened("older");
    let (_, _answer) = proposed(&mut s);
    finished(&s);
    let other = symbols(&s)[1];
    s.engine.as_mut().unwrap().apply(Transaction { label: "user move".into(), author: kelvin_engine::core::Author::Human, calls: vec![moving(other)] }).unwrap();
    assert!(!s.take_sheet_ghost(false), "the answer for the older revision is not taken");
    assert!(!s.sheet_ghost_shown() && s.agents.pending.as_ref().unwrap().bounds.is_none());
    assert!(s.sheet_ghost_tick(), "the design moved on, so the sheet is drawn as it is and the ghost starts again");
    let job = s.agents.sheet_ghost.job.as_ref().expect("a ghost of the new revision");
    assert_eq!(job.of.revision, s.engine.as_ref().unwrap().revision());
    assert!(!s.sheet_ghost_shown() && s.agents.pending.as_ref().unwrap().bounds.is_none());
    let normal = drawn(&s);
    s.agents.pending = None;
    s.rebuild_sheet();
    assert_eq!(normal, drawn(&s), "meanwhile the sheet is the current design, not a ghost");
}

#[test]
fn a_settled_proposal_and_another_project_leave_no_ghost_behind() {
    for leave in ["reject", "project"] {
        let mut s = opened(leave);
        let (_, _answer) = proposed(&mut s);
        assert!(s.agents.sheet_ghost.job.is_some());
        if leave == "reject" {
            s.settle_proposal(false);
        } else {
            s.install(open::open(&project("elsewhere"), s.look(), None).unwrap());
            s.set_view(View::Schematic);
            s.agent_events();
        }
        assert!(s.agents.sheet_ghost.job.is_none() && !s.sheet_ghost_shown(), "{leave}");
        let (serial, picture) = (s.canvases[SHEET].scene.serial(), drawn(&s));
        std::thread::sleep(Duration::from_millis(200));
        s.agent_events();
        assert_eq!(s.canvases[SHEET].scene.serial(), serial, "{leave}");
        assert_eq!(picture, drawn(&s), "{leave}");
    }
}
