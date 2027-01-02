// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_move_exact.cpp.

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::properties::CoordType;
use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::vector2d::V2D;
use serde_json::json;

use super::offset_item::offset;
use super::{ANGLE, LENGTH};
use crate::dialogs::{Control, Dialog, Values, given, on, number};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 9] = [
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH).default("0"), "Move X", "").coord(CoordType::RelX),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH).default("0"), "Move Y", "").coord(CoordType::RelY),
    Control::new(ArgDef::new("distance", ArgKind::Integer, LENGTH).default("0"), "Distance", ""),
    Control::new(ArgDef::new("theta", ArgKind::Number, ANGLE).default("0"), "Angle", ""),
    Control::new(ArgDef::new("rotate", ArgKind::Number, ANGLE).default("0"), "Rotate", ""),
    Control::new(ArgDef::new("anchor", ArgKind::Text, "").values(&["item", "selection_center", "aux_origin", "point"]), "Rotate around", "")
        .choices(&["Item anchor", "Selection center", "Drill/place origin", "Local coordinates origin"]),
    Control::new(ArgDef::new("anchor_x", ArgKind::Integer, LENGTH).default("0"), "Local origin X", ""),
    Control::new(ArgDef::new("anchor_y", ArgKind::Integer, LENGTH).default("0"), "Local origin Y", ""),
    Control::new(ArgDef::new("polar", ArgKind::Bool, "").default("false"), "Use polar coordinates", ""),
];

pub static MOVE_EXACT: Dialog = Dialog {
    title: "Move Item",
    command: "board_item.move_exact",
    controls: &CONTROLS,
    args,
    renamed: &[("dx", "x"), ("dy", "y"), ("angle", "rotate")],
    shown,
    changed,
    key,
    apply: "Move",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn polar(values: &Values) -> bool {
    on(values, "polar")
}

fn args(values: &Values, form: &Form) -> Values {
    let (dx, dy) = offset(values);
    let mut args = Values::new();
    args.insert("ids".into(), json!(form.ids));
    args.insert("dx".into(), json!(dx));
    args.insert("dy".into(), json!(dy));
    args.insert("angle".into(), json!(number(values, "rotate")));
    args.extend(given(values, ["anchor", "anchor_x", "anchor_y"]));
    args
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "x" | "y" => !polar(values),
        "distance" | "theta" => polar(values),
        "anchor_x" | "anchor_y" => false,
        _ => true,
    }
}

fn load(s: &State, form: &mut Form) {
    for name in ["x", "y", "distance"] {
        form.fill_length(name, 0);
    }
    form.fill_angle("theta", 0.0);
    form.fill_angle("rotate", 0.0);
    form.fill_length("anchor_x", i64::from(s.local_origin().x));
    form.fill_length("anchor_y", i64::from(s.local_origin().y));
}

fn changed(form: &mut Form, name: &str) {
    match name {
        "" => form.choose("anchor", if form.ids.len() > 1 { "selection_center" } else { "item" }),
        "polar" => {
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
        _ => {}
    }
}

fn key(form: &Form) -> String {
    let with_selection = if form.ids.len() > 1 { "|with_selection" } else { "" };
    format!("{}{with_selection}|pcb_editor", MOVE_EXACT.title)
}
