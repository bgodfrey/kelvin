// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_enum_pads.cpp (the prefix, the first number and the step of the pad numbering tool).

use kelvin_engine::core::{ArgDef, ArgKind};

use crate::dialogs::{Control, Dialog, Values, filled};
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 3] = [
    Control::new(ArgDef::new("prefix", ArgKind::Text, "The text before each number.").default("\"\""), "Pad name prefix", "Numbering").help("Pad names are restricted to 4 characters (including number)."),
    Control::new(ArgDef::new("start", ArgKind::Integer, "The first number.").default("1"), "First pad number", "Numbering"),
    Control::new(ArgDef::new("step", ArgKind::Integer, "The increment.").default("1"), "Numbering step", "Numbering"),
];

pub static RENUMBER_PADS: Dialog = Dialog {
    title: "Pad Enumeration Settings",
    command: "footprint.renumber_pads",
    controls: &CONTROLS,
    args,
    apply: "Renumber",
    ..Dialog::PLAIN
};

fn args(values: &Values, _: &Form) -> Values {
    filled(values, ["prefix", "start", "step"]).collect()
}
