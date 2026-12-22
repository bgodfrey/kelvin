use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use kelvin_ax::access::Level;
use serde_json::{Value, json};

use super::level::SessionLevel;
use super::tests::{ask, wait_for_script};
use super::Event;
use crate::shell::{State, agentbar, open, workspace};

fn renamed_copy(root: &Path, folder: &str) -> PathBuf {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let target = name.strip_prefix("pic_programmer.").map_or(name.clone(), |extension| format!("{folder}.{extension}"));
        std::fs::copy(entry.path(), dir.join(target)).unwrap();
    }
    dir.join(format!("{folder}.kicad_pro"))
}

fn two_designs() -> (PathBuf, PathBuf, PathBuf) {
    let root = crate::test_ref::scratch("issue36");
    (renamed_copy(&root, "Board V2"), renamed_copy(&root, "Board V2.1"), root)
}

fn connect(s: &mut State, level: Option<Level>) -> Sender<Event> {
    let (events, incoming) = channel();
    s.agents.events = Some(incoming);
    events.send(Event::Connected { session: 1, name: "Probe".into(), run: None, level }).unwrap();
    events
}

fn served(s: &mut State, events: &Sender<Event>, tool: &str, args: Value) -> Result<Value, String> {
    let (reply, answer) = channel();
    events.send(Event::Call { session: 1, tool: tool.into(), args, reply }).unwrap();
    let started = Instant::now();
    loop {
        s.plugins_poll();
        s.agent_events();
        if let Ok(done) = answer.try_recv() {
            return done;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "no answer to {tool}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn digest(s: &mut State, events: &Sender<Event>) -> Result<Value, String> {
    served(s, events, "summary", json!({ "format": "json" })).map(|reply| serde_json::from_str(reply["text"].as_str().unwrap()).unwrap())
}

fn named(digest: Result<Value, String>) -> String {
    match digest {
        Ok(summary) => format!("{} / {}", summary["project"].as_str().unwrap(), summary["board"]["file"].as_str().unwrap()),
        Err(error) => error,
    }
}

fn notice(reply: Result<Value, String>) -> Value {
    serde_json::from_str(&reply.unwrap_err()).unwrap()
}

#[test]
fn an_idle_session_follows_the_design_in_front_with_one_notice_and_follows_the_close_of_that_tab() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    let events = connect(&mut s, None);
    assert_eq!(named(digest(&mut s, &events)), "Board V2 / Board V2.kicad_pcb");
    workspace::park_and_add(&mut s);
    s.install(open::open(&b, s.look(), None).unwrap());
    s.ui.now = 100.0;
    let moved = notice(digest(&mut s, &events));
    assert_eq!((&moved["error"], &moved["moved"], &moved["applied"]), (&json!("design_changed"), &json!(true), &json!(false)));
    assert_eq!((&moved["bound"]["project"], &moved["active"]["project"]), (&json!("Board V2"), &json!("Board V2.1")));
    assert_eq!(named(digest(&mut s, &events)), "Board V2.1 / Board V2.1.kicad_pcb");
    s.ui.now = 200.0;
    workspace::close_active(&mut s);
    assert_eq!(s.workspace.count(), 1);
    let back = notice(digest(&mut s, &events));
    assert_eq!((&back["bound"]["project"], &back["active"]["project"]), (&json!("Board V2.1"), &json!("Board V2")));
    assert_eq!(named(digest(&mut s, &events)), "Board V2 / Board V2.kicad_pcb");
}

#[test]
fn a_session_whose_last_call_ended_10_s_ago_stays_on_its_tab_and_follows_once_60_s_have_passed() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    s.ui.now = 100.0;
    let events = connect(&mut s, None);
    assert_eq!(named(digest(&mut s, &events)), "Board V2 / Board V2.kicad_pcb");
    s.ui.now = 150.0;
    assert_eq!(named(digest(&mut s, &events)), "Board V2 / Board V2.kicad_pcb");
    workspace::park_and_add(&mut s);
    s.install(open::open(&b, s.look(), None).unwrap());
    s.ui.now = 160.0;
    assert_eq!(named(digest(&mut s, &events)), "Board V2 / Board V2.kicad_pcb", "10 s after its last call it still works on its own design");
    s.ui.now = 210.0;
    assert_eq!(named(digest(&mut s, &events)), "Board V2 / Board V2.kicad_pcb", "the 60 s count from its last call, not from its first");
    s.ui.now = 271.0;
    assert_eq!(notice(digest(&mut s, &events))["moved"], true, "61 s after its last call it follows");
    assert_eq!(named(digest(&mut s, &events)), "Board V2.1 / Board V2.1.kicad_pcb");
}

#[test]
fn the_first_call_of_any_kind_after_a_follow_is_a_notice_that_does_nothing_and_the_next_call_works() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    let events = connect(&mut s, None);
    digest(&mut s, &events).unwrap();
    workspace::park_and_add(&mut s);
    s.install(open::open(&b, s.look(), None).unwrap());
    s.ui.now = 100.0;
    let part = json!({ "of": "U1" });
    assert_eq!(notice(served(&mut s, &events, "summary", part.clone()))["moved"], true, "a read is told first");
    let read = served(&mut s, &events, "summary", part).unwrap();
    assert!(read["text"].as_str().unwrap().contains("U1"), "{read}");
    s.ui.now = 200.0;
    workspace::close_active(&mut s);
    let revision = s.engine.as_ref().unwrap().revision();
    assert_eq!(notice(served(&mut s, &events, "execute", json!({ "code": "kelvin.apply('item.move', {ids: ['U1'], dx: mm(1)}); return 1" })))["moved"], true, "a write is told first");
    assert!(s.agents.pending.is_none() && s.engine.as_ref().unwrap().revision() == revision);
    served(&mut s, &events, "execute", json!({ "code": "return 1" })).unwrap();
}

#[test]
fn with_no_design_open_every_call_names_the_design_the_session_was_bound_to() {
    let (a, _, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    let events = connect(&mut s, None);
    digest(&mut s, &events).unwrap();
    workspace::close_active(&mut s);
    for tool in ["summary", "execute", "render"] {
        let refused = served(&mut s, &events, tool, json!({ "code": "return 1" })).unwrap_err();
        assert!(refused.contains("the app has no project open") && refused.contains("`Board V2`") && refused.contains("Board V2.kicad_pro"), "{tool}: {refused}");
    }
}

#[test]
fn a_write_after_another_design_was_opened_names_both_designs_changes_nothing_and_a_read_clears_it() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    let events = connect(&mut s, None);
    digest(&mut s, &events).unwrap();
    s.install(open::open(&b, s.look(), None).unwrap());
    let revision = s.engine.as_ref().unwrap().revision();
    for tool in ["execute", "save"] {
        let refused: Value = serde_json::from_str(&served(&mut s, &events, tool, json!({ "code": "return 1" })).unwrap_err()).unwrap();
        assert_eq!(refused["error"], "design_changed", "{tool}");
        assert_eq!((&refused["bound"]["project"], &refused["active"]["project"]), (&json!("Board V2"), &json!("Board V2.1")), "{tool}");
        assert!(refused["active"]["path"].as_str().unwrap().ends_with("Board V2.1.kicad_pro"), "{tool}");
        assert_eq!(refused["applied"], false);
    }
    assert!(s.agents.pending.is_none() && s.engine.as_ref().unwrap().revision() == revision);
    digest(&mut s, &events).unwrap();
    assert!(served(&mut s, &events, "execute", json!({ "code": "return 1" })).unwrap_err().contains("design_changed"), "the json summary that a do reads after its script is not a read of the design");
    let read = served(&mut s, &events, "summary", json!({})).unwrap();
    assert!(read["text"].as_str().unwrap().contains("Board V2.1"), "{read}");
    served(&mut s, &events, "execute", json!({ "code": "return 1" })).unwrap();
}

#[test]
fn closing_a_tab_keeps_the_level_the_server_asked_for() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    workspace::park_and_add(&mut s);
    s.install(open::open(&b, s.look(), None).unwrap());
    let events = connect(&mut s, Some(Level::Read));
    digest(&mut s, &events).unwrap();
    workspace::close_active(&mut s);
    assert!(served(&mut s, &events, "edit", json!({ "calls": [] })).unwrap_err().contains("design_changed"));
    served(&mut s, &events, "summary", json!({})).unwrap();
    let moved = json!({ "calls": [{ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "1mm" } }] });
    let refused = served(&mut s, &events, "edit", moved).unwrap_err();
    assert!(refused.contains("needs level design"), "{refused}");
}

fn refusal_of(configured: &str, asked: Option<Level>, pin: Option<&str>) -> String {
    let (a, _, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    let folder = crate::test_ref::scratch("issue36-agents");
    std::fs::write(folder.join("agents.json"), format!(r#"{{"level": "{configured}"}}"#)).unwrap();
    s.agent_bar.home = Some(agentbar::Home::in_folder(&folder, Vec::new(), None));
    if let Some(pin) = pin {
        std::fs::create_dir_all(a.parent().unwrap().join(".kelvin")).unwrap();
        std::fs::write(a.parent().unwrap().join(".kelvin/agent-level"), pin).unwrap();
    }
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    s.agents.levels.insert(1, SessionLevel::asked(asked));
    let moved = json!({ "calls": [{ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "1mm" } }] });
    ask(&mut s, "edit", moved).recv().unwrap().unwrap_err()
}

#[test]
fn a_level_refusal_names_the_cap_that_holds_and_the_value_of_each_source() {
    let by_server = refusal_of("all", Some(Level::Read), None);
    assert!(by_server.contains("this session runs at level read: the app's Session access is all, the MCP server asked level read, the project has no .kelvin/agent-level file; the cap that holds is --level or KELVIN_LEVEL of the MCP server"), "{by_server}");
    let by_the_app = refusal_of("read", Some(Level::All), None);
    assert!(by_the_app.contains("this session runs at level read: the app's Session access is read, the MCP server asked level all, the project has no .kelvin/agent-level file; the cap that holds is the app's Session access"), "{by_the_app}");
    assert!(by_the_app.contains("raise Session access in the app's agent bar"), "{by_the_app}");
    let by_the_file = refusal_of("all", None, Some("read"));
    assert!(by_the_file.contains("this session runs at level read: the app's Session access is all, the MCP server asked for no level, the project's .kelvin/agent-level is read; the cap that holds is the project's .kelvin/agent-level"), "{by_the_file}");
}

#[test]
fn the_summary_says_which_app_and_project_answered_in_the_tool_and_in_a_script() {
    let (a, _, _root) = two_designs();
    let mut s = State::blank();
    s.ui.ai = true;
    s.listen_for_agents(0, Some(&crate::test_ref::scratch("issue36-token")), std::sync::Arc::new(|| {}));
    let port = s.agents.port.expect("the app listens");
    s.install(open::open(&a, s.look(), None).unwrap());
    let events = connect(&mut s, None);
    let app = digest(&mut s, &events).unwrap()["app"].clone();
    assert_eq!((&app["pid"], &app["port"]), (&json!(std::process::id()), &json!(port)));
    assert!(app["project"].as_str().unwrap().ends_with("Board V2.kicad_pro"), "{app}");
    let answer = ask(&mut s, "execute", json!({ "code": "return kelvin.summary().app" }));
    wait_for_script(&mut s);
    let text = answer.recv_timeout(Duration::from_secs(20)).unwrap().unwrap()["text"].as_str().unwrap().to_owned();
    assert!(text.contains(&std::process::id().to_string()) && text.contains(&port.to_string()) && text.contains("Board V2.kicad_pro"), "{text}");
}
