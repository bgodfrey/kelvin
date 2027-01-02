// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_swap_layers.cpp (the grid of copper layers and the layer that takes their items).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Picker, Values};
use crate::shell::State;
use crate::shell::palette::form::Form;

const COPPER: usize = 32;

const SOURCES: [&str; COPPER] = [
    "F.Cu", "In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu", "In5.Cu", "In6.Cu", "In7.Cu", "In8.Cu", "In9.Cu", "In10.Cu", "In11.Cu", "In12.Cu", "In13.Cu", "In14.Cu", "In15.Cu", "In16.Cu", "In17.Cu", "In18.Cu", "In19.Cu", "In20.Cu",
    "In21.Cu", "In22.Cu", "In23.Cu", "In24.Cu", "In25.Cu", "In26.Cu", "In27.Cu", "In28.Cu", "In29.Cu", "In30.Cu", "B.Cu",
];

const NAMES: [&str; COPPER] = [
    "to_0", "to_1", "to_2", "to_3", "to_4", "to_5", "to_6", "to_7", "to_8", "to_9", "to_10", "to_11", "to_12", "to_13", "to_14", "to_15", "to_16", "to_17", "to_18", "to_19", "to_20", "to_21", "to_22", "to_23", "to_24", "to_25",
    "to_26", "to_27", "to_28", "to_29", "to_30", "to_31",
];

const fn row(at: usize) -> Control {
    Control::new(ArgDef::new(NAMES[at], ArgKind::Text, ""), "", "Move Items on Layer to Layer").picker(Picker::Copper("Stay")).source(at)
}

const fn rows() -> [Control; COPPER + 1] {
    let mut controls = [const { Control::new(ArgDef::new("copper_layers", ArgKind::Integer, ""), "", "") }; COPPER + 1];
    let mut at = 0;
    while at < COPPER {
        controls[at] = row(at);
        at += 1;
    }
    controls
}

static CONTROLS: [Control; COPPER + 1] = rows();

pub static SWAP_LAYERS: Dialog = Dialog {
    title: "Swap Layers",
    command: "board.swap_layers",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Swap layers",
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn count(values: &Values) -> usize {
    values.get("copper_layers").and_then(Value::as_u64).unwrap_or(2) as usize
}

fn shown(values: &Values, name: &str) -> bool {
    let Some(at) = NAMES.iter().position(|row| *row == name) else { return false };
    at == 0 || at == COPPER - 1 || at < count(values).saturating_sub(1)
}

fn load(s: &State, form: &mut Form) {
    let copper: Vec<_> = s.shown_layers().iter().filter(|layer| kelvin_engine::settings::layer_id::is_copper_layer(i32::from(layer.id.0))).collect();
    form.fill("copper_layers", &copper.len().to_string());
    for (at, layer) in copper.iter().enumerate() {
        let slot = if at + 1 == copper.len() { COPPER - 1 } else { at };
        form.fill(NAMES[slot], &layer.name);
    }
}

fn args(values: &Values, _: &Form) -> Values {
    let mut map = serde_json::Map::new();
    for (at, source) in SOURCES.iter().enumerate().filter(|(at, _)| shown(values, NAMES[*at])) {
        if let Some(destination) = values.get(NAMES[at]).and_then(Value::as_str).filter(|name| !name.is_empty()) {
            map.insert((*source).to_owned(), json!(destination));
        }
    }
    let mut args = Values::new();
    args.insert("map".into(), Value::Object(map));
    args
}
