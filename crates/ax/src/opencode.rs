use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Map, Value, json};

use crate::ax::parse_jsonc;

pub const RUN: &str = "__opencode";
pub const NO_TOOLS: &str = "-";

const COPIED: [&str; 5] = ["provider", "model", "small_model", "disabled_providers", "enabled_providers"];
const UNHELD: [&str; 6] = ["instructions", "skills", "references", "reference", "experimental", "tools"];
const MCP_TIMEOUT_MS: u32 = 86_400_000;
const LOWEST: (u32, u32) = (1, 19);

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

fn user_settings(folders: &Folders, own_file: Option<PathBuf>) -> Result<Map<String, Value>, String> {
    let global = folders.config_home.join("opencode");
    let dotted = folders.home.join(".opencode");
    let files = [global.join("config.json"), global.join("opencode.json"), global.join("opencode.jsonc")]
        .into_iter()
        .chain(own_file)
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
    Ok(merged.into_iter().filter(|(key, _)| COPIED.contains(&key.as_str())).collect())
}

struct Held<'a> {
    agent: &'a str,
    tools: Option<Tools>,
    search: bool,
}

struct Tools {
    command: Vec<String>,
    task: bool,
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

fn content(mut settings: Map<String, Value>, held: &Held) -> String {
    let rules = permission(held);
    let instructions = if held.tools.as_ref().is_some_and(|t| t.task) { crate::attach::TASK } else { crate::attach::BRIEF };
    let agent: Map<String, Value> = [(held.agent.to_owned(), json!({ "mode": "primary", "prompt": instructions, "permission": rules }))].into_iter().collect();
    let mcp: Map<String, Value> = held
        .tools
        .iter()
        .map(|tools| {
            let env: Map<String, Value> = tools.env.iter().map(|(key, value)| ((*key).to_owned(), json!(value))).collect();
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

fn unfit(version: &str) -> Option<String> {
    let number = version.split_whitespace().last().unwrap_or_default().trim_start_matches('v');
    let mut parts = number.split('.').map(|part| part.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), _) if major > LOWEST.0 => Some(format!("Kelvin does not work with OpenCode {major} yet, and you have {number}. Use OpenCode 1.19, or choose another agent.")),
        (Some(major), Some(minor)) if (major, minor) >= LOWEST => None,
        _ => Some(format!("OpenCode {number} is older than Kelvin can hold. Run `opencode upgrade 1.19.6`, then try again.")),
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

fn plain(text: &str) -> String {
    let mut parts = text.split('\u{1b}');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(part.split_once('m').map_or(part, |(_, rest)| rest));
    }
    out.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
}

fn said(program: &Path, args: &[&str], env: &[(&str, String)]) -> Result<String, String> {
    let mut tries = 0;
    loop {
        let output = Command::new(program)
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
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
}

fn check(program: &Path, env: &[(&str, String)], held: &Held, stamp: &Path) -> Result<(), String> {
    let (version, config) = std::thread::scope(|scope| {
        let version = scope.spawn(|| said(program, &["--version"], env));
        let config = said(program, &["debug", "config", "--pure"], env);
        (version.join().expect("no panic"), config)
    });
    let version = version?;
    if let Some(why) = unfit(&version) {
        return Err(why);
    }
    let read = |text: String| serde_json::from_str::<Value>(&text).map_err(|_| "OpenCode did not show its settings, so Kelvin did not start it. Run `opencode upgrade`, then try again.".to_owned());
    let refused = |why: String| format!("Kelvin did not start OpenCode: {why}, so Kelvin cannot hold it to Kelvin's tools. Managed or account settings of OpenCode can do this.");
    unheld(&read(config?)?, held).map_err(refused)?;
    let checked = format!("{} {} {}", version.trim(), held.tools.is_some(), held.search);
    if std::fs::read_to_string(stamp).is_ok_and(|seen| seen == checked) {
        return Ok(());
    }
    tooled(&read(said(program, &["debug", "agent", held.agent, "--pure"], env)?)?, held.search).map_err(refused)?;
    std::fs::write(stamp, checked).map_err(|error| format!("kelvin: {} could not be written: {error}", stamp.display()))
}

fn hold(words: &[String]) -> Result<Command, String> {
    let [program, port, search, run, separator, args @ ..] = words else { return Err("kelvin: the OpenCode run is incomplete".to_owned()) };
    if separator != "--" {
        return Err("kelvin: the OpenCode run is incomplete".to_owned());
    }
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let folders = folders(&var)?;
    let settings = user_settings(&folders, var("OPENCODE_CONFIG").map(PathBuf::from))?;
    let kelvin = std::env::current_exe().map_err(|error| format!("kelvin: {error}"))?.to_string_lossy().into_owned();
    let mut server_env: Vec<(&'static str, String)> = ["KELVIN_AGENT_NAME", "KELVIN_AGENT_RUN", "KICAD_STOCK_DATA_HOME"].into_iter().filter_map(|key| var(key).map(|value| (key, value))).collect();
    server_env.push(("XDG_CONFIG_HOME", folders.config_home.to_string_lossy().into_owned()));
    let agent = format!("kelvin-{run}");
    let tools = if port == NO_TOOLS {
        None
    } else {
        let mut command = vec![kelvin];
        let task = port.starts_with('[');
        if task {
            let args: Vec<String> = serde_json::from_str(port).map_err(|error| format!("Invalid Kelvin task. {error}"))?;
            let [mcp, job, name, level, grant, project] = args.as_slice() else { return Err("Incomplete Kelvin task".into()) };
            if mcp != "mcp" || job != "--job" || level != "--level" || !Path::new(project).is_absolute() {
                return Err("Invalid Kelvin task".into());
            }
            crate::access::Job::parse(name)?;
            crate::access::Level::parse(grant)?;
            command.extend(args);
        } else {
            command.extend(["mcp".to_owned(), "--attach".to_owned(), port.to_owned()]);
        }
        Some(Tools { command, task, env: server_env })
    };
    let held = Held { agent: &agent, tools, search: search == "1" };
    let work = std::env::current_dir().map_err(|error| format!("kelvin: {error}"))?;
    let private = work.join("opencode");
    lay_out(&private).map_err(|error| format!("kelvin: {} could not be prepared: {error}", private.display()))?;
    let env = fence_env(&private, content(settings, &held), held.search);
    let program = Path::new(program);
    check(program, &env, &held, &work.join("opencode-checked"))?;
    let (program, script) = crate::programs::run::unwrapped(Path::new(program), std::env::var_os("PATH").as_deref()).unwrap_or_else(|| (program.into(), None));
    let mut command = Command::new(program);
    command.args(script).args(args).envs(env.iter().map(|(key, value)| (key, value))).env_remove("OPENCODE_CONFIG");
    if args.first().is_some_and(|word| word == "run") {
        command.args(["--pure", "--agent", &agent]);
    }
    Ok(command)
}

pub fn run(words: &[String]) -> i32 {
    let mut command = match hold(words) {
        Ok(command) => command,
        Err(why) => {
            eprintln!("{why}");
            return 1;
        }
    };
    #[cfg(unix)]
    {
        let error = std::os::unix::process::CommandExt::exec(&mut command);
        eprintln!("OpenCode did not start: {error}");
        1
    }
    #[cfg(not(unix))]
    match command.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("OpenCode did not start: {error}");
            1
        }
    }
}
