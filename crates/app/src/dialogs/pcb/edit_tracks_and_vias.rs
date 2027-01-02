// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_edit_tracks_and_vias.cpp (the board editor's Set Track and Via Properties).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::via_protection;
use serde_json::{Value, json};

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Picker, Values, filled, on};
use crate::shell::palette::form::Form;

const EMPTY: &str = "Empty: leave unchanged.";

const fn scope(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("true"), label, "Scope")
}

const fn length(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Integer, LENGTH), label, section).help(EMPTY)
}

static CONTROLS: [Control; 18] = [
    Control::new(ArgDef::new("action", ArgKind::Text, "").values(&["specified", "netclass"]).default("\"specified\""), "Action", "Action").choices(&["Set to specified values", "Set to net class values"]),
    scope("tracks", "Tracks"),
    scope("through_vias", "Through vias"),
    scope("micro_vias", "Microvias"),
    scope("blind_vias", "Blind vias"),
    scope("buried_vias", "Buried vias"),
    Control::new(ArgDef::new("filter_net", ArgKind::Text, ""), "Filter items by net", "Filter Items").help("Type to narrow the list.").picker(Picker::Net("Any net")),
    Control::new(ArgDef::new("filter_netclass", ArgKind::Text, ""), "Filter items by net class", "Filter Items").picker(Picker::NetClass("Any net class")),
    Control::new(ArgDef::new("filter_layer", ArgKind::Text, ""), "Filter items by layer", "Filter Items").picker(Picker::Copper("Any layer")),
    length("filter_track_width", "Filter tracks by width", "Filter Items"),
    length("filter_via_diameter", "Filter vias by diameter", "Filter Items"),
    Control::new(ArgDef::new("selected_only", ArgKind::Bool, "").default("false"), "Selected items only", "Filter Items"),
    length("track_width", "Track width", "Set to Specified Values"),
    length("via_diameter", "Via diameter", "Set to Specified Values"),
    length("via_drill", "Via drill", "Set to Specified Values"),
    Control::new(ArgDef::new("annular_rings", ArgKind::Text, "").values(&["keep_all", "remove_unused_except_start_and_end", "remove_all_unused", "start_and_end_only"]), "Via annular rings", "Set to Specified Values")
        .choices(&["Keep all", "Remove unused, keep start and end", "Remove all unused", "Start and end only"])
        .help("None chosen: leave unchanged."),
    Control::new(ArgDef::new("protection", ArgKind::Text, "").values(&via_protection::KEYS), "Via protection features", "Set to Specified Values").choices(&via_protection::LABELS).help("None chosen: leave unchanged."),
    Control::new(ArgDef::new("layer", ArgKind::Text, ""), "Layer", "Set to Specified Values").help("Moves the tracks. Type to narrow the list.").picker(Picker::Copper("No change")),
];

pub static EDIT_TRACKS_AND_VIAS: Dialog = Dialog {
    title: "Set Track and Via Properties",
    command: "board.edit_tracks_and_vias",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Apply and Close",
    beside: true,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "track_width" | "via_diameter" | "via_drill" | "annular_rings" | "protection" | "layer" => values.get("action").and_then(Value::as_str) != Some("netclass"),
        _ => true,
    }
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.extend(filled(values, CONTROLS.iter().map(|control| control.def.name).filter(|name| *name != "selected_only")));
    if on(values, "selected_only") {
        args.insert("selection".into(), json!(form.ids));
    }
    args
}
