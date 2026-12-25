// Port of KiCad 10.0.8 common/dialogs/dialog_paste_special.cpp (DIALOG_PASTE_SPECIAL: what happens to the reference designators of the pasted items, and on a board the net assignments).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::shell::{State, View};
use crate::dialogs::{Control, Dialog, Values};
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 3] = [
    Control::new(ArgDef::new("mode", ArgKind::Text, "").values(&["unique", "keep", "remove"]).default("\"unique\""), "Reference designators", "Paste")
        .choices(&["Assign unique reference designators to pasted symbols", "Keep existing reference designators, even if they are duplicated", "Clear reference designators on all pasted symbols"]),
    Control::new(ArgDef::new("clear_nets", ArgKind::Bool, "").default("false"), "Clear net assignments", "Paste"),
    Control::new(ArgDef::new("board", ArgKind::Bool, "").default("false"), "", ""),
];

pub static PASTE_SPECIAL: Dialog = Dialog {
    title: "Paste Special",
    command: "clipboard.paste",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Paste",
    load,
    ..Dialog::PLAIN
};

fn load(s: &State, form: &mut Form) {
    form.toggle("board", s.ui.view == View::Board);
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "board" => false,
        "clear_nets" => values.get("board").and_then(Value::as_bool) == Some(true),
        _ => true,
    }
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args = Values::new();
    args.insert("mode".into(), values.get("mode").cloned().unwrap_or(json!("unique")));
    args.insert("clear_nets".into(), values.get("clear_nets").cloned().unwrap_or(Value::Bool(false)));
    args
}
