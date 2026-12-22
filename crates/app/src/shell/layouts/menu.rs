use super::*;
use crate::shell::confirm::{self, Dialog, Reply};
use crate::shell::palette::menu::{Pick, Row};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Choose {
    Open(PathBuf),
    New,
    Rename,
    Delete,
    Manage,
}

const NEW: &str = "New layout…";
const MANAGE: &str = "Manage layouts…";

pub(super) fn name(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn sheet_name(root: &Path) -> String {
    root.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub(in crate::shell) fn choose(s: &mut State, choice: &Choose) {
    let current = source(s).map(|(current, _)| current.to_owned());
    match (choice, current) {
        (Choose::Open(path), _) => switch(s, path.clone()),
        (Choose::New, Some(current)) => new_layout(s, current, None),
        (Choose::Rename, Some(current)) => prompt(s, Action::Rename, current, None),
        (Choose::Delete, Some(current)) => prompt(s, Action::Delete, current, None),
        (Choose::Manage, Some(_)) => manage(s),
        _ => {}
    }
}

fn item(s: &State, label: &str, choice: Choose) -> Row {
    let disabled = match choice {
        Choose::New | Choose::Rename | Choose::Delete | Choose::Manage => busy(s),
        Choose::Open(_) => None,
    };
    Row::Item { label: label.to_owned(), keys: Vec::new(), disabled, pick: Pick::Layout(choice), checked: None }
}

fn switch_rows(s: &State) -> impl Iterator<Item = Row> {
    let current = s.engine.as_ref().and_then(|e| e.project.as_ref()).map(|p| p.path.clone());
    s.pcb_layouts.iter().map(move |path| Row::Item {
        label: name(path), keys: Vec::new(),
        disabled: (!has_board(path)).then_some("Board file is missing"),
        pick: Pick::Layout(Choose::Open(path.clone())), checked: Some(current.as_ref() == Some(path)),
    })
}

pub(in crate::shell) fn several(s: &State) -> bool {
    linked(s).is_some_and(|(current, _)| s.pcb_layouts.iter().any(|path| path != current))
}

pub(in crate::shell) fn shared_sheet(s: &State) -> Option<String> {
    let (current, root) = linked(s).filter(|_| several(s))?;
    let sheet = name(root);
    (sheet != name(current)).then_some(sheet)
}

pub(in crate::shell) fn section(s: &State) -> Vec<Row> {
    let editable = source(s).is_some();
    if !several(s) {
        return if editable { vec![item(s, NEW, Choose::New), Row::Separator] } else { Vec::new() };
    }
    let mut rows = vec![Row::Heading("Layouts")];
    rows.extend(switch_rows(s));
    if editable {
        rows.extend([item(s, NEW, Choose::New), item(s, MANAGE, Choose::Manage)]);
    }
    rows.push(Row::Separator);
    rows
}

pub(in crate::shell) fn submenu(s: &State) -> Option<Row> {
    let editable = source(s).is_some();
    if !editable && !several(s) {
        return None;
    }
    let mut rows = Vec::new();
    if editable {
        rows.extend([item(s, NEW, Choose::New), Row::Separator]);
    }
    if several(s) {
        rows.extend(switch_rows(s));
        rows.push(Row::Separator);
    }
    if let Some((current, _)) = source(s) {
        let active = name(current);
        rows.push(item(s, &format!("Rename {active}…"), Choose::Rename));
        rows.push(item(s, &format!("Delete {active}…"), Choose::Delete));
        rows.push(item(s, MANAGE, Choose::Manage));
    }
    Some(Row::Submenu { title: "PCB Layouts", rows })
}

pub(in crate::shell) fn palette_rows(s: &State) -> Vec<(Choose, String)> {
    let Some((current, _)) = linked(s) else { return Vec::new() };
    let mut rows: Vec<(Choose, String)> = s.pcb_layouts.iter().filter(|path| *path != current && has_board(path))
        .map(|path| (Choose::Open(path.clone()), format!("Switch to layout {}", name(path)))).collect();
    if source(s).is_some() {
        rows.push((Choose::New, "New PCB layout…".to_owned()));
        if several(s) {
            rows.push((Choose::Manage, "Manage PCB layouts…".to_owned()));
        }
    }
    rows
}

pub(super) fn manage(s: &mut State) {
    s.pcb_layouts = siblings(s).into();
    let Some((current, root)) = source(s).map(|(current, root)| (current.to_owned(), root.to_owned())) else { return };
    let files = s.pcb_layouts.clone();
    let index = files.iter().position(|file| *file == current).unwrap_or_default();
    let status = |file: &Path| {
        if *file == current {
            "Active"
        } else if !has_board(file) {
            "Board file is missing"
        } else if workspace::tab_of(s, file).is_some() {
            "Open in another tab"
        } else if changes::locked(file) {
            "Open in another window"
        } else {
            ""
        }
    };
    let items = files.iter().map(|file| vec![name(file), status(file).to_owned()]).collect();
    let message = format!("These layouts share the schematic {}.", sheet_name(&root));
    let dialog = Dialog::new("Manage layouts", &message, move |s, answer| {
        let Some(file) = answer.choice.and_then(|i| files.get(i)) else { return };
        match answer.reply {
            Reply::Ok => switch(s, file.clone()),
            Reply::Yes => prompt(s, Action::Rename, file.clone(), None),
            Reply::No => prompt(s, Action::Delete, file.clone(), None),
            Reply::Cancel => {}
        }
    }).choices(&["Layout", "Status"], items, index)
        .buttons(&[(Reply::Cancel, "Close"), (Reply::No, "Delete…"), (Reply::Yes, "Rename…"), (Reply::Ok, "Open")], Some(Reply::Ok))
        .destructive(Reply::No);
    confirm::show(s, dialog);
}

fn verb(s: &State, verb: &str, saving: &str) -> (String, &'static str) {
    if s.unsaved_project() {
        (saving.to_owned(), " Kelvin saves your changes first.")
    } else {
        (verb.to_owned(), "")
    }
}

fn new_layout(s: &mut State, current: PathBuf, problem: Option<(String, usize, String)>) {
    s.finish_saving();
    if let Some(reason) = busy(s) {
        return confirm::display_error(s, reason);
    }
    let Some((_, root)) = source(s) else { return };
    let (button, saves) = verb(s, "Create layout", "Save and create");
    let (value, kind, message) = problem.unwrap_or_else(|| (String::new(), 0, format!("A board that shares the schematic {}.{saves}", sheet_name(root))));
    let options = [format!("Copy of {}", name(&current)), "Empty board".to_owned()];
    let dialog = Dialog::new("New layout", &message, move |s, answer| {
        let Some(value) = answer.text else { return };
        let kind = answer.choice.unwrap_or_default();
        let action = if kind == 0 { Action::Duplicate } else { Action::Blank };
        if let Err(error) = changes::run(s, action, &current, &value) {
            new_layout(s, current, Some((value, kind, error.to_string())));
        }
    }).name_field("Name", &value)
        .options(&options, kind)
        .buttons(&[(Reply::Cancel, "Cancel"), (Reply::Ok, &button)], Some(Reply::Ok));
    confirm::show(s, dialog);
}

fn prompt(s: &mut State, action: Action, project: PathBuf, problem: Option<(String, String)>) {
    s.finish_saving();
    if let Some(reason) = busy(s) {
        return confirm::display_error(s, reason);
    }
    let Some((_, root)) = source(s) else { return };
    let old = name(&project);
    let sheet = sheet_name(root);
    let kept = (project.with_extension("kicad_sch") == root).then(|| format!(" {old}.kicad_pro stays, because it belongs to the schematic.")).unwrap_or_default();
    if action == Action::Delete {
        let (button, saves) = verb(s, "Delete layout", "Save and delete");
        let message = format!("Its board moves to the folder {RECOVERY_FOLDER}. The schematic {sheet} stays.{kept}{saves}");
        let dialog = Dialog::new(&format!("Delete layout {old}?"), &message, move |s, answer| {
            if answer.reply == Reply::Yes && let Err(error) = changes::run(s, action, &project, "") {
                confirm::display_error(s, &error.to_string());
            }
        }).buttons(&[(Reply::Cancel, "Cancel"), (Reply::Yes, &button)], Some(Reply::Cancel)).destructive(Reply::Yes);
        return confirm::show(s, dialog);
    }
    let (button, saves) = verb(s, "Rename layout", "Save and rename");
    let (value, message) = problem.unwrap_or_else(|| (old.clone(), format!("Renames the board and project files. The schematic {sheet} keeps its name.{kept}{saves}")));
    let dialog = Dialog::new(&format!("Rename layout {old}"), &message, move |s, answer| {
        if let Some(value) = answer.text && let Err(error) = changes::run(s, action, &project, &value) {
            prompt(s, action, project, Some((value, error.to_string())));
        }
    }).name_field("Name", &value).buttons(&[(Reply::Cancel, "Cancel"), (Reply::Ok, &button)], Some(Reply::Ok));
    confirm::show(s, dialog);
}
