// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_get_footprint_by_name.cpp and EDIT_TOOL::GetAndPlace (pcbnew/tools/edit_tool.cpp): the reference designator of a footprint, then the footprint is selected and carried by the move tool with its origin at the pointer.

use std::collections::HashSet;

use kelvin_engine::core::{ArgDef, ArgKind, Call};
use kelvin_engine::kiid::Kiid;
use serde_json::{Value, json};

use crate::dialogs::{Button, Control, Dialog, Picker, Values};
use crate::shell::State;
use crate::shell::palette::form::{self, Form};
use crate::shell::feedback::Kind;

static CONTROLS: [Control; 1] = [Control::new(ArgDef::new("reference", ArgKind::Text, "").required(), "Reference designator", "").picker(Picker::References).help("Choose from the available footprints or type the reference.")];

static BUTTONS: [Button; 1] = [Button { label: "Get and Move", press: get_and_move }];

pub static GET_FOOTPRINT: Dialog = Dialog {
    title: "Get and Move Footprint",
    command: "board.find_footprint",
    controls: &CONTROLS,
    args,
    apply: "",
    buttons: &BUTTONS,
    default: Some(0),
    beside: true,
    ..Dialog::PLAIN
};

fn args(values: &Values, _: &Form) -> Values {
    let mut args = Values::new();
    args.insert("reference".into(), values.get("reference").cloned().unwrap_or_else(|| json!("")));
    args
}

fn get_and_move(s: &mut State) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let args = args(&form.values(), form);
    if let Err(error) = s.engine_apply(Call { command: "board.find_footprint".into(), args: Value::Object(args) }) {
        s.say(Kind::Refusal { near: None }, "Get and Move Footprint", error);
        return;
    }
    let Some(id) = s.last_output["id"].as_str().and_then(Kiid::parse) else { return };
    form::close(s);
    s.set_net(None);
    s.set_selection(HashSet::from([id]));
    s.focus_on_selection();
    s.start_move_at_origin();
}
