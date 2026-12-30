use kelvin_engine::core::{ArgDef, ArgKind};
use crate::dialogs::{Control, Dialog};

pub static TEST_POINTS: Dialog = Dialog {
    title: "Find test points",
    command: "board.test_points",
    report: "Probe locations",
    idle: "Enter the nets to check for exposed pads.",
    controls: &[
        Control::new(ArgDef::new("nets", ArgKind::Texts, "").required(), "Nets", "Probe"),
        Control::new(ArgDef::new("diameter_mm", ArgKind::Number, "").default("0.6"), "Minimum diameter (mm)", "Probe"),
    ],
    apply: "Find test points",
    modeless: true,
    ..Dialog::PLAIN
};
