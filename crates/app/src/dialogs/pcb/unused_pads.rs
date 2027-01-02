// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_unused_pad_layers.cpp (Remove Unused Pads of the board editor).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Values, given, on};
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 5] = [
    Control::new(ArgDef::new("pads", ArgKind::Bool, "").default("true"), "Pads", "Items"),
    Control::new(ArgDef::new("vias", ArgKind::Bool, "").default("true"), "Vias", "Items"),
    Control::new(ArgDef::new("selected_only", ArgKind::Bool, "").default("false"), "Selected items only", "Items"),
    Control::new(ArgDef::new("preserve_external", ArgKind::Bool, "").default("true"), "Keep through-hole pads and vias on the external layers", "Options"),
    Control::new(ArgDef::new("action", ArgKind::Text, "").values(&["remove", "restore"]).default("\"remove\""), "Action", "Action").choices(&["Remove unused layers", "Restore all layers"]),
];

pub static UNUSED_PADS: Dialog = Dialog {
    title: "Remove Unused Pads",
    command: "board.remove_unused_pad_layers",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Remove pads",
    beside: true,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    name != "preserve_external" || values.get("action").and_then(Value::as_str) != Some("restore")
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.extend(given(values, CONTROLS.iter().map(|control| control.def.name).filter(|name| *name != "selected_only")));
    if on(values, "selected_only") {
        args.insert("selection".into(), json!(form.ids));
    }
    args
}
