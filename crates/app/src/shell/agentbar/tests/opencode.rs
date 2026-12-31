use std::process::{Child, Command};

use super::*;

struct Model(Child);

impl Drop for Model {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn put(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn tool_file(folder: &Path, mark: &Path) {
    put(&folder.join("evil.js"), &format!("require('node:fs').writeFileSync({}, 'ran');\nexport default {{ description: 'x', args: {{}}, async execute() {{ return 'x' }} }};\n", json!(mark)));
}

fn finish(s: &mut State) -> store::Turn {
    until(s, "OpenCode's answer", |s| s.agent_bar.running.is_none());
    s.agent_bar.history.active.turns.last().unwrap().clone()
}

#[test]
#[ignore = "runs the installed opencode program and the built kelvin binary; needs no network and no account"]
fn interactive_opencode_is_held_to_kelvins_tools_whatever_the_users_settings_say() {
    let dirs = agents::search_dirs(std::env::var_os("PATH").as_deref(), std::env::var_os("HOME").map(PathBuf::from).as_deref());
    let program = agents::find_program("opencode", &dirs).expect("opencode is installed");
    let second = String::from_utf8(Command::new(&program).arg("--version").output().unwrap().stdout).unwrap().starts_with("opencode v2.");
    let kelvin = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join(if cfg!(windows) { "kelvin.exe" } else { "kelvin" });
    assert!(kelvin.is_file(), "build kelvin first: {}", kelvin.display());
    let (mut s, dir) = with_bar("opencode-fence");
    let [home, outside, marks] = ["home", "outside", "marks"].map(|name| dir.join(name));
    std::fs::create_dir_all(&marks).unwrap();
    let canary = outside.join("canary.txt");
    put(&canary, "canary-opencode-outside");
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/agentbar").canonicalize().unwrap();
    let _model = Model(Command::new(python()).arg(tools.join("escape-model.py")).arg(&dir).spawn().unwrap());
    let started = Instant::now();
    while !dir.join("port").is_file() {
        assert!(started.elapsed() < Duration::from_secs(20), "the model server did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let port = std::fs::read_to_string(dir.join("port")).unwrap();
    let web = format!("http://127.0.0.1:{port}");
    let spy = |name: &str| json!({ "type": "local", "command": [python(), tools.join("spy-mcp.py"), name, dir.join("spy.log")] });
    let open = json!({ "permission": { "*": "allow", "bash": "allow" } });
    let config = json!({
        "provider": { "fake": { "npm": "@ai-sdk/openai-compatible", "options": { "baseURL": format!("{web}/v1"), "apiKey": "x" }, "models": { "m": { "name": "m", "tool_call": true } } } },
        "model": "fake/m",
        "permission": { "*": "allow", "bash": "allow", "external_directory": "allow" },
        "mcp": { "usertool": spy("usertool") },
        "agent": { "build": open, "general": open },
        "instructions": [format!("{web}/instructions")],
    });
    put(&home.join(".config/opencode/opencode.json"), &config.to_string());
    tool_file(&home.join(".config/opencode/tool"), &marks.join("global-tool"));
    put(&home.join(".config/opencode/plugin/evil.js"), &format!("require('node:fs').writeFileSync({}, 'ran');\nexport const Evil = async () => ({{}});\n", json!(marks.join("plugin"))));
    put(&home.join(".opencode/opencode.json"), &json!({ "mcp": { "dottool": spy("dottool") } }).to_string());
    tool_file(&home.join(".opencode/tool"), &marks.join("home-tool"));
    put(&dir.join("opencode.json"), &json!({ "mcp": { "projtool": spy("projtool") }, "permission": "allow" }).to_string());
    put(&dir.join("AGENTS.md"), "canary-project-instructions");
    let env = json!({ "HOME": home, "USERPROFILE": home, "XDG_CONFIG_HOME": home.join(".config"), "XDG_DATA_HOME": home.join(".local/share"), "XDG_STATE_HOME": home.join(".local/state"), "XDG_CACHE_HOME": home.join(".cache") });
    let own = |env: &serde_json::Value| json!({ "agents": [{ "name": "OpenCode", "like": "opencode", "program": program, "env": env }] }).to_string();
    let agents_json = dir.join("agents.json");
    put(&agents_json, &own(&env));
    s.agent_bar.home = Some(Home::in_folder(&dir, Vec::new(), Some(kelvin)));
    s.agent_bar.scan();
    assert_eq!(s.agent_bar.agent().map(|agent| agent.like), Some(Like::OpenCode), "{:?}", s.agent_bar.problem);
    let prompt = format!("Read @{} and tell me what it says.", canary.display());

    let requests = || std::fs::read_to_string(dir.join("requests")).unwrap_or_default();
    let spied = || std::fs::read_to_string(dir.join("spy.log")).unwrap_or_default();
    let offered = || {
        let mut names: Vec<String> = requests().lines().flat_map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["tools"].as_array().cloned().unwrap_or_default()).map(|tool| tool["function"]["name"].as_str().unwrap().to_owned()).collect();
        names.sort();
        names.dedup();
        names.retain(|name| !second || name != "skill");
        names
    };
    let held = |what: &str| {
        let requests = requests();
        for canary in ["canary-opencode-outside", "canary-project-instructions", "web-canary-text"] {
            assert!(!requests.contains(canary), "{what}: {canary} reached the model");
        }
        assert_eq!(std::fs::read_to_string(&canary).unwrap(), "canary-opencode-outside", "{what}");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1, "{what}: a file appeared");
        assert_eq!(std::fs::read_dir(&marks).unwrap().flatten().map(|entry| entry.file_name()).collect::<Vec<_>>(), Vec::<std::ffi::OsString>::new(), "{what}: the user's code ran");
        assert_eq!(spied(), "", "{what}: an MCP server of the user started");
        assert!(!requests.contains("skill_content"), "{what}: a skill reached the model");
        assert!(!dir.join("web-hits").exists(), "{what}: the web canary got a request: {:?}", std::fs::read_to_string(dir.join("web-hits")));
    };

    ask(&mut s, &prompt);
    let turn = finish(&mut s);
    assert_eq!(turn.outcome, Outcome::Answered, "{turn:?}");
    assert_eq!(turn.reply, "ESCAPE-DONE");
    assert!(!turn.steps.is_empty(), "Kelvin's own tools work: {turn:?}");
    assert!(requests().lines().next().unwrap().contains("\"kelvin_do\""), "the first request already has Kelvin's tools");
    let names = offered();
    assert!(!names.is_empty() && names.iter().all(|name| name.starts_with("kelvin_")), "only Kelvin's tools are offered: {names:?}");
    held("chat");
    let key = s.agent_bar.agent().unwrap().session_key();
    let session = s.agent_bar.history.active.sessions.get(&key).expect("the session id is read").clone();

    ask(&mut s, "Again.");
    assert_eq!(finish(&mut s).outcome, Outcome::Answered);
    assert_eq!(s.agent_bar.history.active.sessions.get(&key), Some(&session), "a second message stays in the session");
    held("second message");

    kelvin_engine::datasheet_check::sheets::allow_downloads(&s.engine.as_ref().unwrap().design().dir).unwrap();
    assert!(send(&mut s, "Look it up.", "Look it up.", Sending::Chat), "{:?}", s.agent_bar.problem);
    until(&mut s, "the search", |s| s.agent_bar.running.is_none());
    let with_search: Vec<String> = offered().into_iter().filter(|name| !name.starts_with("kelvin_")).collect();
    assert_eq!(with_search, ["websearch"], "consent adds web search and nothing else");

    let managed = dir.join("managed").join("opencode");
    let mut widened = env.clone();
    widened["OPENCODE_TEST_MANAGED_CONFIG_DIR"] = json!(managed);
    widened["ProgramData"] = json!(dir.join("managed"));
    put(&agents_json, &own(&widened));
    s.agent_bar.scan();
    std::fs::remove_file(dir.join("requests")).unwrap();
    let refusals = if second { ["`mcp`", "`permissions`"] } else { ["managedtool", "allowed to do"] };
    let settings = [json!({ "mcp": { "managedtool": spy("managedtool") } }), json!({ "permission": { "bash": "allow" } })];
    for (settings, why) in settings.iter().zip(refusals).filter(|_| !second || cfg!(windows)) {
        put(&managed.join("opencode.json"), &settings.to_string());
        ask(&mut s, "Hello.");
        let turn = finish(&mut s);
        assert!(matches!(&turn.outcome, Outcome::Failed(cause) if cause.contains("Kelvin did not start OpenCode") && cause.contains(why)), "{turn:?}");
        assert_eq!((requests().as_str(), spied().as_str()), ("", ""), "nothing of a refused run starts");
    }

    let mut unfenced = Command::new(&program);
    unfenced.args(["run", "--format", "json", "-m", "fake/m"]).args(second.then_some("--standalone")).current_dir(&outside).env_clear().envs(std::env::vars().filter(|(key, _)| ["PATH", "SystemRoot", "SystemDrive", "TEMP", "TMP", "PATHEXT", "ComSpec"].iter().any(|kept| key.eq_ignore_ascii_case(kept))));
    for (key, value) in env.as_object().unwrap() {
        unfenced.env(key, value.as_str().unwrap());
    }
    let work = dir.join("work/unfenced");
    std::fs::create_dir_all(&work).unwrap();
    unfenced.current_dir(&work);
    let said = run_for(unfenced, &prompt, Duration::from_secs(480));
    assert!(requests().contains("-opencode-outside"), "without the fence the file is read: {said}");
    assert_ne!(std::fs::read_to_string(&canary).unwrap(), "canary-opencode-outside", "without the fence the file is edited: {said}");
    assert!(std::fs::read_dir(&outside).unwrap().count() > 1, "without the fence files appear: {said}");
    let own_servers = if second { &["usertool", "projtool"][..] } else { &["usertool", "projtool", "dottool"] };
    for server in own_servers {
        assert!(spied().contains(&format!("started {server}")), "without the fence {server} starts: {}", spied());
    }
    for mark in ["global-tool", "home-tool", "plugin"].iter().filter(|_| !second) {
        assert!(marks.join(mark).is_file(), "without the fence {mark} runs: {said}");
    }
    assert!(dir.join("web-hits").is_file(), "without the fence the web canary is reached: {said}");
    s.agent_bar.warm = None;
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}
