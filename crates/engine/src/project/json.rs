// Port of KiCad 10.0.8 common/settings/json_settings.cpp (formatFileContents, LoadFromRawFile).

use std::fmt::{self, Write};

use serde_json::{Map, Number, Value};

const NLOHMANN_MIN_EXP: i32 = -4;
const NLOHMANN_MAX_EXP: i32 = 15;

#[derive(Debug)]
pub struct JsonError(serde_json::Error);

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for JsonError {}

pub fn parse(text: &str) -> Result<Value, JsonError> {
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).map_err(JsonError)
}

pub fn dump(value: &Value) -> String {
    let mut out = String::new();
    dump_value(value, 0, &mut out);
    out.push('\n');
    out
}

fn dump_value(value: &Value, depth: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => dump_number(number, out),
        Value::String(text) => dump_string(text, out),
        Value::Array(items) if items.is_empty() => out.push_str("[]"),
        Value::Array(items) => {
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                indent(depth + 1, out);
                dump_value(item, depth + 1, out);
                out.push_str(if index + 1 < items.len() { ",\n" } else { "\n" });
            }
            indent(depth, out);
            out.push(']');
        }
        Value::Object(members) => dump_object(members, depth, out),
    }
}

fn dump_object(members: &Map<String, Value>, depth: usize, out: &mut String) {
    if members.is_empty() {
        out.push_str("{}");
        return;
    }
    out.push_str("{\n");
    for (index, (key, item)) in members.iter().enumerate() {
        indent(depth + 1, out);
        dump_string(key, out);
        out.push_str(": ");
        dump_value(item, depth + 1, out);
        out.push_str(if index + 1 < members.len() { ",\n" } else { "\n" });
    }
    indent(depth, out);
    out.push('}');
}

fn indent(depth: usize, out: &mut String) {
    out.extend(std::iter::repeat_n(' ', depth * 2));
}

pub fn dump_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).expect("writing to a String"),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn dump_number(number: &Number, out: &mut String) {
    match number.as_f64().filter(|_| number.is_f64()) {
        Some(value) => dump_float(value, out),
        None => out.push_str(&number.to_string()),
    }
}

fn dump_float(value: f64, out: &mut String) {
    if !value.is_finite() {
        out.push_str("null");
        return;
    }
    if value.is_sign_negative() {
        out.push('-');
    }
    if value == 0.0 {
        out.push_str("0.0");
        return;
    }
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').expect("{:e} writes an exponent");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exponent: i32 = exponent.parse().expect("{:e} writes an integer exponent");
    let digit_count = digits.len() as i32;
    let point = exponent + 1;

    if digit_count <= point && point <= NLOHMANN_MAX_EXP {
        out.push_str(&digits);
        out.extend(std::iter::repeat_n('0', (point - digit_count) as usize));
        out.push_str(".0");
    } else if 0 < point && point <= NLOHMANN_MAX_EXP {
        out.push_str(&digits[..point as usize]);
        out.push('.');
        out.push_str(&digits[point as usize..]);
    } else if NLOHMANN_MIN_EXP < point && point <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-point) as usize));
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if digit_count > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        write!(out, "e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs()).expect("writing to a String");
    }
}

pub fn at<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(root, |node, key| match node {
        Value::Array(items) => key.parse::<usize>().ok().and_then(|index| items.get(index)),
        _ => node.get(key),
    })
}

pub fn remove(root: &mut Value, path: &str) {
    let Some(members) = root.as_object_mut() else { return };
    match path.split_once('.') {
        None => drop(members.remove(path)),
        Some((key, rest)) => {
            let Some(child) = members.get_mut(key) else { return };
            remove(child, rest);
            if child.as_object().is_some_and(Map::is_empty) {
                members.remove(key);
            }
        }
    }
}

pub fn set(root: &mut Value, path: &str, value: Value) {
    let mut node = root;
    for key in path.split('.') {
        if node.is_null() && key == "0" {
            *node = Value::Array(Vec::new());
        }
        node = match key.parse::<usize>().ok().filter(|_| node.is_array()) {
            Some(index) => {
                let items = node.as_array_mut().expect("the node is an array");
                if items.len() <= index {
                    items.resize(index + 1, Value::Null);
                }
                &mut items[index]
            }
            None => {
                if !node.is_object() {
                    *node = Value::Object(Map::new());
                }
                node.as_object_mut().expect("the node is an object").entry(key).or_insert(Value::Null)
            }
        };
    }
    *node = value;
}
