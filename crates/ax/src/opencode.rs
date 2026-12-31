use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::ax::parse_jsonc;

pub const RUN: &str = "__opencode";
pub const NO_TOOLS: &str = "-";

const COPIED: [&str; 5] = ["provider", "model", "small_model", "disabled_providers", "enabled_providers"];
const COPIED_2: [&str; 2] = ["providers", "policies"];
const PASSED_2: [&str; 13] = ["$schema", "providers", "model", "policies", "enterprise", "username", "timezone", "update", "compaction", "tool_output", "media", "warming", "watcher"];
const UNHELD: [&str; 6] = ["instructions", "skills", "references", "reference", "experimental", "tools"];
const MCP_TIMEOUT_MS: u32 = 86_400_000;
const LOWEST: (u32, u32) = (1, 19);
const HIGHEST: u32 = 2;
const MCP_START: Duration = Duration::from_secs(30);
// Forced by OpenCode 2: it gives a server's tools to the model 100 ms after it calls the server connected.
const TOOLS_READY: Duration = Duration::from_millis(500);
const SERVER_START: Duration = Duration::from_secs(60);

#[derive(Debug)]
struct Folders {
    home: PathBuf,
    config_home: PathBuf,
}

fn folders(var: &impl Fn(&str) -> Option<String>) -> Result<Folders, String> {
    let home = var("HOME").or_else(|| var("USERPROFILE")).map(PathBuf::from).ok_or("HOME is not set")?;
    let config_home = var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    Ok(Folders { home, config_home })
}

fn merge(into: &mut Value, from: Value) {
    match (into, from) {
        (Value::Object(into), Value::Object(from)) => {
            for (key, value) in from {
                merge(into.entry(key).or_insert(Value::Null), value);
            }
        }
        (into, from) => *into = from,
    }
}

fn anchored(value: &mut Value, folder: &Path) {
    match value {
        Value::String(text) => {
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some((before, after)) = rest.split_once("{file:") {
                out.push_str(before);
                out.push_str("{file:");
                let named = after.split('}').next().unwrap_or_default();
                if !named.starts_with('~') && !Path::new(named).has_root() {
                    out.push_str(&folder.join("").to_string_lossy());
                }
                rest = after;
            }
            out.push_str(rest);
            *text = out;
        }
        Value::Array(list) => list.iter_mut().for_each(|value| anchored(value, folder)),
        Value::Object(map) => map.values_mut().for_each(|value| anchored(value, folder)),
        _ => {}
    }
}

fn user_settings(folders: &Folders, own_file: Option<&Path>) -> Result<Map<String, Value>, String> {
    let global = folders.config_home.join("opencode");
    let dotted = folders.home.join(".opencode");
    let files = [global.join("config.json"), global.join("opencode.json"), global.join("opencode.jsonc")]
        .into_iter()
        .chain(own_file.map(Path::to_owned))
        .chain([dotted.join("opencode.json"), dotted.join("opencode.jsonc")]);
    let mut merged = json!({});
    for file in files {
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Kelvin cannot read {}: {error}", file.display())),
        };
        let mut read = parse_jsonc(&text).map_err(|error| format!("Kelvin cannot read {}: {error}", file.display()))?;
        anchored(&mut read, file.parent().unwrap_or(Path::new("")));
        merge(&mut merged, read);
    }
    let Value::Object(merged) = merged else { return Ok(Map::new()) };
    Ok(merged)
}

struct Held<'a> {
    agent: &'a str,
    tools: Option<Tools>,
    search: bool,
}

struct Tools {
    command: Vec<String>,
    prompt: String,
    env: Vec<(&'static str, String)>,
}

fn permission(held: &Held) -> Value {
    let mut rules = Map::new();
    rules.insert("*".to_owned(), json!("deny"));
    if held.tools.is_some() {
        rules.insert("kelvin_*".to_owned(), json!("allow"));
    }
    if held.search {
        rules.insert("websearch".to_owned(), json!("allow"));
    }
    Value::Object(rules)
}

fn content(mut settings: Map<String, Value>, held: &Held, major: u32) -> String {
    settings.retain(|key, _| COPIED.contains(&key.as_str()) || (major == 2 && COPIED_2.contains(&key.as_str())));
    let rules = permission(held);
    let instructions = held.tools.as_ref().map_or(crate::attach::BRIEF, |tools| &tools.prompt);
    let agent: Map<String, Value> = [(held.agent.to_owned(), json!({ "mode": "primary", "prompt": instructions, "permission": rules }))].into_iter().collect();
    let mcp: Map<String, Value> = held
        .tools
        .iter()
        .map(|tools| {
            let env: Map<String, Value> = tools.env.iter().map(|(key, value)| ((*key).to_owned(), json!(value))).collect();
            if major == 2 {
                let server = json!({ "type": "local", "command": tools.command, "environment": env, "codemode": false, "timeout": { "execution": MCP_TIMEOUT_MS } });
                return ("servers".to_owned(), json!({ "kelvin": server }));
            }
            ("kelvin".to_owned(), json!({ "type": "local", "command": tools.command, "environment": env, "enabled": true, "timeout": MCP_TIMEOUT_MS }))
        })
        .collect();
    settings.extend(
        [
            ("agent", Value::Object(agent)),
            ("default_agent", json!(held.agent)),
            ("permission", rules),
            ("mcp", Value::Object(mcp)),
            ("share", json!("disabled")),
            ("autoupdate", json!(false)),
            ("snapshot", json!(false)),
            ("formatter", json!(false)),
            ("lsp", json!(false)),
        ]
        .map(|(key, value)| (key.to_owned(), value)),
    );
    if major == 2 {
        settings.insert("websearch".to_owned(), if held.search { json!({ "provider": "exa" }) } else { json!(false) });
    }
    Value::Object(settings).to_string()
}

fn fence_env(private: &Path, content: String, search: bool) -> Vec<(&'static str, String)> {
    let mut env = vec![
        ("XDG_CONFIG_HOME", private.join("config").to_string_lossy().into_owned()),
        ("OPENCODE_TEST_HOME", private.join("home").to_string_lossy().into_owned()),
        ("OPENCODE_CONFIG_CONTENT", content),
    ];
    for flag in ["OPENCODE_DISABLE_PROJECT_CONFIG", "OPENCODE_DISABLE_AUTOUPDATE", "OPENCODE_DISABLE_MODELS_FETCH", "OPENCODE_DISABLE_LSP_DOWNLOAD", "OPENCODE_DISABLE_EXTERNAL_SKILLS", "OPENCODE_DISABLE_CLAUDE_CODE", "OPENCODE_PURE"] {
        env.push((flag, "1".to_owned()));
    }
    if search {
        env.push(("OPENCODE_ENABLE_EXA", "1".to_owned()));
    }
    env
}

fn lay_out(private: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(private) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let config = private.join("config/opencode");
    std::fs::create_dir_all(config.join("node_modules"))?;
    std::fs::create_dir_all(private.join("home"))?;
    std::fs::write(config.join("package.json"), json!({ "dependencies": { "@opencode-ai/plugin": "*" } }).to_string())?;
    std::fs::write(config.join("package-lock.json"), json!({ "lockfileVersion": 3, "packages": { "": { "dependencies": { "@opencode-ai/plugin": "*" } } } }).to_string())
}

fn fit(version: &str, program: &Path) -> Result<u32, String> {
    let number = version.split_whitespace().last().unwrap_or_default().trim_start_matches('v');
    let mut parts = number.split('.').map(|part| part.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), _) if major > HIGHEST => Err(format!("Kelvin does not work with OpenCode {major} yet, and you have {number}. Use OpenCode {HIGHEST}, or choose another agent.")),
        (Some(major), Some(minor)) if (major, minor) >= LOWEST => Ok(major),
        _ => Err(format!("Kelvin found OpenCode {number} at {program}, and needs {}.{} or later. Run `{program} upgrade`, then try again.", LOWEST.0, LOWEST.1, program = program.display())),
    }
}

fn unheld(config: &Value, held: &Held) -> Result<(), String> {
    if let Some(key) = UNHELD.iter().find(|key| config.get(**key).is_some_and(|value| !value.is_null())) {
        return Err(format!("its settings add `{key}`"));
    }
    if config["plugin"].as_array().is_some_and(|plugins| !plugins.is_empty()) {
        return Err("its settings add a plugin".to_owned());
    }
    if let Some(name) = config["mcp"].as_object().into_iter().flat_map(Map::keys).find(|name| name.as_str() != "kelvin" || held.tools.is_none()) {
        return Err(format!("its settings add the MCP server {name}"));
    }
    if let Some(tools) = &held.tools
        && config["mcp"]["kelvin"]["command"] != json!(tools.command)
    {
        return Err("its settings replace Kelvin's MCP server".to_owned());
    }
    if config["share"] != "disabled" || config["default_agent"] != held.agent {
        return Err("its settings override Kelvin's".to_owned());
    }
    let rules = permission(held);
    if config["permission"] != rules || config["agent"][held.agent]["permission"] != rules {
        return Err("its settings change what the agent is allowed to do".to_owned());
    }
    Ok(())
}

fn tooled(agent: &Value, search: bool) -> Result<(), String> {
    let tools = agent["tools"].as_object().ok_or("it does not say which tools its agent has")?;
    match tools.iter().find(|(name, on)| on.as_bool() != Some(false) && !(search && name.as_str() == "websearch")) {
        Some((name, _)) => Err(format!("its agent still has the tool {name}")),
        None => Ok(()),
    }
}

fn rules_2(held: &Held) -> Vec<Value> {
    let rules = permission(held);
    rules.as_object().into_iter().flatten().map(|(action, effect)| json!({ "action": action, "resource": "*", "effect": effect })).collect()
}

fn unheld_2(entries: &Value, held: &Held, private: &Path) -> Result<(), String> {
    let entries = entries.as_array().ok_or("it does not list its settings")?;
    let mut own = None;
    for entry in entries {
        if entry["type"] == "directory" {
            let folder = Path::new(entry["path"].as_str().unwrap_or_default());
            let known = |name: &std::ffi::OsStr| name == "opencode.json" || name == "opencode.jsonc";
            if folder.canonicalize().ok() != private.canonicalize().ok()
                && let Some(extra) = std::fs::read_dir(folder).into_iter().flatten().flatten().find(|file| !known(&file.file_name()))
            {
                return Err(format!("its settings add {}", extra.path().display()));
            }
            continue;
        }
        let info = entry["info"].as_object().ok_or("it does not show all its settings")?;
        if entry.get("path").is_none() && info.get("default_agent").is_some_and(|agent| agent == held.agent) {
            own = Some(&entry["info"]);
        } else if let Some(key) = info.keys().find(|key| !PASSED_2.contains(&key.as_str())) {
            return Err(format!("its settings add `{key}`"));
        }
    }
    let own = own.ok_or("it did not take Kelvin's settings")?;
    let rules = json!(rules_2(held));
    if own["share"] != "disabled" || own["permissions"] != rules || own["agents"][held.agent]["permissions"] != rules {
        return Err("it did not take Kelvin's settings".to_owned());
    }
    let servers = own["mcp"]["servers"].as_object().map_or(0, Map::len);
    let started = held.tools.as_ref().is_none_or(|tools| own["mcp"]["servers"]["kelvin"]["command"] == json!(tools.command));
    if servers != usize::from(held.tools.is_some()) || !started {
        return Err("its settings replace Kelvin's MCP server".to_owned());
    }
    Ok(())
}

fn tooled_2(agents: &Value, held: &Held) -> Result<(), String> {
    let agent = agents.as_array().into_iter().flatten().find(|agent| agent["id"] == held.agent).ok_or("it does not have Kelvin's agent")?;
    let rules = agent["permissions"].as_array().ok_or("it does not say what its agent is allowed to do")?;
    let own = rules_2(held);
    let shut = rules.iter().rposition(|rule| *rule == own[0]).ok_or("its agent is not held")?;
    match rules[shut + 1..].iter().find(|rule| rule["effect"] != "deny" && !own.contains(rule)) {
        Some(rule) => Err(format!("its agent is still allowed to use {}", rule["action"].as_str().unwrap_or_default())),
        None => Ok(()),
    }
}

fn args_2(args: &[String], agent: &str, server: &str) -> Vec<String> {
    if args.first().is_some_and(|word| word == "models") {
        return ["api", "--server", server, "get", "/api/model"].map(str::to_owned).to_vec();
    }
    let mut out = ["run", "--server", server, "--agent", agent].map(str::to_owned).to_vec();
    let effort = args.iter().position(|word| word == "--variant").and_then(|at| args.get(at + 1));
    let mut rest = args.iter().skip(1);
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--variant" => drop(rest.next()),
            "--log-level" => out.extend([word.clone(), rest.next().cloned().unwrap_or_default().to_ascii_lowercase()]),
            "-m" => {
                let model = rest.next().cloned().unwrap_or_default();
                out.extend([word.clone(), effort.map_or_else(|| model.clone(), |effort| format!("{model}#{effort}"))]);
            }
            _ => out.push(word.clone()),
        }
    }
    out
}

fn plain(text: &str) -> String {
    let mut parts = text.split('\u{1b}');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(part.split_once('m').map_or(part, |(_, rest)| rest));
    }
    out.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("at ")).collect::<Vec<_>>().join(" ")
}

fn said(program: &Path, args: &[&str], env: &[(&str, String)]) -> Result<String, String> {
    let mut tries = 0;
    loop {
        let output = kelvin_engine::command_line::without_a_window(&mut Command::new(program))
            .args(args)
            .envs(env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|error| format!("{} did not start: {error}", program.display()))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let error = plain(&String::from_utf8_lossy(&output.stderr));
        tries += 1;
        if tries == 3 || !error.contains("database is locked") {
            return Err(format!("OpenCode could not read its settings: {error}"));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn read(text: String) -> Result<Value, String> {
    serde_json::from_str(&text).map_err(|_| "OpenCode did not show its settings, so Kelvin did not start it. Run `opencode upgrade`, then try again.".to_owned())
}

fn refused(why: String) -> String {
    format!("Kelvin did not start OpenCode: {why}, so Kelvin cannot hold it to Kelvin's tools. Managed or account settings of OpenCode can do this.")
}

fn check(program: &Path, env: &[(&str, String)], held: &Held, stamp: &Path) -> Result<u32, String> {
    let (version, config) = std::thread::scope(|scope| {
        let version = scope.spawn(|| said(program, &["--version"], env));
        let config = said(program, &["debug", "config", "--pure"], env);
        (version.join().expect("no panic"), config)
    });
    let version = version?;
    let major = fit(&version, program)?;
    if major == 2 {
        return Ok(major);
    }
    unheld(&read(config?)?, held).map_err(refused)?;
    let checked = format!("{} {} {}", version.trim(), held.tools.is_some(), held.search);
    if std::fs::read_to_string(stamp).is_ok_and(|seen| seen == checked) {
        return Ok(major);
    }
    tooled(&read(said(program, &["debug", "agent", held.agent, "--pure"], env)?)?, held.search).map_err(refused)?;
    std::fs::write(stamp, checked).map_err(|error| format!("kelvin: {} could not be written: {error}", stamp.display()))?;
    Ok(major)
}

struct Server {
    child: std::process::Child,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(program: &Path, env: &[(&str, String)]) -> Result<Server, String> {
    let failed = |why: String| format!("OpenCode's own server did not start: {why}");
    let mut child = kelvin_engine::command_line::without_a_window(&mut Command::new(program))
        .args(["serve", "--stdio", "--port", "0"])
        .envs(env.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed(error.to_string()))?;
    let mut out = BufReader::new(child.stdout.take().expect("the output is piped"));
    let mut server = Server { child, url: String::new() };
    let (send, first) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = out.read_line(&mut line).map(|_| line);
        let _ = send.send(read);
        std::io::copy(&mut out, &mut std::io::sink())
    });
    let line = first.recv_timeout(SERVER_START).map_err(|_| failed("it did not answer. Try again".to_owned()))?.map_err(|error| failed(error.to_string()))?;
    server.url = serde_json::from_str::<Value>(&line).ok().and_then(|ready| ready["url"].as_str().map(str::to_owned)).ok_or_else(|| failed("it did not name its address".to_owned()))?;
    Ok(server)
}

fn connected(program: &Path, env: &[(&str, String)], url: &str) -> Result<(), String> {
    let started = Instant::now();
    let mut ready = None;
    loop {
        let servers = read(said(program, &["api", "--server", url, "get", "/api/mcp"], env)?)?;
        let status = servers["data"].as_array().into_iter().flatten().find(|server| server["name"] == "kelvin").map(|server| &server["status"]);
        match status.and_then(|status| status["status"].as_str()) {
            Some("connected") if ready.get_or_insert_with(Instant::now).elapsed() >= TOOLS_READY => return Ok(()),
            Some("connected") => std::thread::sleep(TOOLS_READY),
            Some("failed") => return Err(format!("OpenCode could not start Kelvin's tools: {}", status.and_then(|status| status["error"].as_str()).unwrap_or_default())),
            _ if started.elapsed() > MCP_START => return Err("OpenCode did not start Kelvin's tools. Try again.".to_owned()),
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn check_2(program: &Path, env: &[(&str, String)], held: &Held, private: &Path, url: &str) -> Result<(), String> {
    let (config, agents) = std::thread::scope(|scope| {
        let config = scope.spawn(|| said(program, &["debug", "config", "--server", url], env));
        let agents = said(program, &["debug", "agents", "--server", url], env);
        (config.join().expect("no panic"), agents)
    });
    unheld_2(&read(config?)?, held, &private.join("config").join("opencode")).map_err(refused)?;
    tooled_2(&read(agents?)?, held).map_err(refused)?;
    if held.tools.is_some() { connected(program, env, url) } else { Ok(()) }
}

pub(crate) fn task_prompt(args: &[String]) -> Result<String, String> {
    use crate::attach::{BOT, TASK, UNPLACED};
    let incomplete = || "Incomplete Kelvin task".to_owned();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (instructions, bot) = match &words[..] {
        ["mcp", "--job", job, "--level", level, project, bot @ ..] if Path::new(project).is_absolute() => {
            crate::access::Job::parse(job)?;
            crate::access::Level::parse(level)?;
            (TASK, bot)
        }
        ["mcp", "--level", "read", bot @ ..] if !bot.is_empty() => (UNPLACED, bot),
        _ => return Err(incomplete()),
    };
    match bot {
        [] => Ok(instructions.to_owned()),
        ["--crew", crew, "--as", _, "--attempt", attempt] if Path::new(crew).is_absolute() && attempt.parse::<u32>().is_ok() => Ok(format!("{BOT}\n\n{instructions}")),
        _ => Err(incomplete()),
    }
}

fn hold(words: &[String]) -> Result<(Command, Option<Server>), String> {
    let [program, port, search, run, separator, args @ ..] = words else { return Err("kelvin: the OpenCode run is incomplete".to_owned()) };
    if separator != "--" {
        return Err("kelvin: the OpenCode run is incomplete".to_owned());
    }
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let folders = folders(&var)?;
    let settings = user_settings(&folders, var("OPENCODE_CONFIG").as_deref().map(Path::new))?;
    let kelvin = std::env::current_exe().map_err(|error| format!("kelvin: {error}"))?.to_string_lossy().into_owned();
    let mut server_env: Vec<(&'static str, String)> = ["KELVIN_AGENT_NAME", "KELVIN_AGENT_RUN", "KICAD_STOCK_DATA_HOME"].into_iter().filter_map(|key| var(key).map(|value| (key, value))).collect();
    server_env.push(("XDG_CONFIG_HOME", folders.config_home.to_string_lossy().into_owned()));
    let agent = format!("kelvin-{run}");
    let tools = if port == NO_TOOLS {
        None
    } else {
        let mut command = vec![kelvin];
        let prompt = if port.starts_with('[') {
            let args: Vec<String> = serde_json::from_str(port).map_err(|error| format!("Invalid Kelvin task. {error}"))?;
            let prompt = task_prompt(&args)?;
            command.extend(args);
            prompt
        } else {
            command.extend(["mcp".to_owned(), "--attach".to_owned(), port.to_owned()]);
            crate::attach::BRIEF.to_owned()
        };
        Some(Tools { command, prompt, env: server_env })
    };
    let held = Held { agent: &agent, tools, search: search == "1" };
    let work = std::env::current_dir().map_err(|error| format!("kelvin: {error}"))?;
    let private = work.join("opencode");
    lay_out(&private).map_err(|error| format!("kelvin: {} could not be prepared: {error}", private.display()))?;
    let mut env = fence_env(&private, content(settings.clone(), &held, 1), held.search);
    let program = Path::new(program);
    let mut server = None;
    if check(program, &env, &held, &work.join("opencode-checked"))? == 2 {
        env = fence_env(&private, content(settings, &held, 2), held.search);
        env.push(("OPENCODE_PASSWORD", kelvin_engine::kiid::Kiid::random().to_string()));
        let own = serve(program, &env)?;
        check_2(program, &env, &held, &private, &own.url)?;
        server = Some(own);
    }
    let (program, script) = crate::programs::run::unwrapped(Path::new(program), std::env::var_os("PATH").as_deref()).unwrap_or_else(|| (program.into(), None));
    let mut command = Command::new(program);
    command.args(script);
    match &server {
        Some(server) => command.args(args_2(args, &agent, &server.url)),
        None => command.args(args),
    };
    command.envs(env.iter().map(|(key, value)| (key, value))).env_remove("OPENCODE_CONFIG");
    if server.is_none() && args.first().is_some_and(|word| word == "run") {
        command.args(["--pure", "--agent", &agent]);
    }
    Ok((command, server))
}

pub fn run(words: &[String]) -> i32 {
    let (mut command, server) = match hold(words) {
        Ok(held) => held,
        Err(why) => {
            eprintln!("{why}");
            return 1;
        }
    };
    #[cfg(unix)]
    if server.is_none() {
        let error = std::os::unix::process::CommandExt::exec(&mut command);
        eprintln!("OpenCode did not start: {error}");
        return 1;
    }
    let status = command.status();
    drop(server);
    match status {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("OpenCode did not start: {error}");
            1
        }
    }
}
