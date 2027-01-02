// Port of KiCad 10.0.8 common/tool/common_tools.cpp (COMMON_TOOLS::GridOrigin, WX_PT_ENTRY_DIALOG): the two fields X and Y hold the grid origin; OK sets it.

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::json;

use super::LENGTH;
use crate::dialogs::{Button, Control, Dialog, Values};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 2] = [
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH).default("0"), "X:", ""),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH).default("0"), "Y:", ""),
];

pub static GRID_ORIGIN: Dialog = Dialog {
    title: "Grid Origin",
    command: "board.set_origin",
    controls: &CONTROLS,
    args,
    apply: "Set grid origin",
    buttons: &[Button { label: "Reset", press: reset }],
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn load(s: &State, form: &mut Form) {
    let origin = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map_or_else(Default::default, |(_, board)| board.design.grid_origin);
    form.fill_length("x", i64::from(origin.x));
    form.fill_length("y", i64::from(origin.y));
}

fn reset(s: &mut State) {
    let Some(form) = s.palette.form.as_mut() else { return };
    form.fill_length("x", 0);
    form.fill_length("y", 0);
    crate::shell::palette::form::check(s);
}

fn args(values: &Values, _: &Form) -> Values {
    let number = |name: &str| values.get(name).and_then(serde_json::Value::as_i64).unwrap_or(0);
    let mut args = Values::new();
    args.insert("type".into(), json!("grid"));
    args.insert("point".into(), json!([number("x"), number("y")]));
    args
}
