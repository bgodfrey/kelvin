use std::path::Path;

use kelvin_engine::core::CREATE_PROJECT_CALL;
use kelvin_plugins::operation;
use serde_json::{Value, json};

use crate::cli::bounded::NAME as JOB;
use crate::dsn_file::NAME as DSN;

const IMPORT: &str = "part.import";

pub(super) fn stages(name: &str) -> bool {
    operation(name).is_some_and(|op| op.command && kelvin_engine::ax::stages_files(name, op.effects))
}

pub(super) fn only_files(name: &str) -> bool {
    name == IMPORT || name == CREATE_PROJECT_CALL
}

pub(super) fn moved_design(name: &str, value: &Value) -> bool {
    value["applied"] == true && !only_files(name) && (!stages(name) || ["added", "changed", "removed"].iter().any(|key| value[*key].as_u64().is_some_and(|count| count > 0)))
}

pub(super) fn written(value: &Value) -> impl Iterator<Item = &str> {
    value["output"].as_array().into_iter().flatten().flat_map(|row| row["written"].as_array().into_iter().flatten()).filter_map(Value::as_str).filter(|path| Path::new(path).has_root())
}

pub(super) fn done_note(name: &str, preview: bool) -> &'static str {
    if name == JOB || name == DSN {
        if preview { "applying this writes a new file that undo does not remove" } else { "none: undo does not remove the exported file, and the step added no undo step" }
    } else if preview {
        "applying this writes files that undo does not remove"
    } else if only_files(name) {
        "none: undo does not remove this step's files, and the step added no undo step"
    } else {
        "undo does not take back this step's file writes"
    }
}

pub(super) fn failed_note(name: &str) -> &'static str {
    if name == IMPORT {
        "the import puts back what it wrote when a write fails, but does not report a put-back that fails; if the cause is a write error, check libs/kelvin-parts and the library tables"
    } else if name == CREATE_PROJECT_CALL {
        "a write made before the failure stays: .kicad_pro is written before .kicad_prl; look beside the schematic before a retry"
    } else {
        "a write made before the failure stays; inspect the target folder before a retry"
    }
}

pub(super) fn failed_error(error: &str) -> (String, bool) {
    let Ok(Value::Object(mut map)) = serde_json::from_str(error) else { return (error.to_owned(), true) };
    if matches!(map.get("reason").and_then(Value::as_str), Some("bad_argument" | "unknown_name" | "not_found" | "permission" | "approval")) {
        return (error.to_owned(), false);
    }
    map.remove("changed");
    if let Some(hint) = map.get("hint").and_then(Value::as_str).and_then(|hint| hint.strip_prefix("nothing changed; ")) {
        let hint = json!(hint);
        map.insert("hint".into(), hint);
    }
    if let Some(disk) = map.get_mut("effects").and_then(|effects| effects.get_mut("disk")) {
        *disk = json!("unknown");
    }
    (Value::Object(map).to_string(), true)
}

pub(super) fn undo_line(kept: &[String], doubtful: &[String], design: &[String]) -> Option<String> {
    if kept.is_empty() && doubtful.is_empty() {
        return None;
    }
    let mut said = Vec::new();
    if !kept.is_empty() {
        said.push(format!("undo does not take back the files of {}", kept.join(", ")));
    }
    if !doubtful.is_empty() {
        said.push(format!("{} failed and may have left files", doubtful.join(", ")));
    }
    said.push(if design.is_empty() {
        "no step here is known to have added an undo step, so do {undo: \"undo\"} may take back an earlier change".to_owned()
    } else {
        let latest: Vec<String> = design.iter().rev().cloned().collect();
        format!("do {{undo: \"undo\"}} takes back one design part of this plan at a time, latest first: {}", latest.join(", then "))
    });
    Some(said.join("; "))
}
