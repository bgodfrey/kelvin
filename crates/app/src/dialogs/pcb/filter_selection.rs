// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_filter_selection.cpp and PCB_SELECTION_TOOL::filterSelection (the dialog trims the selection to the kinds that stay checked).

use std::collections::HashSet;

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::kiid::Kiid;
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Values, on};
use crate::shell::State;
use crate::shell::palette::form::Form;

const KINDS: [&str; 8] = ["footprints", "locked_footprints", "texts", "tech_layer_items", "tracks", "board_outline", "vias", "zones"];

const fn flag(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("true"), label, "")
}

static CONTROLS: [Control; 9] = [
    flag("all_items", "All items"),
    flag("footprints", "Include footprints"),
    flag("locked_footprints", "Include locked footprints"),
    flag("texts", "Include text items"),
    flag("tech_layer_items", "Include drawings"),
    flag("tracks", "Include tracks"),
    flag("board_outline", "Include board outline layer"),
    flag("vias", "Include vias"),
    flag("zones", "Include zones"),
];

pub static FILTER_SELECTION: Dialog = Dialog {
    title: "Filter Selected Items",
    command: "board.filter_selection",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    apply: "Filter",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    name != "locked_footprints" || on(values, "footprints")
}

fn all_checked(form: &Form) -> bool {
    let values = form.values();
    KINDS.iter().filter(|name| **name != "locked_footprints" || on(&values, "footprints")).all(|name| on(&values, name))
}

fn set_all(form: &mut Form, state: bool) {
    form.toggle("all_items", state);
}

fn changed(form: &mut Form, name: &str) {
    if name == "all_items" {
        let on = on(&form.values(), "all_items");
        for kind in KINDS {
            form.toggle(kind, on);
        }
    } else {
        let state = all_checked(form);
        set_all(form, state);
    }
}

fn load(_: &State, form: &mut Form) {
    let state = all_checked(form);
    set_all(form, state);
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("ids".into(), json!(form.ids));
    for kind in KINDS {
        args.insert(kind.into(), json!(on(values, kind)));
    }
    args
}

pub fn apply(s: &mut State, args: Value) {
    let Some(kept) = s.engine.as_ref().and_then(|engine| engine.query("board.filter_selection", &args).ok()) else { return };
    let ids: HashSet<Kiid> = kept["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).filter_map(Kiid::parse).collect();
    s.set_selection(ids);
}
