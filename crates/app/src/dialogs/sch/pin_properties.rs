// Port of KiCad 10.0.8 eeschema/dialogs/dialog_pin_properties.cpp (TransferDataToWindow and TransferDataFromWindow of a pin of the symbol editor: name, number, position, length, orientation, electrical type, graphic style, text sizes, visibility, common to all units and body styles).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::core::symbol_edit::orientation_name;
use kelvin_engine::sch::{pin_shape_token, pin_type_token};
use kelvin_engine::sch::lib_symbol::{LibItem, Pin};
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Values, given, subject_line};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::palette::form_alternates::{AlternatesDraft, Alternate, SECTION, sync_from_fields};

pub const TYPES: [&str; 12] = ["input", "output", "bidirectional", "tri_state", "passive", "free", "unspecified", "power_in", "power_out", "open_collector", "open_emitter", "no_connect"];
pub const TYPE_LABELS: [&str; 12] = ["Input", "Output", "Bidirectional", "Tri-state", "Passive", "Free", "Unspecified", "Power input", "Power output", "Open collector", "Open emitter", "Unconnected"];
pub const SHAPES: [&str; 9] = ["line", "inverted", "clock", "inverted_clock", "input_low", "clock_low", "output_low", "edge_clock_high", "non_logic"];
pub const SHAPE_LABELS: [&str; 9] = ["Line", "Inverted", "Clock", "Inverted clock", "Input low", "Clock low", "Output low", "Falling edge clock", "Non-logic"];
pub const ORIENTATIONS: [&str; 4] = ["right", "left", "up", "down"];
pub const ORIENTATION_LABELS: [&str; 4] = ["Right", "Left", "Up", "Down"];
const LENGTH: &str = "A length in nanometres.";

static CONTROLS: [Control; 19] = [
    Control::new(ArgDef::new("name", ArgKind::Text, ""), "Pin name", "Pin"),
    Control::new(ArgDef::new("number", ArgKind::Text, ""), "Pin number", "Pin"),
    Control::new(ArgDef::new("type", ArgKind::Text, "").values(&TYPES).default("\"input\""), "Electrical type", "Pin").choices(&TYPE_LABELS),
    Control::new(ArgDef::new("shape", ArgKind::Text, "").values(&SHAPES).default("\"line\""), "Graphic style", "Pin").choices(&SHAPE_LABELS),
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH).default("0"), "X position", "Position"),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH).default("0"), "Y position", "Position"),
    Control::new(ArgDef::new("orientation", ArgKind::Text, "").values(&ORIENTATIONS).default("\"right\""), "Orientation", "Position").choices(&ORIENTATION_LABELS),
    Control::new(ArgDef::new("length", ArgKind::Integer, LENGTH).default("2540000"), "Pin length", "Size"),
    Control::new(ArgDef::new("name_size", ArgKind::Integer, LENGTH).default("1270000"), "Name text size", "Size"),
    Control::new(ArgDef::new("number_size", ArgKind::Integer, LENGTH).default("1270000"), "Number text size", "Size"),
    Control::new(ArgDef::new("visible", ArgKind::Bool, "").default("true"), "Visible", "Options"),
    Control::new(ArgDef::new("all_units", ArgKind::Bool, "").default("false"), "Common to all units in symbol", "Options"),
    Control::new(ArgDef::new("all_body_styles", ArgKind::Bool, "").default("false"), "Common to all body styles (De Morgan)", "Options"),
    Control::new(ArgDef::new("alt_name", ArgKind::Text, ""), "Alternate pin name", SECTION),
    Control::new(ArgDef::new("alt_type", ArgKind::Text, "").values(&TYPES).default("\"input\""), "Electrical type", SECTION).choices(&TYPE_LABELS),
    Control::new(ArgDef::new("alt_shape", ArgKind::Text, "").values(&SHAPES).default("\"line\""), "Graphic style", SECTION).choices(&SHAPE_LABELS),
    Control::new(ArgDef::new("alt_row", ArgKind::Bool, "").default("false"), "Alternate selected", ""),
    Control::new(ArgDef::new("multi_unit", ArgKind::Bool, "").default("false"), "Symbol has several units", ""),
    Control::new(ArgDef::new("multi_body", ArgKind::Bool, "").default("false"), "Symbol has several body styles", ""),
];

pub fn type_label(token: &str) -> &'static str {
    TYPES.iter().position(|candidate| *candidate == token).map_or("", |at| TYPE_LABELS[at])
}

pub fn shape_label(token: &str) -> &'static str {
    SHAPES.iter().position(|candidate| *candidate == token).map_or("", |at| SHAPE_LABELS[at])
}

fn pin_shown(values: &Values, name: &str) -> bool {
    let on = |key: &str| values.get(key).and_then(Value::as_bool) == Some(true);
    match name {
        "alt_row" | "multi_unit" | "multi_body" => false,
        "alt_name" | "alt_type" | "alt_shape" => on("alt_row"),
        "all_units" => on("multi_unit"),
        "all_body_styles" => on("multi_body"),
        _ => true,
    }
}

fn pin_changed(form: &mut Form, name: &str) {
    if matches!(name, "alt_name" | "alt_type" | "alt_shape") {
        sync_from_fields(form);
    }
}

pub static PIN_PROPERTIES: Dialog = Dialog {
    title: "Pin Properties",
    command: "lib_pin.set",
    controls: &CONTROLS,
    args,
    shown: pin_shown,
    changed: pin_changed,
    apply: "Save pin changes",
    selection: true,
    load,
    ..Dialog::PLAIN
};

fn selected_pin(s: &State) -> Option<(String, String, Pin)> {
    let ids = s.shown_selection();
    let [id] = ids.as_slice() else { return None };
    let (library, symbol) = s.symbol_editor.open.as_deref()?.split_once(':')?;
    let view = s.symbol_view(library, symbol).ok()?;
    view.items.iter().find_map(|item| match item {
        LibItem::Pin(pin) if pin.uuid == *id => Some((library.to_owned(), symbol.to_owned(), pin.clone())),
        _ => None,
    })
}

pub fn open(s: &mut State) -> bool {
    if selected_pin(s).is_none() {
        return false;
    }
    crate::dialogs::open(s, &PIN_PROPERTIES);
    true
}

fn load(s: &State, form: &mut Form) {
    let Some((library, symbol, pin)) = selected_pin(s) else { return };
    let editor = &s.symbol_editor;
    let unit = if pin.unit == 0 { editor.unit } else { pin.unit };
    let body_style = if pin.body_style == 0 { editor.body_style } else { pin.body_style };
    form.subject = subject_line([&format!("Pin {}", pin.number), &pin.name, &symbol]);
    form.pool = vec![library, symbol, unit.to_string(), body_style.to_string()];
    form.fill("name", &pin.name);
    form.fill("number", &pin.number);
    form.choose("type", pin_type_token(pin.kind));
    form.choose("shape", pin_shape_token(pin.shape));
    form.fill_length("x", i64::from(pin.position.x) * 100);
    form.fill_length("y", i64::from(pin.position.y) * 100);
    form.choose("orientation", orientation_name(pin.orientation));
    form.fill_length("length", i64::from(pin.length) * 100);
    form.fill_length("name_size", i64::from(pin.name_text_size) * 100);
    form.fill_length("number_size", i64::from(pin.number_text_size) * 100);
    form.toggle("visible", pin.visible);
    form.toggle("all_units", pin.unit == 0);
    form.toggle("all_body_styles", pin.body_style == 0);
    let (multi_unit, multi_body) = s.symbol_view(&form.pool[0], &form.pool[1]).map_or((false, false), |view| (view.unit_count > 1, view.is_multi_body_style()));
    form.toggle("multi_unit", multi_unit);
    form.toggle("multi_body", multi_body);
    let rows = pin.alternates.values().map(|alternate| Alternate { name: alternate.name.clone(), kind: pin_type_token(alternate.kind).to_owned(), shape: pin_shape_token(alternate.shape).to_owned() }).collect();
    form.alternates = Some(Box::new(AlternatesDraft { enabled: !multi_body, rows, selected: None }));
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    let pooled = |at: usize| form.pool.get(at).cloned().unwrap_or_default();
    args.insert("id".to_owned(), json!(form.ids.first()));
    args.insert("library".to_owned(), json!(pooled(0)));
    args.insert("symbol".to_owned(), json!(pooled(1)));
    args.extend(given(values, ["name", "number", "type", "shape", "orientation", "length", "name_size", "number_size", "visible"]));
    let coordinate = |name: &str| values.get(name).and_then(Value::as_i64).unwrap_or(0);
    args.insert("at".to_owned(), json!([coordinate("x"), coordinate("y")]));
    for (name, all, slot) in [("unit", "all_units", 2), ("body_style", "all_body_styles", 3)] {
        let common = values.get(all).and_then(Value::as_bool).unwrap_or(false);
        let held: i64 = if common { 0 } else { pooled(slot).parse().unwrap_or(1) };
        args.insert(name.to_owned(), json!(held));
    }
    if let Some(draft) = form.alternates.as_ref().filter(|draft| draft.enabled) {
        args.insert("alternates".to_owned(), draft.json());
    }
    args
}
