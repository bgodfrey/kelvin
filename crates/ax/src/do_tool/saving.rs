use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{Counts, counts};

const DIFFERS_SHOWN: usize = 5;
pub(super) const ERROR_WORD: &str = "error:";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Held {
    NewError,
    Unconnected,
    Capped,
    RulesChanged,
    RuleMismatch,
    NotChecked,
    Parity,
    NoCheck,
    Moved,
}

impl Held {
    pub(super) const ACCEPTED: [Held; 4] = [Held::RulesChanged, Held::Capped, Held::NoCheck, Held::Unconnected];

    fn word(self) -> &'static str {
        match self {
            Held::NewError => "new_error",
            Held::Unconnected => "unconnected",
            Held::Capped => "capped",
            Held::RulesChanged => "rules_changed",
            Held::RuleMismatch => "rule_mismatch",
            Held::NotChecked => "not_checked",
            Held::Parity => "parity",
            Held::NoCheck => "no_check",
            Held::Moved => "moved",
        }
    }

    fn why(self) -> &'static str {
        match self {
            Held::NewError => "an error is new; fix what verify names and save again. Accept it only when the person asked for exactly this, and tell them what it breaks",
            Held::Unconnected => "connections are open that are not open in the saved files; route them, or accept them to save a partly routed board",
            Held::Capped => "a rule has more errors than are listed, so a new one cannot be ruled out",
            Held::RulesChanged => "the design rules differ from the saved files",
            Held::RuleMismatch => "The actual rule changes differ from expected_rules. Inspect the complete change before saving.",
            Held::NotChecked => "a check did not run; fix what is named and save again",
            Held::Parity => "a pad's net no longer matches the schematic; fix the net or update the schematic",
            Held::NoCheck => "the save would write a file that no check covers",
            Held::Moved => "the design changed during verification. Review the current changes before requesting a new save",
        }
    }

    pub(super) fn accept_word(self) -> Option<&'static str> {
        match self {
            Held::RulesChanged => Some("rules"),
            Held::Capped => Some("capped"),
            Held::NoCheck => Some("no_check"),
            Held::Unconnected => Some("unconnected"),
            Held::RuleMismatch | Held::NewError | Held::NotChecked | Held::Parity | Held::Moved => None,
        }
    }
}

pub(super) type Holds = BTreeMap<Held, Vec<String>>;

pub(super) fn accept_words(held: Held, differs: &[String]) -> Vec<String> {
    match held {
        Held::NewError => differs
            .iter()
            .filter_map(|line| line.split_once(": "))
            .map(|(rule, _)| if rule == "unconnected_items" { "unconnected".to_owned() } else { format!("{ERROR_WORD}{rule}") })
            .collect(),
        _ => held.accept_word().map(str::to_owned).into_iter().collect(),
    }
}

pub(super) fn accepted(held: Held, differs: &[String], accept: &[String]) -> bool {
    let words = accept_words(held, differs);
    !words.is_empty() && words.iter().all(|word| accept.contains(word))
}

pub(super) fn only_rules_changed(only_rules: bool, unsaved: &[String]) -> bool {
    only_rules || !unsaved.iter().any(|file| file.ends_with(".kicad_pcb") || file.ends_with(".kicad_sch"))
}

pub(super) fn keep_only_opens(verdict: &mut Value) -> bool {
    let mut dropped = false;
    if let Some(rows) = verdict["worse"].as_array_mut() {
        let all = rows.len();
        rows.retain(|row| row["rule"] == "unconnected_items");
        dropped = rows.len() < all;
    }
    if let Some(rules) = verdict["not_countable"].as_array_mut() {
        rules.retain(|rule| rule == "unconnected_items");
    }
    dropped
}

pub(super) fn gate_holds(holds: &mut Holds, before: &Value, after: &Value, verdict: &Value) {
    let (was, _) = counts(before);
    let (now, _) = counts(after);
    let shown = |counts: &Counts, rule: &str| counts.get(&(rule.to_owned(), "error".to_owned())).map_or(0, |group| group.0);
    for rule in verdict["not_countable"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        holds.entry(Held::Capped).or_default().push(format!("{rule}: {} before, {} after", shown(&was, rule), shown(&now, rule)));
    }
    for row in verdict["worse"].as_array().into_iter().flatten().filter(|row| row["severity"] == "error") {
        let rule = row["rule"].as_str().unwrap_or_default();
        let held = if rule == "unconnected_items" { Held::Unconnected } else { Held::NewError };
        holds.entry(held).or_default().push(format!("{rule}: {} more", row["more"]));
    }
    if holds.contains_key(&Held::NewError) && let Some(open) = holds.remove(&Held::Unconnected) {
        holds.entry(Held::NewError).or_default().extend(open);
    }
}

pub(super) fn refusal(holds: &Holds, review: Option<&str>, rule_id: Option<&str>) -> Value {
    let accept: Vec<String> = holds.iter().filter(|(held, _)| **held != Held::RulesChanged).flat_map(|(held, differs)| accept_words(*held, differs)).map(|word| format!("\"{word}\"")).collect();
    let blocks: Vec<Value> = holds
        .iter()
        .map(|(held, differs)| {
            let mut block = json!({ "no": held.word(), "why": held.why() });
            if !differs.is_empty() {
                let mut lines: Vec<String> = differs.iter().take(DIFFERS_SHOWN).cloned().collect();
                if differs.len() > DIFFERS_SHOWN {
                    lines.push(format!("(and {} more)", differs.len() - DIFFERS_SHOWN));
                }
                block["differs"] = json!(lines);
            }
            if *held == Held::RulesChanged {
                if let Some(review) = review && !holds.contains_key(&Held::RuleMismatch) {
                    let id = rule_id.unwrap_or("<rule_id>");
                    block["next"] = json!(format!("{review} If every change is intended, send do {{save: true, expected_rules: \"{id}\"{}}}. Do not repeat the edit.", if accept.is_empty() { String::new() } else { format!(", accept: [{}]", accept.join(", ")) }));
                }
            } else if !accept_words(*held, differs).is_empty() && !holds.contains_key(&Held::RuleMismatch) && !holds.contains_key(&Held::RulesChanged) {
                block["accept"] = json!(format!("do {{save: true, accept: [{}]}}", accept.join(", ")));
            }
            block
        })
        .collect();
    match <[Value; 1]>::try_from(blocks) {
        Ok([block]) => block,
        Err(blocks) => Value::Array(blocks),
    }
}

fn changes(value: &Value) -> Option<BTreeMap<&str, &Value>> {
    let rows = value.as_array().filter(|rows| !rows.is_empty())?;
    let mut by_path = BTreeMap::new();
    for row in rows {
        let path = row.get("path")?.as_str().filter(|name| !name.trim().is_empty())?;
        if row.as_object()?.len() != 3 || same_setting(row.get("before")?, row.get("after")?) || by_path.insert(path, row).is_some() {
            return None;
        }
    }
    Some(by_path)
}

fn same_setting(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(key, v)| b.get(key).is_some_and(|other| same_setting(v, other))),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_setting(x, y)),
        (Value::Number(a), Value::Number(b)) if a.is_f64() != b.is_f64() => {
            let (integer, float) = if a.is_f64() { (b, a) } else { (a, b) };
            integer.as_i64().is_some_and(|n| n.unsigned_abs() < (1 << 53) && Some(n as f64) == float.as_f64())
        }
        _ => a == b,
    }
}

pub(super) fn matches(expected: &Value, actual: &Value) -> bool {
    let (Some(want), Some(got)) = (changes(expected), changes(actual)) else { return false };
    want.len() == got.len() && want.iter().all(|(key, row)| got.get(key).is_some_and(|other| same_setting(row, other)))
}

fn binding(stamp: &super::Stamp, diff: &Value) -> Option<String> {
    let (Some(revision), Some(project)) = stamp else { return None };
    changes(diff)?;
    Some(kelvin_engine::project::backup::sha256_hex(json!([project, revision, diff]).to_string().as_bytes()))
}

pub(super) fn reviewed(keys: &super::Keys, id: &Value, revision: Option<u64>, project: &Option<String>, diff: &Value) -> bool {
    keys.rule_offer.as_ref().is_some_and(|(prior, offered)| {
        id == offered && binding(&(revision, project.clone()), diff).as_ref() == Some(prior)
    })
}

pub(super) fn rule_id(keys: &mut super::Keys, stamp: &super::Stamp, diff: &Value) -> Option<String> {
    let binding = binding(stamp, diff)?;
    if let Some((prior, id)) = &keys.rule_offer
        && *prior == binding
    {
        return Some(id.clone());
    }
    let id = format!("rules-{}", &kelvin_engine::kiid::Kiid::random().to_string()[..8]);
    keys.rule_offer = Some((binding, id.clone()));
    Some(id)
}

pub(super) fn validate(args: &Value, create: bool, preview: bool, save: bool) -> Result<(), String> {
    if !args["expected_rules"].is_null() {
        let token = args["expected_rules"].as_str();
        if !save || preview || (token.is_none() && changes(&args["expected_rules"]).is_none()) {
            return Err("do: expected_rules needs save: true and a rule_id or a nonempty list of distinct {path, before, after} changes.".into());
        }
        if let Some(id) = token
            && (!id.starts_with("rules-") || create || ["setup", "plugin", "undo"].iter().any(|name| !args[*name].is_null()))
        {
            return Err("do: use the returned rule_id with save: true, alone or with follow-up code. Do not repeat the edit.".into());
        }
        if args["accept"].as_array().is_some_and(|rows| rows.iter().any(|row| row == "rules")) {
            return Err("do: expected_rules cannot be combined with blanket acceptance of rules.".into());
        }
    }
    let deliver = &args["deliver"];
    if deliver.is_null() {
        return Ok(());
    }
    if preview || deliver["folder"].as_str().is_none_or(|name| name.trim().is_empty()) {
        return Err("do: deliver needs a folder and cannot run in preview.".into());
    }
    let retry = !deliver["expected_digest"].is_null();
    if retry {
        if create || args.as_object().is_none_or(|map| map.keys().any(|key| !matches!(key.as_str(), "deliver" | "wait" | "limit")))
            || !deliver["expected_digest"].as_str().is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("do: retry output alone with deliver: {folder, expected_digest} using the saved project digest.".into());
        }
    } else if !save {
        return Err("do: deliver needs save: true or the expected_digest of an already saved project.".into());
    }
    if let Some(fields) = deliver["bom_fields"].as_array() {
        if fields.first().and_then(Value::as_str) != Some("Reference") || fields.iter().enumerate().any(|(index, field)| fields[..index].contains(field)) {
            return Err("do: deliver.bom_fields starts with Reference and lists each column once.".into());
        }
        if deliver["house"].as_str().is_some_and(|house| !house.trim().is_empty() && !house.trim().eq_ignore_ascii_case("kicad")) {
            return Err("do: custom BOM columns require house kicad. Omit bom_fields for a house-specific BOM.".into());
        }
    }
    for (name, value) in deliver.as_object().expect("a folder requires an object") {
        let valid = match name.as_str() {
            "folder" | "house" | "expected_digest" => value.is_string(),
            "layout" => matches!(value.as_str(), Some("flat" | "stamped")),
            "bom_fields" => value.as_array().is_some_and(|items| !items.is_empty() && items.iter().all(|field| field.as_str().is_some_and(|s| !s.trim().is_empty()))),
            "view3d" | "smd_only" => value.is_boolean(),
            "layers" => value.as_array().is_some_and(|items| items.iter().all(Value::is_string)),
            "drc" | "refill" => value == true,
            _ => false,
        };
        if !valid {
            return Err(format!("do: invalid deliver.{name}. deliver takes {{folder, house?: kicad|jlcpcb|pcbway|oshpark, layers?: [\"F.Cu\", …], layout?: flat|stamped, bom_fields?: [\"Reference\", …], smd_only?: bool, view3d?: bool}}. DRC and refill stay on."));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Answer, Keys, run, said};

    #[derive(Default)]
    struct Session {
        writes: Vec<String>,
        actual: Value,
        violation: bool,
        open: bool,
    }

    fn call(session: &mut Session, tool: &str, args: Value) -> Result<Answer, String> {
        let value = match tool {
            "summary" => json!({"board": {}, "unsaved": ["a.kicad_pcb"]}),
            "check" if args["saved"] == true => json!({"revision": 3, "project":"one", "rules_changed": ["width"], "rule_diff": session.actual}),
            "check" => {
                let rows: Vec<Value> = [("short", session.violation), ("unconnected_items", session.open)]
                    .into_iter()
                    .filter(|(_, present)| *present)
                    .map(|(rule, _)| json!({"rule":rule, "severity":"error", "count":1, "violations":[{"items":"A, B"}]}))
                    .collect();
                json!({"revision": 3, "project":"one", "rules": rows})
            }
            "save" | "deliver" => {
                session.writes.push(tool.to_owned());
                if tool == "deliver" {
                    return Err("destination is read-only".into());
                }
                json!({"revision":3,"saved":["a.kicad_pcb"]})
            }
            _ => panic!("unexpected {tool}"),
        };
        Ok(said(value.to_string()))
    }

    #[test]
    fn a_rule_id_authorizes_only_the_reviewed_session_project_revision_and_changes() {
        let mut keys = Keys::local();
        let change = json!([{"path":"gap","before":100,"after":200}]);
        let here = (Some(3), Some("one".to_owned()));
        let id = rule_id(&mut keys, &here, &change).unwrap();
        assert_eq!(rule_id(&mut keys, &here, &change).as_ref(), Some(&id));
        for (stamp, diff) in [
            ((Some(4), Some("one".to_owned())), change.clone()),
            ((Some(3), Some("two".to_owned())), change.clone()),
            (here.clone(), json!([{"path":"gap","before":100,"after":201}])),
        ] {
            let prior = rule_id(&mut keys, &here, &change);
            assert_ne!(rule_id(&mut keys, &stamp, &diff), prior);
        }
        let prior = rule_id(&mut keys, &here, &change);
        keys.leave_project();
        assert_ne!(rule_id(&mut keys, &here, &change), prior);
        let mut session = Session { actual: change, ..Default::default() };
        let mut keys = Keys::local();
        let held = run(&mut session, &mut keys, call, json!({"save":true})).unwrap().text;
        let id = keys.rule_offer.as_ref().unwrap().1.clone();
        assert!(held.contains(&id) && held.contains("rule_diff") && session.writes.is_empty(), "{held}");
        let args = json!({"save":true, "expected_rules":id});
        let blocked = run(&mut session, &mut Keys::local(), call, args.clone()).unwrap().text;
        assert!(blocked.contains("rule_mismatch") && session.writes.is_empty(), "{blocked}");
        let saved = run(&mut session, &mut keys, call, args.clone()).unwrap().text;
        assert!(saved.contains("persisted: true") && !saved.contains("rule_diff"), "{saved}");
        let stale = run(&mut session, &mut keys, call, args).unwrap().text;
        assert!(stale.contains("rule_mismatch"), "{stale}");
        assert_eq!(session.writes, ["save"]);
    }

    #[test]
    fn approving_a_printed_stackup_preserves_exact_numeric_values() {
        let change = |value: Value| json!([{"path":"stackup", "before":null, "after":{"sublayers":[{"epsilon_r":value}]}}]);
        assert!(matches(&change(json!(1)), &change(json!(1.0))));
        assert!(!matches(&change(json!(1)), &change(json!(1.0000000000000002))));
        assert!(!matches(&change(json!("1")), &change(json!(1))));
        assert!(!matches(&change(json!(9007199254740993_u64)), &change(json!(9007199254740992.0))));
    }

    #[test]
    fn repeated_rules_stay_readable_without_reprinting_or_reusing_an_old_approval() {
        let rows: Vec<_> = (0..19).map(|i| json!({"path":format!("classes.{i}.width"), "before":100, "after":150})).collect();
        let mut session = Session { actual: json!(rows), ..Default::default() };
        let mut keys = Keys::local();
        let first = run(&mut session, &mut keys, call, json!({"save":true})).unwrap().text;
        let id = keys.rule_offer.as_ref().unwrap().1.clone();
        for n in 0..7 {
            keys.store_kept(n.to_string());
        }
        let second = run(&mut session, &mut keys, call, json!({"save":true})).unwrap().text;
        assert!(first.contains("classes.18.width") && !second.contains("classes.18.width") && second.contains("r1") && second.contains(&id), "{second}");
        keys.store_kept("new result".into());
        let page = keys.kept_page("r1", 0).unwrap();
        assert_eq!(serde_json::from_str::<Value>(page["result"].as_str().unwrap()).unwrap(), session.actual);
        session.actual[18]["after"] = json!(175);
        let stale = run(&mut session, &mut keys, call, json!({"save":true,"expected_rules":id})).unwrap().text;
        assert!(stale.contains("rule_mismatch") && stale.contains("classes.18.width") && stale.contains("175") && session.writes.is_empty(), "{stale}");
    }

    #[test]
    fn open_connections_and_new_errors_save_only_when_each_is_accepted_by_name() {
        let mut session = Session { actual: json!([]), open: true, ..Default::default() };
        for (accept, violation, held) in [(json!(["rules"]), false, "unconnected_items: 1 more"), (json!(["rules", "unconnected"]), true, "short: 1 more")] {
            session.violation = violation;
            let refused = run(&mut session, &mut Keys::default(), call, json!({"save":true,"accept":accept})).unwrap().text;
            assert!(refused.contains(held) && refused.contains("persisted: false") && session.writes.is_empty(), "{refused}");
        }
        let both = run(&mut session, &mut Keys::default(), call, json!({"save":true,"accept":["rules","error:short"]})).unwrap().text;
        assert!(both.contains("persisted: false") && session.writes.is_empty(), "{both}");
        run(&mut session, &mut Keys::default(), call, json!({"save":true,"accept":["rules","unconnected","error:short"]})).unwrap();
        assert_eq!(session.writes, ["save"]);
        session.writes.clear();
        session.violation = false;
        let saved = run(&mut session, &mut Keys::default(), call, json!({"save":true,"accept":["rules","unconnected"]})).unwrap().text;
        assert_eq!(session.writes, ["save"]);
        let listed = saved.lines().any(|line| line.trim_start().starts_with("accepted[") && line.contains("unconnected"));
        assert!(saved.contains("persisted: true") && listed, "{saved}");
    }

    #[test]
    fn only_the_declared_rule_changes_may_reach_save_and_delivery() {
        let a = json!({"path":"width", "before":100, "after":150});
        let b = json!({"path":"gap", "before":200, "after":250});
        let args = json!({"save":true,"expected_rules":[a,b],"deliver":{"folder":"out"}});
        let mut session = Session::default();
        for actual in [Value::Null, json!([a]), json!([b,a,a]), json!([a,b,{"path":"mask","before":5,"after":6}]), json!([b,{"path":"width","before":99,"after":150}])] {
            session.actual = actual;
            let text = run(&mut session, &mut Keys::default(), call, args.clone()).unwrap().text;
            assert!(text.contains("rule_mismatch") && text.contains("persisted: false"), "{text}");
        }
        session.actual = json!([b,a]);
        session.violation = true;
        let refused = run(&mut session, &mut Keys::default(), call, args.clone()).unwrap().text;
        assert!(refused.contains("new_error") && session.writes.is_empty(), "{refused}");
        session.violation = false;
        let saved = run(&mut session, &mut Keys::default(), call, args).unwrap().text;
        assert_eq!(session.writes, ["save","deliver"]);
        assert!(saved.contains("persisted: true") && saved.contains("destination is read-only"), "{saved}");
    }

    #[test]
    fn retrying_a_delivery_cannot_replay_an_edit_or_disable_preflight() {
        let mut session = Session::default();
        let delivery = json!({"folder":"out","expected_digest":"a".repeat(64)});
        for args in [json!({"deliver":delivery,"code":"return 1"}), json!({"deliver":delivery,"save":true}), json!({"job":"r1","deliver":delivery}), json!({"save":true,"deliver":{"folder":"out","drc":false}})] {
            assert!(run(&mut session, &mut Keys::default(), call, args).is_err());
        }
        for options in [
            json!({"folder":"out","layout":"replace"}),
            json!({"folder":"out","bom_fields":["Value"]}),
            json!({"folder":"out","bom_fields":["Reference","Value","Value"]}),
            json!({"folder":"out","house":"jlcpcb","bom_fields":["Reference"]}),
        ] {
            assert!(run(&mut session, &mut Keys::default(), call, json!({"save":true,"deliver":options})).is_err());
        }
        run(&mut session, &mut Keys::default(), call, json!({"deliver":delivery})).unwrap();
        assert_eq!(session.writes, ["deliver"]);
    }
}

pub(super) fn auto_layout(deliver: &Value) -> Value {
    let mut deliver = deliver.clone();
    if let Some(fields) = deliver.as_object_mut() {
        fields.entry("layout").or_insert_with(|| json!("auto"));
    }
    deliver
}
