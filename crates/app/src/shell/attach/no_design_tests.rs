use std::sync::mpsc::channel;

use serde_json::json;

use super::{Event, State};
use super::tests::pic_programmer;
use crate::shell::confirm::{self};
use crate::shell::open;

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
