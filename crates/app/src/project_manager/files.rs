// Port of KiCad 10.0.8 kicad/project_tree_pane.cpp and kicad/project_tree_item.cpp.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use kelvin_engine::project::tree::{FileKind, TreeItem, in_git_repository, list_dir, project_tree};
use rune::Mods;

use super::tree_ops;
use crate::shell::keymap::Action;
use crate::shell::palette::menu::{Menu, Pick, Row as MenuItem};
use crate::shell::State;
use crate::vcs::{MenuAction, MenuRow, Mark, Section, tree_entry};
use crate::shell::feedback::Kind;

pub struct Row {
    pub item: TreeItem,
    pub depth: usize,
    pub open: bool,
}

pub struct Files {
    pub project: PathBuf,
    pub root: String,
    pub exists: bool,
    show_all_schematics: bool,
    open: HashSet<PathBuf>,
    pub rows: Vec<Row>,
    pub selected: Vec<PathBuf>,
    anchor: Option<PathBuf>,
    watched_at: f64,
    watched: u64,
}

const WATCH_INTERVAL: f64 = 1.0;

impl Files {
    pub fn load(project: &Path) -> Files {
        let project = std::path::absolute(project).unwrap_or_else(|_| project.to_path_buf());
        let show_all_schematics = in_git_repository(&project);
        let mut files = Files {
            project,
            root: String::new(),
            exists: false,
            show_all_schematics,
            open: HashSet::new(),
            rows: Vec::new(),
            selected: Vec::new(),
            anchor: None,
            watched_at: f64::NEG_INFINITY,
            watched: 0,
        };
        files.refresh();
        files.watched = files.signature();
        files
    }

    pub fn monitors_changes(&self) -> bool {
        !(cfg!(windows) && self.project.to_string_lossy().starts_with("\\\\"))
    }

    pub fn watcher_info(&self) -> Option<&'static str> {
        cfg!(windows).then(|| if self.monitors_changes() { "Local path: monitoring folder changes" } else { "Network path: not monitoring folder changes" })
    }

    fn signature(&self) -> u64 {
        let directories = self.project.parent().into_iter().chain(self.open.iter().map(PathBuf::as_path));
        let mut total = 0u64;
        for directory in directories {
            for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.to_string_lossy().contains(".history") {
                    continue;
                }
                let metadata = entry.metadata().ok();
                let mut hasher = DefaultHasher::new();
                (&path, metadata.as_ref().map(|m| (m.len(), m.modified().ok()))).hash(&mut hasher);
                total ^= hasher.finish();
            }
        }
        total
    }

    pub fn changed(&mut self, now: f64) -> bool {
        if !self.monitors_changes() || now - self.watched_at < WATCH_INTERVAL {
            return false;
        }
        self.watched_at = now;
        let signature = self.signature();
        if signature == self.watched {
            return false;
        }
        self.watched = signature;
        self.refresh();
        true
    }

    pub fn refresh(&mut self) {
        let tree = project_tree(&self.project, self.show_all_schematics);
        self.root = tree.root;
        self.exists = tree.exists;
        self.open.retain(|dir| dir.is_dir());
        self.rows.clear();
        self.push(tree.items, 0);
        let rows = &self.rows;
        self.selected.retain(|path| rows.iter().any(|row| row.item.path == *path));
    }

    pub fn is_selected(&self, path: &Path) -> bool {
        self.selected.iter().any(|selected| selected == path)
    }

    fn select(&mut self, path: &Path, mods: Mods) {
        if mods.cmd || mods.ctrl {
            match self.selected.iter().position(|selected| selected == path) {
                Some(at) => {
                    self.selected.remove(at);
                }
                None => self.selected.push(path.to_path_buf()),
            }
            self.anchor = Some(path.to_path_buf());
        } else if mods.shift {
            let at = |wanted: &Path| self.rows.iter().position(|row| row.item.path == wanted);
            let from = self.anchor.as_deref().and_then(at).or_else(|| at(path)).unwrap_or(0);
            let to = at(path).unwrap_or(from);
            self.selected = self.rows[from.min(to)..=from.max(to)].iter().map(|row| row.item.path.clone()).collect();
        } else {
            self.selected = vec![path.to_path_buf()];
            self.anchor = Some(path.to_path_buf());
        }
    }

    fn push(&mut self, items: Vec<TreeItem>, depth: usize) {
        for item in items {
            let open = item.kind == FileKind::Directory && self.open.contains(&item.path);
            let children = open.then(|| list_dir(&item.path, &self.project, self.show_all_schematics));
            self.rows.push(Row { item, depth, open });
            if let Some(children) = children {
                self.push(children, depth + 1);
            }
        }
    }

    pub fn toggle(&mut self, dir: &Path) {
        if !self.open.remove(dir) {
            self.open.insert(dir.to_path_buf());
        }
        self.refresh();
    }
}

pub fn open_in_system(target: &std::ffi::OsStr) -> bool {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(target).spawn().is_ok()
}

pub fn launch(path: &Path) {
    if rune::is_headless() || cfg!(test) {
        return;
    }
    open_in_system(path.as_os_str());
}

pub const NEW_DRAWING_SHEET_FLAG: &str = "--new-drawing-sheet";

pub fn drawing_sheet_editor_command(path: Option<&Path>) -> Option<(PathBuf, Vec<std::ffi::OsString>)> {
    let argument = path.map_or_else(|| NEW_DRAWING_SHEET_FLAG.into(), |path| path.as_os_str().to_owned());
    Some((std::env::current_exe().ok()?, vec![argument]))
}

pub fn drawing_sheet_to_edit(s: &State) -> Option<PathBuf> {
    let chosen = s.manager.files.as_ref().and_then(|files| files.selected.iter().rev().find(|path| path.extension().is_some_and(|extension| extension == "kicad_wks")));
    let of_project = || {
        let project = s.engine.as_ref().and_then(|engine| engine.project.as_ref())?;
        let on_disk = |link: String, path: &Option<PathBuf>| path.clone().filter(|_| !link.starts_with(kelvin_engine::project::EMBED_PREFIX));
        on_disk(project.file.schematic_drawing_sheet_file(), &project.schematic_drawing_sheet_file).or_else(|| on_disk(project.file.board_drawing_sheet_file(), &project.board_drawing_sheet_file))
    };
    chosen.cloned().or_else(of_project).filter(|path| path.is_file())
}

pub fn edit_drawing_sheet(s: &mut State) {
    let path = drawing_sheet_to_edit(s);
    if let Err(error) = start_drawing_sheet_editor(path.as_deref()) {
        s.say(Kind::Refusal { near: None }, "Drawing Sheet Editor", format!("Could not start the drawing sheet editor: {error}"));
    }
}

fn start_drawing_sheet_editor(path: Option<&Path>) -> std::io::Result<()> {
    if rune::is_headless() || cfg!(test) {
        return Ok(());
    }
    match drawing_sheet_editor_command(path) {
        Some((program, arguments)) => kelvin_engine::command_line::without_a_window(&mut std::process::Command::new(program)).args(arguments).spawn().map(|_| ()),
        None => Ok(()),
    }
}

pub fn press(s: &mut State, path: &Path, mods: Mods) {
    let Some(files) = s.manager.files.as_mut() else { return };
    files.select(path, mods);
    if !(mods.cmd || mods.ctrl || mods.shift) {
        activate(s, path);
    }
}

pub fn activate(s: &mut State, path: &Path) {
    let Some(files) = s.manager.files.as_ref() else { return };
    let Some(row) = files.rows.iter().find(|r| r.item.path == path) else { return };
    let path = row.item.path.clone();
    let kind = row.item.kind;
    let own = ["kicad_sch", "sch", "kicad_pcb", "brd"].iter().any(|ext| path == files.project.with_extension(ext));
    match kind {
        FileKind::Directory => {
            if let Some(files) = s.manager.files.as_mut() {
                files.toggle(&path);
            }
        }
        FileKind::JsonProject | FileKind::LegacyProject => super::open(s, &path, false),
        FileKind::SexprSchematic | FileKind::LegacySchematic if own => show(s, Action::ViewSchematic),
        FileKind::SexprPcb | FileKind::LegacyPcb if own => show(s, Action::ViewBoard),
        FileKind::SexprSchematic | FileKind::SexprPcb => match sheet_of(s, &path) {
            Some(sheet) => {
                show(s, Action::ViewSchematic);
                s.go_to_sheet(sheet);
            }
            None => super::open(s, &path, false),
        },
        FileKind::JobsetFile => {
            super::jobset::open(s, &path);
            s.manager.shown = true;
        }
        _ if s.refused_view_only("External editor not opened") => {}
        FileKind::DrawingSheet => {
            if let Err(error) = start_drawing_sheet_editor(Some(&path)) {
                s.say(Kind::Refusal { near: None }, "Drawing Sheet Editor", format!("Could not start the drawing sheet editor: {error}"));
            }
        }
        _ if crate::multiboard::is_document(&path) => s.multi_board_open_file(&path),
        _ => launch(&path),
    }
}

fn sheet_of(s: &State, path: &Path) -> Option<usize> {
    s.sheets.as_ref()?.facts.iter().position(|sheet| kelvin_engine::same_file_on_disk(&sheet.file, path))
}

fn show(s: &mut State, view: Action) {
    s.manager.shown = false;
    s.run(view);
}

fn in_repository(s: &State, project: &Path, path: &Path) -> PathBuf {
    let prefix = s.vcs.info.as_ref().map_or("", |info| info.prefix.as_str());
    let below = path.strip_prefix(project.parent().unwrap_or(Path::new(""))).unwrap_or(path);
    PathBuf::from(format!("{prefix}{}", below.to_string_lossy().replace('\\', "/")))
}

pub fn mark(s: &State, project: &Path, path: &Path) -> Option<Mark> {
    tree_entry(s, &in_repository(s, project, path)).0
}

#[derive(Clone, Debug, PartialEq)]
pub enum TreePick {
    SwitchProject(PathBuf),
    OpenDirectory(Vec<PathBuf>),
    NewDirectory(PathBuf),
    EditText(Vec<PathBuf>),
    RunJobs(PathBuf),
    Rename(PathBuf),
    Delete(Vec<PathBuf>),
    Vcs(MenuAction),
}

fn item(label: &str, help: &'static str, enabled: bool, pick: TreePick) -> MenuItem {
    MenuItem::Item { label: label.to_owned(), keys: Vec::new(), pick: Pick::Tree(pick), disabled: (!enabled).then_some(help), checked: None }
}

fn group(action: &MenuAction) -> u8 {
    match action {
        MenuAction::CommitFile(_) => 1,
        MenuAction::SwitchTo(_) | MenuAction::SwitchOther => 2,
        MenuAction::ToggleIntegration => 3,
        _ => 0,
    }
}

fn vcs_items(rows: Vec<MenuRow>) -> Vec<MenuItem> {
    let mut items = Vec::new();
    let mut last = 0;
    for row in rows {
        if group(&row.action) != last {
            items.push(MenuItem::Separator);
            last = group(&row.action);
        }
        let entry = item(&row.label, row.help, row.enabled, TreePick::Vcs(row.action.clone()));
        match (&row.action, items.last_mut()) {
            (MenuAction::SwitchTo(_) | MenuAction::SwitchOther, Some(MenuItem::Submenu { rows, .. })) => rows.push(entry),
            (MenuAction::SwitchTo(_) | MenuAction::SwitchOther, _) => items.push(MenuItem::Submenu { title: "Switch to Branch", rows: vec![entry] }),
            _ => items.push(entry),
        }
    }
    items
}

pub fn context_menu(s: &mut State, path: &Path, at: [f32; 2]) {
    let writable = !s.view_only();
    let Some(files) = s.manager.files.as_mut() else { return };
    if !files.is_selected(path) {
        files.select(path, Mods::default());
    }
    let selection: Vec<(PathBuf, FileKind)> = files.rows.iter().filter(|row| files.is_selected(&row.item.path)).map(|row| (row.item.path.clone(), row.item.kind)).collect();
    if selection.is_empty() {
        return;
    }
    let many = selection.len() > 1;
    let paths: Vec<PathBuf> = selection.iter().map(|(path, _)| path.clone()).collect();
    let allowed = tree_ops::allowed(&selection, &files.project);
    let mut rows = Vec::new();
    if allowed.switch_to_project {
        rows.push(item("Switch to this Project", "Close all editors, and switch to the selected project", true, TreePick::SwitchProject(paths[0].clone())));
        rows.push(MenuItem::Separator);
    }
    if writable && allowed.create_new_directory {
        rows.push(item("New Folder\u{2026}", "Create a New Folder", true, TreePick::NewDirectory(paths[0].clone())));
    }
    if allowed.open_directory {
        let manager = if cfg!(target_os = "macos") { "Finder" } else { "File Explorer" };
        let label = if many { format!("Open Folders in {manager}") } else { format!("Open Folder in {manager}") };
        rows.push(item(&label, "Opens the folder in the default file manager", true, TreePick::OpenDirectory(paths.clone())));
    }
    if writable && allowed.edit {
        rows.push(item("Edit in a Text Editor", "Open the file in a Text Editor", true, TreePick::EditText(paths.clone())));
    }
    if writable && allowed.run_jobs && !many {
        rows.push(item("Run Jobs", "Run the jobs of the jobset file", true, TreePick::RunJobs(paths[0].clone())));
    }
    let rename = writable && allowed.rename && !many;
    if rename {
        rows.push(item("Rename File...", "Rename file", true, TreePick::Rename(paths[0].clone())));
    }
    if writable && allowed.delete {
        if allowed.switch_to_project || allowed.create_new_directory || allowed.open_directory || allowed.edit || rename {
            rows.push(MenuItem::Separator);
        }
        let label = if cfg!(target_os = "windows") { "Delete" } else { "Move to Trash" };
        rows.push(item(label, "Delete the file and its content", true, TreePick::Delete(paths.clone())));
    }
    let project = files.project.clone();
    let (_, vcs) = tree_entry(s, &in_repository(s, &project, &paths[0]));
    if !vcs.is_empty() {
        rows.push(MenuItem::Submenu { title: "Version Control", rows: vcs_items(vcs) });
    }
    s.palette.menu = (!rows.is_empty()).then_some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
}

pub fn pick(s: &mut State, choice: &TreePick) {
    match choice {
        TreePick::SwitchProject(path) => super::open(s, path, false),
        TreePick::OpenDirectory(paths) => paths.iter().for_each(|path| launch(path)),
        TreePick::NewDirectory(path) => tree_ops::ask_new_directory(s, path),
        TreePick::EditText(paths) => tree_ops::edit_in_text_editor(s, paths),
        TreePick::RunJobs(path) => super::jobs::run(s, path),
        TreePick::Rename(path) => tree_ops::ask_rename(s, path),
        TreePick::Delete(paths) => paths.iter().for_each(|path| tree_ops::delete(s, path)),
        TreePick::Vcs(action) => {
            s.manager.shown = false;
            s.vcs_open_section(Section::Changes);
            crate::vcs::run_menu(s, action.clone());
        }
    }
}
