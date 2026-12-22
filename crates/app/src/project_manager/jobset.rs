// Port of KiCad 10.0.8 kicad/dialogs/panel_jobset.cpp (PANEL_JOBSET): the jobs and the destinations of a jobset file, with Save Jobset and Generate All Destinations.

use crate::shell::explain::{ErrorKind, Explained, describe, details, explain};
use std::path::{Path, PathBuf};

use kelvin_engine::jobs::jobset::{DestinationType, Jobset, JobsetJob};
use kelvin_engine::jobs::{Job, REGISTERED_TYPES};
use kelvin_engine::kiid::Kiid;
use rune::{Cursor, El, ScrollSpec, TextEdit, col, el, icon, row, spacer, text, text_input};
use serde_json::{Number, Value};
use rune_kit::{Checkbox, Switch, glyphs};

use super::jobset_options::{self, Kind, chosen_layers, job_label, kind_of, label, parse_list, placement, shown, toggled_layers};
use super::new::button;
use super::{Pane, Prompt, jobs};
use crate::shell::State;
use crate::shell::chrome::{Cut, face};
use crate::shell::palette::form::chip;
use crate::theme::{Colors, motion, radius, space, text as ty};

pub struct Editor {
    pub path: PathBuf,
    pub jobset: Jobset,
    saved: String,
    dirty: bool,
    pub adding: bool,
    pub adding_destination: bool,
    pub error: Option<String>,
    selected: Option<usize>,
    options: Vec<OptionField>,
    pub log: Option<(String, usize)>,
}

struct OptionField {
    key: String,
    label: String,
    section: Option<&'static str>,
    description: bool,
    kind: Kind,
    value: Value,
    edit: TextEdit,
}

fn parse_like(original: &Value, text: &str) -> Result<Value, String> {
    match original {
        Value::Array(_) => parse_list(original, text),
        Value::String(_) => Ok(Value::String(text.to_owned())),
        Value::Number(number) if number.is_f64() => text.trim().parse::<f64>().ok().and_then(Number::from_f64).map(Value::Number).ok_or_else(|| "A number is needed.".to_owned()),
        Value::Number(_) => text.trim().parse::<i64>().map(Value::from).map_err(|_| "A whole number is needed.".to_owned()),
        _ => serde_json::from_str(text).map_err(|error| error.to_string()),
    }
}

impl Editor {
    pub fn dirty(&self) -> bool {
        self.dirty
    }
}

pub fn open(s: &mut State, path: &Path) {
    if s.manager.editor.as_ref().is_some_and(|editor| editor.path == path) {
        s.manager.pane = Pane::Jobset;
    } else if !ask_unsaved(s, path, false) {
        load(s, path);
    }
}

fn ask_unsaved(s: &mut State, path: &Path, create: bool) -> bool {
    let Some(editor) = s.manager.editor.as_ref().filter(|editor| editor.dirty()) else { return false };
    if create && kelvin_engine::same_file_on_disk(&editor.path, path) {
        s.manager.pane = Pane::Jobset;
        s.say(crate::shell::feedback::Kind::Refusal { near: None }, "Unsaved changes", "Save your changes or choose a different name for the new jobset.");
    } else {
        s.manager.prompt = Some(Prompt::UnsavedJobset { file: file_name(&editor.path), next: path.to_path_buf(), create });
    }
    true
}

pub fn create(s: &mut State, path: &Path) {
    if !ask_unsaved(s, path, true) {
        create_empty(s, path);
    }
}

fn create_empty(s: &mut State, path: &Path) {
    let jobset = Jobset::new(Vec::new(), Vec::new());
    match kelvin_engine::atomic_file::replace_entry(path, jobset.to_text().as_bytes()) {
        Ok(()) => show_jobset(s, path, jobset),
        Err(error) => s.say_error(explain(ErrorKind::CannotWrite, &error.to_string(), Some(path))),
    }
}

pub fn open_after_unsaved(s: &mut State, save_first: bool) {
    let Some(Prompt::UnsavedJobset { next, create, .. }) = s.manager.prompt.take() else { return };
    if save_first && !save(s) {
        s.manager.pane = Pane::Jobset;
    } else if create {
        create_empty(s, &next);
    } else {
        load(s, &next);
    }
}

fn load(s: &mut State, path: &Path) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return s.say_error(explain(ErrorKind::CannotRead, &error.to_string(), Some(path))),
    };
    match Jobset::parse(&text) {
        Ok(jobset) => show_jobset(s, path, jobset),
        Err(error) => s.say_error(Explained {
            title: "Cannot open jobset".into(),
            cause: format!("{} is not a valid jobset. Check the file or open another jobset.", file_name(path)),
            next: None,
            details: error.to_string(),
        }),
    }
}

fn show_jobset(s: &mut State, path: &Path, jobset: Jobset) {
    let saved = jobset.to_text();
    s.manager.editor = Some(Box::new(Editor { path: path.to_path_buf(), jobset, saved, dirty: false, adding: false, adding_destination: false, error: None, selected: None, options: Vec::new(), log: None }));
    s.manager.pane = Pane::Jobset;
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn edit(s: &mut State, change: impl FnOnce(&mut Editor)) {
    if let Some(editor) = s.manager.editor.as_mut() {
        editor.error = None;
        change(editor);
    }
}

fn edit_jobset(s: &mut State, change: impl FnOnce(&mut Editor)) {
    edit(s, |editor| {
        change(editor);
        editor.dirty = editor.jobset.to_text() != editor.saved;
    });
}

pub fn save(s: &mut State) -> bool {
    let Some(editor) = s.manager.editor.as_mut() else { return false };
    let text = editor.jobset.to_text();
    match kelvin_engine::atomic_file::write(&editor.path, text.as_bytes()) {
        Ok(()) => {
            editor.saved = text;
            editor.dirty = false;
            editor.error = None;
            true
        }
        Err(error) => {
            let issue = explain(ErrorKind::CannotWrite, &error.to_string(), Some(&editor.path));
            s.say_error(issue);
            false
        }
    }
}

pub(crate) fn add(s: &mut State, job_type: &'static str) {
    edit_jobset(s, |editor| {
        if let Some(job) = Job::create(job_type) {
            editor.jobset.jobs.push(JobsetJob { id: Kiid::random().to_string(), job_type: job_type.to_owned(), description: String::new(), job });
        }
        editor.adding = false;
    });
}

pub(crate) fn store_destination(s: &mut State, index: Option<usize>, destination: kelvin_engine::jobs::jobset::JobsetDestination) {
    edit_jobset(s, |editor| {
        editor.adding_destination = false;
        match index.filter(|at| *at < editor.jobset.destinations.len()) {
            Some(at) => editor.jobset.destinations[at] = destination,
            None => editor.jobset.destinations.push(destination),
        }
    });
}

pub(crate) fn remove_destination(s: &mut State, index: usize) {
    edit_jobset(s, |editor| {
        if index < editor.jobset.destinations.len() {
            editor.jobset.destinations.remove(index);
        }
    });
}

pub(crate) fn refresh_options(s: &mut State, index: usize) {
    edit_jobset(s, |editor| {
        editor.selected = None;
        editor.options.clear();
    });
    select(s, index);
}

fn settings_dialog(job_type: &str) -> Option<fn(&mut State, usize)> {
    match job_type {
        "pcb_render" => Some(State::render_job_open),
        "special_copyfiles" | "special_execute" => Some(State::job_settings_open),
        "pcb_drc" | "sch_erc" | "pcb_export_stats" => Some(State::check_job_open),
        _ => None,
    }
}

pub(crate) fn select(s: &mut State, index: usize) {
    edit(s, |editor| {
        if editor.selected == Some(index) {
            editor.selected = None;
            editor.options.clear();
            return;
        }
        let Some(entry) = editor.jobset.jobs.get(index) else { return };
        let mut options = vec![OptionField { key: "description".to_owned(), label: label("description"), section: None, description: true, kind: Kind::Text, value: Value::String(entry.description.clone()), edit: TextEdit::new(&entry.description) }];
        if let Value::Object(settings) = entry.job.to_settings() {
            options.extend(settings.into_iter().filter(|(key, _)| key != "description").map(|(key, value)| OptionField {
                kind: kind_of(&entry.job, &entry.job_type, &key, &value),
                edit: TextEdit::new(&shown(&value)),
                section: placement(&entry.job_type, &key).map(|(title, _)| title),
                label: job_label(&entry.job_type, &key),
                key,
                description: false,
                value,
            }));
            options[1..].sort_by_key(|field| match field.section {
                Some(_) => placement(&entry.job_type, &field.key).map_or(usize::MAX, |(_, rank)| rank),
                None => usize::from(!matches!(field.kind, Kind::Layers(_))),
            });
        }
        editor.selected = Some(index);
        editor.options = options;
    });
}

fn change(s: &mut State, k: usize, toggled: bool) {
    edit_jobset(s, |editor| {
        let Some(field) = editor.options.get(k) else { return };
        let value = if toggled { Ok(Value::Bool(!field.value.as_bool().unwrap_or(false))) } else { parse_like(&field.value, &field.edit.text) };
        match value {
            Ok(value) => commit(editor, k, value),
            Err(message) => editor.error = Some(format!("{}: {message}", field.label)),
        }
    });
}

fn pick(s: &mut State, k: usize, value: Value) {
    edit_jobset(s, |editor| commit(editor, k, value));
}

fn toggle_layer(s: &mut State, k: usize, name: &str) {
    edit_jobset(s, |editor| {
        let Some(field) = editor.options.get(k) else { return };
        let value = toggled_layers(&field.value, name);
        commit(editor, k, value);
    });
}

fn commit(editor: &mut Editor, k: usize, value: Value) {
    let (Some(index), Some(field)) = (editor.selected, editor.options.get_mut(k)) else { return };
    field.value = value.clone();
    if !matches!(field.kind, Kind::Text | Kind::List) {
        field.edit = TextEdit::new(&shown(&value));
    }
    let Some(entry) = editor.jobset.jobs.get_mut(index) else { return };
    if field.description {
        entry.description = shown(&value);
        return;
    }
    let Value::Object(mut settings) = entry.job.to_settings() else { return };
    settings.insert(field.key.clone(), value);
    if let Err(error) = entry.job.read_params(&Value::Object(settings)) {
        eprintln!("kelvin: {error}");
        editor.error = Some(format!("Check the value of {} and try again.", field.label));
    }
}

#[cfg(test)]
pub(crate) fn type_option(s: &mut State, key: &str, value: &str) {
    let Some(k) = s.manager.editor.as_ref().and_then(|editor| editor.options.iter().position(|field| field.key == key)) else { return };
    if let Some(editor) = s.manager.editor.as_mut() {
        editor.options[k].edit = TextEdit::new(value);
    }
    change(s, k, false);
}

fn option_index(s: &State, key: &str) -> Option<usize> {
    s.manager.editor.as_ref()?.options.iter().position(|field| field.key == key)
}

#[cfg(test)]
pub(crate) fn option_shape(s: &State, key: &str) -> Option<(String, &'static str, Vec<String>)> {
    let field = &s.manager.editor.as_ref()?.options[option_index(s, key)?];
    let (kind, names) = match &field.kind {
        Kind::Text => ("text", Vec::new()),
        Kind::Toggle => ("toggle", Vec::new()),
        Kind::Fixed => ("fixed", Vec::new()),
        Kind::List => ("list", Vec::new()),
        Kind::Choice(choices) => ("choice", choices.iter().map(|(_, name)| name.clone()).collect()),
        Kind::Layers(names) => ("layers", names.clone()),
    };
    Some((field.label.clone(), kind, names))
}

#[cfg(test)]
pub(crate) fn pick_option(s: &mut State, key: &str, value: Value) {
    if let Some(k) = option_index(s, key) {
        pick(s, k, value);
    }
}

pub(crate) fn toggle_option_layer(s: &mut State, key: &str, name: &str) {
    if let Some(k) = option_index(s, key) {
        toggle_layer(s, k, name);
    }
}

#[cfg(test)]
pub(crate) fn job_setting(s: &State, job: usize, key: &str) -> Value {
    s.manager.editor.as_ref().expect("open").jobset.jobs[job].job.to_settings()[key].clone()
}

pub(crate) fn remove(s: &mut State, index: usize) {
    edit_jobset(s, |editor| {
        editor.selected = None;
        editor.options.clear();
        let id = editor.jobset.jobs.remove(index).id;
        for destination in &mut editor.jobset.destinations {
            destination.only.retain(|only| *only != id);
        }
    });
}

pub(crate) fn shift(s: &mut State, index: usize, by: isize) {
    edit_jobset(s, |editor| {
        let to = index.saturating_add_signed(by);
        if to < editor.jobset.jobs.len() {
            editor.jobset.jobs.swap(index, to);
            editor.selected = None;
            editor.options.clear();
        }
    });
}

fn run(s: &mut State, destination: Option<String>) {
    if s.manager.editor.as_ref().is_some_and(|editor| editor.dirty()) && !save(s) {
        return;
    }
    let Some(path) = s.manager.editor.as_ref().map(|editor| editor.path.clone()) else { return };
    jobs::start(s, &path, destination.as_deref());
}

fn icon_button(key: String, glyph: &'static rune::Icon, help: &str, enabled: bool, c: &Colors) -> El {
    el().key(key)
        .size(space::CONTROL - 8.0, space::CONTROL - 8.0)
        .center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(help.to_owned())
        .help(help.to_owned())
        .motion(motion::FAST)
        .child(icon(glyph, 14.0).color(if enabled { c.ink_muted } else { c.rule }))
}

fn layer_checklist(s: &State, k: usize, names: &[String], on: &[kelvin_engine::pcb::layer::PcbLayerId], label: &str, kit: &rune_kit::Kit, c: &Colors) -> El {
    let (copper, technical): (Vec<&String>, Vec<&String>) = names.iter().partition(|name| name.ends_with(".Cu"));
    let column = |names: Vec<&String>| {
        col().gap(crate::theme::step::HAIR).shrink().min_w(0.0).children(
            names
                .into_iter()
                .map(|name| {
                    let layer = kelvin_engine::pcb::layer::PcbLayerId::name_to_layer(name);
                    let chosen = layer.is_some_and(|layer| on.contains(&layer));
                    let display = layer.map_or_else(|| name.clone(), |layer| {
                        s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map_or_else(|| layer.standard_name(), |(_, board)| crate::shell::names::layer_name(board, layer))
                    });
                    let pressed = name.clone();
                    let toggled = name.clone();
                    row().key(format!("jobset-option-{k}-{name}"))
                        .h(space::ROW_H - 4.0)
                        .px(crate::theme::step::S1H)
                        .gap(8.0)
                        .items_center()
                        .radius(radius::ROW)
                        .hover(c.hover).press(c.pressed)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State| toggle_layer(s, k, &pressed))
                        .child(Checkbox::new(chosen).label(display.clone()).hide_label().on_toggle(move |s: &mut State| toggle_layer(s, k, &toggled)).build(kit).key(format!("jobset-option-{k}-{name}-box")))
                        .child(text(display.clone()).font(ty::LABEL).color(c.ink).shrink().truncate().help_when_truncated(display))
                })
                .collect::<Vec<El>>(),
        )
    };
    row().role("group").label(label.to_owned()).gap(28.0).items_start().grow(1.0).shrink().min_w(0.0).px(crate::theme::step::S1H).py(crate::theme::step::S1H).radius(radius::ROW).fill(c.well).border(0.5, c.edge).child(column(copper)).child(column(technical))
}

fn option_row(s: &State, k: usize, field: &OptionField) -> El {
    let t = &s.theme;
    let c = &t.c;
    let label = field.label.clone();
    let chips = |children: Vec<El>| row().role("radiogroup").label(label.clone()).flex_wrap().gap(crate::theme::step::S1H).grow(1.0).shrink().min_w(0.0).children(children);
    let input = match &field.kind {
        Kind::Toggle => {
            let on = field.value.as_bool().unwrap_or(false);
            Switch::new(on).label(label.clone()).hide_label().on_toggle(move |s: &mut State| change(s, k, true)).build(&t.kit).key(format!("jobset-option-{k}"))
        }
        Kind::Choice(choices) => chips(
            choices
                .iter()
                .enumerate()
                .map(|(at, (value, name))| {
                    let pressed = value.clone();
                    chip(format!("jobset-option-{k}-{at}"), name.clone(), *value == field.value, c).on_press(move |s: &mut State| pick(s, k, pressed.clone()))
                })
                .collect(),
        ),
        Kind::Layers(names) => layer_checklist(s, k, names, &chosen_layers(&field.value), &field.label, &t.kit, c),
        Kind::Fixed => text(jobset_options::choice_label(&field.value)).font(ty::LABEL).color(c.ink).grow(1.0),
        Kind::Text | Kind::List => row().h(space::CONTROL).px(crate::theme::step::S2H).items_center().grow(1.0).shrink().min_w(0.0).radius(radius::ROW).fill(c.well).border(0.5, c.edge).child(
            text_input(&field.edit, ty::BODY).color(c.ink)
                .key(format!("jobset-option-{k}"))
                .label(label.clone())
                .single_line()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .caret(c.accent, c.accent_wash)
                .on_edit(move |s: &mut State| &mut s.manager.editor.as_mut().expect("an option field belongs to the open jobset").options[k].edit)
                .on_input_change(move |s: &mut State, _| change(s, k, false)),
        ),
    };
    row().min_h(space::CONTROL + 4.0).py(crate::theme::step::HALF).gap(crate::theme::step::S2H).items_start().child(text(label).font(ty::LABEL).color(c.ink_muted).wrap().w(260.0).shrink().min_w(140.0).pt(crate::theme::step::S1H)).child(input)
}

fn job_row(i: usize, entry: &JobsetJob, last: bool, selected: bool, c: &Colors) -> El {
    let description = if entry.description.is_empty() { entry.job.default_description() } else { entry.description.clone() };
    row().key(format!("jobset-job-{i}"))
        .h(space::ROW_H + 8.0)
        .px(space::ROW_PAD)
        .gap(crate::theme::step::S2H)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover).press(c.pressed)
        .fill(if selected { c.active } else { rune::Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .role("listitem")
        .label(description.clone())
        .on_press(move |s: &mut State| select(s, i))
        .child(text(format!("{}", i + 1)).font(ty::FIGURE).color(c.ink_muted).w(20.0))
        .child(col().shrink().child(Cut::Tail.text(description).font(ty::LABEL_STRONG).color(c.ink)).child(Cut::Tail.text(source_of(&entry.job_type)).font(ty::MICRO).color(c.ink_muted)))
        .child(spacer())
        .child(icon_button(format!("jobset-up-{i}"), &glyphs::CHEVRON_UP, "Move up", i > 0, c).on_press(move |s: &mut State| shift(s, i, -1)))
        .child(icon_button(format!("jobset-down-{i}"), &glyphs::CHEVRON_DOWN, "Move down", !last, c).on_press(move |s: &mut State| shift(s, i, 1)))
        .child(icon_button(format!("jobset-remove-{i}"), &glyphs::CLOSE, "Remove the job", true, c).on_press(move |s: &mut State| remove(s, i)))
}

fn type_row(job_type: &'static str, c: &Colors) -> El {
    let description = crate::shell::names::job_title(job_type);
    row().key(format!("jobset-type-{job_type}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(crate::theme::step::S2H)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(description.clone())
        .on_press(move |s: &mut State| add(s, job_type))
        .child(text(description).font(ty::LABEL).color(c.ink))
        .child(spacer())
        .child(text(source_of(job_type)).font(ty::MICRO).color(c.ink_muted))
}

fn section(title: &str, count: usize, c: &Colors) -> El {
    row().h(space::ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(text(title.to_owned()).font(ty::LABEL_STRONG).color(c.ink)).child(text(count.to_string()).font(ty::FIGURE).color(c.ink_muted))
}

fn source_of(job_type: &str) -> &'static str {
    if job_type.starts_with("pcb_") {
        "Board"
    } else if job_type.starts_with("sch_") {
        "Schematic"
    } else {
        ""
    }
}

pub(crate) fn toggle_log(s: &mut State, destination: &str) {
    edit(s, |editor| editor.log = if editor.log.as_ref().is_some_and(|(open, _)| open == destination) { None } else { Some((destination.to_owned(), 0)) });
}

pub(crate) fn select_log_job(s: &mut State, index: usize) {
    edit(s, |editor| {
        if let Some((_, job)) = editor.log.as_mut() {
            *job = index;
        }
    });
}

fn log_panel(s: &State, editor: &Editor, destination: &kelvin_engine::jobs::jobset::JobsetDestination, selected: usize, c: &Colors) -> Option<El> {
    let log = s.manager.run_logs.iter().find(|(path, kept)| *path == editor.path && kept.id == destination.id).map(|(_, kept)| kept)?;
    let jobs = editor.jobset.jobs_for_destination(destination);
    let name = if destination.description.is_empty() { destination.output_path.clone() } else { destination.description.clone() };
    let rows = jobs.iter().enumerate().map(|(k, job)| {
        let result = log.jobs.iter().find(|entry| entry.id == job.id);
        let glyph = match result {
            Some(entry) if entry.success => Some((&glyphs::CHECK, c.accent)),
            Some(_) => Some((&glyphs::CLOSE, c.error)),
            None => None,
        };
        let description = if job.description.is_empty() { job.job.default_description() } else { job.description.clone() };
        row().key(format!("jobset-log-job-{k}"))
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .gap(crate::theme::step::S2H)
            .items_center()
            .radius(radius::ROW)
            .hover(c.hover).press(c.pressed)
            .fill(if k == selected { c.active } else { rune::Color::TRANSPARENT })
            .cursor(Cursor::Pointer)
            .role("listitem")
            .label(description.clone())
            .on_press(move |s: &mut State| select_log_job(s, k))
            .child(el().w(16.0).children(glyph.map(|(glyph, color)| icon(glyph, 14.0).color(color))))
            .child(text(format!("{}", k + 1)).font(ty::FIGURE).color(c.ink_muted).w(20.0))
            .child(Cut::Tail.text(description).font(ty::LABEL).color(c.ink))
            .child(spacer())
            .child(text(source_of(&job.job_type)).font(ty::MICRO).color(c.ink_muted))
    });
    let result = jobs.get(selected).and_then(|job| log.jobs.iter().find(|entry| entry.id == job.id));
    let messages = result.map(|entry| entry.messages.as_str()).filter(|messages| !messages.is_empty()).unwrap_or("No output messages");
    let body = if result.is_some_and(|entry| !entry.success) {
        let issue = describe(ErrorKind::Job, messages, None);
        col().gap(crate::theme::step::S1H).child(text(issue.title).font(ty::LABEL_STRONG).color(c.error))
            .child(text(issue.cause).font(ty::LABEL).color(c.ink).wrap()).child(details(&issue.details, c))
    } else {
        text(messages.to_owned()).font(ty::MONO).color(c.ink).wrap()
    };
    Some(
        col().key("jobset-log")
            .px(space::ROW_PAD)
            .pt(8.0)
            .pb(8.0)
            .gap(4.0)
            .child(text(format!("Destination: {name}")).font(ty::LABEL_STRONG).color(c.ink))
            .children(rows)
            .child(col().key("jobset-log-messages").padding(8.0).radius(radius::ROW).fill(c.well).border(0.5, c.edge).h(120.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).child(body)),
    )
}

fn destination_row(i: usize, jobset: &Jobset, project: Option<&Path>, logged: bool, t: &crate::theme::Theme) -> El {
    let c = &t.c;
    let destination = &jobset.destinations[i];
    let count = jobset.jobs_for_destination(destination).len();
    let kind = match destination.destination_type {
        kelvin_engine::jobs::jobset::DestinationType::Folder => "Folder",
        kelvin_engine::jobs::jobset::DestinationType::Archive => "Archive",
    };
    let id = destination.id.clone();
    let name = if destination.description.is_empty() { destination.output_path.clone() } else { destination.description.clone() };
    row().key(format!("jobset-destination-{i}"))
        .h(space::ROW_H + 8.0)
        .px(space::ROW_PAD)
        .gap(crate::theme::step::S2H)
        .items_center()
        .child(col().shrink().child(Cut::Middle.text(name).font(ty::LABEL_STRONG).color(c.ink)).child(Cut::Head.text(format!("{kind}: {} ({} {}). {}", destination.output_path, count, if count == 1 { "job" } else { "jobs" }, overwrite_state(destination, project))).font(ty::MICRO).color(c.ink_muted)))
        .child(spacer())
        .children(logged.then(|| button(&format!("jobset-destination-log-{i}"), "Log", false, &t.kit).on_press({
            let id = id.clone();
            move |s: &mut State| toggle_log(s, &id)
        })))
        .child(icon_button(format!("jobset-destination-edit-{i}"), &glyphs::FILE_CODE, "Edit the destination", true, c).on_press(move |s: &mut State| s.destination_edit(i)))
        .child(icon_button(format!("jobset-destination-remove-{i}"), &glyphs::CLOSE, "Remove the destination", true, c).on_press(move |s: &mut State| remove_destination(s, i)))
        .child(button(&format!("jobset-generate-{i}"), "Generate", false, &t.kit).on_press(move |s: &mut State| run(s, Some(id.clone()))))
}

fn overwrite_state(destination: &kelvin_engine::jobs::jobset::JobsetDestination, project: Option<&Path>) -> &'static str {
    let path = destination.output_path.replace('\\', "/");
    let Some(directory) = project.and_then(Path::parent).filter(|_| !path.is_empty() && !path.contains("${")) else { return "Resolved when it runs." };
    let target = directory.join(path);
    match destination.destination_type {
        DestinationType::Folder if target.is_dir() => "Exists: same-named files are replaced.",
        DestinationType::Folder => "New folder.",
        DestinationType::Archive if target.is_file() => "Exists: the archive is replaced.",
        DestinationType::Archive => "New archive.",
    }
}

fn before_running(s: &State, editor: &Editor) -> Option<El> {
    let c = &s.theme.c;
    if editor.jobset.jobs.is_empty() {
        return None;
    }
    let project = s.manager.project()?;
    let name = project.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let engine = s.engine.as_ref();
    let unsaved = engine.is_some_and(|engine| {
        let documents = engine.design().documents();
        engine.modified().iter().any(|doc| documents.contains(doc))
    });
    let source = if unsaved { (format!("Runs on the saved files of {name}. Unsaved edits are not included."), c.warning) } else { (format!("Runs on the saved files of {name}."), c.ink_muted) };
    let kinds = |wanted: fn(&str) -> bool| editor.jobset.jobs.iter().any(|entry| wanted(&entry.job_type));
    let checks = if kinds(|job_type| matches!(job_type, "pcb_drc" | "sch_erc")) {
        Some(("Checks run as jobs here. Read their results in the log after the run.".to_owned(), c.ink_muted))
    } else if let (true, Some(engine)) = (kinds(|job_type| job_type.starts_with("pcb_export_")), engine) {
        let revision = engine.revision();
        if s.checks.never_ran() {
            Some(("DRC has not run on this board yet.".to_owned(), c.warning))
        } else if s.checks.stale(revision) {
            Some(("DRC has not run since your last edit.".to_owned(), c.warning))
        } else if s.checks.updated_after_edit() {
            Some(("DRC was updated only near your last edit. Run a full DRC.".to_owned(), c.warning))
        } else {
            let errors = s.checks.drc.as_ref().map_or(0, |finished| finished.markers.errors);
            (errors > 0).then(|| (format!("DRC shows {errors} {}.", if errors == 1 { "error" } else { "errors" }), c.warning))
        }
    } else {
        None
    };
    Some(col().key("jobset-before-running").px(space::ROW_PAD).py(crate::theme::step::S1H).gap(crate::theme::step::HALF).border_sides([0.0, 0.0, 0.5, 0.0], c.rule).children([Some(source), checks].into_iter().flatten().map(|(words, color)| text(words).font(ty::MICRO).color(color).wrap())))
}

pub fn view(s: &State, editor: &Editor, height: f32) -> El {
    let c = &s.theme.c;
    let busy = s.manager.jobs_running();
    let dirty = editor.dirty();
    let count = editor.jobset.jobs.len();
    let run_label = match (busy, count) {
        (true, _) => "Running\u{2026}".to_owned(),
        (false, 0) => "Run".to_owned(),
        (false, 1) => "Run 1 job".to_owned(),
        (false, n) => format!("Run {n} jobs"),
    };
    let ready = count > 0 && !busy;
    let run_button = crate::shell::chrome::button_if(&s.theme.kit, "jobset-run", &run_label, crate::shell::chrome::Weight::Primary, ready);
    let run_button = if ready { run_button.help("Saves the jobset, then runs every job and writes to each destination.").on_press(|s: &mut State| run(s, None)) } else { run_button };
    let header = row()
        .h(space::CONTROL + 8.0)
        .pl(16.0)
        .pr(8.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(button("jobset-back", "Files", false, &s.theme.kit).on_press(|s: &mut State| s.manager.pane = Pane::Files))
        .child(col().shrink().child(Cut::Middle.text(file_name(&editor.path)).font(ty::BODY_STRONG).color(c.ink)).child(Cut::Head.text(if dirty { "Unsaved changes".to_owned() } else { editor.path.parent().map(|p| p.display().to_string()).unwrap_or_default() }).font(ty::MICRO).color(if dirty { c.warning } else { c.ink_muted })))
        .child(spacer())
        .child(button("jobset-add", "Add job", false, &s.theme.kit).on_press(|s: &mut State| edit(s, |editor| editor.adding = !editor.adding)))
        .child(button("jobset-save", "Save", false, &s.theme.kit).on_press(|s: &mut State| {
            save(s);
        }))
        .child(run_button);
    let jobs = editor.jobset.jobs.iter().enumerate().flat_map(|(i, entry)| {
        let selected = editor.selected == Some(i);
        let options = selected.then(|| {
            let settings = settings_dialog(&entry.job_type).map(|open| {
                button("jobset-job-dialog", "Job settings…", false, &s.theme.kit).on_press(move |s: &mut State| open(s, i))
            });
            let mut section = None;
            let rows: Vec<El> = editor
                .options
                .iter()
                .enumerate()
                .filter(|(_, field)| settings.is_none() || field.description)
                .flat_map(|(k, field)| {
                    let heading = field.section.filter(|title| !title.is_empty() && section != Some(*title)).map(|title| text(title).font(ty::LABEL_STRONG).color(c.ink).pt(12.0).pb(4.0));
                    section = field.section;
                    heading.into_iter().chain(std::iter::once(option_row(s, k, field)))
                })
                .collect();
            col().key("jobset-options").pl(40.0).pr(8.0).pb(8.0).gap(crate::theme::step::HALF).children(rows).children(settings)
        });
        std::iter::once(job_row(i, entry, i + 1 == count, selected, c)).chain(options)
    });
    let empty = (count == 0).then(|| col().px(space::ROW_PAD).py(8.0).child(text("This jobset has no job. Press Add job to choose one.").font(ty::LABEL).color(c.ink_muted)));
    let types = editor.adding.then(|| col().key("jobset-types").px(4.0).py(4.0).gap(crate::theme::step::HAIR).radius(radius::ROW).fill(c.well).border(0.5, c.edge).children(REGISTERED_TYPES.iter().map(|job_type| type_row(job_type, c))));
    let destinations = (0..editor.jobset.destinations.len()).flat_map(|i| {
        let destination = &editor.jobset.destinations[i];
        let logged = s.manager.run_logs.iter().any(|(path, kept)| *path == editor.path && kept.id == destination.id);
        let panel = editor.log.as_ref().filter(|(open, _)| *open == destination.id).and_then(|(_, selected)| log_panel(s, editor, destination, *selected, c));
        std::iter::once(destination_row(i, &editor.jobset, s.manager.project(), logged, &s.theme)).chain(panel)
    });
    let destination_types = editor.adding_destination.then(|| {
        col().key("jobset-destination-types").px(4.0).py(4.0).gap(crate::theme::step::HAIR).radius(radius::ROW).fill(c.well).border(0.5, c.edge).children([DestinationType::Folder, DestinationType::Archive].map(|kind| {
            let name = crate::destination_dialog::default_description(kind);
            row().key(format!("jobset-destination-type-{name}")).h(space::ROW_H).px(space::ROW_PAD).items_center().radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).role("button").label(name).on_press(move |s: &mut State| s.destination_new(kind)).child(text(name).font(ty::LABEL).color(c.ink))
        }))
    });
    let no_destination = editor.jobset.destinations.is_empty().then(|| col().px(space::ROW_PAD).py(8.0).child(text("No destination: the jobs run, and write where each job says.").font(ty::LABEL).color(c.ink_muted)));
    let error = editor.error.clone().map(|error| text(error).font(ty::LABEL).color(c.error).wrap());
    let body = col()
        .key("jobset-body")
        .padding(8.0)
        .gap(crate::theme::step::HALF)
        .scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0)
        .grow(1.0)
        .child(section("Jobs", count, c))
        .children(empty)
        .children(jobs)
        .children(types)
        .child(el().h(12.0))
        .child(row().items_center().child(section("Destinations", editor.jobset.destinations.len(), c)).child(spacer()).child(button("jobset-add-destination", "Add destination", false, &s.theme.kit).on_press(|s: &mut State| edit(s, |editor| editor.adding_destination = !editor.adding_destination))))
        .children(destination_types)
        .children(no_destination)
        .children(destinations)
        .children(error);
    face(col(), "pane-jobset").key("pane-jobset").h(height).child(header).children(before_running(s, editor)).child(body)
}

pub fn scene(s: &mut State) {
    use kelvin_engine::jobs::jobset::{DestinationType, JobsetDestination};
    let scene_dir = crate::shell::scene_dir::SceneDir::new("jobset");
    let path = scene_dir.path().join("release.kicad_jobset");
    let jobs: Vec<JobsetJob> = ["pcb_drc", "pcb_export_gerbers", "pcb_export_drill", "pcb_export_pos", "sch_export_bom"]
        .into_iter()
        .filter_map(|job_type| Some(JobsetJob { id: Kiid::random().to_string(), job_type: job_type.to_owned(), description: String::new(), job: Job::create(job_type)? }))
        .collect();
    let only = jobs.iter().filter(|entry| entry.job_type != "pcb_drc").map(|entry| entry.id.clone()).collect();
    let destinations = vec![JobsetDestination { id: Kiid::random().to_string(), destination_type: DestinationType::Folder, description: "Fab package".to_owned(), only, output_path: "fab".to_owned() }];
    let _ = std::fs::write(&path, Jobset::new(jobs, destinations).to_text());
    s.manager.editor = None;
    open(s, &path);
    s.manager.scene_dir = Some(scene_dir);
    select(s, 1);
}

pub fn scene_job(s: &mut State, index: usize) {
    scene(s);
    select(s, index);
}

pub fn scene_log(s: &mut State) {
    use kelvin_ax::cli::jobset_run::{DestinationRunLog, JobRunLog};
    scene(s);
    let Some(editor) = s.manager.editor.as_ref() else { return };
    let destination = editor.jobset.destinations[0].clone();
    let path = editor.path.clone();
    let results = [(true, ""), (true, "Wrote 3 drill files."), (false, "Cannot open the board file for the footprint positions."), (true, "")];
    let jobs = editor.jobset.jobs_for_destination(&destination).iter().zip(results).map(|(job, (success, messages))| JobRunLog { id: job.id.clone(), success, messages: messages.to_owned() }).collect();
    s.manager.run_logs.push((path, DestinationRunLog { id: destination.id.clone(), jobs }));
    edit(s, |editor| {
        editor.selected = None;
        editor.options.clear();
    });
    toggle_log(s, &destination.id);
    select_log_job(s, 2);
}

pub fn scene_unsaved(s: &mut State) {
    scene(s);
    add(s, "pcb_drc");
    let other = s.manager.editor.as_ref().map(|editor| editor.path.with_file_name("assembly.kicad_jobset")).expect("the jobset is open");
    let _ = std::fs::write(&other, Jobset::new(Vec::new(), Vec::new()).to_text());
    open(s, &other);
}
