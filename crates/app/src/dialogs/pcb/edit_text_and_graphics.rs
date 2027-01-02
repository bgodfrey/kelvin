// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_edit_text_and_graphics.cpp (the board editor's Edit Text and Graphic Properties).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::json;

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Picker, Values, filled, on, text, title_key};
use crate::shell::State;
use crate::shell::palette::form::Form;

const LEAVE: &[&str] = &["leave", "on", "off"];
const LEAVE_LABELS: &[&str] = &["Leave unchanged", "Yes", "No"];
const EMPTY: &str = "Empty: leave unchanged.";

const fn scope(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("true"), label, "Scope")
}

const fn tri(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").values(LEAVE).default("\"leave\""), label, "Set to Specified Values").choices(LEAVE_LABELS)
}

const fn length(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Integer, LENGTH), label, "Set to Specified Values").help(EMPTY)
}

static CONTROLS: [Control; 27] = [
    Control::new(ArgDef::new("action", ArgKind::Text, "").values(&["specified", "defaults"]).default("\"specified\""), "Action", "Action").choices(&["Set to specified values", "Set to layer default values"]),
    scope("references", "Reference designators"),
    scope("values", "Values"),
    scope("other_fields", "Other footprint fields"),
    scope("board_graphics", "PCB graphic items"),
    scope("board_text", "PCB text items"),
    scope("board_dimensions", "PCB dimensions"),
    scope("footprint_graphics", "Footprint graphic items"),
    scope("footprint_text", "Footprint text items"),
    scope("footprint_dimensions", "Footprint dimensions"),
    Control::new(ArgDef::new("filter_layer", ArgKind::Text, ""), "By layer", "Filter Items").help("Type to narrow the list.").picker(Picker::Layer("Any layer")),
    Control::new(ArgDef::new("filter_reference", ArgKind::Text, ""), "By parent reference designator", "Filter Items").help("A pattern with * and ?. Empty: every footprint."),
    Control::new(ArgDef::new("filter_footprint", ArgKind::Text, ""), "By parent footprint library link", "Filter Items").help("A pattern with * and ?. Empty: every footprint."),
    Control::new(ArgDef::new("selected_only", ArgKind::Bool, "").default("false"), "Selected items only", "Filter Items"),
    Control::new(ArgDef::new("layer", ArgKind::Text, ""), "Layer", "Set to Specified Values").help("Type to narrow the list.").picker(Picker::Layer("No change")),
    length("line_width", "Line thickness"),
    length("text_width", "Text width"),
    length("text_height", "Text height"),
    length("thickness", "Text thickness"),
    Control::new(ArgDef::new("auto_thickness", ArgKind::Bool, "").default("false"), "Text thickness from the text size", "Set to Specified Values"),
    tri("bold", "Bold"),
    tri("italic", "Italic"),
    tri("keep_upright", "Keep upright"),
    tri("visible", "Visible (fields only)"),
    Control::new(ArgDef::new("font", ArgKind::Text, ""), "Font", "Set to Specified Values").help("Type to narrow the list.").picker(Picker::Font("No change")),
    Control::new(ArgDef::new("center_on_footprint", ArgKind::Bool, "").default("false"), "Center on footprint", "Set to Specified Values").help("Moves the text of each footprint to its center."),
    Control::new(ArgDef::new("document", ArgKind::Text, ""), "", ""),
];

pub static EDIT_TEXT_AND_GRAPHICS: Dialog = Dialog {
    title: "Edit Text and Graphic Properties",
    command: "board.edit_text_and_graphics",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Apply and Close",
    beside: true,
    ..Dialog::PLAIN
};

pub static EDIT_TEXT_AND_GRAPHICS_FOOTPRINT: Dialog = Dialog { key: footprint_key, load: load_footprint, ..EDIT_TEXT_AND_GRAPHICS };

fn footprint_key(form: &Form) -> String {
    format!("{} (footprint)", title_key(form))
}

fn load_footprint(s: &State, form: &mut Form) {
    form.fill("document", s.footprint_editor.open.as_deref().unwrap_or_default());
}

fn in_footprint(values: &Values) -> bool {
    !text(values, "document").is_empty()
}

const BOARD_ONLY: [&str; 5] = ["board_graphics", "board_text", "board_dimensions", "filter_reference", "filter_footprint"];

fn shown(values: &Values, name: &str) -> bool {
    if name == "document" || (in_footprint(values) && BOARD_ONLY.contains(&name)) {
        return false;
    }
    !matches!(name, "layer" | "line_width" | "text_width" | "text_height" | "thickness" | "auto_thickness" | "bold" | "italic" | "keep_upright" | "visible" | "font" | "center_on_footprint") || text(values, "action") != "defaults"
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.extend(filled(values, CONTROLS.iter().map(|control| control.def.name).filter(|name| !matches!(*name, "selected_only" | "bold" | "italic" | "keep_upright" | "visible"))));
    for name in ["bold", "italic", "keep_upright", "visible"] {
        match text(values, name) {
            "on" => args.insert(name.to_owned(), json!(true)),
            "off" => args.insert(name.to_owned(), json!(false)),
            _ => None,
        };
    }
    if on(values, "selected_only") {
        args.insert("selection".into(), json!(form.ids));
    }
    if in_footprint(values) {
        for name in BOARD_ONLY {
            args.remove(name);
        }
    }
    args
}
