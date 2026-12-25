// Port of KiCad 10.0.8 pcbnew/tools/pcb_point_editor.cpp (PCB_POINT_EDITOR::movePoint, WX_PT_ENTRY_DIALOG without the Reset button): the two fields X and Y hold the position of the active corner or midpoint; OK moves it there.

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Values};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 4] = [
    Control::new(ArgDef::new("id", ArgKind::Text, ""), "", ""),
    Control::new(ArgDef::new("index", ArgKind::Text, ""), "", ""),
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH).default("0"), "X:", ""),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH).default("0"), "Y:", ""),
];

const fn dialog(title: &'static str, args: fn(&Values, &Form) -> Values) -> Dialog {
    Dialog {
        title,
        command: "board_item.move_point",
        controls: &CONTROLS,
        args,
        shown: |_, name| name == "x" || name == "y",
        apply: "Move",
        ..Dialog::PLAIN
    }
}

pub static MOVE_CORNER: Dialog = dialog("Move Corner to Location", corner_args);
pub static MOVE_MIDPOINT: Dialog = dialog("Move Midpoint to Location", midpoint_args);

pub fn open(s: &mut State, midpoint: bool) {
    let Some((id, index, at)) = crate::shell::tools::handle_under_pointer(s, midpoint) else { return };
    let dialog = if midpoint { &MOVE_MIDPOINT } else { &MOVE_CORNER };
    let Some(mut form) = Form::of_dialog(s, dialog) else { return };
    form.fill("id", &id.to_string());
    form.fill("index", &index.to_string());
    form.fill_length("x", i64::from(at.x));
    form.fill_length("y", i64::from(at.y));
    crate::dialogs::show(s, dialog, form);
}

fn args_of(values: &Values, key: &str) -> Values {
    let text = |name: &str| values.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let number = |name: &str| values.get(name).and_then(Value::as_i64).unwrap_or(0);
    let mut args = Values::new();
    args.insert("id".into(), json!(text("id")));
    args.insert(key.into(), json!(text("index").parse::<u64>().unwrap_or(0)));
    args.insert("to".into(), json!([number("x"), number("y")]));
    args
}

fn corner_args(values: &Values, _: &Form) -> Values {
    args_of(values, "point")
}

fn midpoint_args(values: &Values, _: &Form) -> Values {
    args_of(values, "line")
}
