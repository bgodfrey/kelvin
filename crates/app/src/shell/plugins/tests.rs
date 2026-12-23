use std::path::PathBuf;
use std::sync::mpsc::channel;

use kelvin_engine::core::Call;
use serde_json::{Value, json};

use super::super::{State, open};
use super::Panel;

const BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
	(footprint "R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222222") (at 110.13 110.27)
		(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333333") (effects (font (size 1 1))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444444") (effects (font (size 1 1))))
	)
)
"#;

const MOVE: &str = "const r = kelvin.footprint('R1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); return r.reference";

pub(super) fn opened(name: &str, script: &str) -> (State, PathBuf) {
    let dir = crate::test_ref::scratch(name);
    let board = dir.join("t.kicad_pcb");
    std::fs::write(&board, BOARD).unwrap();
    let plugin = kelvin_plugins::scaffold(&kelvin_plugins::project_plugins(&dir), "mover", None, "", kelvin_plugins::Runtime::Js).unwrap().dir;
    std::fs::write(plugin.join("index.js"), script).unwrap();
    let mut s = State::blank();
    s.install(open::open(&board, s.look(), None).unwrap());
    (s, plugin)
}

fn x(s: &State) -> i32 {
    s.engine.as_ref().unwrap().design().pcb().footprints[0].pos.x
}

fn run(s: &mut State) {
    let mut panel = Panel::of(&s.native, "mover", None);
    panel.fields[0].text = rune::TextEdit::new("R1");
    s.native.panel = Some(panel);
    s.run_panel_plugin();
    finish(s);
}

fn finish(s: &mut State) {
    while s.native.running() {
        s.step_plugin();
    }
}

#[test]
fn a_run_arrives_as_a_ghost_that_accept_applies_as_one_undo_step() {
    let (mut s, _) = opened("accept", MOVE);
    run(&mut s);
    assert_eq!(x(&s), 110_130_000);
    assert_eq!(s.ghost_board().unwrap().footprints[0].pos.x, 111_130_000);
    assert_eq!(s.doc.agent.proposal.as_ref().unwrap().summary, "Changes 1 footprint.");
    s.settle_proposal(false);
    assert!(s.ghost_board().is_none() && x(&s) == 110_130_000 && !s.engine.as_ref().unwrap().can_undo());
    run(&mut s);
    s.settle_proposal(true);
    assert_eq!((x(&s), s.engine.as_ref().unwrap().undo_depth()), (111_130_000, 1));
    let history = s.engine.as_ref().unwrap().query("history", &json!({})).unwrap();
    assert_eq!(history["entries"][0]["author"], json!({ "kind": "human" }));
}

#[test]
fn an_edit_drops_a_proposal_that_no_longer_fits() {
    let (mut s, _) = opened("stale", MOVE);
    run(&mut s);
    let edit = Call { command: "item.move".into(), args: json!({ "ids": ["22222222-2222-2222-2222-222222222222"], "dy": 1_000_000 }) };
    s.engine.as_mut().unwrap().apply_batch(&[edit]).unwrap();
    assert!(s.plugins_poll());
    assert!(s.agents.pending.is_none() && s.doc.agent.proposal.is_none() && x(&s) == 110_130_000);
}

#[test]
fn a_running_script_refuses_edits_and_cancel_leaves_the_design() {
    let (mut s, _) = opened("cancel", "const r = kelvin.footprint('R1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); for (;;) {}");
    s.native.panel = Some(Panel::of(&s.native, "mover", None));
    s.native.panel.as_mut().unwrap().fields[0].text = rune::TextEdit::new("R1");
    s.run_panel_plugin();
    for _ in 0..20 {
        s.step_plugin();
    }
    assert!(s.native.running() && s.engine.as_ref().unwrap().drafting());
    assert!(s.engine.as_mut().unwrap().undo().is_none());
    s.cancel_plugin_run();
    assert!(!s.native.running() && x(&s) == 110_130_000 && !s.engine.as_ref().unwrap().drafting());
    assert!(s.native.panel.as_ref().unwrap().said.as_ref().unwrap().cancelled);
}

#[test]
fn an_attached_agent_script_waits_for_the_user() {
    let (mut s, _) = opened("agent", MOVE);
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    let (reply, answer) = channel();
    s.plugin_agent_call(1, "execute", &json!({ "code": MOVE, "format": "json" }), reply);
    finish(&mut s);
    assert!(answer.try_recv().is_err() && s.agents.pending.is_some());
    s.settle_proposal(true);
    let report: Value = serde_json::from_str(answer.recv().unwrap().unwrap()["text"].as_str().unwrap()).unwrap();
    assert_eq!((report["result"].as_str(), report["applied"].as_bool()), (Some("R1"), Some(true)));
    let (reply, answer) = channel();
    s.plugin_agent_call(1, "execute", &json!({ "code": "return kelvin.footprint('R1').x" }), reply);
    finish(&mut s);
    let text = answer.recv().unwrap().unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.contains("result: 111130000"), "{text}");
    let history = s.engine.as_ref().unwrap().query("history", &json!({})).unwrap();
    assert_eq!(history["entries"][0]["author"], json!({ "kind": "agent", "name": "Probe" }));
}

const MOVE_THEN_BOM: &str = "kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)}); return kelvin.export.ibom().file";

fn writes_files(s: &mut State, plugin: &std::path::Path) -> PathBuf {
    let manifest = std::fs::read_to_string(plugin.join("kelvin-plugin.toml")).unwrap();
    std::fs::write(plugin.join("kelvin-plugin.toml"), manifest.replace("\"board.write\"]", "\"board.write\", \"files.write\"]")).unwrap();
    kelvin_plugins::trust(plugin).unwrap();
    let project = plugin.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    let registry = kelvin_plugins::Registry::new(Some(&project));
    s.native.adopt(super::watch::Found::of(&registry, vec!["mover".into()], Vec::new()));
    project.join("t-bom.html")
}

fn attached(s: &mut State, tool: &str, args: Value) -> Result<Value, String> {
    let (reply, answer) = channel();
    s.plugin_agent_call(1, tool, &args, reply);
    finish(s);
    answer.try_recv().expect("the call is answered without the user")
}

#[test]
fn an_attached_agent_exports_in_one_call_but_not_beside_its_own_unaccepted_change() {
    let (mut s, plugin) = opened("export-gate", MOVE_THEN_BOM);
    let bom = writes_files(&mut s, &plugin);
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    for (tool, args) in [("execute", json!({ "code": MOVE_THEN_BOM })), ("plugin", json!({ "action": "run", "id": "mover", "params": { "refs": "R1" } }))] {
        let refused = attached(&mut s, tool, args).unwrap_err();
        assert!(refused.contains("not accepted") && refused.contains("call execute again") && refused.contains("changed: nothing"), "{tool}: {refused}");
        assert!(!bom.exists() && s.agents.pending.is_none() && x(&s) == 110_130_000, "{tool}");
    }
    let previewed = attached(&mut s, "execute", json!({ "code": "return kelvin.export.ibom().would_write", "preview": true })).unwrap();
    assert!(previewed["text"].as_str().unwrap().contains("t-bom.html") && !bom.exists(), "{previewed}");
    let written = attached(&mut s, "execute", json!({ "code": "return kelvin.export.ibom().file" })).unwrap();
    assert!(written["text"].as_str().unwrap().contains("t-bom.html") && bom.is_file(), "{written}");

    s.doc.agent.mode = crate::shell::model::AgentMode::ApplyThenReview;
    let (reply, answer) = channel();
    s.plugin_agent_call(1, "execute", &json!({ "code": MOVE_THEN_BOM }), reply);
    while s.native.running() && s.agents.pending.is_none() {
        s.step_plugin();
    }
    assert!(answer.try_recv().unwrap().unwrap_err().contains("not accepted"));
    assert_eq!(x(&s), 110_130_000);

    let (mut s, plugin) = opened("review-export", &format!("kelvin.export.ibom(); {MOVE}"));
    let bom = writes_files(&mut s, &plugin);
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    s.doc.agent.mode = crate::shell::model::AgentMode::ApplyThenReview;
    let args = json!({ "action": "run", "id": "mover", "params": { "refs": "R1" } });
    for accept in [false, true] {
        let (reply, answer) = channel();
        s.plugin_agent_call(1, "plugin", &args, reply);
        let started = std::time::Instant::now();
        while s.native.running() && s.agents.pending.is_none() {
            assert!(started.elapsed().as_secs() < 30);
            s.step_plugin();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!bom.exists(), "a file reached disk before approval");
        use crate::shell::keymap::Action;
        s.run(if accept { Action::AcceptProposal } else { Action::RejectProposal });
        finish(&mut s);
        assert_eq!(bom.exists(), accept);
        assert_eq!(x(&s), 110_130_000);
        if accept {
            assert!(s.ghost_board().is_some());
            s.settle_proposal(true);
            assert_eq!(x(&s), 111_130_000);
        }
        assert_eq!(answer.try_recv().unwrap().is_ok(), accept);
    }
}

#[test]
fn a_run_the_user_starts_writes_its_files_while_its_change_waits_for_review() {
    let (mut s, plugin) = opened("user-export", MOVE_THEN_BOM);
    let bom = writes_files(&mut s, &plugin);
    run(&mut s);
    assert!(bom.is_file() && s.agents.pending.is_some() && x(&s) == 110_130_000);
}

fn tested(s: &mut State, plugin: &std::path::Path, script: &str) -> String {
    let manifest = std::fs::read_to_string(plugin.join("kelvin-plugin.toml")).unwrap();
    std::fs::write(plugin.join("kelvin-plugin.toml"), manifest.replace("\"board.write\"]", "\"board.write\", \"files.write\", \"programs.open\"]")).unwrap();
    std::fs::write(plugin.join("index.js"), script).unwrap();
    kelvin_plugins::trust(plugin).unwrap();
    let (reply, answer) = channel();
    s.plugin_agent_call(1, "plugin", &json!({ "action": "test", "dir": plugin, "params": { "refs": "R1" } }), reply);
    while !s.native.tests.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(10));
        s.take_plugin_tests();
    }
    answer.try_recv().expect("the call is answered").map_or_else(|error| error, |value| value["text"].as_str().unwrap().to_string())
}

#[test]
fn a_test_an_attached_agent_asks_for_goes_through_the_gate_of_its_runs() {
    let (mut s, plugin) = opened("test-gate", MOVE);
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    crate::shell::attach::level::allow_every_level(&mut s);
    let said = tested(&mut s, &plugin, "kelvin.export.model({format: 'glb'}); return kelvin.blender.open({model: '3d/t.glb', render: true}).script");
    assert!(said.contains("not allowed for an attached agent"), "{said}");
    let said = tested(&mut s, &plugin, "const r = kelvin.footprint('R1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); return kelvin.export.ibom().file");
    assert!(said.contains("not accepted"), "{said}");
    let ask = |s: &mut State, args: Value| {
        let (reply, answer) = channel();
        s.plugin_agent_call(1, "plugin", &args, reply);
        while !s.native.tests.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.take_plugin_tests();
        }
        answer.try_recv().expect("the call is answered").map_or_else(|error| error, |value| value["text"].as_str().unwrap().to_string())
    };
    let said = ask(&mut s, json!({ "action": "test", "id": "blender", "params": { "render": true, "open": false }, "preview": true }));
    assert!(said.contains("not allowed for an attached agent"), "{said}");
    let elsewhere = crate::test_ref::scratch("test-gate-elsewhere");
    let stray = kelvin_plugins::scaffold(&elsewhere, "stray", None, "", kelvin_plugins::Runtime::Js).unwrap().dir;
    std::fs::write(stray.join("index.js"), "return 'ran the stray plugin'").unwrap();
    let said = ask(&mut s, json!({ "action": "test", "dir": stray, "params": { "refs": "R1" } }));
    assert!(said.contains("no installed plugin is in this folder") && !said.contains("ran the stray plugin"), "{said}");
}

#[test]
fn an_attached_agent_names_only_files_of_the_project_and_the_user_names_any() {
    let (mut s, plugin) = opened("file-params", "return kelvin.panel.plan({columns: 2, also: params.other}).boards.length");
    let project = plugin.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
    let outside = crate::test_ref::scratch("file-params-outside");
    std::fs::write(outside.join("secret.kicad_pcb"), BOARD).unwrap();
    std::fs::write(project.join("second.kicad_pcb"), BOARD).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.join("secret.kicad_pcb"), project.join("link.kicad_pcb")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(outside.join("secret.kicad_pcb"), project.join("link.kicad_pcb")).unwrap();
    let manifest = std::fs::read_to_string(plugin.join("kelvin-plugin.toml")).unwrap();
    let manifest = manifest.split("[[params]]").next().unwrap().replace("\"board.write\"]", "\"board.write\", \"files.read\"]");
    std::fs::write(plugin.join("kelvin-plugin.toml"), format!("{manifest}[[params]]\nname = \"other\"\nkind = \"file\"\n")).unwrap();
    kelvin_plugins::trust(&plugin).unwrap();
    let registry = kelvin_plugins::Registry::new(Some(&project));
    s.native.adopt(super::watch::Found::of(&registry, vec!["mover".into()], Vec::new()));
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    let ask = |s: &mut State, action: &str, named: &str| {
        let (reply, answer) = channel();
        s.plugin_agent_call(1, "plugin", &json!({ "action": action, "id": "mover", "params": { "other": named } }), reply);
        finish(s);
        while !s.native.tests.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.take_plugin_tests();
        }
        answer.try_recv().expect("the call is answered").map_or_else(|error| error, |value| value["text"].as_str().unwrap().to_string())
    };
    let secret = outside.join("secret.kicad_pcb").display().to_string();
    for action in ["run", "test"] {
        for named in [secret.as_str(), "../file-params-outside/secret.kicad_pcb", "link.kicad_pcb"] {
            let said = ask(&mut s, action, named);
            assert!(said.contains("not a file inside the project folder"), "{action} {named}: {said}");
        }
        let inside = project.join("second.kicad_pcb").display().to_string();
        for named in ["second.kicad_pcb", inside.as_str()] {
            let said = ask(&mut s, action, named);
            assert!(!said.contains("error"), "{action} {named}: {said}");
        }
    }
    let mut panel = Panel::of(&s.native, "mover", None);
    panel.fields[0].text = rune::TextEdit::new(&secret);
    s.native.panel = Some(panel);
    s.run_panel_plugin();
    finish(&mut s);
    let said = s.native.panel.as_ref().and_then(|panel| panel.said.as_ref()).expect("the panel shows what the run said");
    assert!(said.failure.is_none() && !said.cancelled);
}

fn reread(s: &mut State, plugin: &std::path::Path, removed: Vec<String>) {
    let project = plugin.parent().unwrap().parent().unwrap().parent().unwrap();
    let registry = kelvin_plugins::Registry::new(Some(project));
    s.native.adopt(super::watch::Found::of(&registry, Vec::new(), removed));
}

#[test]
fn opening_the_panel_of_a_project_plugin_with_no_fields_does_not_run_it() {
    let (mut s, plugin) = opened("no-auto-run", MOVE);
    let manifest = std::fs::read_to_string(plugin.join("kelvin-plugin.toml")).unwrap();
    std::fs::write(plugin.join("kelvin-plugin.toml"), manifest.split("[[params]]").next().unwrap()).unwrap();
    reread(&mut s, &plugin, Vec::new());
    s.open_plugin("mover", &mut rune::Tx::default());
    let panel = s.native.panel.as_ref().expect("the panel is open");
    assert!(panel.fields.is_empty() && panel.said.is_none() && !s.native.running());
}

#[test]
fn cancel_during_a_long_call_ends_the_run_promptly() {
    let dir = crate::test_ref::scratch("slow-cancel");
    let board = dir.join("slow-t.kicad_pcb");
    std::fs::write(&board, BOARD).unwrap();
    let plugin = kelvin_plugins::scaffold(&kelvin_plugins::project_plugins(&dir), "mover", None, "", kelvin_plugins::Runtime::Js).unwrap().dir;
    std::fs::write(plugin.join("index.js"), "kelvin.drc(); return 1").unwrap();
    let mut s = State::blank();
    s.install(open::open(&board, s.look(), None).unwrap());
    s.set_view(crate::shell::View::Board);
    s.first_frame = true;
    s.waker = Some(std::sync::Arc::new(|| {}));
    let mut panel = Panel::of(&s.native, "mover", None);
    panel.fields[0].text = rune::TextEdit::new("R1");
    s.native.panel = Some(panel);
    unsafe { std::env::set_var("KELVIN_SLOW_BOARD", "slow-t.kicad_pcb") };
    s.run_panel_plugin();
    let started = std::time::Instant::now();
    loop {
        assert!(started.elapsed().as_secs() < 30, "the script never reached an engine call");
        s.step_plugin();
        if s.away.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let pressed = std::time::Instant::now();
    s.cancel_plugin_run();
    assert!(s.native.run.as_ref().is_some_and(|run| run.stopping()), "the panel must say Stopping while the worker is away");
    while s.native.running() {
        assert!(pressed.elapsed().as_secs() < 30, "the cancelled run never ended");
        s.take_engine_back();
        s.step_plugin();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let elapsed = pressed.elapsed();
    unsafe { std::env::remove_var("KELVIN_SLOW_BOARD") };
    assert!(elapsed < std::time::Duration::from_secs(1), "the run ended {elapsed:?} after Cancel");
    assert!(s.native.panel.as_ref().unwrap().said.as_ref().unwrap().cancelled, "the panel must say Stopped");
}

#[test]
fn contract_a_test_an_attached_agent_asks_for_holds_the_preview_script_to_the_agents_level() {
    let (mut s, plugin) = opened("test-preview-level", MOVE);
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    let manifest = std::fs::read_to_string(plugin.join("kelvin-plugin.toml")).unwrap();
    std::fs::write(plugin.join("kelvin-plugin.toml"), format!("preview = \"preview.js\"\n{manifest}")).unwrap();
    let done = "return {shapes: [], facts: [], problems: []}";
    std::fs::write(plugin.join("preview.js"), format!("kelvin.blender.open({{model: 't.glb'}}); {done}")).unwrap();
    let refused = tested(&mut s, &plugin, "return 1");
    assert!(refused.contains("needs level all") && refused.contains("kelvin.blender.open"), "{refused}");
    std::fs::write(plugin.join("preview.js"), done).unwrap();
    let ran = tested(&mut s, &plugin, "return 1");
    assert!(ran.contains("passed") && ran.contains("preview"), "{ran}");
}
