// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_new_symbol.cpp (the name, the parent, the reference, the units and the options of a new library symbol).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Picker, Values, text};
use crate::shell::confirm::{self, Reply};
use crate::shell::palette::form::Form;
use crate::shell::State;
use crate::shell::feedback::Kind;

const LENGTH: &str = "A length in nanometres.";

static CONTROLS: [Control; 17] = [
    Control::new(ArgDef::new("name", ArgKind::Text, "").required(), "Symbol name", "Symbol"),
    Control::new(ArgDef::new("parent", ArgKind::Text, ""), "Derive from existing symbol", "Symbol")
        .picker(Picker::LibrarySymbols("No parent"))
        .help("A symbol of the same library to derive from. Type to narrow the list. No parent: a new symbol."),
    Control::new(ArgDef::new("reference", ArgKind::Text, "").default("\"U\""), "Default reference designator", "Symbol"),
    Control::new(ArgDef::new("unit_count", ArgKind::Integer, "").default("1"), "Number of units per package", "Symbol"),
    Control::new(ArgDef::new("units_interchangeable", ArgKind::Bool, "").default("false"), "All units are interchangeable", "Symbol"),
    Control::new(ArgDef::new("alternate_body_style", ArgKind::Bool, "").default("false"), "Create symbol with alternate body style (De Morgan)", "Symbol"),
    Control::new(ArgDef::new("power", ArgKind::Bool, "").default("false"), "Create symbol as power symbol", "Symbol"),
    Control::new(ArgDef::new("exclude_from_bom", ArgKind::Bool, "").default("false"), "Exclude from bill of materials", "Symbol"),
    Control::new(ArgDef::new("exclude_from_board", ArgKind::Bool, "").default("false"), "Exclude from board", "Symbol"),
    Control::new(ArgDef::new("keep_datasheet", ArgKind::Bool, "").default("false"), "Keep linked datasheet", "Derived symbol"),
    Control::new(ArgDef::new("keep_footprint", ArgKind::Bool, "").default("false"), "Keep linked footprint", "Derived symbol"),
    Control::new(ArgDef::new("transfer_user_fields", ArgKind::Bool, "").default("false"), "Transfer user-defined fields", "Derived symbol"),
    Control::new(ArgDef::new("keep_user_field_content", ArgKind::Bool, "").default("false"), "Keep content of user-defined fields", "Derived symbol"),
    Control::new(ArgDef::new("pin_text_position", ArgKind::Integer, LENGTH).default("508000"), "Pin name position offset", "Pins"),
    Control::new(ArgDef::new("show_pin_number", ArgKind::Bool, "").default("true"), "Show pin number text", "Pins"),
    Control::new(ArgDef::new("show_pin_name", ArgKind::Bool, "").default("true"), "Show pin name text", "Pins"),
    Control::new(ArgDef::new("pin_name_inside", ArgKind::Bool, "").default("true"), "Pin name inside", "Pins"),
];

pub static NEW_SYMBOL: Dialog = Dialog {
    title: "New Symbol",
    command: "lib_symbol.create",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    check,
    apply: "Create symbol",
    load,
    ..Dialog::PLAIN
};

fn flag(values: &Values, name: &str, otherwise: bool) -> bool {
    values.get(name).and_then(Value::as_bool).unwrap_or(otherwise)
}

fn shown(values: &Values, name: &str) -> bool {
    let derived = values.get("parent").and_then(Value::as_str).is_some_and(|parent| !parent.is_empty());
    match name {
        "keep_datasheet" | "keep_footprint" | "transfer_user_fields" => derived,
        "keep_user_field_content" => derived && flag(values, "transfer_user_fields", false),
        "exclude_from_bom" | "exclude_from_board" => !derived && !flag(values, "power", false),
        "pin_text_position" => !derived && flag(values, "pin_name_inside", true),
        "name" | "parent" => true,
        _ => !derived,
    }
}

fn changed(form: &mut Form, name: &str) {
    match name {
        "parent" => {
            let values = form.values();
            let parent = text(&values, "parent");
            let typed = text(&values, "name");
            if typed.is_empty() || form.pool.get(1).is_some_and(|defaulted| defaulted == typed) {
                let derived = format!("{parent}_1");
                form.fill("name", &derived);
                form.pool.truncate(1);
                form.pool.push(derived);
            }
        }
        "power" => {
            if flag(&form.values(), "power", false) {
                form.toggle("exclude_from_bom", true);
                form.toggle("exclude_from_board", true);
            }
        }
        _ => {}
    }
}

fn check(values: &Values) -> Option<(&'static str, String)> {
    let units = values.get("unit_count").and_then(Value::as_i64).unwrap_or(1);
    (!(1..=64).contains(&units)).then(|| ("unit_count", format!("{units} is outside 1 to 64")))
}

pub fn create(s: &mut State, args: Value) {
    let (library, name) = (args["library"].as_str().unwrap_or_default().to_owned(), args["name"].as_str().unwrap_or_default().to_owned());
    let in_use = s.engine.as_ref().and_then(|engine| engine.design().library_view(&library).ok().map(|lib| kelvin_engine::sch::symbol_editor::symbol_name_in_use(&lib, &name.replace(' ', "_")))).unwrap_or(false);
    if !in_use {
        return done(s, args);
    }
    let message = format!("Symbol '{name}' already exists in library '{library}'.");
    let dialog = confirm::Dialog::of_kind(confirm::Icon::Warning, &message, "Overwrite symbol", move |s, answer| {
        if answer.reply == Reply::Ok {
            done(s, args);
        }
    })
    .buttons(&[(Reply::Ok, "Overwrite"), (Reply::Cancel, "Cancel")], None)
    .destructive(Reply::Ok);
    confirm::show(s, dialog);
}

fn done(s: &mut State, args: Value) {
    crate::dialogs::remember(s);
    s.palette.form = None;
    s.ui.palette_open = false;
    s.symbol_created(args);
}

pub fn open(s: &mut State) {
    if s.symbol_library_target().is_none() {
        s.say(Kind::Refusal { near: None }, NEW_SYMBOL.title, "Select a library first.");
        return;
    }
    crate::dialogs::open(s, &NEW_SYMBOL);
}

fn load(s: &State, form: &mut Form) {
    let Some((library, _)) = s.symbol_library_target() else { return };
    form.pool = vec![library, String::new()];
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("library".to_owned(), json!(form.pool.first().cloned().unwrap_or_default()));
    args.insert("overwrite".to_owned(), json!(true));
    for (name, value) in values {
        if value.as_str() != Some("") {
            args.insert(name.clone(), value.clone());
        }
    }
    args
}
