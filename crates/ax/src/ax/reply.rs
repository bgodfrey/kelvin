use kelvin_engine::ax::{AxError, Fault, Hint, toon};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub(super) fn trimmed(mut value: Value, from: usize, limit: usize) -> (Value, bool) {
    fn page(value: &mut Value, from: usize, limit: usize, depth: usize) -> bool {
        match value {
            Value::Object(fields) => {
                let mut more = false;
                for field in fields.values_mut() {
                    more |= page(field, from, limit, depth + 1);
                }
                more
            }
            Value::Array(rows) if rows.len() > limit => {
                if depth > 1 && rows.len() <= 4 && rows.iter().all(Value::is_number) {
                    return false;
                }
                let total = rows.len();
                let shown: Vec<_> = std::mem::take(rows).into_iter().skip(from).take(limit).collect();
                let end = from.saturating_add(shown.len());
                *value = serde_json::json!({"showing":format!("{} of {total}", shown.len()), "from":from, "items":shown});
                end < total
            }
            Value::Array(rows) => {
                let mut more = false;
                for row in rows {
                    more |= page(row, from, limit, depth + 1);
                }
                more
            }
            _ => false,
        }
    }
    let more = page(&mut value, from, limit, 0);
    (value, more)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Toon,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Mcp,
    Shell,
    Do,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Out {
    pub format: Format,
    pub syntax: Syntax,
}

#[derive(Serialize)]
struct Next {
    next: Vec<NextRow>,
}

#[derive(Serialize)]
struct NextRow {
    call: String,
    why: &'static str,
}

#[derive(Serialize)]
struct WithNext<'a, T: ?Sized> {
    #[serde(flatten)]
    body: &'a T,
    next: Vec<JsonHint<'a>>,
}

#[derive(Serialize)]
struct JsonHint<'a> {
    tool: &'static str,
    args: Map<String, Value>,
    why: &'a str,
}

impl Out {
    pub fn hints(&self, next: &[Hint], keep: impl Fn(&Hint) -> bool) -> Vec<Hint> {
        match self.syntax {
            Syntax::Shell => next.to_vec(),
            Syntax::Mcp | Syntax::Do => next.iter().filter(|hint| keep(hint)).cloned().collect(),
        }
    }

    pub fn text<T: Serialize + ?Sized>(&self, body: &T, next: &[Hint]) -> String {
        let next: Vec<&Hint> = next.iter().filter(|hint| self.surface_call(hint).is_some()).collect();
        match self.format {
            Format::Toon => {
                let mut text = toon::to_string(body);
                if !next.is_empty() {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    let next = next.iter().map(|hint| NextRow { call: self.call(hint), why: hint.why }).collect();
                    text.push_str(&toon::to_string(&Next { next }));
                }
                text
            }
            Format::Json if next.is_empty() => serde_json::to_string(body).expect("replies serialize"),
            Format::Json => {
                let next = next.iter().filter_map(|hint| self.surface_call(hint).map(|(tool, args)| JsonHint { tool, args, why: hint.why })).collect();
                serde_json::to_string(&WithNext { body, next }).expect("replies with hints are maps")
            }
        }
    }

    pub fn error(&self, error: &AxError) -> String {
        self.text(error, &error.next)
    }

    pub fn call(&self, hint: &Hint) -> String {
        if self.syntax == Syntax::Shell {
            return shell_call(hint);
        }
        match self.surface_call(hint) {
            Some((tool, args)) if args.is_empty() => tool.to_owned(),
            Some((tool, args)) => {
                let named = |name: &str| hint.args.iter().position(|(given, _)| *given == name).unwrap_or(usize::MAX);
                let mut args: Vec<(&String, &Value)> = args.iter().collect();
                args.sort_by_key(|(name, _)| named(name));
                format!("{tool} {{{}}}", args.iter().map(|(name, value)| format!("{name}: {}", if name.as_str() == "undo" { value.to_string() } else { flow(value) })).collect::<Vec<_>>().join(", "))
            }
            None => String::new(),
        }
    }

    fn surface_call(&self, hint: &Hint) -> Option<(&'static str, Map<String, Value>)> {
        let given = || hint.args.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect::<Map<String, Value>>();
        let one = |name: &str, value: Value| [(name.to_owned(), value)].into_iter().collect::<Map<String, Value>>();
        match self.syntax {
            Syntax::Shell => Some((hint.tool, given())),
            Syntax::Mcp => Some(script_of(hint).map_or_else(|| (hint.tool, given()), |code| ("execute", one("code", code.into())))),
            Syntax::Do => {
                let arg = |name: &str| hint.args.iter().find(|(key, _)| *key == name).map(|(_, value)| value);
                let code = |text: String| Some(("do", one("code", text.into())));
                match hint.tool {
                    "find" | "query" | "opens" => code(script_of(hint)?),
                    "check" if arg("review").is_some() => None,
                    "check" if ["box", "near", "parts"].iter().any(|name| arg(name).is_some()) => code(format!("return kelvin.drc.local({})", js(&Value::Object(given())))),
                    "check" if arg("erc") == Some(&Value::Bool(true)) => code("return kelvin.erc()".to_owned()),
                    "check" => code("return kelvin.drc()".to_owned()),
                    "summary" => code(format!("return kelvin.summary({})", arg("of").map(js).unwrap_or_default())),
                    "edit" => {
                        let mut args = one("plan", arg("calls")?.clone());
                        if arg("preview") == Some(&Value::Bool(true)) {
                            args.insert("preview".to_owned(), Value::Bool(true));
                        }
                        Some(("do", args))
                    }
                    "undo" => Some(("do", one("undo", if arg("redo") == Some(&Value::Bool(true)) { "redo" } else { "undo" }.into()))),
                    "save" => Some(("do", one("save", Value::Bool(true)))),
                    "render" | "search" => Some((hint.tool, given())),
                    _ => None,
                }
            }
        }
    }
}

fn script_of(hint: &Hint) -> Option<String> {
    let arg = |name: &str| hint.args.iter().find(|(key, _)| *key == name).map(|(_, value)| value);
    match hint.tool {
        "find" => Some(format!("return kelvin.find({})", js(&Value::Object(hint.args.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect())))),
        "query" => Some(format!("return kelvin.query({}, {})", js(arg("name")?), arg("args").map_or_else(|| "{}".to_owned(), js))),
        "opens" => Some("return kelvin.board.opens()".to_owned()),
        _ => None,
    }
}

fn js_string(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn js(value: &Value) -> String {
    match value {
        Value::String(text) => js_string(text),
        Value::Array(items) => format!("[{}]", items.iter().map(js).collect::<Vec<_>>().join(", ")),
        Value::Object(map) => {
            let key = |key: &str| if !key.is_empty() && !key.starts_with(|c: char| c.is_ascii_digit()) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { key.to_owned() } else { js_string(key) };
            format!("{{{}}}", map.iter().map(|(name, value)| format!("{}: {}", key(name), js(value))).collect::<Vec<_>>().join(", "))
        }
        other => other.to_string(),
    }
}

fn flow(value: &Value) -> String {
    match value {
        Value::String(text) if bare(text) => text.clone(),
        Value::Array(items) => format!("[{}]", items.iter().map(flow).collect::<Vec<_>>().join(", ")),
        Value::Object(map) => format!("{{{}}}", map.iter().map(|(key, value)| format!("{key}: {}", flow(value))).collect::<Vec<_>>().join(", ")),
        other => other.to_string(),
    }
}

fn bare(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|c| c.is_alphanumeric() || "_.+-/*?<>|~#$".contains(c))
        && text.parse::<f64>().is_err()
        && !matches!(text, "true" | "false" | "null")
}

fn shell_call(hint: &Hint) -> String {
    let mut words = vec!["kelvin ax".to_owned()];
    match (hint.tool, hint.args.as_slice()) {
        ("summary", [("of", value)]) => words.extend(["inspect".to_owned(), shell_word(value)]),
        ("check", [("review", Value::Bool(true)), rest @ ..]) => {
            words.push("review".to_owned());
            for (name, value) in rest {
                words.extend([format!("--{}", name.replace('_', "-")), shell_word(value)]);
            }
        }
        (tool, args) => {
            words.push(tool.to_owned());
            for (name, value) in args {
                let flag = format!("--{}", name.replace('_', "-"));
                match value {
                    _ if matches!((tool, *name), ("query", "name") | ("search", "query")) => words.push(shell_word(value)),
                    Value::Array(items) if *name == "versions" => words.extend(items.iter().map(shell_word)),
                    Value::Bool(true) => words.push(flag),
                    value => words.extend([flag, shell_word(value)]),
                }
            }
        }
    }
    words.join(" ")
}

fn shell_word(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(|item| item.as_str().map_or_else(|| item.to_string(), str::to_owned)).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    };
    if !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || "_.+-/,:=@%".contains(c)) {
        text
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

pub fn syntax_of(args: &mut Value, held: Syntax) -> Syntax {
    match args.as_object_mut().and_then(|map| map.remove("syntax")) {
        Some(word) if word == "do" => Syntax::Do,
        _ => held,
    }
}

pub fn format_of(args: &mut Value) -> Result<Format, AxError> {
    match args.as_object_mut().and_then(|map| map.remove("format")) {
        None => Ok(Format::Toon),
        Some(value) => serde_json::from_value(value).map_err(|_| AxError::argument("format", "expected \"toon\" or \"json\"", "leave it out for TOON")),
    }
}

const ACCEPTED: [(&str, &str); 9] = [
    ("expected usize", "a whole number, 0 or more"),
    ("expected u32", "a whole number, 0 or more"),
    ("expected u64", "a whole number, 0 or more"),
    ("expected i32", "a whole number"),
    ("expected i64", "a whole number"),
    ("expected f64", "a number"),
    ("expected an array of length 4", "4 numbers, [x1, y1, x2, y2] in mm"),
    ("untagged enum Place", "a name, or [x, y] in mm"),
    ("expected a boolean", "true or false"),
];

fn unquoted<T: DeserializeOwned>(args: &Value) -> Option<T> {
    let fits = |args: &serde_json::Map<String, Value>| serde_json::from_value::<T>(Value::Object(args.clone())).ok();
    let mut args = args.as_object()?.clone();
    let quoted: Vec<(String, String)> = args.iter().filter_map(|(name, value)| Some((name.clone(), value.as_str()?.trim().to_owned()))).collect();
    let alone = |args: &serde_json::Map<String, Value>, name: &str| {
        let mut rest = args.clone();
        rest.retain(|key, _| key == name);
        fits(&rest).is_some()
    };
    for (name, text) in quoted {
        if alone(&args, &name) {
            continue;
        }
        let list = text.split(',').map(str::trim).filter(|word| !word.is_empty()).map(Value::from).collect();
        for reading in serde_json::from_str(&text).ok().into_iter().chain([Value::Array(list)]) {
            args.insert(name.clone(), reading);
            if alone(&args, &name) {
                break;
            }
        }
    }
    fits(&args)
}

pub fn parse<T: DeserializeOwned>(tool: &str, args: Value) -> Result<T, AxError> {
    let args = if args.is_null() { Value::Object(serde_json::Map::new()) } else { args };
    T::deserialize(&args).or_else(|error| unquoted::<T>(&args).ok_or(error)).map_err(|error| {
        let message = error.to_string();
        let culprit = args.as_object().and_then(|given| {
            given.iter().find(|(name, _)| {
                let mut rest = given.clone();
                rest.remove(*name);
                serde_json::from_value::<T>(Value::Object(rest)).is_ok()
            })
        });
        let accepted = ACCEPTED.iter().find(|(said, _)| message.contains(said)).map(|(_, accepted)| *accepted);
        match (culprit, accepted) {
            (Some((name, value)), Some(accepted)) => AxError::argument(name, format!("{value} is not {accepted}"), format!("pass {accepted}, or leave `{name}` out")),
            (Some((name, _)), None) => AxError::argument(name, message, "fix that argument and call again"),
            (None, _) => AxError::new(Fault::BadArgument, Some(tool), message, "fix that argument and call again"),
        }
    })
}

#[cfg(test)]
mod tests {
    #[derive(serde::Deserialize, Debug)]
    #[allow(dead_code)]
    struct Scoped {
        per_rule: Option<usize>,
        #[serde(rename = "box")]
        area: Option<[f64; 4]>,
    }
}
