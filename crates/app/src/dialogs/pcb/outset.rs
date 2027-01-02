// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_outset_items.cpp with the board editor's first values of
// pcbnew/tools/convert_tool.cpp (CONVERT_TOOL::OutsetItems).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use super::LENGTH;
use kelvin_engine::core::pcb_draw::line_thickness;
use kelvin_engine::pcb::layer::PcbLayerId;

use crate::dialogs::{Button, Control, Dialog, Picker, Values, on};
use crate::shell::State;
use crate::shell::palette::form::Form;

const ITEM_WIDTHS: &str = "This is not possible for items like pads, which will still use the value below.";

const OUTSET_PRESETS: [i32; 8] = [100_000, 110_000, 150_000, 250_000, 260_000, 500_000, 1_000_000, 2_000_000];
const LINE_WIDTH_PRESETS: [i32; 5] = [50_000, 100_000, 120_000, 150_000, 200_000];
const GRID_PRESETS: [i32; 1] = [10_000];

static CONTROLS: [Control; 9] = [
    Control::new(ArgDef::new("outset", ArgKind::Integer, LENGTH).default("1000000"), "Outset", "").picker(Picker::Lengths(&OUTSET_PRESETS)),
    Control::new(ArgDef::new("round_to_grid", ArgKind::Bool, "").default("false"), "Round outwards to grid multiples (when possible)", "")
        .help("This is only possible for rectangular outsets."),
    Control::new(ArgDef::new("round_corners", ArgKind::Bool, "").default("true"), "Round corners (when possible)", ""),
    Control::new(ArgDef::new("grid_size", ArgKind::Integer, LENGTH).default("10000"), "Grid size", "").picker(Picker::Lengths(&GRID_PRESETS)),
    Control::new(ArgDef::new("copy_layers", ArgKind::Bool, "").default("true"), "Copy item layers", ""),
    Control::new(ArgDef::new("layer", ArgKind::Text, "").default("\"Edge.Cuts\""), "Layer", "").picker(Picker::Layer("")),
    Control::new(ArgDef::new("copy_widths", ArgKind::Bool, "").default("true"), "Copy item widths (if possible)", "").help(ITEM_WIDTHS),
    Control::new(ArgDef::new("width", ArgKind::Integer, LENGTH), "Line width", "").picker(Picker::Lengths(&LINE_WIDTH_PRESETS)).help("Empty: the Edge.Cuts line width of the board setup."),
    Control::new(ArgDef::new("delete_source", ArgKind::Bool, "").default("false"), "Delete source items after outset", ""),
];

static BUTTONS: [Button; 1] = [Button { label: "Layer Default", press: layer_default }];

pub static OUTSET: Dialog = Dialog {
    title: "Outset Items",
    command: "board_item.outset",
    controls: &CONTROLS,
    args,
    renamed: &[
        ("use_source_layers", "copy_layers"),
        ("use_source_widths", "copy_widths"),
        ("grid_rounding", "grid_size"),
        ("delete_source_items", "delete_source"),
    ],
    shown,
    check,
    apply: "Outset",
    buttons: &BUTTONS,
    selection: true,
    beside: true,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "grid_size" => on(values, "round_to_grid"),
        "layer" => !on(values, "copy_layers"),
        _ => true,
    }
}

fn check(values: &Values) -> Option<(&'static str, String)> {
    let width = values.get("width").and_then(Value::as_i64)?;
    (width <= 0).then(|| ("width", "Line width must be a positive value.".to_owned()))
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("ids".into(), json!(form.ids));
    let mut copy = |from: &str, to: &str| {
        if let Some(value) = values.get(from) {
            args.insert(to.to_owned(), value.clone());
        }
    };
    copy("outset", "outset");
    copy("round_corners", "round_corners");
    copy("copy_layers", "use_source_layers");
    copy("copy_widths", "use_source_widths");
    copy("layer", "layer");
    copy("width", "width");
    copy("delete_source", "delete_source_items");
    if on(values, "round_to_grid") {
        copy("grid_size", "grid_rounding");
    }
    args
}

pub fn save_recent_values(s: &mut State, args: &Value) {
    for (field, key) in [("outset", "outset"), ("width", "width"), ("grid_size", "grid_rounding")] {
        let Some(value) = args.get(key).and_then(Value::as_i64).and_then(|nm| i32::try_from(nm).ok()) else { continue };
        let recent = s.palette.recent_lengths.entry(field).or_default();
        recent.retain(|known| *known != value);
        recent.push(value);
    }
}

fn layer_default(s: &mut State) {
    let Some(name) = s.palette.form.as_ref().and_then(|form| form.values().get("layer").and_then(Value::as_str).map(str::to_owned)) else { return };
    let Some(row) = s.shown_layers().iter().find(|row| row.name == name) else { return };
    let width = line_thickness(s.engine.as_ref().and_then(|engine| engine.project.as_ref()), PcbLayerId(i32::from(row.id.0)));
    if let Some(form) = s.palette.form.as_mut() {
        form.fill_length("width", i64::from(width));
    }
    crate::shell::palette::form::check(s);
}
