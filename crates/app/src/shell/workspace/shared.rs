use std::path::{Path, PathBuf};

use kelvin_engine::core::DocId;

use super::super::confirm::{self, Dialog, Icon, Reply};
use super::super::open::Opening;
use super::super::State;
use super::{opened_file, tabs};
use crate::shell::feedback::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedElsewhere {
    pub file: PathBuf,
    pub by: String,
}

fn canonical(dir: &Path, file: &Path) -> PathBuf {
    let file = if file.is_relative() { dir.join(file) } else { file.to_path_buf() };
    file.canonicalize().unwrap_or(file)
}

fn file_of(s: &State, doc: DocId) -> Option<PathBuf> {
    let design = s.engine.as_ref()?.design();
    match doc {
        DocId::Board => design.board.as_ref().map(|(file, _)| canonical(&design.dir, file)),
        DocId::Screen(index) => design.schematic.as_ref()?.screens.get(index).map(|loaded| canonical(&design.dir, &loaded.file)),
        _ => None,
    }
}

pub fn held(s: &State) -> Vec<PathBuf> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let design = engine.design();
    let screens = design.schematic.as_ref().map_or(0, |schematic| schematic.screens.len());
    (0..screens).map(DocId::Screen).chain(design.board.is_some().then_some(DocId::Board)).filter_map(|doc| file_of(s, doc)).collect()
}

pub fn unsaved(s: &State) -> Vec<PathBuf> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    engine.modified().iter().filter_map(|&doc| file_of(s, doc)).collect()
}

pub fn written(s: &mut State, files: &[PathBuf]) {
    if s.workspace.tabs.len() < 2 {
        return;
    }
    let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
    s.workspace.written.extend(files.iter().map(|file| canonical(&dir, file)));
}

fn name_of(file: &Path) -> String {
    file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub(super) fn spread(s: &mut State) -> bool {
    let active = s.workspace.active;
    let mut writes: Vec<(usize, String, Vec<PathBuf>)> = Vec::new();
    if !s.workspace.written.is_empty() {
        writes.push((active, s.doc.project.clone(), std::mem::take(&mut s.workspace.written)));
    }
    for (index, tab) in s.workspace.tabs.iter_mut().enumerate() {
        if let Some(parked) = tab.parked.as_deref_mut().filter(|parked| !parked.workspace.written.is_empty()) {
            writes.push((index, parked.doc.project.clone(), std::mem::take(&mut parked.workspace.written)));
        }
    }
    if writes.is_empty() || s.workspace.tabs.len() < 2 {
        return false;
    }
    let holds: Vec<Vec<PathBuf>> = (0..s.workspace.tabs.len()).map(|index| held(s.workspace.tabs[index].parked.as_deref().unwrap_or(s))).collect();
    for (from, by, files) in writes {
        for (index, tab) in s.workspace.tabs.iter_mut().enumerate().filter(|(index, _)| *index != from) {
            for file in files.iter().filter(|file| holds[index].contains(file)) {
                let changed = ChangedElsewhere { file: file.clone(), by: by.clone() };
                if !tab.changed.contains(&changed) {
                    tab.changed.push(changed);
                    tab.quiet = false;
                }
            }
        }
    }
    true
}

pub(super) fn announce(s: &mut State) {
    let active = s.workspace.active;
    if s.workspace.tabs.len() < 2 || s.workspace.tabs[active].announced || !matches!(s.opening, Opening::Ready) {
        return;
    }
    s.workspace.tabs[active].announced = true;
    let mine = held(s);
    let others: Vec<(String, Vec<PathBuf>)> = s.workspace.tabs.iter().filter_map(|tab| tab.parked.as_deref()).map(|parked| (parked.doc.project.clone(), held(parked))).collect();
    let shared: Vec<(String, String)> = others.iter().flat_map(|(project, files)| mine.iter().filter(|file| files.contains(file)).map(move |file| (name_of(file), project.clone()))).collect();
    let Some((file, project)) = shared.first().cloned() else { return };
    let more = if shared.len() > 1 { format!(" and {} more files are", shared.len() - 1) } else { " is".to_owned() };
    s.say(Kind::Info, "Shared with another tab", format!("{file}{more} also open in {project}. When one tab saves a shared file, the other asks whether to reload."));
}

pub fn holds_back_save(s: &mut State) -> bool {
    spread(s);
    let active = s.workspace.active;
    let Some(tab) = s.workspace.tabs.get(active) else { return false };
    if tab.changed.is_empty() {
        return false;
    }
    let mine = unsaved(s);
    if !tab.changed.iter().any(|changed| mine.contains(&changed.file)) {
        return false;
    }
    ask(s);
    true
}

fn listed(names: &[String]) -> String {
    match names {
        [] => "other parts of the project".to_owned(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

const OUTSIDE: &str = "Another program";
const ABOUT: &str = "changed elsewhere";

pub(crate) fn external(s: &mut State, files: &[PathBuf]) -> bool {
    s.workspace.ensure_first();
    let active = s.workspace.active;
    let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
    let Some(tab) = s.workspace.tabs.get_mut(active) else { return false };
    let mut pushed = false;
    for file in files {
        let file = canonical(&dir, file);
        if tab.changed.iter().any(|changed| changed.file == file) {
            continue;
        }
        tab.changed.push(ChangedElsewhere { file, by: OUTSIDE.to_owned() });
        tab.quiet = false;
        pushed = true;
    }
    pushed
}

pub(crate) fn changed(s: &State) -> bool {
    s.workspace.tabs.get(s.workspace.active).is_some_and(|tab| !tab.changed.is_empty())
}

pub(super) fn ask_when_due(s: &mut State) {
    if !s.vcs_working() && !s.workspace.tabs.get(s.workspace.active).is_some_and(|tab| tab.quiet) {
        ask(s);
    }
}

pub(crate) fn reloading_after_git(s: &mut State) {
    let files = s.engine.as_ref().map(|engine| engine.disk_changes()).unwrap_or_default();
    external(s, &files);
    let active = s.workspace.active;
    if let Some(tab) = s.workspace.tabs.get_mut(active) {
        tab.quiet = true;
    }
}

pub(crate) fn forget(s: &mut State) -> Vec<ChangedElsewhere> {
    let active = s.workspace.active;
    s.workspace.tabs.get_mut(active).map(|tab| {
        tab.quiet = false;
        std::mem::take(&mut tab.changed)
    }).unwrap_or_default()
}

pub(crate) fn withdraw(s: &mut State) {
    forget(s);
    confirm::withdraw(s, ABOUT);
}

pub(crate) fn keep(s: &mut State) {
    if let Some(engine) = &s.engine {
        engine.accept_disk_changes();
    }
    withdraw(s);
}

fn save_before_reload(s: &mut State) -> bool {
    let marks = forget(s);
    if crate::embed::on() && let Some(engine) = &s.engine {
        engine.accept_disk_changes();
    }
    let saved = s.save_now() && !s.unsaved_project();
    if !saved {
        let active = s.workspace.active;
        if let Some(tab) = s.workspace.tabs.get_mut(active) {
            tab.changed = marks;
            tab.quiet = true;
        }
    }
    saved
}

pub(crate) fn ask(s: &mut State) {
    let active = s.workspace.active;
    let changed = match s.workspace.tabs.get(active) {
        Some(tab) if !tab.changed.is_empty() && !s.confirm.is_open() && !super::busy(s) && matches!(s.opening, Opening::Ready) => &tab.changed,
        _ => return,
    };
    let mine = unsaved(s);
    let names: Vec<String> = changed.iter().map(|changed| if changed.by == OUTSIDE { format!("{} (changed on disk)", name_of(&changed.file)) } else { format!("{} (saved in {})", name_of(&changed.file), changed.by) }).collect();
    let files: Vec<String> = changed.iter().map(|changed| name_of(&changed.file)).collect();
    let mut tabs: Vec<String> = changed.iter().map(|changed| changed.by.clone()).collect();
    tabs.sort();
    tabs.dedup();
    let (file, by) = (listed(&files), listed(&tabs));
    let outside = changed.iter().any(|changed| changed.by == OUTSIDE);
    let only_outside = changed.iter().all(|changed| changed.by == OUTSIDE);
    let title = match files.as_slice() {
        [one] if outside => format!("{one} changed on disk"),
        [one] => format!("{one} changed in another tab"),
        many if outside => format!("{} files changed on disk", many.len()),
        many => format!("{} files changed in another tab", many.len()),
    };
    let verb = if changed.iter().all(|changed| !changed.file.exists()) { "removed" } else { "saved" };
    let dirty = s.unsaved_work();
    let held = if only_outside { "is open here" } else { "this tab also holds" };
    let overlap = changed.iter().any(|change| mine.contains(&change.file));
    let embedded = crate::embed::on();
    let message = if embedded {
        let asks = if dirty { "Reload asks whether to save your edits first; saving them writes over that change" } else { "Reload opens the saved project" };
        format!("{by} {verb} {file}, which {held}. {asks}. Keep this copy keeps the version here: its next save of {file} writes over that change.")
    } else if dirty && overlap {
        format!("{by} {verb} {file}. You also edited it here. Reload asks before discarding your edits. To keep both versions, keep editing and save a copy.")
    } else if dirty {
        let work: Vec<String> = mine.iter().map(|file| name_of(file)).collect();
        format!("{by} {verb} {file}, which {held}. This tab has unsaved changes to {}. Reload asks whether to save them before opening the project from disk.", listed(&work))
    } else {
        format!("{by} {verb} {file}, which {held}. Reload opens the saved project. You can keep editing and review the disk change from the project menu.")
    };
    let stay = if embedded { (Reply::No, "Keep this copy") } else { (Reply::Cancel, "Keep editing") };
    let mut buttons = vec![(Reply::Yes, "Reload"), stay];
    let replace = s.engine.as_ref().filter(|_| !embedded && !outside && overlap).map(|engine| {
        buttons.push((Reply::Ok, "Replace shared files"));
        let files: Vec<_> = changed.iter().filter(|change| mine.contains(&change.file)).map(|change| change.file.clone()).collect();
        engine.allow_shared_file_replacement(&files)
    });
    let dialog = Dialog::new(&title, &message, move |s: &mut State, answer| {
        if answer.reply == Reply::No {
            keep(s);
            return;
        }
        let active = s.workspace.active;
        if let Some(tab) = s.workspace.tabs.get_mut(active) {
            tab.quiet = true;
        }
        if answer.reply == Reply::Ok && let Some(replace) = replace {
            replace();
            forget(s);
            s.save_now();
            return;
        }
        if answer.reply != Reply::Yes {
            return;
        }
        s.before_dropping_the_project("reloading", save_before_reload, |s| {
            s.keep_view = Some(s.ui.view);
            forget(s);
            reload(s);
        });
    })
    .about(ABOUT)
    .icon(Icon::Warning)
    .extra(&names.join("\n"))
    .buttons(&buttons, Some(if dirty { stay.0 } else { Reply::Yes }));
    let dialog = if buttons.len() == 3 { dialog.destructive(Reply::Ok) } else { dialog };
    confirm::show(s, dialog);
}

fn reload(s: &mut State) {
    if crate::embed::reload(s) {
        return;
    }
    let Some(file) = opened_file(s) else { return };
    let title = tabs(s).get(s.workspace.active).map(|tab| tab.title.clone()).unwrap_or_default();
    crate::project_manager::demo::reopen(s, file, move |s, file| {
        crate::project_manager::open_in_place(s, file, true);
        s.say(Kind::Info, "Reloaded", format!("{title} now holds the files as they are on disk."));
    });
}
