// Forced by KiCad: its project schema 4 (KiCad 11) renamed text_thickness to line_width, and keeps severities that Kelvin does not know.
use serde_json::Value;

use super::ProjectFile;

const SEVERITIES: [&str; 2] = ["board.design_settings.rule_severities", "erc.rule_severities"];
const THICKNESS: &str = "board.design_settings.rules.min_text_thickness";
const LINE_WIDTH: &str = "board.design_settings.rules.min_silk_line_width";

pub(super) fn renamed<'a>(file: &ProjectFile, path: &'a str, value: Value) -> (&'a str, Value) {
    let schema = file.get("board.design_settings.meta.version").and_then(Value::as_i64);
    if schema.is_none_or(|version| version < 4) {
        return (path, value);
    }
    if path == THICKNESS {
        return (LINE_WIDTH, value);
    }
    if !SEVERITIES.contains(&path) {
        return (path, value);
    }
    let (Some(Value::Object(old)), Value::Object(new)) = (file.get(path), &value) else { return (path, value) };
    let mut merged = old.clone();
    for (key, severity) in new {
        let key = if key == "text_thickness" { "line_width" } else { key };
        merged.insert(key.to_string(), severity.clone());
    }
    (path, Value::Object(merged))
}
