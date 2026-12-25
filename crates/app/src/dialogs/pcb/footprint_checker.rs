// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_checker.cpp (the footprint editor's checker: the markers of the open library footprint, filtered by severity).

use serde_json::json;

use crate::dialogs::{Button, Dialog, Values};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::feedback::Kind;

const DELETED_ONE: &str = "Marker deleted";
const DELETED_ALL: &str = "Markers deleted";

pub struct Removed {
    pub messages: Vec<(String, String)>,
    pub targets: Vec<(String, [i64; 2], Vec<String>)>,
    pub descriptions: Vec<(String, Vec<String>)>,
    pub excluded: Vec<String>,
    pub selected: Option<String>,
}

pub static FOOTPRINT_CHECKER: Dialog = Dialog {
    report: "Markers",
    idle: "Check Footprint lists the problems of the open footprint.",
    title: "Footprint Checker",
    command: "footprint.checker",
    args,
    apply: "Check Footprint",
    buttons: &BUTTONS,
    modeless: true,
    load,
    closed: |s, _| forget_toasts(s),
    ..Dialog::PLAIN
};

static BUTTONS: [Button; 3] = [
    Button { label: "Exclude Marker", press: exclude_marker },
    Button { label: "Delete Marker", press: delete_marker },
    Button { label: "Delete All Markers", press: delete_all_markers },
];

fn exclude_marker(s: &mut State) {
    let Some(checker) = s.palette.form.as_mut().and_then(|form| form.checker.as_deref_mut()) else { return };
    let Some(message) = checker.selected.clone() else { return };
    match checker.excluded.iter().position(|shown| *shown == message) {
        Some(at) => {
            checker.excluded.remove(at);
        }
        None => checker.excluded.push(message),
    }
}

fn snapshot(s: &State) -> Option<Removed> {
    let form = s.palette.form.as_ref()?;
    let checker = form.checker.as_deref()?;
    Some(Removed {
        messages: form.messages.clone(),
        targets: form.targets.clone(),
        descriptions: checker.descriptions.clone(),
        excluded: checker.excluded.clone(),
        selected: checker.selected.clone(),
    })
}

fn stash(s: &mut State, removed: Removed) {
    if let Some(checker) = s.palette.form.as_mut().and_then(|form| form.checker.as_deref_mut()) {
        checker.removed = Some(removed);
    }
}

fn delete_marker(s: &mut State) {
    let Some(message) = s.palette.form.as_ref().and_then(|form| form.checker.as_deref()).and_then(|checker| checker.selected.clone()) else { return };
    let Some(removed) = snapshot(s) else { return };
    let Some(form) = s.palette.form.as_mut() else { return };
    form.messages.retain(|(_, shown)| *shown != message);
    form.targets.retain(|(shown, _, _)| *shown != message);
    if let Some(checker) = form.checker.as_deref_mut() {
        checker.selected = None;
        checker.descriptions.retain(|(shown, _)| *shown != message);
        checker.excluded.retain(|shown| *shown != message);
    }
    stash(s, removed);
    s.set_selection(std::collections::HashSet::new());
    s.say(Kind::HiddenEdit { undo: true }, DELETED_ONE, "1 marker deleted.");
}

fn delete_all_markers(s: &mut State) {
    let count = s.palette.form.as_ref().map_or(0, |form| form.messages.len());
    if count == 0 {
        return;
    }
    let Some(removed) = snapshot(s) else { return };
    let Some(form) = s.palette.form.as_mut() else { return };
    form.messages.clear();
    form.targets.clear();
    form.checker = Some(Box::default());
    stash(s, removed);
    s.set_selection(std::collections::HashSet::new());
    s.say(Kind::HiddenEdit { undo: true }, DELETED_ALL, format!("{count} {} deleted.", if count == 1 { "marker" } else { "markers" }));
}

pub fn restore_deleted(s: &mut State) -> bool {
    let Some(form) = s.palette.form.as_mut() else { return false };
    let Some(checker) = form.checker.as_deref_mut() else { return false };
    let Some(removed) = checker.removed.take() else { return false };
    checker.descriptions = removed.descriptions;
    checker.excluded = removed.excluded;
    checker.selected = removed.selected;
    form.messages = removed.messages;
    form.targets = removed.targets;
    forget_toasts(s);
    s.say(Kind::Info, "Markers restored", "The deleted markers are back.");
    true
}

fn forget_toasts(s: &mut State) {
    s.ui.toasts.retain(|toast| toast.title != DELETED_ONE && toast.title != DELETED_ALL);
}

fn args(_: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("document".into(), json!(form.document));
    args
}

fn load(s: &State, form: &mut Form) {
    form.document = s.footprint_editor.open.clone();
}
