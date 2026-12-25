use kelvin_engine::core::{FileArg, find_route_step, find_vcs_command};
use kelvin_plugins::{Operation, Route, operation, route_of};
use serde_json::{Value, json};

use super::{Answer, Inner, as_json, script_of, with_json, with_why};
use crate::attach::tool_name;
use crate::cli::bounded::NAME as JOB;
use crate::dsn_file;

pub(super) mod exports;
mod files;

pub struct Outcome {
    pub answer: Answer,
    pub stopped: Option<String>,
}

pub enum Ran {
    Pure(Answer),
    Mixed(Outcome),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Script,
    Edit,
    Query,
    Vcs,
    Project,
    Job,
    Dsn,
}

fn reads_given(op: &Operation, args: &Value) -> bool {
    op.args.iter().filter(|def| def.file == Some(FileArg::Reads)).any(|def| match args.get(def.name) {
        None | Some(Value::Null) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(_) => true,
    })
}

fn kind_of(step: &Value) -> Kind {
    let Some(name) = step["command"].as_str() else { return Kind::Script };
    if name == JOB {
        return Kind::Job;
    }
    if dsn_file::names_file(name, &step["args"]) {
        return Kind::Dsn;
    }
    match route_of(name) {
        Route::Interactive => Kind::Edit,
        Route::Project => Kind::Project,
        Route::Step { .. } => {
            if find_vcs_command(name).is_some() {
                Kind::Vcs
            } else if operation(name).is_some_and(|op| op.command) {
                Kind::Edit
            } else {
                Kind::Query
            }
        }
        Route::Script => match operation(name) {
            Some(op) if !op.command => Kind::Query,
            Some(op) if reads_given(&op, &step["args"]) => Kind::Edit,
            _ => Kind::Script,
        },
    }
}

fn command_of(step: &Value) -> String {
    step["command"].as_str().unwrap_or_default().to_owned()
}

fn args_of(step: &Value) -> Value {
    step["args"].as_object().cloned().map(Value::Object).unwrap_or_else(|| json!({}))
}

const RESULT_CAP: usize = 6_144;

fn capped(value: Value) -> Value {
    let text = serde_json::to_string(&value).unwrap_or_default();
    if text.len() <= RESULT_CAP {
        return value;
    }
    let end = text.floor_char_boundary(RESULT_CAP);
    json!({ "truncated": true, "bytes": text.len(), "preview": &text[..end] })
}

fn cap_text(text: &str) -> String {
    if text.len() <= RESULT_CAP { text.to_owned() } else { format!("{}\u{2026}", &text[..text.floor_char_boundary(RESULT_CAP)]) }
}

const PROBLEMS_SHOWN: usize = 8;

pub(super) fn check_plan(plan: &[Value]) -> Result<(), String> {
    let mut problems = Vec::new();
    for (at, step) in plan.iter().enumerate() {
        let name = step["command"].as_str().filter(|name| !name.is_empty());
        let target = name.map_or_else(|| format!("plan[{at}]"), |name| format!("plan[{at}] {name}"));
        let mut problem = |cause: String| problems.push(json!({ "target": target, "cause": cause }));
        match name {
            None => problem("command is the name of a command, as text".to_owned()),
            Some(JOB) if plan[..at].iter().any(|earlier| matches!(kind_of(earlier), Kind::Script | Kind::Edit)) => problem("job.run reads the saved files, so it cannot follow a design step in one plan. Send the edit as code or setup with save: true and only job.run steps in plan".to_owned()),
            Some(JOB) => {}
            Some(name) if !matches!(route_of(name), Route::Project) && operation(name).is_none() && find_route_step(name).is_some() => problem(format!("an interactive routing step, not a plan command. Its tool is {} in `kelvin mcp --full-tools` (stdio; an attached app does not serve it). In do, route with board.route {{from, to, net}} or board.autoroute", tool_name(name))),
            Some(name) if !matches!(route_of(name), Route::Project) && operation(name).is_none() => problem(format!("no command or query has this name.{}", kelvin_engine::core::instead_of(name))),
            Some(_) => {}
        }
        if step.get("args").is_some_and(|args| !args.is_object()) {
            problem("args is an object".to_owned());
        }
        for key in step.as_object().into_iter().flat_map(|map| map.keys()).filter(|key| !matches!(key.as_str(), "command" | "args")) {
            problem(format!("unknown key {key}; a step takes command and args"));
        }
    }
    let Some(first) = problems.first() else { return Ok(()) };
    Err(json!({
        "error": "bad plan", "target": first["target"], "cause": first["cause"], "hint": "no step ran; fix every problem and send the plan again. search finds command names",
        "changed": "nothing", "total": problems.len(), "problems": &problems[..problems.len().min(PROBLEMS_SHOWN)]
    })
    .to_string())
}

fn span(first: usize, last: usize) -> String {
    if first == last { format!("step {first}") } else { format!("steps {first}-{last}") }
}

fn stop_text(at: &str, group_start: usize, rolled_back: Option<String>, preview: bool) -> String {
    if preview {
        return format!("stopped {at}; this was a preview, so nothing changed");
    }
    let rolled = rolled_back.map(|steps| format!("; {steps} rolled back with it")).unwrap_or_default();
    if group_start == 1 {
        return format!("stopped {at}{rolled}; no earlier step stays and later steps did not run");
    }
    let before = if rolled.is_empty() { "it".to_owned() } else { format!("step {group_start}") };
    format!("stopped {at}{rolled}; steps before {before} ran and stay (undo takes back the design steps; files are not taken back); later steps did not run")
}

fn script_error(error: &str, start: usize, len: usize) -> (Option<usize>, String) {
    let Ok(Value::Object(mut map)) = serde_json::from_str(error) else { return ((len == 1).then_some(0), error.to_owned()) };
    map.remove("changed");
    let named = map.get("target").and_then(Value::as_str).and_then(|target| {
        let (index, rest) = target.strip_prefix("plan[")?.split_once(']')?;
        let offset = index.parse::<usize>().ok().filter(|offset| *offset < len)?;
        Some((offset, format!("plan[{}]{rest}", start + offset)))
    });
    let offset = named.map(|(offset, target)| {
        map.insert("target".into(), json!(target));
        offset
    });
    (offset.or_else(|| (len == 1).then_some(0)), Value::Object(map).to_string())
}

fn writes_outside(kind: Kind, step: &Value) -> bool {
    match kind {
        Kind::Vcs | Kind::Job | Kind::Dsn => true,
        Kind::Project => !matches!(command_of(step).as_str(), "project.templates" | "project.tree" | "project.recent" | "project.import_board_layers"),
        Kind::Edit => matches!(route_of(&command_of(step)), Route::Step { .. }) || files::stages(&command_of(step)),
        Kind::Script | Kind::Query => false,
    }
}

fn ok_entry(n: usize, step: &Value, result: Value) -> Value {
    json!({ "n": n, "command": command_of(step), "ok": true, "result": capped(result) })
}

fn err_entry(n: usize, step: &Value, error: &str) -> Value {
    json!({ "n": n, "command": command_of(step), "ok": false, "error": cap_text(error) })
}

fn untaken_entry(n: usize, step: &Value, why: &str) -> Value {
    let mut entry = json!({ "n": n, "command": command_of(step), "ok": false });
    entry[why] = json!(true);
    entry
}

fn add_path(path: &str, files: &mut Vec<Value>, seen: &mut Vec<String>) {
    if path.is_empty() || seen.iter().any(|known| known == path) {
        return;
    }
    let metadata = std::fs::metadata(path).ok();
    if metadata.as_ref().is_some_and(|data| data.is_dir()) {
        return;
    }
    seen.push(path.to_owned());
    files.push(json!({ "path": path, "bytes": metadata.map_or(0, |data| data.len()) }));
}

fn collect_files(value: &Value, files: &mut Vec<Value>, seen: &mut Vec<String>, depth: usize) {
    if depth > 3 {
        return;
    }
    let Some(map) = value.as_object() else { return };
    for key in ["written", "files"] {
        if let Some(items) = map.get(key).and_then(Value::as_array) {
            for item in items {
                match item {
                    Value::String(path) => add_path(path, files, seen),
                    Value::Object(_) => {
                        if let Some(path) = item["path"].as_str() {
                            add_path(path, files, seen);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for key in ["path", "archive"] {
        if let Some(path) = map.get(key).and_then(Value::as_str) {
            add_path(path, files, seen);
        }
    }
    for key in ["output", "result"] {
        if let Some(inner) = map.get(key) {
            collect_files(inner, files, seen, depth + 1);
        }
    }
}

struct Mixed {
    steps: Vec<Value>,
    applied: bool,
    design_changed: bool,
    changed: u64,
    designed: bool,
    output: Vec<Value>,
    reports: Vec<Value>,
    autoroute: Vec<Value>,
    left_undone: u64,
    png_base64: Vec<String>,
    files: Vec<Value>,
    seen: Vec<String>,
    outside: bool,
    designed_parts: Vec<String>,
    files_kept: Vec<String>,
    files_doubtful: Vec<String>,
    group_error: Option<Value>,
    stopped: Option<String>,
}

impl Mixed {
    fn merge(&mut self, value: &Value, png_base64: Vec<String>) {
        self.png_base64.extend(png_base64);
        if let Some(changed) = value["changed"].as_u64() {
            self.designed = true;
            self.changed += changed;
        }
        if let Some(output) = value["output"].as_array() {
            self.output.extend(output.iter().cloned());
        }
        if let Some(reports) = value["reports"].as_array() {
            self.reports.extend(reports.iter().cloned());
        }
        match &value["autoroute"] {
            Value::Null => {}
            Value::Array(runs) => self.autoroute.extend(runs.iter().cloned()),
            run => self.autoroute.push(run.clone()),
        }
        if let Some(left) = value["left_undone"].as_u64() {
            self.left_undone += left;
        }
    }

    fn edit_done(&mut self, n: usize, step: &Value, value: Value, preview: bool) {
        let name = command_of(step);
        self.designed = true;
        self.applied |= value["applied"] == true;
        self.design_changed |= value["applied"] == true && !files::only_files(&name);
        if files::moved_design(&name, &value) {
            self.designed_parts.push(format!("step {n}"));
        }
        for path in files::written(&value) {
            add_path(path, &mut self.files, &mut self.seen);
        }
        let mut entry = ok_entry(n, step, value);
        if files::stages(&name) {
            entry["undo"] = json!(files::done_note(&name, preview));
            if !preview {
                self.files_kept.push(format!("step {n} ({name})"));
            }
        }
        self.steps.push(entry);
    }

    fn export_done(&mut self, n: usize, step: &Value, value: Value, preview: bool) {
        let name = command_of(step);
        let mut entry = ok_entry(n, step, value);
        entry["undo"] = json!(files::done_note(&name, preview));
        if !preview {
            self.files_kept.push(format!("step {n} ({name})"));
        }
        self.steps.push(entry);
    }

    fn step_failed(&mut self, n: usize, step: &Value, error: &str, preview: bool) {
        let name = command_of(step);
        let entry = if preview || !files::stages(&name) && kind_of(step) != Kind::Dsn {
            err_entry(n, step, error)
        } else {
            let (error, doubtful) = files::failed_error(error);
            let mut entry = err_entry(n, step, &error);
            if doubtful {
                entry["files"] = json!(files::failed_note(&name));
                self.files_doubtful.push(format!("step {n} ({name})"));
            }
            entry
        };
        self.steps.push(entry);
        self.stopped = Some(stop_text(&format!("at step {n}"), n, None, preview));
    }

    fn fail_group(&mut self, start: usize, group: &[Value], error: &str, preview: bool) {
        let first = start + 1;
        let last = start + group.len();
        let (failed, error) = script_error(error, start, group.len());
        for (offset, step) in group.iter().enumerate() {
            let n = first + offset;
            self.steps.push(match failed {
                Some(at) if offset == at => err_entry(n, step, &error),
                Some(at) if offset > at => untaken_entry(n, step, "skipped"),
                _ => untaken_entry(n, step, "rolled_back"),
            });
        }
        let (at, rolled_back) = match failed {
            Some(offset) => (format!("at step {}", first + offset), (offset > 0).then(|| format!("{} {}", span(first, first + offset - 1), if offset == 1 { "was" } else { "were" }))),
            None => {
                self.group_error = Some(json!({ "steps": format!("{first}-{last}"), "error": cap_text(&error) }));
                (format!("in {}", span(first, last)), None)
            }
        };
        self.stopped = Some(stop_text(&at, first, rolled_back, preview));
    }
}

fn group_result(value: &Value, at: usize) -> Value {
    value["output"].as_array().and_then(|output| output.iter().find(|entry| entry["step"].as_u64() == Some(at as u64)).and_then(|entry| entry.get("output").cloned())).unwrap_or_else(|| json!(true))
}

fn call_step<S>(state: &mut S, inner: Inner<S>, kind: Kind, step: &Value, preview: bool, why: &Option<String>) -> Result<(Value, Vec<String>), String> {
    let name = command_of(step);
    let answer = match kind {
        Kind::Edit => inner(state, "edit", with_why(with_json(json!({ "calls": [step.clone()], "preview": preview })), why))?,
        Kind::Dsn if !preview => inner(state, "query", with_why(with_json(dsn_call(step, dsn_file::NEW)), why))?,
        Kind::Query | Kind::Dsn => inner(state, "query", with_why(with_json(json!({ "name": name, "args": args_of(step) })), why))?,
        Kind::Vcs | Kind::Project => {
            if preview {
                return Err(format!("preview changes nothing: step {name} was not run"));
            }
            let tool = if kind == Kind::Vcs { "vcs" } else { "project" };
            inner(state, tool, with_why(with_json(json!({ "name": name, "args": args_of(step) })), why))?
        }
        Kind::Job => inner(state, "query", with_why(with_json(job_call(step, preview)), why))?,
        Kind::Script => unreachable!("script steps run as a group"),
    };
    let png_base64 = answer.png_base64.clone();
    Ok((as_json(answer)?, png_base64))
}

fn job_call(step: &Value, check: bool) -> Value {
    json!({ "name": JOB, "args": args_of(step), "check": check })
}

fn check_jobs<S>(state: &mut S, inner: Inner<S>, plan: &[Value], kinds: &[Kind], why: &Option<String>) -> Result<(), String> {
    for (at, step) in plan.iter().enumerate().filter(|(at, _)| kinds[*at] == Kind::Job) {
        inner(state, "query", with_why(with_json(job_call(step, true)), why)).map_err(|error| refused_job(at, &error))?;
    }
    Ok(())
}

fn dsn_call(step: &Value, write: &str) -> Value {
    json!({ "name": dsn_file::NAME, "args": args_of(step), "write": write })
}

fn check_dsn<S>(state: &mut S, inner: Inner<S>, plan: &[Value], kinds: &[Kind], why: &Option<String>) -> Result<(), String> {
    for (at, step) in plan.iter().enumerate().filter(|(at, _)| kinds[*at] == Kind::Dsn) {
        inner(state, "query", with_why(with_json(dsn_call(step, dsn_file::CHECK)), why)).map_err(|error| refused_export(at, dsn_file::NAME, &error))?;
    }
    Ok(())
}

fn refused_job(at: usize, cause: &str) -> String {
    refused_export(at, JOB, cause)
}

fn refused_export(at: usize, name: &str, cause: &str) -> String {
    json!({ "error": "refused", "target": format!("plan[{at}] {name}"), "cause": cap_text(cause), "hint": "no step ran", "changed": "nothing" }).to_string()
}

pub fn run_plan<S>(state: &mut S, inner: Inner<S>, plan: &[Value], preview: bool, why: &Option<String>) -> Result<Ran, String> {
    let kinds: Vec<Kind> = plan.iter().map(kind_of).collect();
    if kinds.iter().all(|kind| *kind == Kind::Script) {
        return Ok(Ran::Pure(inner(state, "execute", with_why(with_json(json!({ "code": script_of(plan)?, "preview": preview })), why))?));
    }
    check_jobs(state, inner, plan, &kinds, why)?;
    if !preview {
        check_dsn(state, inner, plan, &kinds, why)?;
    }
    let mut mixed = Mixed { steps: Vec::new(), applied: false, design_changed: false, changed: 0, designed: false, output: Vec::new(), reports: Vec::new(), autoroute: Vec::new(), left_undone: 0, png_base64: Vec::new(), files: Vec::new(), seen: Vec::new(), outside: false, designed_parts: Vec::new(), files_kept: Vec::new(), files_doubtful: Vec::new(), group_error: None, stopped: None };
    let mut at = 0;
    while at < plan.len() && mixed.stopped.is_none() {
        if kinds[at] == Kind::Script {
            let start = at;
            while at < plan.len() && kinds[at] == Kind::Script {
                at += 1;
            }
            let group = &plan[start..at];
            match inner(state, "execute", with_why(with_json(json!({ "code": script_of(group)?, "preview": preview })), why)) {
                Ok(answer) => {
                    let png_base64 = answer.png_base64.clone();
                    let value = as_json(answer)?;
                    mixed.merge(&value, png_base64);
                    if let Some(files) = value.get("files") {
                        collect_files(&json!({ "files": files }), &mut mixed.files, &mut mixed.seen, 0);
                    }
                    if value["applied"] == true {
                        mixed.applied = true;
                        mixed.design_changed = true;
                        mixed.designed_parts.push(span(start + 1, at));
                    }
                    for (offset, step) in group.iter().enumerate() {
                        let result = group_result(&value, offset);
                        mixed.steps.push(ok_entry(start + offset + 1, step, result));
                    }
                }
                Err(error) => mixed.fail_group(start, group, &error, preview),
            }
        } else {
            let step = &plan[at];
            let dispatched = !preview && writes_outside(kinds[at], step);
            mixed.outside |= dispatched;
            match call_step(state, inner, kinds[at], step, preview, why) {
                Ok((value, png_base64)) => {
                    if matches!(kinds[at], Kind::Edit | Kind::Job) || matches!(kinds[at], Kind::Project | Kind::Dsn) && dispatched {
                        collect_files(&value, &mut mixed.files, &mut mixed.seen, 0);
                    }
                    mixed.merge(&value, png_base64);
                    if kinds[at] == Kind::Edit {
                        mixed.edit_done(at + 1, step, value, preview);
                    } else if matches!(kinds[at], Kind::Job | Kind::Dsn) {
                        mixed.export_done(at + 1, step, value, preview);
                    } else {
                        mixed.applied |= value["applied"] == true;
                        mixed.design_changed |= value["applied"] == true;
                        mixed.steps.push(ok_entry(at + 1, step, value));
                    }
                }
                Err(error) => mixed.step_failed(at + 1, step, &error, preview),
            }
            at += 1;
        }
    }
    for (offset, step) in plan.iter().enumerate().skip(mixed.steps.len()) {
        mixed.steps.push(untaken_entry(offset + 1, step, "skipped"));
    }
    let outside = mixed.outside || !preview && !mixed.files.is_empty();
    let mut reply = json!({});
    if outside || mixed.stopped.is_some() {
        reply["effects"] = json!({ "design": if mixed.design_changed && !preview { "changed" } else { "unchanged" }, "files": if outside { "may_have_changed" } else { "unchanged" } });
    }
    if let Some(undo) = files::undo_line(&mixed.files_kept, &mixed.files_doubtful, &mixed.designed_parts) {
        reply["undo"] = json!(undo);
    }
    if let Some(error) = mixed.group_error.take() {
        reply["group_error"] = error;
    }
    if mixed.applied {
        reply["applied"] = json!(true);
    }
    if mixed.designed {
        reply["changed"] = json!(mixed.changed);
    }
    if !mixed.output.is_empty() {
        reply["output"] = json!(mixed.output);
    }
    if !mixed.reports.is_empty() {
        reply["reports"] = json!(mixed.reports);
    }
    match mixed.autoroute.as_slice() {
        [] => {}
        [run] => reply["autoroute"] = run.clone(),
        runs => reply["autoroute"] = json!(runs),
    }
    if mixed.left_undone > 0 {
        reply["left_undone"] = json!(mixed.left_undone);
    }
    reply["steps"] = json!(mixed.steps);
    if !mixed.files.is_empty() {
        reply["files_written"] = json!(mixed.files);
    }
    if let Some(stopped) = &mixed.stopped {
        reply["stopped"] = json!(stopped);
    }
    Ok(Ran::Mixed(Outcome { answer: Answer { text: serde_json::to_string(&reply).unwrap_or_default(), png_base64: mixed.png_base64 }, stopped: mixed.stopped }))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Failing = Option<&'static str>;

    fn failing(target: &mut Failing, tool: &str, _: Value) -> Result<Answer, String> {
        match tool {
            "execute" => Err(json!({ "error": "command failed", "target": target.unwrap_or("script"), "cause": "no item", "changed": "nothing" }).to_string()),
            _ => Ok(Answer { text: "{}".to_owned(), png_base64: Vec::new() }),
        }
    }

    fn reply_of(mut target: Failing, plan: &[Value]) -> Value {
        let Ok(Ran::Mixed(outcome)) = run_plan(&mut target, failing, plan, false, &None) else { panic!("a mixed plan") };
        serde_json::from_str(&outcome.answer.text).unwrap()
    }

    #[test]
    fn a_failed_script_group_blames_one_step_and_says_what_stays() {
        let step = |command: &str| json!({ "command": command });
        let plan = [step("project.templates"), step("item.move"), step("item.move"), step("item.set"), step("board.autoroute_failed")];
        let reply = reply_of(Some("plan[1] item.move"), &plan);
        let states: Vec<_> = reply["steps"].as_array().unwrap().iter().map(|entry| ["rolled_back", "error", "skipped"].into_iter().find(|key| !entry[key].is_null()).unwrap_or("ok")).collect();
        assert_eq!(states, ["ok", "rolled_back", "error", "skipped", "skipped"], "{reply}");
        let error = reply["steps"][2]["error"].as_str().unwrap();
        assert!(error.contains("plan[2] item.move") && !error.contains("nothing"), "{error}");
        assert!(reply["stopped"].as_str().unwrap().starts_with("stopped at step 3; step 2 was rolled back with it; steps before step 2 ran and stay"), "{reply}");
        assert_eq!(reply["effects"], json!({ "design": "unchanged", "files": "unchanged" }));
    }

    fn editing(failure: &mut Failing, tool: &str, args: Value) -> Result<Answer, String> {
        let command = args["calls"][0]["command"].as_str().unwrap_or_default();
        let text = match tool {
            "execute" => json!({ "applied": true, "changed": 1 }),
            "edit" if failure.is_some() => return Err(json!({ "error": "refused", "cause": failure, "hint": "nothing changed; fix the call and send the batch again", "reason": "refused", "effects": { "memory": "unchanged", "disk": "unchanged" } }).to_string()),
            "edit" if command == "part.import" => json!({ "applied": true, "added": 0, "changed": 0, "removed": 0, "output": [{ "written": ["/p/libs/kelvin-parts.kicad_sym"] }] }),
            "edit" => json!({ "applied": true, "added": 0, "changed": 0, "removed": 0, "output": [{ "written": ["a.kicad_pro", "a.kicad_prl"] }] }),
            _ => panic!("{tool} ran"),
        };
        Ok(Answer { text: text.to_string(), png_base64: Vec::new() })
    }

    fn edited(mut failure: Failing, plan: &[Value], preview: bool) -> Value {
        let Ok(Ran::Mixed(outcome)) = run_plan(&mut failure, editing, plan, preview, &None) else { panic!("a mixed plan") };
        serde_json::from_str(&outcome.answer.text).unwrap()
    }

    #[test]
    fn a_file_step_in_a_plan_says_its_files_stay_and_which_steps_undo_takes_back() {
        let step = |command: &str| json!({ "command": command });
        let plan = [step("item.move"), step("part.import"), step("item.set")];
        let reply = edited(None, &plan, false);
        assert!(reply["steps"][1]["undo"].as_str().unwrap().contains("added no undo step"), "{reply}");
        assert!(reply["steps"][0]["undo"].is_null(), "{reply}");
        let said = reply["undo"].as_str().unwrap();
        assert!(said.contains("files of step 2 (part.import)") && said.ends_with("latest first: step 3, then step 1"), "{said}");
        assert_eq!(reply["files_written"][0]["path"], "/p/libs/kelvin-parts.kicad_sym", "{reply}");
    }

    #[test]
    fn a_failed_file_step_does_not_claim_the_disk_is_untouched() {
        let reply = edited(Some("a.kicad_prl: denied"), &[json!({ "command": "project.create" })], false);
        let error = reply["steps"][0]["error"].as_str().unwrap();
        assert!(!error.contains("nothing changed") && error.contains("\"disk\":\"unknown\""), "{error}");
        assert!(reply["steps"][0]["files"].as_str().unwrap().contains(".kicad_pro is written before"), "{reply}");
        assert!(reply["undo"].as_str().unwrap().contains("step 1 (project.create) failed and may have left files"), "{reply}");
    }

    type Calls = (bool, Vec<(String, Value)>);

    fn exporting((deny, calls): &mut Calls, tool: &str, args: Value) -> Result<Answer, String> {
        calls.push((tool.to_owned(), args.clone()));
        if args["name"] != JOB {
            return Ok(Answer { text: "{}".to_owned(), png_base64: Vec::new() });
        }
        if *deny {
            return Err("needs level project".to_owned());
        }
        let text = if args["check"] == true { json!({ "would_write": ["/p/out/t.d356"] }) } else { json!({ "written": [{ "path": "/p/out/t.d356" }] }) };
        Ok(Answer { text: text.to_string(), png_base64: Vec::new() })
    }

    fn job_plan() -> [Value; 2] {
        [json!({ "command": "board.autoroute_failed" }), json!({ "command": JOB, "args": { "argv": [] } })]
    }

    #[test]
    fn a_job_step_that_would_be_refused_stops_the_plan_before_any_step_runs() {
        let mut state: Calls = (true, Vec::new());
        let Err(error) = run_plan(&mut state, exporting, &job_plan(), false, &None) else { panic!("refused") };
        assert!(error.contains("plan[1] job.run") && error.contains("no step ran"), "{error}");
        assert_eq!(state.1.len(), 1, "{:?}", state.1);
        assert_eq!(state.1[0].1["check"], true);
    }

    #[test]
    fn a_job_cannot_follow_a_design_step_that_it_would_not_see() {
        let job = json!({ "command": JOB });
        let edit = json!({ "command": "item.move" });
        let error = check_plan(&[edit.clone(), job.clone()]).unwrap_err();
        assert!(error.contains("plan[1] job.run") && error.contains("saved files"), "{error}");
        check_plan(&[job, edit]).unwrap();
    }

    #[test]
    fn a_misshapen_later_step_is_refused_before_the_first_one_runs() {
        fn never(_: &mut (), tool: &str, _: Value) -> Result<Answer, String> {
            panic!("{tool} ran")
        }
        let plan = [json!({ "command": "project.templates" }), json!({ "command": "no.such" }), json!({ "command": "item.move", "args": 3, "arg": {} })];
        let Err(error) = super::super::run(&mut (), &mut Default::default(), never, json!({"plan":plan, "checkpoint":"before"})) else { panic!("refused") };
        let error: Value = serde_json::from_str(&error).unwrap();
        assert_eq!((&error["total"], &error["changed"], &error["target"]), (&json!(3), &json!("nothing"), &json!("plan[1] no.such")), "{error}");
    }
}
