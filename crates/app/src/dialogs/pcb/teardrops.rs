// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_edit_teardrops.cpp (the board editor's Set Teardrops).

use kelvin_engine::core::setup::global_targets;
use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Picker, Values, on, text};
use crate::shell::State;
use crate::shell::palette::form::Form;

const KEEP: &str = "Empty: each teardrop keeps its value.";
const PERCENT: &str = "A percentage.";

const fn target(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("true"), label, "Scope")
}

const fn filter(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("false"), label, "Filter Items")
}

const fn yes_no(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").values(&["yes", "no"]), label, "Specified Values").choices(&["Yes", "No"]).help(KEEP)
}

const fn value(name: &'static str, kind: ArgKind, hint: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, kind, hint), label, "Specified Values").help(KEEP)
}

static CONTROLS: [Control; 20] = [
    Control::new(ArgDef::new("action", ArgKind::Text, "").values(&["add", "specified", "remove", "remove_all"]).default("\"add\""), "", "Action")
        .choices(&["Add teardrops with default values for shape", "Add teardrops with specified values", "Remove teardrops", "Remove all teardrops"])
        .help("With existing teardrops only, the first two change existing teardrops and add none. Remove all ignores the filters. The defaults are on the Teardrops page of Board Setup."),
    yes_no("prefer_zone_connection", "Prefer zone connection"),
    yes_no("allow_two_tracks", "Allow teardrops to span two track segments"),
    value("width_to_size_filter_percent", ArgKind::Number, PERCENT, "Track width limit").help("Maximum pad or via size to track width ratio that creates a teardrop. 100 always creates one. Empty: each teardrop keeps its value."),
    value("length_percent", ArgKind::Number, PERCENT, "Best length (L)"),
    value("max_length", ArgKind::Integer, LENGTH, "Maximum length (L)"),
    value("width_percent", ArgKind::Number, PERCENT, "Best width (W)"),
    value("max_width", ArgKind::Integer, LENGTH, "Maximum width (W)"),
    yes_no("curved_edges", "Curved edges"),
    target("vias", "Vias"),
    target("pth_pads", "PTH pads"),
    target("smd_pads", "SMD pads"),
    Control::new(ArgDef::new("track_to_track", ArgKind::Bool, "").default("false"), "Track to track", "Scope")
        .help("Track-to-track teardrops follow the default values of Board Setup, so they take no specified values."),
    Control::new(ArgDef::new("t_junctions", ArgKind::Bool, "").default("false"), "T-junctions (entire board)", "Scope")
        .help("Filters do not apply to T-junctions. KiCad 10 removes these teardrops when it refills zones."),
    Control::new(ArgDef::new("net", ArgKind::Text, ""), "Filter items by net", "Filter Items").help("Type to narrow the list.").picker(Picker::Net("Any net")),
    Control::new(ArgDef::new("netclass", ArgKind::Text, ""), "Filter items by net class", "Filter Items").picker(Picker::NetClass("Any net class")),
    Control::new(ArgDef::new("layer", ArgKind::Text, ""), "Filter items by layer", "Filter Items").picker(Picker::Copper("Any layer")),
    filter("round_pads_only", "Round pads only"),
    filter("existing_only", "Existing teardrops only"),
    filter("selected_only", "Selected items only"),
];

pub static TEARDROPS: Dialog = Dialog {
    title: "Set Teardrops",
    command: "board.edit_teardrops",
    controls: &CONTROLS,
    args,
    shown,
    check,
    apply: "Apply and Close",
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn check(values: &Values) -> Option<(&'static str, String)> {
    let specified = text(values, "action") == "specified";
    (specified && on(values, "track_to_track")).then(|| ("track_to_track", "Track-to-track teardrops take no specified values.".to_owned()))
}

fn shown(values: &Values, name: &str) -> bool {
    let action = values.get("action").and_then(Value::as_str);
    match name {
        "t_junctions" => !matches!(action, Some("specified" | "remove_all")),
        "prefer_zone_connection" | "allow_two_tracks" | "width_to_size_filter_percent" | "length_percent" | "max_length" | "width_percent" | "max_width" | "curved_edges" => action == Some("specified"),
        _ => true,
    }
}

fn load(s: &State, form: &mut Form) {
    let Some(file) = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| &project.file) else { return };
    let targets = global_targets(file);
    form.toggle("vias", targets.vias);
    form.toggle("pth_pads", targets.pth_pads);
    form.toggle("smd_pads", targets.smd_pads);
    form.toggle("track_to_track", targets.track_to_track);
    form.toggle("t_junctions", targets.t_junction);
    form.toggle("round_pads_only", targets.round_shapes_only);
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    let action = values.get("action").and_then(Value::as_str).unwrap_or("add");
    for name in CONTROLS.iter().map(|control| control.def.name).filter(|name| shown(values, name)) {
        let Some(value) = values.get(name).filter(|value| !value.is_null() && value.as_str() != Some("")) else { continue };
        let converted = match (name, value.as_str()) {
            ("prefer_zone_connection" | "allow_two_tracks" | "curved_edges", Some(answer)) => json!(answer == "yes"),
            _ => value.clone(),
        };
        args.insert(name.to_owned(), converted);
    }
    args.insert("action".into(), json!(action));
    if on(values, "selected_only") {
        args.insert("selection".into(), json!(form.ids));
    }
    args
}
