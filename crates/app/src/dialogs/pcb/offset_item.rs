// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_offset_item.cpp (OnClear, OnPolarChanged, TransferDataToWindow, TransferDataFromWindow) and the end of POSITION_RELATIVE_TOOL::InteractiveOffset (move = toReferencePtVector + offsetVector).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::properties::CoordType;
use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::vector2d::V2D;
use serde_json::json;

use super::{ANGLE, LENGTH};
use crate::dialogs::{Button, Control, Dialog, Values, on, number};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 7] = [
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH).default("0"), "Offset X", "").coord(CoordType::RelX),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH).default("0"), "Offset Y", "").coord(CoordType::RelY),
    Control::new(ArgDef::new("distance", ArgKind::Integer, LENGTH).default("0"), "Distance", ""),
    Control::new(ArgDef::new("theta", ArgKind::Number, ANGLE).default("0"), "Angle", ""),
    Control::new(ArgDef::new("polar", ArgKind::Bool, "").default("false"), "Use polar coordinates", ""),
    Control::new(ArgDef::new("from_x", ArgKind::Integer, LENGTH).default("0"), "Reference X", ""),
    Control::new(ArgDef::new("from_y", ArgKind::Integer, LENGTH).default("0"), "Reference Y", ""),
];

static BUTTONS: [Button; 1] = [Button { label: "Reset offset", press: reset }];

pub static OFFSET_ITEM: Dialog = Dialog {
    title: "Offset Item",
    command: "board_item.offset",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    apply: "Move",
    buttons: &BUTTONS,
    selection: true,
    load,
    closed,
    beside: true,
    ..Dialog::PLAIN
};

fn polar(values: &Values) -> bool {
    on(values, "polar")
}

pub(super) fn offset(values: &Values) -> (i64, i64) {
    if polar(values) {
        let (r, q) = (number(values, "distance"), EdaAngle::degrees(number(values, "theta")));
        ((r * q.cos()).round() as i64, (r * q.sin()).round() as i64)
    } else {
        (number(values, "x").round() as i64, number(values, "y").round() as i64)
    }
}

fn args(values: &Values, form: &Form) -> Values {
    let (x, y) = offset(values);
    let mut args = Values::new();
    args.insert("ids".into(), json!(form.ids));
    args.insert("dx".into(), json!(number(values, "from_x").round() as i64 + x));
    args.insert("dy".into(), json!(number(values, "from_y").round() as i64 + y));
    args
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "x" | "y" => !polar(values),
        "distance" | "theta" => polar(values),
        "from_x" | "from_y" => false,
        _ => true,
    }
}

fn fill(form: &mut Form, x: i64, y: i64) {
    let r = (x as f64).hypot(y as f64);
    let q = if r != 0.0 { EdaAngle::from_vector_d(V2D::new(x as f64, y as f64)).as_degrees() } else { 0.0 };
    form.fill_length("x", x);
    form.fill_length("y", y);
    form.fill_length("distance", r.round() as i64);
    form.fill_angle("theta", q);
}

fn load(s: &State, form: &mut Form) {
    let Some((to_reference, vector)) = crate::shell::tools::offset_pending(s) else { return };
    form.fill_length("from_x", i64::from(to_reference.x));
    form.fill_length("from_y", i64::from(to_reference.y));
    fill(form, i64::from(vector.x), i64::from(vector.y));
}

pub(super) fn changed(form: &mut Form, name: &str) {
    if name != "polar" {
        return;
    }
    let values = form.values();
    if polar(&values) {
        let (x, y) = (number(&values, "x"), number(&values, "y"));
        let r = x.hypot(y);
        let q = if r != 0.0 { EdaAngle::from_vector_d(V2D::new(x, y)).as_degrees() } else { 0.0 };
        form.fill_length("distance", r.round() as i64);
        form.fill_angle("theta", q);
    } else {
        let (x, y) = offset(&values);
        form.fill_length("x", x);
        form.fill_length("y", y);
    }
}

fn reset(s: &mut State) {
    let Some((_, vector)) = crate::shell::tools::offset_pending(s) else { return };
    let Some(form) = s.palette.form.as_mut() else { return };
    fill(form, i64::from(vector.x), i64::from(vector.y));
    crate::shell::palette::form::check(s);
}

fn closed(s: &mut State, _: &Values) {
    crate::shell::tools::offset_done(s);
}
