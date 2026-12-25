use kelvin_engine::core::DocId;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::connectivity::connection::escape_net_name;
use serde_json::{Map, Value};

use super::form::Field;

use super::super::View;
use super::super::tools;
use super::super::State;

pub type Named = Vec<(String, String)>;

pub fn current_document(s: &State) -> Option<String> {
    let design = s.engine.as_ref()?.design();
    match (s.ui.view, &s.sheets, &design.schematic) {
        (View::Schematic, Some(sheets), Some(schematic)) => {
            let screen = sheets.screen(schematic);
            let index = schematic.screens.iter().position(|loaded| std::ptr::eq(&*loaded.screen, screen))?;
            Some(design.name(DocId::Screen(index)))
        }
        (View::Board, _, _) if design.board.is_some() => Some(design.name(DocId::Board)),
        _ => None,
    }
}

pub fn sheet_of(s: &State) -> (Option<String>, Option<String>) {
    match (s.ui.view, &s.sheets) {
        (View::Schematic, Some(sheets)) => (current_document(s), Some(sheets.entries[sheets.current].page.clone())),
        _ => (None, None),
    }
}

pub(super) fn choice(field: &Field, index: usize, value: &Value) -> String {
    if let Some(label) = field.choice_labels.get(index) {
        return label.clone();
    }
    let Some(raw) = value.as_str() else { return value.to_string() };
    match field.def.name {
        "kind" => crate::shell::names::item_kind(raw).replace('_', " "),
        "edit_layer" => field.named.iter().find(|(code, _)| code == raw).map_or_else(|| raw.to_owned(), |(_, shown)| shown.clone()),
        _ => raw.to_owned(),
    }
}

pub(super) fn clean_net_name(command: &str, args: &mut Map<String, Value>) {
    if command == "label.add" && args.get("kind").and_then(Value::as_str) != Some("netclass_flag") && let Some(Value::String(text)) = args.get_mut("text") {
        *text = escape_net_name(text);
    }
}

pub(super) fn report(s: &State, command: &str, message: &Value) -> Option<(String, String)> {
    let raw = message["message"].as_str().or_else(|| message["text"].as_str()).filter(|raw| !raw.is_empty())?;
    let shown = if command == "board.import_netlist" { crate::shell::words::field_note(&s.names(), raw) } else { raw.to_owned() };
    Some((message["severity"].as_str().unwrap_or("info").to_owned(), shown))
}

fn item_name(s: &State, id: Kiid) -> Option<String> {
    if let Some(reference) = s.names().reference(id) {
        return Some(reference);
    }
    if let Some((kind, label)) = tools::board::description(s, id) {
        return Some(if label.is_empty() { kind } else { format!("{kind} {label}") });
    }
    tools::sheet_item_label(s, id)
}

pub(super) fn named_selection(s: &State, selected: &[String]) -> Named {
    selected
        .iter()
        .map(|id| {
            let name = Kiid::parse(id).and_then(|kiid| item_name(s, kiid)).map_or_else(|| "Selected item".to_owned(), |name| name.replace([',', ';'], " "));
            (id.clone(), name)
        })
        .collect()
}

pub(super) fn shown(named: &Named) -> String {
    named.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(", ")
}

pub(super) fn ids_of(named: &Named, text: &str) -> String {
    if text == shown(named) {
        return named.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>().join(", ");
    }
    let mut used = vec![false; named.len()];
    text.split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(|token| match (0..named.len()).find(|&k| !used[k] && named[k].1 == token) {
            Some(k) => {
                used[k] = true;
                named[k].0.clone()
            }
            None => token.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}
