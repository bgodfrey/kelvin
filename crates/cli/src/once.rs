use std::io::{IsTerminal, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Duration;

use kelvin_ax::access::{Access, Level, asked_level};
use kelvin_ax::attach::MAX_LINE_BYTES;
use kelvin_ax::{ax, do_tool};
use kelvin_engine::ax::toon;
use serde_json::{Value, json};

use crate::mcp::Recover;
use crate::session::{Session, opened_by};
use crate::surface::do_once;

pub const USAGE: &str = "usage: kelvin do PROJECT CODE [--save [--keep-draft]] [--json] [--level LEVEL] [--discard-draft] [--keep-stopped]

Runs one JavaScript script on one project, for agents without MCP. The script is the body of a function: return the result, and call kelvin.* as in kelvin mcp's do tool (kelvin ax search QUERY finds the names).
  PROJECT         a .kicad_pro, .kicad_pcb or .kicad_sch file, its name without extension, or a folder holding one design; only this path is opened, nothing is created, and a path outside its folder needs level all.
  CODE            the script, or - to read it from standard input (at most 4194304 bytes, as in kelvin mcp)
  --save          run for real and write the project through the checked save, as do {save: true} does; without it the script is a preview, its edits are shown and rolled back, and nothing is written
  --keep-draft    with --save, keep board and schematic edits for recovery if checks block the save. Inspect them in kelvin mcp with do {recover: 'load'}. The command still exits 3.
  --json          print one JSON object: ok, exit, mode, level, saved, dropped_unsaved_edits, draft_kept (with --keep-draft), discarded_draft (only when --discard-draft dropped one) and the reply or error
  --level LEVEL   read, design, project or all; the stricter of --level and KELVIN_LEVEL wins, and the project's own pin can only lower it (default project)
  --keep-stopped  with --save, keep checked partial routes after a timeout. Cancellation and new errors still prevent saving.
  --discard-draft drop the unsaved work that an earlier session left (it blocks --save) and read the files from disk, as open {discard: true} does in kelvin mcp; it needs level design or higher and does nothing when there is no draft
A script runs at most 120 seconds. A save that the checks hold back (new errors, changed rules, unchecked files) is refused, and kelvin do has no accept or expected_rules: use kelvin mcp for that.
Exit codes: 0 done, 1 failed, 2 bad command line, 3 --save did not save. By default, unsaved design edits are dropped. Direct file outputs such as registered libraries can survive a refused save. Check the files in the reply. Result IDs and jobs expire when the command ends.";

const FAILED: i32 = 1;
const USAGE_ERROR: i32 = 2;
const NOT_SAVED: i32 = 3;

struct Request {
    project: String,
    code: String,
    save: bool,
    json: bool,
    discard_draft: bool,
    keep_draft: bool,
    keep_stopped: bool,
    level: Option<Level>,
}

struct Done {
    exit: i32,
    level: Level,
    reply: Result<Value, String>,
    saved: bool,
    dropped: bool,
    draft_kept: bool,
    discarded_draft: bool,
    draft: Option<String>,
    stopped: Option<&'static str>,
}

impl Done {
    fn failed(level: Level, message: String) -> Done {
        Done { exit: FAILED, level, reply: Err(message), saved: false, dropped: false, draft_kept: false, discarded_draft: false, draft: None, stopped: None }
    }
}

fn parse(args: &[String], variable: Option<&str>) -> Result<Request, String> {
    let (mut words, mut save, mut json, mut discard_draft, mut flag): (Vec<String>, bool, bool, bool, Option<String>) = (Vec::new(), false, false, false, None);
    let mut keep_draft = false;
    let mut keep_stopped = false;
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        if word == "--" {
            words.extend(rest.by_ref().cloned());
            break;
        } else if word == "--save" {
            save = true;
        } else if word == "--keep-draft" {
            keep_draft = true;
        } else if word == "--json" {
            json = true;
        } else if word == "--discard-draft" {
            discard_draft = true;
        } else if word == "--keep-stopped" {
            keep_stopped = true;
        } else if word == "--level" || word.starts_with("--level=") {
            if flag.is_some() {
                return Err("--level is given twice".to_owned());
            }
            flag = Some(match word.strip_prefix("--level=") {
                Some(value) => value.to_owned(),
                None => rest.next().ok_or("--level needs read, design, project or all")?.clone(),
            });
        } else if word.len() > 1 && word.starts_with('-') {
            return Err(format!("unknown option {word}; to pass a script that starts with - give it after -- or on standard input with -"));
        } else {
            words.push(word.clone());
        }
    }
    let [project, code] = <[String; 2]>::try_from(words).map_err(|words| match words.len() {
        0 => "kelvin do needs PROJECT and CODE".to_owned(),
        1 => "kelvin do needs CODE after PROJECT; pass - to read the script from standard input".to_owned(),
        count => format!("kelvin do takes PROJECT and one CODE argument, not {count} words; quote the script as one argument, or pass - and send it on standard input"),
    })?;
    if project.is_empty() {
        return Err("PROJECT is empty".to_owned());
    }
    if keep_draft && (!save || discard_draft) {
        return Err("--keep-draft requires --save and cannot be combined with --discard-draft".into());
    }
    if keep_stopped && !save {
        return Err("--keep-stopped needs --save".to_owned());
    }
    Ok(Request { project, code, save, json, discard_draft, keep_draft, keep_stopped, level: asked_level(flag.as_deref(), variable)? })
}

fn script(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.len() > MAX_LINE_BYTES {
        return Err(format!("the script is over {MAX_LINE_BYTES} bytes, the most kelvin mcp takes; split the work into smaller scripts"));
    }
    let text = String::from_utf8(bytes).map_err(|_| "the script is not UTF-8")?;
    if text.trim().is_empty() {
        return Err("the script is empty".to_owned());
    }
    Ok(text)
}

fn stdin_script() -> Result<String, String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err("CODE is - but standard input is a terminal; pipe the script in, for example: cat script.js | kelvin do PROJECT -".to_owned());
    }
    let mut bytes = Vec::new();
    stdin.lock().take(MAX_LINE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|error| format!("cannot read the script from standard input: {error}"))?;
    script(bytes)
}

fn say(text: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{text}");
}

fn cause(panic: &(dyn std::any::Any + Send)) -> &str {
    panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or("no message")
}

fn once(request: &Request, code: String) -> Done {
    let asked = Path::new(&request.project);
    if !asked.exists() && ax::design_file(asked).is_none() {
        return Done::failed(request.level.unwrap_or_default(), format!("no project at {}. kelvin do opens an existing project and never creates one; kelvin mcp creates one with do {{path, create: true}}", request.project));
    }
    let mut session = Session::new(None);
    session.access = Access::new(request.level.unwrap_or_default());
    if let Err(message) = opened_by(&mut session, json!({ "path": request.project }), ax::open_for_one_script) {
        return Done::failed(session.access.level(), message);
    }
    let level = session.access.level();
    let mut discarded_draft = false;
    if request.discard_draft {
        if level < Level::Design {
            return Done::failed(level, format!("--discard-draft needs level design or higher, and this run is at level {} (from --level, KELVIN_LEVEL or the project's .kelvin/agent-level)", level.name()));
        }
        if let Some(engine) = &session.engine {
            discarded_draft = session.recovery.keep_current(engine);
        }
    }
    if request.save {
        if level < Level::Design {
            return Done::failed(level, format!("--save needs level design or higher, and this run is at level {} (from --level, KELVIN_LEVEL or the project's .kelvin/agent-level)", level.name()));
        }
        if let Err(why) = session.recovery.before_write() {
            return Done::failed(level, format!("{why} Inspect the draft with kelvin mcp first. Use --discard-draft only if you want to drop it."));
        }
    }
    let mut draft = None;
    if let Some(engine) = &session.engine {
        draft = session.recovery.note(engine);
    }
    let job = Recover::begin_call(&mut session);
    job.bound(Duration::from_secs(do_tool::LIMIT_SECONDS));
    let args = if request.save { json!({ "code": code, "save": true }) } else { json!({ "code": code, "preview": true }) };
    let mut panicked = false;
    let mut reply = match catch_unwind(AssertUnwindSafe(|| do_once(&mut session, args))) {
        Ok(reply) => reply.and_then(|output| serde_json::from_str::<Value>(&output.text).map_err(|error| format!("could not decode the script report ({error}). Check the project files before retrying"))),
        Err(panic) => {
            panicked = true;
            let message = format!("Kelvin failed inside do: {}. The run was abandoned; check the project files before relying on them", cause(panic.as_ref()));
            Recover::recover(&mut session);
            Err(message)
        }
    };
    let stopped = job.stopped_because();
    let mut kept_stopped = false;
    if let Ok(reply) = &mut reply
        && reply["saved"]["no"] == "route_stopped"
    {
        if matches!(stopped, Some("discarded" | "stopped")) {
            reply["saved"] = json!({"no":"route_cancelled", "why":"Routing was cancelled. No edits were saved."});
        } else if request.keep_stopped {
            kept_stopped = save_stopped(&mut session, reply);
        } else {
            reply["saved"]["why"] = json!("The route stopped early. To save what it laid, run the same command with --keep-stopped, or give the route a longer max_seconds.");
            if let Some(fields) = reply.as_object_mut() {
                fields.remove("save_advice");
            }
        }
    }
    let draft_kept = request.keep_draft
        && stopped.is_none()
        && reply.as_ref().is_ok_and(|r| r["persisted"] == false && r["saved"]["no"].is_string())
        && session.keep_draft();
    let mut dropped = panicked;
    if !draft_kept && session.has_unsaved() {
        if let Some(engine) = &session.engine {
            session.recovery.leave(engine);
        }
        dropped = true;
    }
    let saved = reply.as_ref().is_ok_and(|reply| reply["persisted"] == true);
    let exit = match &reply {
        Err(_) => FAILED,
        Ok(_) if request.save && !saved => NOT_SAVED,
        Ok(value) if stopped.is_some() && !kept_stopped || !value["build_failed"].is_null() => FAILED,
        Ok(_) => 0,
    };
    Done { exit, level, reply, saved, dropped, draft_kept, discarded_draft, draft, stopped }
}

fn save_stopped(session: &mut Session, reply: &mut Value) -> bool {
    Recover::begin_call(session).bound(Duration::from_secs(do_tool::LIMIT_SECONDS));
    let save = do_once(session, json!({ "save": true, "accept": ["unconnected"] })).and_then(|output| serde_json::from_str::<Value>(&output.text).map_err(|error| error.to_string()));
    let save = save.unwrap_or_else(|why| json!({ "persisted": false, "blocked": true, "saved": { "failed": why } }));
    if let Some(fields) = reply.as_object_mut() {
        fields.remove("save_advice");
        for key in ["persisted", "blocked", "saved", "verify"] {
            if !save[key].is_null() {
                fields.insert(key.to_owned(), save[key].clone());
            }
        }
    }
    save["persisted"] == true
}

fn report(request: &Request, done: &Done) {
    let mode = if request.save { "save" } else { "preview" };
    if request.json {
        let mut object = json!({ "ok": done.exit == 0, "exit": done.exit, "mode": mode, "level": done.level.name(), "saved": done.saved, "dropped_unsaved_edits": done.dropped });
        if request.keep_draft {
            object["draft_kept"] = json!(done.draft_kept);
        }
        if done.discarded_draft {
            object["discarded_draft"] = json!(true);
        }
        match &done.reply {
            Ok(reply) => object["reply"] = reply.clone(),
            Err(message) => object["error"] = serde_json::from_str::<Value>(message).ok().filter(Value::is_object).unwrap_or_else(|| json!(message)),
        }
        if let Some(note) = &done.draft {
            object["recovery_draft"] = json!(note);
        }
        if let Some(why) = done.stopped {
            object["stopped"] = json!(why);
        }
        say(&object.to_string());
        return;
    }
    match &done.reply {
        Ok(reply) => say(toon::to_string(reply).trim_end()),
        Err(message) => eprintln!("{}", message.trim_end()),
    }
    if done.discarded_draft {
        eprintln!("kelvin do: dropped the draft that an earlier session left; the files on disk are the saved state.");
    }
    if let Some(note) = &done.draft {
        eprintln!("{}", note.trim_end());
    }
    let status = match (&done.reply, request.save, done.saved) {
        (_, true, true) => "saved: the checked save wrote the project.",
        (Err(_), true, _) => "NOT SAVED: the run failed. Unsaved edits were dropped and no draft was kept; check the project files if the message above names a write.",
        (Ok(_), true, false) if done.draft_kept => "NOT SAVED. Kelvin kept a recovery draft. Open the project in kelvin mcp and run do {recover: 'load'} to inspect it.",
        (Ok(reply), true, false) if reply["saved"]["no"] == "route_stopped" => "NOT SAVED: a route stopped before it finished, and what it laid was dropped. Run the same command with --keep-stopped to save it.",
        (Ok(_), true, false) => "NOT SAVED: the checked save refused or failed (see saved above). Unsaved edits were dropped and no draft was kept; fix the cause and run it again.",
        (_, false, _) if done.exit != 0 => "preview failed. No design edits were kept.",
        (_, false, _) => "preview only: nothing was written. Run it again with --save to apply it.",
    };
    eprintln!("kelvin do: {status}");
    if let Some(why) = done.stopped {
        eprintln!("kelvin do: stopped ({why}); the result is incomplete.");
    }
}

pub fn run(args: &[String]) -> i32 {
    let variable = std::env::var("KELVIN_LEVEL").ok().filter(|word| !word.is_empty());
    let request = match parse(args, variable.as_deref()) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("kelvin do: {message}\nusage: kelvin do PROJECT CODE [--save [--keep-draft]] [--json] [--level LEVEL] [--discard-draft] [--keep-stopped]; kelvin do --help explains it");
            return USAGE_ERROR;
        }
    };
    let code = if request.code == "-" { stdin_script() } else { script(request.code.clone().into_bytes()) };
    let code = match code {
        Ok(code) => code,
        Err(message) => {
            eprintln!("kelvin do: {message}");
            return USAGE_ERROR;
        }
    };
    let done = once(&request, code);
    report(&request, &done);
    done.exit
}
