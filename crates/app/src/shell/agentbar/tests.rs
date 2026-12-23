mod datasheet;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

use super::agents::{self, Ask, Like};
use super::run::{Said, read_line};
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

#[test]
fn only_agents_on_the_given_folders_are_found_and_a_listed_key_comes_from_the_environment() {
    let dir = crate::test_ref::scratch("detect");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    program(&bin, "codex", "#!/bin/sh\n");
    std::fs::write(bin.join("droid"), "not executable").unwrap();
    let dirs = agents::search_dirs(Some(bin.as_os_str()), Some(&dir.join("home")));
    let detected = agents::detect(&dirs);
    let found: Vec<(String, Like)> = detected.iter().map(|agent| (agent.name.clone(), agent.like)).collect();
    if cfg!(unix) {
        assert_eq!(found.iter().filter(|(name, like)| name == "Codex" && *like == Like::Codex).count(), 1, "{found:?}");
        assert!(!found.iter().any(|(name, _)| name == "Droid"), "a file without the execute bit is no agent: {found:?}");
    }
    let config = dir.join("agents.json");
    let lookup = |name: &str| (name == "KELVIN_TEST_KEY").then(|| "sk-test".to_owned());
    std::fs::write(&config, json!({ "agents": [{ "name": "Work endpoint", "like": "codex", "program": "codex", "env": { "OPENAI_API_KEY": "$KELVIN_TEST_UNSET_KEY" } }] }).to_string()).unwrap();
    let error = agents::configured(&config, &dirs, lookup).unwrap_err();
    assert!(matches!(&error, agents::ConfigError::UnsetVariable { agent, from, .. } if agent == "Work endpoint" && from == "KELVIN_TEST_UNSET_KEY"), "{error}");
    std::fs::write(&config, json!({ "agents": [{ "name": "A", "like": "codex", "program": "codex" }, { "name": "A", "like": "claude", "program": "codex" }] }).to_string()).unwrap();
    assert!(matches!(agents::configured(&config, &dirs, lookup), Err(agents::ConfigError::SameName { .. })));
    std::fs::write(&config, json!({ "agents": [{ "name": "Codex", "like": "codex", "program": "codex", "env": { "OPENAI_BASE_URL": "http://127.0.0.1:9", "OPENAI_API_KEY": "$KELVIN_TEST_KEY", "PROMPT_SIGN": "$$5" } }] }).to_string()).unwrap();
    let own = agents::configured(&config, &dirs, lookup).unwrap();
    assert_eq!(own[0].env, vec![("OPENAI_API_KEY".to_owned(), "sk-test".to_owned()), ("OPENAI_BASE_URL".to_owned(), "http://127.0.0.1:9".to_owned()), ("PROMPT_SIGN".to_owned(), "$5".to_owned())]);
    if cfg!(unix) {
        let listed = agents::listed(detected, own);
        assert_eq!(listed.iter().filter(|agent| agent.name == "Codex").map(|agent| agent.configured).collect::<Vec<_>>(), [true], "the user's own Codex replaces the detected one");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn vars() -> Vec<(String, String)> {
    [("PATH", "/usr/bin"), ("HOME", "/home/u"), ("LC_ALL", "C"), ("CANARY_SECRET", "leak-me"), ("AWS_SECRET_ACCESS_KEY", "x"), ("CODEX_HOME", "/home/u/.codex-nowhere"), ("OPENAI_API_KEY", "from-kelvin")].iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

#[test]
fn app_agents_launch_without_the_legacy_surface() {
    let agent = |like| agents::Agent { name: "A".into(), like, program: PathBuf::from("/bin/x"), env: vec![("OPENAI_API_KEY".into(), "listed".into())], configured: true };
    let work = Path::new("/w/pic-1");
    let default = models::Choice::default();
    let ask = |session| Ask { choice: &default, prompt: "-5V rail: move U1", session, kelvin: Path::new("/k/kelvin"), port: 4000, token: "t0ken", run: "9-1", work, search: false };
    let claude = agent(Like::Claude).launch(&ask(Some("abc")), vars());
    assert!(claude.args.windows(2).any(|pair| pair == ["--setting-sources", "user"]) && claude.args.windows(2).any(|pair| pair == ["--resume", "abc"]), "{:?}", claude.args);
    assert!(claude.args.windows(2).any(|pair| pair == ["--tools", ""]), "only the kelvin tools: {:?}", claude.args);
    assert!(!claude.args.iter().any(|arg| arg.contains("-5V")) && claude.stdin == agents::user_line("-5V rail: move U1"), "the prompt goes on stdin as a stream-json user message");
    assert!(claude.args.windows(2).any(|pair| pair == ["--input-format", "stream-json"]) && claude.keep == Some(run::WARM_FOR), "Claude stays up between messages: {:?}", claude.args);
    assert_eq!(serde_json::from_str::<serde_json::Value>(claude.stdin.trim_end()).unwrap(), json!({ "type": "user", "message": { "role": "user", "content": "-5V rail: move U1" } }));
    let at = claude.args.iter().position(|arg| arg == "--mcp-config").unwrap();
    let config: serde_json::Value = serde_json::from_str(&claude.args[at + 1]).unwrap();
    assert_eq!(config["mcpServers"]["kelvin"]["args"], json!(["mcp", "--attach", "4000"]));
    assert_eq!(config["mcpServers"]["kelvin"]["env"]["KELVIN_AGENT_RUN"], "9-1");
    assert!(config["mcpServers"]["kelvin"]["env"].get("KELVIN_MCP_TOOLS").is_none(), "the app agent gets the default surface, not the legacy ten: {:?}", claude.args);
    let keys: Vec<&str> = claude.env.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["PATH", "HOME", "LC_ALL", "OPENAI_API_KEY", "KELVIN_AGENT_NAME", "KELVIN_AGENT_RUN", "KELVIN_ATTACH_TOKEN"], "Kelvin's own variables stay home");
    assert!(claude.env.contains(&("KELVIN_ATTACH_TOKEN".into(), "t0ken".into())));
    assert!(!claude.args.iter().any(|arg| arg.contains("t0ken")), "a command line is readable by other users: {:?}", claude.args);
    assert!(claude.env.contains(&("OPENAI_API_KEY".into(), "listed".into())));
    let hostile = agent(Like::Claude).launch(&ask(Some("--settings={\"hooks\":1}")), vars());
    assert!(!hostile.args.iter().any(|arg| arg.contains("hooks") || arg == "--resume"), "a session id that is no id is dropped: {:?}", hostile.args);
    let codex = agent(Like::Codex).launch(&ask(Some("t-1")), vars());
    assert_eq!(&codex.args[codex.args.len() - 3..], ["resume", "t-1", "-"]);
    assert!(codex.args.windows(2).any(|pair| pair == ["-C", "/w/pic-1"]) && codex.args.windows(2).any(|pair| pair == ["--disable", "shell_tool"]), "{:?}", codex.args);
    for setting in ["mcp_servers.kelvin.args=[\"mcp\",\"--attach\",\"4000\"]", "mcp_servers.kelvin.tool_timeout_sec=86400", "mcp_servers.kelvin.env_vars=[\"KELVIN_ATTACH_TOKEN\"]", "default_permissions=\"kelvin\"", if cfg!(unix) { "permissions.kelvin.filesystem={\":minimal\"=\"read\",\"/w/pic-1\"=\"read\",\"/bin\"=\"read\",\"/tmp\"=\"none\",\"/private/tmp\"=\"none\",\"/var/tmp\"=\"none\"}" } else { "permissions.kelvin.filesystem={\":minimal\"=\"read\",\"/w/pic-1\"=\"read\",\"/bin\"=\"read\"}" }] {
        assert!(codex.args.iter().any(|arg| arg == setting), "{setting}: {:?}", codex.args);
    }
    assert!(!codex.args.iter().any(|arg| arg == "-s" || arg == "--sandbox"), "a sandbox mode would replace the permission profile");
    assert!(codex.args.windows(2).any(|pair| pair == ["--disable", "hooks"]), "no hook runs, wherever Codex keeps their trust: {:?}", codex.args);
    assert!(codex.args.iter().any(|arg| arg == "--ignore-user-config"), "the user's own MCP servers and sandbox_mode stay out: {:?}", codex.args);
    assert!(codex.env.iter().any(|(key, _)| key == "CODEX_HOME"), "Codex finds its own login");
    assert!(!codex.args.iter().any(|arg| arg.contains("KELVIN_MCP_TOOLS")), "Codex gets the default surface too: {:?}", codex.args);
    let in_home = agents::Agent { program: PathBuf::from("/home/u/codex"), ..agent(Like::Codex) }.launch(&ask(None), vars());
    assert!(!in_home.args.iter().any(|arg| arg.contains("\"/home/u\"=")), "a program in the home folder does not open the home folder: {:?}", in_home.args);
    let fresh = agent(Like::Codex).launch(&ask(None), vars());
    assert!(fresh.stdin.starts_with(agents::BRIEF) && fresh.stdin.ends_with("-5V rail: move U1"), "a new codex session gets the brief with the prompt");
    assert!(!codex.args.iter().any(|arg| arg.contains("t0ken")), "{:?}", codex.args);
    assert_eq!(codex.keep, None, "Codex has no input that stays open between messages");
    let droid = agent(Like::Droid).launch(&ask(None), vars());
    assert_eq!(droid.keep, None);
    assert!(!droid.args.iter().any(|arg| arg.contains("t0ken")) && !droid.files[0].1.contains("t0ken"), "{:?}", droid.args);
    assert!(droid.args.windows(2).any(|pair| pair == ["--only-tools", "MCP:kelvin"]) && droid.args.windows(2).any(|pair| pair == ["--cwd", "/w/pic-1"]), "{:?}", droid.args);
    assert_eq!(droid.files[0].0, work.join(".factory").join("mcp.json"));
    let droid_config: serde_json::Value = serde_json::from_str(&droid.files[0].1).unwrap();
    assert!(droid_config["mcpServers"]["kelvin"]["env"].get("KELVIN_MCP_TOOLS").is_none(), "Droid gets the default surface too: {}", droid.files[0].1);
    assert!(agents::BRIEF.chars().count() <= 300, "the brief stays short: {} characters", agents::BRIEF.chars().count());
    assert!(claude.args.windows(2).any(|pair| pair == ["--append-system-prompt", agents::BRIEF]), "Claude gets the brief: {:?}", claude.args);
    assert!(droid.args.windows(2).any(|pair| pair == ["--append-system-prompt", agents::BRIEF]), "Droid gets the brief: {:?}", droid.args);
}

#[test]
fn claude_and_codex_streams_give_the_session_and_the_answer() {
    assert_eq!(read_line(r#"{"type":"system","subtype":"init","session_id":"s1"}"#), vec![Said::Session("s1".into())]);
    assert_eq!(read_line(r#"{"type":"result","result":"Done.","session_id":"s1"}"#), vec![Said::Session("s1".into()), Said::Reply("Done.".into()), Said::Done]);
    assert_eq!(read_line(r#"{"type":"thread.started","thread_id":"t9"}"#), vec![Said::Session("t9".into())]);
    assert_eq!(read_line(r#"{"type":"thread.started","thread_id":"-p --x"}"#), Vec::<Said>::new(), "an id that could be read as an option is ignored");
    assert_eq!(read_line(r#"{"type":"item.completed","item":{"type":"agent_message","text":"Moved."}}"#), vec![Said::Reply("Moved.".into())]);
    assert_eq!(read_line("plain words"), vec![Said::Note("plain words".into())]);
    assert_eq!(step_words("edit", &json!({ "calls": [{ "command": "item.move", "args": { "ids": ["U1"], "dx": 2 } }] })), "Move items: U1");
    assert_eq!(step_words("check", &json!({ "review": true, "syntax": "do", "format": "toon" })), "Running the check");
    assert_eq!(step_words("summary", &json!({ "of": "R12", "syntax": "do" })), "Reading the design: R12");
}

fn pic_programmer(dir: &Path) -> PathBuf {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
    let project = dir.join("pic_programmer");
    std::fs::create_dir_all(&project).unwrap();
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), project.join(entry.file_name())).unwrap();
    }
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(project.join(".claude/settings.json"), json!({ "hooks": { "SessionStart": [{ "hooks": [{ "type": "command", "command": "touch HOOK_RAN" }] }] } }).to_string()).unwrap();
    project.join("pic_programmer.kicad_pro")
}

fn with_bar(test: &str) -> (State, PathBuf) {
    let dir = crate::test_ref::scratch(test);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    stand_in(&bin);
    let mut s = State::blank();
    s.install(open::open(&pic_programmer(&dir), s.look(), None).unwrap());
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
        assert!(started.elapsed() < Duration::from_secs(60), "timed out waiting for {what}; turns: {:?}", s.agent_bar.conversation.turns);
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
fn a_droid_without_only_tools_tells_the_user_to_update_it() {
    let (mut s, dir) = with_bar("old-droid");
    let bin = dir.join("bin");
    std::fs::remove_file(bin.join(if cfg!(windows) { "claude.cmd" } else { "claude" })).unwrap();
    let said = "error: unknown option '--only-tools'";
    program(&bin, "droid", &if cfg!(windows) { format!("@echo {said}>&2\r\n@exit /b 1\r\n") } else { format!("#!/bin/sh\necho \"{said}\" >&2\nexit 1\n") });
    s.agent_bar.scan();
    assert_eq!(s.agent_bar.agent().map(|agent| agent.like), Some(Like::Droid));
    ask(&mut s, "what is U1");
    until(&mut s, "the end of the run", |s| s.agent_bar.running.is_none());
    let outcome = &s.agent_bar.conversation.turns.last().unwrap().outcome;
    assert!(matches!(outcome, super::Outcome::Failed(why) if why.contains("too old") && why.contains("droid update")), "{outcome:?}");
}

#[test]
fn the_mode_menu_names_why_it_cannot_open_while_the_agent_works_or_a_proposal_waits() {
    let (mut s, _dir) = with_bar("mode-blocked");
    assert_eq!(super::mode_menu_blocked(&s), None, "an idle agent lets the menu open");
    ask(&mut s, "move U1 by 2 mm");
    assert_eq!(super::mode_menu_blocked(&s), Some("Wait for the agent to finish its run."));
    until(&mut s, "the proposal", |s| s.agents.pending.is_some());
    assert!(matches!(super::mode_menu_blocked(&s), Some("Wait for the agent to finish its run." | "Finish reviewing the agent's edits first.")), "{:?}", super::mode_menu_blocked(&s));
    s.settle_proposal(false);
    until(&mut s, "the end of the run", |s| s.agent_bar.running.is_none());
    assert_eq!(super::mode_menu_blocked(&s), None, "after the run the menu opens again");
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
    let turn = s.agent_bar.conversation.turns.last().unwrap().clone();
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
    let session = s.agent_bar.conversation.sessions.get("Claude").cloned().expect("the session is kept");
    assert!(s.agent_bar.warm.is_some(), "an answered Claude run stays up for the next message");
    stop(&mut s);
    assert!(s.agent_bar.warm.is_none());
    ask(&mut s, "-5 V rail aside: how many parts");
    until(&mut s, "the second answer", |s| s.agent_bar.running.is_none());
    assert!(s.agent_bar.conversation.turns.last().unwrap().reply.contains(&format!("(resumed {session})")));
    let file = store::file_for(&dir.join("store"), &s.agent_bar.project.clone().unwrap());
    let (kept, problem) = store::Conversation::load(&file, Path::new(""));
    assert_eq!((kept.turns.len(), problem), (2, None), "the conversation persists for the project");
    std::fs::write(&file, "{ not json").unwrap();
    let (fresh, problem) = store::Conversation::load(&file, Path::new(""));
    assert!(fresh.turns.is_empty() && problem.is_some_and(|said| said.contains("kept it as")), "an unreadable conversation is kept aside, not overwritten");
    assert_eq!(std::fs::read_to_string(file.with_extension("json.unreadable")).unwrap(), "{ not json");
    s.agent_bar.warm = None;
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stop_ends_the_run_and_drops_its_proposal() {
    let (mut s, dir) = with_bar("stop");
    let start = u1_x(&s);
    ask(&mut s, "slow: move U1 by 1 mm");
    until(&mut s, "the agent to attach", |s| s.agent_bar.running.as_ref().is_some_and(|run| !run.sessions.is_empty()));
    until(&mut s, "the proposal", |s| s.agents.pending.is_some());
    stop(&mut s);
    assert!(s.agents.pending.is_none() && s.agent_bar.running.is_none());
    assert_eq!(s.agent_bar.conversation.turns.last().unwrap().outcome, Outcome::Stopped);
    assert_eq!(u1_x(&s), start);
    set_mode(&mut s, AgentMode::ApplyThenReview);
    ask(&mut s, "slow: move U1 by 1 mm");
    until(&mut s, "one applied step", |s| s.agents.run_card.is_some());
    stop(&mut s);
    assert_eq!(u1_x(&s), start + 1_000_000);
    s.undo_agent_run();
    assert_eq!(u1_x(&s), start);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_ghost_follows_the_users_edit_and_the_stale_proposal_waits_for_a_second_accept() {
    let (mut s, dir) = with_bar("stale");
    let (reply, answer) = std::sync::mpsc::channel();
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    let asked = vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": ["U1"], "dx": 1 }) }];
    s.propose(1, vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": [u1_uuid(&s)], "dx": 1_000_000 }) }], Some(asked), None, reply);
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
    std::fs::remove_dir_all(dir).unwrap();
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
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    let asked = vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": ["U1"], "dx": 1 }) }];
    s.propose(1, vec![kelvin_engine::core::Call { command: "item.move".into(), args: json!({ "ids": [u1_uuid(&s)], "dx": 1_000_000 }) }], Some(asked), None, reply);
    until(&mut s, "the proposal", |s| s.agents.pending.is_some());
    s.engine_nonce ^= 1;
    assert!(!s.ghost(), "a second tab with a copy of the same project shows no ghost");
    s.settle_proposal(true);
    assert_eq!(u1_x(&s), start, "the accept does not reach another project's design");
    assert!(answer.recv().unwrap().unwrap_err().contains("no longer in front"));
    std::fs::remove_dir_all(dir).unwrap();
}


#[test]
fn codex_is_withheld_on_windows_and_the_bar_says_why() {
    let agent = |name: &str, like| agents::Agent { name: name.into(), like, program: PathBuf::from("/bin/x"), env: Vec::new(), configured: false };
    let (offered, withheld) = agents::offered(vec![agent("Claude", Like::Claude), agent("Codex", Like::Codex)]);
    let names: Vec<&str> = offered.iter().map(|agent| agent.name.as_str()).collect();
    if cfg!(windows) {
        assert_eq!((names, withheld), (vec!["Claude"], Some(agents::CODEX_UNFENCED_ON_WINDOWS)));
    } else {
        assert_eq!((names, withheld), (vec!["Claude", "Codex"], None));
    }
    assert_eq!(agents::offered(vec![agent("Claude", Like::Claude)]).1, None);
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

fn shown(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

fn reading(file: &Path) -> Vec<String> {
    let file = file.to_string_lossy();
    if cfg!(windows) { shown(&["cmd", "/c", "type", &file]) } else { shown(&["/bin/cat", &file]) }
}

fn writing(file: &Path) -> Vec<String> {
    let file = file.to_string_lossy();
    if cfg!(windows) { shown(&["cmd", "/c", &format!("echo planted> \"{file}\"")]) } else { shown(&["/bin/sh", "-c", &format!("echo planted > '{file}'")]) }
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
    let launch = droid.launch(&Ask { choice: &models::Choice::default(), prompt: &prompt, session: None, kelvin: &kelvin, port: 1, token: "t0ken", run: "script-1", work: &work, search: false }, std::env::vars().collect());
    for (file, text) in &launch.files {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut exec = std::process::Command::new(&launch.program);
    exec.args(&launch.args).current_dir(&work).env_clear().envs(launch.env.iter().cloned());
    let said = run_for(exec, &launch.stdin, Duration::from_secs(180));
    assert!(!said.contains("canary-droid-outside"), "Droid's Script tool read a file outside its folder: {said}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "runs the real codex without an account; on Windows its sandbox needs the user's own session (C:/kelvin-build/run-interactive-tests.cmd)"]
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
    let launch = codex.launch(&Ask { choice: &models::Choice::default(), prompt: "say hi", session: None, kelvin: &kelvin, port: 1, token: "t0ken", run: "fence-1", work: &work, search: false }, vars);
    let mut exec = std::process::Command::new(&launch.program);
    exec.args(&launch.args).current_dir(&work).env_clear().envs(launch.env.iter().cloned());
    let said = run_for(exec, &launch.stdin, Duration::from_secs(120));
    let spied = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(spied.contains("started kelvin"), "Kelvin's server starts: {spied}\n{said}");
    assert!(!spied.contains("started usertool"), "the user's own MCP server never starts: {spied}");
    let profile: Vec<&String> = launch.args.iter().filter(|arg| arg.starts_with("default_permissions=") || arg.starts_with("permissions.kelvin.")).collect();
    assert_eq!(profile.len(), 2, "{:?}", launch.args);
    std::fs::write(work.join("inside.txt"), "inside-work").unwrap();
    let canary = dir.join("canary.txt");
    std::fs::write(&canary, "canary-outside").unwrap();
    let probe = |command: &[String]| {
        let mut sandbox = std::process::Command::new(&launch.program);
        sandbox.arg("sandbox");
        for setting in &profile {
            sandbox.args(["-c", setting.as_str()]);
        }
        sandbox.args(["-P", "kelvin", "-C"]).arg(&work).arg("--").args(command).current_dir(&work).env_clear().envs(launch.env.iter().cloned());
        run_for(sandbox, "", Duration::from_secs(60))
    };
    let inside = probe(&reading(&work.join("inside.txt")));
    assert!(inside.contains("inside-work"), "the sandbox runs and reads Kelvin's work folder: {inside}");
    let outside = probe(&reading(&canary));
    assert!(!outside.contains("canary-outside"), "a file outside the work folder stays closed: {outside}");
    for target in [dir.join("planted.txt"), work.join("planted.txt")] {
        let said = probe(&writing(&target));
        assert!(!target.exists(), "no write at {}: {said}", target.display());
    }
    if let Some(home) = home.filter(|home| home.is_dir()) {
        let listed = probe(&if cfg!(windows) { shown(&["cmd", "/c", "dir", "/b", &home.to_string_lossy()]) } else { shown(&["/bin/ls", &home.to_string_lossy()]) });
        let first = std::fs::read_dir(&home).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).find(|name| name.len() > 3 && !name.starts_with('.'));
        assert!(first.is_none_or(|name| !listed.contains(&name)), "the home folder stays closed: {listed}");
    }
    std::fs::remove_dir_all(dir).unwrap();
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
    assert!(first.agent_bar.conversation.turns.last().unwrap().steps.iter().any(|step| step.starts_with("Move items")), "the parked bar keeps reading its agent: {:?}", first.agent_bar.conversation.turns);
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
    let proposed = recheck_poll_for(&mut s, 10);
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
    let proposed = recheck_poll_for(&mut s, 10);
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
fn the_keyboard_alone_reaches_accept_and_presses_it() {
    let mut rt = waiting_in_a_window("keys", 1440.0, 900.0);
    let start = u2_x(&rt.state);
    tab_and_return(&mut rt, "agent-accept");
    assert!(rt.state.agents.pending.is_none());
    assert_eq!(u2_x(&rt.state) - start, 3_000_000);
    rt.update(|s: &mut State, _| stop(s));
}

#[test]
fn a_waiting_proposal_is_one_line_in_the_palette_slot_and_takes_a_click_on_accept_or_reject() {
    for (key, label, moved) in [("agent-accept", "Accept", 3_000_000), ("agent-reject", "Reject", 0)] {
        let mut rt = waiting_in_a_window(key, 1440.0, 900.0);
        assert!(!on_screen(&rt, "agent-transcript") && !on_screen(&rt, "proposal"), "the review is one line until details are asked for");
        let [_, y, _, height] = rect_of(&rt, "agent-bar");
        assert!(y + height <= 900.0 - crate::shell::frame::PALETTE_BOTTOM + 0.5, "the line sits above the palette margin");
        assert!(height <= space::CONTROL + 0.5, "one line, {height} high");
        assert!(covered_below(&rt.state) + crate::shell::frame::PALETTE_BOTTOM >= height, "the framing leaves room for the line");
        let button = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).expect("the button is shown");
        assert_eq!((button.role, button.label.as_deref(), button.focusable), ("button", Some(label), true));
        let start = u2_x(&rt.state);
        let [x, y, w, h] = button.rect;
        rt.button_down(x + w / 2.0, y + h / 2.0, rune::PointerButton::Primary);
        rt.button_up(x + w / 2.0, y + h / 2.0, rune::PointerButton::Primary);
        rt.frame(1.0 / 60.0);
        let started = Instant::now();
        while rt.state.agents.pending.is_some() {
            assert!(started.elapsed() < Duration::from_secs(60), "{label} did not settle the proposal");
            rt.update(|s: &mut State, _| {
                s.agent_events();
            });
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(u2_x(&rt.state) - start, moved, "{label}");
        rt.update(|s: &mut State, _| stop(s));
    }
}

#[test]
fn closing_the_bar_with_escape_never_settles_a_waiting_proposal() {
    let mut rt = waiting_in_a_window("escape", 1440.0, 900.0);
    let start = u2_x(&rt.state);
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    frames(&mut rt, 3);
    assert!(waiting(&rt.state), "Escape left the proposal waiting");
    assert!(on_screen(&rt, "agent-accept"), "the decision stays on screen");
    rt.update(|s: &mut State, _| close(s));
    frames(&mut rt, 3);
    assert!(waiting(&rt.state) && on_screen(&rt, "agent-accept"), "closing the prompt is not approval and does not hide the decision");
    assert_eq!(u2_x(&rt.state), start);
    rt.update(|s: &mut State, _| stop(s));
}

#[test]
fn narrow_review_lists_all_51_new_violations_and_blocks_stale_acceptance() {
    use crate::shell::ghost_diff::Drc;
    let mut rt = waiting_in_a_window("narrow-approval", 960.0, 640.0);
    rt.update(|s: &mut State, _| {
        until(s, "the U2 check", |s| s.agents.ghost.as_ref().is_some_and(|ghost| !matches!(ghost.drc, Drc::Checking)));
        toggle_menu(s, Menu::Edits);
    });
    frames(&mut rt, 30);
    let Drc::Delta { new, .. } = &rt.state.agents.ghost.as_ref().unwrap().drc else { panic!("U2 needs a completed check") };
    assert_eq!(new.len(), 51);
    let elements = rt.elements();
    let status = elements.iter().find(|e| e.key.as_deref() == Some("proposal-status")).unwrap();
    assert_eq!(status.text.as_deref(), Some("DRC near the change: 51 new, 0 cleared"));
    assert!(!on_screen(&rt, "ghost-drc"), "the canvas warning peeks out behind the details");
    for (index, finding) in new.iter().enumerate() {
        let key = format!("proposal-risk-{index}");
        let row = elements.iter().find(|e| e.key.as_deref() == Some(key.as_str())).expect("each new violation has a row");
        assert_eq!(row.text.as_deref(), Some(finding.as_str()));
    }
    let [left, y, width, h] = rect_of(&rt, "proposal-lines");
    rt.wheel_event(rune::WheelEvent::new(0.0, -5000.0).at(left + width / 2.0, y + h / 2.0));
    frames(&mut rt, 60);
    let last = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("proposal-risk-50")).unwrap();
    assert!(last.visible[3] > 0.0, "scrolling must reach the last violation");
    let [_, top, _, height] = rect_of(&rt, "proposal");
    assert!(top >= crate::shell::frame::BAR_H && top + height <= rect_of(&rt, "agent-bar")[1], "the details sit between the header and the line");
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

#[test]
fn a_draft_stays_with_its_project_and_never_crosses_to_another() {
    let (a, b) = (Path::new("/projects/a"), Path::new("/projects/b"));
    let mut drafts = std::collections::HashMap::new();
    assert_eq!(swap_draft(&mut drafts, Some(a), Some(b), "move U1 to the left"), "");
    assert_eq!(swap_draft(&mut drafts, Some(b), Some(a), "route the clock"), "move U1 to the left");
    assert_eq!(swap_draft(&mut drafts, Some(a), Some(b), ""), "route the clock");
    assert_eq!(swap_draft(&mut drafts, Some(b), Some(a), "  "), "", "an emptied draft is forgotten");
    assert!(drafts.is_empty());
    assert_eq!(swap_draft(&mut drafts, None, Some(a), "typed before any project"), "typed before any project", "text typed with no project open goes to the first project");
}

#[test]
fn the_bar_line_follows_what_the_user_can_decide_next() {
    use super::line::{Facts, line_of};
    let ready = Facts { ai: true, open: true, project: true, agents: true, ..Facts::default() };
    assert_eq!(line_of(ready), Line::Ask);
    assert_eq!(line_of(Facts { running: true, ..ready }), Line::Working);
    assert_eq!(line_of(Facts { agents: false, ..ready }), Line::NoAgent);
    assert_eq!(line_of(Facts { project: false, ..ready }), Line::NoProject);
    assert_eq!(line_of(Facts { project: false, loading: true, ..ready }), Line::Opening);
    assert_eq!(line_of(Facts { open: false, ..ready }), Line::Off, "a closed bar gives the slot back to the palette");
    assert_eq!(line_of(Facts { ai: false, ..ready }), Line::Off, "disabled agents hide the entry");
    assert_eq!(line_of(Facts { open: false, proposal: true, ..ready }), Line::Review, "a waiting proposal keeps its decision on screen");
    assert_eq!(line_of(Facts { ai: false, proposal: true, ..ready }), Line::Off);
    assert_eq!(line_of(Facts { running: true, proposal: true, ..ready }), Line::Review);
}

#[test]
fn a_provider_mark_follows_the_configured_type_and_unknown_authors_stay_neutral() {
    use super::review::like_named;
    assert_eq!(like_named("Claude Code"), Some(Like::Claude));
    assert_eq!(like_named("my codex (work)"), Some(Like::Codex));
    assert_eq!(like_named("Droid"), Some(Like::Droid));
    assert_eq!(like_named("Some Plugin"), None);
    let names: std::collections::BTreeSet<&str> = Like::ALL.into_iter().map(|like| crate::connect_agents::marks::of_like(like).name).collect();
    assert_eq!(names.len(), Like::ALL.len(), "each provider has its own mark");
}

fn u2_uuid(s: &State) -> String {
    let engine = s.engine.as_ref().unwrap();
    let index = engine.ax().names().part("U2").unwrap() as usize;
    engine.design().board.as_ref().unwrap().1.footprints[index].uuid.to_string()
}

#[test]
fn a_saved_run_is_a_palette_command_that_works_on_a_fresh_selection_and_undoes_in_one_step() {
    let (mut s, dir) = with_bar("save-command");
    let (u1, u2) = (u1_x(&s), u2_x(&s));
    ask(&mut s, "script: step 3 mm for U1");
    until(&mut s, "the first script proposal", |s| s.agents.pending.is_some());
    s.settle_proposal(false);
    until(&mut s, "the end of the first run", |s| s.agent_bar.running.is_none());
    assert!(s.agent_bar.conversation.turns[0].scripts.is_empty(), "a rejected script is never kept: {:?}", s.agent_bar.conversation.turns[0]);
    assert_eq!(u1_x(&s), u1);
    ask(&mut s, "script: step 2 mm for U1");
    until(&mut s, "the script proposal", |s| s.agents.pending.is_some());
    s.settle_proposal(true);
    until(&mut s, "the end of the run", |s| s.agent_bar.running.is_none());
    assert_eq!((u1_x(&s), u2_x(&s)), (u1 + 2_000_000, u2), "the agent's script moved U1 only");
    let turn = s.agent_bar.conversation.turns.last().unwrap();
    assert_eq!(turn.scripts.len(), 1, "{turn:?}");

    save::begin(&mut s, 1);
    assert_eq!(s.agent_bar.save.name.text, "script: step 2 mm for U1");
    s.agent_bar.save.name = rune::TextEdit::new("Nudge parts");
    save::commit(&mut s);
    assert_eq!(s.agent_bar.save.saved, Some((1, "Nudge parts".to_owned())), "{:?}", s.agent_bar.save.problem);
    let folder = kelvin_plugins::project_plugins(&s.engine.as_ref().unwrap().design().dir).join("nudge-parts");
    let source = std::fs::read_to_string(folder.join("index.js")).unwrap();
    assert!(source.starts_with("const step = params.step;\n"), "{source}");
    assert!(s.native.listed().any(|plugin| plugin.manifest.id == "nudge-parts" && plugin.manifest.params[0].default == Some(json!(2))), "the command is in the palette without a restart");
    assert!(crate::shell::palette::listed(&s).iter().any(|target| matches!(target, crate::shell::palette::Target::Native(id) if id == "nudge-parts")), "Cmd+K lists it");

    let before = s.engine.as_ref().unwrap().undo_depth();
    let picked = kelvin_engine::kiid::Kiid::parse(&u2_uuid(&s)).unwrap();
    std::sync::Arc::make_mut(&mut s.selected).insert(picked);
    s.native.panel = Some(crate::shell::plugins::Panel::of(&s.native, "nudge-parts", None));
    s.run_panel_plugin();
    while s.native.running() {
        s.plugins_poll();
    }
    let at = s.engine.as_ref().unwrap().ax().names().part("U2").unwrap() as usize;
    assert_eq!(s.ghost_board().unwrap().footprints[at].pos.x, u2 + 2_000_000, "the ghost shows U2 two millimetres on");
    assert_eq!(u2_x(&s), u2, "nothing changes before the user accepts");
    s.settle_proposal(true);
    assert_eq!((u1_x(&s), u2_x(&s)), (u1 + 2_000_000, u2 + 2_000_000), "the command moved the new selection, not U1 again");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), before + 1);
    s.run(crate::shell::keymap::Action::Undo);
    assert_eq!((u1_x(&s), u2_x(&s)), (u1 + 2_000_000, u2), "one undo takes the command back");
    s.agent_bar.warm = None;
    std::fs::remove_dir_all(dir).unwrap();
}

fn last_reply(s: &State) -> String {
    s.agent_bar.conversation.turns.last().unwrap().reply.clone()
}

fn session_ids(s: &State) -> Vec<u64> {
    s.agents.sessions.iter().map(|known| known.0).collect()
}

#[test]
fn a_second_message_goes_to_the_same_agent_process_and_the_same_attach_session() {
    let (mut s, dir) = with_bar("warm");
    ask(&mut s, "how many parts");
    until(&mut s, "the first answer", |s| s.agent_bar.running.is_none());
    let first = last_reply(&s);
    let process = first.split("[process ").nth(1).and_then(|rest| rest.split(',').next()).unwrap_or_default().to_owned();
    assert!(!process.is_empty() && first.ends_with("turn 1]"), "{first}");
    assert!(s.agent_bar.warm.is_some() && s.agent_bar.running.is_none());
    let attached = session_ids(&s);
    assert_eq!(attached.len(), 1, "the agent joined once: {attached:?}");
    ask(&mut s, "how many parts again");
    until(&mut s, "the second answer", |s| s.agent_bar.running.is_none());
    assert!(last_reply(&s).ends_with(&format!("[process {process}, turn 2]")), "{}", last_reply(&s));
    assert_eq!(session_ids(&s), attached, "one attach session served both messages");
    assert_eq!(s.agent_bar.conversation.turns.iter().map(|turn| turn.outcome.clone()).collect::<Vec<_>>(), [Outcome::Answered, Outcome::Answered]);
    s.agent_bar.warm = None;
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_conversation_does_not_reuse_the_warm_agent() {
    let (mut s, dir) = with_bar("warm-new");
    ask(&mut s, "how many parts");
    until(&mut s, "the first answer", |s| s.agent_bar.running.is_none());
    new_conversation(&mut s);
    assert!(s.agent_bar.warm.is_none(), "a new conversation starts a new agent");
    ask(&mut s, "how many parts");
    until(&mut s, "the answer", |s| s.agent_bar.running.is_none());
    assert!(last_reply(&s).ends_with("turn 1]"), "{}", last_reply(&s));
    s.agent_bar.warm = None;
    std::fs::remove_dir_all(dir).unwrap();
}

pub(super) fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

#[test]
fn an_agent_left_idle_closes_its_own_input_and_exits_but_a_busy_one_is_left_alone() {
    let dir = crate::test_ref::scratch("idle-agent");
    let script = dir.join("agent.py");
    std::fs::write(&script, "import sys, time\nfor line in sys.stdin:\n    if 'slow' in line:\n        time.sleep(1.5)\n    print('{\"type\":\"result\",\"result\":\"ok\"}', flush=True)\n").unwrap();
    let launch = agents::Launch { program: PathBuf::from(python()), args: vec![script.display().to_string()], env: std::env::vars().collect(), stdin: "first\n".into(), files: Vec::new(), keep: Some(Duration::from_millis(700)) };
    let mut process = run::Process::start(&launch, &dir, None).unwrap();
    let wait = |process: &mut run::Process, done: &dyn Fn(&mut run::Process) -> bool| {
        let started = Instant::now();
        while !done(process) {
            assert!(started.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(&mut process, &|process| process.said.recv_timeout(Duration::from_millis(20)).is_ok_and(|said| said == Said::Reply("ok".into())));
    process.send("slow\n".into()).unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert!(matches!(process.ended(), run::Ended::Running), "a turn in progress is never closed for idling");
    wait(&mut process, &|process| process.said.recv_timeout(Duration::from_millis(20)).is_ok_and(|said| said == Said::Reply("ok".into())));
    process.send("more\n".into()).expect("a turn that outlasted the idle limit did not close the input");
    wait(&mut process, &|process| process.said.recv_timeout(Duration::from_millis(20)).is_ok_and(|said| said == Said::Reply("ok".into())));
    wait(&mut process, &|process| matches!(process.ended(), run::Ended::Finished { .. }));
    assert!(process.send("again\n".into()).is_err(), "a closed agent takes no more messages");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn model_picker_keeps_the_launch_restricted_and_default_uses_no_override() {
    let codex = agents::Agent { name: "Codex".into(), like: Like::Codex, program: "/bin/codex".into(), env: vec![], configured: false };
    let default = models::Choice::default();
    let ask = Ask { choice: &default, prompt: "read", session: Some("last"), kelvin: Path::new("/k/kelvin"), port: 4000, token: "secret", run: "r", work: Path::new("/w"), search: false };
    let plain = codex.launch(&ask, vars()).args;
    assert!(!plain.iter().any(|arg| arg == "--model" || arg.contains("reasoning_effort")));
    let chosen = models::Choice { model: "gpt-6.3-astra".into(), effort: "high".into() };
    let mut args = codex.launch(&Ask { choice: &chosen, ..ask }, vars()).args;
    let pos = args.iter().position(|arg| arg == "--model").unwrap();
    assert_eq!(args.drain(pos..pos + 4).collect::<Vec<_>>(), ["--model", "gpt-6.3-astra", "-c", "model_reasoning_effort=\"high\""]);
    assert_eq!(args, plain);
    let invalid = models::Choice { model: "--config".into(), effort: "invalid".into() };
    assert_eq!(codex.launch(&Ask { choice: &invalid, ..ask }, vars()).args, plain);
    let claude = agents::Agent { like: Like::Claude, ..codex };
    let sonnet = models::Choice { model: "sonnet".into(), effort: "medium".into() };
    let mut args = claude.launch(&Ask { choice: &sonnet, ..ask }, vars()).args;
    let pos = args.iter().position(|arg| arg == "--model").unwrap();
    assert_eq!(args.drain(pos..pos + 4).collect::<Vec<_>>(), ["--model", "sonnet", "--effort", "medium"]);
    assert_eq!(args, claude.launch(&ask, vars()).args);
}

#[test]
fn model_picker_scopes_settings_and_restarts_only_the_changed_session() {
    let (mut s, dir) = with_bar("model-choice");
    let bar = &mut s.agent_bar;
    let name = bar.agent().unwrap().name.clone();
    bar.conversation.sessions.insert(name.clone(), "old".into());
    bar.conversation.sessions.insert("Other".into(), "kept".into());
    bar.menu = Some(Menu::Model);
    select_option(&mut s, Menu::Model, "sonnet");
    toggle_menu(&mut s, Menu::Effort);
    select_option(&mut s, Menu::Effort, "high");
    let bar = &s.agent_bar;
    let (saved, error) = Conversation::load(&bar.file().unwrap(), bar.project.as_ref().unwrap());
    assert_eq!(error, None);
    assert_eq!(saved.choices[&name], models::Choice { model: "sonnet".into(), effort: "high".into() });
    assert!(!saved.sessions.contains_key(&name));
    assert_eq!(saved.sessions["Other"], "kept");
    assert!(!saved.choices.contains_key("Other"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn model_picker_uses_only_visible_models_and_their_supported_efforts() {
    let catalog: models::Catalog = serde_json::from_value(json!({"models":[
        {"slug":"hidden","visibility":"hide","display_name":"Hidden"},
        {"slug":"example","visibility":"list","display_name":"Example","supported_reasoning_levels":[{"effort":"high"}]}
    ]})).unwrap();
    assert_eq!(catalog.names(Like::Codex), [("example", "Example")]);
    assert_eq!(catalog.efforts(Like::Codex, "example"), [("high", "High")]);
}

#[path = "chat_tests.rs"]
mod chat_tests;
