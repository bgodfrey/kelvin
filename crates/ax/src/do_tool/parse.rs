use serde_json::{Map, Value};

use crate::do_keys::{kept_id, key_of};

use super::{Action, Held, Undo, long};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Verify {
    All,
    Drc,
    Erc,
    Off,
}

pub(super) struct Request {
    pub(super) action: Option<Action>,
    pub(super) projection: Option<crate::do_keys::Selection>,
    pub(super) checkpoint: Option<String>,
    pub(super) preview: bool,
    pub(super) verify: Verify,
    pub(super) save: bool,
    pub(super) accept: Vec<String>,
    pub(super) key: Option<String>,
    pub(super) why: Option<String>,
    pub(super) exports: Vec<Value>,
    pub(super) if_revision: Option<u64>,
}

const TAKES: [&str; 27] = ["setup", "code", "dsl", "plan", "plugin", "undo", "checkpoint", "preview", "verify", "save", "accept", "key", "limit", "wait", "job", "from", "stop", "discard", "why", "expected_rules", "deliver", "select", "snapshot", "drop_copper", "replace_missing", "look", "if_revision"];

pub const WHY_MAX: usize = 80;

fn flag(given: &Map<String, Value>, name: &str) -> Result<bool, String> {
    match given.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(other) => Err(format!("do: {name} takes true or false, not {other}")),
    }
}

pub fn settle(args: &mut Value) -> Result<(), String> {
    let Some(given) = args.as_object_mut() else { return Ok(()) };
    for name in ["plan", "setup", "deliver", "plugin", "accept"] {
        let parsed = given.get(name).and_then(Value::as_str).map(str::trim).filter(|text| text.starts_with(['{', '['])).and_then(|text| serde_json::from_str(text).ok());
        if let Some(value) = parsed {
            given.insert(name.to_owned(), value);
        }
    }
    given.retain(|name, value| !(matches!(name.as_str(), "setup" | "plan" | "plugin") && (value.as_object().is_some_and(Map::is_empty) || value.as_array().is_some_and(Vec::is_empty))) && !(matches!(name.as_str(), "code" | "dsl" | "undo" | "checkpoint") && value.as_str().is_some_and(|text| text.trim().is_empty())));
    if given.get("undo") == Some(&Value::Bool(true)) {
        given.insert("undo".to_owned(), "undo".into());
    }
    for name in ["save", "preview", "wait", "stop", "discard", "look", "create", "replace_missing", "drop_copper"] {
        if let Some(value) = given.get_mut(name) && let Some(flag) = value.as_str().and_then(|text| text.trim().parse::<bool>().ok()) {
            *value = Value::Bool(flag);
        }
    }
    let folder = match given.get("deliver") {
        Some(Value::Bool(true)) => Some("fab".to_owned()),
        Some(Value::String(folder)) if !folder.trim().is_empty() => Some(folder.trim().to_owned()),
        _ => None,
    };
    if let Some(folder) = folder {
        given.insert("deliver".to_owned(), serde_json::json!({ "folder": folder }));
    }
    if given.get("deliver") == Some(&Value::Bool(false)) {
        given.remove("deliver");
    }
    let publishes = given.get("deliver").is_some_and(|deliver| deliver.is_object() && deliver["expected_digest"].is_null());
    let approves = given.get("expected_rules").is_some_and(|rules| !rules.is_null());
    if (publishes || approves) && given.get("save").is_none_or(Value::is_null) && given.get("preview") != Some(&Value::Bool(true)) {
        given.insert("save".to_owned(), Value::Bool(true));
    }
    if let (Some(code), Some(lines)) = (given.get("code").and_then(Value::as_str), given.get("dsl").and_then(Value::as_str)) {
        let both = format!("const script = (() => {{{code}\n}})(); const layout = (() => {{{}\n}})(); return {{ script, layout }};", super::dsl::compile(lines)?);
        given.insert("code".to_owned(), both.into());
        given.remove("dsl");
    }
    Ok(())
}

pub fn renamed_flag(args: &Value, name: &str, old: &str) -> Result<(bool, Option<String>), String> {
    let Some(given) = args.as_object() else { return Ok((false, None)) };
    let present = |key: &str| given.get(key).is_some_and(|value| !value.is_null());
    let (new, was) = (flag(given, name)?, flag(given, old)?);
    if present(name) && present(old) && new != was {
        return Err(format!("do: {old} is the old name of {name} and the two disagree; pass only {name}"));
    }
    Ok((new || was, present(old).then(|| format!("note: {old} is deprecated and will be removed after one release; use {name}"))))
}

pub fn refuse_misplaced_flags(args: &Value) -> Result<(), String> {
    let set = |name: &str| !matches!(args[name], Value::Null | Value::Bool(false));
    if set("stop") {
        return Err("do: stop needs a running job id. Nothing was stopped.".into());
    }
    if set("replace_missing") {
        return Err("do: replace_missing goes with create: true; nothing was done".into());
    }
    if set("drop_copper") {
        return Err("do: drop_copper goes with job and stop: true while that job runs; nothing was done".into());
    }
    if set("discard") {
        return Err("do: discard does nothing here; nothing was done. To abandon unsaved edits call the open tool with path and discard: true. To drop the router's copper pass drop_copper with job and stop: true. To replace a deleted project pass replace_missing with create: true".into());
    }
    Ok(())
}

fn kept_request(given: &Map<String, Value>) -> Result<Request, String> {
    let Some(job) = given.get("job").filter(|job| !job.is_null()) else {
        return Err("do: from goes with job: \"r1\"".to_owned());
    };
    let Some(id) = job.as_str() else { return Err(format!("do: job is a job id, not {job}")) };
    if !kept_id(id) {
        return Err(format!("do: no job {id} here; a job is polled on the server that ran it"));
    }
    let extra: Vec<&str> = ["setup", "code", "dsl", "plan", "plugin", "undo", "checkpoint", "save", "stop", "discard", "drop_copper", "replace_missing", "key", "why", "deliver", "expected_rules", "accept", "look", "preview", "if_revision"].into_iter().filter(|name| given.get(*name).is_some_and(|value| !value.is_null())).collect();
    if !extra.is_empty() {
        return Err(format!("do: job {id} reads a kept result; give job with optional from and select, not {}", extra.join(", ")));
    }
    let from = match given.get("from").filter(|value| !value.is_null()) {
        None => 0,
        Some(value) => usize::try_from(value.as_u64().ok_or_else(|| format!("do: from is a whole number, 0 or more, not {value}"))?).map_err(|_| format!("do: from is a whole number, 0 or more, not {value}"))?,
    };
    let select = given.get("select").filter(|v| !v.is_null()).map(crate::do_keys::Selection::parse).transpose()?;
    Ok(Request { projection: None, action: Some(Action::Kept(id.to_owned(), from, select)), checkpoint: None, preview: false, verify: Verify::All, save: false, accept: Vec::new(), key: None, why: None, exports: Vec::new(), if_revision: None })
}

pub(super) fn parse(args: &Value) -> Result<Request, String> {
    parse_request(args, false)
}

pub fn validate_create(args: &Value) -> Result<(Option<String>, bool), String> {
    let request = parse_request(args, true)?;
    if request.preview {
        return Err("do: preview cannot create a project. Open an existing project to preview an edit.".into());
    }
    if matches!(request.action, Some(Action::Kept(..) | Action::Undo(_))) {
        return Err("do: create cannot resume a job or undo an edit".into());
    }
    Ok((request.key, request.action.is_none() && !request.save && request.checkpoint.is_none()))
}

fn parse_request(args: &Value, create: bool) -> Result<Request, String> {
    let Some(given) = args.as_object() else { return Err("do takes an object: {code}, {plan}, {plugin} or {undo}".to_owned()) };
    let unknown: Vec<&str> = given.keys().map(String::as_str).filter(|key| !TAKES.contains(key)).collect();
    if unknown.contains(&"path") {
        return Err(format!("do has no argument path: this server is attached to the app, which holds the design; {} are all it takes", TAKES.join(", ")));
    }
    if !unknown.is_empty() {
        return Err(format!("do has no argument {}; it takes {}", unknown.join(", "), TAKES.join(", ")));
    }
    if !args["snapshot"].is_null()
        && (create || !args["code"].is_string() || !args["snapshot"].as_str().is_some_and(kept_id))
    {
        return Err("do: snapshot takes a result_id with code in the current session. Read params.snapshot in the script.".into());
    }
    if ["job", "from"].iter().any(|name| given.get(*name).is_some_and(|v| !v.is_null())) {
        return kept_request(given);
    }
    refuse_misplaced_flags(args)?;
    let projection = if args["select"].is_null() {
        None
    } else if args["code"].is_string() {
        Some(crate::do_keys::Selection::parse(&args["select"])?)
    } else {
        return Err("do: select needs code or a kept result_id in job.".into());
    };
    long::bounds(given)?;
    if !matches!(args["look"], Value::Null | Value::Bool(_)) && !args["look"].as_str().is_some_and(|s| !s.trim().is_empty()) {
        return Err("do: look takes true for a picture of the live design, or a focus such as \"pcb:U1\" or \"sch:U1\".".into());
    }
    if args["look"].as_str().is_some_and(|s| matches!(s.trim(), "pcb:" | "sch:")) {
        return Err("do: look needs a reference after the editor prefix, such as \"sch:U1\".".into());
    }
    let (preview, save) = (flag(given, "preview")?, flag(given, "save")?);
    super::saving::validate(args, create, preview, save)?;
    let mut named: Vec<&str> = TAKES[..6].iter().copied().filter(|key| given.get(*key).is_some_and(|value| !value.is_null())).collect();
    let exporting = matches!(named.as_slice(), ["setup" | "code", "plan"])
        || named == ["plan"] && save && args["plan"].as_array().is_some_and(|steps| !steps.is_empty() && steps.iter().all(|step| step["command"] == crate::cli::bounded::NAME));
    if !exporting && named.contains(&"plan") && args["expected_rules"].is_string() {
        return Err("do: only job.run exports can accompany a reviewed rule_id in a plan.".into());
    }
    if exporting && save {
        named.pop();
    }
    if named.len() > 1 && named.contains(&"undo") {
        return Err("Nothing ran. To repair the current draft, omit undo and send the edit. To undo a previous edit, send do {undo:\"undo\"} alone after checking which step it will reverse.".into());
    }
    if named.len() > 1 || (!create && named.is_empty() && !save && args["deliver"].is_null() && !given.get("checkpoint").is_some_and(|name| !name.is_null())) {
        return Err(format!("do takes one of code, dsl, plan, setup, plugin or undo{}; got {}. {}", if save { "" } else { ", or save alone" }, if named.is_empty() { "none".to_owned() } else { named.join(" and ") }, if exporting { "job.run exports ride with code or setup only with save: true." } else { "Example: do {code: \"return kelvin.find({kind: 'part', ref: 'R1'})\"}" }));
    }
    let action = match named.first().copied() {
        None => None,
        Some("setup") => {
            if !given["setup"].as_object().is_some_and(|patch| !patch.is_empty()) {
                return Err("do: setup needs a nonempty patch, e.g. {title_block:{revision:'B'}}".into());
            }
            if !args["expected_rules"].is_null() || !args["accept"].is_null() {
                return Err("do: setup checks its own changes. Review a held save separately.".into());
            }
            Some(Action::Setup)
        }
        Some("code") => Some(Action::Code(given["code"].as_str().ok_or("do: code is the text of a function body")?.to_owned())),
        Some("dsl") => Some(Action::Code(super::dsl::compile(given["dsl"].as_str().ok_or("do: dsl is text, one statement per line")?)?)),
        Some("plan") => Some(Action::Plan(given["plan"].as_array().filter(|plan| !plan.is_empty() && plan.iter().all(Value::is_object)).ok_or("do: plan is a list of {command, args}, at least one")?.clone())),
        Some("plugin") => Some(Action::Plugin(given["plugin"].as_object().ok_or("do: plugin is an object such as {action: \"list\"}")?.clone())),
        _ => Some(Action::Undo(match given["undo"].as_str() {
            Some("undo") => Undo::Last,
            Some("redo") => Undo::Redo,
            Some("all") => Undo::All,
            Some(word) if word.strip_prefix("to:").is_some_and(|name| !name.is_empty()) => Undo::To(word["to:".len()..].to_owned()),
            _ => return Err(format!("do: undo takes \"undo\", \"redo\", \"all\" or \"to:NAME\", not {}", given["undo"])),
        })),
    };
    if let Some(Action::Plan(steps)) = &action {
        super::plan::check_plan(steps)?;
    }
    let exports = if exporting { super::plan::exports::parse(&args["plan"])? } else { Vec::new() };
    let checkpoint = match given.get("checkpoint").filter(|value| !value.is_null()) {
        None => None,
        Some(name) => Some(name.as_str().filter(|name| !name.is_empty()).ok_or("do: checkpoint is a name")?.to_owned()),
    };
    match &action {
        Some(Action::Undo(_)) if preview => return Err("do: undo and redo have no preview; do one and take it back with the other".to_owned()),
        Some(Action::Plugin(plugin)) if preview && !matches!(plugin.get("action").and_then(Value::as_str), Some("run" | "list")) => {
            return Err("do: preview goes with plugin action run or list; the other actions write files".to_owned());
        }
        _ => {}
    }
    let verify = match given.get("verify").filter(|value| !value.is_null()).map(|value| value.as_str().ok_or(value)) {
        None => Verify::All,
        Some(Ok("both")) => Verify::All,
        Some(Ok("drc")) => Verify::Drc,
        Some(Ok("erc")) => Verify::Erc,
        Some(Ok("none")) => Verify::Off,
        Some(other) => return Err(format!("do: verify {} is not drc, erc, both or none", other.map_or_else(ToString::to_string, |text| format!("{text:?}")))),
    };
    let accept = match given.get("accept").filter(|value| !value.is_null()) {
        None => Vec::new(),
        Some(value) => value
            .as_array()
            .and_then(|words| words.iter().map(|word| word.as_str().filter(|word| word.strip_prefix(super::saving::ERROR_WORD).is_some_and(|rule| !rule.is_empty()) || Held::ACCEPTED.iter().any(|held| held.accept_word() == Some(*word))).map(str::to_owned)).collect::<Option<Vec<_>>>())
            .ok_or_else(|| format!("do: accept takes a list of any of \"rules\", \"capped\", \"no_check\", \"unconnected\" and \"error:RULE\", not {value}. Fix a new error, or take the edit back with do {{undo: \"undo\"}}. Accept it by its rule only when the person asked for exactly this"))?,
    };
    let key = key_of(given)?;
    let if_revision = match given.get("if_revision").filter(|value| !value.is_null()) {
        None => None,
        Some(value) => Some(value.as_u64().ok_or_else(|| format!("do: if_revision is the revision number the edit rests on, 0 or more, not {value}"))?),
    };
    if if_revision.is_some() && !matches!(action, Some(Action::Code(_) | Action::Plan(_) | Action::Setup | Action::Plugin(_))) {
        return Err("do: if_revision goes with code, dsl, plan, setup or plugin; the edit it guards is what it waits for".into());
    }
    let why = match given.get("why").filter(|value| !value.is_null()) {
        None => None,
        Some(value) => Some(value.as_str().ok_or_else(|| format!("do: why is a short text, not {value}"))?.chars().take(WHY_MAX).collect()),
    };
    Ok(Request { action, projection, checkpoint, preview, verify, save, accept, key, why, exports, if_revision })
}
