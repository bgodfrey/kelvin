use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::channel;

use kelvin_engine::core::Call;
use serde_json::json;

use super::{Event, State};
use super::tests::{ask, pic_programmer};
use crate::shell::confirm::{self, Reply};
use crate::shell::open;

fn refusal(s: &mut State) -> String {
    ask(s, "summary", json!({})).recv().unwrap().unwrap_err()
}

fn stale_autosave(test: &str) -> (PathBuf, PathBuf) {
    let project = pic_programmer(test);
    let directory = project.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(directory.join(".history"));
    let mut s = State::blank();
    s.install(open::open(&project, s.look(), None).unwrap());
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    let history = kelvin_engine::vcs::HistoryConfig::load();
    let retitle = |s: &mut State, title: &str| {
        s.engine.as_mut().unwrap().apply_batch(&[Call { command: "schematic.set_page_settings".into(), args: json!({ "title": title }) }]).unwrap();
    };
    retitle(&mut s, "First edit");
    assert!(s.run_autosave(&history));
    ask(&mut s, "save", json!({}));
    s.finish_autosave_for_test();
    retitle(&mut s, "Edited after the agent's save");
    assert!(s.run_autosave(&history));
    std::mem::forget(s);
    (project, directory)
}

#[test]
fn with_the_recovery_dialog_up_and_no_project_open_the_refusal_names_the_dialog() {
    let (_, directory) = stale_autosave("refusal-names-dialog");
    let mut s = State::blank();
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    s.check_autosave(&directory, |_, _| {});
    assert!(s.confirm.is_open() && s.engine.is_none());
    assert_eq!(refusal(&mut s), "the app has no project open; Kelvin is asking 'Recover unsaved changes', and the person must answer it in the app first");
    for _ in 0..4 {
        if s.confirm.is_open() {
            confirm::answer(&mut s, Reply::No);
        }
    }
    assert_eq!(refusal(&mut s), "the app has no project open", "with no dialog the text is as it was");
}

#[test]
fn while_a_project_loads_the_refusal_says_so_and_asks_for_a_repeat() {
    let project = pic_programmer("refusal-names-loading");
    let mut s = State::blank();
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    s.opening = open::spawn(project, s.look(), Arc::new(|| {}), 0.0);
    assert_eq!(refusal(&mut s), "the app is opening `pic_programmer.kicad_pro`; repeat the call");
}

#[test]
fn an_open_dialog_does_not_hold_a_call_that_has_a_design_to_run_on() {
    let project = pic_programmer("dialog-with-design");
    let mut s = State::blank();
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    s.install(open::open(&project, s.look(), None).unwrap());
    confirm::show(&mut s, confirm::Dialog::new("Some question", "Answer me", |_, _| {}));
    let (reply, answer) = channel();
    s.agents.queued.push_back(Event::Call { session: 1, tool: "summary".into(), args: json!({}), reply });
    s.agent_events();
    let text = answer.try_recv().expect("answered in the frame it arrived in").unwrap()["text"].as_str().unwrap().to_owned();
    assert!(text.contains("parts: 63"), "{text}");
}
