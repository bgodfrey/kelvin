// Port of KiCad 10.0.8 common/dialog_shim.cpp (SaveControlState, LoadControlState) for the dialogs that set the
// arguments of one engine command.

use crate::shell::feedback::Kind;

pub mod page_settings;
pub mod pcb;
pub mod sch;
mod table_borders;

use std::collections::HashMap;
use std::path::Path;

use kelvin_engine::core::ArgDef;
use kelvin_engine::properties::CoordType;
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::common_settings::new_common_settings;
use kelvin_engine::settings::json_settings::JsonSettings;
use kelvin_engine::settings::maintenance::unreadable_settings;
use kelvin_engine::settings::params::Params;
use serde_json::{Map, Value};

use rune::El;
use rune_kit::{Menu, MenuItem};

use crate::shell::State;
use crate::shell::chrome::{self, Weight};
use crate::shell::dialog_shell::{Action, Spec, Width};
use crate::shell::palette::form::{self, Form};
use crate::theme::space;

pub type Values = Map<String, Value>;

pub(crate) fn text<'a>(values: &'a Values, name: &str) -> &'a str {
    values.get(name).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn on(values: &Values, name: &str) -> bool {
    values.get(name) == Some(&Value::Bool(true))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    None,
    Layer(&'static str),
    Copper(&'static str),
    NonCopper(&'static str),
    Net(&'static str),
    NetClass(&'static str),
    Font(&'static str),
    Sheets(&'static str),
    Groups(&'static str),
    ComponentClasses(&'static str),
    Footprints(&'static str),
    References,
    Lengths(&'static [i32]),
    Colors(&'static str),
    DrawingSheets(&'static str),
    LibrarySymbols(&'static str),
}

#[derive(Clone, Copy)]
pub struct Control {
    pub def: ArgDef,
    pub label: &'static str,
    pub section: &'static str,
    pub help: &'static str,
    pub choices: &'static [&'static str],
    pub beside: Option<(usize, &'static str)>,
    pub picker: Picker,
    pub source: Option<usize>,
    pub row: Option<usize>,
    pub zone: Option<usize>,
    pub three_state: bool,
    pub coord: CoordType,
    pub read_only: bool,
    pub browse: Option<fn(&mut State)>,
    pub hidden_hint: &'static str,
}

impl Control {
    pub const fn new(def: ArgDef, label: &'static str, section: &'static str) -> Control {
        Control { def, label, section, help: "", choices: &[], beside: None, picker: Picker::None, source: None, row: None, zone: None, three_state: false, coord: CoordType::NotACoord, read_only: false, browse: None, hidden_hint: "" }
    }

    pub const fn help(self, help: &'static str) -> Control {
        Control { help, ..self }
    }

    pub const fn choices(self, choices: &'static [&'static str]) -> Control {
        Control { choices, ..self }
    }

    pub const fn coord(self, coord: CoordType) -> Control {
        Control { coord, ..self }
    }

    pub const fn picker(self, picker: Picker) -> Control {
        Control { picker, ..self }
    }

    pub const fn browse(self, press: fn(&mut State)) -> Control {
        Control { browse: Some(press), ..self }
    }

    pub const fn read_only(self) -> Control {
        Control { read_only: true, ..self }
    }

    pub const fn three_state(self) -> Control {
        Control { three_state: true, ..self }
    }

    pub const fn source(self, copper: usize) -> Control {
        Control { source: Some(copper), ..self }
    }

    pub const fn row(self, layer: usize) -> Control {
        Control { row: Some(layer), ..self }
    }

    pub const fn zone(self, row: usize) -> Control {
        Control { zone: Some(row), ..self }
    }

    pub const fn beside(self, choice: usize, input: &'static str) -> Control {
        Control { beside: Some((choice, input)), ..self }
    }

    pub const fn hidden_hint(self, hint: &'static str) -> Control {
        Control { hidden_hint: hint, ..self }
    }
}

pub struct Button {
    pub label: &'static str,
    pub press: fn(&mut State),
}

pub struct Dialog {
    pub report: &'static str,
    pub idle: &'static str,
    pub title: &'static str,
    pub command: &'static str,
    pub controls: &'static [Control],
    pub args: fn(&Values, &Form) -> Values,
    pub renamed: &'static [(&'static str, &'static str)],
    pub shown: fn(&Values, &str) -> bool,
    pub changed: fn(&mut Form, &str),
    pub key: fn(&Form) -> String,
    pub check: fn(&Values) -> Option<(&'static str, String)>,
    pub apply: &'static str,
    pub buttons: &'static [Button],
    pub default: Option<usize>,
    pub modeless: bool,
    pub beside: bool,
    pub selection: bool,
    pub load: fn(&State, &mut Form),
    pub closed: fn(&mut State, &Values),
}

impl Dialog {
    pub const PLAIN: Dialog = Dialog {
        report: "",
        idle: "",
        title: "",
        command: "",
        controls: &[],
        args: |values, _| values.clone(),
        renamed: &[],
        shown: |_, _| true,
        changed: |_, _| {},
        key: title_key,
        check: |_| None,
        apply: "",
        buttons: &[],
        default: None,
        modeless: false,
        beside: false,
        selection: false,
        load: |_, _| {},
        closed: |_, _| {},
    };

    pub fn control(&self, arg: &str) -> Option<&'static str> {
        let renamed = self.renamed.iter().find(|(from, _)| *from == arg).map(|(_, to)| *to);
        renamed.or_else(|| self.controls.iter().find(|c| c.def.name == arg).map(|c| c.def.name))
    }

    pub fn of_command(command: &str) -> Option<&'static Dialog> {
        pcb::DIALOGS.iter().chain(sch::DIALOGS).chain(&[&page_settings::SCHEMATIC, &page_settings::BOARD]).copied().find(|d| d.command == command)
    }
}

pub fn refusal_words(command: Option<&str>, message: String) -> String {
    match command {
        Some("board_item.set_track_via_properties") => pcb::track_via_properties::refusal_words(&message),
        _ => message,
    }
}

pub fn number(values: &Values, name: &str) -> f64 {
    values.get(name).and_then(Value::as_f64).unwrap_or(0.0)
}

pub(crate) fn given(values: &Values, names: impl IntoIterator<Item = &'static str>) -> impl Iterator<Item = (String, Value)> {
    names.into_iter().filter_map(|name| Some((name.to_owned(), values.get(name)?.clone())))
}

pub(crate) fn filled(values: &Values, names: impl IntoIterator<Item = &'static str>) -> impl Iterator<Item = (String, Value)> {
    given(values, names).filter(|(_, value)| !value.is_null() && value.as_str() != Some(""))
}

pub(crate) fn source_value<'a>(form: &'a Form, name: &str) -> Option<&'a str> {
    let field = form.fields.iter().find(|field| field.def.name == name)?;
    Some(field.source.as_ref()?.value.as_str())
}

pub(crate) fn dry_run(s: &mut State) -> bool {
    let Some(mut call) = s.palette.form.as_ref().map(Form::call) else { return false };
    call.args["dry_run"] = Value::Bool(true);
    match s.engine_apply(call) {
        Ok(_) => true,
        Err(error) => {
            s.say(Kind::Refusal { near: None }, "Not done", error);
            false
        }
    }
}

pub(crate) fn preview_cleanup(s: &mut State) {
    if !dry_run(s) {
        return;
    }
    form::record_messages(s);
    if let Some(form) = s.palette.form.as_mut().filter(|form| form.messages.is_empty()) {
        form.messages.push(("info".into(), "Nothing to clean up with these options.".into()));
    }
    form::check(s);
}

pub(crate) fn sheet_spec(title: impl Into<String>, close: fn(&mut State)) -> Spec {
    Spec {
        key: "",
        scrim: "",
        content: "",
        role: "dialog",
        title: title.into(),
        subject: None,
        width: Width::Fixed(0.0),
        height_hint: None,
        top: None,
        click_outside: false,
        close: Some(close),
    }
}

pub fn subject_line<const N: usize>(parts: [&str; N]) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

pub fn layers_word<'a>(s: &'a State, contains: impl Fn(i32) -> bool) -> String {
    let names: Vec<&'a str> = s.shown_layers().iter().filter(|layer| contains(i32::from(layer.id.0))).map(|layer| layer.name.as_str()).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        many => format!("{} layers", many.len()),
    }
}

pub fn title_key(form: &Form) -> String {
    form.dialog.map_or_else(String::new, |d| d.title.to_owned())
}

pub(crate) fn keep_draft(s: &mut State, action: &str) -> bool {
    let Some(open) = s.palette.form.as_ref().filter(|form| crate::shell::palette::docked_form(s) && crate::shell::palette::dirty(form)) else {
        return false;
    };
    let subject = open.subject.split(" \u{b7} ").next().filter(|part| !part.is_empty()).unwrap_or(open.title);
    s.say(Kind::Refusal { near: None }, format!("Save or cancel the changes to {subject} first"), action);
    if let Some(form) = &mut s.palette.form {
        form.focus_requested = true;
    }
    true
}

pub fn open(s: &mut State, dialog: &'static Dialog) {
    if crate::shell::palette::docked_form(s)
        && let Some(open) = s.palette.form.as_ref()
        && open.dialog.is_some_and(|open| std::ptr::eq(open, dialog))
        && (!dialog.selection || open.ids == s.shown_selection().iter().map(ToString::to_string).collect::<Vec<_>>())
    {
        return;
    }
    let Some(form) = Form::of_dialog(s, dialog) else { return };
    if dialog.selection && form.ids.is_empty() {
        s.say(Kind::Refusal { near: None }, dialog.title, "Select the items first.");
        return;
    }
    show(s, dialog, form);
}

pub fn open_new(s: &mut State, dialog: &'static Dialog, creating: crate::shell::palette::form::Creating) {
    let Some(mut form) = Form::of_dialog(s, dialog) else { return };
    form.ids.clear();
    form.name = creating.command;
    form.creating = Some(Box::new(creating));
    show(s, dialog, form);
}

pub(crate) fn show(s: &mut State, dialog: &'static Dialog, mut form: Form) {
    if keep_draft(s, dialog.title) { return; }
    (dialog.changed)(&mut form, "");
    let key = (dialog.key)(&form);
    if let Some(saved) = memory(s).get(&key) {
        form.restore(saved);
    }
    (dialog.load)(s, &mut form);
    form.loaded = crate::shell::palette::form_rebase::inputs(&form);
    form.stamp = s.engine.as_ref().map(kelvin_engine::core::Engine::stamp);
    crate::shell::palette::change_form(s, |s| {
        s.ui.palette_open = true;
        s.palette.form = Some(form);
    });
    form::check(s);
    sch::assign_netclass::sync_highlight(s);
}

pub(crate) fn record_dialog_step(s: &mut State, before: usize) {
    let after = s.engine.as_ref().map_or(before, |engine| engine.undo_depth());
    if after > before && let Some(form) = s.palette.form.as_mut() {
        form.own_steps.push((before, after));
    }
}

pub fn remember(s: &mut State) {
    let Some((dialog, form)) = s.palette.form.as_ref().and_then(|f| Some((f.dialog?, f))) else { return };
    let key = (dialog.key)(form);
    let (saved, values) = (form.saved(), form.values());
    if !rune::is_headless() && !cfg!(test) {
        write_settings(&key, &saved);
    }
    memory(s).entry(key).or_default().extend(saved);
    (dialog.closed)(s, &values);
}

pub fn session_only() -> bool {
    #[cfg(test)]
    if PERSISTING.with(std::cell::Cell::get) {
        return false;
    }
    rune::is_headless() || cfg!(test)
}

#[cfg(test)]
thread_local! {
    static PERSISTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn persist_in_tests() {
    PERSISTING.with(|persisting| persisting.set(true));
}

thread_local! {
    static PRACTICE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn practice() -> bool {
    PRACTICE.with(std::cell::Cell::get)
}

pub(crate) fn set_practice(on: bool) {
    PRACTICE.with(|flag| flag.set(on));
}

pub fn app_settings<T: Params + Default>(new: fn() -> JsonSettings<T>) -> T {
    if session_only() {
        return new().values;
    }
    load_app_settings(new, user_settings_dir().as_deref())
}

fn load_app_settings<T: Params + Default>(new: fn() -> JsonSettings<T>, dir: Option<&Path>) -> T {
    let mut settings = new();
    let _ = settings.load_from_file(dir);
    settings.values
}

pub(crate) fn warn_of_unreadable_settings(s: &mut State, dir: &Path) {
    let files = unreadable_settings(dir);
    if !files.is_empty() {
        let list = files.iter().map(|file| file.display().to_string()).collect::<Vec<_>>().join("\n");
        s.say(Kind::Info, "Settings not read", format!("Kelvin uses its defaults. Before it writes one of these files, it keeps yours beside it, ending in .unreadable.\n{list}"));
    }
}

pub fn save_app_settings<T: Params + Default + Clone>(new: fn() -> JsonSettings<T>, values: &T) {
    if let Some(dir) = user_settings_dir().filter(|_| !session_only() && !practice()) {
        write_app_settings(new, values, &dir);
    }
}

pub(crate) fn write_app_settings<T: Params + Default + Clone>(new: fn() -> JsonSettings<T>, values: &T, dir: &Path) {
    let mut settings = new();
    let _ = settings.load_from_file(Some(dir));
    settings.values = values.clone();
    settings.save_to_file(Some(dir), false);
}

pub(crate) fn remembered_values(s: &mut State, dialog: &'static Dialog) -> Option<Values> {
    let mut form = Form::of_dialog(s, dialog)?;
    (dialog.changed)(&mut form, "");
    let key = (dialog.key)(&form);
    if let Some(saved) = memory(s).get(&key) {
        form.restore(saved);
    }
    Some((dialog.args)(&form.values(), &form))
}

fn memory(s: &mut State) -> &mut HashMap<String, Values> {
    s.palette.dialogs.get_or_insert_with(|| if rune::is_headless() || cfg!(test) { HashMap::new() } else { read_settings() })
}

fn read_settings() -> HashMap<String, Values> {
    let mut common = new_common_settings();
    let _ = common.load_from_file(user_settings_dir().as_deref());
    let Value::Object(dialogs) = common.values.dialog_controls else { return HashMap::new() };
    dialogs.into_iter().filter_map(|(key, value)| Some((key, value.as_object()?.clone()))).collect()
}

fn write_settings(key: &str, saved: &Values) {
    let Some(dir) = user_settings_dir() else { return };
    let mut common = new_common_settings();
    let _ = common.load_from_file(Some(&dir));
    merge(&mut common.values.dialog_controls, key, saved);
    common.values.fill_session_values();
    common.save_to_file(Some(&dir), false);
}

pub(crate) fn merge(controls: &mut Value, key: &str, saved: &Values) {
    if !controls.is_object() {
        *controls = Value::Object(Map::new());
    }
    let dialogs = controls.as_object_mut().expect("controls is an object");
    let entry = dialogs.entry(key).or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    entry.as_object_mut().expect("the entry is an object").extend(saved.clone());
}

pub(crate) fn cancel_cell(tx: &mut rune::Tx, cell: &mut Option<(usize, usize)>, invalid: &mut Option<(usize, usize)>, status: &mut Option<(String, bool)>, key: fn(usize, usize) -> String) {
    *invalid = None;
    *status = None;
    if let Some((row, column)) = cell.take() {
        tx.focus_when_shown(key(row, column), true);
    }
}

pub(crate) fn overflow_menu(s: &State, key: &'static str, actions: Vec<Action>, layer: &mut Vec<El>) -> El {
    let k = &s.theme.kit;
    let trigger = chrome::button(k, key, "More", Weight::Secondary).h(space::BUTTON_H).on_press(|s: &mut State| s.palette.more = !s.palette.more);
    let menu = actions.into_iter().fold(Menu::new(key), |menu, action| {
        let press = action.press;
        let item = MenuItem::new(action.label)
            .danger(action.danger)
            .disabled(action.disabled.is_some())
            .on_select_tx(move |s: &mut State, tx| {
                s.palette.more = false;
                press(s, tx);
            });
        menu.item(match action.disabled {
            Some(reason) => item.description(reason),
            None => item,
        })
    });
    menu.trigger(trigger).open(s.palette.more).on_close(|s: &mut State| s.palette.more = false).build(k, layer)
}

#[cfg(test)]
mod tests {
    use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
    use serde_json::Value;

    use super::{load_app_settings, write_app_settings};

    #[test]
    fn the_editor_settings_file_keeps_kicads_names_and_the_keys_kelvin_does_not_know() {
        let dir = crate::test_ref::scratch("app-settings");
        let file = dir.join("eeschema.json");
        std::fs::write(&file, r#"{"meta":{"version":3},"annotation":{"options":1},"kicad_only":{"kept":true}}"#).unwrap();
        let mut values = load_app_settings(new_eeschema_settings, Some(&dir));
        assert_eq!(values.annotation_options, 1);
        values.annotation_scope = 2;
        values.base.params.find_replace_find_string = "R1".into();
        write_app_settings(new_eeschema_settings, &values, &dir);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
        assert_eq!((saved["annotation"]["scope"].clone(), saved["annotation"]["options"].clone()), (2.into(), 1.into()));
        assert_eq!(saved["find_replace"]["find_string"], "R1");
        assert_eq!(saved["kicad_only"]["kept"], true);
    }
}
