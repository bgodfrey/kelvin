use std::path::{Path, PathBuf};

use kelvin_ax::access::Level;
use kelvin_ax::ax::object;
use kelvin_ax::ax::Syntax;
use kelvin_ax::do_tool::{self, Answer};
use kelvin_engine::ax::toon;
use kelvin_engine::vcs::DraftState;
use serde_json::{Value, json};

use crate::jobs::noted;
use crate::mcp::{Hints, Tool, ToolOutput};
use crate::session::{Remote, Session, agent_call, agent_create, agent_open, agent_project, agent_query, agent_tools, agent_vcs, engine, forward, observed, output, prefetch};

mod setup;

type Inner<S> = fn(&mut S, &str, Value) -> Result<ToolOutput, String>;

const EDITS_THE_OPEN_DESIGN: Hints = Hints { read_only: false, destructive: false, idempotent: false, open_world: false };

const OPEN: &str = "Design summary (mm). Optional.";

const DO_HEAD: &str = "Reads, edits, designs, routes, checks and delivers KiCad projects in one call; use it, not pcbnew scripts or .kicad_pcb text (no DRC, ERC or parity). Run JS (code), board lines (dsl) or a plan. ";
const DO_PATH: &str = "path opens a project or file; create:true makes one. save:true runs the checked save; deliver:{folder} writes the fab package there. setup: settings patch. Check Gerbers and drills: return kelvin.fab.check({folder:\"fab\"}). ";
const DO_ATTACHED: &str = "The app holds the design. The user reviews proposals or the run. Run saves need approval. Stop in the app. setup: settings patch. ";
const DO_DSL: &str = "dsl: one line each or after ;, mm. A whole layout in one call: ";
const DO_TAIL: &str = ". Also class Power w=0.5 nets=VM,OUT*; width VM w=0.6; ripup VM|all; place U1 at=20,15; track layer=F.Cu w=0.4 x,y x,y; via x,y; lock|unlock U1,J1. undo: undo|redo|all|to:NAME. verify drc|erc|both|none, preview, plan, plugin, checkpoint, accept, expected_rules, if_revision, key, snapshot, job+from+select (page a kept result), wait 1–300s (default: limit, clamped 45–300), limit seconds. why: activity, 80 chars.";

fn open_schema() -> Value {
    let mut schema = object(
        json!({
            "path": { "type": "string" },
            "focus": { "type": "string", "description": "A part, pad, net or symbol." },
            "check": { "type": "boolean" },
            "erc": { "type": "boolean" },
            "format": { "type": "string" },
            "discard": { "type": "boolean", "description": "Lose unsaved changes; read files again." },
        }),
        &["path"],
    );
    kelvin_ax::ax::constrain_open(&mut schema);
    schema
}

fn do_schema(takes_path: bool) -> Value {
    let mut schema = object(
        json!({
            "code": { "type": "string", "description": kelvin_ax::do_tool::SCRIPT },
            "dsl": { "type": "string" },
            "save": { "type": "boolean" },
            "limit": { "type": "integer", "minimum": 1, "maximum": 900 },
            "wait": { "type": "integer", "minimum": 1 },
            "look": { "type": ["boolean", "string"] },
            "undo": { "type": "string" },
            "setup": { "type": "object" },
            "why": { "type": "string" },
        }),
        &[],
    );
    if takes_path {
        schema["properties"]["path"] = json!({ "type": "string" });
        schema["properties"]["create"] = json!({ "type": "boolean" });
        schema["properties"]["deliver"] = json!({ "type": "object" });
    }
    kelvin_ax::ax::constrain_do(&mut schema);
    schema
}

fn do_description(attached: bool) -> String {
    format!("{DO_HEAD}{}{DO_DSL}{}{DO_TAIL}", if attached { DO_ATTACHED } else { DO_PATH }, kelvin_ax::do_tool::LAYOUT_EXAMPLE)
}

fn default_hints(name: &str) -> Hints {
    match name {
        "search" => Hints { read_only: true, destructive: false, idempotent: true, open_world: false },
        "render" => Hints { read_only: false, destructive: false, idempotent: false, open_world: false },
        _ => Hints::unspecified(),
    }
}

pub(crate) fn tools() -> Vec<Tool<Session>> {
    let mut tools = vec![
        Tool { name: "open".to_owned(), title: "Open", description: OPEN.to_owned(), input_schema: open_schema(), hints: Hints { read_only: false, destructive: false, idempotent: true, open_world: false }, call: open_local },
        Tool { name: "do".to_owned(), title: "Do", description: do_description(false), input_schema: do_schema(true), hints: EDITS_THE_OPEN_DESIGN, call: do_local },
    ];
    tools.extend(render_and_search().map(|tool| Tool { call: local_call, ..tool }));
    tools
}

fn render_and_search() -> impl Iterator<Item = Tool<Session>> {
    agent_tools().into_iter().filter_map(|tool| {
        let title = match tool.name.as_str() {
            "render" => "Render",
            "search" => "Search",
            _ => return None,
        };
        Some(Tool { title, hints: default_hints(&tool.name), ..tool })
    })
}

pub(crate) fn attached() -> Vec<Tool<Remote>> {
    let mut attach_open = object(json!({ "focus": { "type": "string" }, "check": { "type": "boolean" }, "erc": { "type": "boolean" }, "format": { "type": "string" } }), &[]);
    kelvin_ax::ax::constrain_open(&mut attach_open);
    let mut tools = vec![
        Tool { name: "open".to_owned(), title: "Open", description: "Current design, selection and view. Use focus for a part, pad, net or symbol. Add check for violations.".to_owned(), input_schema: attach_open, hints: Hints { read_only: true, destructive: false, idempotent: true, open_world: false }, call: open_remote },
        Tool { name: "do".to_owned(), title: "Do", description: do_description(true), input_schema: do_schema(false), hints: EDITS_THE_OPEN_DESIGN, call: do_remote },
    ];
    tools.extend(render_and_search().map(|mut tool| {
        if tool.name == "render" {
            kelvin_ax::ax::constrain_render(&mut tool.input_schema);
        }
        crate::session::for_attached(tool, forward_do)
    }));
    tools
}

fn local_call(session: &mut Session, tool: &str, args: Value) -> Result<ToolOutput, String> {
    session.syntax = Syntax::Do;
    if session.plugins.job.is_some() && tool == "render" && !args["save"].is_null() {
        return Err("task renders cannot write files".to_owned());
    }
    if tool == "search" && let Some(text) = kelvin_ax::ax::session_search(&args, false) {
        return Ok(ToolOutput { text, png_base64: Vec::new() });
    }
    let dispatch = session.local_tools.get_or_init(agent_tools).iter().find(|def| def.name == tool).ok_or_else(|| format!("no tool {tool}"))?.call;
    dispatch(session, tool, args)
}

fn checked_to_save(session: &mut Session, args: &mut Value) -> Result<Value, String> {
    let syntax = session.syntax;
    session.checked = None;
    let mut keys = std::mem::take(&mut session.keys);
    let outcome = do_tool::legacy_save(session, &mut keys, |session, tool, args| {
        if tool == "save" {
            session.checked = Some(args["checked"].clone());
            return Ok(Answer { text: "{}".to_owned(), png_base64: Vec::new() });
        }
        local_call(session, tool, args).map(answer_of)
    }, args);
    session.keys = keys;
    session.syntax = syntax;
    let reply = outcome?;
    session.checked.take().ok_or_else(|| reply.text.replace("do {save: true, ", "save {"))
}

pub(crate) fn legacy_hints(name: &str) -> Hints {
    match name {
        "summary" | "check" | "search" => default_hints("search"),
        "open" | "render" | "save" | "undo" => Hints { open_world: false, ..Hints::unspecified() },
        _ => Hints::unspecified(),
    }
}

pub(crate) fn legacy_tools() -> Vec<Tool<Session>> {
    agent_tools().into_iter().map(|tool| match tool.name.as_str() {
        "save" => Tool { input_schema: save_schema(), call: legacy_save, ..tool },
        "open" => Tool { call: |session, tool, args| guarded_open(session, tool, args, agent_open), ..tool },
        _ => tool,
    }).collect()
}

pub(crate) fn guarded_open(session: &mut Session, tool: &str, mut args: Value, open: Inner<Session>) -> Result<ToolOutput, String> {
    let discard = match args.as_object_mut().and_then(|fields| fields.remove("discard")) {
        Some(Value::Bool(value)) => value,
        None => false,
        Some(_) => return Err("open: discard takes true or false".to_owned()),
    };
    if !discard && session.has_unsaved() {
        return Err("The open design has unsaved changes. Use save or undo first. To abandon the edits, repeat open with discard: true.".to_owned());
    }
    open(session, tool, args)
}

pub(crate) fn save_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "accept": { "type": "array", "items": { "type": "string" }, "description": "Held reasons a save refusal names: rules, capped, no_check, unconnected, error:RULE." },
            "expected_rules": { "type": ["string", "array"], "description": "After review, send rule_id or exact rule_diff." }
        },
        "additionalProperties": false,
    })
}

fn legacy_save(session: &mut Session, tool: &str, mut args: Value) -> Result<ToolOutput, String> {
    if session.engine.is_some() {
        session.admit(tool, &mut args)?;
        args["checked"] = checked_to_save(session, &mut args)?;
    }
    agent_call(session, tool, args)
}

pub(crate) fn full_save(session: &mut Session, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    session.admit("save", &mut args)?;
    engine(session)?;
    let checked = checked_to_save(session, &mut args)?;
    let checked: kelvin_engine::ax::CheckedSave = serde_json::from_value(checked).map_err(|error| error.to_string())?;
    let _held = session.hold_crew()?;
    let engine = engine(session)?;
    engine.checked_save_holds(&checked).map_err(|why| format!("nothing was written: {why}"))?;
    let written = engine.save().map_err(|error| error.to_string())?;
    let names = relative_names(&engine.design().dir, &written);
    let mut reply = json!({ "written": names });
    let warnings: Vec<String> = engine.save_warning(&written).into_iter().chain(engine.kept_sheets().iter().cloned()).collect();
    if !warnings.is_empty() {
        reply["warnings"] = json!(warnings);
    }
    output(reply)
}

fn relative_names(dir: &Path, files: &[PathBuf]) -> Vec<String> {
    files.iter().map(|path| path.strip_prefix(dir).unwrap_or(path).to_string_lossy().replace('\\', "/")).collect()
}

pub(crate) fn guard_reread(session: &Session, operation: &str, args: &Value) -> Result<bool, String> {
    let imports = matches!(operation, "project.import_schematic" | "project.import_board");
    let overwrites = match &session.engine {
        Some(engine) => engine.written_over_by(operation, args).map_err(|error| error.to_string())?,
        None => false,
    };
    if (imports || overwrites) && session.has_unsaved() {
        let (does, undone) = if imports { ("rereads", "imported") } else { ("writes over", "written") };
        return Err(format!("{operation} {does} the open design and it has unsaved changes. Save them (do {{save: true}}) or take them back (do {{undo: \"undo\"}}) first; nothing was {undone}"));
    }
    Ok(imports || overwrites)
}

fn same_project(one: &Path, other: &Path) -> bool {
    let (Ok(a), Ok(b)) = (one.canonicalize(), other.canonicalize()) else { return false };
    let design = |path: &Path| path.is_file() && matches!(path.extension().and_then(|ext| ext.to_str()), Some("kicad_pro" | "kicad_sch" | "kicad_pcb"));
    a == b || (design(&a) && design(&b) && a.with_extension("") == b.with_extension(""))
}

const UNSAVED: &str = "the open design has unsaved changes. Save them (do {save: true}), take them back (do {undo: \"undo\"}), or only to abandon them, call the open tool with path and discard:true. Passing discard to do cannot switch projects with unsaved work.";

fn is_open(session: &Session, asked: &str) -> bool {
    session.opened.as_deref().is_some_and(|opened| same_project(opened, &kelvin_ax::ax::design_file(Path::new(asked)).unwrap_or_else(|| asked.into())))
}

fn holds_no_design_yet(session: &mut Session, asked: &str) -> bool {
    let folder = Path::new(asked);
    let inside = std::env::current_dir().and_then(|here| here.canonicalize()).ok().zip(folder.canonicalize().ok()).is_some_and(|(here, folder)| folder.starts_with(here));
    let empty = session.engine.is_none() && inside && folder.is_dir() && kelvin_ax::ax::designs_in(folder) == 0;
    if empty {
        session.plugins.folder = Some(folder.to_path_buf());
    }
    empty
}

fn deleted_project(session: &Session, asked: &Path) -> bool {
    let Some(opened) = session.opened.as_deref() else { return false };
    let project = kelvin_engine::project::create::new_project_file(asked, asked.extension().is_none());
    let folder = |path: &Path| std::fs::canonicalize(path.parent()?.join(".")).ok();
    opened.file_name() == project.file_name()
        && folder(opened).is_some_and(|dir| folder(&project) == Some(dir))
        && ["kicad_pro", "kicad_sch", "kicad_pcb"].iter().all(|ext| {
            std::fs::symlink_metadata(project.with_extension(ext)).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        })
}

fn open_local(session: &mut Session, _: &str, args: Value) -> Result<ToolOutput, String> {
    session.syntax = Syntax::Do;
    if session.plugins.job.is_some() {
        if !args["path"].is_null() && !args["path"].as_str().is_some_and(|path| is_open(session, path)) {
            return Err("a job cannot open another design".to_owned());
        }
        if args["discard"] != true {
            return local_call(session, "summary", json!({}));
        }
    }
    let discard = args["discard"] == true;
    let same = !discard && args["path"].as_str().is_some_and(|asked| is_open(session, asked));
    let unsaved = session.has_unsaved();
    if unsaved && !discard && !same {
        return Err(UNSAVED.to_owned());
    }
    let changed = session.engine.as_ref().filter(|_| same && !unsaved).map(|engine| relative_names(&engine.design().dir, &engine.disk_changes()));
    let digest = if same && (unsaved || changed.as_ref().is_some_and(Vec::is_empty)) {
        let engine = session.engine.as_ref().expect("the requested design is open");
        if engine.load_errors().is_empty() && args["focus"].is_null() && args["check"] != true {
            let note = if unsaved { "the open design has unsaved changes" } else { "this design is already open" };
            ToolOutput { text: format!("note: {note}\nrevision: {}\nunsaved: {unsaved}", engine.revision()), png_base64: Vec::new() }
        } else {
            let mut digest = local_call(session, "summary", json!({}))?;
            let note = if unsaved { "this is the open design with its unsaved changes" } else { "this design is already open" };
            digest.text = format!("note: {note}\n{}", digest.text);
            digest
        }
    } else {
        let mut digest = agent_open(session, "open", json!({ "path": args["path"] }))?;
        if let Some(files) = changed {
            digest.text = format!("note: the files changed on disk and were read again; undo history starts here: {}\n{}", files.join(", "), digest.text);
        }
        digest
    };
    let mut reply = open_more(session, local_call, &args, digest)?;
    if let Some(engine) = &session.engine {
        if discard {
            session.recovery.keep_current(engine);
        }
        if let Some(note) = session.recovery.note(engine) {
            reply.text = format!("{note}\n{}", reply.text);
        }
    }
    Ok(reply)
}

fn do_syntax(tool: &str, mut args: Value) -> Value {
    if !matches!(tool, "execute" | "plugin") {
        args["syntax"] = json!("do");
    }
    args
}

fn forward_do(remote: &mut Remote, tool: &str, args: Value) -> Result<ToolOutput, String> {
    if tool == "search" && let Some(text) = kelvin_ax::ax::session_search(&args, true) {
        return Ok(ToolOutput { text, png_base64: Vec::new() });
    }
    forward(remote, tool, do_syntax(tool, args))
}

fn observed_do(remote: &mut Remote, tool: &str, args: Value) -> Result<ToolOutput, String> {
    observed(remote, tool, do_syntax(tool, args))
}

fn drop_path_of_the_open_project(remote: &mut Remote, args: &mut Value) -> Result<(), String> {
    let Some(asked) = args["path"].as_str().map(std::path::PathBuf::from) else { return Ok(()) };
    let digest = observed_do(remote, "summary", json!({}))?.text;
    let held = digest.split_once("app:\n").and_then(|(_, app)| app.lines().find_map(|line| line.trim().strip_prefix("project: ")));
    let same = held.map(|held| std::path::Path::new(held.trim_matches('"'))).is_some_and(|held| {
        let folder = |path: &std::path::Path| std::fs::canonicalize(path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."))).ok();
        if asked.is_dir() { std::fs::canonicalize(&asked).ok() == folder(held) } else { asked.file_stem() == held.file_stem() && folder(&asked) == folder(held) }
    });
    if same && let Some(args) = args.as_object_mut() {
        args.remove("path");
    }
    Ok(())
}

fn open_remote(remote: &mut Remote, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    drop_path_of_the_open_project(remote, &mut args)?;
    kelvin_ax::ax::attached_open_args(&args)?;
    remote.begin_observing(&args);
    let mut calls = vec![("summary", json!({}))];
    calls.extend(open_calls(&args));
    prefetch(remote, calls.into_iter().filter(|(tool, _)| *tool != "execute").map(|(tool, args)| (tool, do_syntax(tool, args))).collect())?;
    let digest = observed_do(remote, "summary", json!({}))?;
    open_more(remote, observed_do, &args, digest)
}

fn open_calls(args: &Value) -> Vec<(&'static str, Value)> {
    let focus = args["focus"].as_str().map(|focus| ("summary", json!({ "of": focus })));
    let check = (args["check"].as_bool() == Some(true)).then(|| ("check", if args["erc"].as_bool() == Some(true) { json!({ "erc": true }) } else { json!({}) }));
    let board = (args["format"] == "dsl").then(|| ("execute", json!({ "code": "return kelvin.layout.read()", "format": "json" })));
    focus.into_iter().chain(check).chain(board).collect()
}

fn board_lines(reply: &str) -> String {
    serde_json::from_str::<Value>(reply).ok().and_then(|reply| reply["result"].as_str().map(str::to_owned)).unwrap_or_else(|| reply.to_owned())
}

fn open_more<S>(state: &mut S, inner: Inner<S>, args: &Value, mut digest: ToolOutput) -> Result<ToolOutput, String> {
    for (tool, call_args) in open_calls(args) {
        let more = inner(state, tool, call_args)?;
        digest.text = format!("{}\n{}", digest.text, if tool == "execute" { board_lines(&more.text) } else { more.text });
    }
    Ok(digest)
}

fn answer_of(output: ToolOutput) -> Answer {
    Answer { text: output.text, png_base64: output.png_base64 }
}

fn output_of(answer: Answer) -> ToolOutput {
    ToolOutput { text: answer.text, png_base64: answer.png_base64 }
}

fn loaded_only(draft: &DraftState) -> ToolOutput {
    let mut reply = json!({ "recovered": draft.files, "written": false });
    let next = if !draft.changed.is_empty() {
        reply["changed_since"] = json!(draft.changed);
        "inspect only, saving is off: a save would replace what was written since; open with discard: true drops the draft and reads the files"
    } else if draft.route_candidate {
        reply["route_candidate"] = json!(true);
        "an unfinished route: check it, then do {save: true} keeps it, or open with discard: true drops it"
    } else {
        "inspect it, then do {save: true} keeps it, or open with discard: true drops it"
    };
    reply["next"] = json!(next);
    ToolOutput { text: toon::to_string(&reply), png_base64: Vec::new() }
}

fn apply_setup(session: &mut Session, mut args: Value) -> Result<ToolOutput, String> {
    if session.has_unsaved() {
        return Err("do: setup needs a clean design. Review pending edits before saving, or use kelvin.setup in code to keep editing.".into());
    }
    let save = args.as_object_mut().and_then(|fields| fields.remove("save"));
    let declare = save == Some(json!(true)) && args["preview"] != true && setup::declarable(&args["snapshot"]);
    setup::execute(session, args, declare)
}

fn do_local(session: &mut Session, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    session.syntax = Syntax::Do;
    do_tool::settle(&mut args)?;
    if let Some(job) = session.plugins.job {
        if !args["path"].is_null() && args["path"].as_str().is_some_and(|path| is_open(session, path)) {
            args.as_object_mut().expect("path has an object").remove("path");
        }
        if let Some(key) = args.as_object().into_iter().flat_map(|map| map.keys()).find(|key| {
            !matches!(key.as_str(), "code" | "setup" | "undo" | "dsl" | "plan" | "preview" | "verify" | "look" | "why" | "save" | "limit" | "wait" | "if_revision" | "accept" | "expected_rules" | "checkpoint" | "key" | "snapshot" | "job" | "from" | "select" | "stop" | "discard" | "drop_copper")
        }) {
            return Err(match key.as_str() {
                "create" => "The project is made and open already. Leave out create and path, and work in it.".to_owned(),
                _ => format!("{} job does not support {key}", job.name()),
            });
        }
        if args["save"] == true {
            if session.access.level() < Level::Design || !job.sets_project() {
                return Err(format!("{} job cannot save the design at this level", job.name()));
            }
            drop(session.hold_crew()?);
        }
    }
    let (replace_missing, deprecated) = do_tool::renamed_flag(&args, "replace_missing", "discard")?;
    if args["create"] == true {
        if let Some(given) = args.as_object_mut() {
            given.remove("replace_missing");
            given.remove("discard");
        }
    } else {
        do_tool::refuse_misplaced_flags(&args)?;
    }
    let watch = session.engine.as_ref().filter(|_| session.plugins.job.is_some()).map(|e| e.revision());
    let output = do_request(session, args, replace_missing, false);
    if let (Some(since), Some(engine)) = (watch, session.engine.as_ref())
        && let Err(error) = kelvin_ax::attach::activity::publish(engine, since)
    {
        eprintln!("Kelvin could not show this edit in Follow. {error}");
    }
    noted(output, deprecated)
}

pub(crate) fn do_once(session: &mut Session, args: Value) -> Result<ToolOutput, String> {
    session.syntax = Syntax::Do;
    do_request(session, args, false, true)
}

fn unread(session: &Session) -> String {
    let Some(engine) = &session.engine else { return String::new() };
    let errors = engine.load_errors();
    if errors.is_empty() {
        return String::new();
    }
    let note = session.opened.as_deref().and_then(kelvin_ax::access::conflict_note);
    format!("{}\n", toon::to_string(&json!({ "not_read": note.map_or(errors, |note| vec![note]) })))
}

fn do_request(session: &mut Session, mut args: Value, replace_missing: bool, once: bool) -> Result<ToolOutput, String> {
    do_tool::settle(&mut args)?;
    if !args["deliver"].is_null() {
        session.access.level().require(kelvin_ax::access::Level::Project, "deliver").map_err(|error| error.to_string())?;
    }
    let path = args.as_object_mut().and_then(|given| given.remove("path")).filter(|path| !path.is_null());
    let create = match args.as_object_mut().and_then(|given| given.remove("create")).filter(|value| !value.is_null()) {
        None => false,
        Some(Value::Bool(value)) => value,
        Some(other) => return Err(format!("do: create takes true or false, not {other}")),
    };
    let path = path.map(|path| path.as_str().map(str::to_owned).ok_or("do: path is the text of a file or folder path")).transpose()?;
    let recover = match args.as_object_mut().and_then(|given| given.remove("recover")) {
        None | Some(Value::Null | Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(true),
        Some(Value::String(mode)) if mode == "load" => Some(false),
        Some(other) => return Err(format!("do: recover takes 'load' or true, not {other}")),
    };
    if recover.is_some() && (create || args.as_object().is_some_and(|given| !given.is_empty())) {
        return Err("do: recover takes no other argument than path".to_owned());
    }
    let path = path.or_else(|| {
        let only = !create && recover.is_none() && session.engine.is_none();
        only.then(|| kelvin_ax::ax::design_file(Path::new("."))).flatten().map(|file| file.to_string_lossy().into_owned())
    });
    let mut created = String::new();
    let mut retried_create = false;
    if create {
        let Some(mut path) = path else { return Err("do: create: true needs a path to make the new project at".to_owned()) };
        if let Some(name) = path.strip_suffix(".kicad_pcb").or_else(|| path.strip_suffix(".kicad_sch")) {
            path = format!("{name}.kicad_pro");
        }
        let (key, no_action) = do_tool::validate_create(&args)?;
        let before = key.as_deref().map(|key| session.keys.created(key, &path, &args)).transpose()?.flatten();
        let digest = match before {
            Some(Some(first)) => return Ok(output_of(first)),
            Some(_) => {
                retried_create = true;
                None
            }
            None => {
                if session.has_unsaved() {
                    if deleted_project(session, Path::new(&path)) {
                        if !replace_missing {
                            return Err("The project files are missing. The unsaved design is still open. Restore the files from backup, or only if you intend to lose this draft, repeat create with replace_missing: true at this path.".into());
                        }
                    } else if !is_open(session, &path) {
                        return Err(UNSAVED.to_owned());
                    }
                }
                let digest = agent_create(session, "open", json!({ "path": path }))?;
                if let Some(key) = key {
                    session.keys.store_created(key, path.clone(), &args);
                }
                Some(digest)
            }
        };
        if no_action && let Some(digest) = digest {
            session.keys.store_created_reply(&digest.text, &digest.png_base64);
            return Ok(digest);
        }
        if !retried_create {
            let chosen = Path::new(&path);
            let project = kelvin_engine::project::create::new_project_file(chosen, chosen.extension().is_none());
            let project = project.strip_prefix(".").unwrap_or(&project);
            let files = ["kicad_pro", "kicad_sch", "kicad_pcb"].map(|ext| project.with_extension(ext).to_string_lossy().replace('\\', "/"));
            created = format!("{}\n", toon::to_string(&json!({ "created": files })));
        }
    } else if let Some(path) = path
        && !is_open(session, &path)
        && !(args["code"].is_string() && holds_no_design_yet(session, &path))
    {
        if session.has_unsaved() {
            return Err(UNSAVED.to_owned());
        }
        if let Some(key) = args["key"].as_str() {
            session.keys.check_new_project(key)?;
        }
        agent_open(session, "open", json!({ "path": path })).map_err(|error| match kelvin_ax::access::conflict_note(Path::new(&path)) {
            Some(note) => format!("{error}\n{note}"),
            None => error,
        })?;
        created = unread(session);
    } else if recover.is_none()
        && !session.has_unsaved()
        && let Some(engine) = &session.engine
        && let changed = relative_names(&engine.design().dir, &engine.disk_changes())
        && !changed.is_empty()
    {
        session.reload()?;
        created = format!("{}\n{}", toon::to_string(&json!({ "read_again": changed })), unread(session));
    }
    if let Some(plan) = args["plan"].as_array() {
        let project = session.engine.as_ref().map_or(Path::new(""), |engine| engine.design().dir.as_path());
        session.access.preflight(plan, project, args["preview"] == true)?;
    }
    if args["save"] == true && let Some(why) = &session.recovery.held {
        return Err(why.clone());
    }
    if let Some(save) = recover {
        if session.has_unsaved() {
            return Err(UNSAVED.to_owned());
        }
        let draft = session.recover(save)?;
        if !save {
            return Ok(loaded_only(&draft));
        }
        created = format!("{}\n", toon::to_string(&json!({ "recovered": draft.files })));
        args = json!({ "save": true });
    }
    let mut keys = std::mem::take(&mut session.keys);
    let mut standalone = setup::Standalone { literal: setup::literal_code(&args), session };
    let outcome = do_tool::run_for(&mut standalone, &mut keys, |standalone, tool, mut args| {
        if let Some(map) = args.as_object_mut() {
            map.remove("why");
        }
        let session = &mut *standalone.session;
        if session.plugins.job.is_some() {
            return match tool {
                "summary" | "check" | "execute" | "save" | "render" | "undo" => local_call(session, tool, args),
                "setup" => apply_setup(session, args),
                _ => Err(format!("task does not support {tool}")),
            }.map(answer_of);
        }
        match tool {
            "query" => agent_query(session, args),
            "vcs" => agent_vcs(session, args),
            "project" => agent_project(session, args),
            "deliver" => crate::delivery::deliver(session, args),
            "setup" => apply_setup(session, args),
            "execute" if standalone.literal.as_deref().is_some_and(|code| args["code"] == code) => {
                let declare = session.engine.is_some() && !session.has_unsaved();
                setup::execute(session, args, declare)
            }
            _ => local_call(session, tool, args),
        }
    }.map(answer_of), args, once).map(output_of).map_err(|error| format!("{created}{error}"));
    session.keys = keys;
    session.keep_copy(false);
    let mut reply = outcome.map_err(|error| match error.contains("the open design has no ") && !error.contains("not_read") {
        true => format!("{}{error}", unread(session)),
        false => error,
    })?;
    if recover.is_some() && !session.has_unsaved() && let Some(engine) = &session.engine {
        session.recovery.keep_current(engine);
    }
    reply.text.insert_str(0, &created);
    if let Some(engine) = &session.engine
        && let Some(note) = session.recovery.note(engine)
    {
        reply.text = format!("{note}\n{}", reply.text);
    }
    if create {
        session.keys.store_created_reply(&reply.text, &reply.png_base64);
    }
    Ok(reply)
}

fn do_remote(remote: &mut Remote, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    do_tool::settle(&mut args)?;
    if !args["deliver"].is_null() {
        return Err("do: deliver needs a standalone session. Attached: do {code: \"return kelvin.export.fab({house:'jlcpcb',folder:'fab'})\"} exports the design as it is in the app.".into());
    }
    drop_path_of_the_open_project(remote, &mut args)?;
    kelvin_ax::ax::attached_do_args(&args)?;
    remote.begin_observing(&args);
    let mut keys = std::mem::take(&mut remote.keys);
    let outcome = do_tool::run(remote, &mut keys, |remote, tool, args| observed_do(remote, tool, args).map(answer_of), args).map(output_of);
    remote.keys = keys;
    outcome
}

#[cfg(test)]
mod tests {
    use kelvin_ax::access::{Access, Level};
    use serde_json::{Value, json};

    use crate::session::Session;

    #[test]
    fn open_of_the_open_design_keeps_the_undo_history() {
        let dir = crate::replay::scratch("cli-reopen");
        let board = crate::replay::empty_board(&dir);
        let mut session = Session::new(None);
        let tools = super::tools();
        let mut call = |name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap().call)(&mut session, name, args).map(|out| out.text);
        call("open", json!({ "path": board })).unwrap();
        call("do", json!({ "plan": [{ "command": "board.set_page_settings", "args": { "title": "agent" } }], "save": true, "verify": "none" })).unwrap();
        let again = call("open", json!({ "path": board })).unwrap();
        assert!(again.starts_with("note: this design is already open"), "{again}");
        call("do", json!({ "undo": "undo", "save": true, "verify": "none" })).unwrap();
        assert!(!std::fs::read_to_string(&board).unwrap().contains("agent"), "the undo reached back past the second open");
        let fresh = call("open", json!({ "path": board, "discard": true })).unwrap();
        assert!(!fresh.starts_with("note:"), "{fresh}");
        session.plugins.job = Some(kelvin_ax::access::Job::Whole);
        let mut call = |name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap().call)(&mut session, name, args).map(|out| out.text);
        call("do", json!({ "code": "kelvin.apply(\"board.set_page_settings\", {title: \"job\"})", "verify": "none" })).unwrap();
        call("open", json!({ "path": board, "discard": true })).unwrap();
        assert!(session.plugins.job.is_some() && !session.has_unsaved(), "a job's discard kept its changes");
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn open_after_an_outside_write_names_the_file_it_read_again() {
        let dir = crate::replay::scratch("cli-reread");
        let board = crate::replay::empty_board(&dir);
        let mut session = Session::new(None);
        let tools = super::tools();
        let open = tools.iter().find(|tool| tool.name == "open").unwrap();
        let mut call = || (open.call)(&mut session, "open", json!({ "path": board })).map(|out| out.text).unwrap();
        call();
        let outside = std::fs::read_to_string(&board).unwrap().replace("(layers", "(title_block (title \"outside\")) (layers");
        std::fs::write(&board, outside).unwrap();
        let again = call();
        assert!(again.starts_with("note: the files changed on disk and were read again; undo history starts here: t.kicad_pcb\n"), "{again}");
        assert!(call().starts_with("note: this design is already open"));
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn full_project_tools_share_the_level_gate_of_do_and_an_import_never_drops_edits() {
        let dir = crate::replay::scratch("cli-full-project");
        let text = |title: &str| format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (title_block (title \"{title}\")) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))");
        let (board, project, source) = (dir.join("t.kicad_pcb"), dir.join("t.kicad_pro"), dir.join("source.kicad_pcb"));
        std::fs::write(&board, text("before")).unwrap();
        std::fs::write(&source, text("imported")).unwrap();
        std::fs::write(&project, "{}").unwrap();
        let mut session = Session::new(None);
        session.access = Access::new(Level::Project);
        let tools = crate::session::tools();
        let call = |session: &mut Session, name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap().call)(session, name, args).map(|out| out.text);
        call(&mut session, "open", json!({ "path": project })).unwrap();
        let outside = dir.with_extension("zip");
        let refused = call(&mut session, "project_archive", json!({ "project": project, "output": outside })).unwrap_err();
        assert!(refused.contains("needs level all") && !outside.exists(), "{refused}");
        let inside = dir.join("a.zip");
        call(&mut session, "project_archive", json!({ "project": project, "output": inside })).unwrap();
        assert!(inside.is_file());
        let import = json!({ "project": project, "input": source });
        let reply = call(&mut session, "project_import_board", import.clone()).unwrap();
        let held = |session: &Session| session.engine.as_ref().unwrap().design().render(kelvin_engine::core::DocId::Board);
        assert!(reply.contains("reloaded") && held(&session).contains("(title \"imported\")"), "{reply}");
        call(&mut session, "board_set_page_settings", json!({ "title": "pending" })).unwrap();
        let written = std::fs::read(&board).unwrap();
        let refused = call(&mut session, "project_import_board", import).unwrap_err();
        assert!(refused.contains("unsaved changes"), "{refused}");
        assert!(session.has_unsaved() && held(&session).contains("(title \"pending\")"));
        assert_eq!(std::fs::read(&board).unwrap(), written);
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unarchive_import_and_from_template_never_write_over_unsaved_edits() {
        let dir = crate::replay::scratch("cli-project-overwrite");
        let text = |title: &str| format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (title_block (title \"{title}\")) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))");
        let (open, source, template) = (dir.join("open"), dir.join("source"), dir.join("tpl"));
        for folder in [&open, &source, &template.join("meta")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for (folder, name, title) in [(&open, "t", "before"), (&source, "t", "restored"), (&template, "tpl", "template")] {
            std::fs::write(folder.join(format!("{name}.kicad_pro")), "{}").unwrap();
            std::fs::write(folder.join(format!("{name}.kicad_pcb")), text(title)).unwrap();
        }
        std::fs::write(template.join("meta/info.html"), "<html><head><title>T</title></head></html>").unwrap();
        let (project, board, zip) = (open.join("t.kicad_pro"), open.join("t.kicad_pcb"), dir.join("source.zip"));
        kelvin_engine::core::project_op("project.archive", &json!({ "project": source.join("t.kicad_pro"), "output": zip })).unwrap();
        let mut session = Session::new(None);
        session.access = Access::new(Level::All);
        let tools = crate::session::tools();
        let call = |session: &mut Session, name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap().call)(session, name, args).map(|out| out.text);
        let held = |session: &Session| session.engine.as_ref().unwrap().design().render(kelvin_engine::core::DocId::Board);
        call(&mut session, "open", json!({ "path": project })).unwrap();
        let unarchive = json!({ "archive": zip, "dest": open });
        let reply = call(&mut session, "project_unarchive", unarchive.clone()).unwrap();
        assert!(reply.contains("reloaded") && held(&session).contains("(title \"restored\")"), "{reply}");
        call(&mut session, "board_set_page_settings", json!({ "title": "pending" })).unwrap();
        let written = std::fs::read(&board).unwrap();
        let import = |path: std::path::PathBuf, create_folder: bool| json!({ "format": "geda", "input": dir.join("none.sch"), "path": path, "create_folder": create_folder });
        for (name, args) in [("project_unarchive", unarchive), ("project_from_template", json!({ "template": template, "path": project })), ("project_import", import(open.join("new.kicad_pro"), false))] {
            let refused = call(&mut session, name, args).unwrap_err();
            assert!(refused.contains("unsaved changes"), "{name}: {refused}");
        }
        assert!(session.has_unsaved() && held(&session).contains("(title \"pending\")"));
        assert_eq!(std::fs::read(&board).unwrap(), written);
        assert!(session.engine.as_ref().unwrap().disk_changes().is_empty(), "a refused call left the next save refused");
        let passed = call(&mut session, "project_import", import(open.join("new.kicad_pro"), true)).unwrap_err();
        assert!(passed.contains("has no"), "{passed}");
        call(&mut session, "project_unarchive", json!({ "archive": zip, "dest": dir.join("elsewhere") })).unwrap();
        assert!(dir.join("elsewhere/t.kicad_pcb").is_file() && session.has_unsaved());
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replace_missing_replaces_a_deleted_project_and_a_misplaced_flag_does_nothing() {
        let dir = crate::replay::scratch("cli-replace-missing");
        let other = dir.join("other.kicad_pro");
        let mut session = Session::new(None);
        let mut call = |args: Value| super::do_local(&mut session, "do", args).map(|out| out.text);
        for (name, deprecated) in [("replace_missing", false), ("discard", true)] {
            let path = dir.join(format!("{name}.kicad_pro"));
            call(json!({ "path": path, "create": true, "plan": [{ "command": "board.set_page_settings", "args": { "title": "draft" } }] })).unwrap();
            for ext in ["kicad_pro", "kicad_sch", "kicad_pcb"] {
                std::fs::remove_file(path.with_extension(ext)).unwrap();
            }
            let refused = call(json!({ "path": path, "create": true })).unwrap_err();
            assert!(refused.contains("replace_missing: true") && !path.exists(), "{refused}");
            let made = call(json!({ "path": path, "create": true, name: true })).unwrap();
            assert!(path.is_file(), "{name}: {made}");
            assert_eq!(made.contains("discard is deprecated"), deprecated, "{name}: {made}");
        }
        call(json!({ "path": other, "create": true })).unwrap();
        let opened = session.opened.clone();
        let first = dir.join("replace_missing.kicad_pro");
        for name in ["replace_missing", "drop_copper", "discard"] {
            let refused = super::do_local(&mut session, "do", json!({ "path": first, "code": "return 1;", name: true })).map(|out| out.text).unwrap_err();
            assert!(refused.contains("nothing was done"), "{name}: {refused}");
            assert_eq!(session.opened, opened, "{name} switched projects before refusing");
            let attached = kelvin_ax::do_tool::run(&mut (), &mut kelvin_ax::do_keys::Keys::default(), |(), _, _| unreachable!("a refused call reaches no tool"), json!({ "code": "return 1;", name: true })).unwrap_err();
            assert!(attached.contains("nothing was done"), "{name}: {attached}");
        }
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_denied_later_project_step_prevents_an_earlier_edit() {
        let dir = crate::replay::scratch("cli-plan-access");
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, kelvin_engine::pcb::write_board(&kelvin_engine::pcb::board::Board::default())).unwrap();
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        let mut session = Session::new(None);
        session.access = Access::new(Level::Design);
        let plan = json!([
            { "command": "board.set_page_settings", "args": { "title": "unwanted edit" } },
            { "command": "project.templates", "args": {} }
        ]);
        let error = super::do_local(&mut session, "do", json!({ "path": board, "plan": plan })).err().expect("project access required");
        assert!(error.contains("plan[1] project.templates") && !session.has_unsaved(), "{error}");
    }

    #[test]
    fn a_file_outside_the_project_is_refused_below_level_all() {
        let dir = crate::replay::scratch("cli-plan-outside");
        let board = crate::replay::empty_board(&dir);
        let outside = dir.parent().unwrap().join(format!("kelvin-outside-{}", std::process::id()));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("x.net"), "(export (version D))").unwrap();
        let mut session = Session::new(None);
        let tools = super::tools();
        let plan = |netlist: &str| json!({ "plan": [{ "command": "board.import_netlist", "args": { "netlist": netlist } }], "verify": "none" });
        let refused = {
            let mut call = |name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap().call)(&mut session, name, args).map(|out| out.text);
            call("open", json!({ "path": board })).unwrap();
            call("do", plan("../x.net")).unwrap()
        };
        assert!(refused.contains("board.import_netlist") && refused.contains("inside the project folder") && refused.contains("stopped at step 1"), "{refused}");
        #[cfg(unix)]
        {
            let link = dir.join("link.net");
            std::os::unix::fs::symlink(outside.join("x.net"), &link).unwrap();
            let mut call = |name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap().call)(&mut session, name, args).map(|out| out.text);
            let refused = call("do", plan(&link.display().to_string())).unwrap();
            assert!(refused.contains("inside the project folder"), "{refused}");
        }
        session.access = Access::new(Level::All);
        let missing = outside.join("missing.net");
        let mut call = |name: &str, args: Value| (tools.iter().find(|tool| tool.name == name).unwrap().call)(&mut session, name, args).map(|out| out.text);
        let allowed = call("do", plan(&missing.display().to_string())).unwrap();
        assert!(!allowed.contains("inside the project folder") && !allowed.contains("needs level"), "{allowed}");
        assert!(allowed.contains("board.import_netlist") && allowed.contains("stopped at step 1"), "{allowed}");
        std::fs::remove_dir_all(&outside).ok();
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recreating_a_deleted_project_requires_explicit_discard_and_no_surviving_files() {
        let dir = crate::replay::scratch("cli-create-deleted");
        let path = dir.join("scratch.kicad_pro");
        let board = path.with_extension("kicad_pcb");
        let mut session = Session::new(None);
        let mut call = |args: Value| super::do_local(&mut session, "do", args).map(|out| out.text);
        call(json!({"path":path,"create":true,"plan":[{"command":"board.set_page_settings","args":{"title":"draft"}}]})).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(path.with_extension("kicad_sch")).unwrap();
        let original = std::fs::read(&board).unwrap();
        let restart = json!({"path":path,"create":true,"discard":true});
        assert!(call(restart.clone()).is_err());
        assert_eq!(std::fs::read(&board).unwrap(), original);
        std::fs::remove_file(&board).unwrap();
        assert!(call(json!({"path":path,"create":true})).is_err());
        assert!(call(json!({"path":dir.join("other.kicad_pro"),"create":true,"discard":true})).is_err());
        assert!(!path.exists() && !dir.join("other.kicad_pro").exists());
        call(restart).unwrap();
        assert!(path.is_file() && board.is_file() && path.with_extension("kicad_sch").is_file());
        assert!(!session.has_unsaved());
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_retried_keyed_create_returns_the_first_result() {
        let dir = crate::replay::scratch("cli-create-retry");
        let change = super::tools().into_iter().find(|tool| tool.name == "do").unwrap();
        let mut session = Session::new(None);
        let mut call = |args: Value| (change.call)(&mut session, "do", args).map(|out| out.text);
        let bare = json!({ "path": dir.join("bare.kicad_pro"), "create": true, "key": "bare" });
        let first = call(bare.clone()).unwrap();
        assert_eq!(call(bare).unwrap(), format!("repeated: true\n{first}"));
        let coded = json!({ "path": dir.join("coded.kicad_pro"), "create": true, "key": "coded", "code": "return 7" });
        let first = call(coded.clone()).unwrap();
        assert!(first.contains("created[3]") && first.contains("result: 7"), "{first}");
        let mut different = coded.clone();
        different["code"] = json!("return 8");
        assert!(call(different).unwrap_err().contains("different request"));
        assert_eq!(call(coded).unwrap(), format!("repeated: true\n{first}"));
        let throws = json!({ "path": dir.join("throws.kicad_pro"), "create": true, "key": "throws", "code": "throw new Error('boom')" });
        for first in [true, false] {
            let failed = call(throws.clone()).unwrap_err();
            assert_eq!(failed.contains("created[3]"), first, "{failed}");
            assert!(failed.contains("boom"), "{failed}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn both_legacy_saves_hold_a_rule_change_until_it_is_accepted() {
        for (surface, tools) in [("full", crate::session::tools()), ("legacy", super::legacy_tools())] {
            let dir = crate::replay::scratch(&format!("cli-legacy-{surface}"));
            let board = dir.join("t.kicad_pcb");
            std::fs::write(&board, crate::replay::EMPTY_BOARD).unwrap();
            let project = dir.join("t.kicad_pro");
            std::fs::write(&project, "{}").unwrap();
            let mut session = Session::new(Some(kelvin_engine::core::Engine::open(&board).unwrap()));
            let ignored = [kelvin_engine::core::Call { command: "drc.set_severity".to_owned(), args: json!({ "code": "clearance", "severity": "ignore" }) }];
            session.engine.as_mut().unwrap().apply_batch(&ignored).unwrap();
            let save = tools.iter().find(|tool| tool.name == "save").unwrap();
            let mut call = |args: Value| (save.call)(&mut session, "save", args).map(|out| out.text);
            for args in [json!({}), json!({ "checked": { "clean": true } })] {
                let refused = call(args).unwrap_err();
                assert!(refused.contains("rules differ") && refused.contains("expected_rules") && refused.contains("board_settings.drc_severities.Clearance") && !refused.contains("rule_diff_unchanged"), "{surface}: {refused}");
                assert_eq!(std::fs::read_to_string(&project).unwrap(), "{}", "{surface}: {refused}");
            }
            let mismatch = call(json!({"expected_rules":[{"path":"board_settings.drc_severities.Clearance","before":"Error","after":"Ignore"}]})).unwrap_err();
            assert!(mismatch.contains("rule_mismatch"), "{surface}: {mismatch}");
            assert_eq!(std::fs::read_to_string(&project).unwrap(), "{}");
            call(json!({ "accept": ["rules", "no_check"] })).unwrap_or_else(|error| panic!("{surface}: {error}"));
            assert_ne!(std::fs::read_to_string(&project).unwrap(), "{}", "{surface}: an accepted save writes");
            drop(session);
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

}
