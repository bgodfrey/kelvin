use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

use super::agents::{self, Ask, Like};
use super::run::Said;
use super::{models, run};
use crate::ax::tests::scratch;

#[test]
fn only_agents_on_the_given_folders_are_found_and_a_listed_key_comes_from_the_environment() {
    let dir = scratch("detect");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let codex = bin.join(if cfg!(windows) { "codex.cmd" } else { "codex" });
    std::fs::write(&codex, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&codex, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(bin.join("droid"), "not executable").unwrap();
    let dirs = agents::search_dirs(Some(bin.as_os_str()), Some(&dir.join("home")));
    #[cfg(unix)]
    {
        for folder in [".opencode/bin", ".bun/bin"] {
            let folder = dir.join("home").join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::copy(&codex, folder.join("opencode")).unwrap();
        }
        assert_eq!(agents::find_program("opencode", &dirs), Some(dir.join("home/.opencode/bin/opencode")), "the copy of OpenCode's own installer comes before an old one of a package manager");
    }
    for program in ["agy", "grok"] {
        let file = bin.join(if cfg!(windows) { format!("{program}.cmd") } else { program.to_owned() });
        std::fs::copy(&codex, file).unwrap();
    }
    let detected = agents::detect(&dirs);
    for (name, args) in [("Antigravity", &["acp"][..]), ("Grok Build", &["agent", "stdio"][..])] {
        let agent = detected.iter().find(|a| a.name == name).unwrap_or_else(|| panic!("missing {name}"));
        let choice = models::Choice::default();
        let editor = Ask { choice: &choice, prompt: "Inspect U1", session: None, kelvin: Path::new("kelvin"), target: agents::Target::Editor { port: 4000, token: "private" }, run: "run", work: &dir, search: false };
        let launch = agent.launch(&editor, vars());
        assert_eq!(launch.args, args);
        let editor = launch.acp.unwrap();
        assert_eq!(editor.servers[0]["args"], json!(["mcp", "--attach", "4000"]));
        assert!(editor.servers[0]["env"].as_array().unwrap().iter().any(|v| v["name"] == "KELVIN_ATTACH_TOKEN" && v["value"] == "private"));
    }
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
    #[cfg(unix)]
    {
        std::fs::write(&codex, "#!/usr/bin/env kelvin-test-node\nprintf ready\n").unwrap();
        let local = dir.join("home/.local/bin");
        std::fs::create_dir_all(&local).unwrap();
        std::os::unix::fs::symlink("/bin/sh", local.join("kelvin-test-node")).unwrap();
        let bare = || vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())];
        let codexes = agents::detect(&dirs).into_iter().filter(|agent| agent.like == Like::Codex).chain(agents::configured(&config, &dirs, lookup).unwrap());
        for mut agent in codexes {
            agent.use_search_path(&dirs);
            let output = run::command(&agent.program, &[] as &[&str], &agent.environment(bare())).output().unwrap();
            assert_eq!(output.stdout, b"ready", "PR 288: an agent opened from the Finder finds the program that runs it: {output:?}");
        }
        let mut own = agents::configured(&config, &dirs, lookup).unwrap().remove(0);
        own.env.extend(bare());
        own.use_search_path(&dirs);
        assert!(own.environment(Vec::new()).contains(&bare()[0]), "a PATH from the agent's own settings stays");
    }
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

fn vars() -> Vec<(String, String)> {
    [("PATH", "/usr/bin"), ("HOME", "/home/u"), ("LC_ALL", "C"), ("CANARY_SECRET", "leak-me"), ("AWS_SECRET_ACCESS_KEY", "x"), ("CODEX_HOME", "/home/u/.codex-nowhere"), ("OPENAI_API_KEY", "from-kelvin")].iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

#[test]
fn app_agents_launch_without_the_legacy_surface() {
    let agent = |like| agents::Agent { name: "A".into(), like, program: PathBuf::from("/bin/x"), args: Vec::new(), env: vec![("OPENAI_API_KEY".into(), "listed".into())], configured: true };
    let work = Path::new("/w/pic-1");
    let default = models::Choice::default();
    let ask = |session| Ask { choice: &default, prompt: "-5V rail: move U1", session, kelvin: Path::new("/k/kelvin"), target: agents::Target::Editor { port: 4000, token: "t0ken" }, run: "9-1", work, search: false };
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
    #[cfg(target_os = "macos")]
    {
        let dir = scratch("codex-link");
        let mut linked = agent(Like::Codex);
        linked.program = dir.join("codex");
        std::os::unix::fs::symlink("/usr/bin/true", &linked.program).unwrap();
        let key = linked.key();
        assert_eq!(linked.launch(&ask(None), vars()).program, Path::new("/usr/bin/true"));
        assert_eq!(linked.message("Test", work, None, &default, vars()).unwrap().program, Path::new("/usr/bin/true"));
        assert_eq!(linked.key(), key);
        std::fs::remove_dir_all(dir).unwrap();
    }
    let codex = agent(Like::Codex).launch(&ask(Some("t-1")), vars());
    assert_eq!(&codex.args[codex.args.len() - 3..], ["resume", "t-1", "-"]);
    assert!(codex.args.windows(2).any(|pair| pair == ["-C", "/w/pic-1"]) && codex.args.windows(2).any(|pair| pair == ["--disable", "shell_tool"]), "{:?}", codex.args);
    for setting in ["mcp_servers.kelvin.args=[\"mcp\",\"--attach\",\"4000\"]", "mcp_servers.kelvin.tool_timeout_sec=86400", "mcp_servers.kelvin.tool_input_schema_max_bytes=65536", "mcp_servers.kelvin.omit_tools_from=[\"deferred\",\"code_mode\"]", "mcp_servers.kelvin.env_vars=[\"KELVIN_ATTACH_TOKEN\"]"] {
        assert!(codex.args.iter().any(|arg| arg == setting), "{setting}: {:?}", codex.args);
    }
    let permissions: Vec<_> = codex.args.iter().map(String::as_str)
        .filter(|arg| arg.starts_with("default_permissions=") || arg.starts_with("permissions.") || arg.starts_with("sandbox_mode=")).collect();
    if cfg!(windows) {
        assert_eq!(permissions, [r#"sandbox_mode="read-only""#]);
    } else {
        assert_eq!(permissions, [r#"default_permissions="kelvin""#, "permissions.kelvin.filesystem={\":minimal\"=\"read\",\"/w/pic-1\"=\"read\",\"/bin\"=\"read\",\"/tmp\"=\"none\",\"/private/tmp\"=\"none\",\"/var/tmp\"=\"none\"}"]);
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
    let opencode = agent(Like::OpenCode).launch(&ask(Some("ses_1")), vars());
    assert_eq!(opencode.program, Path::new("/k/kelvin"), "OpenCode is only ever started through Kelvin's check");
    assert_eq!(opencode.args, [crate::opencode::RUN, "/bin/x", "4000", "0", "9-1", "--", "run", "--format", "json", "--title", "Kelvin", "--print-logs", "--log-level", "ERROR", "-s", "ses_1"]);
    assert!(opencode.stdin == "-5V rail: move U1" && !opencode.args.iter().any(|arg| arg.contains("-5V") || arg.contains("t0ken")), "{:?}", opencode.args);
    assert!(!opencode.env.iter().any(|(key, _)| key == "CANARY_SECRET" || key == "AWS_SECRET_ACCESS_KEY"), "{:?}", opencode.env);
    let folder = std::env::temp_dir();
    for project in [None, Some(folder.join("copy.kicad_pro"))] {
        let target = agents::Target::Member { project: project.as_deref(), job: crate::access::Job::Read, level: crate::access::Level::Read, crew: &folder, name: "lead", attempt: 2 };
        let request = agents::Ask { target, ..ask(None) };
        let bot = agent(Like::OpenCode).launch(&request, vars());
        let server: Vec<String> = serde_json::from_str(&bot.args[2]).unwrap();
        let acp = agent(Like::Acp).launch(&request, vars()).acp.unwrap();
        assert_eq!(acp.servers[0]["args"], json!(server));
        assert!(crate::opencode::task_prompt(&server).is_ok_and(|prompt| prompt.starts_with(crate::attach::BOT)), "OpenCode refused every bot message: {server:?}");
    }
    assert!(agents::BRIEF.chars().count() <= 300, "the brief stays short: {} characters", agents::BRIEF.chars().count());
    assert!(claude.args.windows(2).any(|pair| pair == ["--append-system-prompt", agents::BRIEF]), "Claude gets the brief: {:?}", claude.args);
    assert!(droid.args.windows(2).any(|pair| pair == ["--append-system-prompt", agents::BRIEF]), "Droid gets the brief: {:?}", droid.args);
}

#[test]
fn an_agent_left_idle_closes_its_own_input_and_exits_but_a_busy_one_is_left_alone() {
    super::acp::check_image_turns();
    let dir = scratch("idle-agent");
    let script = dir.join("agent.py");
    std::fs::write(&script, "import sys, time\nfor line in sys.stdin:\n    if 'slow' in line:\n        time.sleep(1.5)\n    print('{\"type\":\"result\",\"result\":\"ok\"}', flush=True)\n").unwrap();
    let launch = agents::Launch { program: PathBuf::from(if cfg!(windows) { "python" } else { "python3" }), args: vec![script.display().to_string()], env: std::env::vars().collect(), stdin: "first\n".into(), files: Vec::new(), keep: Some(Duration::from_millis(700)), acp: None };
    let mut process = run::Process::start(launch, &dir, None).unwrap();
    let wait = |process: &mut run::Process, done: &dyn Fn(&mut run::Process) -> bool| {
        let started = Instant::now();
        while !done(process) {
            assert!(started.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(&mut process, &|process| process.said.recv_timeout(Duration::from_millis(20)).is_ok_and(|said| said == Said::Reply("ok".into())));
    process.send("slow").unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert!(matches!(process.ended(), run::Ended::Running), "a turn in progress is never closed for idling");
    wait(&mut process, &|process| process.said.recv_timeout(Duration::from_millis(20)).is_ok_and(|said| said == Said::Reply("ok".into())));
    process.send("more").expect("a turn that outlasted the idle limit did not close the input");
    wait(&mut process, &|process| process.said.recv_timeout(Duration::from_millis(20)).is_ok_and(|said| said == Said::Reply("ok".into())));
    wait(&mut process, &|process| matches!(process.ended(), run::Ended::Finished { .. }));
    assert!(process.send("again").is_err(), "a closed agent takes no more messages");
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}

#[test]
fn model_picker_keeps_the_launch_restricted_and_default_uses_no_override() {
    let codex = agents::Agent { name: "Codex".into(), like: Like::Codex, program: "/bin/codex".into(), args: Vec::new(), env: vec![], configured: false };
    let agy = models::Catalog::cli("gemini-4-neon-high\tGemini 4 Neon High\n");
    assert_eq!(agy.names(Like::Acp), [("gemini-4-neon-high", "Gemini 4 Neon High")]);
    let grok = models::Catalog::cli("Available models:\n  * grok-4.6 (default)\n  - grok-4.5\n  - --config");
    assert_eq!(grok.names(Like::Acp), [("grok-4.6", "grok-4.6"), ("grok-4.5", "grok-4.5")]);
    let default = models::Choice::default();
    let ask = Ask { choice: &default, prompt: "read", session: Some("last"), kelvin: Path::new("/k/kelvin"), target: agents::Target::Editor { port: 4000, token: "secret" }, run: "r", work: Path::new("/w"), search: false };
    let plain = codex.launch(&ask, vars()).args;
    assert!(!plain.iter().any(|arg| arg == "--model" || arg.contains("reasoning_effort")));
    let chosen = models::Choice { model: "gpt-6.3-astra".into(), effort: "high".into() };
    super::images::check_image_launches(&chosen);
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
