// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_cleanup_graphics.cpp (the Cleanup Graphics dialog of the board editor, with its preview of the changes).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::Value;

use super::LENGTH;
use crate::dialogs::{Button, Control, Dialog, Values, on, preview_cleanup};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 6] = [
    Control::new(ArgDef::new("merge_rects", ArgKind::Bool, "").default("false"), "Merge lines into rectangles", "Options"),
    Control::new(ArgDef::new("delete_redundant", ArgKind::Bool, "").default("false"), "Delete redundant graphics", "Options"),
    Control::new(ArgDef::new("merge_pads", ArgKind::Bool, "").default("false"), "Merge overlapping graphics into pads", "Options")
        .help("Regroups the shapes that overlap a pad into the pad. Pads of a net tie pad group are not merged."),
    Control::new(ArgDef::new("fix_board_outlines", ArgKind::Bool, "").default("false"), "Fix discontinuities in board outlines", "Options")
        .help("Joins the end points of the board outline shapes that lie within the tolerance. The preview does not show this change."),
    Control::new(ArgDef::new("tolerance", ArgKind::Integer, LENGTH).default("2000000"), "Tolerance", "Options"),
    Control::new(ArgDef::new("document", ArgKind::Text, ""), "", ""),
];

static BUTTONS: [Button; 1] = [Button { label: "Preview changes", press: preview_cleanup }];

pub static CLEANUP_GRAPHICS: Dialog = Dialog {
    report: "Changes to apply",
    idle: "Preview changes lists what Update PCB would do. Update PCB makes the changes.",
    title: "Cleanup Graphics",
    command: "board.cleanup_graphics",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Update PCB",
    buttons: &BUTTONS,
    modeless: true,
    load,
    ..Dialog::PLAIN
};

pub static CLEANUP_GRAPHICS_FOOTPRINT: Dialog = Dialog {
    idle: "Preview changes lists what Update Footprint would do. Update Footprint makes the changes.",
    command: "footprint.cleanup_graphics",
    apply: "Update Footprint",
    ..CLEANUP_GRAPHICS
};

fn in_footprint(values: &Values) -> bool {
    values.get("document").and_then(Value::as_str).is_some_and(|document| !document.is_empty())
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "document" => false,
        "merge_pads" => in_footprint(values),
        "fix_board_outlines" => !in_footprint(values),
        "tolerance" => !in_footprint(values) && on(values, "fix_board_outlines"),
        _ => true,
    }
}

fn load(s: &State, form: &mut Form) {
    if form.dialog.is_some_and(|dialog| dialog.command == "footprint.cleanup_graphics") {
        form.fill("document", s.footprint_editor.open.as_deref().unwrap_or_default());
    }
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args = values.clone();
    let removed: [&str; 2] = if in_footprint(values) { ["fix_board_outlines", "tolerance"] } else { ["merge_pads", "document"] };
    for name in removed {
        args.remove(name);
    }
    args
}
