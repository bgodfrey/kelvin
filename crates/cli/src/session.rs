use std::io::BufReader;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_ax::access::{Access, Level};
use kelvin_ax::attach::{DEFAULT_PORT, TOKEN_VAR, token_file, tool_name};
use kelvin_ax::ax::{self, Reply, SCRIPTED, Syntax, TOOLS, Views};
use kelvin_ax::claim::{self, Claim};
use kelvin_ax::codemode;
use kelvin_ax::crew::{self, Caller, Journal};
use kelvin_ax::do_tool;
use kelvin_engine::ax::Doc;
use kelvin_engine::core::project::find_project_op;
use kelvin_engine::core::{COMMANDS, Call, Engine, PROJECT_OPS, QUERIES, REWRITES, ROUTE_STEPS, VCS_COMMANDS, VCS_QUERIES, args, find_vcs_command, project_op, vcs_command as run_vcs_command};
use kelvin_engine::core::job::Job;
use serde::Deserialize;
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
    pub(crate) crew: Option<InCrew>,
}

pub(crate) struct InCrew {
    journal: Journal,
    caller: Caller,
    dir: PathBuf,
    told: Option<Instant>,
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
        Session { engine, views: Views::default(), docs: Default::default(), local_tools: Default::default(), plugins: Default::default(), keys: kelvin_ax::do_keys::Keys::local(), access: Default::default(), opened: None, claim: None, syntax: Syntax::Mcp, late_note: None, run_job: Default::default(), recovery: Default::default(), checked: None, crew: None }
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
        self.plugins.reset_project();
        self.keys.leave_project();
    }

    pub(crate) fn open_claimed(&mut self, path: Option<PathBuf>, open: impl FnOnce() -> Result<(Engine, ax::Reply), String>) -> Result<ax::Reply, String> {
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
            drop(self.hold_crew()?);
            self.recovery.before_write()?;
        }
        if tool == "save" {
            if let (Some(job), Some(engine)) = (self.plugins.job, self.engine.as_ref()) {
                if !job.sets_project() && engine.settings_modified() || engine.modified().iter().any(|doc| !job.allows_document(*doc)) {
                    return Err(format!("{} job cannot save these changes", job.name()));
                }
                check_task_documents(engine)?;
            }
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

    pub(crate) fn hold_crew(&mut self) -> Result<Option<crew::Guard>, String> {
        self.crew.as_mut().map(|member| crew::hold(&mut member.journal, &member.caller)).transpose()
    }

    pub(crate) fn chat(&self) -> Option<String> {
        let InCrew { journal, caller, dir, .. } = self.crew.as_ref()?;
        let leads = caller.attempt.is_some() && journal.crew().member(&caller.name)?.parent.is_none();
        leads.then(|| Some(dir.file_name()?.to_string_lossy().into_owned()))?
    }

    pub(crate) fn has_unsaved(&self) -> bool {
        self.engine.as_ref().is_some_and(|engine| !engine.modified().is_empty() || engine.project_modified() || engine.drc_rules_modified())
    }

    pub(crate) fn reload(&mut self) -> Result<(), String> {
        let Some(path) = self.opened.clone() else { return Ok(()) };
        let engine = kelvin_ax::assembly::session(&path).map_err(|error| {
            self.engine = None;
            format!("the files were rewritten and cannot be read again: {error}")
        })?;
        if self.plugins.job.is_some() {
            check_task_documents(&engine)?;
        }
        self.adopt(engine, Some(path));
        Ok(())
    }
}

fn check_task_documents(engine: &Engine) -> Result<(), String> {
    use kelvin_engine::core::DocId;
    let design = engine.design();
    let root = std::env::current_dir().and_then(std::fs::canonicalize).map_err(|error| error.to_string())?;
    for doc in design.documents() {
        if matches!(doc, DocId::Board | DocId::Screen(_)) {
            let file = design.file(doc);
            if !file.canonicalize().is_ok_and(|path| path.starts_with(&root)) {
                return Err(format!("{} is not a file in the task copy", file.display()));
            }
        }
    }
    Ok(())
}

pub fn serve(project: Option<&str>, full_tools: bool, level: Level, source: &str, task: Option<kelvin_ax::access::Job>, member: Option<(PathBuf, Caller)>) -> i32 {
    exit_code(serve_project(project, full_tools, level, source, task, member))
}

fn serve_project(project: Option<&str>, full_tools: bool, level: Level, source: &str, task: Option<kelvin_ax::access::Job>, member: Option<(PathBuf, Caller)>) -> Result<(), String> {
    let member = member.map(|(dir, caller)| Journal::open(&dir).map(|journal| InCrew { journal, caller, dir, told: None }).map_err(|error| error.to_string())).transpose()?;
    let _runner = member.as_ref().filter(|member| member.caller.attempt.is_none()).and_then(external_runner);
    let level = if let Some(job) = task {
        let file = Path::new(project.unwrap_or_default());
        let root = std::env::current_dir().and_then(std::fs::canonicalize).map_err(|error| error.to_string())?;
        if !file.is_absolute() || !file.is_file() || file.is_symlink() || file.canonicalize().ok().as_deref().and_then(Path::parent) != Some(root.as_path())
            || !matches!(file.extension().and_then(|ext| ext.to_str()), Some("kicad_pro" | "kicad_sch" | "kicad_pcb" | "kelvin-assembly"))
        {
            return Err("a job needs an absolute KiCad project or design file in the task working directory".to_owned());
        }
        level.min(job.ceiling())
    } else {
        level
    };
    let path = project.map(|project| ax::design_file(Path::new(project)).unwrap_or_else(|| project.into()));
    let access = Session { access: Access::new(level).for_job(task), ..Session::new(None) }.entering(path.as_deref())?;
    let claim = path.as_deref().map(claim::take).transpose()?;
    let engine = path.as_deref().map(kelvin_ax::assembly::session).transpose().map_err(|error| error.to_string())?;
    if task.is_some() && let Some(engine) = &engine {
        check_task_documents(engine)?;
    }
    if !full_tools && let Some(engine) = &engine {
        engine.ax().prepare_check();
    }
    let recovery = engine.as_ref().map(Recovery::of).unwrap_or_default();
    let mut session = Session::for_project(engine, project);
    session.recovery = recovery;
    session.claim = claim;
    session.access = access;
    session.plugins.job = task;
    let mut tools = if task.is_some() { crate::surface::tools() } else if full_tools { tools() } else if legacy_surface() { legacy_tools() } else { crate::surface::tools() };
    if member.is_some() {
        tools.push(crew_tool());
        session.crew = member;
        if session.chat().is_some() {
            tools.push(crate::window::tool());
        }
    }
    let stdin = std::io::stdin();
    let instructions = if bare_instructions() { String::new() } else if full_tools || legacy_surface() { codemode::INSTRUCTIONS.to_owned() } else { do_tool::instructions(false) + &start_folder(session.engine.as_ref().map_or(Path::new("."), |engine| &engine.design().dir)) };
    let source = if level != session.access.level() { "project restriction" } else { source };
    let mut instructions = announce(instructions, session.access.level(), source, false);
    if let Some(job) = task {
        instructions.push_str(&format!("\nJob {}. The task project is already open. Use do with code.", job.name()));
        if let Some(folder) = job.folder() {
            instructions.push_str(&format!(" Write text with kelvin.write under {folder}/ only."));
        }
    }
    recovery::converse(&mut session, &tools, &instructions, BufReader::new(stdin), std::io::stdout().lock()).map_err(|error| error.to_string())
}

fn external_runner(member: &InCrew) -> Option<crew::Runner> {
    let work = member.dir.parent()?.parent()?.to_path_buf();
    let kelvin = std::env::current_exe().ok()?;
    let setup = crew::Setup::of_this_computer(&work.with_file_name("agents.json"), kelvin, Arc::new(|| {})).ok()?;
    crew::Runner::start(work, setup).ok()
}

const TOLD_EVERY: Duration = Duration::from_secs(1);

fn deed(tool: &str, args: &Value) -> String {
    if let Some(why) = args["why"].as_str().filter(|why| !why.trim().is_empty()) {
        return why.trim().chars().take(kelvin_ax::do_tool::WHY_MAX).collect();
    }
    match tool {
        "do" if args["save"] == true => "Saved the design",
        "do" => "Worked on the design",
        "render" => "Looked at the design",
        "search" => "Looked something up",
        "app" => "Used your Kelvin window",
        "open" => "Opened the design",
        _ => "Used Kelvin",
    }
    .to_owned()
}

impl InCrew {
    fn report(&mut self, words: String) {
        if self.told.is_some_and(|told| told.elapsed() < TOLD_EVERY) {
            return;
        }
        let (name, attempt) = (self.caller.name.clone(), self.caller.attempt);
        let written = self.journal.write(|crew| {
            let working = crew.member(&name).is_some_and(|member| member.phase == crew::Phase::Working && member.on.is_empty() && member.launch.as_ref().map(|launch| launch.attempt) == attempt);
            Ok(if working { vec![crew::Event::Doing { name: name.clone(), words }] } else { Vec::new() })
        });
        if written.is_ok() {
            self.told = Some(Instant::now());
        }
    }
}

fn crew_tool() -> Tool<Session> {
    Tool { name: "crew".to_owned(), title: "Crew", description: crew::DESCRIPTION.to_owned(), input_schema: crew::schema(), hints: Hints { read_only: false, destructive: false, idempotent: false, open_world: false }, call: call_crew }
}

fn call_crew(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    let job = session.run_job.clone();
    if !args["take"].is_null() || !args["product"].is_null() {
        session.require(Level::Design, "take")?;
        if session.has_unsaved() {
            return Err("crew: take merges into the saved files, and this design has unsaved changes. Save or undo them first.".to_owned());
        }
    }
    let member = session.crew.as_mut().ok_or("crew: this session is in no crew")?;
    let here = crew::Here { engine: session.engine.as_ref(), project: session.opened.as_deref() };
    let reply = crew::call(&mut member.journal, &member.caller, args, &here, &|| job.cancelled())?;
    if reply["reloaded"] == true {
        if let Some(file) = reply["assembly"].as_str() { session.opened = Some(file.into()); }
        session.reload()?;
    }
    Ok(ToolOutput::json(reply))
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
    let _held = if tool == "save" { session.hold_crew()? } else { None };
    ax::call(session.engine.as_mut(), &mut session.views, if tool == "search" { session.docs.get_or_init(codemode::docs) } else { &[] }, tool, args, session.syntax).map(output_of)
}

pub(crate) fn agent_open(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    opened_by(session, args, ax::open)
}

pub(crate) fn opened_by(session: &mut Session, mut args: Value, open: fn(Value, Syntax) -> Result<(Engine, Reply), String>) -> Result<ToolOutput, String> {
    let path = args["path"].as_str().map(PathBuf::from).map(|path| ax::design_file(&path).unwrap_or(path));
    if let Some(chosen) = &path {
        args["path"] = json!(chosen);
    }
    let syntax = session.syntax;
    session.open_claimed(path, || open(args, syntax)).map(output_of)
}

pub(crate) fn agent_create(session: &mut Session, args: Value) -> Result<(ToolOutput, Vec<String>), String> {
    let chosen = args["path"].as_str().map(PathBuf::from);
    let access = session.entering(chosen.as_deref())?;
    access.level().require(Level::Project, "create").map_err(|failure| failure.to_string())?;
    let (engine, reply, files) = ax::create_project_with_files(args, session.syntax)?;
    let path = chosen.map(|path| ax::design_file(&path).unwrap_or(path));
    session.access = access;
    session.adopt(engine, path);
    Ok((output_of(reply), files))
}

fn output_of(reply: ax::Reply) -> ToolOutput {
    ToolOutput { text: reply.text, png_base64: reply.images.iter().map(|png| ax::base64(png)).collect() }
}

fn attached_note(tool: &str) -> &'static str {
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
        self.plugins.reset_project();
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

    fn entered(&mut self, tool: &str, args: &Value) -> Option<mcp::Inside> {
        let member = self.crew.as_ref()?;
        let alive = crew::Alive::during_a_call(member.dir.join("calls").join(&member.caller.name));
        Some(mcp::Inside { _alive: alive, words: (tool != "crew").then(|| deed(tool, args)) })
    }

    fn left(&mut self, inside: mcp::Inside, ok: bool) {
        if let (Some(member), Some(words), true) = (self.crew.as_mut(), inside.words, ok) {
            member.report(words);
        }
    }

    fn news(&mut self) -> Option<String> {
        self.crew.as_mut().and_then(|member| crew::news(&mut member.journal, &member.caller))
    }
}

const START_FILES: usize = 24;

fn start_folder(folder: &Path) -> String {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.metadata() else { continue };
        names.push(if kind.is_dir() { format!("{name}/") } else { format!("{name} {}K", kind.len().div_ceil(1024)) });
        if names.len() > START_FILES {
            return String::new();
        }
    }
    names.sort_unstable();
    let listed = names.join(", ");
    if listed.is_empty() || listed.len() > 700 {
        return String::new();
    }
    let opens = ax::design_file(folder).map(|file| format!(" A do call without path opens {}.", file.file_name().unwrap_or_default().to_string_lossy())).unwrap_or_default();
    format!("\nThe folder at the start, no need to list it: {listed}.{opens} kelvin.read(\"notes.txt\") in a script gives a text file.")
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
    let port = match port.map(str::to_owned).or_else(|| std::env::var("KELVIN_ATTACH_PORT").ok()) {
        None => DEFAULT_PORT,
        Some(word) => match word.parse::<u16>() {
            Ok(port @ 1..) => port,
            Ok(0) | Err(_) => {
                eprintln!("Invalid port {word:?}. Pass a port from 1 to 65535 or leave it out for {DEFAULT_PORT}.");
                return 2;
            }
        },
    };
    exit_code(attach_at(port, level, source))
}

fn attach_at(port: u16, level: Option<Level>, source: &str) -> Result<(), String> {
    let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|error| format!("no Kelvin app accepts agents on port {port} ({error}); start kelvin-app with a project first"))?;
    let name = std::env::var("KELVIN_AGENT_NAME").unwrap_or_else(|_| "Agent".to_owned());
    let run = std::env::var("KELVIN_AGENT_RUN").ok();
    let hello = json!({ "hello": name, "run": run, "token": attach_token(port)?, "level": level.map(Level::name) });
    let mut remote = Remote::join(stream, port, hello).map_err(|error| error.to_string())?;
    remote.source = source.to_owned();
    let tools = attached_tools();
    let stdin = std::io::stdin();
    let instructions = if bare_instructions() { String::new() } else if legacy_surface() { codemode::INSTRUCTIONS.to_owned() } else { do_tool::instructions(true) };
    let instructions = announce(instructions, level.unwrap_or_default(), source, true);
    mcp::serve_until_a_side_closes(&mut remote, &tools, &instructions, BufReader::new(stdin), std::io::stdout().lock()).map_err(|error| error.to_string())
}

fn exit_code(served: Result<(), String>) -> i32 {
    served.map_or_else(|error| { eprintln!("{error}"); 1 }, |()| 0)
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
    agent_tools().into_iter().filter(|tool| tool.name != "open").map(|tool| for_attached(tool, forward)).collect()
}

pub(crate) fn for_attached(tool: Tool<Session>, call: fn(&mut Remote, &str, Value) -> Result<ToolOutput, String>) -> Tool<Remote> {
    Tool { description: format!("{}{}", tool.description, attached_note(&tool.name)), name: tool.name, title: tool.title, input_schema: tool.input_schema, hints: tool.hints, call }
}

pub(crate) fn attach_token(port: u16) -> Result<String, String> {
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
        name: name.to_owned(),
        title,
        description: description.to_owned(),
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
    session.engine.as_mut().ok_or_else(|| "no project is open; call open first".to_owned())
}

pub(crate) fn output<T: serde::Serialize>(value: T) -> Result<ToolOutput, String> {
    Ok(ToolOutput::json(serde_json::to_value(value).expect("engine results serialize")))
}

fn open(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    let path = args["path"].as_str().ok_or("argument `path`: expected a string")?;
    let access = session.entering(Some(Path::new(path)))?;
    let claim = claim::take(Path::new(path))?;
    let engine = kelvin_ax::assembly::session(Path::new(path)).map_err(|error| error.to_string())?;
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
    Vec::deserialize(&args["calls"]).map_err(|error| format!("argument `calls`: {error}"))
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
    let name = args["name"].as_str().ok_or("query: name is the name of a query")?;
    if name == kelvin_ax::cli::bounded::NAME { return output(kelvin_ax::cli::bounded::run(session.engine.as_ref(), session.access.level(), &args)?); }
    let mut asked = json!({ "name": name, "args": if args["args"].is_null() { json!({}) } else { args["args"].clone() }, "write": args["write"] });
    session.admit("query", &mut asked)?;
    let name = asked["name"].as_str().unwrap_or_default().to_owned();
    let args = asked["args"].take();
    let engine = engine(session)?;
    let to_file = kelvin_ax::dsn_file::names_file(&name, &args);
    if to_file && asked["write"] == kelvin_ax::dsn_file::CHECK {
        return output(json!({ "path": kelvin_ax::dsn_file::check(engine, &args).map_err(|failure| failure.to_string())? }));
    }
    let answer = engine.query(&name, &args).map_err(|error| error.to_string())?;
    if to_file && asked["write"] == kelvin_ax::dsn_file::NEW {
        return output(kelvin_ax::dsn_file::write(engine, &args, &answer).map_err(|failure| failure.to_string())?);
    }
    output(answer)
}

fn command(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let def = COMMANDS.iter().find(|def| tool_name(def.name) == tool).expect("command tools come from COMMANDS");
    let mut batch = json!({ "calls": [Call { command: def.name.to_owned(), args }] });
    session.admit("edit", &mut batch)?;
    let calls = calls(batch)?;
    output(engine(session)?.apply_batch(&calls).map_err(|error| error.error.to_string())?)
}

fn vcs_command(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let def = VCS_COMMANDS.iter().find(|def| tool_name(def.name) == tool).expect("Git command tools come from VCS_COMMANDS");
    agent_vcs(session, json!({ "name": def.name, "args": args }))
}

pub(crate) fn agent_vcs(session: &mut Session, args: Value) -> Result<ToolOutput, String> {
    let name = args["name"].as_str().ok_or("vcs: name is the name of a Git command")?;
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
    let name = args["name"].as_str().ok_or("project: name is the name of a project operation")?;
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
    fn a_history_restore_in_a_full_tools_session_is_not_undone_by_the_next_save() {
        let dir = crate::replay::scratch("cli-restore");
        let board = crate::replay::empty_board(&dir);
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
        std::fs::write(&board, crate::replay::EMPTY_BOARD).unwrap();
        let engine = super::Engine::open(&board).unwrap();
        let mut session = super::Session::for_project(Some(engine), Some(&dir.to_string_lossy()));
        let change = crate::surface::tools().into_iter().find(|tool| tool.name == "do").unwrap();
        (change.call)(&mut session, "do", json!({ "plan": [{ "command": "board.set_page_settings", "args": { "title": "unsaved" } }], "verify": "none" })).unwrap();
        let again = (change.call)(&mut session, "do", json!({ "path": board, "code": "return 1;" }));
        assert!(again.is_ok(), "{:?}", again.err());
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn board_in(dir: &std::path::Path) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, crate::replay::EMPTY_BOARD).unwrap();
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
        let mut guarded = at_level(Level::Design, &board);
        let bot = kelvin_ax::bots::Bot::stock().next().unwrap();
        let seat = super::crew::Seat::lead(&bot, &Default::default(), kelvin_ax::access::Job::Design, Default::default(), None, vec![]);
        let caller = super::Caller { name: seat.name.clone(), attempt: Some(1) };
        let file = dir.join("crew");
        let journal = super::Journal::create(&file, seat, 1).unwrap();
        guarded.crew = Some(super::InCrew { journal, caller, dir: file, told: None });
        let reason = guarded.hold_crew().err().unwrap();
        let run = crate::plugin_tools::tools().into_iter().find(|tool| tool.name == "execute").unwrap();
        let args = json!({"code":"kelvin.apply('board.set_page_settings', {title: 'agent'}); return 1;"});
        let error = (run.call)(&mut guarded, "execute", args).map(|out| out.text).unwrap_err();
        assert_eq!(error, reason);
        let reply = (run.call)(&mut guarded, "execute", json!({"code":"return 17;"})).unwrap().text;
        assert_eq!(reply.lines().next(), Some("result: 17"));
        assert!(reply.lines().any(|line| line.trim() == "unsaved_session_edits: false"), "{reply}");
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
        let board = dir.join("sensor-node.kicad_pcb");
        let text = std::fs::read_to_string(&board).unwrap();
        let line = "(gr_line (start 1 1) (end 2 2) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\"))\n)";
        std::fs::write(&board, format!("{}{line}\n", text.trim_end().strip_suffix(')').unwrap())).unwrap();
        let refused = match (change.call)(&mut session, "do", json!({ "path": project, "create": true, "code": "return 1;" })) {
            Ok(made) => panic!("second create succeeded: {}", made.text),
            Err(error) => error,
        };
        assert!(refused.contains("already exists") && refused.contains("sensor-node.kicad_pro") && refused.contains("open it without create"), "{refused}");
        assert!(std::fs::read_to_string(&board).unwrap().contains("gr_line"), "the drawn board is kept");
        drop(first);
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

}
