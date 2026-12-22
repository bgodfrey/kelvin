use std::io::BufReader;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kelvin_ax::access::{Access, Level};
use kelvin_ax::attach::{DEFAULT_PORT, TOKEN_VAR, token_file, tool_name};
use kelvin_ax::ax::{self, SCRIPTED, Syntax, TOOLS, Views};
use kelvin_ax::claim::{self, Claim};
use kelvin_ax::codemode;
use kelvin_ax::do_tool;
use kelvin_engine::ax::Doc;
use kelvin_engine::core::project::find_project_op;
use kelvin_engine::core::{COMMANDS, Call, Engine, PROJECT_OPS, QUERIES, REWRITES, ROUTE_STEPS, VCS_COMMANDS, VCS_QUERIES, args, find_vcs_command, project_op, vcs_command as run_vcs_command};
use kelvin_engine::core::job::Job;
use serde_json::{Value, json};

use crate::plugin_tools;
use crate::mcp::{self, Hints, Tool, ToolOutput};
use crate::render;
use crate::surface::{full_save, legacy_tools, save_schema};
use crate::recovery::{self, Recovery};

mod remote;
pub(crate) use remote::{Remote, forward, observed, prefetch};

const RUN: u64 = 1;

pub struct Session {
    pub(crate) engine: Option<Engine>,
    pub(crate) views: Views,
    docs: std::cell::OnceCell<Vec<Doc>>,
    pub(crate) local_tools: std::cell::OnceCell<Vec<Tool<Session>>>,
    pub(crate) plugins: kelvin_ax::codemode::Plugins,
    pub(crate) keys: kelvin_ax::do_keys::Keys,
    pub(crate) access: Access,
    pub(crate) opened: Option<PathBuf>,
    pub(crate) claim: Option<Claim>,
    pub(crate) syntax: Syntax,
    late_note: Option<String>,
    run_job: Arc<Job>,
    pub(crate) recovery: Recovery,
    pub(crate) checked: Option<Value>,
}

pub struct Extension {
    pub tools: fn() -> Vec<Tool<Session>>,
}

pub const EXTENSIONS: &[Extension] = &[Extension { tools: plugin_tools::tools }];

impl Session {
    pub(crate) fn new(mut engine: Option<Engine>) -> Session {
        if let Some(engine) = &mut engine {
            engine.set_agent_run(Some(RUN));
        }
        Session { engine, views: Views::default(), docs: Default::default(), local_tools: Default::default(), plugins: Default::default(), keys: kelvin_ax::do_keys::Keys::local(), access: Default::default(), opened: None, claim: None, syntax: Syntax::Mcp, late_note: None, run_job: Default::default(), recovery: Default::default(), checked: None }
    }

    pub(crate) fn for_project(engine: Option<Engine>, project: Option<&str>) -> Session {
        let opened = project.map(|project| ax::design_file(Path::new(project)).unwrap_or_else(|| project.into()));
        Session { opened, ..Session::new(engine) }
    }

    pub(crate) fn adopt(&mut self, mut engine: Engine, path: Option<PathBuf>) {
        if let Some(left) = &self.engine {
            self.recovery.leave(left);
        }
        self.recovery = Recovery::of(&engine);
        engine.set_run_job(self.run_job.clone());
        engine.set_agent_run(Some(RUN));
        self.engine = Some(engine);
        self.opened = path;
        self.views = Views::default();
        self.plugins = Default::default();
        self.keys.leave_project();
    }

    fn open_claimed(&mut self, path: Option<PathBuf>, open: impl FnOnce() -> Result<(Engine, ax::Reply), String>) -> Result<ax::Reply, String> {
        let access = self.entering(path.as_deref())?;
        let claim = path.as_deref().map(claim::take).transpose()?;
        let (engine, reply) = open()?;
        self.access = access;
        self.adopt(engine, path);
        self.claim = claim;
        Ok(reply)
    }

    pub(crate) fn entering(&self, path: Option<&Path>) -> Result<Access, String> {
        path.map_or_else(|| Ok(self.access.clone()), |path| self.access.entering(path).map_err(|failure| failure.to_string()))
    }

    pub(crate) fn admit(&mut self, tool: &str, args: &mut Value) -> Result<(), String> {
        if tool == "save" || matches!(tool, "edit" | "undo" | "redo") && args["preview"] != true {
            self.recovery.before_write()?;
        }
        if tool == "save" {
            if let Some(why) = &self.recovery.held {
                return Err(why.clone());
            }
            if self.run_job.stopped_because().is_some() {
                return Err("The job stopped. Inspect the unsaved design and request a separate save.".to_owned());
            }
        }
        self.access.admit(self.engine.as_mut(), tool, args).map_err(|failure| failure.to_string())
    }

    fn require(&self, needed: Level, target: &str) -> Result<(), String> {
        self.access.level().require(needed, target).map_err(|failure| failure.to_string())
    }

    pub(crate) fn has_unsaved(&self) -> bool {
        self.engine.as_ref().is_some_and(|engine| !engine.modified().is_empty() || engine.project_modified() || engine.drc_rules_modified())
    }

    pub(crate) fn reload(&mut self) -> Result<(), String> {
        let Some(path) = self.opened.clone() else { return Ok(()) };
        let engine = Engine::open(&path).map_err(|error| {
            self.engine = None;
            format!("the files were rewritten and cannot be read again: {error}")
        })?;
        self.adopt(engine, Some(path));
        Ok(())
    }
}

pub fn serve(project: Option<&str>, full_tools: bool, level: Level, source: &str) -> i32 {
    let path = project.map(|project| ax::design_file(Path::new(project)).unwrap_or_else(|| project.into()));
    let opened = Session { access: Access::new(level), ..Session::new(None) }.entering(path.as_deref()).and_then(|access| {
        let claim = path.as_deref().map(claim::take).transpose()?;
        let engine = path.as_deref().map(Engine::open).transpose().map_err(|error| error.to_string())?;
        Ok((access, claim, engine))
    });
    let (access, claim, engine) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    if !full_tools && let Some(engine) = &engine {
        engine.ax().prepare_check();
    }
    let recovery = engine.as_ref().map(Recovery::of).unwrap_or_default();
    let mut session = Session::for_project(engine, project);
    session.recovery = recovery;
    session.claim = claim;
    session.access = access;
    let tools = if full_tools { tools() } else if legacy_surface() { legacy_tools() } else { crate::surface::tools() };
    let stdin = std::io::stdin();
    let instructions = if bare_instructions() { String::new() } else if full_tools || legacy_surface() { codemode::INSTRUCTIONS.to_owned() } else { do_tool::instructions(false) };
    let source = if level != session.access.level() { "project restriction" } else { source };
    let instructions = announce(instructions, session.access.level(), source, false);
    match recovery::converse(&mut session, &tools, &instructions, BufReader::new(stdin), std::io::stdout().lock()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

pub(crate) fn agent_tools() -> Vec<Tool<Session>> {
    let mut tools: Vec<Tool<Session>> = TOOLS
        .iter()
        .filter(|def| !SCRIPTED.contains(&def.name))
        .map(|def| Tool {
            name: def.name.to_owned(),
            title: "",
            description: def.description.to_owned(),
            input_schema: (def.schema)(),
            hints: crate::surface::legacy_hints(def.name),
            call: if def.name == "open" { agent_open } else { agent_call },
        })
        .collect();
    tools.extend(EXTENSIONS.iter().flat_map(|extension| (extension.tools)()));
    tools
}

pub(crate) fn agent_call(session: &mut Session, tool: &str, mut args: Value) -> Result<ToolOutput, String> {
    if tool == "save" {
        args["author"] = Value::String(codemode::agent_name());
    }
    session.admit(tool, &mut args)?;
    ax::call(session.engine.as_mut(), &mut session.views, if tool == "search" { session.docs.get_or_init(codemode::docs) } else { &[] }, tool, args, session.syntax).map(output_of)
}

pub(crate) fn agent_open(session: &mut Session, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    let path = args["path"].as_str().map(PathBuf::from).map(|path| ax::design_file(&path).unwrap_or(path));
    if let Some(chosen) = &path {
        args["path"] = json!(chosen);
    }
    let syntax = session.syntax;
    session.open_claimed(path, || ax::open(args, syntax)).map(output_of)
}

pub(crate) fn agent_create(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    let chosen = args["path"].as_str().map(PathBuf::from);
    let access = session.entering(chosen.as_deref())?;
    access.level().require(Level::Project, "create").map_err(|failure| failure.to_string())?;
    let (engine, reply) = ax::create_project(args, session.syntax)?;
    let path = chosen.map(|path| ax::design_file(&path).unwrap_or(path));
    session.access = access;
    session.adopt(engine, path);
    Ok(output_of(reply))
}

fn output_of(reply: ax::Reply) -> ToolOutput {
    ToolOutput { text: reply.text, png_base64: reply.images.iter().map(|png| ax::base64(png)).collect() }
}

pub(crate) fn attached_note(tool: &str) -> &'static str {
    match tool {
        "render" => " Attached: in run mode saving an image waits for approval.",
        "save" => " Attached: in run mode saving the design waits for approval.",
        "edit" => " Attached: the user reviews each change or the whole run. File operations may require approval. Cancelling the call withdraws the proposal.",
        "execute" => " Attached: the user reviews each change or the whole run. In run mode file writes wait for approval. Preview writes nothing. After a change, a run cannot write files. Cancelling the call withdraws the proposal.",
        "plugin" => " Attached: the user reviews changes individually or by run. File operations may require approval. A Python plugin's own use of files, network and programs is not reviewed. Cancelling the call withdraws the proposal.",
        _ => "",
    }
}

impl mcp::Recover for Session {
    fn recover(&mut self) {
        self.engine = None;
        self.opened = None;
        self.claim = None;
        self.views = Views::default();
        self.plugins = Default::default();
        self.keys = kelvin_ax::do_keys::Keys::local();
        self.late_note = None;
    }

    fn begin_call(&mut self) -> Arc<Job> {
        self.run_job = Default::default();
        if let Some(engine) = &mut self.engine {
            engine.set_run_job(self.run_job.clone());
        }
        self.run_job.clone()
    }

    fn keeps_drafts(&self) -> bool {
        self.access.level() >= Level::Design
    }

    fn revision(&self) -> u64 {
        self.engine.as_ref().map_or(0, Engine::revision)
    }

    fn store_late_note(&mut self, note: String) {
        self.late_note = Some(note);
    }

    fn take_late_note(&mut self) -> Option<String> {
        self.late_note.take()
    }
}

fn announce(mut instructions: String, level: Level, source: &str, attached: bool) -> String {
    if source.is_empty() && !attached && !instructions.is_empty() {
        instructions.push_str(&format!("\nInitial level: {}.", level.name()));
    }
    if !source.is_empty() {
        let label = if attached { "requested ceiling" } else { "level" };
        let note = format!("{label}: {} ({source})", level.name());
        eprintln!("{note}");
        if !instructions.is_empty() {
            instructions.push('\n');
            instructions.push_str(&note);
        }
    }
    instructions
}

pub fn attach(port: Option<&str>, level: Option<Level>, source: &str) -> i32 {
    let port = match port.map(str::to_string).or_else(|| std::env::var("KELVIN_ATTACH_PORT").ok()) {
        None => DEFAULT_PORT,
        Some(word) => match word.parse::<u16>() {
            Ok(port @ 1..) => port,
            Ok(0) | Err(_) => {
                eprintln!("Invalid port {word:?}. Pass a port from 1 to 65535 or leave it out for {DEFAULT_PORT}.");
                return 2;
            }
        },
    };
    let stream = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(stream) => stream,
        Err(error) => {
            eprintln!("no Kelvin app accepts agents on port {port} ({error}); start kelvin-app with a project first");
            return 1;
        }
    };
    let name = std::env::var("KELVIN_AGENT_NAME").unwrap_or_else(|_| "Agent".to_string());
    let run = std::env::var("KELVIN_AGENT_RUN").ok();
    let token = match attach_token(port) {
        Ok(token) => token,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    let hello = json!({ "hello": name, "run": run, "token": token, "level": level.map(Level::name) });
    let mut remote = match Remote::join(stream, port, hello) {
        Ok(remote) => remote,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    remote.source = source.to_owned();
    let tools = attached_tools();
    let stdin = std::io::stdin();
    let instructions = if bare_instructions() { String::new() } else if legacy_surface() { codemode::INSTRUCTIONS.to_owned() } else { do_tool::instructions(true) };
    let instructions = announce(instructions, level.unwrap_or_default(), source, true);
    match mcp::serve(&mut remote, &tools, &instructions, BufReader::new(stdin), std::io::stdout().lock()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn bare_instructions() -> bool {
    std::env::var("KELVIN_MCP_INSTRUCTIONS").is_ok_and(|word| word == "none")
}

fn legacy_surface() -> bool {
    std::env::var("KELVIN_MCP_TOOLS").is_ok_and(|word| word == "legacy")
}

fn attached_tools() -> Vec<Tool<Remote>> {
    if legacy_surface() { attached_legacy_tools() } else { crate::surface::attached() }
}

fn attached_legacy_tools() -> Vec<Tool<Remote>> {
    agent_tools()
        .into_iter()
        .filter(|tool| tool.name != "open")
        .map(|tool| Tool { description: format!("{}{}", tool.description, attached_note(&tool.name)), name: tool.name, title: tool.title, input_schema: tool.input_schema, hints: tool.hints, call: forward })
        .collect()
}

fn attach_token(port: u16) -> Result<String, String> {
    if let Some(token) = std::env::var(TOKEN_VAR).ok().filter(|token| !token.is_empty()) {
        return Ok(token);
    }
    let Some(folder) = kelvin_engine::project::user_settings_dir() else {
        return Err(format!("the settings folder of the user is not known; set {TOKEN_VAR} to the token of the Kelvin app on port {port}"));
    };
    let file = token_file(&folder, port);
    std::fs::read_to_string(&file).map_err(|error| format!("cannot read the attach token of the Kelvin app on port {port}, {}: {error}; run kelvin-app and this command as the same user with the same KICAD_CONFIG_HOME, or set {TOKEN_VAR}", file.display()))
}

pub fn tools() -> Vec<Tool<Session>> {
    let no_args = || args::schema(&[]);
    let calls_schema = json!({
        "type": "object",
        "properties": {
            "calls": {
                "type": "array",
                "minItems": 1,
                "description": "The calls in order. Each call's args follow the schema of the tool of the same name.",
                "items": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "enum": COMMANDS.iter().map(|def| def.name).collect::<Vec<_>>() },
                        "args": { "type": "object" },
                    },
                    "required": ["command"],
                    "additionalProperties": false,
                },
            },
        },
        "required": ["calls"],
        "additionalProperties": false,
    });
    let tool = |name: &str, title: &'static str, description: &str, input_schema: Value, call| Tool {
        name: name.to_string(),
        title,
        description: description.to_string(),
        input_schema,
        hints: Hints::unspecified(),
        call,
    };
    let mut tools = vec![
        tool(
            "open",
            "Open",
            "Opens a KiCad project (.kicad_pro), schematic (.kicad_sch), or board (.kicad_pcb) and returns its summary. A project holds its schematic and its board. To abandon unsaved changes, pass discard: true.",
            json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": "The path of the .kicad_pro, .kicad_sch, or .kicad_pcb file." }, "discard": { "type": "boolean" } },
                "required": ["path"],
                "additionalProperties": false,
            }),
            |session, tool, args| crate::surface::guarded_open(session, tool, args, open),
        ),
        tool(
            "save",
            "Save",
            "Runs DRC and ERC against the saved files and writes nothing if the change adds an error, changes the design rules or moves a pad off its net. Otherwise writes each document that a change touched since the last save, as KiCad writes it, and returns the documents written. A schematic without a project file loses its bus aliases on the save, as in KiCad; `warnings` names them and the command that keeps them.",
            save_schema(),
            full_save,
        ),
        tool("undo", "Undo", "Undoes the last change and returns its revision and diff.", no_args(), undo),
        tool("redo", "Redo", "Redoes the last undone change and returns its revision and diff.", no_args(), redo),
        tool(
            "apply_batch",
            "Apply batch",
            "Runs commands as one change and one undo step, and returns the revision and the diff. If a call fails, nothing changes and the error names the call. The command names have a dot where the tool names have an underscore.",
            calls_schema.clone(),
            apply_batch,
        ),
        tool(
            "preview_batch",
            "Preview batch",
            "Returns the diff that apply_batch would return for the same calls, and changes nothing.",
            calls_schema,
            preview_batch,
        ),
    ];
    tools.push(tool("render", "Render", render::DESCRIPTION, render::schema(), render));
    tools.extend(EXTENSIONS.iter().flat_map(|extension| (extension.tools)()));
    tools.extend(QUERIES.iter().chain(VCS_QUERIES).map(|def| tool(&tool_name(def.name), def.title, def.description, args::schema(def.args), query)));
    tools.extend(VCS_COMMANDS.iter().map(|def| {
        let mut schema = args::schema(def.args);
        if REWRITES.contains(&def.name) {
            schema["properties"]["discard"] = json!({ "type": "boolean", "description": "Lose the unsaved changes of the open design." });
        }
        tool(&tool_name(def.name), def.title, def.description, schema, vcs_command)
    }));
    tools.extend(COMMANDS.iter().map(|def| tool(&tool_name(def.name), def.title, def.description, args::schema(def.args), command)));
    tools.extend(PROJECT_OPS.iter().map(|def| tool(&tool_name(def.name), def.title, def.description, args::schema(def.args), project)));
    tools.extend(ROUTE_STEPS.iter().map(|def| tool(&tool_name(def.name), def.title, def.description, args::schema(def.args), route_step)));
    tools
}

pub(crate) fn engine(session: &mut Session) -> Result<&mut Engine, String> {
    session.engine.as_mut().ok_or_else(|| "no project is open; call open first".to_string())
}

pub(crate) fn output<T: serde::Serialize>(value: T) -> Result<ToolOutput, String> {
    Ok(ToolOutput::json(serde_json::to_value(value).expect("engine results serialize")))
}

fn open(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    let path = args["path"].as_str().ok_or("argument `path`: expected a string")?;
    let access = session.entering(Some(Path::new(path)))?;
    let claim = claim::take(Path::new(path))?;
    let engine = Engine::open(Path::new(path)).map_err(|error| error.to_string())?;
    let summary = engine.query("summary", &json!({})).map_err(|error| error.to_string())?;
    session.access = access;
    session.adopt(engine, Some(PathBuf::from(path)));
    session.claim = Some(claim);
    output(summary)
}

fn render(session: &mut Session, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    session.admit("render", &mut args)?;
    render::render(engine(session)?, &args)
}

fn undo(session: &mut Session, _: &str, _: Value) -> Result<ToolOutput, String> {
    session.require(Level::Design, "undo")?;
    output(engine(session)?.undo().ok_or("there is nothing to undo")?)
}

fn redo(session: &mut Session, _: &str, _: Value) -> Result<ToolOutput, String> {
    session.require(Level::Design, "redo")?;
    output(engine(session)?.redo().ok_or("there is nothing to redo")?)
}

fn calls(args: Value) -> Result<Vec<Call>, String> {
    serde_json::from_value(args["calls"].clone()).map_err(|error| format!("argument `calls`: {error}"))
}

fn apply_batch(session: &mut Session, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    session.admit("edit", &mut args)?;
    let calls = calls(args)?;
    output(engine(session)?.apply_batch(&calls).map_err(|error| error.to_string())?)
}

fn preview_batch(session: &mut Session, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    args["preview"] = Value::Bool(true);
    session.admit("edit", &mut args)?;
    let calls = calls(args)?;
    output(json!({ "diff": engine(session)?.preview_batch(&calls).map_err(|error| error.to_string())? }))
}

fn query(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let def = QUERIES.iter().chain(VCS_QUERIES).find(|def| tool_name(def.name) == tool).expect("query tools come from QUERIES");
    agent_query(session, json!({ "name": def.name, "args": args }))
}

pub(crate) fn agent_query(session: &mut Session, args: Value) -> Result<ToolOutput, String> {
    let name = args["name"].as_str().ok_or("query: name is the name of a query")?.to_owned();
    if name == kelvin_ax::cli::bounded::NAME { return output(kelvin_ax::cli::bounded::run(session.engine.as_ref(), session.access.level(), &args)?); }
    let mut asked = json!({ "name": name, "args": if args["args"].is_null() { json!({}) } else { args["args"].clone() } });
    session.admit("query", &mut asked)?;
    let name = asked["name"].as_str().unwrap_or_default().to_owned();
    let args = asked["args"].take();
    output(engine(session)?.query(&name, &args).map_err(|error| error.to_string())?)
}

fn command(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let def = COMMANDS.iter().find(|def| tool_name(def.name) == tool).expect("command tools come from COMMANDS");
    let mut batch = json!({ "calls": [Call { command: def.name.to_string(), args }] });
    session.admit("edit", &mut batch)?;
    let calls = calls(batch)?;
    output(engine(session)?.apply_batch(&calls).map_err(|error| error.error.to_string())?)
}

fn vcs_command(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let def = VCS_COMMANDS.iter().find(|def| tool_name(def.name) == tool).expect("Git command tools come from VCS_COMMANDS");
    agent_vcs(session, json!({ "name": def.name, "args": args }))
}

pub(crate) fn agent_vcs(session: &mut Session, args: Value) -> Result<ToolOutput, String> {
    let name = args["name"].as_str().ok_or("vcs: name is the name of a Git command")?.to_owned();
    let def = find_vcs_command(&name).ok_or_else(|| format!("no Git command has this name: {name}"))?;
    let mut vargs = if args["args"].is_null() { json!({}) } else { args["args"].clone() };
    session.access.operation(def.name, &vargs).map_err(|failure| failure.to_string())?;
    let rewrites = REWRITES.contains(&def.name);
    let discard = rewrites && vargs.as_object_mut().and_then(|given| given.remove("discard")) == Some(Value::Bool(true));
    if rewrites && !discard && session.has_unsaved() {
        return Err(format!("{} rewrites the files and the open design has unsaved changes. Save them first, or pass discard: true to lose them", def.name));
    }
    let mut reply = run_vcs_command(session.engine.as_ref(), def.name, &vargs).map_err(|error| {
        let reason = error.to_string();
        if def.name == "vcs.commit" && reason.contains("Nothing to commit") {
            format!("{reason} Pass paths with the repository-relative files to stage. Without paths, vcs.commit commits only the index. Review vcs.status first.")
        } else if matches!(def.name, "vcs.commit" | "vcs.amend") && reason.contains("author signature") {
            format!("{reason}. Pass author_name and author_email. Check vcs.status for files already staged.")
        } else {
            reason
        }
    })?;
    let rewritten = reply.get("success").is_none_or(|success| success == true) || session.engine.as_ref().is_some_and(|engine| !engine.disk_changes().is_empty());
    if rewrites && rewritten {
        session.reload()?;
        reply["reloaded"] = json!(true);
    }
    output(reply)
}

pub(crate) fn agent_project(session: &mut Session, args: Value) -> Result<ToolOutput, String> {
    let name = args["name"].as_str().ok_or("project: name is the name of a project operation")?.to_owned();
    let def = find_project_op(&name).ok_or_else(|| format!("no project operation has this name: {name}"))?;
    let vargs = if args["args"].is_null() { json!({}) } else { args["args"].clone() };
    let folder = session.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
    let needs = kelvin_ax::access::project_needs(def.name, &vargs, &folder);
    session.access.level().require(needs, def.name).map_err(|failure| failure.to_string())?;
    let rereads = crate::surface::guard_reread(session, def.name, &vargs)?;
    let mut reply = project_op(def.name, &vargs).map_err(|error| error.to_string())?;
    if rereads && session.opened.is_some() {
        session.reload()?;
        if let Some(fields) = reply.as_object_mut() {
            fields.insert("reloaded".to_owned(), json!(true));
        }
    }
    output(reply)
}

fn project(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let def = PROJECT_OPS.iter().find(|def| tool_name(def.name) == tool).expect("project tools come from PROJECT_OPS");
    agent_project(session, json!({ "name": def.name, "args": args }))
}

fn route_step(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let def = ROUTE_STEPS.iter().find(|def| tool_name(def.name) == tool).expect("route step tools come from ROUTE_STEPS");
    session.require(Level::Design, def.name)?;
    output(engine(session)?.route_step(def.name, &args).map_err(|error| error.to_string())?)
}

#[cfg(test)]
mod tests {
    use kelvin_ax::access::Level;
    use serde_json::{Value, json};

    #[test]
    fn the_agent_tool_list_is_ten_tools_within_6000_bytes() {
        let tools = super::agent_tools();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, ["summary", "check", "render", "edit", "search", "open", "save", "undo", "execute", "plugin"]);
        let listed: Vec<Value> = tools.iter().map(crate::mcp::list_entry).collect();
        let bytes = serde_json::to_vec(&json!({ "tools": listed })).unwrap().len();
        assert!(bytes <= 6_000, "tools/list is {bytes} B");
        let instructions = kelvin_ax::codemode::INSTRUCTIONS.len();
        assert!(bytes + instructions <= 6_900, "tools/list {bytes} B + instructions {instructions} B");
    }

    #[test]
    fn an_attached_session_says_per_tool_what_waits_for_the_user() {
        let tools = super::attached_legacy_tools();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, ["summary", "check", "render", "edit", "search", "save", "undo", "execute", "plugin"]);
        let noted: Vec<&str> = tools.iter().filter(|tool| tool.description.contains(" Attached: ")).map(|tool| tool.name.as_str()).collect();
        assert_eq!(noted, ["render", "edit", "save", "execute", "plugin"]);
        let said = |name: &str| tools.iter().find(|tool| tool.name == name).unwrap().description.clone();
        assert!(said("render").contains("in run mode saving an image waits for approval"));
        assert!(said("save").contains("in run mode saving the design waits for approval"));
        assert!(said("edit").contains("reviews each change or the whole run"));
        assert!(said("execute").contains("In run mode file writes wait for approval. Preview writes nothing."));
        assert!(said("plugin").contains("A Python plugin's own use of files, network and programs is not reviewed."));
        let listed: Vec<Value> = tools.iter().map(crate::mcp::list_entry).collect();
        let bytes = serde_json::to_vec(&json!({ "tools": listed })).unwrap().len();
        assert!(bytes <= 6_500, "attached tools/list is {bytes} B");
    }

    #[test]
    fn the_next_call_reconnects_after_an_app_restart() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::{Shutdown, TcpListener, TcpStream};
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (seen_send, seen) = std::sync::mpsc::channel::<String>();
        let current: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let held = current.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let Ok(mut connection) = connection else { continue };
                *held.lock().unwrap() = connection.try_clone().ok();
                let mut reader = BufReader::new(connection.try_clone().unwrap());
                let mut hello = String::new();
                if reader.read_line(&mut hello).is_err() {
                    continue;
                }
                let _ = seen_send.send(format!("hello:{hello}"));
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let _ = seen_send.send(format!("call:{line}"));
                            if writeln!(connection, "{}", json!({ "ok": { "text": "fine", "png_base64": [] } })).is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        });
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let hello = json!({ "hello": "Probe", "token": "t", "level": "read" });
        let mut remote = super::Remote::join(stream, port, hello).unwrap();
        assert_eq!(super::forward(&mut remote, "summary", json!({})).unwrap().text, "fine");
        current.lock().unwrap().as_ref().unwrap().shutdown(Shutdown::Both).unwrap();
        assert_eq!(super::forward(&mut remote, "summary", json!({})).unwrap().text, "fine", "the call after the restart did not reconnect");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut hellos = 0;
        let mut calls = 0;
        while Instant::now() < deadline && (hellos < 2 || calls < 2) {
            match seen.recv_timeout(Duration::from_millis(200)) {
                Ok(line) if line.starts_with("hello:") => {
                    assert!(line.contains(r#""level":"read""#), "a reconnect must keep the session's level: {line}");
                    hellos += 1;
                }
                Ok(line) if line.starts_with("call:") => calls += 1,
                Ok(_) => {}
                Err(_) => {}
            }
        }
        assert_eq!((hellos, calls), (2, 2), "the restarted app did not see the hello and the resent call");
    }

    #[test]
    fn the_full_surface_open_forgets_what_the_session_held_of_the_last_design() {
        let dir = crate::replay::scratch("cli-open");
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))").unwrap();
        let mut session = super::Session::new(None);
        session.opened = Some(dir.join("earlier.kicad_pcb"));
        let open = super::tools().into_iter().find(|tool| tool.name == "open").unwrap();
        (open.call)(&mut session, "open", json!({ "path": board })).unwrap();
        assert_eq!(session.opened, Some(board));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_history_restore_in_a_full_tools_session_is_not_undone_by_the_next_save() {
        let dir = crate::replay::scratch("cli-restore");
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))").unwrap();
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        let mut session = super::Session::new(None);
        let tools = super::tools();
        let mut call = |name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("no tool {name}")).call)(&mut session, name, args).map(|out| out.text);
        let title = |title: &str| json!({ "title": title });
        call("open", json!({ "path": dir.join("t.kicad_pro") })).unwrap();
        call("board_set_page_settings", title("kept")).unwrap();
        call("save", json!({})).unwrap();
        let snapshot: Value = serde_json::from_str(&call("vcs_history_snapshot", title("kept")).unwrap()).unwrap();
        call("board_set_page_settings", title("dropped")).unwrap();
        call("save", json!({})).unwrap();
        call("board_set_page_settings", title("unsaved")).unwrap();
        let restore = json!({ "hash": snapshot["head"] });
        let refused = call("vcs_history_restore", restore.clone()).unwrap_err();
        assert!(refused.contains("unsaved changes") && refused.contains("discard: true"), "{refused}");
        let restored = call("vcs_history_restore", json!({ "hash": snapshot["head"], "discard": true })).unwrap();
        assert!(restored.contains("reloaded"), "{restored}");
        call("board_set_page_settings", json!({ "comment1": "after the restore" })).unwrap();
        call("save", json!({})).expect("the next save is not refused");
        let text = std::fs::read_to_string(&board).unwrap();
        assert!(text.contains("(title \"kept\")") && !text.contains("dropped") && text.contains("after the restore"), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_project_given_on_the_command_line_counts_as_open() {
        let dir = crate::replay::scratch("cli-given");
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))").unwrap();
        let engine = super::Engine::open(&board).unwrap();
        let mut session = super::Session::for_project(Some(engine), Some(&dir.to_string_lossy()));
        let change = crate::surface::tools().into_iter().find(|tool| tool.name == "do").unwrap();
        (change.call)(&mut session, "do", json!({ "plan": [{ "command": "board.set_page_settings", "args": { "title": "unsaved" } }], "verify": "none" })).unwrap();
        let again = (change.call)(&mut session, "do", json!({ "path": board, "code": "return 1;" }));
        assert!(again.is_ok(), "{:?}", again.err());
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn do_returns_to_a_named_checkpoint_and_undo_all_to_the_start_of_the_session() {
        let dir = crate::replay::scratch("cli-runs");
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))").unwrap();
        let mut session = super::Session::new(Some(super::Engine::open(&board).unwrap()));
        let change = crate::surface::tools().into_iter().find(|tool| tool.name == "do").unwrap();
        let mut run = |mut args: Value| {
            args["verify"] = json!("none");
            (change.call)(&mut session, "do", args).unwrap_or_else(|error| panic!("{error}"));
            session.engine.as_ref().unwrap().design().render(kelvin_engine::core::DocId::Board)
        };
        let titled = |title: &str| json!([{ "command": "board.set_page_settings", "args": { "title": title } }]);
        let start = run(json!({ "code": "return 1;" }));
        let one = run(json!({ "plan": titled("one") }));
        run(json!({ "checkpoint": "named", "plan": titled("two") }));
        run(json!({ "plan": titled("three") }));
        assert_eq!(run(json!({ "undo": "to:named" })), one);
        assert_ne!(run(json!({ "plan": titled("four") })), one);
        assert_eq!(run(json!({ "undo": "all" })), start);
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn board_in(dir: &std::path::Path) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))").unwrap();
        board
    }

    fn at_level(level: Level, board: &std::path::Path) -> super::Session {
        let mut session = super::Session::new(Some(super::Engine::open(board).unwrap()));
        session.access = super::Access::new(level).entering(board).unwrap();
        session.opened = Some(board.to_path_buf());
        session
    }

    fn surface(session: &mut super::Session, name: &str, args: Value) -> Result<String, String> {
        let tool = crate::surface::tools().into_iter().find(|tool| tool.name == name).unwrap();
        (tool.call)(session, name, args).map(|out| out.text)
    }

    #[test]
    fn a_read_session_changes_nothing_by_any_tool() {
        let dir = crate::replay::scratch("cli-read");
        let board = board_in(&dir);
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        let mut session = at_level(Level::Read, &board);
        let title = |title: &str| json!([{ "command": "board.set_page_settings", "args": { "title": title } }]);
        let unsaved = [super::Call { command: "board.set_page_settings".to_owned(), args: json!({ "title": "typed by a person" }) }];
        session.engine.as_mut().unwrap().apply_batch(&unsaved).unwrap();
        let (revision, bytes) = (session.engine.as_ref().unwrap().revision(), std::fs::read(&board).unwrap());
        for args in [
            json!({ "code": "kelvin.apply('board.set_page_settings', {title: 'agent'}); return 1;" }),
            json!({ "plan": title("agent") }),
            json!({ "save": true, "verify": "none" }),
            json!({ "undo": "undo" }),
            json!({ "plugin": { "action": "scaffold", "id": "mine" } }),
        ] {
            let said = surface(&mut session, "do", args.clone()).map_or_else(|error| error, |text| text);
            assert!(said.contains("needs level"), "{args} was not refused for its level: {said}");
        }
        let said = surface(&mut session, "open", json!({ "path": board, "discard": true })).map_or_else(|error| error, |text| text);
        assert_eq!(std::fs::read(&board).unwrap(), bytes, "{said}");
        assert!(!dir.join(".kelvin").exists());
        let mut kept = at_level(Level::Read, &board);
        kept.engine.as_mut().unwrap().apply_batch(&unsaved).unwrap();
        for tool in ["save", "undo"] {
            let refused = super::agent_call(&mut kept, tool, json!({})).map(|out| out.text).unwrap_err();
            assert!(refused.contains("needs level design"), "{tool}: {refused}");
        }
        assert_eq!((kept.engine.as_ref().unwrap().revision(), std::fs::read(&board).unwrap()), (revision, bytes));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_session_below_all_opens_nothing_outside_its_project() {
        let dir = crate::replay::scratch("cli-root");
        let (inside, outside) = (board_in(&dir.join("project")), board_in(&dir.join("elsewhere")));
        let mut session = at_level(Level::Project, &inside);
        for (tool, args) in [("do", json!({ "path": outside, "code": "return 1;" })), ("open", json!({ "path": outside })), ("do", json!({ "path": dir.join("new/n.kicad_pro"), "create": true }))] {
            let refused = surface(&mut session, tool, args).unwrap_err();
            assert!(refused.contains("needs level all"), "{tool}: {refused}");
        }
        assert!(!dir.join("new").exists());
        let mut free = at_level(Level::All, &inside);
        surface(&mut free, "do", json!({ "path": outside, "code": "return 1;" })).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_agent_cannot_write_the_pin_folder_and_a_running_session_keeps_its_level() {
        let dir = crate::replay::scratch("cli-pin");
        let board = board_in(&dir);
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        let mut session = at_level(Level::Project, &board);
        let export = json!({ "calls": [{ "command": "board.export_table_csv", "args": { "path": ".kelvin/agent-level" } }] });
        let refused = super::agent_call(&mut session, "edit", export).map(|out| out.text).unwrap_err();
        assert!(refused.contains(".kelvin"), "{refused}");
        std::fs::create_dir_all(dir.join(".kelvin")).unwrap();
        std::fs::write(dir.join(".kelvin/agent-level"), "read\n").unwrap();
        surface(&mut session, "do", json!({ "plan": [{ "command": "board.set_page_settings", "args": { "title": "still allowed" } }], "verify": "none" })).unwrap();
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn do_create_refuses_to_overwrite_an_existing_project() {
        let dir = crate::replay::scratch("cli-create");
        let project = dir.join("sensor-node.kicad_pro");
        let plain = crate::surface::tools().into_iter().find(|tool| tool.name == "do").unwrap();
        let mut first = super::Session::new(None);
        let digest = (plain.call)(&mut first, "do", json!({ "path": dir.join("plain.kicad_pro"), "create": true })).unwrap();
        assert!(digest.text.contains("created[3]") && dir.join("plain.kicad_sch").is_file(), "create with no code returns the digest: {}", digest.text);
        let mut session = super::Session::new(None);
        let change = crate::surface::tools().into_iter().find(|tool| tool.name == "do").unwrap();
        let made = (change.call)(&mut session, "do", json!({ "path": project, "create": true, "code": "return kelvin.find({kind: 'part'}).length" })).unwrap();
        assert!(made.text.contains("created[3]") && made.text.contains("sensor-node.kicad_sch"), "{}", made.text);
        assert!(dir.join("sensor-node.kicad_sch").is_file() && dir.join("sensor-node.kicad_pcb").is_file(), "the three project files are made");
        let refused = match (change.call)(&mut session, "do", json!({ "path": project, "create": true, "code": "return 1;" })) {
            Ok(made) => panic!("second create succeeded: {}", made.text),
            Err(error) => error,
        };
        assert!(refused.contains("already exists") && refused.contains("sensor-node.kicad_pro") && refused.contains("open it without create"), "{refused}");
        drop(first);
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_extensionless_project_keeps_the_same_draft_and_never_shadows_a_directory() {
        let dir = crate::replay::scratch("cli-stem");
        let stem = dir.join("meter");
        let path = stem.with_extension("kicad_pro");
        let mut session = super::Session::new(None);
        surface(&mut session, "do", json!({"path":path,"create":true})).unwrap();
        drop(session);
        let mut session = super::Session::new(None);
        surface(&mut session, "do", json!({"path":stem,"code":"return kelvin.setup({title_block:{title:'Source'}})"})).unwrap();
        let read = surface(&mut session, "do", json!({"path":path,"code":"return kelvin.setup().title_block.title"})).unwrap();
        assert!(read.contains("Source"), "{read}");
        let unrelated = stem.with_extension("txt");
        std::fs::write(&unrelated, "another file").unwrap();
        assert!(surface(&mut session, "do", json!({"path":unrelated,"code":"return 1"})).unwrap_err().contains("unsaved"));
        std::fs::create_dir(&stem).unwrap();
        assert!(surface(&mut session, "open", json!({"path":stem})).unwrap_err().contains("unsaved"));
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn open_of_a_missing_path_says_create_true_makes_it() {
        let dir = crate::replay::scratch("cli-missing");
        let missing = dir.join("nope.kicad_pro");
        let mut session = super::Session::new(None);
        let open = crate::surface::tools().into_iter().find(|tool| tool.name == "open").unwrap();
        let refused = match (open.call)(&mut session, "open", json!({ "path": missing })) {
            Ok(opened) => panic!("missing path opened: {}", opened.text),
            Err(error) => error,
        };
        assert!(refused.contains("does not exist") && refused.contains("create: true"), "{refused}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_attached_server_does_not_tell_the_agent_to_pass_path() {
        let description = crate::surface::attached().into_iter().find(|tool| tool.name == "do").unwrap().description;
        for said in [description, kelvin_ax::do_tool::instructions(true)] {
            assert!(!said.contains("path"), "{said}");
        }
        let refused = kelvin_ax::do_tool::run(&mut (), &mut kelvin_ax::do_keys::Keys::default(), |(), _, _| unreachable!("a refused call reaches no tool"), json!({ "path": "board", "code": "return 1;" })).unwrap_err();
        assert!(refused.contains("attached"), "{refused}");
    }

    #[test]
    fn a_cancel_reaches_a_design_that_the_same_call_opened() {
        let path = std::path::PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer/pic_programmer.kicad_pro");
        let mut session = super::Session::new(None);
        let job = crate::mcp::Recover::begin_call(&mut session);
        session.adopt(kelvin_engine::core::Engine::open(&path).unwrap(), Some(path));
        job.discard();
        assert!(session.engine.as_ref().is_some_and(|engine| engine.run_job().discarded()));
    }

    #[test]
    fn the_default_surface_keeps_four_tools_within_the_startup_budget() {
        let local = crate::surface::tools();
        let attached = crate::surface::attached();
        let local: Vec<(&str, Value)> = local.iter().map(|tool| (tool.name.as_str(), crate::mcp::list_entry(tool))).collect();
        let attached: Vec<(&str, Value)> = attached.iter().map(|tool| (tool.name.as_str(), crate::mcp::list_entry(tool))).collect();
        for (tools, is_attached) in [(local, false), (attached, true)] {
            assert_eq!(tools.iter().map(|tool| tool.0).collect::<Vec<_>>(), ["open", "do", "render", "search"]);
            let bytes = serde_json::to_vec(&json!({ "tools": tools.iter().map(|tool| &tool.1).collect::<Vec<_>>() })).unwrap().len();
            assert!(bytes <= 3_450, "tools/list is {bytes} B");
            let instructions = kelvin_ax::do_tool::instructions(is_attached).len();
            assert!(bytes + instructions <= 4_700, "surface tools/list {bytes} B + instructions {instructions} B");
        }
    }
}
