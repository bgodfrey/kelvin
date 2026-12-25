use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kelvin_ax::access::Level;
use serde_json::{Value, json};

use super::Seat;
use super::level::allow_every_level;
use super::owner::End;
use crate::shell::{State, open, workspace};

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

fn connect(s: &mut State, level: Option<Level>) -> Seat {
    s.agents.door()(1, level)
}

fn served(s: &mut State, agent: &Seat, tool: &str, args: Value) -> Result<Value, String> {
    let answer = agent.call(tool, args).unwrap();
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

fn digest(s: &mut State, agent: &Seat) -> Result<Value, String> {
    served(s, agent, "summary", json!({ "format": "json" })).map(|reply| serde_json::from_str(reply["text"].as_str().unwrap()).unwrap())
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
    let agent = connect(&mut s, None);
    assert_eq!(named(digest(&mut s, &agent)), "Board V2 / Board V2.kicad_pcb");
    workspace::park_and_add(&mut s);
    s.install(open::open(&b, s.look(), None).unwrap());
    s.ui.now = 100.0;
    let moved = notice(digest(&mut s, &agent));
    assert_eq!((&moved["error"], &moved["moved"], &moved["applied"]), (&json!("design_changed"), &json!(true), &json!(false)));
    assert_eq!((&moved["bound"]["project"], &moved["active"]["project"]), (&json!("Board V2"), &json!("Board V2.1")));
    assert_eq!(named(digest(&mut s, &agent)), "Board V2.1 / Board V2.1.kicad_pcb");
    s.ui.now = 200.0;
    workspace::close_active(&mut s);
    assert_eq!(s.workspace.count(), 1);
    let back = notice(digest(&mut s, &agent));
    assert_eq!((&back["bound"]["project"], &back["active"]["project"]), (&json!("Board V2.1"), &json!("Board V2")));
    assert_eq!(named(digest(&mut s, &agent)), "Board V2 / Board V2.kicad_pcb");
}

#[test]
fn a_write_after_another_design_was_opened_names_both_designs_changes_nothing_and_a_read_clears_it() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    let agent = connect(&mut s, None);
    digest(&mut s, &agent).unwrap();
    s.install(open::open(&b, s.look(), None).unwrap());
    let revision = s.engine.as_ref().unwrap().revision();
    for tool in ["execute", "save"] {
        let refused: Value = serde_json::from_str(&served(&mut s, &agent, tool, json!({ "code": "return 1" })).unwrap_err()).unwrap();
        assert_eq!(refused["error"], "design_changed", "{tool}");
        assert_eq!((&refused["bound"]["project"], &refused["active"]["project"]), (&json!("Board V2"), &json!("Board V2.1")), "{tool}");
        assert!(refused["active"]["path"].as_str().unwrap().ends_with("Board V2.1.kicad_pro"), "{tool}");
        assert_eq!(refused["applied"], false);
    }
    assert!(s.agents.pending.is_none() && s.engine.as_ref().unwrap().revision() == revision);
    digest(&mut s, &agent).unwrap();
    assert!(served(&mut s, &agent, "execute", json!({ "code": "return 1" })).unwrap_err().contains("design_changed"), "the json summary that a do reads after its script is not a read of the design");
    let read = served(&mut s, &agent, "summary", json!({})).unwrap();
    assert!(read["text"].as_str().unwrap().contains("Board V2.1"), "{read}");
    served(&mut s, &agent, "execute", json!({ "code": "return 1" })).unwrap();
}

#[test]
fn closing_a_tab_keeps_the_level_the_server_asked_for() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    workspace::park_and_add(&mut s);
    s.install(open::open(&b, s.look(), None).unwrap());
    let agent = connect(&mut s, Some(Level::Read));
    digest(&mut s, &agent).unwrap();
    workspace::close_active(&mut s);
    assert!(served(&mut s, &agent, "edit", json!({ "calls": [] })).unwrap_err().contains("design_changed"));
    served(&mut s, &agent, "summary", json!({})).unwrap();
    let moved = json!({ "calls": [{ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "1mm" } }] });
    let refused = served(&mut s, &agent, "edit", moved).unwrap_err();
    assert!(refused.contains("needs level design"), "{refused}");
}

#[test]
fn contract_an_agent_that_greets_a_busy_tab_keeps_its_level_in_the_next_tab_and_starts_nothing_after_it_left() {
    let (a, b, _root) = two_designs();
    let mut s = State::blank();
    s.install(open::open(&a, s.look(), None).unwrap());
    allow_every_level(&mut s);
    let door = s.agents.door();
    let busy = door(2, None);
    let checked = busy.call("check", json!({})).unwrap();
    s.agent_events();
    let agent = door(1, Some(Level::Read));
    s.agent_events();
    assert!(checked.try_recv().is_err(), "the first tab still works for the other agent");
    workspace::park_and_add(&mut s);
    s.install(open::open(&b, s.look(), None).unwrap());
    allow_every_level(&mut s);
    let _ = served(&mut s, &agent, "summary", json!({}));
    let refused = served(&mut s, &agent, "query", json!({ "name": "sim.run", "args": { "command": ".op" } })).unwrap_err();
    assert!(refused.contains("needs level all"), "{refused}");
    let late = agent.call("summary", json!({})).unwrap();
    drop(agent);
    s.agent_events();
    assert_eq!(late.recv().unwrap(), Err(End::Left.words().to_owned()));
    assert!(s.agents.sessions.iter().all(|known| known.0 != 1));
}
