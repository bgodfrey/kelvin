// Port of KiCad 10.0.8 eeschema/dialogs/dialog_global_edit_text_and_graphics.cpp (the schematic editor's Edit Text and Graphic Properties).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::json;

use crate::dialogs::{Control, Dialog, Picker, Values, on, text};
use crate::shell::palette::form::Form;

const LENGTH: &str = "A length in nanometres.";
const LEAVE: &[&str] = &["leave", "on", "off"];
const LEAVE_LABELS: &[&str] = &["Leave unchanged", "Yes", "No"];
const EMPTY: &str = "Empty: leave unchanged.";
const COLOR: &str = "#rrggbb or #rrggbbaa. default removes the color. Empty: leave unchanged.";

const fn scope(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("true"), label, "Scope")
}

const fn filter(name: &'static str, label: &'static str, help: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, ""), label, "Filter Items").help(help)
}

const fn tri(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").values(LEAVE).default("\"leave\""), label, "Set To").choices(LEAVE_LABELS).three_state()
}

const fn length(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Integer, LENGTH), label, "Set To").help(EMPTY)
}

const fn color(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, ""), label, "Set To").help(COLOR).picker(Picker::Colors("No change"))
}

const fn choice(name: &'static str, label: &'static str, values: &'static [&'static str], labels: &'static [&'static str]) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").values(values).default("\"leave\""), label, "Set To").choices(labels)
}

static CONTROLS: [Control; 35] = [
    scope("references", "Reference designators"),
    scope("values", "Values"),
    scope("other_fields", "Other symbol fields"),
    scope("wires", "Wires and wire labels"),
    scope("buses", "Buses and bus labels"),
    scope("global_labels", "Global labels"),
    scope("hier_labels", "Hierarchical labels"),
    scope("label_fields", "Label fields"),
    scope("sheet_titles", "Sheet titles"),
    scope("sheet_fields", "Other sheet fields"),
    scope("sheet_pins", "Sheet pins"),
    scope("sheet_borders", "Sheet borders and backgrounds"),
    scope("schematic_graphics", "Schematic text and graphics"),
    filter("filter_field_name", "By field name", "A pattern with * and ?. Empty: every field."),
    filter("filter_reference", "By parent reference designator", "A pattern with * and ?. Empty: every symbol."),
    filter("filter_symbol", "By parent symbol library id", "A pattern with * and ?. Empty: every symbol."),
    Control::new(ArgDef::new("filter_symbol_type", ArgKind::Text, "").values(&["any", "non_power", "power"]).default("\"any\""), "By parent symbol type", "Filter Items").choices(&["Any symbol", "Non-power symbols", "Power symbols"]),
    filter("filter_net", "By net", "A pattern with * and ?. Empty: every item."),
    Control::new(ArgDef::new("selected_only", ArgKind::Bool, "").default("false"), "Selected items only", "Filter Items"),
    Control::new(ArgDef::new("font", ArgKind::Text, ""), "Font", "Set To").help("Type to narrow the list.").picker(Picker::Font("No change")),
    color("text_color", "Text color"),
    length("text_size", "Text size"),
    tri("bold", "Bold"),
    tri("italic", "Italic"),
    choice("orientation", "Orientation (labels only)", &["leave", "right", "up", "left", "down"], &["Leave unchanged", "Right", "Up", "Left", "Down"]),
    choice("h_align", "H align", &["leave", "left", "center", "right"], &["Leave unchanged", "Left", "Center", "Right"]),
    choice("v_align", "V align", &["leave", "top", "center", "bottom"], &["Leave unchanged", "Top", "Center", "Bottom"]),
    tri("visible", "Visible (fields only)"),
    tri("show_field_names", "Show field name (fields only)"),
    length("line_width", "Line width"),
    color("line_color", "Line color"),
    choice("line_style", "Line style", &["leave", "solid", "dash", "dot", "dash_dot", "dash_dot_dot"], &["Leave unchanged", "Solid", "Dashed", "Dotted", "Dash-Dot", "Dash-Dot-Dot"]),
    color("fill_color", "Fill color"),
    length("junction_size", "Junction size"),
    color("junction_color", "Junction color"),
];

pub static SCH_EDIT_TEXT_AND_GRAPHICS: Dialog = Dialog {
    title: "Edit Text and Graphic Properties",
    command: "schematic.edit_text_and_graphics",
    controls: &CONTROLS,
    args,
    apply: "Apply and Close",
    beside: true,
    ..Dialog::PLAIN
};

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    for control in CONTROLS.iter().map(|control| control.def.name).filter(|name| !matches!(*name, "selected_only" | "bold" | "italic" | "visible" | "show_field_names")) {
        if let Some(value) = values.get(control).filter(|value| !value.is_null() && !matches!(value.as_str(), Some("" | "leave" | "any"))) {
            args.insert(control.to_owned(), value.clone());
        }
    }
    for name in ["bold", "italic", "visible", "show_field_names"] {
        match text(values, name) {
            "on" => args.insert(name.to_owned(), json!(true)),
            "off" => args.insert(name.to_owned(), json!(false)),
            _ => None,
        };
    }
    if on(values, "selected_only") {
        args.insert("selection".into(), json!(form.ids));
    }
    args
}
