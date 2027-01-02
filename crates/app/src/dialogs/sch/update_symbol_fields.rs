// Port of KiCad 10.0.8 eeschema/dialogs/dialog_update_symbol_fields.cpp (the fields to update and the five update options of a derived symbol).

use std::collections::BTreeSet;

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::sch::field::MANDATORY_FIELDS;
use serde_json::json;

use crate::dialogs::{Control, Dialog, Values, given};
use crate::shell::State;
use crate::shell::palette::form::{Form, Pick};
use crate::shell::feedback::Kind;

static CONTROLS: [Control; 8] = [
    Control::new(ArgDef::new("parent", ArgKind::Text, ""), "Parent symbol", "").read_only(),
    Control::new(ArgDef::new("fields", ArgKind::Texts, ""), "Fields", "Update/reset Fields").help("The fields to update. An empty selection updates nothing."),
    Control::new(ArgDef::new("remove_extra", ArgKind::Bool, "").default("false"), "Remove fields if not in parent symbol", "Update Options"),
    Control::new(ArgDef::new("reset_empty", ArgKind::Bool, "").default("false"), "Reset fields if empty in parent symbol", "Update Options"),
    Control::new(ArgDef::new("reset_text", ArgKind::Bool, "").default("true"), "Update/reset field text", "Update Options"),
    Control::new(ArgDef::new("reset_visibility", ArgKind::Bool, "").default("true"), "Update/reset field visibilities", "Update Options"),
    Control::new(ArgDef::new("reset_effects", ArgKind::Bool, "").default("true"), "Update/reset field sizes and styles", "Update Options"),
    Control::new(ArgDef::new("reset_positions", ArgKind::Bool, "").default("true"), "Update/reset field positions", "Update Options"),
];

pub static UPDATE_SYMBOL_FIELDS: Dialog = Dialog {
    title: "Update Symbol Fields",
    command: "lib_symbol.update_fields",
    controls: &CONTROLS,
    args,
    apply: "Update fields",
    load,
    beside: true,
    ..Dialog::PLAIN
};

pub fn open(s: &mut State) {
    if s.symbol_editor.open.is_none() {
        s.say(Kind::Refusal { near: None }, UPDATE_SYMBOL_FIELDS.title, "Open a symbol first.");
        return;
    }
    if s.symbol_editor.parent.is_empty() {
        s.say(Kind::Refusal { near: None }, UPDATE_SYMBOL_FIELDS.title, "The open symbol has no parent symbol.");
        return;
    }
    crate::dialogs::open(s, &UPDATE_SYMBOL_FIELDS);
}

fn load(s: &State, form: &mut Form) {
    let Some((library, symbol)) = s.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')) else { return };
    form.pool = vec![library.to_owned(), symbol.to_owned()];
    form.fill("parent", &kelvin_engine::font::strings::unescape_string(&s.symbol_editor.parent));
    let names = field_names(s, library, symbol);
    let ticked = vec![true; names.len()];
    form.set_ticks("fields", names.into_iter().map(|name| Pick { label: name.clone(), value: name, color: None }).collect(), ticked);
}

fn field_names(s: &State, library: &str, symbol: &str) -> Vec<String> {
    let mut names: Vec<String> = MANDATORY_FIELDS.iter().map(|id| id.canonical_name().to_owned()).collect();
    let Some(lib) = s.engine.as_ref().and_then(|engine| engine.design().library_view(library).ok()) else { return names };
    let Some(own) = lib.symbol(symbol) else { return names };
    let mut others = BTreeSet::new();
    let mut collect = |fields: &[kelvin_engine::sch::field::Field]| others.extend(fields.iter().filter(|field| !field.id.is_mandatory()).map(|field| field.display_name().into_owned()));
    if let Some(parent) = lib.symbol(&own.parent_name) {
        collect(&lib.flatten(parent).fields);
    }
    collect(&own.fields);
    names.extend(others);
    names
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    let pooled = |at: usize| form.pool.get(at).cloned().unwrap_or_default();
    args.insert("library".to_owned(), json!(pooled(0)));
    args.insert("symbol".to_owned(), json!(pooled(1)));
    args.insert("fields".to_owned(), values.get("fields").cloned().unwrap_or_else(|| json!([])));
    args.extend(given(values, ["remove_extra", "reset_empty", "reset_text", "reset_visibility", "reset_effects", "reset_positions"]));
    args
}
