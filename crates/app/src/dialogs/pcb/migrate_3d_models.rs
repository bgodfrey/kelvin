// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_migrate_3d_models.cpp (the missing WRL references, the ranked STEP candidates, Add Search Directory, Replace Models).

use kelvin_engine::core::{ArgDef, ArgKind, Engine};
use serde_json::{Value, json};

use crate::dialogs::{Button, Control, Dialog, Values};
use crate::shell::State;
use crate::shell::palette::form::{Form, Pick};
use crate::shell::palette::form_report::Details;
use crate::shell::feedback::Kind;

const ROWS: usize = 40;
const NAMES: [&str; ROWS] = ["model_0", "model_1", "model_2", "model_3", "model_4", "model_5", "model_6", "model_7", "model_8", "model_9", "model_10", "model_11", "model_12", "model_13", "model_14", "model_15", "model_16", "model_17", "model_18", "model_19", "model_20", "model_21", "model_22", "model_23", "model_24", "model_25", "model_26", "model_27", "model_28", "model_29", "model_30", "model_31", "model_32", "model_33", "model_34", "model_35", "model_36", "model_37", "model_38", "model_39"];
const FIXED: usize = 2;

const fn controls() -> [Control; FIXED + ROWS] {
    let mut controls = [Control::new(ArgDef::new("model_0", ArgKind::Text, ""), "", ""); FIXED + ROWS];
    controls[0] = Control::new(ArgDef::new("search_directory", ArgKind::Text, "A folder to search for STEP files in addition to the search paths."), "Search folder", "Search");
    controls[1] = Control::new(ArgDef::new("choice", ArgKind::Text, ""), "Replacement of the chosen model", "Potential replacements")
        .help("Choose the model in the list first. Empty: the first candidate. Choose a candidate, or the existing reference, to use it instead.");
    let mut at = 0;
    while at < ROWS {
        controls[FIXED + at] = Control::new(ArgDef::new(NAMES[at], ArgKind::Text, ""), "", "");
        at += 1;
    }
    controls
}

static CONTROLS: [Control; FIXED + ROWS] = controls();

static BUTTONS: [Button; 2] = [Button { label: "Add Search Folder", press: add_search_folder }, Button { label: "Open External File…", press: open_external_file }];

pub static MIGRATE_3D_MODELS: Dialog = Dialog {
    title: "Migrate 3D Models",
    command: "board.migrate_3d_models",
    controls: &CONTROLS,
    args,
    shown: |_, name| !name.starts_with("model_"),
    changed,
    apply: "Replace Models",
    buttons: &BUTTONS,
    load,
    ..Dialog::PLAIN
};

pub fn unresolved_notice(count: i64) -> String {
    if count == 1 {
        format!("{count} WRL 3D model could not be matched to an equivalent STEP model. Tools, Migrate 3D Models lets you choose it.")
    } else {
        format!("{count} WRL 3D models could not be matched to equivalent STEP models. Tools, Migrate 3D Models lets you choose them.")
    }
}

pub fn after_load(s: &mut State) {
    if crate::dialogs::session_only() {
        return;
    }
    s.migrate_3d_models_on_load();
}

impl State {
    pub(crate) fn migrate_3d_models_on_load(&mut self) {
        if self.engine.as_ref().is_none_or(|engine| engine.design().board.is_none()) {
            return;
        }
        self.engine_call(kelvin_engine::core::Call { command: "board.auto_migrate_3d_models".into(), args: json!({}) });
        let Some(engine) = self.engine.as_ref() else { return };
        let count = engine.query("board.unresolved_wrl_references", &json!({})).ok().and_then(|found| found["count"].as_i64()).unwrap_or(0);
        if count > 0 {
            self.say(Kind::Info, "3D models", unresolved_notice(count));
        }
    }
}

pub struct Missing {
    pub name: String,
    pub candidates: Vec<(String, String)>,
}

fn plan(engine: Option<&Engine>, directory: &str) -> Vec<Missing> {
    let directories: Vec<&str> = Some(directory).filter(|directory| !directory.is_empty()).into_iter().collect();
    let listed = engine.and_then(|engine| engine.query("board.migrate_3d_models_missing", &json!({ "directories": directories })).ok()).unwrap_or(Value::Null);
    listed
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| Missing {
            name: row["name"].as_str().unwrap_or_default().to_owned(),
            candidates: row["candidates"].as_array().into_iter().flatten().map(|candidate| (candidate["display"].as_str().unwrap_or_default().to_owned(), candidate["path"].as_str().unwrap_or_default().to_owned())).collect(),
        })
        .collect()
}

fn pick_of(name: &str, display: &str, path: &str) -> Pick {
    Pick { label: format!("{name}  \u{2192}  {display}"), value: format!("{name}\t{path}"), color: None }
}

fn row_field<'a>(form: &'a mut Form, at: usize) -> Option<&'a mut crate::shell::palette::form::Field> {
    form.fields.iter_mut().find(|field| field.def.name == NAMES[at])
}

fn chosen_row(form: &Form) -> Option<usize> {
    form.details.as_deref().and_then(|details| details.selected).filter(|at| *at < ROWS)
}

fn line_of(form: &Form, at: usize) -> String {
    let Some(field) = form.fields.iter().find(|field| field.def.name == NAMES[at]) else { return String::new() };
    let value = match &field.input {
        crate::shell::palette::form::Input::Text(edit) => edit.text.clone(),
        _ => String::new(),
    };
    let shown = if value.is_empty() { field.picks.first().filter(|pick| pick.value.split_once('\t').is_some_and(|(_, path)| !path.is_empty())) } else { field.picks.iter().find(|pick| pick.value == value) };
    match shown {
        Some(pick) => pick.label.clone(),
        None => format!("{}  \u{2192}  no candidate", field.label),
    }
}

fn refresh_lines(form: &mut Form) {
    let lines: Vec<String> = (0..form.fields.iter().filter(|field| field.def.name.starts_with("model_") && !field.label.is_empty()).count()).map(|at| line_of(form, at)).collect();
    if let Some(details) = form.details.as_deref_mut() {
        for (at, line) in lines.into_iter().enumerate() {
            details.set_line(at, line);
        }
    }
}

fn sync_choice(form: &mut Form) {
    let Some(at) = chosen_row(form) else { return };
    let (picks, value) = match form.fields.iter().find(|field| field.def.name == NAMES[at]) {
        Some(field) => (
            field.picks.iter().map(|pick| Pick { value: pick.value.clone(), label: pick.label.clone(), color: None }).collect::<Vec<_>>(),
            match &field.input {
                crate::shell::palette::form::Input::Text(edit) => edit.text.clone(),
                _ => String::new(),
            },
        ),
        None => return,
    };
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "choice") {
        field.pick_empty = "First candidate";
        field.by_label = false;
        field.picks = picks;
    }
    form.fill("choice", &value);
}

fn changed(form: &mut Form, name: &str) {
    match name {
        "details" => sync_choice(form),
        "choice" => {
            let Some(at) = chosen_row(form) else { return };
            let value = form.values().get("choice").and_then(Value::as_str).unwrap_or_default().to_owned();
            form.fill(NAMES[at], &value);
            refresh_lines(form);
        }
        _ => {}
    }
}

pub fn show_rows(form: &mut Form, rows: &[Missing]) {
    let rows = &rows[..rows.len().min(ROWS)];
    for (at, row) in rows.iter().enumerate() {
        if let Some(field) = row_field(form, at) {
            field.label = row.name.clone();
            field.picks = row.candidates.iter().map(|(display, path)| pick_of(&row.name, display, path)).collect();
        }
        form.fill(NAMES[at], "");
    }
    for at in rows.len()..ROWS {
        if let Some(field) = row_field(form, at) {
            field.label.clear();
            field.picks.clear();
        }
        form.fill(NAMES[at], "");
    }
    let title = if rows.is_empty() { "No missing 3D models".to_owned() } else { format!("{} missing 3D model(s)", rows.len()) };
    let lines = (0..rows.len()).map(|at| line_of(form, at)).collect();
    form.details = Some(Details::choosable_list("Missing 3D models", title, lines, (!rows.is_empty()).then_some(0)));
    sync_choice(form);
}

fn load(s: &State, form: &mut Form) {
    show_rows(form, &plan(s.engine.as_ref(), ""));
}

fn add_search_folder(s: &mut State) {
    let Some(directory) = s.palette.form.as_ref().and_then(|form| form.values().get("search_directory").and_then(Value::as_str).map(str::to_owned)) else { return };
    let rows = plan(s.engine.as_ref(), &directory);
    let Some(form) = s.palette.form.as_mut() else { return };
    let kept: Vec<(String, String)> = (0..ROWS).filter_map(|at| form.values().get(NAMES[at]).and_then(Value::as_str).filter(|value| !value.is_empty()).map(|value| (NAMES[at].to_owned(), value.to_owned()))).collect();
    let before: Vec<(String, Vec<Pick>)> = (0..ROWS)
        .filter_map(|at| form.fields.iter().find(|field| field.def.name == NAMES[at]))
        .filter(|field| !field.label.is_empty())
        .map(|field| (field.label.clone(), field.picks.iter().map(|pick| Pick { value: pick.value.clone(), label: pick.label.clone(), color: None }).collect()))
        .collect();
    let selected = chosen_row(form);
    show_rows(form, &rows);
    for (field_name, value) in kept {
        let Some(at) = NAMES.iter().position(|name| *name == field_name) else { continue };
        let Some((_, old)) = before.get(at) else { continue };
        let Some(name) = rows.get(at).map(|row| row.name.as_str()) else { continue };
        if let Some(pick) = old.iter().find(|pick| pick.value == value).filter(|pick| pick.label.ends_with("user-selected"))
            && let Some(field) = row_field(form, at)
        {
            field.picks.insert(0, Pick { value: pick.value.clone(), label: pick.label.clone(), color: None });
        }
        let exists = row_field(form, at).is_some_and(|field| field.picks.iter().any(|pick| pick.value == value));
        if exists && value.starts_with(&format!("{name}\t")) {
            form.fill(NAMES[at], &value);
        }
    }
    if let (Some(at), Some(details)) = (selected, form.details.as_deref_mut()) {
        details.selected = Some(at.min(rows.len().saturating_sub(1)));
    }
    sync_choice(form);
    refresh_lines(form);
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args = Values::new();
    if let Some(directory) = values.get("search_directory").and_then(Value::as_str).filter(|directory| !directory.is_empty()) {
        args.insert("directories".into(), json!([directory]));
    }
    let choices: serde_json::Map<String, Value> = NAMES
        .iter()
        .filter_map(|name| values.get(*name).and_then(Value::as_str))
        .filter_map(|choice| choice.split_once('\t'))
        .map(|(name, path)| (name.to_owned(), json!(path)))
        .collect();
    if !choices.is_empty() {
        args.insert("choices".into(), Value::Object(choices));
    }
    args
}

fn open_external_file(s: &mut State) {
    if s.palette.form.as_ref().and_then(chosen_row).is_some() {
        s.migrate_3d_file_requested = true;
    }
}

impl State {
    pub fn take_migrate_3d_file(&mut self, tx: &mut rune::Tx) -> bool {
        if !std::mem::take(&mut self.migrate_3d_file_requested) {
            return false;
        }
        let options = rune::FileDialogOptions { title: "Select 3D Model File".into(), ..rune::FileDialogOptions::default() }.filter("3D Models", &["step", "stp", "stpz", "gz", "iges", "igs"]);
        tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut rune::Tx| {
            if let Ok(Some(path)) = result {
                s.migrate_3d_external_file(&path.to_string_lossy());
            }
        });
        true
    }

    pub fn migrate_3d_external_file(&mut self, path: &str) {
        let Some(form) = self.palette.form.as_mut() else { return };
        let Some(at) = chosen_row(form) else { return };
        let Some(name) = row_field(form, at).map(|field| field.label.clone()) else { return };
        let value = format!("{name}\t{path}");
        let file = std::path::Path::new(path).file_name().map_or_else(|| path.to_owned(), |file| file.to_string_lossy().into_owned());
        if let Some(field) = row_field(form, at)
            && !field.picks.iter().any(|pick| pick.value == value)
        {
            field.picks.insert(0, pick_of(&name, &format!("{file}   \u{2014}   user-selected"), path));
        }
        form.fill(NAMES[at], &value);
        sync_choice(form);
        refresh_lines(form);
    }
}
