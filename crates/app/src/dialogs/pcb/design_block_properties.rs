// Port of KiCad 10.0.8 common/dialogs/dialog_design_block_properties.cpp (the name, the keywords, the description and the grid of the default fields of a design block, with Add Field, Delete Field, Move Up and Move Down on the chosen row).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::dialogs::{Button, Control, Dialog, Values};
use crate::shell::State;
use crate::shell::palette::form::{Form, Input};
use crate::shell::palette::form_report::Details;

const ROWS: usize = 64;
const FIXED: usize = 7;
const NAMES: [&str; ROWS] = [
    "field_name_0", "field_name_1", "field_name_2", "field_name_3", "field_name_4", "field_name_5", "field_name_6", "field_name_7", "field_name_8", "field_name_9", "field_name_10", "field_name_11", "field_name_12", "field_name_13", "field_name_14", "field_name_15",
    "field_name_16", "field_name_17", "field_name_18", "field_name_19", "field_name_20", "field_name_21", "field_name_22", "field_name_23", "field_name_24", "field_name_25", "field_name_26", "field_name_27", "field_name_28", "field_name_29", "field_name_30", "field_name_31",
    "field_name_32", "field_name_33", "field_name_34", "field_name_35", "field_name_36", "field_name_37", "field_name_38", "field_name_39", "field_name_40", "field_name_41", "field_name_42", "field_name_43", "field_name_44", "field_name_45", "field_name_46", "field_name_47",
    "field_name_48", "field_name_49", "field_name_50", "field_name_51", "field_name_52", "field_name_53", "field_name_54", "field_name_55", "field_name_56", "field_name_57", "field_name_58", "field_name_59", "field_name_60", "field_name_61", "field_name_62", "field_name_63",
];
const VALUES: [&str; ROWS] = [
    "field_value_0", "field_value_1", "field_value_2", "field_value_3", "field_value_4", "field_value_5", "field_value_6", "field_value_7", "field_value_8", "field_value_9", "field_value_10", "field_value_11", "field_value_12", "field_value_13", "field_value_14", "field_value_15",
    "field_value_16", "field_value_17", "field_value_18", "field_value_19", "field_value_20", "field_value_21", "field_value_22", "field_value_23", "field_value_24", "field_value_25", "field_value_26", "field_value_27", "field_value_28", "field_value_29", "field_value_30", "field_value_31",
    "field_value_32", "field_value_33", "field_value_34", "field_value_35", "field_value_36", "field_value_37", "field_value_38", "field_value_39", "field_value_40", "field_value_41", "field_value_42", "field_value_43", "field_value_44", "field_value_45", "field_value_46", "field_value_47",
    "field_value_48", "field_value_49", "field_value_50", "field_value_51", "field_value_52", "field_value_53", "field_value_54", "field_value_55", "field_value_56", "field_value_57", "field_value_58", "field_value_59", "field_value_60", "field_value_61", "field_value_62", "field_value_63",
];

const fn controls() -> [Control; FIXED + 2 * ROWS] {
    let mut controls = [Control::new(ArgDef::new("block", ArgKind::Text, ""), "", ""); FIXED + 2 * ROWS];
    controls[1] = Control::new(ArgDef::new("rows", ArgKind::Text, ""), "Rows", "");
    controls[2] = Control::new(ArgDef::new("name", ArgKind::Text, ""), "Name", "");
    controls[3] = Control::new(ArgDef::new("keywords", ArgKind::Text, ""), "Keywords", "");
    controls[4] = Control::new(ArgDef::new("description", ArgKind::Text, ""), "Description", "");
    controls[5] = Control::new(ArgDef::new("edit_name", ArgKind::Text, ""), "Field name", "Chosen default field");
    controls[6] = Control::new(ArgDef::new("edit_value", ArgKind::Text, ""), "Value", "Chosen default field");
    let mut at = 0;
    while at < ROWS {
        controls[FIXED + 2 * at] = Control::new(ArgDef::new(NAMES[at], ArgKind::Text, ""), "", "");
        controls[FIXED + 2 * at + 1] = Control::new(ArgDef::new(VALUES[at], ArgKind::Text, ""), "", "");
        at += 1;
    }
    controls
}

static CONTROLS: [Control; FIXED + 2 * ROWS] = controls();

static BUTTONS: [Button; 4] = [
    Button { label: "Add Field", press: add_field },
    Button { label: "Delete Field", press: delete_field },
    Button { label: "Move Up", press: move_up },
    Button { label: "Move Down", press: move_down },
];

pub static DESIGN_BLOCK_PROPERTIES: Dialog = Dialog {
    title: "Design Block Properties",
    command: "design_block.set_properties",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    check,
    apply: "Save design block changes",
    buttons: &BUTTONS,
    load,
    ..Dialog::PLAIN
};

pub fn open(s: &mut State, block: &str) {
    let Some(mut form) = Form::of_dialog(s, &DESIGN_BLOCK_PROPERTIES) else { return };
    form.fill("block", block);
    crate::dialogs::show(s, &DESIGN_BLOCK_PROPERTIES, form);
}

fn count(values: &Values) -> usize {
    values.get("rows").and_then(Value::as_str).and_then(|rows| rows.parse().ok()).unwrap_or(0).min(ROWS)
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "block" | "rows" => false,
        "edit_name" | "edit_value" => count(values) > 0,
        _ => !name.starts_with("field_"),
    }
}

fn text_of(form: &Form, name: &str) -> String {
    match form.fields.iter().find(|field| field.def.name == name).map(|field| &field.input) {
        Some(Input::Text(edit)) => edit.text.clone(),
        _ => String::new(),
    }
}

fn rows_of(form: &Form) -> Vec<(String, String)> {
    let rows = text_of(form, "rows").parse::<usize>().unwrap_or(0).min(ROWS);
    (0..rows).map(|at| (text_of(form, NAMES[at]), text_of(form, VALUES[at]))).collect()
}

fn chosen(form: &Form) -> Option<usize> {
    form.details.as_deref().and_then(|details| details.selected)
}

fn show_rows(form: &mut Form, rows: &[(String, String)], selected: Option<usize>) {
    for at in 0..ROWS {
        let (name, value) = rows.get(at).map_or(("", ""), |(name, value)| (name.as_str(), value.as_str()));
        form.fill(NAMES[at], name);
        form.fill(VALUES[at], value);
    }
    form.fill("rows", &rows.len().to_string());
    let selected = selected.filter(|at| *at < rows.len());
    let lines = rows.iter().map(|(name, value)| format!("{name}  =  {value}")).collect();
    let title = format!("{} {}", rows.len(), if rows.len() == 1 { "field" } else { "fields" });
    form.details = Some(Details::choosable_list("Default fields", title, lines, selected));
    sync_editor(form);
}

fn sync_editor(form: &mut Form) {
    let (name, value) = chosen(form).and_then(|at| rows_of(form).into_iter().nth(at)).unwrap_or_default();
    form.fill("edit_name", &name);
    form.fill("edit_value", &value);
}

fn changed(form: &mut Form, name: &str) {
    match name {
        "details" => sync_editor(form),
        "edit_name" | "edit_value" => {
            let Some(at) = chosen(form) else { return };
            if at >= text_of(form, "rows").parse::<usize>().unwrap_or(0) {
                return;
            }
            let (edited_name, edited_value) = (text_of(form, "edit_name"), text_of(form, "edit_value"));
            form.fill(NAMES[at], &edited_name);
            form.fill(VALUES[at], &edited_value);
            if let Some(details) = form.details.as_deref_mut() {
                details.set_line(at, format!("{edited_name}  =  {edited_value}"));
            }
        }
        _ => {}
    }
}

fn load(s: &State, form: &mut Form) {
    let Some(engine) = s.engine.as_ref() else { return };
    let mut block = form.values().get("block").and_then(Value::as_str).unwrap_or_default().to_owned();
    if block.is_empty() {
        let Some(chosen) = crate::shell::design_blocks::selected_block(s) else { return };
        form.fill("block", &chosen);
        block = chosen;
    }
    form.subject.clone_from(&block);
    let Ok(info) = engine.query("design_block.info", &json!({ "block": block })) else { return };
    let text = |name: &str| info[name].as_str().unwrap_or_default().to_owned();
    form.fill("name", block.split_once(':').map_or(block.as_str(), |(_, name)| name));
    form.fill("keywords", &text("keywords"));
    form.fill("description", &text("description"));
    let fields: Vec<(String, String)> = info["fields"].as_array().into_iter().flatten().take(ROWS).map(|field| (field[0].as_str().unwrap_or_default().to_owned(), field[1].as_str().unwrap_or_default().to_owned())).collect();
    show_rows(form, &fields, (!fields.is_empty()).then_some(0));
}

fn edit_rows(s: &mut State, edit: impl FnOnce(&mut Vec<(String, String)>, Option<usize>) -> Option<usize>) {
    let Some(form) = s.palette.form.as_mut() else { return };
    let mut rows = rows_of(form);
    let selected = edit(&mut rows, chosen(form));
    show_rows(form, &rows, selected);
    crate::shell::palette::form::check(s);
}

fn add_field(s: &mut State) {
    edit_rows(s, |rows, selected| {
        if rows.len() >= ROWS {
            return selected;
        }
        rows.push(("Untitled Field".to_owned(), String::new()));
        Some(rows.len() - 1)
    });
}

fn delete_field(s: &mut State) {
    edit_rows(s, |rows, selected| {
        let at = selected?;
        rows.remove(at);
        (!rows.is_empty()).then(|| at.min(rows.len() - 1))
    });
}

fn move_up(s: &mut State) {
    edit_rows(s, |rows, selected| match selected {
        Some(at) if at > 0 => {
            rows.swap(at, at - 1);
            Some(at - 1)
        }
        other => other,
    });
}

fn move_down(s: &mut State) {
    edit_rows(s, |rows, selected| match selected {
        Some(at) if at + 1 < rows.len() => {
            rows.swap(at, at + 1);
            Some(at + 1)
        }
        other => other,
    });
}

fn check(values: &Values) -> Option<(&'static str, String)> {
    let mut seen: Vec<&str> = Vec::new();
    for name in NAMES.iter().take(count(values)) {
        let field = values.get(*name).and_then(Value::as_str).unwrap_or_default().trim();
        if seen.contains(&field) {
            return Some(("edit_name", "Duplicate fields are not allowed.".to_owned()));
        }
        seen.push(field);
    }
    None
}

fn args(values: &Values, _: &Form) -> Values {
    let text = |name: &str| values.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let fields: Vec<Value> = (0..count(values)).map(|at| json!([text(NAMES[at]), text(VALUES[at])])).collect();
    let mut args = Values::new();
    args.insert("block".to_owned(), json!(text("block")));
    for name in ["name", "keywords", "description"] {
        args.insert(name.to_owned(), json!(text(name)));
    }
    args.insert("fields".to_owned(), Value::Array(fields));
    args
}
