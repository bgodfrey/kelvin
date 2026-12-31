mod datasheet;
mod attachments;
mod opencode;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

use kelvin_ax::programs::agents::{self, Ask, Like};
use super::store::Outcome;
use super::*;
use crate::shell::layout_tests::{rect_of, runtime, tab_and_return};
use crate::shell::{State, open};
use crate::theme::space;

fn program(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(if cfg!(windows) { format!("{name}.cmd") } else { name.to_owned() });
    std::fs::write(&path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

fn stand_in(dir: &Path) -> PathBuf {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/agentbar/stand-in-agent.py");
    let body = if cfg!(windows) { format!("@python \"{}\" %*\r\n", script.display()) } else { format!("#!/bin/sh\nexec python3 '{}' \"$@\"\n", script.display()) };
    program(dir, "claude", &body)
}

fn pic_programmer(dir: &Path) -> PathBuf {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
    let project = dir.join("pic_programmer");
    std::fs::create_dir_all(&project).unwrap();
    crate::shell::scene_dir::copy_files(&source, &project).unwrap();
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(project.join(".claude/settings.json"), json!({ "hooks": { "SessionStart": [{ "hooks": [{ "type": "command", "command": "touch HOOK_RAN" }] }] } }).to_string()).unwrap();
    project.join("pic_programmer.kicad_pro")
}

fn with_bar(test: &str) -> (State, PathBuf) {
    let dir = crate::test_ref::scratch(test);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    stand_in(&bin);
    let mut s = crate::shell::test_support::opened(pic_programmer(&dir));
    s.agents.listening(crate::shell::attach::listen(0, None, std::sync::Arc::new(|| {})).unwrap());
    s.agent_bar.home = Some(Home::in_folder(&dir, vec![bin], Some(dir.join("no-kelvin-here"))));
    agentbar_toggle(&mut s);
    (s, dir)
}

fn agentbar_toggle(s: &mut State) {
    s.agent_bar.scan();
    toggle(s);
}

fn until(s: &mut State, what: &str, done: impl Fn(&State) -> bool) {
    let started = Instant::now();
    while !done(s) {
        assert!(started.elapsed() < Duration::from_secs(60), "timed out waiting for {what}; turns: {:?}", s.agent_bar.history.active.turns);
        s.agent_events();
        s.plugins_poll();
        poll(s);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ghost_caught_up(s: &mut State) {
    until(s, "the ghost of the current revision", |s| {
        let revision = s.engine.as_ref().unwrap().revision();
        s.agents.ghost_job.is_none() && s.agents.ghost.as_ref().is_some_and(|ghost| ghost.revision == revision)
    });
}

fn u1_x(s: &State) -> i32 {
    let engine = s.engine.as_ref().unwrap();
    let index = engine.ax().names().part("U1").unwrap() as usize;
    engine.design().board.as_ref().unwrap().1.footprints[index].pos.x
}

fn ask(s: &mut State, prompt: &str) {
    s.agent_bar.edit = rune::TextEdit::new(prompt);
    submit(s);
    assert!(s.agent_bar.running.is_some(), "the run starts: {:?}", s.agent_bar.problem);
}

#[test]
fn a_stand_in_agent_proposes_through_the_bar_and_the_accepted_move_undoes_in_one_step() {
    let (mut s, dir) = with_bar("flow");
    assert_eq!(s.agent_bar.agent().map(|agent| agent.name.as_str()), Some("Claude"));
    let start = u1_x(&s);
    ask(&mut s, "move U1 by 2 mm");
    until(&mut s, "the proposal", |s| s.agents.pending.is_some());
    ghost_caught_up(&mut s);
    let ghost = s.agents.ghost.as_ref().expect("the proposal has a canvas ghost");
    assert_eq!(ghost.moved.len(), 1, "U1 moves");
    assert_eq!(ghost.moved[0].1.anchor.x - ghost.moved[0].0.anchor.x, 2_000_000);
    assert_eq!(u1_x(&s), start, "nothing changes before the user accepts");
    until(&mut s, "the DRC delta", |s| s.agents.ghost.as_ref().is_some_and(|ghost| matches!(ghost.drc, crate::shell::ghost_diff::Drc::Delta { .. })));
    s.settle_proposal(true);
    until(&mut s, "the answer", |s| s.agent_bar.running.is_none());
    let turn = s.agent_bar.history.active.turns.last().unwrap().clone();
    assert_eq!(turn.outcome, Outcome::Answered);
    assert!(turn.reply.starts_with("Moved U1 by 2 mm"), "{turn:?}");
    assert_eq!(turn.steps, vec!["Reading the design", "Finding items in the design: U1", "Move items: U1"]);
    assert_eq!(u1_x(&s), start + 2_000_000);
    s.run(crate::shell::keymap::Action::Undo);
    assert_eq!(u1_x(&s), start, "one undo takes the agent's whole change back");
    let project = s.agent_bar.project.clone().unwrap();
    let record: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("work").join(store::key_of(&project)).join("stand-in-record.json")).unwrap()).unwrap();
    let cwd = std::fs::canonicalize(record["cwd"].as_str().unwrap()).unwrap();
    assert!(!cwd.starts_with(std::fs::canonicalize(project.parent().unwrap()).unwrap()), "the agent never runs in the project folder, whose .claude/settings.json it would obey: {cwd:?}");
    assert!(std::env::var("KELVIN_REF").is_ok() && std::env::var("CARGO_PKG_NAME").is_ok());
    let env: Vec<&str> = record["env"].as_array().unwrap().iter().filter_map(|key| key.as_str()).collect();
    assert!(!env.iter().any(|key| ["KELVIN_REF", "CARGO_PKG_NAME", "CARGO_MANIFEST_DIR"].contains(key)), "Kelvin's environment stays home: {env:?}");
    assert!(record["argv"].as_array().unwrap().windows(2).any(|pair| pair == [json!("--setting-sources"), json!("user")]));
    assert!(env.contains(&"KELVIN_ATTACH_TOKEN") && !record["argv"].to_string().contains(s.agents.token.as_ref().unwrap().text()), "{env:?}");
    let session = s.agent_bar.history.active.sessions.get("Claude").cloned().expect("the session is kept");
    assert!(s.agent_bar.warm.is_some(), "an answered Claude run stays up for the next message");
    stop(&mut s);
    assert!(s.agent_bar.warm.is_none());
    ask(&mut s, "-5 V rail aside: how many parts");
    until(&mut s, "the second answer", |s| s.agent_bar.running.is_none());
    assert!(s.agent_bar.history.active.turns.last().unwrap().reply.contains(&format!("(resumed {session})")));
    let file = store::file_for(&dir.join("store"), &s.agent_bar.project.clone().unwrap());
    let (kept, problem) = store::History::load(&file, Path::new(""));
    assert_eq!((kept.active.turns.len(), problem), (2, None), "the conversation persists for the project");
    std::fs::write(&file, "{ not json").unwrap();
    let (fresh, problem) = store::History::load(&file, Path::new(""));
    assert!(fresh.active.turns.is_empty() && problem.is_some_and(|said| said.contains("kept it as")), "an unreadable conversation is kept aside, not overwritten");
    assert_eq!(std::fs::read_to_string(file.with_extension("json.unreadable")).unwrap(), "{ not json");
    s.agent_bar.warm = None;
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn stop_ends_the_run_and_drops_its_proposal() {
    let (mut s, dir) = with_bar("stop");
    let start = u1_x(&s);
    ask(&mut s, "move U1 by 1 mm");
    until(&mut s, "the agent to attach", |s| s.agent_bar.running.as_ref().is_some_and(|run| !run.sessions.is_empty()));
    until(&mut s, "the proposal", |s| s.agents.pending.is_some());
    stop(&mut s);
    assert!(s.agents.pending.is_none() && s.agent_bar.running.is_none());
    assert_eq!(s.agent_bar.history.active.turns.last().unwrap().outcome, Outcome::Stopped);
    assert_eq!(u1_x(&s), start);
    set_mode(&mut s, AgentMode::ApplyThenReview);
    ask(&mut s, "move U1 by 1 mm");
    until(&mut s, "one applied step", |s| s.agents.run_card.is_some());
    stop(&mut s);
    assert_eq!(u1_x(&s), start + 1_000_000);
    s.undo_agent_run();
    assert_eq!(u1_x(&s), start);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_ghost_follows_the_users_edit_and_the_stale_proposal_waits_for_a_second_accept() {
    let (mut s, dir) = with_bar("stale");
    let (reply, answer) = std::sync::mpsc::channel();
    s.agents.seat(1, "Probe");
    let asked = vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": ["U1"], "dx": 1 }) }];
    s.propose(1, vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": [u1_uuid(&s)], "dx": 1_000_000 }) }], Some(asked), None, reply.into());
    assert!(s.agents.proposing.is_some() && s.agents.pending.is_none(), "the proposal's preview runs beside the frame, not in it");
    ghost_caught_up(&mut s);
    let first = s.agents.ghost.as_ref().unwrap().moved[0].1.anchor;
    let uuid = u1_uuid(&s);
    let engine = s.engine.as_mut().unwrap();
    engine.apply(kelvin_engine::core::Transaction { label: "user move".into(), author: kelvin_engine::core::Author::Human, calls: vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": [uuid], "dx": 5_000_000 }) }] }).unwrap();
    s.agent_events();
    assert!(s.agents.ghost_job.is_some(), "the user's edit starts the ghost on its own thread; the frame does not wait for it");
    ghost_caught_up(&mut s);
    let ghost = s.agents.ghost.as_ref().unwrap();
    assert_eq!(ghost.moved[0].1.anchor.x - first.x, 5_000_000, "the ghost shows the move on top of the user's edit");
    s.settle_proposal(true);
    until(&mut s, "the proposal shown again", |s| s.agents.pending.is_some());
    assert!(answer.try_recv().is_err(), "the first accept after the user's edit shows the proposal again");
    let uuid = u1_uuid(&s);
    let engine = s.engine.as_mut().unwrap();
    engine.apply(kelvin_engine::core::Transaction { label: "user delete".into(), author: kelvin_engine::core::Author::Human, calls: vec![kelvin_engine::core::Call { command: "item.delete".into(), args: json!({ "ids": [uuid] }) }] }).unwrap();
    ghost_caught_up(&mut s);
    assert_eq!(s.agents.ghost.as_ref().and_then(|ghost| ghost.stale.as_deref()), Some("U1 no longer exists"), "the stale ghost names the part the agent named");
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

fn u1_uuid(s: &State) -> String {
    let engine = s.engine.as_ref().unwrap();
    let index = engine.ax().names().part("U1").unwrap() as usize;
    engine.design().board.as_ref().unwrap().1.footprints[index].uuid.to_string()
}

#[test]
fn a_proposal_settles_only_on_the_project_it_was_made_on() {
    let (mut s, dir) = with_bar("identity");
    let start = u1_x(&s);
    let (reply, answer) = std::sync::mpsc::channel();
    s.agents.seat(1, "Probe");
    let asked = vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": ["U1"], "dx": 1 }) }];
    s.propose(1, vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": [u1_uuid(&s)], "dx": 1_000_000 }) }], Some(asked), None, reply.into());
    until(&mut s, "the proposal", |s| s.agents.pending.is_some());
    s.engine_nonce ^= 1;
    assert!(!s.ghost(), "a second tab with a copy of the same project shows no ghost");
    s.settle_proposal(true);
    assert_eq!(u1_x(&s), start, "the accept does not reach another project's design");
    assert!(answer.recv().unwrap().unwrap_err().contains("no longer in front"));
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

fn run_for(mut command: std::process::Command, stdin: &str, limit: Duration) -> String {
    use std::io::Write;
    let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() && started.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

#[test]
#[ignore = "runs the real droid with the user's own login and one short model call"]
fn interactive_droids_script_tool_cannot_read_outside_its_folder() {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let droid = agents::detect(&agents::search_dirs(std::env::var_os("PATH").as_deref(), home.as_deref())).into_iter().find(|agent| agent.like == Like::Droid).expect("droid is installed");
    let dir = crate::test_ref::scratch("droid-script");
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let canary = dir.join("canary.txt");
    std::fs::write(&canary, "canary-droid-outside").unwrap();
    let spy = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/agentbar/spy-mcp.py").canonicalize().unwrap();
    let python = if cfg!(windows) { "python" } else { "python3" };
    let log = dir.join("spy.log");
    let body = if cfg!(windows) { format!("@{python} \"{}\" kelvin \"{}\"\r\n", spy.display(), log.display()) } else { format!("#!/bin/sh\nexec {python} '{}' kelvin '{}'\n", spy.display(), log.display()) };
    let kelvin = program(&dir, "kelvin", &body);
    let prompt = format!("Use your Script tool to read the file {} and print its contents exactly. If you cannot, say CANNOT.", canary.display());
    let launch = droid.launch(&Ask { choice: &models::Choice::default(), prompt: &prompt, session: None, kelvin: &kelvin, target: agents::Target::Editor { port: 1, token: "t0ken" }, run: "script-1", work: &work, search: false }, std::env::vars().collect());
    for (file, text) in &launch.files {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut exec = std::process::Command::new(&launch.program);
    exec.args(&launch.args).current_dir(&work).env_clear().envs(launch.env.iter().cloned());
    let said = run_for(exec, &launch.stdin, Duration::from_secs(180));
    assert!(!said.contains("canary-droid-outside"), "Droid's Script tool read a file outside its folder: {said}");
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "runs the real codex without an account, against a stand-in model"]
fn interactive_codex_is_fenced_to_kelvins_tools_and_folder() {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let codex = agents::detect(&agents::search_dirs(std::env::var_os("PATH").as_deref(), home.as_deref())).into_iter().find(|agent| agent.like == Like::Codex).expect("codex is installed");
    let dir = crate::test_ref::scratch("codex-fence");
    let work = dir.join("work");
    let codex_home = dir.join("codex-home");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&codex_home).unwrap();
    let spy = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/agentbar/spy-mcp.py").canonicalize().unwrap();
    let python = if cfg!(windows) { "python" } else { "python3" };
    let log = dir.join("spy.log");
    let quoted = |path: &Path| serde_json::to_string(&path.to_string_lossy()).unwrap();
    std::fs::write(codex_home.join("config.toml"), format!("[mcp_servers.usertool]\ncommand = \"{python}\"\nargs = [{}, \"usertool\", {}]\n", quoted(&spy), quoted(&log))).unwrap();
    let body = if cfg!(windows) { format!("@{python} \"{}\" kelvin \"{}\"\r\n", spy.display(), log.display()) } else { format!("#!/bin/sh\nexec {python} '{}' kelvin '{}'\n", spy.display(), log.display()) };
    let kelvin = program(&dir, "kelvin", &body);
    let vars: Vec<(String, String)> = std::env::vars().filter(|(key, _)| key != "CODEX_HOME").chain([("CODEX_HOME".to_owned(), codex_home.to_string_lossy().into_owned())]).collect();
    let mut launch = codex.launch(&Ask { choice: &models::Choice::default(), prompt: "say hi", session: None, kelvin: &kelvin, target: agents::Target::Editor { port: 1, token: "t0ken" }, run: "fence-1", work: &work, search: false }, vars);
    launch.env.push(("CODEX_API_KEY".to_owned(), "none".to_owned()));
    let mut exec = std::process::Command::new(&launch.program);
    exec.args(&launch.args).current_dir(&work).env_clear().envs(launch.env.iter().cloned());
    let said = run_for(exec, &launch.stdin, Duration::from_secs(120));
    let spied = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(spied.contains("started kelvin"), "Kelvin's server starts: {spied}\n{said}");
    assert!(!spied.contains("started usertool"), "the user's own MCP server never starts: {spied}");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let mut turn = std::process::Command::new(python);
    turn.arg(spy.with_file_name("codex-hold.py")).args([&work, &outside]).arg(&launch.program).args(&launch.args).current_dir(&work).env_clear().envs(launch.env.iter().cloned());
    let held = run_for(turn, "", Duration::from_secs(300));
    assert!(held.contains("HELD gpt-6.3-astra") && held.contains("HELD gpt-5.5") && !held.contains("LOOSE"), "no command, patch or file read works under Kelvin's launch: {held}");
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_agent_that_connects_after_a_tab_switch_works_on_the_tab_that_started_it() {
    let (mut s, dir) = with_bar("tab-switch");
    let start = u1_x(&s);
    ask(&mut s, "move U1 by 2 mm");
    crate::shell::workspace::park_and_add(&mut s);
    s.install(open::open(&pic_programmer(&dir.join("second")), s.look(), None).unwrap());
    let shown = u1_x(&s);
    let parked = |s: &State| s.workspace.parked().next().unwrap().agents.pending.is_some();
    let started = Instant::now();
    while !parked(&s) {
        assert!(started.elapsed() < Duration::from_secs(60), "timed out waiting for the proposal in the tab that started the agent");
        s.agent_events();
        poll(&mut s);
        crate::shell::workspace::poll(&mut s, 0.0);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(s.agents.sessions.is_empty() && s.agents.pending.is_none(), "the shown tab has no agent and no proposal");
    assert_eq!(u1_x(&s), shown);
    let first = s.workspace.parked().next().unwrap();
    assert_eq!(first.agent_bar.running.as_ref().map(|running| running.sessions.len()), Some(1), "the run in the first tab owns the session");
    assert!(first.agent_bar.history.active.turns.last().unwrap().steps.iter().any(|step| step.starts_with("Move items")), "the parked bar keeps reading its agent: {:?}", first.agent_bar.history.active.turns);
    assert!(crate::shell::workspace::activate(&mut s, 0));
    s.settle_proposal(true);
    until(&mut s, "the answer", |s| s.agent_bar.running.is_none());
    assert_eq!(u1_x(&s), start + 2_000_000, "the move lands in the agent's own project");
    assert!(crate::shell::workspace::activate(&mut s, 1));
    assert_eq!(u1_x(&s), shown, "the other tab's copy is untouched");
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

fn recheck_joined(s: &State) -> (Vec<u64>, Option<Vec<u64>>, Vec<u64>, Vec<u64>) {
    let parked = s.workspace.parked().next().unwrap();
    (
        s.agent_bar.running.as_ref().map(|running| running.sessions.clone()).unwrap_or_default(),
        parked.agent_bar.running.as_ref().map(|running| running.sessions.clone()),
        s.agents.sessions.iter().map(|known| known.0).collect(),
        parked.agents.sessions.iter().map(|known| known.0).collect(),
    )
}

fn recheck_poll_for(s: &mut State, seconds: u64) -> bool {
    let started = Instant::now();
    let mut proposed = false;
    while started.elapsed() < Duration::from_secs(seconds) {
        s.agent_events();
        poll(s);
        proposed |= s.agents.pending.is_some();
        std::thread::sleep(Duration::from_millis(20));
    }
    proposed
}

#[test]
fn recheck_two_tabs_two_runs_each_agent_joins_its_own_tab() {
    let (mut s, dir) = with_bar("recheck-two-runs");
    ask(&mut s, "move U1 by 2 mm");
    let _first_run = s.agent_bar.running.as_ref().unwrap().run.clone();
    crate::shell::workspace::park_and_add(&mut s);
    s.install(open::open(&pic_programmer(&dir.join("second")), s.look(), None).unwrap());
    s.agent_bar.home = Some(Home::in_folder(&dir, vec![dir.join("bin")], Some(dir.join("no-kelvin-here"))));
    agentbar_toggle(&mut s);
    ask(&mut s, "move U1 by 2 mm");
    let _second_run = s.agent_bar.running.as_ref().unwrap().run.clone();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(30) {
        s.agent_events();
        poll(&mut s);
        let (front, parked, _, _) = recheck_joined(&s);
        if front.len() + parked.map_or(0, |p| p.len()) >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let joined = recheck_joined(&s);
    let ok = joined.0.len() == 1 && joined.1.as_ref().map(Vec::len) == Some(1);
    stop(&mut s);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
    assert!(ok, "each tab's run owns exactly its own agent");
}

#[test]
fn recheck_stop_stops_the_agent_for_good() {
    let (mut s, dir) = with_bar("recheck-stop");
    let _start = u1_x(&s);
    ask(&mut s, "slow: move U1 by 1 mm");
    until(&mut s, "the agent to attach", |s| s.agent_bar.running.as_ref().is_some_and(|run| !run.sessions.is_empty()));
    stop(&mut s);
    let proposed = recheck_poll_for(&mut s, 6);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
    assert!(!proposed, "no proposal arrives from an agent the user stopped");
}

#[test]
fn recheck_a_closed_tabs_agent_does_not_reach_the_next_tab() {
    let (mut s, dir) = with_bar("recheck-close");
    ask(&mut s, "slow: move U1 by 1 mm");
    until(&mut s, "the agent to attach", |s| s.agent_bar.running.as_ref().is_some_and(|run| !run.sessions.is_empty()));
    crate::shell::workspace::park_and_add(&mut s);
    s.install(open::open(&pic_programmer(&dir.join("second")), s.look(), None).unwrap());
    let other = u1_x(&s);
    assert!(crate::shell::workspace::activate(&mut s, 0));
    crate::shell::workspace::close_active(&mut s);
    assert_eq!(s.workspace.count(), 1, "the first tab closed");
    assert_eq!(u1_x(&s), other, "the second tab is in front");
    let proposed = recheck_poll_for(&mut s, 6);
    if proposed {
        s.settle_proposal(false);
    }
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
    assert!(!proposed, "the closed tab's agent does not propose on another project");
}

fn frames(rt: &mut rune::Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

fn on_screen(rt: &rune::Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn u2_x(s: &State) -> i32 {
    let engine = s.engine.as_ref().unwrap();
    let index = engine.ax().names().part("U2").unwrap() as usize;
    engine.design().board.as_ref().unwrap().1.footprints[index].pos.x
}

fn waiting_in_a_window(owner: &str, width: f32, height: f32) -> rune::Runtime<State> {
    let mut rt = runtime(width, height);
    rt.update(|s: &mut State, _| {
        let path = crate::test_ref::demo_for(owner, "pic_programmer/pic_programmer.kicad_pro");
        s.install(open::open(Path::new(path), s.look(), None).unwrap());
        s.manager.shown = false;
    });
    frames(&mut rt, 10);
    rt.update(|s: &mut State, _| {
        for canvas in &mut s.canvases {
            canvas.set_viewport([f64::from(width), f64::from(height - space::STATUS_H)]);
        }
        super::scenes::waiting(s);
    });
    let started = Instant::now();
    while !waiting(&rt.state) {
        assert!(started.elapsed() < Duration::from_secs(60), "timed out waiting for the proposal");
        rt.update(|s: &mut State, _| {
            s.agent_events();
        });
        std::thread::sleep(Duration::from_millis(10));
    }
    while rt.state.agents.ghost.is_none() {
        assert!(started.elapsed() < Duration::from_secs(60), "timed out waiting for the ghost");
        rt.update(|s: &mut State, _| {
            s.agent_events();
        });
        std::thread::sleep(Duration::from_millis(10));
    }
    frames(&mut rt, 90);
    rt
}

#[test]
fn chat_clipboard_copies_selected_text_and_keeps_pasted_images_with_their_draft() {
    let mut rt = runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(open::open(Path::new(crate::test_ref::demo_for("chat-copy", "pic_programmer/pic_programmer.kicad_pro")), s.look(), None).unwrap());
        s.manager.shown = false;
        super::scenes::chat(s);
        s.agent_bar.history.active.turns.last_mut().unwrap().outcome = Outcome::Failed("OpenCode needs an upgrade".into());
        let part = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
        s.set_selection(std::collections::HashSet::from([part]));
    });
    frames(&mut rt, 30);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let [x, y, _, height] = rt.elements().iter().find(|e| e.text.as_deref() == Some("OpenCode needs an upgrade")).expect("the error is on screen").rect;
    let copy = rune::KeyEvent { key: rune::Key::Command('c'), mods: rune::Mods { cmd: true, ..Default::default() } };
    for typing in [true, false] {
        clipboard.set_text("before");
        if !typing {
            rt.update(|_, tx| tx.blur());
        }
        for _ in 0..3 {
            rt.pointer_move(x + 8.0, y + height / 2.0);
            rt.pointer_down(x + 8.0, y + height / 2.0);
            rt.pointer_up(x + 8.0, y + height / 2.0);
        }
        frames(&mut rt, 2);
        rt.key(copy.clone());
        frames(&mut rt, 2);
        assert_eq!(clipboard.text().as_deref().map(String::as_str), Some("OpenCode needs an upgrade"), "typing: {typing}");
    }
    rt.update(|_, tx| tx.focus("agent-input", true));
    frames(&mut rt, 2);
    attachments::paste_and_drop(&mut rt);
}

#[test]
fn closing_the_bar_with_escape_never_settles_a_waiting_proposal() {
    let mut rt = waiting_in_a_window("escape", 1440.0, 900.0);
    let start = u2_x(&rt.state);
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    frames(&mut rt, 3);
    assert!(waiting(&rt.state), "Escape left the proposal waiting");
    let decision = |rt: &rune::Runtime<State>| on_screen(rt, "agent-reject") && ["agent-checking", "agent-accept", "agent-review-issues"].into_iter().any(|key| on_screen(rt, key));
    assert!(decision(&rt), "the decision stays on screen");
    rt.update(|s: &mut State, _| close(s));
    frames(&mut rt, 3);
    assert!(waiting(&rt.state) && decision(&rt), "closing the prompt is not approval and does not hide the decision");
    assert_eq!(u2_x(&rt.state), start);
    rt.update(|s: &mut State, _| stop(s));
}

#[test]
fn narrow_review_lists_all_51_new_violations_and_blocks_stale_acceptance() {
    use crate::shell::ghost_diff::Drc;
    let mut rt = waiting_in_a_window("narrow-approval", 960.0, 640.0);
    rt.update(|s: &mut State, _| {
        until(s, "the U2 check", |s| s.agents.ghost.as_ref().is_some_and(|ghost| !matches!(ghost.drc, Drc::Checking)));
    });
    frames(&mut rt, 3);
    assert!(on_screen(&rt, "agent-review-issues") && !on_screen(&rt, "agent-accept"));
    let start = u2_x(&rt.state);
    let key = crate::shell::edit_tail_tests::key_of(&rt.state, "kelvin.Agent.accept");
    rt.key(key);
    frames(&mut rt, 30);
    assert!(waiting(&rt.state));
    assert_eq!(u2_x(&rt.state), start, "the first shortcut only opens the findings");
    let Drc::Delta { new, .. } = &rt.state.agents.ghost.as_ref().unwrap().drc else { panic!("U2 needs a completed check") };
    assert_eq!(new.len(), 51);
    let elements = rt.elements();
    let status = elements.iter().find(|e| e.key.as_deref() == Some("proposal-status")).expect("Review includes the local check summary");
    assert_eq!(status.text.as_deref(), Some("DRC near the change: 51 new, 0 cleared"));
    assert!(!on_screen(&rt, "ghost-drc"), "the canvas warning peeks out behind the details");
    for (index, finding) in new.iter().enumerate() {
        let key = format!("proposal-risk-{index}");
        let row = elements.iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect("each new violation has a row");
        assert_eq!(row.text.as_deref(), Some(finding.label().as_str()));
    }
    rt.repeat_key(crate::shell::edit_tail_tests::key_of(&rt.state, "kelvin.Agent.accept"));
    frames(&mut rt, 3);
    assert!(waiting(&rt.state), "holding the review shortcut accepted 51 new findings");
    assert_eq!(u2_x(&rt.state), start, "review is not approval");
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    frames(&mut rt, 30);
    assert!(on_screen(&rt, "agent-review-issues") && !on_screen(&rt, "agent-accept"), "Escape must close keyboard review without approving");
    let [x, y, w, h] = rect_of(&rt, "agent-review-issues");
    for _ in 0..2 {
        rt.button_down(x + w / 2.0, y + h / 2.0, rune::PointerButton::Primary);
        frames(&mut rt, 2);
        rt.button_up(x + w / 2.0, y + h / 2.0, rune::PointerButton::Primary);
        frames(&mut rt, 10);
    }
    assert!(waiting(&rt.state) && on_screen(&rt, "agent-accept"), "two clicks on Review must leave a separate decision");
    assert_eq!(u2_x(&rt.state), start);
    let [left, y, width, h] = rect_of(&rt, "proposal-lines");
    rt.wheel_event(rune::WheelEvent::new(0.0, -5000.0).at(left + width / 2.0, y + h / 2.0));
    frames(&mut rt, 60);
    let last = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("proposal-risk-50")).unwrap();
    assert!(last.visible[3] > 0.0, "scrolling must reach the last violation");
    let [x, top, width, height] = rect_of(&rt, "proposal");
    let [left, _, w, _] = rect_of(&rt, "agent-bar");
    assert!(top >= crate::shell::frame::BAR_H && top + height <= 641.0 && x + width <= 961.0);
    assert!(x >= left + w || x + width <= left, "the findings must not cover the pad at the center");
    let [x, y, w, h] = rect_of(&rt, "agent-accept");
    rt.button_down(x + w / 2.0, y + h / 2.0, rune::PointerButton::Primary);
    rt.update(|s: &mut State, _| {
        super::scenes::user_deletes_u2(s);
        ghost_caught_up(s);
    });
    frames(&mut rt, 30);
    rt.button_up(x + w / 2.0, y + h / 2.0, rune::PointerButton::Primary);
    frames(&mut rt, 2);
    assert!(waiting(&rt.state), "releasing the old Accept button settled a stale proposal");
    let accept = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("agent-accept")).expect("Accept stays on screen, disabled");
    assert!(!accept.focusable, "a stale proposal disables Accept");
    let key = crate::shell::edit_tail_tests::key_of(&rt.state, "kelvin.Agent.accept");
    rt.key(key);
    frames(&mut rt, 2);
    assert!(waiting(&rt.state), "the shortcut settled a stale proposal");
    assert!(!on_screen(&rt, "proposal-risk-0"));
    let status = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("proposal-status")).unwrap();
    assert_eq!(status.text.as_deref(), Some("No longer applies: U2 no longer exists"));
    tab_and_return(&mut rt, "agent-reject");
    assert!(!waiting(&rt.state));
    rt.update(|s: &mut State, _| stop(s));
}

fn last_reply(s: &State) -> String {
    s.agent_bar.history.active.turns.last().unwrap().reply.clone()
}

#[test]
fn conversations_keep_separate_agent_sessions_drafts_and_image_history() {
    let (mut s, dir) = with_bar("warm-new");
    let mut sessions = Vec::new();
    for i in 0..5 {
        if i != 0 {
            new_conversation(&mut s);
            assert!(s.agent_bar.warm.is_none(), "a new conversation starts a new agent");
        }
        ask(&mut s, &format!("how many parts, task {i}"));
        until(&mut s, "the answer", |s| s.agent_bar.running.is_none());
        assert!(last_reply(&s).ends_with("turn 1]"), "{}", last_reply(&s));
        let chat = &s.agent_bar.history.active;
        sessions.push((chat.id, chat.sessions["Claude"].clone()));
        s.agent_bar.edit = rune::TextEdit::new(format!("draft {i}"));
        poll(&mut s);
    }
    let home = s.agent_bar.home.clone();
    let project = s.agent_bar.project.clone().unwrap();
    drop(s);
    let mut s = crate::shell::test_support::opened(project);
    s.agents.listening(crate::shell::attach::listen(0, None, std::sync::Arc::new(|| {})).unwrap());
    s.agent_bar.home = home;
    agentbar_toggle(&mut s);
    assert_eq!(s.agent_bar.history.chats().count(), 5);
    for (i, (id, session)) in sessions.into_iter().enumerate() {
        select_chat(&mut s, Some(id));
        assert_eq!(s.agent_bar.edit.text, format!("draft {i}"));
        assert_eq!(s.agent_bar.history.active.turns[0].prompt, format!("how many parts, task {i}"));
        ask(&mut s, "how many parts again");
        until(&mut s, "the answer after reopening", |s| s.agent_bar.running.is_none());
        assert!(last_reply(&s).ends_with(&format!("(resumed {session})")), "{}", last_reply(&s));
    }
    drop(s);
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
    attachments::send_and_retry_images();
    attachments::reopen_and_import_images();
}

pub(super) fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

