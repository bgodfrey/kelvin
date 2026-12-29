// Port of KiCad 10.0.8 eeschema/dialogs/dialog_shape_properties.cpp (TransferDataToWindow and TransferDataFromWindow of a shape in the symbol editor: border width, style and color, fill, private, common to all units and body styles).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::FillType;
use kelvin_engine::sch::lib_symbol::LibItem;
use serde_json::{Value, json};

use super::field_properties::color_text;
use crate::dialogs::{Control, Dialog, Picker, Values, text};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::feedback::Kind;

pub const STYLES: [&str; 6] = ["default", "solid", "dash", "dot", "dash_dot", "dash_dot_dot"];
pub const STYLE_LABELS: [&str; 6] = ["Default", "Solid", "Dashed", "Dotted", "Dash-Dot", "Dash-Dot-Dot"];
pub const FILLS: [&str; 4] = ["none", "outline", "background", "color"];
pub const FILL_LABELS: [&str; 4] = ["No fill", "Body outline color", "Body background color", "Custom color"];
const LENGTH: &str = "A length in nanometres.";
const COLOR_HELP: &str = "#rrggbb or #rrggbbaa, or the word default for the default color.";

static CONTROLS: [Control; 8] = [
    Control::new(ArgDef::new("stroke_width", ArgKind::Integer, LENGTH), "Width", "Border").help("Empty: the default line width."),
    Control::new(ArgDef::new("line_style", ArgKind::Text, "").values(&STYLES).default("\"default\""), "Style", "Border").choices(&STYLE_LABELS),
    Control::new(ArgDef::new("line_color", ArgKind::Text, ""), "Color", "Border").help(COLOR_HELP).picker(Picker::Colors("Default")),
    Control::new(ArgDef::new("fill", ArgKind::Text, "").values(&FILLS).default("\"none\""), "Fill", "Fill").choices(&FILL_LABELS),
    Control::new(ArgDef::new("fill_color", ArgKind::Text, ""), "Color", "Fill").help(COLOR_HELP).picker(Picker::Colors("Default")),
    Control::new(ArgDef::new("private", ArgKind::Bool, "").default("false"), "Private to Symbol Editor", "Options"),
    Control::new(ArgDef::new("all_units", ArgKind::Bool, "").default("false"), "Common to all units", "Options"),
    Control::new(ArgDef::new("all_body_styles", ArgKind::Bool, "").default("false"), "Common to all body styles", "Options"),
];

pub static LIB_SHAPE_PROPERTIES: Dialog = Dialog {
    title: "Shape Properties",
    command: "lib_shape.set",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Save shape changes",
    selection: true,
    load,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "fill_color" => text(values, "fill") == "color",
        _ => true,
    }
}

pub fn fill_token(kind: FillType) -> &'static str {
    match kind {
        FillType::Outline => "outline",
        FillType::Background => "background",
        FillType::Color => "color",
        _ => "none",
    }
}

pub fn open(s: &mut State) {
    let ids = s.shown_selection();
    let [id] = ids.as_slice() else {
        s.say(Kind::Refusal { near: None }, LIB_SHAPE_PROPERTIES.title, "Select one shape first.");
        return;
    };
    if !s.symbol_editor.parts.iter().any(|part| part.id == *id && part.shape) {
        s.say(Kind::Refusal { near: None }, LIB_SHAPE_PROPERTIES.title, "The selected item is not a shape.");
        return;
    }
    crate::dialogs::open(s, &LIB_SHAPE_PROPERTIES);
}

fn load(s: &State, form: &mut Form) {
    let editor = &s.symbol_editor;
    let Some((library, symbol)) = editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')) else { return };
    form.pool = vec![library.to_owned(), symbol.to_owned(), editor.unit.to_string(), editor.body_style.to_string()];
    let Some(id) = form.ids.first().and_then(|id| Kiid::parse(id)) else { return };
    let Ok(view) = s.symbol_view(library, symbol) else { return };
    let Some(shape) = view.items.iter().find_map(|item| match item {
        LibItem::Shape(shape) if shape.uuid == id => Some(shape),
        _ => None,
    }) else {
        return;
    };
    if shape.stroke.width > 0 {
        form.fill_length("stroke_width", i64::from(shape.stroke.width) * 100);
    }
    form.choose("line_style", shape.stroke.style.token());
    form.fill("line_color", &color_text(shape.stroke.color));
    form.choose("fill", fill_token(shape.fill.kind));
    form.fill("fill_color", &color_text(shape.fill.color));
    form.toggle("private", shape.private);
    form.toggle("all_units", shape.unit == 0);
    form.toggle("all_body_styles", shape.body_style == 0);
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    let pooled = |at: usize| form.pool.get(at).cloned().unwrap_or_default();
    args.insert("id".to_owned(), json!(form.ids.first()));
    args.insert("library".to_owned(), json!(pooled(0)));
    args.insert("symbol".to_owned(), json!(pooled(1)));
    for name in ["stroke_width", "line_style", "line_color", "fill", "private"] {
        if let Some(value) = values.get(name).filter(|value| value.as_str() != Some("")) {
            args.insert(name.to_owned(), value.clone());
        }
    }
    if text(values, "fill") == "color"
        && let Some(color) = values.get("fill_color").filter(|value| value.as_str() != Some(""))
    {
        args.insert("fill_color".to_owned(), color.clone());
    }
    for (name, all, slot) in [("unit", "all_units", 2), ("body_style", "all_body_styles", 3)] {
        let common = values.get(all).and_then(Value::as_bool).unwrap_or(false);
        let held: i64 = if common { 0 } else { pooled(slot).parse().unwrap_or(1) };
        args.insert(name.to_owned(), json!(held));
    }
    args
}
