use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

const NAMES_SHOWN: usize = 24;
const SKIPS: usize = 3;
const VISITS: usize = 50_000;
const OFFERED: usize = 6;
const HITS: usize = 64;
const WRAPPERS: [&str; 3] = ["/params/snapshot", "/result", "/snapshot"];

#[derive(serde::Serialize)]
#[serde(untagged)]
pub(crate) enum Selection {
    One(String),
    Many(Vec<String>),
}

fn valid_pointer(path: &str) -> bool {
    path.starts_with('/') && path.split('~').skip(1).all(|part| part.starts_with(['0', '1']))
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn unescape(part: &str) -> String {
    part.replace("~1", "/").replace("~0", "~")
}

fn pointer_of(keys: &[String]) -> String {
    keys.iter().map(|key| format!("/{}", escape(key))).collect()
}

fn escaped_tildes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('~') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        out.push_str(if after.starts_with(['0', '1']) { "~" } else { "~0" });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn dotted(text: &str) -> Option<String> {
    if !text.chars().all(|c| c.is_alphanumeric() || "_-.[]*$:".contains(c)) {
        return None;
    }
    let rest = ["params.snapshot.", "snapshot.", "result."].iter().find_map(|prefix| text.strip_prefix(prefix)).unwrap_or(text);
    let flat = rest.replace('[', ".").replace(']', "");
    let parts: Vec<&str> = flat.split('.').collect();
    if parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    Some(parts.iter().map(|part| format!("/{}", escape(part))).collect())
}

fn suggestion(text: &str) -> Option<String> {
    if text.starts_with('/') {
        let fixed = escaped_tildes(text);
        return (fixed != text).then_some(fixed);
    }
    dotted(text)
}

impl Selection {
    pub(crate) fn parse(value: &Value) -> Result<Self, String> {
        const RULE: &str = "Escape ~ as ~0 and / as ~1.";
        match value {
            Value::Array(paths) if (1..=8).contains(&paths.len()) => {
                let mut bad = Vec::new();
                let mut tries = Vec::new();
                for (index, path) in paths.iter().enumerate() {
                    if path.as_str().is_some_and(valid_pointer) {
                        continue;
                    }
                    bad.push(index);
                    if let Some(fix) = path.as_str().and_then(suggestion) {
                        tries.push(format!("[{index}] {fix}"));
                    }
                }
                if !bad.is_empty() {
                    let mut error = format!("do: invalid select indices {bad:?}. Use paths like /parts/0 or /parts/*/id. {RULE}");
                    if !tries.is_empty() {
                        error.push_str(&format!(" Try {}.", tries.join(", ")));
                    }
                    return Err(error);
                }
                Ok(Self::Many(paths.iter().filter_map(Value::as_str).map(str::to_owned).collect()))
            }
            Value::Array(_) => Err("do: select takes 1 to 8 JSON pointers.".to_owned()),
            _ => match value.as_str() {
                Some(path) if valid_pointer(path) => Ok(Self::One(path.to_owned())),
                other => {
                    let mut error = format!("do: select takes a JSON pointer like /parts/0 or a list of pointers. {RULE}");
                    if let Some(fix) = other.and_then(suggestion) {
                        error.push_str(&format!(" Try {fix}."));
                    }
                    Err(error)
                }
            },
        }
    }
}

#[derive(serde::Serialize)]
#[serde(untagged)]
pub(super) enum Selected<'a> {
    Field(&'a Value),
    Rows(Vec<Selected<'a>>),
}

fn excerpt(text: &str) -> String {
    if text.len() <= 128 {
        text.to_owned()
    } else {
        format!("{}…", &text[..text.floor_char_boundary(128)])
    }
}

fn brief_parts(value: &Value) -> Option<(&Value, &Value)> {
    let map = value.as_object().filter(|map| map.len() == 3 && map.get("$kelvin").is_some_and(|tag| tag == "brief"))?;
    Some((map.get("summary")?, map.get("details")?))
}

fn child<'v>(node: &'v Value, key: &str) -> Option<&'v Value> {
    match node {
        Value::Object(map) => map.get(key),
        Value::Array(rows) => {
            let canonical = key.bytes().all(|b| b.is_ascii_digit()) && (key.len() == 1 || !key.starts_with('0'));
            canonical.then(|| key.parse::<usize>().ok().and_then(|index| rows.get(index))).flatten()
        }
        _ => None,
    }
}

fn split_wildcard(path: &str) -> (&str, &str) {
    for (at, _) in path.match_indices('/') {
        let end = path[at + 1..].find('/').map_or(path.len(), |next| at + 1 + next);
        if &path[at..end] == "/*" {
            return (&path[..at], &path[at..]);
        }
    }
    (path, "")
}

struct Hit<'v> {
    keys: Vec<String>,
    value: &'v Value,
    summary: Option<usize>,
}

struct Search<'v> {
    wanted: Vec<String>,
    keys: Vec<String>,
    hits: Vec<Hit<'v>>,
    visits: usize,
}

impl<'v> Search<'v> {
    fn visit(&mut self, node: &'v Value, matched: usize, skips: usize, summary: Option<usize>) {
        self.visits += 1;
        if self.visits > VISITS || self.hits.len() >= HITS {
            return;
        }
        let Some(first) = self.wanted.get(matched).cloned() else {
            self.hits.push(Hit { keys: self.keys.clone(), value: node, summary });
            return;
        };
        if let Some(found) = child(node, &first) {
            self.keys.push(first);
            self.visit(found, matched + 1, skips, summary);
            self.keys.pop();
        }
        let Value::Object(map) = node else { return };
        if skips == 0 {
            return;
        }
        let brief = brief_parts(node).is_some();
        for (key, value) in map.iter().filter(|(_, value)| value.is_object()) {
            let under = if brief && key == "summary" && summary.is_none() { Some(self.keys.len()) } else { summary };
            self.keys.push(key.clone());
            self.visit(value, matched, skips - 1, under);
            self.keys.pop();
        }
    }
}

enum Found<'v> {
    None,
    One(&'v Value, String),
    Several(Vec<String>),
}

fn within(short: &[String], long: &[String]) -> bool {
    let mut rest = long.iter();
    short.iter().all(|key| rest.any(|other| other == key))
}

fn relocate<'v>(node: &'v Value, head: &str) -> Found<'v> {
    let mut search = Search { wanted: head[1..].split('/').map(unescape).collect(), keys: Vec::new(), hits: Vec::new(), visits: 0 };
    search.visit(node, 0, SKIPS, None);
    let all = search.hits;
    let hits: Vec<&Hit> = all
        .iter()
        .filter(|hit| !all.iter().any(|near| near.keys.len() < hit.keys.len() && within(&near.keys, &hit.keys)))
        .collect();
    let mut kept: Vec<&Hit> = hits
        .iter()
        .copied()
        .filter(|hit| {
            let Some(at) = hit.summary else { return true };
            let mut twin = hit.keys.clone();
            twin[at] = "details".to_owned();
            !hits.iter().any(|other| other.keys == twin && other.value == hit.value)
        })
        .collect();
    kept.sort_by_key(|hit| pointer_of(&hit.keys));
    match kept.as_slice() {
        [] => Found::None,
        [hit] => Found::One(hit.value, pointer_of(&hit.keys)),
        many => Found::Several(many.iter().map(|hit| pointer_of(&hit.keys)).collect()),
    }
}

pub(super) struct Reader<'a> {
    id: &'a str,
    details: bool,
    pub(super) resolved: Map<String, Value>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(id: &'a str, details: bool) -> Self {
        Self { id, details, resolved: Map::new() }
    }

    pub(super) fn field<'v>(&mut self, root: &'v Value, asked: &str) -> Result<Selected<'v>, String> {
        let path = self.unwrapped(root, asked)?;
        let mut seen = BTreeSet::new();
        let selected = self.walk(root, path, "", "", &mut seen)?;
        if !seen.is_empty() && (seen.len() != 1 || !seen.contains(asked)) {
            let mut used: Vec<Value> = seen.into_iter().map(Value::String).collect();
            self.resolved.insert(asked.to_owned(), if used.len() == 1 { used.remove(0) } else { Value::Array(used) });
        }
        Ok(selected)
    }

    fn unwrapped<'p>(&self, root: &Value, asked: &'p str) -> Result<&'p str, String> {
        let mut path = asked;
        for _ in 0..WRAPPERS.len() + 1 {
            let details = self.details.then_some("/details");
            let Some(stripped) = WRAPPERS.iter().copied().chain(details).find_map(|wrapper| {
                let rest = path.strip_prefix(wrapper).filter(|rest| rest.starts_with('/'))?;
                let key = wrapper[1..].split('/').next()?;
                root.get(key).is_none().then_some(rest)
            }) else {
                break;
            };
            path = stripped;
        }
        if self.details && root.get("summary").is_none() && path.strip_prefix("/summary").is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
            let names = root.as_object().map(|map| map.keys().take(12).map(|key| escape(key)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            return Err(format!("{} keeps the details of a brief. Its summary is what the reply showed and was not kept. Select the details fields from the root: {names}", self.id));
        }
        Ok(path)
    }

    fn walk<'v>(&self, node: &'v Value, path: &str, prefix: &str, used: &str, seen: &mut BTreeSet<String>) -> Result<Selected<'v>, String> {
        let id = self.id;
        let mut node = node;
        let mut used = used.to_owned();
        let mut start = 0;
        for end in path.match_indices('/').skip(1).map(|(i, _)| i).chain([path.len()]) {
            let component = &path[start..end];
            if component == "/*" && let Value::Array(rows) = node {
                used.push_str("/*");
                if end == path.len() {
                    seen.insert(used);
                    return Ok(Selected::Field(node));
                }
                let parent = excerpt(&format!("{prefix}{}", &path[..start]));
                return rows.iter().enumerate().map(|(i, row)| self.walk(row, &path[end..], &format!("{parent}/{i}"), &used, seen)).collect::<Result<_, _>>().map(Selected::Rows);
            }
            if let Some(found) = node.pointer(component) {
                node = found;
                used.push_str(component);
                start = end;
                continue;
            }
            let (head, rest) = split_wildcard(&path[start..]);
            if !head.is_empty() && node.is_object() {
                match relocate(node, head) {
                    Found::One(found, pointer) => {
                        used.push_str(&pointer);
                        if rest.is_empty() {
                            seen.insert(used);
                            return Ok(Selected::Field(found));
                        }
                        return self.walk(found, rest, &format!("{prefix}{}{head}", &path[..start]), &used, seen);
                    }
                    Found::Several(pointers) => {
                        let shown = pointers.iter().take(OFFERED).map(|pointer| excerpt(&format!("{used}{pointer}{rest}"))).collect::<Vec<_>>().join(", ");
                        let more = if pointers.len() > OFFERED { format!(", and {} more", pointers.len() - OFFERED) } else { String::new() };
                        return Err(format!("{id} has no {}. {} paths end that way: {shown}{more}. Select one of them.", excerpt(&format!("{prefix}{path}")), pointers.len()));
                    }
                    Found::None => {}
                }
            }
            let root = start == 0 && prefix.is_empty();
            let parent = if root { "root".to_owned() } else { format!("{prefix}{}", &path[..start]) };
            let available = match node {
                Value::Object(map) if map.is_empty() => "an empty object".to_owned(),
                Value::Object(map) => {
                    let named = brief_parts(node).is_some();
                    let mut names = map.keys().filter(|key| !named || *key != "$kelvin").take(NAMES_SHOWN).map(|key| excerpt(&escape(key))).collect::<Vec<_>>().join(", ");
                    if map.len() > NAMES_SHOWN {
                        names.push_str(&format!(", and {} more", map.len() - NAMES_SHOWN));
                    }
                    if named {
                        names.push_str(" (a brief: details has the full data, summary what the reply showed)");
                    }
                    names
                }
                Value::Array(rows) if rows.is_empty() => "an empty array".to_owned(),
                Value::Array(rows) => format!("array indices 0 through {}", rows.len() - 1),
                _ if root => return Err(format!("{id} has no fields. Use do {{job:\"{id}\",from:0}} for the value. Return objects directly without JSON.stringify to keep fields.")),
                _ => "a single value without fields".to_owned(),
            };
            return Err(format!("{id} has no {}. At {}: {}", excerpt(&format!("{prefix}{path}")), excerpt(&parent), if available.len() > 512 { format!("{}…", &available[..available.floor_char_boundary(512)]) } else { available }));
        }
        seen.insert(used);
        Ok(Selected::Field(node))
    }
}

fn javascript(keys: &[String]) -> String {
    keys.iter()
        .map(|key| {
            let word = key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$') && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
            if word {
                format!(".{key}")
            } else if !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) {
                format!("[{key}]")
            } else {
                format!("[{}]", json!(key))
            }
        })
        .collect()
}

fn find_briefs(value: &Value, keys: &mut Vec<String>, found: &mut Vec<Vec<String>>) {
    if found.len() >= 8 || keys.len() > 4 {
        return;
    }
    if brief_parts(value).is_some() {
        found.push(keys.clone());
        return;
    }
    let children: Vec<(String, &Value)> = match value {
        Value::Object(map) => map.iter().map(|(key, value)| (key.clone(), value)).collect(),
        Value::Array(rows) => rows.iter().take(3).enumerate().map(|(index, value)| (index.to_string(), value)).collect(),
        _ => return,
    };
    for (key, value) in children {
        keys.push(key);
        find_briefs(value, keys, found);
        keys.pop();
    }
}

pub(super) fn briefs_hint(full: &str) -> Option<String> {
    let value: Value = serde_json::from_str(full).ok()?;
    let mut found = Vec::new();
    find_briefs(&value, &mut Vec::new(), &mut found);
    let first = found.first()?;
    let at = pointer_of(first);
    let (_, details) = brief_parts(first.iter().try_fold(&value, |node, key| child(node, key))?)?;
    let object = details.as_object();
    let names: Vec<&str> = object.map(|map| map.keys().take(4).map(String::as_str).collect()).unwrap_or_default();
    let biggest = object.and_then(|map| map.iter().max_by_key(|(_, field)| field.to_string().len())).map(|(key, _)| escape(key));
    let select = match &biggest {
        Some(key) => format!("Select {at}/details/{key} or the shorter {at}/{key}"),
        None => format!("Select {at}/details"),
    };
    let keys = if names.is_empty() { String::new() } else { format!(" (keys: {})", names.join(", ")) };
    let also = if found.len() > 1 { format!(" {} more briefs.", found.len() - 1) } else { String::new() };
    let mut inside = first.clone();
    inside.push("details".to_owned());
    Some(format!("reads the original. {at} is a brief: full data is {at}/details{keys}. {select}; in code params.snapshot{}.{also}", javascript(&inside)))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::do_keys::{Keys, Selection, take_kept};

    fn brief(summary: Value, details: Value) -> Value {
        json!({"$kelvin": "brief", "summary": summary, "details": details})
    }

    fn nested() -> Value {
        json!({
            "check": brief(json!({"drc": {"errors": 1, "count": 2}}), json!({"drc": {"errors": 1, "rules": [{"rule": "clearance", "n": 2}]}, "erc": {"errors": 0}})),
            "parts": [{"reference": "R1"}, {"reference": "C1"}],
        })
    }

    fn read(value: &Value, path: &str) -> Result<Value, String> {
        let mut keys = Keys::default();
        let id = keys.store_kept(value.to_string());
        keys.read_kept(&id, 0, Some(&Selection::One(path.to_owned())))
    }

    fn used(page: &Value, asked: &str) -> Value {
        page["resolved"][asked].clone()
    }

    #[test]
    fn a_path_that_skips_a_brief_wrapper_reads_its_details_and_names_the_path_used() {
        let rules = json!([{"rule": "clearance", "n": 2}]);
        let exact = read(&nested(), "/check/details/drc/rules").unwrap();
        assert_eq!(exact["result"], rules);
        assert!(exact.get("resolved").is_none(), "{exact}");
        for asked in ["/check/drc/rules", "/drc/rules", "/result/check/drc/rules", "/snapshot/check/drc/rules", "/params/snapshot/check/drc/rules", "/result/check/details/drc/rules"] {
            let page = read(&nested(), asked).unwrap();
            assert_eq!(page["result"], rules, "{asked}");
            assert_eq!(page["select"], asked);
            assert_eq!(used(&page, asked), json!("/check/details/drc/rules"), "{page}");
        }
        let twin = read(&nested(), "/check/drc/errors").unwrap();
        assert_eq!((&twin["result"], used(&twin, "/check/drc/errors")), (&json!(1), json!("/check/details/drc/errors")), "{twin}");
        let only_summary = read(&nested(), "/check/drc/count").unwrap();
        assert_eq!(used(&only_summary, "/check/drc/count"), json!("/check/summary/drc/count"), "{only_summary}");
    }

    #[test]
    fn an_exact_path_wins_and_an_explicit_summary_or_details_is_never_swapped() {
        let both = json!({"drc": {"x": 1}, "check": {"drc": {"x": 2}}});
        let exact = read(&both, "/drc/x").unwrap();
        assert_eq!(exact["result"], 1);
        assert!(exact.get("resolved").is_none(), "{exact}");
        let wrapped = json!({"result": {"y": 1}, "y": 2});
        assert_eq!(read(&wrapped, "/result/y").unwrap()["result"], 1);
        let swapped = read(&nested(), "/check/summary/drc/rules").unwrap_err();
        assert!(swapped.contains("has no /check/summary/drc/rules. At /check/summary/drc:") && swapped.contains("count") && swapped.contains("errors"), "{swapped}");
        let stripped = read(&json!({"y": 2}), "/result/y").unwrap();
        assert_eq!((&stripped["result"], used(&stripped, "/result/y")), (&json!(2), json!("/y")));
        let child_missing = read(&json!({"result": {"x": 1}, "y": 2}), "/result/y").unwrap_err();
        assert!(child_missing.contains("has no /result/y. At /result: x"), "{child_missing}");
        let differing = json!({"b": brief(json!({"n": 1}), json!({"n": 9}))});
        let error = read(&differing, "/b/n").unwrap_err();
        assert!(error.contains("2 paths end that way: /b/details/n, /b/summary/n"), "{error}");
        assert!(read(&differing, "/b/details/n").unwrap()["result"] == 9 && read(&differing, "/b/summary/n").unwrap()["result"] == 1);
    }

    #[test]
    fn an_ambiguous_or_distant_path_names_the_exact_paths_and_picks_none() {
        let twins = json!({"drc": {"errors": 0}, "erc": {"errors": 0}});
        let error = read(&twins, "/errors").unwrap_err();
        assert!(error.contains("2 paths end that way: /drc/errors, /erc/errors. Select one of them."), "{error}");
        let deep = json!({"a": {"b": {"c": {"d": {"e": 1}}}}});
        assert_eq!(used(&read(&deep, "/d/e").unwrap(), "/d/e"), json!("/a/b/c/d/e"));
        assert!(read(&deep, "/e").unwrap_err().contains("has no /e. At root: a"));
        let nearest = json!({"check": brief(json!({"board": {"layers": 2}}), json!({"board": {"layers": 2}, "summary": {"board": {"layers": 4}}}))});
        let page = read(&nearest, "/check/board/layers").unwrap();
        assert_eq!((&page["result"], used(&page, "/check/board/layers")), (&json!(2), json!("/check/details/board/layers")), "{page}");
        let apart = json!({"a": {"x": 1}, "b": {"c": {"x": 2}}});
        assert!(read(&apart, "/x").unwrap_err().contains("2 paths end that way: /a/x, /b/c/x"));
        let rows = json!({"parts": [{"reference": "R1"}]});
        assert!(read(&rows, "/reference").unwrap_err().contains("has no /reference. At root: parts"));
        assert!(read(&nested(), "/missing").unwrap_err().contains("At root: check, parts"));
        let many: Value = (0..9).map(|n| (format!("k{n}"), json!({"errors": n}))).collect::<serde_json::Map<_, _>>().into();
        let error = read(&many, "/errors").unwrap_err();
        assert!(error.contains("9 paths end that way: /k0/errors, /k1/errors, /k2/errors, /k3/errors, /k4/errors, /k5/errors, and 3 more"), "{error}");
    }

    #[test]
    fn rows_keys_with_slashes_and_tildes_and_batches_resolve_one_by_one() {
        let rows = json!({"rows": [{"c": brief(json!({"n": 1}), json!({"hits": [1]}))}, {"c": brief(json!({"n": 2}), json!({"hits": [2, 3]}))}]});
        let page = read(&rows, "/rows/*/c/hits").unwrap();
        assert_eq!(page["result"], json!([[1], [2, 3]]));
        assert_eq!(used(&page, "/rows/*/c/hits"), json!("/rows/*/c/details/hits"));
        let escaped = json!({"A/B": {"~x": brief(json!({}), json!({"hits": [7]}))}});
        assert_eq!(used(&read(&escaped, "/A~1B/~0x/hits").unwrap(), "/A~1B/~0x/hits"), json!("/A~1B/~0x/details/hits"));
        let mut keys = Keys::default();
        let id = keys.store_kept(rows.to_string());
        let both = Selection::parse(&json!(["/rows/*/c/hits", "/rows/0/c/details/hits", "/rows/*/c/summary/n"])).unwrap();
        let page = keys.read_kept(&id, 0, Some(&both)).unwrap();
        assert_eq!(page["result"], json!([[[1], [2, 3]], [1], [1, 2]]));
        assert_eq!(page["resolved"], json!({"/rows/*/c/hits": "/rows/*/c/details/hits"}));
        let none = json!({"rows": []});
        let empty = read(&none, "/rows/*/x").unwrap();
        assert_eq!(empty["result"], json!([]));
        assert!(empty.get("resolved").is_none(), "{empty}");
    }

    #[test]
    fn the_details_of_a_top_level_brief_answer_the_shapes_the_reply_suggested_and_never_its_lost_summary() {
        let details = json!({"drc": {"rules": [{"rule": "clearance"}]}});
        let mut reply = json!({"result": {"drc": {"rules": [{"rule": "clearance"}]}}, "detail_bytes": 40, "result_kept": details.to_string()});
        let mut keys = Keys::default();
        take_kept(&mut reply, &mut keys);
        assert!(reply["hint"].as_str().unwrap().contains("select:\"/drc/rules\""), "{reply}");
        for asked in ["/details/drc/rules", "/result/drc/rules", "/result/details/drc/rules"] {
            let page = keys.read_kept("r1", 0, Some(&Selection::One(asked.to_owned()))).unwrap();
            assert_eq!(page["result"], json!([{"rule": "clearance"}]), "{asked}");
            assert_eq!(page["resolved"][asked], json!("/drc/rules"));
        }
        let lost = keys.read_kept("r1", 0, Some(&Selection::One("/summary/drc".to_owned()))).unwrap_err();
        assert!(lost.contains("keeps the details of a brief") && lost.ends_with(": drc"), "{lost}");
        let plain = read(&details, "/details/drc/rules").unwrap_err();
        assert!(plain.contains("has no /details/drc/rules. At root: drc"), "{plain}");
    }

    #[test]
    fn a_nested_brief_hint_names_the_select_paths_and_the_snapshot_path_and_keeps_the_original() {
        let full = nested();
        let mut reply = json!({"result": {"check": {"drc": {"errors": 1}}}, "result_bytes": 900, "nested_briefs": true, "result_kept": full.to_string()});
        let mut keys = Keys::default();
        take_kept(&mut reply, &mut keys);
        let hint = reply["hint"].as_str().unwrap();
        for part in ["/check is a brief", "/check/details (keys: drc, erc)", "/check/details/drc or the shorter /check/drc", "params.snapshot.check.details", "snapshot:\"r1\""] {
            assert!(hint.contains(part), "{part}: {hint}");
        }
        assert!(reply.get("nested_briefs").is_none() && reply.get("result_kept").is_none(), "{reply}");
        assert_eq!(keys.snapshot("r1").unwrap(), full);
        let mut quoted = json!({"nested_briefs": true, "result_kept": json!({"rows": [{"a b": brief(json!(1), json!({"x": 1}))}]}).to_string()});
        take_kept(&mut quoted, &mut keys);
        let hint = quoted["hint"].as_str().unwrap();
        assert!(hint.contains("/rows/0/a b is a brief") && hint.contains("params.snapshot.rows[0][\"a b\"].details"), "{hint}");
    }
}
