// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_deletion.cpp (Delete Items of the board editor).

use kelvin_engine::core::{ArgDef, ArgKind};

use crate::dialogs::{Control, Dialog, Picker, Values, given, on, text as text_of};
use crate::shell::State;
use crate::shell::palette::form::Form;

const fn kind(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("false"), label, "Items to delete")
}

const fn filter(name: &'static str, default: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default(default), label, "Filter Settings")
}

static CONTROLS: [Control; 19] = [
    kind("zones", "Zones"),
    kind("text", "Text"),
    kind("board_edges", "Board outlines"),
    kind("graphics", "Graphics"),
    kind("footprints", "Footprints"),
    kind("tracks", "Tracks and vias"),
    kind("teardrops", "Teardrops"),
    kind("markers", "Markers"),
    kind("all", "Clear board"),
    filter("locked_graphics", "false", "Locked graphics"),
    filter("unlocked_graphics", "true", "Unlocked graphics"),
    filter("locked_footprints", "false", "Locked footprints"),
    filter("unlocked_footprints", "true", "Unlocked footprints"),
    filter("locked_tracks", "false", "Locked tracks"),
    filter("unlocked_tracks", "true", "Unlocked tracks"),
    filter("locked_vias", "false", "Locked vias"),
    filter("unlocked_vias", "true", "Unlocked vias"),
    Control::new(ArgDef::new("layer_scope", ArgKind::Text, "").values(&["all", "current"]).default("\"all\""), "Layers", "Layers").choices(&["All layers", "Current layer only"]),
    Control::new(ArgDef::new("layer", ArgKind::Text, ""), "Layer", "Layers").picker(Picker::Layer("No layer")),
];

pub static DELETE_ITEMS: Dialog = Dialog {
    title: "Delete Items",
    command: "board.delete_items",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Delete",
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "layer" => text_of(values, "layer_scope") == "current",
        "locked_graphics" | "unlocked_graphics" => on(values, "graphics") || on(values, "board_edges"),
        "locked_footprints" | "unlocked_footprints" => on(values, "footprints"),
        "locked_tracks" | "unlocked_tracks" | "locked_vias" | "unlocked_vias" => on(values, "tracks"),
        _ => true,
    }
}

fn load(s: &State, form: &mut Form) {
    if let Some(layer) = s.shown_layer(s.active_layer()) {
        form.fill("layer", &layer.name);
    }
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args = Values::new();
    args.extend(given(values, CONTROLS.iter().map(|control| control.def.name).filter(|name| !matches!(*name, "layer_scope" | "layer" | "markers"))));
    if text_of(values, "layer_scope") == "current"
        && let Some(layer) = values.get("layer").filter(|layer| layer.as_str().is_some_and(|name| !name.is_empty()))
    {
        args.insert("layer".into(), layer.clone());
    }
    args
}
