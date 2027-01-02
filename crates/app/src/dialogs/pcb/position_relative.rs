// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_position_relative.cpp (getTranslationInIU, OnClear, OnPolarChanged) and pcbnew/tools/position_relative_tool.cpp (the anchor of the selection).

use kelvin_engine::core::{ArgDef, ArgKind, selection_anchor};
use kelvin_engine::properties::CoordType;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::vector2d::V2D;
use kelvin_engine::kiid::Kiid;
use serde_json::json;

use super::offset_item::{changed, offset};
use super::{ANGLE, LENGTH};
use crate::dialogs::{Button, Control, Dialog, Picker, Values, on, text, number};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 11] = [
    Control::new(ArgDef::new("reference", ArgKind::Text, "").values(&["grid_origin", "local_origin", "item", "point"]).default("\"grid_origin\""), "Reference", "Reference")
        .choices(&["Grid origin", "Local origin", "Item", "Point"])
        .help("What the offset counts from: the grid origin, the local coordinates origin (Space on the board), an item or a point."),
    Control::new(ArgDef::new("reference_item", ArgKind::Text, ""), "Reference item", "Reference").picker(Picker::Footprints("None")),
    Control::new(ArgDef::new("reference_x", ArgKind::Integer, LENGTH).default("0"), "Reference X", "Reference"),
    Control::new(ArgDef::new("reference_y", ArgKind::Integer, LENGTH).default("0"), "Reference Y", "Reference"),
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH).default("0"), "Offset X", "Offset").coord(CoordType::RelX),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH).default("0"), "Offset Y", "Offset").coord(CoordType::RelY),
    Control::new(ArgDef::new("distance", ArgKind::Integer, LENGTH).default("0"), "Distance", "Offset"),
    Control::new(ArgDef::new("theta", ArgKind::Number, ANGLE).default("0"), "Angle", "Offset"),
    Control::new(ArgDef::new("polar", ArgKind::Bool, "").default("false"), "Use polar coordinates", "Offset"),
    Control::new(ArgDef::new("local_x", ArgKind::Integer, LENGTH).default("0"), "Local origin X", "Reference"),
    Control::new(ArgDef::new("local_y", ArgKind::Integer, LENGTH).default("0"), "Local origin Y", "Reference"),
];

static BUTTONS: [Button; 3] = [
    Button { label: "Select Item…", press: |s| s.start_pick(true, "reference_x", "reference_y", Some(("reference", "point"))) },
    Button { label: "Select Point…", press: |s| s.start_pick(false, "reference_x", "reference_y", Some(("reference", "point"))) },
    Button { label: "Reset offset", press: reset },
];

pub static POSITION_RELATIVE: Dialog = Dialog {
    title: "Position Relative To Reference Item",
    command: "board_item.position_relative",
    controls: &CONTROLS,
    args,
    renamed: &[("dx", "x"), ("dy", "y")],
    shown,
    changed,
    check,
    apply: "Move",
    buttons: &BUTTONS,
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
    let reference = text(values, "reference");
    args.insert("reference".into(), json!(if reference.is_empty() { "grid_origin" } else if reference == "local_origin" { "point" } else { reference }));
    match reference {
        "local_origin" => {
            args.insert("reference_x".into(), json!(number(values, "local_x").round() as i64));
            args.insert("reference_y".into(), json!(number(values, "local_y").round() as i64));
        }
        "item" => {
            args.insert("reference_item".into(), json!(text(values, "reference_item")));
        }
        "point" => {
            args.insert("reference_x".into(), json!(number(values, "reference_x").round() as i64));
            args.insert("reference_y".into(), json!(number(values, "reference_y").round() as i64));
        }
        _ => {}
    }
    args
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "reference_item" => text(values, "reference") == "item",
        "reference_x" | "reference_y" => text(values, "reference") == "point",
        "local_x" | "local_y" => false,
        "x" | "y" => !polar(values),
        "distance" | "theta" => polar(values),
        _ => true,
    }
}

fn check(values: &Values) -> Option<(&'static str, String)> {
    (text(values, "reference") == "item" && text(values, "reference_item").is_empty()).then(|| ("reference_item", "Choose the reference item.".to_owned()))
}

fn load(s: &State, form: &mut Form) {
    for name in ["x", "y", "distance"] {
        form.fill_length(name, 0);
    }
    form.fill_angle("theta", 0.0);
    form.fill_length("local_x", i64::from(s.local_origin().x));
    form.fill_length("local_y", i64::from(s.local_origin().y));
}

fn reset(s: &mut State) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let values = form.values();
    let ids: Vec<Kiid> = form.ids.iter().filter_map(|id| Kiid::parse(id)).collect();
    let Some(design) = s.engine.as_ref().map(|engine| engine.design()) else { return };
    let Some(board) = design.board.as_ref().map(|(_, board)| &**board) else { return };
    let reference = match text(&values, "reference") {
        "item" => Kiid::parse(text(&values, "reference_item")).and_then(|id| board.footprints.iter().find(|footprint| footprint.uuid == id)).map(|footprint| footprint.pos),
        "point" => Some(V2::new(number(&values, "reference_x").round() as i32, number(&values, "reference_y").round() as i32)),
        "local_origin" => Some(s.local_origin()),
        _ => Some(board.design.grid_origin),
    };
    let (Some(reference), Ok(anchor)) = (reference, selection_anchor(design, &ids)) else { return };
    let (dx, dy) = (i64::from(anchor.x) - i64::from(reference.x), i64::from(anchor.y) - i64::from(reference.y));
    let Some(form) = s.palette.form.as_mut() else { return };
    if polar(&values) {
        let r = (dx as f64).hypot(dy as f64);
        let q = if r != 0.0 { EdaAngle::from_vector_d(V2D::new(dx as f64, dy as f64)).as_degrees() } else { 0.0 };
        form.fill_length("distance", r.round() as i64);
        form.fill_angle("theta", q);
    } else {
        form.fill_length("x", dx);
        form.fill_length("y", dy);
    }
    crate::shell::palette::form::check(s);
}
