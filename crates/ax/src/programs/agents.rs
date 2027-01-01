use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::access::Level;
use crate::attach::TOKEN_VAR;
use serde::Deserialize;
use serde_json::json;

pub use crate::attach::BRIEF;
pub use crate::ax::{find_program, search_dirs};

const SESSION_ID_MAX: usize = 128;
pub(super) const PASSED_ENV: [&str; 19] = ["PATH", "HOME", "USER", "LOGNAME", "LANG", "TZ", "TMPDIR", "USERPROFILE", "USERNAME", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "SystemRoot", "SystemDrive", "TEMP", "TMP", "PATHEXT", "ComSpec"];
const PASSED_PREFIX: &str = "LC_";
const CODEX_OFF: [&str; 12] = ["shell_tool", "apps", "browser_use", "browser_use_external", "computer_use", "hooks", "image_generation", "in_app_browser", "plugins", "remote_plugin", "view_image", "tool_suggest"];
pub const CODEX_WITHOUT_CONFIG: &str = "Kelvin starts Codex without your config.toml, so its model and provider settings do not apply: sign in with `codex login`, or name your key in agents.json";
const CODEX_BARE: [&str; 4] = ["agents.enabled=false", "include_environment_context=false", "include_permissions_instructions=false", "skills.include_instructions=false"];
const CODEX_SHOWS_TOOLS: [&str; 4] = ["mcp_servers.kelvin.required=true", "mcp_servers.kelvin.startup_readiness=\"catalog\"", "mcp_servers.kelvin.tool_input_schema_max_bytes=65536", "mcp_servers.kelvin.omit_tools_from=[\"deferred\",\"code_mode\"]"];
const CODEX_INSTRUCTIONS: &str = "codex-instructions.md";
const CODEX_TOOL_TIMEOUT_SEC: u32 = 86_400;
const ACP_PROGRAMS: [(&str, &str, &[&str]); 3] = [
    ("Gemini CLI", "gemini", &["--acp"]),
    ("Antigravity", "agy", &["acp"]),
    ("Grok Build", "grok", &["agent", "stdio"]),
];
const SHARED_TEMP: [&str; 3] = ["/tmp", "/private/tmp", "/var/tmp"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Like {
    Claude,
    Codex,
    Droid,
    OpenCode,
    Acp,
}

impl Like {
    pub const ALL: [Like; 4] = [Like::Claude, Like::Codex, Like::Droid, Like::OpenCode];

    pub fn program(self) -> &'static str {
        match self {
            Like::Claude => "claude",
            Like::Codex => "codex",
            Like::Droid => "droid",
            Like::OpenCode => "opencode",
            Like::Acp => "acp",
        }
    }

    pub fn shown(self) -> &'static str {
        match self {
            Like::Claude => "Claude",
            Like::Codex => "Codex",
            Like::Droid => "Droid",
            Like::OpenCode => "OpenCode",
            Like::Acp => "ACP",
        }
    }

    pub(super) fn own_variables(self) -> &'static [&'static str] {
        match self {
            Like::Claude => &["CLAUDE_CONFIG_DIR"],
            Like::Codex => &["CODEX_HOME"],
            Like::Droid | Like::Acp => &[],
            Like::OpenCode => &["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "OPENCODE_CONFIG"],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub name: String,
    pub like: Like,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub configured: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configured {
    name: String,
    like: Like,
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    #[serde(default)]
    agents: Vec<Configured>,
    #[serde(default)]
    level: Level,
}

#[derive(Debug, PartialEq)]
pub enum ConfigError {
    Unreadable { file: PathBuf, cause: String },
    Malformed { file: PathBuf, cause: String },
    NoProgram { file: PathBuf, agent: String, program: String },
    UnsetVariable { file: PathBuf, agent: String, key: String, from: String },
    SameName { file: PathBuf, agent: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ConfigError::Unreadable { file, cause } => write!(f, "{}: {cause}", file.display()),
            ConfigError::Malformed { file, cause } => write!(f, "{}: {cause}; each agent needs name, like (claude, codex, droid, opencode or acp) and program", file.display()),
            ConfigError::NoProgram { file, agent, program } => write!(f, "{}: agent {agent} names the program {program}, which is not on this computer", file.display()),
            ConfigError::UnsetVariable { file, agent, key, from } => write!(f, "{}: agent {agent} takes {key} from ${from}, which is not set; write $${from} for a literal $", file.display()),
            ConfigError::SameName { file, agent } => write!(f, "{}: two agents are named {agent}; give each its own name", file.display()),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Target<'a> {
    Editor { port: u16, token: &'a str },
    Copy { project: &'a Path, job: crate::access::Job, level: Level },
    Member { project: Option<&'a Path>, job: crate::access::Job, level: Level, crew: &'a Path, name: &'a str, attempt: u32 },
}

pub struct Ask<'a> {
    pub choice: &'a super::models::Choice,
    pub prompt: &'a str,
    pub session: Option<&'a str>,
    pub kelvin: &'a Path,
    pub target: Target<'a>,
    pub run: &'a str,
    pub work: &'a Path,
    pub search: bool,
}

pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub stdin: String,
    pub files: Vec<(PathBuf, String)>,
    pub keep: Option<std::time::Duration>,
    pub acp: Option<super::acp::Opening>,
}

pub(super) fn user_line(prompt: &str) -> String {
    format!("{}\n", json!({ "type": "user", "message": { "role": "user", "content": prompt } }))
}

pub fn detect(dirs: &[PathBuf]) -> Vec<Agent> {
    let own = Like::ALL.iter().map(|&like| (like.shown(), like, like.program(), &[][..]));
    let spoken = ACP_PROGRAMS.iter().map(|&(name, program, args)| (name, Like::Acp, program, args));
    own.chain(spoken).filter_map(|(name, like, program, args)| find_program(program, dirs).map(|program| Agent { name: name.to_owned(), like, program, args: words(args), env: Vec::new(), configured: false })).collect()
}

fn value_of(file: &Path, agent: &str, key: String, value: String, lookup: &impl Fn(&str) -> Option<String>) -> Result<(String, String), ConfigError> {
    if let Some(literal) = value.strip_prefix("$$") {
        return Ok((key, format!("${literal}")));
    }
    match value.strip_prefix('$') {
        Some(from) => match lookup(from) {
            Some(value) => Ok((key, value)),
            None => Err(ConfigError::UnsetVariable { file: file.to_path_buf(), agent: agent.to_owned(), key, from: from.to_owned() }),
        },
        None => Ok((key, value)),
    }
}

fn read(file: &Path) -> Result<Option<ConfigFile>, ConfigError> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ConfigError::Unreadable { file: file.to_path_buf(), cause: error.to_string() }),
    };
    serde_json::from_str(&text).map(Some).map_err(|error| ConfigError::Malformed { file: file.to_path_buf(), cause: error.to_string() })
}

pub fn level(file: &Path) -> Result<Level, ConfigError> {
    Ok(read(file)?.map(|config| config.level).unwrap_or_default())
}

pub fn configured(file: &Path, dirs: &[PathBuf], lookup: impl Fn(&str) -> Option<String>) -> Result<Vec<Agent>, ConfigError> {
    let Some(config) = read(file)? else { return Ok(Vec::new()) };
    let mut agents: Vec<Agent> = Vec::new();
    for agent in config.agents {
        if agents.iter().any(|known| known.name == agent.name) {
            return Err(ConfigError::SameName { file: file.to_path_buf(), agent: agent.name });
        }
        let program = find_program(&agent.program, dirs).ok_or_else(|| ConfigError::NoProgram { file: file.to_path_buf(), agent: agent.name.clone(), program: agent.program })?;
        let env = agent.env.into_iter().map(|(key, value)| value_of(file, &agent.name, key, value, &lookup)).collect::<Result<_, _>>()?;
        agents.push(Agent { name: agent.name, like: agent.like, program, args: agent.args, env, configured: true });
    }
    Ok(agents)
}

pub fn listed(detected: Vec<Agent>, configured: Vec<Agent>) -> Vec<Agent> {
    let mut agents: Vec<Agent> = detected.into_iter().filter(|agent| !configured.iter().any(|own| own.name == agent.name)).collect();
    agents.extend(configured);
    agents
}

pub fn session_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= SESSION_ID_MAX && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

pub fn passed_env(like: Like, vars: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    let own = like.own_variables();
    vars.into_iter().filter(|(key, _)| key.starts_with(PASSED_PREFIX) || (key.starts_with("KICAD") && (key.ends_with("_DIR") || key.ends_with("_HOME"))) || PASSED_ENV.iter().chain(own).any(|name| name.eq_ignore_ascii_case(key))).collect()
}

fn toml_string(text: &str) -> String {
    serde_json::to_string(text).expect("strings serialize")
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

fn codex_head(work: &str) -> Vec<String> {
    let mut args = words(&["exec", "--json", "--ignore-user-config", "--skip-git-repo-check", "--ignore-rules", "-C", work]);
    for feature in CODEX_OFF {
        args.extend(words(&["--disable", feature]));
    }
    args
}

impl Agent {
    pub fn use_search_path(&mut self, dirs: &[PathBuf]) {
        if self.env.iter().any(|(key, _)| key.eq_ignore_ascii_case("PATH")) { return; }
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let fallback = std::env::split_paths(&inherited).filter(|dir| dir.is_absolute() && !dirs.contains(dir));
        let search = dirs.iter().filter(|dir| dir.is_absolute()).cloned().chain(fallback);
        if let Ok(path) = std::env::join_paths(search) && let Ok(path) = path.into_string() {
            self.env.push(("PATH".into(), path));
        }
    }

    pub(super) fn profile_env(&self) -> &[(String, String)] {
        match self.env.split_last() {
            Some(((key, _), rest)) if key == "PATH" && !self.configured => rest,
            _ => &self.env,
        }
    }

    pub fn session_key(&self) -> String {
        if self.configured || super::accounts::profile_id(self).is_some() { self.key() } else { self.name.clone() }
    }

    pub fn key(&self) -> String {
        if let Some(id) = super::accounts::profile_id(self) {
            return format!("profile|{}|{id}", self.like.program());
        }
        let kind = if self.configured { "configured" } else { "installed" };
        format!("{kind}|{}|{}|{}", self.like.program(), self.name, self.program.display())
    }

    fn launch_program(&self) -> PathBuf {
        if cfg!(target_os = "macos") && self.like == Like::Codex
            && let Ok(path) = self.program.canonicalize()
        {
            return path;
        }
        self.program.clone()
    }

    fn codex_settings(&self, work: &str, home: Option<&PathBuf>, search: bool) -> Vec<String> {
        let head = ["approval_policy=\"never\"".to_owned(), format!("web_search=\"{}\"", if search { "cached" } else { "disabled" })];
        if cfg!(windows) {
            // Forced by Codex: on Windows a permission profile needs an administrator's sandbox setup, and the read-only mode refuses each command and patch without one.
            return head.into_iter().chain(["sandbox_mode=\"read-only\"".to_owned()]).collect();
        }
        let mut readable = vec![work.to_owned()];
        for dir in [self.program.parent().map(Path::to_path_buf), std::fs::canonicalize(&self.program).ok().and_then(|path| path.parent().map(Path::to_path_buf))].into_iter().flatten() {
            if home == Some(&dir) {
                continue;
            }
            let dir = dir.to_string_lossy().into_owned();
            if !readable.contains(&dir) {
                readable.push(dir);
            }
        }
        let mut filesystem: Vec<String> = readable.iter().map(|dir| format!("{}=\"read\"", toml_string(dir))).collect();
        if cfg!(unix) {
            filesystem.extend(SHARED_TEMP.iter().map(|dir| format!("{}=\"none\"", toml_string(dir))));
        }
        let filesystem = filesystem.join(",");
        head.into_iter().chain(["default_permissions=\"kelvin\"".to_owned(), format!("permissions.kelvin.filesystem={{\":minimal\"=\"read\",{filesystem}}}")]).collect()
    }

    fn opencode_launch(&self, kelvin: &Path, port: &str, search: bool, run: &str, rest: &[String]) -> (PathBuf, Vec<String>) {
        let mut args = words(&[crate::opencode::RUN, &self.program.to_string_lossy(), port, if search { "1" } else { "0" }, run, "--"]);
        args.extend_from_slice(rest);
        (kelvin.to_path_buf(), args)
    }

    pub(super) fn environment(&self, vars: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut env = passed_env(self.like, vars);
        if !self.configured && !self.profile_env().is_empty() {
            env.retain(|(key, _)| !self.like.own_variables().iter().any(|own| own.eq_ignore_ascii_case(key)));
        }
        env.retain(|(key, _)| !self.env.iter().any(|(own, _)| own.eq_ignore_ascii_case(key)));
        env.extend(self.env.iter().cloned());
        env
    }

    pub fn lists_models(&self) -> bool {
        self.like == Like::OpenCode || self.like == Like::Acp && !self.configured && matches!(self.name.as_str(), "Antigravity" | "Grok Build")
    }

    pub fn models(&self, kelvin: &Path, work: &Path) -> Result<super::models::Catalog, String> {
        let env = self.environment(std::env::vars().collect());
        let (program, args) = if self.like == Like::Acp {
            (self.program.clone(), words(&["models"]))
        } else {
            self.opencode_launch(kelvin, crate::opencode::NO_TOOLS, false, "models", &words(&["models", "--verbose"]))
        };
        let launch = Launch { program, args, env, stdin: String::new(), files: Vec::new(), keep: None, acp: None };
        let text = super::run::output(&launch, work)?;
        let catalog = if self.like == Like::Acp { super::models::Catalog::cli(&text) } else { super::models::Catalog::listed(&text) };
        if catalog.names(self.like).is_empty() {
            return Err(format!("{} returned no models. Check your sign-in and try again.", self.name));
        }
        Ok(catalog)
    }

    pub fn launch_text(&self, prompt: &str, work: &Path, kelvin: Option<&Path>, vars: Vec<(String, String)>) -> Option<Launch> {
        if self.configured {
            return None;
        }
        self.message(prompt, work, kelvin, &Default::default(), vars)
    }

    pub fn message(&self, prompt: &str, work: &Path, kelvin: Option<&Path>, choice: &super::models::Choice, vars: Vec<(String, String)>) -> Option<Launch> {
        let work = work.to_string_lossy().into_owned();
        let home = vars.iter().find(|(key, _)| key == "HOME" || key == "USERPROFILE").map(|(_, value)| PathBuf::from(value));
        let env = self.environment(vars);
        if self.like == Like::OpenCode {
            let mut rest = words(&["run", "--format", "json", "--title", "Kelvin report"]);
            choice.append(self.like, &mut rest);
            let (program, args) = self.opencode_launch(kelvin?, crate::opencode::NO_TOOLS, false, "report", &rest);
            return Some(Launch { program, args, env, stdin: prompt.to_owned(), files: Vec::new(), keep: None, acp: None });
        }
        let args = match self.like {
            Like::Claude => {
                let mut args = words(&["-p", "--output-format", "stream-json", "--verbose", "--setting-sources", "", "--settings", r#"{"disableAllHooks":true}"#, "--strict-mcp-config", "--tools", "", "--no-session-persistence"]);
                choice.append(self.like, &mut args);
                args
            }
            Like::Codex => {
                let mut args = codex_head(&work);
                choice.append(self.like, &mut args);
                args.push("--ephemeral".to_owned());
                for setting in self.codex_settings(&work, home.as_ref(), false) {
                    args.extend(["-c".to_owned(), setting]);
                }
                args.push("-".to_owned());
                args
            }
            Like::Droid | Like::OpenCode | Like::Acp => return None,
        };
        Some(Launch { program: self.launch_program(), args, env, stdin: prompt.to_owned(), files: Vec::new(), keep: None, acp: None })
    }

    pub fn launch(&self, ask: &Ask, vars: Vec<(String, String)>) -> Launch {
        let kelvin = ask.kelvin.to_string_lossy().into_owned();
        let (endpoint, server, token, instructions) = match ask.target {
            Target::Editor { port, token } => {
                let port = port.to_string();
                (port.clone(), words(&["mcp", "--attach", &port]), Some(token), BRIEF)
            }
            Target::Copy { project, job, level } => {
                let server = words(&["mcp", "--job", job.name(), "--level", level.name(), &project.to_string_lossy()]);
                (json!(server).to_string(), server, None, crate::attach::TASK)
            }
            Target::Member { project, job, level, crew, name, attempt } => {
                let mut server = words(&["mcp"]);
                match project {
                    Some(project) => server.extend(words(&["--job", job.name(), "--level", level.name(), &project.to_string_lossy()])),
                    None => server.extend(words(&["--level", Level::Read.name()])),
                }
                server.extend(words(&["--crew", &crew.to_string_lossy(), "--as", name, "--attempt", &attempt.to_string()]));
                let instructions = if project.is_some() { crate::attach::TASK } else { crate::attach::UNPLACED };
                (json!(server).to_string(), server, None, instructions)
            }
        };
        let crew = match ask.target {
            Target::Member { crew, .. } => Some(crew),
            _ => None,
        };
        let member = crew.is_some();
        let work = ask.work.to_string_lossy().into_owned();
        let session = ask.session.filter(|id| session_id_ok(id));
        let home = vars.iter().find(|(key, _)| key == "HOME" || key == "USERPROFILE").map(|(_, value)| PathBuf::from(value));
        let stock = vars.iter().find(|(key, _)| key == "KICAD_STOCK_DATA_HOME").cloned();
        let mut env = self.environment(vars);
        if token.is_none() && let Some((key, value)) = stock && !env.iter().any(|(name, _)| *name == key) {
            env.push((key, value));
        }
        env.push(("KELVIN_AGENT_NAME".to_owned(), self.name.clone()));
        env.push(("KELVIN_AGENT_RUN".to_owned(), ask.run.to_owned()));
        if let Some(token) = token {
            env.push((TOKEN_VAR.to_owned(), token.to_owned()));
        }
        let server_env: serde_json::Map<String, serde_json::Value> = [("KELVIN_AGENT_NAME", self.name.as_str()), ("KELVIN_AGENT_RUN", ask.run)].iter().map(|(key, value)| ((*key).to_owned(), json!(value))).collect();
        let mcp_config = json!({ "mcpServers": { "kelvin": { "type": "stdio", "command": kelvin, "args": server, "env": server_env } } }).to_string();
        let mut files = Vec::new();
        let mut stdin = ask.prompt.to_owned();
        let mut program = self.launch_program();
        let mut acp = None;
        let args = match self.like {
            Like::Claude => {
                let mut args = if token.is_some() {
                    stdin = user_line(ask.prompt);
                    words(&["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--setting-sources", "user"])
                } else {
                    let mut args = words(&["-p", "--output-format", "stream-json", "--verbose", "--setting-sources", "", "--settings", r#"{"disableAllHooks":true}"#]);
                    if member {
                        stdin = user_line(ask.prompt);
                        args.extend(words(&["--input-format", "stream-json"]));
                    }
                    args
                };
                args.extend(words(&["--mcp-config", &mcp_config, "--strict-mcp-config", "--tools", if ask.search { "WebSearch" } else { "" }, "--allowedTools", if ask.search { "mcp__kelvin,WebSearch" } else { "mcp__kelvin" }]));
                if member {
                    args.extend(words(&["--system-prompt", &format!("{}\n\n{instructions}", crate::attach::BOT)]));
                } else {
                    args.extend(words(&["--append-system-prompt", instructions]));
                }
                ask.choice.append(self.like, &mut args);
                if let Some(session) = session {
                    args.extend(words(&["--resume", session]));
                }
                args
            }
            Like::Codex => {
                let mut args = codex_head(&work);
                ask.choice.append(self.like, &mut args);
                let mut settings = self.codex_settings(&work, home.as_ref(), ask.search);
                settings.extend([
                    format!("mcp_servers.kelvin.command={}", toml_string(&kelvin)),
                    format!("mcp_servers.kelvin.args={}", json!(server)),
                    format!("mcp_servers.kelvin.env={{KELVIN_AGENT_NAME={},KELVIN_AGENT_RUN={}}}", toml_string(&self.name), toml_string(ask.run)),
                    format!("mcp_servers.kelvin.tool_timeout_sec={CODEX_TOOL_TIMEOUT_SEC}"),
                ]);
                settings.extend(words(&CODEX_SHOWS_TOOLS));
                if let Some(crew) = crew {
                    let file = crew.join(CODEX_INSTRUCTIONS);
                    settings.push(format!("model_instructions_file={}", toml_string(&file.to_string_lossy())));
                    settings.extend(words(&CODEX_BARE));
                    files.push((file, crate::attach::BOT.to_owned()));
                }
                if token.is_some() {
                    settings.push(format!("mcp_servers.kelvin.env_vars=[\"{TOKEN_VAR}\"]"));
                } else if env.iter().any(|(key, _)| key == "KICAD_STOCK_DATA_HOME") {
                    settings.push("mcp_servers.kelvin.env_vars=[\"KICAD_STOCK_DATA_HOME\"]".to_owned());
                }
                for setting in settings {
                    args.extend(["-c".to_owned(), setting]);
                }
                if let Some(session) = session {
                    args.extend(words(&["resume", session]));
                } else {
                    stdin = format!("{instructions}\n\n{}", ask.prompt);
                }
                args.push("-".to_owned());
                args
            }
            Like::Droid => {
                files.push((ask.work.join(".factory").join("mcp.json"), mcp_config));
                let mut args = words(&["exec", "-o", "stream-json", "--cwd", &work, "--only-tools", if ask.search { "MCP:kelvin,WebSearch" } else { "MCP:kelvin" }, "--auto", "high", "--append-system-prompt", instructions]);
                if let Some(session) = session {
                    args.extend(words(&["-s", session]));
                }
                args
            }
            Like::OpenCode => {
                let mut rest = words(&["run", "--format", "json", "--title", "Kelvin", "--print-logs", "--log-level", "ERROR"]);
                ask.choice.append(self.like, &mut rest);
                if let Some(session) = session {
                    rest.extend(words(&["-s", session]));
                }
                let (kelvin, args) = self.opencode_launch(ask.kelvin, &endpoint, ask.search, ask.run, &rest);
                program = kelvin;
                args
            }
            Like::Acp => {
                if session.is_none() {
                    stdin = format!("{instructions}\n\n{}", ask.prompt);
                }
                let mut server_env = vec![("KELVIN_AGENT_NAME", self.name.as_str()), ("KELVIN_AGENT_RUN", ask.run)];
                server_env.extend(token.map(|token| (TOKEN_VAR, token)));
                let server_env: Vec<_> = server_env.into_iter().map(|(name, value)| json!({ "name": name, "value": value })).collect();
                acp = Some(super::acp::Opening {
                    cwd: work,
                    images: Vec::new(),
                    session: session.map(str::to_owned),
                    servers: json!([{ "name": "kelvin", "command": kelvin, "args": server, "env": server_env }]),
                    choice: ask.choice.clone(),
                });
                self.args.clone()
            }
        };
        let keep = if member { Some(super::run::STEERED_FOR) } else { token.is_some().then_some(super::run::WARM_FOR) };
        Launch { program, args, env, stdin, files, keep: keep.filter(|_| self.like == Like::Claude), acp }
    }
}
