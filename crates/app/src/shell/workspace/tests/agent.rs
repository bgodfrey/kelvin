use super::*;

fn agent_ask(s: &mut State, send: &std::sync::mpsc::Sender<crate::shell::attach::Event>, tool: &str, args: serde_json::Value) -> std::sync::mpsc::Receiver<Result<serde_json::Value, String>> {
    let (reply, answer) = std::sync::mpsc::channel();
    send.send(crate::shell::attach::Event::Call { session: 1, tool: tool.into(), args, reply }).unwrap();
    for _ in 0..4 {
        s.agent_events();
        poll(s, 0.0);
    }
    let started = std::time::Instant::now();
    while s.agents.proposing.is_some() || s.workspace.parked().any(|parked| parked.agents.proposing.is_some()) {
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "the proposal's preview did not end");
        s.agent_events();
        poll(s, 0.0);
        std::thread::yield_now();
    }
    answer
}

#[test]
fn an_idle_attached_agent_follows_the_tab_in_front_and_a_working_one_stays_and_its_proposal_waits_in_its_tab() {
    let (mut s, _, _) = two_projects("agent");
    assert!(activate(&mut s, 0));
    let (send, events) = std::sync::mpsc::channel();
    s.agents.events = Some(events);
    send.send(crate::shell::attach::Event::Connected { session: 1, name: "Probe".into(), run: None, level: None }).unwrap();
    s.agent_events();
    let on_pic = agent_ask(&mut s, &send, "summary", json!({})).recv().unwrap().unwrap();
    assert!(activate(&mut s, 1));
    assert!(s.agents.events.is_some(), "the window keeps the agent listener");
    s.ui.now = 10.0;
    let working = agent_ask(&mut s, &send, "summary", json!({})).recv().unwrap().unwrap();
    assert_eq!(working, on_pic, "10 s after its last call the session still reads its own project");
    s.ui.now = 100.0;
    let moved = agent_ask(&mut s, &send, "summary", json!({})).recv().unwrap().unwrap_err();
    assert!(moved.contains("design_changed") && moved.contains("pic_programmer") && moved.contains("ecc83"), "{moved}");
    let after_switch = agent_ask(&mut s, &send, "summary", json!({})).recv().unwrap().unwrap();
    assert_ne!(after_switch, on_pic, "then it reads the project that is shown");
    s.ui.now = 200.0;
    assert!(activate(&mut s, 0));
    assert!(agent_ask(&mut s, &send, "summary", json!({})).recv().unwrap().unwrap_err().contains("design_changed"));
    let back = agent_ask(&mut s, &send, "summary", json!({})).recv().unwrap().unwrap();
    assert_eq!(back, on_pic, "and follows the window back");
    let ecc83_depth = {
        assert!(activate(&mut s, 1));
        let depth = s.engine.as_ref().unwrap().undo_depth();
        assert!(activate(&mut s, 0));
        depth
    };
    let edit = json!({ "calls": [{ "command": "symbol.set_fields", "args": { "edits": [{ "reference": "R1", "field": "Value", "value": "agent-4k7" }] } }] });
    let answer = agent_ask(&mut s, &send, "apply_batch", edit);
    assert!(activate(&mut s, 1));
    assert_eq!(tabs(&s)[0].agent.as_deref(), Some("Probe"), "the pic_programmer tab shows the proposal that waits in it");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), ecc83_depth, "the shown project is untouched");
    assert!(activate(&mut s, 0));
    s.settle_proposal(true);
    assert!(answer.recv().unwrap().is_ok());
    let netlist = s.engine.as_ref().unwrap().query("schematic.kicad_netlist", &json!({})).unwrap();
    assert!(netlist["text"].as_str().unwrap().contains("agent-4k7"), "the edit lands in the agent's project");
    assert!(activate(&mut s, 1));
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), ecc83_depth);
}

#[test]
fn a_cancel_reaches_the_proposal_in_the_tab_that_holds_it_while_another_tab_is_shown() {
    let (mut s, _, _) = two_projects("agent-cancel");
    assert!(activate(&mut s, 0));
    let (send, events) = std::sync::mpsc::channel();
    s.agents.events = Some(events);
    send.send(crate::shell::attach::Event::Connected { session: 1, name: "Probe".into(), run: None, level: None }).unwrap();
    s.agent_events();
    let edit = json!({ "calls": [{ "command": "symbol.set_fields", "args": { "edits": [{ "reference": "R1", "field": "Value", "value": "agent-4k7" }] } }] });
    let answer = agent_ask(&mut s, &send, "apply_batch", edit);
    assert!(activate(&mut s, 1));
    assert_eq!(tabs(&s)[0].agent.as_deref(), Some("Probe"));
    s.ui.now = 1000.0;
    send.send(crate::shell::attach::Event::Cancel { session: 1 }).unwrap();
    s.agent_events();
    poll(&mut s, 0.0);
    assert_eq!(answer.recv_timeout(std::time::Duration::from_secs(5)), Ok(Err("cancelled by the client".to_owned())));
    assert_eq!(tabs(&s)[0].agent, None, "the proposal is withdrawn in its own tab");
}

#[test]
fn a_long_wait_for_the_person_does_not_make_an_attached_agent_idle() {
    let (mut s, _, _) = two_projects("agent-wait");
    assert!(activate(&mut s, 0));
    let (send, events) = std::sync::mpsc::channel();
    s.agents.events = Some(events);
    send.send(crate::shell::attach::Event::Connected { session: 1, name: "Probe".into(), run: None, level: None }).unwrap();
    s.agent_events();
    let edit = json!({ "calls": [{ "command": "symbol.set_fields", "args": { "edits": [{ "reference": "R1", "field": "Value", "value": "agent-4k7" }] } }] });
    let answer = agent_ask(&mut s, &send, "apply_batch", edit);
    assert!(activate(&mut s, 1));
    for now in [100.0, 200.0, 300.0] {
        s.ui.now = now;
        poll(&mut s, now);
    }
    assert!(activate(&mut s, 0));
    s.settle_proposal(true);
    assert!(answer.recv().unwrap().is_ok());
    assert!(activate(&mut s, 1));
    s.ui.now = 310.0;
    let read = agent_ask(&mut s, &send, "summary", json!({})).recv().unwrap().unwrap();
    assert!(read["text"].as_str().unwrap().contains("pic_programmer"), "{read}");
}
