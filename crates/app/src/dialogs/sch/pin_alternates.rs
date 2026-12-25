// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_properties.cpp (the pin table: the column Alternate with the choices of the library pin, SetValue and OnPinTableCellEdited).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::unescape_string;
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::screen::SchItem;
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Values, text};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::feedback::Kind;

static CONTROLS: [Control; 2] = [
    Control::new(ArgDef::new("pin", ArgKind::Text, ""), "Pin", "").help("A pin of the symbol that its library symbol gives alternate functions."),
    Control::new(ArgDef::new("alt", ArgKind::Text, ""), "Alternate", "").help("The function of the pin: the name of the library pin or one of its alternates."),
];

pub static PIN_ALTERNATES: Dialog = Dialog {
    title: "Pin Alternates",
    command: "symbol.pin_alt",
    controls: &CONTROLS,
    args,
    changed,
    apply: "Save alternate functions",
    selection: true,
    load,
    ..Dialog::PLAIN
};

pub fn rows(s: &State, id: Kiid) -> Vec<Value> {
    let (Some(engine), Some(sheets)) = (s.engine.as_ref(), s.sheets.as_ref()) else { return Vec::new() };
    let Some(schematic) = engine.design().schematic.as_ref() else { return Vec::new() };
    let screen = sheets.screen(schematic);
    let Some(SchItem::Symbol(symbol)) = screen.items.iter().find(|item| item.uuid() == id) else { return Vec::new() };
    let Some(lib) = screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else { return Vec::new() };
    let mut rows: Vec<Value> = symbol
        .pins
        .iter()
        .filter_map(|pin| {
            let LibItem::Pin(lib_pin) = lib.items.get(pin.lib_pin?)? else { return None };
            if lib_pin.alternates.is_empty() {
                return None;
            }
            let base = unescape_string(&lib_pin.name);
            let current = if pin.alt.is_empty() { base.clone() } else { unescape_string(&pin.alt) };
            let choices: Vec<String> = std::iter::once(base.clone()).chain(lib_pin.alternates.keys().map(|name| unescape_string(name))).collect();
            Some(json!({ "number": pin.number, "label": format!("{} ({base})", pin.number), "current": current, "choices": choices }))
        })
        .collect();
    rows.sort_by(|a, b| kelvin_engine::sch::pin_numbers::compare(a["number"].as_str().unwrap_or_default(), b["number"].as_str().unwrap_or_default()).cmp(&0));
    rows
}

pub fn open(s: &mut State) {
    let ids = s.shown_selection();
    let [id] = ids.as_slice() else {
        s.say(Kind::Refusal { near: None }, PIN_ALTERNATES.title, "Select one symbol first.");
        return;
    };
    if rows(s, *id).is_empty() {
        s.say(Kind::Info, PIN_ALTERNATES.title, "No pin of the selected symbol has alternate functions.");
        return;
    }
    crate::dialogs::open(s, &PIN_ALTERNATES);
}

fn load(s: &State, form: &mut Form) {
    let Some(id) = form.ids.first().and_then(|id| Kiid::parse(id)) else { return };
    let rows = rows(s, id);
    let labels: Vec<String> = rows.iter().filter_map(|row| row["label"].as_str()).map(str::to_owned).collect();
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "pin") {
        field.set_choices(&labels, (!labels.is_empty()).then_some(0));
    }
    form.pool = rows.iter().map(Value::to_string).collect();
    changed(form, "pin");
}

fn chosen(form: &Form) -> Option<Value> {
    let wanted = text(&form.values(), "pin").to_owned();
    form.pool.iter().filter_map(|row| serde_json::from_str::<Value>(row).ok()).find(|row| row["label"] == wanted.as_str())
}

fn changed(form: &mut Form, name: &str) {
    if name != "pin" {
        return;
    }
    let Some(row) = chosen(form) else { return };
    let choices: Vec<String> = row["choices"].as_array().into_iter().flatten().filter_map(|choice| choice.as_str().map(str::to_owned)).collect();
    let current = choices.iter().position(|choice| row["current"] == choice.as_str());
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "alt") {
        field.set_choices(&choices, current.or(Some(0)));
    }
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    if let Some(id) = form.ids.first() {
        args.insert("id".into(), json!(id));
    }
    if let Some(row) = chosen(form) {
        args.insert("number".into(), row["number"].clone());
    }
    args.insert("alt".into(), json!(kelvin_engine::font::strings::escape_string(text(values, "alt"), kelvin_engine::font::strings::EscapeContext::QuotedStr)));
    args
}

const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";
pub const SYMBOL: &str = "dddddddd-0000-4000-8000-000000000001";
const FONT: &str = "(effects (font (size 1.27 1.27)))";

pub fn sample_project(name: &str, with_alternates: bool) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-pin-alt-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let alternate = if with_alternates { "(alternate \"SDA\" bidirectional line) (alternate \"MOSI\" output line)" } else { "" };
    let pin = |number: &str, name: &str, alternate: &str| format!("(pin bidirectional line (at 0 3.81 270) (length 1.27) (name \"{name}\" {FONT}) (number \"{number}\" {FONT}) {alternate})");
    let lib = format!(
        "(symbol \"Lib:U\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"U\" (at 2.032 0 90) {FONT}) (property \"Value\" \"U\" (at 0 0 90) {FONT}) \
         (symbol \"U_1_1\" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none))) {} {}))",
        pin("1", "PA0", alternate),
        pin("2", "PA1", "")
    );
    let symbol = format!(
        "(symbol (lib_id \"Lib:U\") (at 50.8 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (uuid \"{SYMBOL}\") \
         (property \"Reference\" \"U1\" (at 50.8 50.8 0) {FONT}) (property \"Value\" \"U\" (at 50.8 50.8 0) {FONT}) \
         (pin \"1\" (uuid \"dddddddd-0000-4000-8000-000000000011\")) (pin \"2\" (uuid \"dddddddd-0000-4000-8000-000000000012\")) \
         (instances (project \"t\" (path \"/{ROOT}\" (reference \"U1\") (unit 1)))))"
    );
    std::fs::write(
        dir.join("t.kicad_sch"),
        format!("(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{ROOT}\") (paper \"A4\") (lib_symbols {lib}) {symbol} (embedded_fonts no))\n"),
    )
    .unwrap();
    dir.join("t.kicad_pro")
}

pub fn scene(s: &mut State) {
    let path = sample_project("scene", true);
    if let Ok(opened) = crate::shell::open::open(&path, s.look(), None) {
        s.install(opened);
    }
    s.set_view(crate::shell::View::Schematic);
    s.set_selection(Kiid::parse(SYMBOL).into_iter().collect());
    open(s);
}
