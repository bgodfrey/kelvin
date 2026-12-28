use super::*;

fn agent_ask(s: &mut State, agent: &crate::shell::attach::Seat, tool: &str, args: serde_json::Value) -> std::sync::mpsc::Receiver<Result<serde_json::Value, String>> {
    let answer = agent.call(tool, args).unwrap();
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
    let agent = s.agents.door()(1, None);
    s.agent_events();
    let on_pic = agent_ask(&mut s, &agent, "summary", json!({})).recv().unwrap().unwrap();
    assert!(activate(&mut s, 1));
    assert!(s.agents.events.is_some(), "the window keeps the agent listener");
    s.ui.now = 10.0;
    let working = agent_ask(&mut s, &agent, "summary", json!({})).recv().unwrap().unwrap();
    assert_eq!(working, on_pic, "10 s after its last call the session still reads its own project");
    s.ui.now = 100.0;
    let moved = agent_ask(&mut s, &agent, "summary", json!({})).recv().unwrap().unwrap_err();
    assert!(moved.contains("design_changed") && moved.contains("pic_programmer") && moved.contains("ecc83"), "{moved}");
    let after_switch = agent_ask(&mut s, &agent, "summary", json!({})).recv().unwrap().unwrap();
    assert_ne!(after_switch, on_pic, "then it reads the project that is shown");
    s.ui.now = 200.0;
    assert!(activate(&mut s, 0));
    assert!(agent_ask(&mut s, &agent, "summary", json!({})).recv().unwrap().unwrap_err().contains("design_changed"));
    let back = agent_ask(&mut s, &agent, "summary", json!({})).recv().unwrap().unwrap();
    assert_eq!(back, on_pic, "and follows the window back");
    let ecc83_depth = {
        assert!(activate(&mut s, 1));
        let depth = s.engine.as_ref().unwrap().undo_depth();
        assert!(activate(&mut s, 0));
        depth
    };
    let edit = json!({ "calls": [{ "command": "symbol.set_fields", "args": { "edits": [{ "reference": "R1", "field": "Value", "value": "agent-4k7" }] } }] });
    let answer = agent_ask(&mut s, &agent, "apply_batch", edit);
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

    s.open_preferences();
    s.preferences.as_mut().unwrap().outside_review = crate::shell::model::AgentMode::ApplyThenReview;
    let settings = crate::test_ref::scratch("workspace-agent-review-mode");
    s.preferences_ok_in(Some(&settings));
    assert!(s.preferences.is_none(), "the preferences were saved");
    for (value, new_tab_first) in [("agent-10k", false), ("agent-22k", true)] {
        if new_tab_first {
            assert!(activate(&mut s, 0));
            park_and_add(&mut s);
        }
        let edit = json!({ "calls": [{ "command": "symbol.set_fields", "args": { "edits": [{ "reference": "R1", "field": "Value", "value": value }] } }] });
        let answer = agent_ask(&mut s, &agent, "apply_batch", edit);
        answer.try_recv().expect("the tab behind follows the saved review setting and waits for nobody").unwrap();
    }
    let _ = std::fs::remove_dir_all(&settings);
}

#[test]
fn a_cancel_reaches_the_proposal_in_the_tab_that_holds_it_while_another_tab_is_shown() {
    let (mut s, _, _) = two_projects("agent-cancel");
    assert!(activate(&mut s, 0));
    let agent = s.agents.door()(1, None);
    s.agent_events();
    let edit = json!({ "calls": [{ "command": "symbol.set_fields", "args": { "edits": [{ "reference": "R1", "field": "Value", "value": "agent-4k7" }] } }] });
    let answer = agent_ask(&mut s, &agent, "apply_batch", edit);
    assert!(activate(&mut s, 1));
    assert_eq!(tabs(&s)[0].agent.as_deref(), Some("Probe"));
    s.ui.now = 1000.0;
    agent.cancel();
    s.agent_events();
    poll(&mut s, 0.0);
    assert_eq!(answer.recv_timeout(std::time::Duration::from_secs(5)), Ok(Err("cancelled by the client".to_owned())));
    assert_eq!(tabs(&s)[0].agent, None, "the proposal is withdrawn in its own tab");
}
