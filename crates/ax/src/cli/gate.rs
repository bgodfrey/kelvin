use kelvin_engine::ax::{CheckedSave, toon};
use kelvin_engine::core::{Author, Call, Engine};
use kelvin_engine::progress_reporter::ProgressReporter;
use serde_json::{Value, json};

use crate::ax::{Syntax, Views};
use crate::do_keys::Keys;
use crate::do_tool::Answer;

struct Gate<'a> {
    engine: &'a mut Engine,
    checked: Option<Value>,
}

fn call(gate: &mut Gate<'_>, tool: &str, args: Value) -> Result<Answer, String> {
    let text = if tool == "save" {
        gate.checked = Some(args["checked"].clone());
        "{}".to_owned()
    } else {
        crate::ax::call(Some(&mut *gate.engine), &mut Views::default(), &[], tool, args, Syntax::Do)?.text
    };
    Ok(Answer { text, png_base64: Vec::new() })
}

fn run(engine: &mut Engine, expected_rules: Option<Value>, encode: fn(&Value) -> String) -> Result<(), String> {
    let mut gate = Gate { engine, checked: None };
    let reply = crate::do_tool::gate_save(&mut gate, &mut Keys::default(), call, expected_rules, encode)?;
    let Some(checked) = gate.checked else { return Err(reply.text.trim_end().to_owned()) };
    let checked: CheckedSave = serde_json::from_value(checked).map_err(|error| error.to_string())?;
    gate.engine.checked_save_holds(&checked)
}

pub(crate) fn board_edit(engine: &mut Engine, call: Call) -> Result<Value, String> {
    engine.ax().hold_saved();
    let mut draft = engine.begin_draft().map_err(|e| e.to_string())?;
    let result = engine.extend_draft(&mut draft, &[call]).and_then(|applied| {
        engine.refill_damaged(&mut draft, &ProgressReporter::default()).map(|_| applied)
    });
    match result {
        Ok(applied) => {
            engine.commit_draft(draft, &applied.description, Author::Human);
            Ok(applied.output.into_iter().next().unwrap_or(Value::Null))
        }
        Err(error) => {
            engine.abort_draft(draft);
            Err(error.error.to_string())
        }
    }
}

pub fn holds(engine: &mut Engine) -> Result<(), String> {
    run(engine, None, toon::to_string)
}

pub(crate) struct Refusal {
    pub summary: String,
    pub fields: Value,
}

pub(crate) fn refusal(engine: &mut Engine) -> Option<Refusal> {
    checked(engine, None)
}

pub fn ipc(engine: &mut Engine, expected_rules: Option<Value>) -> Result<(), String> {
    match checked(engine, expected_rules) {
        None => Ok(()),
        Some(held) => Err(held.fields.to_string()),
    }
}

fn checked(engine: &mut Engine, expected_rules: Option<Value>) -> Option<Refusal> {
    let said = run(engine, expected_rules, Value::to_string).err()?;
    let reply = serde_json::from_str(&said).ok().filter(Value::is_object).unwrap_or_else(|| json!({"saved": {"no": "save_refused", "why": said}}));
    Some(structured(reply))
}

fn structured(mut reply: Value) -> Refusal {
    let mut blocks = match reply["saved"].take() {
        Value::Array(blocks) => blocks,
        block => vec![block],
    };
    for block in blocks.iter_mut().filter_map(Value::as_object_mut) {
        block.remove("accept");
        block.remove("next");
    }
    let summary = blocks.iter().map(line).collect::<Vec<_>>().join("; ");
    let mut fields = json!({ "blocks": blocks });
    for key in ["verify", "rule_diff"] {
        if let Some(value) = reply.get_mut(key) {
            fields[key] = value.take();
        }
    }
    if let Some(erc) = fields.pointer_mut("/verify/erc").and_then(Value::as_object_mut) {
        erc.remove("render");
    }
    Refusal { summary, fields }
}

fn line(block: &Value) -> String {
    let mut line = format!("{}: {}", block["no"].as_str().unwrap_or_default(), block["why"].as_str().unwrap_or_default());
    let differs: Vec<&str> = block["differs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !differs.is_empty() {
        line.push_str(&format!(" ({})", differs.join(", ")));
    }
    line
}
