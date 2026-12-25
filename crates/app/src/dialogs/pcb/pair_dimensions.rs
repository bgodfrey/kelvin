// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_pns_diff_pair_dimensions.cpp (the width, the gap and the via gap of the
// custom differential pair of the interactive router).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Values};
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 4] = [
    Control::new(ArgDef::new("width", ArgKind::Integer, LENGTH).default("200000"), "Width", "Differential pair"),
    Control::new(ArgDef::new("gap", ArgKind::Integer, LENGTH).default("250000"), "Track gap", "Differential pair"),
    Control::new(ArgDef::new("via_gap", ArgKind::Integer, LENGTH).default("250000"), "Via gap", "Differential pair"),
    Control::new(ArgDef::new("via_gap_same", ArgKind::Bool, "").default("true"), "Via gap same as track gap", "Differential pair"),
];

pub static PAIR_DIMENSIONS: Dialog = Dialog {
    title: "Differential Pair Dimensions",
    command: "route.set_sizes",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Save dimensions",
    ..Dialog::PLAIN
};

fn same(values: &Values) -> bool {
    values.get("via_gap_same").and_then(Value::as_bool).unwrap_or(true)
}

fn shown(values: &Values, name: &str) -> bool {
    name != "via_gap" || !same(values)
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args = Values::new();
    let given = |name: &str| values.get(name).filter(|value| value.is_number()).cloned();
    if let Some(width) = given("width") {
        args.insert("diff_pair_width".into(), width);
    }
    if let Some(gap) = given("gap") {
        args.insert("diff_pair_gap".into(), gap);
    }
    if let (false, Some(via_gap)) = (same(values), given("via_gap")) {
        args.insert("diff_pair_via_gap".into(), via_gap);
    }
    args
}

pub fn base() -> Value {
    json!({ "choice": "diff_pair_custom" })
}

pub fn fill(form: &mut Form, width: i32, gap: i32, via_gap: i32) {
    form.fill_length("width", i64::from(width));
    form.fill_length("gap", i64::from(gap));
    form.fill_length("via_gap", i64::from(via_gap));
    form.toggle("via_gap_same", via_gap == gap);
}
