// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_push_pad_properties.cpp (the footprint editor's "Change Pads on Current Footprint").

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::json;

use crate::dialogs::{Control, Dialog, Values, subject_line};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 4] = [
    Control::new(ArgDef::new("same_shape", ArgKind::Bool, "").default("true"), "Do not modify pads having a different shape", "Options"),
    Control::new(ArgDef::new("same_layers", ArgKind::Bool, "").default("true"), "Do not modify pads having different layers", "Options"),
    Control::new(ArgDef::new("same_orientation", ArgKind::Bool, "").default("true"), "Do not modify pads having a different orientation", "Options"),
    Control::new(ArgDef::new("same_type", ArgKind::Bool, "").default("true"), "Do not modify pads having a different type", "Options"),
];

pub static PUSH_PAD: Dialog = Dialog {
    title: "Push Pad Properties",
    command: "footprint.push_pad_settings",
    controls: &CONTROLS,
    args,
    apply: "Change Pads on Current Footprint",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn load(s: &State, form: &mut Form) {
    let Some(footprint) = s.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()) else { return };
    let Some(pad) = footprint.pads.iter().find(|pad| form.ids.first().is_some_and(|id| *id == pad.uuid.to_string())) else { return };
    form.subject = subject_line([&format!("Pad {}", pad.number), &footprint.fpid.item]);
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = values.clone();
    args.insert("id".into(), json!(form.ids.first()));
    args
}
