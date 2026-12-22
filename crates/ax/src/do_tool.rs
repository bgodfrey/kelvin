use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::ax::toon;
use serde_json::{Map, Value, json};

use crate::ax::{Format, Out, Syntax};
use crate::do_keys::{Keys, take_kept};

mod dsl;
mod feedback;
mod long;
mod oneshot;
mod parse;
mod plan;
mod saving;
mod receipt;
mod revision;
mod setup;
mod text;
mod unsaved;
use feedback::{compact, next_hints, rank};
pub use dsl::LAYOUT_EXAMPLE;
pub use parse::{WHY_MAX, refuse_misplaced_flags, renamed_flag, validate_create};
use parse::{Request, Verify, parse};
use saving::{Held, Holds, gate_holds, refusal};
pub use unsaved::only_the_board_is_unsaved;
use unsaved::unchecked_files;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    pub text: String,
    pub png_base64: Vec<String>,
}

pub fn instructions(attached: bool) -> String {
    format!("{} {}", if attached { text::START_ATTACHED } else { text::START_LOCAL }, text::BODY)
}

const LISTED: usize = 1_000;
const SAME_PLACE_MM: f64 = 1.0;

pub type Inner<S> = fn(&mut S, &str, Value) -> Result<Answer, String>;

#[cfg(test)]
fn said(text: String) -> Answer {
    Answer { text, png_base64: Vec::new() }
}

fn as_json(output: Answer) -> Result<Value, String> {
    serde_json::from_str(&output.text).map_err(|error| format!("a reply that should be JSON is not: {error}"))
}

fn with_json(mut args: Value) -> Value {
    args["format"] = json!("json");
    args
}

fn with_why(mut args: Value, why: &Option<String>) -> Value {
    if let (Some(text), Some(map)) = (why, args.as_object_mut()) {
        map.insert("why".into(), json!(text));
    }
    args
}

fn script_of(plan: &[Value]) -> Result<String, String> {
    let steps = serde_json::to_string(plan).map_err(|error| error.to_string())?;
    Ok(format!(
        "const plan = {steps}; const made = [];\nplan.forEach((step, at) => {{ try {{ const done = kelvin.apply(step); if (done.output !== undefined) made.push({{step: at, command: step.command, output: done.output}}); }} catch (e) {{ if (e && typeof e === 'object') e.target = 'plan[' + at + '] ' + step.command; throw e; }} }});\nreturn made.length ? made : undefined;"
    ))
}

enum Action {
    Setup,
    Code(String),
    Plan(Vec<Value>),
    Plugin(Map<String, Value>),
    Undo(Undo),
    Kept(String, usize, Option<crate::do_keys::Selection>),
}

enum Undo {
    Last,
    Redo,
    All,
    To(String),
}

impl Undo {
    fn args(&self) -> Value {
        match self {
            Undo::Last => json!({ "redo": false }),
            Undo::Redo => json!({ "redo": true }),
            Undo::All => json!({ "all": true }),
            Undo::To(name) => json!({ "to": name }),
        }
    }
}


pub const LIMIT_SECONDS: u64 = 120;

struct Facts {
    stamp: Stamp,
    board: bool,
    schematic: bool,
    unsaved: Vec<String>,
    checked_library_additions: Vec<String>,
}

fn facts_of<S>(state: &mut S, inner: Inner<S>) -> Result<Facts, String> {
    let summary = inner(state, "summary", with_json(json!({}))).and_then(as_json)?;
    let (board, schematic) = (summary.get("board").is_some(), summary.get("schematic").is_some());
    let unknown = !board && !schematic;
    let files = |key: &str| summary[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    Ok(Facts {
        stamp: stamp_of(&summary), board: board || unknown, schematic: schematic || unknown,
        unsaved: files("unsaved"), checked_library_additions: files("checked_library_additions"),
    })
}

fn check<S>(state: &mut S, inner: Inner<S>, erc: bool, saved: bool) -> Result<Value, String> {
    let mut args = json!({ "erc": erc, "per_rule": LISTED, "identities": true });
    if saved {
        args["saved"] = json!(true);
    }
    inner(state, "check", with_json(args)).and_then(as_json)
}

fn breaks_parity(verdict: &Value, unsaved: &[String]) -> bool {
    unsaved.iter().any(|file| file.ends_with(".kicad_pcb")) && verdict["worse"].as_array().into_iter().flatten().any(|row| row["rule"] == "net_conflict")
}

type Counts = BTreeMap<(String, String), (usize, bool, Vec<Value>)>;

fn counts(report: &Value) -> (Counts, [u64; 2]) {
    let mut found = Counts::new();
    for group in report["rules"].as_array().into_iter().flatten() {
        let key = (group["rule"].as_str().unwrap_or_default().to_owned(), group["severity"].as_str().unwrap_or_default().to_owned());
        found.insert(key, (group["count"].as_u64().unwrap_or(0) as usize, group["capped"] == true, group["violations"].as_array().cloned().unwrap_or_default()));
    }
    (found, [report["errors"].as_u64().unwrap_or(0), report["warnings"].as_u64().unwrap_or(0)])
}

struct Spot<'a> {
    sheet: &'a str,
    ids: Vec<&'a str>,
    names: Vec<&'a str>,
    at: Option<(f64, f64)>,
    detail: &'a str,
}

impl<'a> Spot<'a> {
    fn of(value: &'a Value) -> Spot<'a> {
        let mut ids: Vec<&str> = match value["uuids"].as_array() {
            Some(uuids) => uuids.iter().filter_map(Value::as_str).collect(),
            None => value["ids"].as_str().unwrap_or_default().split_whitespace().collect(),
        };
        let mut names: Vec<&str> = value["items"].as_str().unwrap_or_default().split(", ").collect();
        ids.sort_unstable();
        names.sort_unstable();
        Spot { sheet: value["sheet"].as_str().unwrap_or_default(), ids, names, at: value["x"].as_f64().zip(value["y"].as_f64()), detail: value["detail"].as_str().unwrap_or_default() }
    }

    fn same_items(&self, other: &Spot) -> bool {
        !self.ids.is_empty() && self.ids == other.ids
    }

    fn same_names_here(&self, other: &Spot) -> bool {
        self.names == other.names
            && (self.names != [""] || self.detail == other.detail)
            && match (self.at, other.at) {
                (Some((x, y)), Some((u, v))) => (x - u).hypot(y - v) <= SAME_PLACE_MM,
                (None, None) => true,
                _ => false,
            }
    }

    fn renamed(&self, other: &Spot) -> bool {
        self.ids.is_empty() && other.ids.is_empty() && self.at.is_some() && self.at == other.at && self.detail == other.detail
    }
}

fn unmatched<'a>(before: &[Value], after: &'a [Value]) -> (Vec<&'a Value>, usize) {
    let old: Vec<Spot> = before.iter().map(Spot::of).collect();
    let mut taken = vec![false; old.len()];
    let mut open: Vec<(&Value, Spot)> = after.iter().map(|value| (value, Spot::of(value))).collect();
    for same in [Spot::same_items, Spot::same_names_here, Spot::renamed] {
        open.retain(|(_, spot)| {
            let found = (0..old.len()).find(|&at| !taken[at] && old[at].sheet == spot.sheet && same(&old[at], spot));
            if let Some(at) = found {
                taken[at] = true;
            }
            found.is_none()
        });
    }
    (open.into_iter().map(|(value, _)| value).collect(), taken.iter().filter(|taken| !**taken).count())
}

fn delta(before: &Value, after: &Value) -> Value {
    let ((was, [errors_before, warnings_before]), (now, [errors_after, warnings_after])) = (counts(before), counts(after));
    let mut worse = Vec::new();
    let mut better = Vec::new();
    let mut unproven = Vec::new();
    let none = (0, false, Vec::new());
    let keys: BTreeSet<&(String, String)> = was.keys().chain(now.keys()).collect();
    for key in keys {
        let ((old, capped_before, listed_before), (count, capped_after, listed_after)) = (was.get(key).unwrap_or(&none), now.get(key).unwrap_or(&none));
        let complete = !capped_before && !capped_after && listed_before.len() == *old && listed_after.len() == *count;
        let (fresh, gone) = unmatched(listed_before, listed_after);
        let (more, fewer) = if complete { (fresh.len(), gone) } else { (count.saturating_sub(*old), old.saturating_sub(*count)) };
        if !complete && key.1 == "error" && *count > 0 {
            unproven.push(json!(key.0));
        }
        if more > 0 {
            let sample: Vec<Value> = fresh
                .into_iter()
                .take(3)
                .map(|spot| {
                    let mut spot = spot.clone();
                    if let Some(fields) = spot.as_object_mut() {
                        fields.remove("uuids");
                    }
                    spot
                })
                .collect();
            worse.push(json!({ "rule": key.0, "severity": key.1, "more": more, "spots": sample }));
        }
        if fewer > 0 {
            better.push(json!({ "rule": key.0, "severity": key.1, "fewer": fewer }));
        }
    }
    worse.sort_by_key(rank);
    let mut verify = Map::new();
    verify.insert("errors".into(), json!([errors_before, errors_after]));
    verify.insert("warnings".into(), json!([warnings_before, warnings_after]));
    for (name, rows) in [("worse", worse), ("better", better), ("not_countable", unproven)] {
        if !rows.is_empty() {
            verify.insert(name.into(), Value::Array(rows));
        }
    }
    Value::Object(verify)
}

type Stamp = (Option<u64>, Option<String>);

fn stamp_of(report: &Value) -> Stamp {
    (report["revision"].as_u64(), report["project"].as_str().map(str::to_owned))
}

type Encode = fn(&Value) -> String;

pub fn run<S>(state: &mut S, keys: &mut Keys, inner: Inner<S>, args: Value) -> Result<Answer, String> {
    run_request(state, keys, inner, args, true, toon::to_string)
}

pub fn run_for<S>(state: &mut S, keys: &mut Keys, inner: Inner<S>, args: Value, once: bool) -> Result<Answer, String> {
    if once {
        run_request(state, keys, inner, args, false, oneshot::encode)
    } else {
        run(state, keys, inner, args)
    }
}

pub(crate) fn gate_save<S>(state: &mut S, keys: &mut Keys, inner: Inner<S>, expected_rules: Option<Value>, encode: Encode) -> Result<Answer, String> {
    run_request(state, keys, inner, json!({"save": true, "expected_rules": expected_rules}), false, encode)
}

pub fn legacy_save<S>(state: &mut S, keys: &mut Keys, inner: Inner<S>, args: &mut Value) -> Result<Answer, String> {
    let mut check = json!({"save": true});
    if let Some(given) = args.as_object_mut() {
        for key in ["accept", "expected_rules"] {
            if let Some(value) = given.remove(key) {
                check[key] = value;
            }
        }
    }
    run_request(state, keys, inner, check, false, toon::to_string)
}

fn run_request<S>(state: &mut S, keys: &mut Keys, inner: Inner<S>, args: Value, can_read_pages: bool, encode: Encode) -> Result<Answer, String> {
    let Request { action, projection, checkpoint, preview, verify, save, accept, key, why, exports, if_revision } = parse(&args)?;
    revision::guard(state, inner, keys.local, if_revision)?;
    if !preview && let Some(key) = key.as_deref()
        && let Some(answer) = keys.repeated(key, &args, || facts_of(state, inner).map(|facts| facts.stamp))?
    {
        return Ok(answer);
    }
    let reviewed_revision = if args["expected_rules"].is_string() && matches!(action, Some(Action::Code(_))) {
        facts_of(state, inner)?.stamp.0
    } else {
        None
    };
    let snapshot = args["snapshot"].as_str().map(|id| keys.snapshot(id)).transpose()?;
    let limit = args["limit"].as_u64().unwrap_or(LIMIT_SECONDS);
    plan::exports::preflight(state, inner, &exports, &why)?;
    if let Some(name) = &checkpoint {
        let code = format!("kelvin.checkpoint({})", Value::from(name.as_str()));
        inner(state, "execute", with_why(with_json(json!({ "code": code, "preview": false })), &why))?;
    }
    let mut plan_stopped: Option<String> = None;
    let output = match &action {
        None => None,
        Some(Action::Kept(id, from, select)) => Some(Answer { text: serde_json::to_string(&keys.read_kept(id, *from, select.as_ref())?).expect("a page serializes"), png_base64: Vec::new() }),
        Some(Action::Setup) => Some(setup::run(state, inner, &args, keys.local, &why)?),
        Some(Action::Code(code)) => {
            let mut request = json!({"code":code, "preview":preview, "snapshot":snapshot});
            if keys.local { request["keep_build"] = json!(true); }
            Some(inner(state, "execute", with_why(with_json(request), &why))?)
        }
        Some(Action::Plan(plan)) => match plan::run_plan(state, inner, plan, preview, &why)? {
            plan::Ran::Pure(answer) => Some(answer),
            plan::Ran::Mixed(outcome) => {
                plan_stopped = outcome.stopped;
                Some(outcome.answer)
            }
        },
        Some(Action::Plugin(plugin)) => {
            let mut plugin = Value::Object(plugin.clone());
            if preview {
                plugin["preview"] = json!(true);
            }
            Some(inner(state, "plugin", with_why(with_json(plugin), &why))?)
        }
        Some(Action::Undo(undo)) => Some(inner(state, "undo", with_why(with_json(undo.args()), &why))?),
    };
    let mut png_base64 = output.as_ref().map(|output| output.png_base64.clone()).unwrap_or_default();
    let mut reply = match &output {
        None => if checkpoint.is_some() { json!({"checkpoint_created":true}) } else { json!({}) },
        Some(output) => serde_json::from_str(&output.text).ok().filter(Value::is_object).unwrap_or_else(|| json!({ "result": output.text })),
    };
    if let Some(object) = reply.as_object_mut() {
        object.remove("ok");
    }
    let declared = (matches!(action, Some(Action::Setup)) || keys.local && matches!(action, Some(Action::Code(_)))).then(|| reply.as_object_mut()?.remove("declared_rules")).flatten();
    let applied = !preview && (reply["applied"] == true || matches!(action, Some(Action::Undo(_))));
    let checks = !preview && (save || applied && verify != Verify::Off);
    let facts = checks.then(|| facts_of(state, inner));
    let checked = facts.as_ref().and_then(|result| result.as_ref().ok());
    let need_summary = applied && !save || !preview && key.is_some() && save;
    let extra = (need_summary && checked.is_none()).then(|| facts_of(state, inner).ok()).flatten();
    let summary = checked.or(extra.as_ref());
    let unwritten = (applied && !save)
        .then(|| summary.map(|facts| facts.unsaved.clone()).unwrap_or_default())
        .filter(|files| !files.is_empty());
    let mut verified = Map::new();
    let mut holds = Holds::new();
    let mut seen: Vec<Stamp> = Vec::new();
    let mut clean = false;
    let mut rule_diff = None;
    if save && let Some(Ok(facts)) = &facts {
        let mut unchecked = unchecked_files(&facts.unsaved);
        if !facts.checked_library_additions.is_empty() {
            unchecked.retain(|name| !facts.checked_library_additions.iter().any(|checked| checked == name));
            verified.insert("library_additions".to_owned(), json!(facts.checked_library_additions));
        }
        if !unchecked.is_empty() {
            holds.insert(Held::NoCheck, unchecked.into_iter().map(str::to_owned).collect());
        }
    }
    match &facts {
        Some(Err(why)) => {
            keys.last_check = [None, None];
            holds.entry(Held::NotChecked).or_default().push(why.lines().next().unwrap_or_default().to_owned());
        }
        Some(Ok(facts)) if applied || !facts.unsaved.is_empty() => {
            for (name, erc, present, asked) in [("drc", false, facts.board, Verify::Drc), ("erc", true, facts.schematic, Verify::Erc)] {
                let gated = save && present;
                if !gated && (!(verify == asked || (verify == Verify::All && present)) || erc && verify == Verify::All && only_the_board_is_unsaved(&facts.unsaved)) {
                    continue;
                }
                let before = check(state, inner, erc, true).and_then(|report| match report["unread"].as_str() {
                    Some(why) => Err(format!("the saved files could not be read: {why}")),
                    None => Ok(report),
                });
                let verdict = match before.map(|before| (before, check(state, inner, erc, false))) {
                    Ok((before, Ok(after))) => {
                        seen.extend([stamp_of(&before), stamp_of(&after)]);
                        let mut verdict = delta(&before, &after);
                        gate_holds(&mut holds, &before, &after, &verdict);
                        if breaks_parity(&verdict, &facts.unsaved) {
                            holds.entry(Held::Parity).or_default();
                        }
                        if !erc && after["coverage"]["zones"] == "may_be_stale" {
                            let why = "DRC used stale copper. Refill the affected pours with zone.fill_selected or use zone.fill_dirty to include unfilled zones. Resolve any refill warnings before saving.";
                            holds.entry(Held::NotChecked).or_default().push(why.into());
                            verdict["not_checked"] = json!(why);
                        }
                        if let Some(why) = after["not_checked"].as_str() {
                            holds.entry(Held::NotChecked).or_default().push(why.to_owned());
                            verdict["not_checked"] = json!(why);
                        }
                        if let Some(changed) = before["rules_changed"].as_array().filter(|changed| !changed.is_empty()) {
                            let reasons = holds.entry(Held::RulesChanged).or_default();
                            for reason in changed.iter().filter_map(Value::as_str) {
                                if !reasons.iter().any(|known| known == reason) {
                                    reasons.push(reason.to_owned());
                                }
                            }
                            verdict["rules_changed"] = before["rules_changed"].clone();
                            let diff = &before["rule_diff"];
                            if rule_diff.as_ref().is_some_and(|last| last != diff) {
                                holds.entry(Held::Moved).or_default();
                            }
                            rule_diff = Some(diff.clone());
                        }
                        receipt::describe(keys, erc, after, &mut verdict, !save && can_read_pages);
                        if erc && verdict.get("worse").is_some() {
                            verdict["render"] = json!("view: schematic");
                        }
                        verdict
                    }
                    Ok((_, Err(why))) => {
                        keys.last_check[usize::from(erc)] = None;
                        let why = why.lines().next().unwrap_or_default();
                        holds.entry(Held::NotChecked).or_default().push(format!("{name} after the change: {why}"));
                        json!({ "failed_after_the_change": why })
                    }
                    Err(why) => {
                        keys.last_check[usize::from(erc)] = None;
                        let why = why.lines().next().unwrap_or_default();
                        holds.entry(Held::NotChecked).or_default().push(format!("{name}: {why}"));
                        json!({ "skipped": why })
                    }
                };
                verified.insert(name.to_owned(), verdict);
            }
        }
        Some(Ok(_)) => clean = true,
        None => {}
    }
    seen.dedup();
    if save && seen.len() > 1 {
        holds.entry(Held::Moved).or_default();
    }
    let expected = &args["expected_rules"];
    let carried = match (&seen[..], &rule_diff) {
        ([(_, project)], Some(diff)) if reviewed_revision.is_some() => saving::reviewed(keys, expected, reviewed_revision, project, diff),
        _ => false,
    };
    let offer = match (&seen[..], &rule_diff) {
        ([stamp], Some(diff)) if !preview => saving::rule_id(keys, stamp, diff),
        _ => None,
    };
    let exact_setup = applied && save && offer.is_some()
        && declared.as_ref().zip(rule_diff.as_ref()).is_some_and(|(wanted, actual)| saving::matches(wanted, actual));
    let approved = expected.is_null() && exact_setup || carried || match expected.as_str() {
        Some(id) => offer.as_deref() == Some(id),
        None => !expected.is_null() && rule_diff.as_ref().is_some_and(|diff| saving::matches(expected, diff)),
    };
    if !expected.is_null() && !approved {
        holds.entry(Held::RuleMismatch).or_default();
    }
    let blocked = holds.keys().any(|held| {
        !(*held == Held::RulesChanged && approved) && held.accept_word().is_none_or(|word| !accept.iter().any(|accepted| accepted == word))
    });
    if let Some(diff) = rule_diff.filter(Value::is_array) {
        if let Some(id) = &offer {
            reply["rule_id"] = json!(id);
        }
        if exact_setup && !blocked {
            reply["setup_rules"] = json!(diff.as_array().map_or(0, Vec::len));
        } else if can_read_pages && !approved && expected.is_null() && offer.is_some()
            && let [(Some(_), Some(project))] = &seen[..]
            && let Some(id) = keys.repeated_rules(project, &diff)
        {
            reply["rule_diff_unchanged"] = json!({"count":diff.as_array().map_or(0,Vec::len),"read":{"job":id,"from":0}});
        } else if !approved || !expected.is_string() || blocked {
            reply["rule_diff"] = diff;
        }
    }
    if !preview && offer.is_none() && !seen.is_empty() {
        keys.rule_details = None;
    }
    let (saved, save_ok) = if !save {
        (None, false)
    } else if preview {
        (Some(json!({ "no": "a preview changes nothing" })), false)
    } else if reply["build_failed"].is_string() {
        (Some(json!({"no":"build_failed"})), false)
    } else if let Some(stopped) = &plan_stopped {
        (Some(json!({ "no": stopped })), false)
    } else if long::stopped_run(&reply).is_some() {
        (Some(json!({"no":"route_stopped", "why":"The route stopped early. Inspect the checked draft, then send save: true separately to keep it."})), false)
    } else if blocked {
        let review = if reply["rule_diff_unchanged"].is_object() {
            Some("Pass rule_diff_unchanged.read to do to review the full list.")
        } else if reply["rule_diff"].is_array() {
            Some("Review rule_diff.")
        } else {
            None
        };
        (Some(refusal(&holds, review)), false)
    } else {
        let accepted: Vec<&str> = holds.keys().filter_map(|held| held.accept_word()).collect();
        let (revision, project) = seen.pop().unwrap_or_default();
        let checked = if clean { json!({ "clean": true }) } else { json!({ "revision": revision.unwrap_or_default(), "project": project, "uncovered": holds.contains_key(&Held::NoCheck) }) };
        let args = json!({ "checked": checked });
        let save_args = if action.is_none() { with_why(with_json(args), &why) } else { with_json(args) };
        match inner(state, "save", save_args).and_then(as_json) {
            Ok(mut saved) => {
                if !accepted.is_empty() {
                    saved["accepted"] = json!(accepted);
                }
                (Some(saved), true)
            }
            Err(why) if verified.is_empty() && reply.as_object().is_some_and(Map::is_empty) => return Err(why),
            Err(why) => (Some(json!({ "failed": why })), false),
        }
    };
    if save_ok {
        if let Some(fields) = reply.as_object_mut() {
            fields.remove("rule_id");
            if exact_setup {
                fields.insert("approval".into(), json!("exact_setup"));
            }
        }
        keys.rule_offer = None;
        keys.rule_details = None;
        keys.told_unsaved = None;
    }
    if !args["deliver"].is_null() {
        reply["delivery"] = if save && !save_ok {
            json!({ "status": "skipped", "reason": "save refused" })
        } else {
            inner(state, "deliver", saving::auto_layout(&args["deliver"])).and_then(as_json).unwrap_or_else(|error| {
                json!({ "status": "failed", "error": error, "next": "Inspect the saved project and destination. Do not repeat the edit." })
            })
        };
    }
    if !exports.is_empty() {
        reply["exports"] = if save_ok { plan::exports::run(state, inner, &exports, &why) } else { plan::exports::skipped(preview) };
    }
    compact(&mut verified);
    let rule_review = save && blocked && holds.len() == 1 && holds.contains_key(&Held::RulesChanged);
    let hints = if rule_review || holds.contains_key(&Held::Moved) || !can_read_pages { Vec::new() } else { next_hints(&reply, &verified, applied, save_ok, &action) };
    let out = Out { format: Format::Toon, syntax: Syntax::Do };
    let hints: Vec<_> = hints.into_iter().filter(|hint| keys.offer_hint(out.call(hint))).collect();
    long::report(&mut reply, limit, preview);
    take_kept(&mut reply, keys);
    if let Some(paths) = projection { keys.project_reply(&mut reply, &paths); }
    if let Some(object) = reply.as_object_mut() {
        if !verified.is_empty() {
            object.insert("verify".into(), Value::Object(verified));
        }
        if let Some(saved) = saved {
            object.insert("persisted".into(), json!(save_ok));
            object.insert("blocked".into(), json!(!preview && !save_ok));
            object.insert("replayed".into(), json!(false));
            if applied && !save_ok {
                object.insert("save_advice".into(), json!("Inspect the unsaved design before saving. Do not repeat the edit."));
            }
            object.insert("saved".into(), saved);
        }
        if let Some(told) = unwritten.map(|files| files.join(", ")).filter(|told| keys.told_unsaved.as_ref() != Some(told)) {
            object.insert("unsaved".into(), json!(told));
            keys.told_unsaved = Some(told);
        }
        if !hints.is_empty() {
            object.insert(
                "next".into(),
                json!(hints.iter().map(|hint| json!({ "call": out.call(hint), "why": hint.why })).collect::<Vec<_>>()),
            );
        }
    }
    if preview && (args["look"] == true || args["look"].is_string()) {
        reply["look_failed"] = json!("A preview rolls back before rendering. Use look on a live read or edit.");
    } else if plan_stopped.is_none() {
        let schematic = summary.is_some_and(|facts| facts.schematic && (!facts.board ||
            facts.unsaved.iter().any(|file| file.ends_with(".kicad_sch")) && !facts.unsaved.iter().any(|file| file.ends_with(".kicad_pcb"))));
        feedback::look(state, inner, &args["look"], schematic, &mut reply, &mut png_base64);
    }
    let mut answer = Answer { text: encode(&reply), png_base64 };
    if !preview && let Some(key) = key && (applied || save_ok || reply["effects"]["files"] == "may_have_changed" || matches!(action, Some(Action::Undo { .. }))) {
        let (observed, project) = summary.map(|facts| facts.stamp.clone()).unwrap_or_default();
        let revision = reply["revision"].as_u64().or_else(|| reply["saved"]["revision"].as_u64()).or(observed);
        if let Some(dropped) = keys.store(key, &args, revision, project, save && !save_ok) {
            reply["dropped_key"] = json!(dropped);
            answer.text = encode(&reply);
        }
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Log = Vec<(String, Value)>;

    fn recorded(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        let saved_files = args["saved"] == true;
        log.push((tool.to_owned(), args));
        let text = match tool {
            "check" => {
                let more = if saved_files { 0 } else { log.iter().filter(|(name, _)| name == "execute").count() };
                json!({ "errors": more, "warnings": 0, "rules": if more > 0 { json!([{ "rule": "clearance", "severity": "error", "count": more, "violations": [{ "items": "#abc123", "detail": "x" }] }]) } else { json!([]) } }).to_string()
            }
            "execute" => json!({ "applied": log.last().is_some_and(|(_, args)| args["preview"] != true), "changed": 1 }).to_string(),
            "save" => json!({ "saved": ["a.kicad_pcb"] }).to_string(),
            _ => "{}".to_owned(),
        };
        Ok(said(text))
    }

    fn refused(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        log.push((tool.to_owned(), args));
        if tool == "execute" { Err("error: the design has unaccepted changes".to_owned()) } else { recorded(log, "check", json!({})) }
    }

    #[test]
    fn a_do_with_code_sends_the_tools_the_same_calls_one_by_one_would() {
        let mut log = Log::new();
        run(&mut log, &mut Keys::default(), recorded, json!({ "code": "return 1;", "verify": "none" })).unwrap();
        assert_eq!(log.iter().map(|call| call.0.as_str()).collect::<Vec<_>>(), ["execute", "summary"]);
        assert_eq!(log[0].1["code"], "return 1;");
        let mut log = Log::new();
        run(&mut log, &mut Keys::default(), clean_save, json!({ "code": "return 1;", "save": true, "verify": "none" })).unwrap();
        assert_eq!(log.iter().map(|call| call.0.as_str()).collect::<Vec<_>>(), ["execute", "summary", "check", "check", "save"]);
        assert_eq!(log[4].1, json!({ "format": "json", "checked": { "revision": 0, "project": null, "uncovered": false } }));
    }

    fn holds_an_edit(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        if tool == "summary" {
            log.push((tool.to_owned(), args));
            return Ok(said(json!({ "board": {}, "schematic": {}, "unsaved": ["a.kicad_pcb"] }).to_string()));
        }
        recorded(log, tool, args)
    }

    #[test]
    fn verify_none_does_not_let_a_later_save_write_a_refused_edit() {
        let mut log = Log::new();
        let mut keys = Keys::default();
        for args in [json!({ "code": "return 1;", "save": true }), json!({ "save": true, "verify": "none" })] {
            let reply = run(&mut log, &mut keys, holds_an_edit, args).unwrap().text;
            assert!(reply.contains("an error is new"), "{reply}");
        }
        assert!(log.iter().all(|call| call.0 != "save"), "{log:?}");
        let erc = log.iter().filter(|(tool, args)| tool == "check" && args["erc"] == true).count();
        assert_eq!(erc, 4, "each save checks the saved and the open schematic");
    }

    fn cutting(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        if tool == "execute" {
            log.push((tool.to_owned(), args));
            return Ok(said(json!({ "result": "cut", "result_bytes": 20_000, "result_kept": "x".repeat(20_000) }).to_string()));
        }
        recorded(log, tool, args)
    }

    #[test]
    fn a_cut_result_names_its_kept_id_and_the_call_that_reads_it() {
        let mut log = Log::new();
        let mut keys = Keys::default();
        let reply = run(&mut log, &mut keys, cutting, json!({ "code": "return big", "verify": "none" })).unwrap().text;
        assert!(reply.contains("result_id: r1"), "{reply}");
        assert!(reply.contains("from: 0"), "{reply}");
        assert!(!reply.contains("result_kept"), "{reply}");
        let first = run(&mut log, &mut keys, cutting, json!({ "job": "r1", "from": 0 })).unwrap().text;
        assert!(first.contains(&"x".repeat(100)), "{first}");
        assert!(first.contains("next_from: 6000"), "{first}");
        let second = run(&mut log, &mut keys, cutting, json!({ "job": "r1", "from": 6000 })).unwrap().text;
        assert!(second.contains("next_from: 12000"), "{second}");
        let missing = run(&mut log, &mut keys, cutting, json!({ "job": "r9" })).unwrap_err();
        assert!(missing.contains("no kept result r9"), "{missing}");
        let running = run(&mut log, &mut keys, cutting, json!({ "job": "j1" })).unwrap_err();
        assert!(running.contains("no job j1 here"), "{running}");
    }

    #[test]
    fn the_refusal_of_the_gate_comes_back_unchanged() {
        let mut log = Log::new();
        let error = run(&mut log, &mut Keys::default(), refused, json!({ "code": "kelvin.apply({})" })).err().unwrap();
        assert_eq!(error, "error: the design has unaccepted changes");
        assert!(log.iter().all(|call| call.0 != "save"));
    }

    #[test]
    fn a_new_error_stops_the_save_and_names_the_rule() {
        let mut log = Log::new();
        let reply = run(&mut log, &mut Keys::default(), recorded, json!({ "code": "return 1;", "save": true })).unwrap().text;
        assert!(reply.contains("clearance") && reply.contains("#abc123") && reply.contains("an error is new") && !reply.contains("verify: none"), "{reply}");
        assert!(log.iter().all(|call| call.0 != "save"));
    }

    #[test]
    fn a_capped_rule_names_itself_and_can_be_accepted() {
        fn capped(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
            if tool != "check" {
                return recorded(log, tool, args);
            }
            let pair = json!({ "items": "#abc123", "detail": "x" });
            Ok(said(json!({ "errors": 499, "warnings": 0, "rules": [{ "rule": "unconnected_items", "severity": "error", "count": 499, "capped": true, "violations": [pair] }] }).to_string()))
        }
        let call = |accept: Value| {
            let mut log = Log::new();
            let reply = run(&mut log, &mut Keys::default(), capped, json!({ "code": "return 1;", "save": true, "accept": accept })).map(|answer| answer.text);
            (reply, log.iter().any(|call| call.0 == "save"))
        };
        let (refusal, saved) = call(Value::Null);
        let refusal = refusal.unwrap();
        assert!(!saved && refusal.contains("unconnected_items") && refusal.contains("accept: [\\\"capped\\\"]"), "{refusal}");
        let (Ok(accepted), saved) = call(json!(["capped"])) else { panic!("a capped rule cannot be accepted") };
        assert!(saved && accepted.contains("accepted[1]: capped"), "{accepted}");
        let unknown = call(json!(["clearance"])).0.unwrap_err();
        assert!(unknown.contains("any of \"rules\", \"capped\" and \"no_check\"") && unknown.contains("new DRC errors cannot be accepted"), "{unknown}");
    }

    fn worse(log: &mut Log, tool: &str, args: Value, erc_only: bool) -> Result<Answer, String> {
        if tool == "check" {
            log.push((tool.to_owned(), args.clone()));
            let erc = args["erc"] == true;
            let bad = if erc_only { erc } else { !erc } && args["saved"] != true;
            let rules = if bad {
                let (n, items) = if erc { (3, "U1.1") } else { (7, "U1.1, track VCC F.Cu") };
                json!([{ "rule": if erc { "pin_not_connected" } else { "clearance" }, "severity": "error", "count": 1, "violations": [{ "n": n, "items": items, "detail": "x" }] }])
            } else {
                json!([])
            };
            return Ok(said(json!({ "errors": if bad { 1 } else { 0 }, "warnings": 0, "rules": rules }).to_string()));
        }
        recorded(log, tool, args)
    }

    fn worse_drc(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        worse(log, tool, args, false)
    }

    fn worse_erc(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        worse(log, tool, args, true)
    }

    fn left_behind(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        log.push((tool.to_owned(), args));
        Ok(said(match tool {
            "execute" => json!({ "applied": true, "left_undone": 2, "reports": [{ "command": "board.autoroute", "routed": 4, "of": 6, "vias": 1, "left": [{ "net": "VCC", "at": [10.0, 20.0], "reason": "blocked" }], "left_more": 1, "cancelled": false }] }).to_string(),
            "summary" => json!({ "board": {}, "unsaved": ["a.kicad_pcb"] }).to_string(),
            "check" => json!({ "errors": 0, "warnings": 0, "rules": [] }).to_string(),
            "save" => json!({ "saved": ["a.kicad_pcb"] }).to_string(),
            _ => "{}".to_owned(),
        }))
    }

    fn clean_save(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        let edit = tool == "execute";
        left_behind(log, tool, args).map(|answer| if edit { said(json!({ "applied": true }).to_string()) } else { answer })
    }

    #[test]
    fn the_unsaved_files_are_named_once_until_a_save_clears_them() {
        let mut keys = Keys::default();
        let edit = |keys: &mut Keys, inner: fn(&mut Log, &str, Value) -> Result<Answer, String>, args: Value| run(&mut Log::new(), keys, inner, args).unwrap().text;
        assert!(edit(&mut keys, left_behind, json!({ "code": "x" })).contains("unsaved: a.kicad_pcb"));
        assert!(!edit(&mut keys, left_behind, json!({ "code": "y" })).contains("unsaved"), "the second edit does not say it again");
        edit(&mut keys, clean_save, json!({ "code": "x", "save": true }));
        assert!(edit(&mut keys, left_behind, json!({ "code": "z" })).contains("unsaved: a.kicad_pcb"), "after a save the next edit names the file again");
    }

    #[test]
    fn next_after_a_worse_check_names_only_calls_of_the_default_surface() {
        let mut log = Log::new();
        let reply = run(&mut log, &mut Keys::default(), worse_drc, json!({ "code": "x", "save": true })).unwrap().text;
        assert!(reply.contains("next[3]{call,why}"), "{reply}");
        assert!(reply.contains("render {violation: 7}"), "{reply}");
        assert!(reply.contains("kelvin.drc.local({parts: ['U1']})"), "{reply}");
        assert!(reply.contains(r#"do {undo: \"undo\"}"#), "{reply}");
        assert!(!reply.contains("check {"), "{reply}");
        let mut log = Log::new();
        let reply = run(&mut log, &mut Keys::default(), worse_erc, json!({ "code": "x", "save": true })).unwrap().text;
        assert!(reply.contains("render {violation: 3, view: schematic}"), "{reply}");
        assert!(!reply.contains("check {"), "{reply}");
        let mut log = Log::new();
        let reply = run(&mut log, &mut Keys::default(), left_behind, json!({ "code": "x" })).unwrap().text;
        assert!(reply.contains("render {box:"), "{reply}");
        assert!(reply.contains("ratsnest"), "{reply}");
        assert!(!reply.contains("violation:"), "{reply}");
        let mut log = Log::new();
        let reply = run(&mut log, &mut Keys::default(), clean_save, json!({ "code": "x", "save": true })).unwrap().text;
        assert!(log.iter().any(|call| call.0 == "save"), "{reply}");
        assert!(!reply.contains("next["), "{reply}");
    }

    #[test]
    fn the_stop_is_offered_from_whichever_block_says_the_autoroute() {
        let blocked = json!({ "routed": 0, "failed": [{ "at_mm": [10.0, 20.0] }] });
        for mut reply in [json!({ "autoroute": blocked }), json!({ "autoroute": [{ "routed": 1, "failed": [] }, blocked] }), json!({ "result": blocked }), json!({ "result": { "output": [blocked] } })] {
            reply["left_undone"] = json!(1);
            assert_eq!(next_hints(&reply, &Map::new(), false, false, &None).len(), 1, "{reply}");
        }
    }

    #[test]
    fn a_preview_runs_no_check_and_no_save() {
        let mut log = Log::new();
        run(&mut log, &mut Keys::default(), recorded, json!({ "code": "return 1;", "preview": true, "save": true })).unwrap();
        assert_eq!(log.iter().map(|call| call.0.as_str()).collect::<Vec<_>>(), ["execute"]);
    }

    fn mixed_plan(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        match tool {
            "execute" => {
                log.push((tool.to_owned(), args));
                Ok(said(json!({ "applied": true, "changed": 1 }).to_string()))
            }
            "project" => {
                log.push((tool.to_owned(), args));
                Ok(said(json!({ "templates": ["default"] }).to_string()))
            }
            "edit" => {
                log.push((tool.to_owned(), args));
                Err("error: the netlist file cannot be read".to_owned())
            }
            _ => recorded(log, tool, args),
        }
    }

    #[test]
    fn a_plan_step_that_a_script_refuses_runs_as_its_own_step() {
        let mut log = Log::new();
        let plan = json!([
            { "command": "item.move", "args": { "ids": ["R1"], "dx": 1000 } },
            { "command": "project.templates", "args": {} },
            { "command": "board.import_netlist", "args": { "netlist": "x.net" } },
        ]);
        let reply = run(&mut log, &mut Keys::default(), mixed_plan, json!({ "plan": plan, "verify": "none" })).unwrap().text;
        let tools: Vec<&str> = log.iter().map(|call| call.0.as_str()).collect();
        assert_eq!(&tools[..tools.len().min(3)], ["execute", "project", "edit"], "{reply}");
        assert!(log[0].1["code"].as_str().is_some_and(|code| code.contains("item.move")), "{:?}", log[0].1);
        assert_eq!(log[2].1["calls"][0]["command"], "board.import_netlist");
        assert!(reply.contains("steps[3]"), "{reply}");
        assert!(reply.contains("project.templates") && reply.contains("default"), "{reply}");
        assert!(reply.contains("board.import_netlist") && reply.contains("netlist file cannot be read"), "{reply}");
        assert!(reply.contains("stopped at step 3; steps before it ran and stay"), "{reply}");
    }

    #[test]
    fn a_plan_of_script_steps_alone_takes_the_old_path() {
        let mut log = Log::new();
        let plan = json!([{ "command": "item.move", "args": { "ids": ["R1"] } }, { "command": "item.set", "args": { "id": "R1" } }]);
        let reply = run(&mut log, &mut Keys::default(), recorded, json!({ "plan": plan, "verify": "none" })).unwrap().text;
        assert_eq!(log.iter().map(|call| call.0.as_str()).collect::<Vec<_>>(), ["execute", "summary"], "{reply}");
        assert!(log[0].1["code"].as_str().is_some_and(|code| code.contains("item.move") && code.contains("item.set")), "{:?}", log[0].1);
        assert!(!reply.contains("steps"), "{reply}");
    }

    #[test]
    fn a_preview_does_not_run_a_project_step() {
        let mut log = Log::new();
        let plan = json!([{ "command": "project.templates", "args": {} }]);
        let reply = run(&mut log, &mut Keys::default(), mixed_plan, json!({ "plan": plan, "preview": true })).unwrap().text;
        assert!(!log.iter().any(|call| call.0 == "project"), "{reply}");
        assert!(reply.contains("preview changes nothing") && reply.contains("was not run") && reply.contains("stopped at step 1"), "{reply}");
    }

    #[test]
    fn a_wrong_argument_says_what_do_takes() {
        let mut log = Log::new();
        for args in [json!({ "script": "x" }), json!({ "code": "x", "plan": [] }), json!({}), json!({ "code": "x", "verify": "all" })] {
            let error = run(&mut log, &mut Keys::default(), recorded, args).err().unwrap();
            assert!(error.contains("do ") || error.contains("verify"), "{error}");
        }
        assert!(log.is_empty());
    }

    fn breaks(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        if tool == "check" && args["saved"] != true {
            log.push((tool.to_owned(), args));
            return Err("error: the check could not run".to_owned());
        }
        recorded(log, tool, args)
    }

    fn writes_a_library(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        log.push((tool.to_owned(), args));
        let changed = log.iter().any(|call| call.0 == "execute");
        Ok(said(match tool {
            "summary" => json!({ "board": {}, "unsaved": if changed { json!(["a.kicad_pcb", "parts.kicad_sym"]) } else { json!([]) } }).to_string(),
            "execute" => json!({ "applied": true }).to_string(),
            "check" => json!({ "errors": 0, "warnings": 0, "rules": [] }).to_string(),
            _ => json!({ "saved": [] }).to_string(),
        }))
    }

    #[test]
    fn a_save_that_would_write_a_library_is_held_back() {
        let mut log = Log::new();
        let reply = run(&mut log, &mut Keys::default(), writes_a_library, json!({ "code": "x", "save": true })).unwrap().text;
        assert!(reply.contains("no check covers") && reply.contains("parts.kicad_sym") && log.iter().all(|call| call.0 != "save"), "{reply}");
    }

    fn repoints_a_pad(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        let saved_files = args["saved"] == true;
        log.push((tool.to_owned(), args));
        let rules = if saved_files { json!([]) } else { json!([{ "rule": "net_conflict", "severity": "warning", "count": 1, "violations": [{ "items": "R1.1", "detail": "d" }] }]) };
        Ok(said(match tool {
            "summary" => json!({ "board": {}, "unsaved": ["a.kicad_pcb"] }).to_string(),
            "execute" => json!({ "applied": true }).to_string(),
            "check" => json!({ "errors": 0, "warnings": 0, "rules": rules }).to_string(),
            _ => json!({ "saved": [] }).to_string(),
        }))
    }

    #[test]
    fn a_save_that_moves_a_pad_off_its_schematic_net_is_held_though_the_rule_only_warns() {
        for verify in ["both", "none"] {
            let mut log = Log::new();
            let reply = run(&mut log, &mut Keys::default(), repoints_a_pad, json!({ "code": "x", "save": true, "verify": verify })).unwrap().text;
            assert!(reply.contains("no longer matches the schematic") && log.iter().all(|call| call.0 != "save"), "{verify}: {reply}");
        }
    }

    fn never_matches_parity(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        log.push((tool.to_owned(), args));
        Ok(said(match tool {
            "summary" => json!({ "board": {}, "unsaved": ["a.kicad_pcb"] }).to_string(),
            "execute" => json!({ "applied": true }).to_string(),
            "check" => json!({ "errors": 0, "warnings": 0, "rules": [], "not_checked": "schematic parity: the netlist of the schematic could not be made" }).to_string(),
            _ => json!({ "saved": [] }).to_string(),
        }))
    }

    #[test]
    fn a_save_is_held_while_parity_cannot_be_checked_even_if_it_never_could() {
        for verify in ["both", "none"] {
            let mut log = Log::new();
            let reply = run(&mut log, &mut Keys::default(), never_matches_parity, json!({ "code": "x", "save": true, "verify": verify })).unwrap().text;
            assert!(reply.contains("a check did not run") && reply.contains("netlist") && log.iter().all(|call| call.0 != "save"), "{verify}: {reply}");
        }
    }

    #[test]
    fn a_check_that_fails_only_after_the_change_stops_the_save() {
        let mut log = Log::new();
        let reply = run(&mut log, &mut Keys::default(), breaks, json!({ "code": "return 1;", "save": true })).unwrap().text;
        assert!(reply.contains("failed_after_the_change") && log.iter().all(|call| call.0 != "save"), "{reply}");
    }

}

#[cfg(test)]
mod attack;

#[cfg(test)]
mod attack2 {
    use super::*;

    type Log = Vec<(String, Value)>;

    fn clean(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        log.push((tool.to_owned(), args.clone()));
        Ok(said(match tool {
            "check" => json!({ "errors": 0, "warnings": 0, "rules": [] }).to_string(),
            "execute" => json!({ "applied": args["preview"] != true }).to_string(),
            "save" => json!({ "written": ["a.kicad_pcb"] }).to_string(),
            _ => "{}".to_owned(),
        }))
    }

    #[test]
    fn gate2_every_flag_of_do_refuses_other_types_and_unknown_fields_reach_no_tool() {
        let odd = [json!("true"), json!("false"), json!(""), json!(0), json!(1), json!([]), json!([true]), json!({}), json!("none ")];
        for name in ["preview", "save", "verify", "undo", "code", "plan", "plugin"] {
            for value in &odd {
                if (name == "code" && value.is_string()) || (name == "plugin" && value.is_object()) {
                    continue;
                }
                let mut args = json!({});
                if !["code", "plan", "plugin", "undo"].contains(&name) {
                    args["code"] = json!("x");
                }
                args[name] = value.clone();
                let mut log = Log::new();
                let answer = run(&mut log, &mut Keys::default(), clean, args.clone()).map(|answer| answer.text);
                assert!(answer.is_err() && log.is_empty(), "{args} was taken: {answer:?} {log:?}");
            }
        }
        for args in [json!({ "code": "x", "Save": true }), json!({ "code": "x", "verify_": "none" }), json!([1]), json!("save"), json!(null), json!({ "save": null })] {
            let mut log = Log::new();
            assert!(run(&mut log, &mut Keys::default(), clean, args.clone()).is_err() && log.is_empty(), "{args}");
        }
    }

    fn reads(log: &mut Log, tool: &str, args: Value) -> Result<Answer, String> {
        if tool == "execute" {
            log.push((tool.to_owned(), args));
            return Ok(said(json!({ "result": 1 }).to_string()));
        }
        clean(log, tool, args)
    }

    #[test]
    fn attack2_a_script_that_only_reads_runs_no_full_check() {
        let mut log = Log::new();
        for _ in 0..3 {
            run(&mut log, &mut Keys::default(), reads, json!({ "code": "return 1;" })).unwrap();
        }
        let checks = log.iter().filter(|call| call.0 == "check").count();
        assert_eq!(checks, 0, "three reads ran {checks} full DRC and ERC runs");
    }
}
