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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_path_builds_an_array_as_json_pointer_does() {
        let mut root = Value::Null;
        set(&mut root, "gerbview.layers.0", Value::from("a"));
        set(&mut root, "gerbview.layers.1", Value::from("b"));
        set(&mut root, "gerbview.axes", Value::from("c"));
        assert_eq!(root, serde_json::json!({ "gerbview": { "layers": ["a", "b"], "axes": "c" } }));
        assert_eq!(at(&root, "gerbview.layers.1"), Some(&Value::from("b")));
    }

    #[test]
    fn json_dump_layout_cases() {
        let cases: [(&str, fn()); 2] = [
            ("floats_follow_nlohmann_layout", || {
                let cases = [
                    ("1.0", "1.0"),
                    ("0.15", "0.15"),
                    ("100000.0", "100000.0"),
                    ("1e-05", "1e-05"),
                    ("0.0001", "0.0001"),
                    ("0.00001234", "1.234e-05"),
                    ("1e21", "1e+21"),
                    ("123456789012345680000.0", "1.2345678901234568e+20"),
                    ("-0.0", "-0.0"),
                    ("2147483647", "2147483647"),
                ];
                for (input, expected) in cases {
                    let json = format!("[{input}]");
                    assert_eq!(dump(&parse(&json).unwrap()), format!("[\n  {expected}\n]\n"), "{input}");
                }
            }),
            ("layout_matches_dump_two", || {
                let text = "{\n  \"a\": [],\n  \"b\": {},\n  \"c\": [\n    1,\n    \"x\\\"y\\u0001\"\n  ]\n}\n";
                assert_eq!(dump(&parse(text).unwrap()), text);
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
