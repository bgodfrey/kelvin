// Port of KiCad 10.0.8 pcbnew/footprint_wizard_frame.cpp and pcbnew/tools/footprint_editor_control.cpp (CreateFootprint): the Footprint Wizard window with its wizard choice, its pages of parameters, Previous and Next page, Reset parameters and Export footprint to editor.

use kelvin_engine::core::footprint_wizard::{Param, Units, WIZARD_NAMES, WizardDef, wizard};
use kelvin_engine::library::LibraryKind;
use rune::TextEdit;
use serde_json::Value;

use crate::dialogs::{Button, Control, Dialog, Values, given};
use crate::shell::State;
use crate::shell::palette::form::{Form, Input, Pick};

use kelvin_engine::core::{ArgDef, ArgKind};

const SLOTS: usize = 24;
const NAMES: [&str; SLOTS] = [
    "p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p9", "p10", "p11", "p12", "p13", "p14", "p15", "p16", "p17", "p18", "p19", "p20", "p21", "p22", "p23",
];
const WIZARD: &str = "wizard";
const LIBRARY: &str = "library";
const OVERWRITE: &str = "overwrite";
const PAGE: &str = "page";

const fn controls() -> [Control; SLOTS + 4] {
    let mut controls = [const { Control::new(ArgDef::new("p0", ArgKind::Text, ""), "", "Parameters") }; SLOTS + 4];
    controls[0] = Control::new(ArgDef::new(WIZARD, ArgKind::Text, "").values(&WIZARD_NAMES), "Wizard", "Footprint wizard");
    controls[1] = Control::new(ArgDef::new(LIBRARY, ArgKind::Text, "").required(), "Library", "Footprint wizard");
    controls[2] = Control::new(ArgDef::new(OVERWRITE, ArgKind::Bool, "").default("false"), "Replace a footprint of the same name", "Footprint wizard");
    controls[3] = Control::new(ArgDef::new(PAGE, ArgKind::Integer, "").default("0"), "", "");
    let mut at = 0;
    while at < SLOTS {
        controls[4 + at] = Control::new(ArgDef::new(NAMES[at], ArgKind::Text, ""), "", "Parameters");
        at += 1;
    }
    controls
}

static CONTROLS: [Control; SLOTS + 4] = controls();

pub static FOOTPRINT_WIZARD: Dialog = Dialog {
    title: "Footprint Wizard",
    command: "footprint.wizard",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    apply: "Export Footprint to Editor",
    buttons: &[Button { label: "Back", press: previous_page }, Button { label: "Next", press: next_page }],
    load,
    ..Dialog::PLAIN
};

fn chosen(values: &Values) -> Option<&'static WizardDef> {
    wizard(values.get(WIZARD)?.as_str()?)
}

fn page_of(values: &Values) -> usize {
    values.get(PAGE).and_then(Value::as_u64).unwrap_or(0) as usize
}

fn page_index(def: &WizardDef, page: &str) -> usize {
    def.params().pages().iter().position(|name| *name == page).unwrap_or(0)
}

fn shown(values: &Values, name: &str) -> bool {
    match NAMES.iter().position(|slot| *slot == name) {
        Some(slot) => chosen(values).is_some_and(|def| def.params().list.get(slot).is_some_and(|param| page_index(def, param.page) == page_of(values))),
        None => name != PAGE,
    }
}

fn label_of(param: &Param) -> &'static str {
    param.name
}

fn layout(form: &mut Form) {
    if form.values().get(WIZARD).is_none() {
        form.choose(WIZARD, WIZARD_NAMES[0]);
    }
    let Some(def) = chosen(&form.values()) else { return };
    let params = def.params();
    for (slot, name) in NAMES.iter().enumerate() {
        let Some(field) = form.fields.iter_mut().find(|field| field.def.name == *name) else { continue };
        let Some(param) = params.list.get(slot) else {
            field.label = String::new();
            field.unit_text = None;
            continue;
        };
        field.label = label_of(param).to_owned();
        field.unit_text = match param.units {
            Units::Mm => Some("mm"),
            Units::Mils => Some("mils"),
            Units::Percent => Some("%"),
            Units::Degrees => Some("\u{b0}"),
            Units::Radians => Some("rad"),
            _ => None,
        };
        field.hint = (!param.hint.is_empty()).then(|| param.hint.to_owned());
        field.input = if param.units == Units::Bool { Input::Toggle(Some(param.truth())) } else { Input::Text(TextEdit::new(&param.raw)) };
    }
    form.fill(PAGE, "0");
}

fn changed(form: &mut Form, name: &str) {
    if name.is_empty() || name == WIZARD {
        layout(form);
    }
}

fn libraries(s: &State) -> Vec<String> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let mut names: Vec<String> = engine.libraries().chooser_rows(LibraryKind::Footprint).map(|row| row.nickname.clone()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

fn load(s: &State, form: &mut Form) {
    layout(form);
    let names = libraries(s);
    let open = s.footprint_editor.open.as_deref().and_then(|document| document.split_once(':')).map(|(nickname, _)| nickname.to_owned());
    let start = open.filter(|nickname| names.contains(nickname)).or_else(|| names.first().cloned()).unwrap_or_default();
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == LIBRARY) {
        field.picks = names.into_iter().map(|name| Pick { label: name.clone(), value: name, color: None }).collect();
    }
    form.fill(LIBRARY, &start);
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args = Values::new();
    args.extend(given(values, [WIZARD, LIBRARY, OVERWRITE]));
    let mut given = serde_json::Map::new();
    if let Some(def) = chosen(values) {
        for (slot, param) in def.params().list.iter().enumerate().take(SLOTS) {
            if let Some(value) = values.get(NAMES[slot]) {
                given.insert(format!("{}/{}", param.page, param.name), value.clone());
            }
        }
    }
    args.insert("values".into(), Value::Object(given));
    args
}

fn pages(form: &Form) -> usize {
    chosen(&form.values()).map_or(0, |def| def.params().pages().len())
}

fn go_to(s: &mut State, step: isize) {
    let Some(form) = s.palette.form.as_mut() else { return };
    let last = pages(form).saturating_sub(1) as isize;
    let page = (page_of(&form.values()) as isize + step).clamp(0, last);
    form.fill(PAGE, &page.to_string());
    crate::shell::palette::form::check(s);
}

fn previous_page(s: &mut State) {
    go_to(s, -1);
}

fn next_page(s: &mut State) {
    go_to(s, 1);
}
