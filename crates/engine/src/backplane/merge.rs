// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_merge.cpp (MergeJson, RuleName, SplitRules, MergeRules,
// EditRules).

use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub path: String,
    pub ours: Value,
    pub theirs: Value,
}

pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a == b || a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(key, a)| b.get(key).is_some_and(|b| same(a, b))),
        _ => a == b,
    }
}

fn names(value: &Value) -> Option<Vec<&str>> {
    match value {
        Value::Null => Some(Vec::new()),
        Value::Array(items) => items.iter().map(|item| item.get("name")?.as_str()).collect(),
        _ => None,
    }
}

fn by_name<'a>(value: &'a Value, name: &str) -> &'a Value {
    value.as_array().and_then(|items| items.iter().find(|item| item["name"] == name)).unwrap_or(&Value::Null)
}

pub fn merge_json(base: &Value, ours: &Value, theirs: &Value, conflicts: &mut Vec<Conflict>, path: &str) -> Value {
    if same(ours, theirs) || same(theirs, base) {
        return ours.clone();
    }
    if same(ours, base) {
        return theirs.clone();
    }
    if let (Value::Object(a), Value::Object(b), Value::Object(_) | Value::Null) = (ours, theirs, base) {
        let mut out = Map::new();
        for key in a.keys().chain(b.keys().filter(|key| !a.contains_key(*key))) {
            let value = merge_json(base.get(key).unwrap_or(&Value::Null), a.get(key).unwrap_or(&Value::Null), b.get(key).unwrap_or(&Value::Null), conflicts, &format!("{path}/{key}"));
            if !value.is_null() || (a.contains_key(key) && b.contains_key(key)) {
                out.insert(key.clone(), value);
            }
        }
        return Value::Object(out);
    }
    if let (Some(a), Some(b), Some(_)) = (names(ours), names(theirs), names(base)) {
        let order = a.iter().chain(b.iter().filter(|name| !a.contains(name)));
        let merged = order.map(|name| merge_json(by_name(base, name), by_name(ours, name), by_name(theirs, name), conflicts, &format!("{path}/[name={name}]")));
        return Value::Array(merged.filter(|item| !item.is_null()).collect());
    }
    conflicts.push(Conflict { path: path.to_owned(), ours: ours.clone(), theirs: theirs.clone() });
    ours.clone()
}

const BLANK: [char; 3] = [' ', '\t', '\n'];

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: String,
    text: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Insert<'a> {
    Last,
    First,
    Before(&'a str),
}

pub fn rule_key(name: &str) -> String {
    format!("rule {name}")
}

pub fn rule_name(form: &str) -> String {
    let Some(rest) = form.find('(').and_then(|open| form[open + 1..].trim_start().strip_prefix("rule")).filter(|rest| rest.starts_with(|c: char| c.is_ascii_whitespace())) else {
        return String::new();
    };
    let rest = rest.trim_start();
    let Some(quoted) = rest.strip_prefix('"') else {
        return rest.chars().take_while(|c| !c.is_ascii_whitespace() && *c != '(' && *c != ')').collect();
    };
    let mut name = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next().filter(|c| *c != '"') {
        name.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
    }
    name
}

fn line_end(text: &str, from: usize) -> usize {
    text[from..].find('\n').map_or(text.len(), |at| from + at + 1)
}

fn form_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let (mut at, mut depth) = (start, 0);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
            }
            b'#' => at = line_end(text, at) - 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    at += 1;
                    break;
                }
            }
            _ => {}
        }
        at += 1;
    }
    at = at.min(bytes.len());
    while at < bytes.len() && bytes[at] != b'\n' && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    if bytes.get(at) == Some(&b'\n') { at + 1 } else { at }
}

pub fn split_rules(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut pending = String::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if c == '#' {
            let end = line_end(text, at);
            pending += &text[at..end];
            at = end;
        } else if c != '(' {
            pending.push(c);
            at += c.len_utf8();
        } else {
            let end = form_end(text, at);
            let form = &text[at..end];
            let name = rule_name(form);
            let key = if !name.is_empty() {
                rule_key(&name)
            } else if form.starts_with("(version") {
                "version".to_string()
            } else {
                format!("form {form}")
            };
            parts.push(Part { key, text: format!("{}{form}", pending.trim_start_matches(BLANK)) });
            pending.clear();
            at = end;
        }
    }
    let trailing = pending.trim_start_matches(BLANK);
    if !trailing.is_empty() {
        parts.push(Part { key: "trailing".to_string(), text: trailing.to_string() });
    }
    parts
}

fn join(parts: &[Part]) -> String {
    let texts: Vec<String> = parts.iter().map(|part| if part.text.is_empty() || part.text.ends_with('\n') { part.text.clone() } else { format!("{}\n", part.text) }).collect();
    texts.join("\n")
}

fn by_key(parts: &[Part]) -> Value {
    Value::Object(parts.iter().map(|part| (part.key.clone(), Value::from(part.text.trim_matches(BLANK)))).collect())
}

pub fn merge_rules(base: &str, ours: &str, theirs: &str, conflicts: &mut Vec<Conflict>) -> String {
    let [plain_base, plain_ours, plain_theirs] = [base, ours, theirs].map(|text| text.trim_matches(BLANK));
    if plain_ours == plain_theirs || plain_theirs == plain_base {
        return ours.to_owned();
    }
    if plain_ours == plain_base {
        return theirs.to_owned();
    }
    let [base, ours, theirs] = [base, ours, theirs].map(split_rules);
    let mut found = Vec::new();
    let merged = merge_json(&by_key(&base), &by_key(&ours), &by_key(&theirs), &mut found, "");
    conflicts.extend(found.into_iter().map(|conflict| Conflict { path: conflict.path.trim_start_matches('/').to_owned(), ..conflict }));
    let mut order: Vec<&str> = ours.iter().map(|part| part.key.as_str()).collect();
    for (index, part) in theirs.iter().enumerate().filter(|(_, part)| !ours.iter().any(|own| own.key == part.key)) {
        let after = theirs[..index].iter().rev().find_map(|before| order.iter().position(|key| *key == before.key));
        let at = after.map_or(if index == 0 { 0 } else { order.len() }, |at| at + 1);
        order.insert(at, &part.key);
    }
    let parts: Vec<Part> = order.into_iter().filter_map(|key| Some(Part { key: key.to_owned(), text: merged.get(key)?.as_str()?.to_owned() })).collect();
    join(&parts)
}

fn take_header(part: &mut Part) -> String {
    let (mut at, mut last_blank) = (0, None);
    while at < part.text.len() {
        let end = line_end(&part.text, at);
        let line = part.text[at..end].trim_start();
        if line.is_empty() {
            last_blank = Some(end);
        } else if !line.starts_with('#') {
            break;
        }
        at = end;
    }
    let Some(blank) = last_blank else { return String::new() };
    let rest = part.text.split_off(blank);
    std::mem::replace(&mut part.text, rest).trim_end().to_string()
}

pub fn edit_rules(text: &str, upserts: &[String], removes: &[String], insert: Insert) -> String {
    let removed: Vec<String> = removes.iter().map(|name| rule_key(name)).collect();
    let mut parts = split_rules(text);
    parts.retain(|part| !removed.contains(&part.key));
    if parts.first().is_none_or(|part| part.key != "version") {
        parts.insert(0, Part { key: "version".to_string(), text: "(version 2)\n".to_string() });
    }
    let end = if parts.last().is_some_and(|part| part.key == "trailing") { parts.len() - 1 } else { parts.len() };
    let mut at = match insert {
        Insert::First => 1,
        Insert::Last => end,
        Insert::Before(name) => parts.iter().position(|part| part.key == rule_key(name)).unwrap_or(end),
    };
    let mut header_taken = false;
    for text in upserts {
        let key = rule_key(&rule_name(text));
        if let Some(part) = parts.iter_mut().find(|part| part.key == key) {
            let comments = part.text.find('(').map_or("", |form| &part.text[..form]);
            part.text = format!("{comments}{text}");
            continue;
        }
        if insert == Insert::First && !header_taken && parts.len() > 1 {
            let header = take_header(&mut parts[1]);
            if !header.is_empty() {
                parts[0].text = format!("{}\n\n{header}\n", parts[0].text.trim_end());
            }
        }
        header_taken = true;
        parts.insert(at, Part { key, text: text.clone() });
        at += 1;
    }
    join(&parts)
}

pub fn order_rules(text: &str, names: &[&str]) -> String {
    let wanted: Vec<String> = names.iter().map(|name| rule_key(name)).collect();
    let mut parts = split_rules(text);
    let places: Vec<usize> = (0..parts.len()).filter(|&at| wanted.contains(&parts[at].key)).collect();
    let mut sorted: Vec<Part> = places.iter().map(|&at| parts[at].clone()).collect();
    sorted.sort_by_key(|part| wanted.iter().position(|key| *key == part.key));
    if places.iter().zip(&sorted).all(|(&at, part)| parts[at].key == part.key) {
        return text.to_owned();
    }
    let header = take_header(&mut parts[places[0]]);
    if !header.is_empty() {
        let first = parts[places[0]].clone();
        sorted.iter_mut().filter(|part| part.key == first.key).take(1).for_each(|part| part.text.clone_from(&first.text));
        sorted[0].text = format!("{header}\n\n{}", sorted[0].text);
    }
    for (at, part) in places.into_iter().zip(sorted) {
        parts[at] = part;
    }
    join(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "(version 1)\n\n# Header\n\n# near one\n(rule one\n\t(constraint clearance (min 1mm)) # (\n)\n(rule \"t (w) o\" (constraint track_width (min 2mm)))\n\n# tail\n";
    const NEW: &str = "(rule \"new\"\n\t(constraint clearance (min 3mm))\n)\n";

    #[test]
    fn parts_keep_their_comments_and_names() {
        let keys: Vec<String> = split_rules(FILE).into_iter().map(|part| part.key).collect();
        assert_eq!(keys, ["version", "rule one", "rule t (w) o", "trailing"]);
    }

    #[test]
    fn a_new_rule_goes_before_the_trailing_comment() {
        let edited = edit_rules(FILE, &[NEW.to_string()], &["one".to_string()], Insert::Last);
        assert_eq!(edited, format!("(version 1)\n\n(rule \"t (w) o\" (constraint track_width (min 2mm)))\n\n{NEW}\n# tail\n"));
    }

    #[test]
    fn a_rule_put_first_leaves_the_header_on_top() {
        let edited = edit_rules(FILE, &[NEW.to_string()], &[], Insert::First);
        assert!(edited.starts_with(&format!("(version 1)\n\n# Header\n\n{NEW}\n# near one\n(rule one\n")), "{edited}");
    }

    #[test]
    fn rules_change_places_while_the_header_and_other_parts_stay() {
        assert_eq!(order_rules(FILE, &["one", "t (w) o"]), FILE);
        let text = format!("{FILE}\n{NEW}");
        let ordered = order_rules(&text, &["new", "one"]);
        let at = |part: &str| ordered.find(part).unwrap_or_else(|| panic!("{part} in {ordered}"));
        let places = [at("# Header"), at("(rule \"new\""), at("# near one\n(rule one"), at("(rule one")];
        assert!(places.is_sorted(), "{ordered}");
        assert_eq!(split_rules(&ordered).len(), split_rules(&text).len(), "{ordered}");
    }

    #[test]
    fn a_replaced_rule_keeps_its_place_and_comments() {
        let edited = edit_rules(FILE, &["(rule \"one\"\n)\n".to_string()], &[], Insert::Last);
        assert!(edited.contains("# near one\n(rule \"one\"\n)\n\n(rule \"t (w) o\""), "{edited}");
    }

    #[test]
    fn both_sides_edits_of_the_rules_stay_and_the_same_rule_is_reported() {
        let rule = |name: &str, min: u8| format!("(rule {name}\n\t(constraint clearance (min {min}mm))\n)\n");
        let file = |rules: &[String]| format!("(version 1)\n\n{}", rules.join("\n"));
        let base = file(&[rule("a", 1), rule("b", 1), rule("c", 1)]);
        let ours = file(&[rule("a", 2), rule("b", 2), rule("c", 1)]);
        let theirs = file(&[rule("a", 1), rule("new", 5), rule("b", 3)]);
        let mut conflicts = Vec::new();
        assert_eq!(merge_rules(&base, &ours, &theirs, &mut conflicts), file(&[rule("a", 2), rule("new", 5), rule("b", 2)]));
        assert_eq!(conflicts.iter().map(|conflict| conflict.path.as_str()).collect::<Vec<_>>(), ["rule b"]);
    }

    #[test]
    fn settings_merge_per_key_and_net_class_and_a_deletion_stays_deleted() {
        let file = |clearance: f64, width: f64, more: Value| serde_json::json!({ "classes": [{ "name": "Default", "clearance": clearance, "width": width }, more], "gone": null, "list": [1, 2] });
        let base = file(0.2, 0.2, serde_json::json!({ "name": "HS", "width": 1 }));
        let ours = file(0.3, 0.2, serde_json::json!({ "name": "HS", "width": 1.0 }));
        let mut theirs = file(0.2, 0.5, serde_json::json!({ "name": "PWR", "width": 2 }));
        theirs["list"] = serde_json::json!([3]);
        let mut merged = file(0.3, 0.5, serde_json::json!({ "name": "PWR", "width": 2 }));
        merged["list"] = serde_json::json!([3]);
        let mut conflicts = Vec::new();
        assert_eq!(merge_json(&base, &ours, &theirs, &mut conflicts, ""), merged);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        theirs["classes"][0]["clearance"] = 0.4.into();
        assert_eq!(merge_json(&base, &ours, &theirs, &mut conflicts, "")["classes"][0]["clearance"], 0.3);
        assert_eq!(conflicts[0].path, "/classes/[name=Default]/clearance");
    }
}
