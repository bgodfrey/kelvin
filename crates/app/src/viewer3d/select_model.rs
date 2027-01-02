// Port of KiCad 10.0.8 3d-viewer/dialogs/dialog_select_3d_model.cpp (DIALOG_SELECT_3DMODEL: the file tree with its filter list, the Available paths choice, Configure Paths, the preview of the selected file, TransferDataFromWindow) in Kelvin's look.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kelvin_engine::pcb::footprint::Model3d;
use rune::{Color, Cursor, El, GrowthSpec, Key, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, Select, SelectAppearance, glyphs};

use super::models_panel::Browse;
use super::preview;
use crate::shell::State;
use crate::shell::chrome::{Cut, group_label};
use crate::shell::dialog_shell::{self, Body, Footer, Primary, Spec, Width};
use crate::theme::{kit, radius, space, text as ty};

pub const TITLE: &str = "Select 3D Model";
const WIDTH: f32 = 940.0;
const HEIGHT: f32 = 640.0;
const TREE_W: f32 = 380.0;
const ROW_H: f32 = 26.0;
const PREVIEW_H: f32 = 340.0;

pub const FILTERS: [(&str, &[&str]); 5] = [
    ("All supported files (*.wrl;*.wrz;*.stp;*.step;*.stpz;*.igs;*.iges)", &["wrl", "wrz", "stp", "step", "stpz", "igs", "iges"]),
    ("All Files (*.*)", &[]),
    ("STEP (*.stp;*.step;*.stpz)", &["stp", "step", "stpz"]),
    ("IGES (*.igs;*.iges)", &["igs", "iges"]),
    ("VRML 1.0/2.0 (*.wrl;*.wrz)", &["wrl", "wrz"]),
];

pub struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub directory: bool,
}

pub struct SelectModel {
    pub(crate) kit: Kit,
    pub(super) browse: Browse,
    pub root: PathBuf,
    pub expanded: BTreeSet<PathBuf>,
    pub selected: Option<PathBuf>,
    pub filter: usize,
    pub rows: Vec<TreeRow>,
    pub(super) embed: bool,
    filter_open: bool,
    directories_open: bool,
    reveal: bool,
}

fn accepts(filter: usize, name: &str) -> bool {
    let extensions = FILTERS[filter].1;
    let lower = name.to_lowercase();
    extensions.is_empty() || extensions.iter().any(|extension| lower.ends_with(&format!(".{extension}")))
}

fn listed(directory: &Path, filter: usize) -> (Vec<(String, PathBuf)>, Vec<(String, PathBuf)>) {
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            folders.push((name, path));
        } else if accepts(filter, &name) {
            files.push((name, path));
        }
    }
    let by_name = |a: &(String, PathBuf), b: &(String, PathBuf)| a.0.to_lowercase().cmp(&b.0.to_lowercase());
    folders.sort_by(by_name);
    files.sort_by(by_name);
    (folders, files)
}

impl SelectModel {
    pub fn rebuild(&mut self) {
        let mut rows = Vec::new();
        self.collect(&self.root.clone(), 0, &mut rows);
        self.rows = rows;
    }

    fn collect(&self, directory: &Path, depth: usize, rows: &mut Vec<TreeRow>) {
        let (folders, files) = listed(directory, self.filter);
        for (name, path) in folders {
            let open = self.expanded.contains(&path);
            rows.push(TreeRow { path: path.clone(), name, depth, directory: true });
            if open {
                self.collect(&path, depth + 1, rows);
            }
        }
        rows.extend(files.into_iter().map(|(name, path)| TreeRow { path, name, depth, directory: false }));
    }

    pub fn preview_key(&self) -> Option<String> {
        self.selected.as_ref().map(|path| format!("select-model:{}", path.display()))
    }
}

fn dialog(s: &mut State) -> &mut SelectModel {
    s.viewer3d.models_panel.as_mut().and_then(|panel| panel.select.as_mut()).expect("the Select 3D Model dialog is open")
}

fn shown(s: &State) -> Option<&SelectModel> {
    s.viewer3d.models_panel.as_ref()?.select.as_deref()
}

impl State {
    pub(super) fn open_select_model(&mut self, browse: Browse, directory: &str) {
        let start = Some(PathBuf::from(directory)).filter(|path| path.is_dir()).or_else(|| self.available_model_directories().first().map(PathBuf::from).filter(|path| path.is_dir())).or_else(|| std::env::current_dir().ok()).unwrap_or_default();
        let mut select = SelectModel { kit: kit(&self.theme.c), browse, root: start, expanded: BTreeSet::new(), selected: None, filter: 0, embed: false, rows: Vec::new(), filter_open: false, directories_open: false, reveal: false };
        select.rebuild();
        if let Some(panel) = self.viewer3d.models_panel.as_mut() {
            panel.select = Some(Box::new(select));
        }
    }

    pub fn reveal_select_model(&mut self, tx: &mut rune::Tx) {
        let Some(select) = self.viewer3d.models_panel.as_mut().and_then(|panel| panel.select.as_mut()) else { return };
        if !std::mem::take(&mut select.reveal) {
            return;
        }
        if let Some(path) = select.selected.as_ref() {
            tx.scroll_into_view(format!("select-model-{}", path.display()));
        }
    }

    pub fn select_model_close(&mut self) {
        if let Some(panel) = self.viewer3d.models_panel.as_mut() {
            panel.select = None;
        }
    }

    pub fn select_model_root(&mut self, root: PathBuf) {
        let select = dialog(self);
        select.root = root;
        select.selected = None;
        select.directories_open = false;
        select.rebuild();
    }

    pub fn select_model_up(&mut self) {
        let select = dialog(self);
        if let Some(parent) = select.root.parent().map(Path::to_path_buf) {
            select.selected = None;
            select.root = parent;
            select.rebuild();
        }
    }

    pub fn select_model_press(&mut self, path: &Path) {
        let select = dialog(self);
        let Some(row) = select.rows.iter().find(|row| row.path == path) else { return };
        if row.directory {
            if !select.expanded.remove(path) {
                select.expanded.insert(path.to_path_buf());
            }
            select.selected = None;
            select.rebuild();
        } else {
            select.selected = Some(path.to_path_buf());
        }
    }

    pub fn select_model_filter(&mut self, label: &str) {
        let select = dialog(self);
        select.filter_open = false;
        if let Some(at) = FILTERS.iter().position(|(name, _)| *name == label) {
            select.filter = at;
            select.selected = select.selected.take().filter(|path| path.file_name().is_some_and(|name| accepts(at, &name.to_string_lossy())));
            select.rebuild();
        }
    }

    pub fn select_model_step(&mut self, down: bool) {
        let select = dialog(self);
        let files: Vec<&TreeRow> = select.rows.iter().filter(|row| !row.directory).collect();
        let at = select.selected.as_ref().and_then(|selected| files.iter().position(|row| &row.path == selected));
        let next = match (at, down) {
            (Some(at), true) => at + 1,
            (Some(at), false) => at.wrapping_sub(1),
            (None, _) => 0,
        };
        if let Some(row) = files.get(next) {
            select.selected = Some(row.path.clone());
            select.reveal = true;
        }
    }

    pub fn select_model_embed(&mut self) {
        let select = dialog(self);
        select.embed = !select.embed;
    }

    pub fn select_model_ok(&mut self) {
        let Some(panel) = self.viewer3d.models_panel.as_mut() else { return };
        let Some(select) = panel.select.take() else { return };
        let Some(path) = select.selected else { return };
        if let Some(parent) = path.parent() {
            panel.directory = parent.to_string_lossy().into_owned();
        }
        let shortened = if select.embed {
            let name = crate::embedded_files::file_name(&path);
            panel.embeds.push(path);
            format!("kicad-embed://{name}")
        } else {
            self.shorten_model_path(&path.to_string_lossy())
        };
        self.footprint_models_chosen(select.browse, &shortened);
    }

    pub(super) fn select_model_preview_model(&self) -> Option<(String, Model3d)> {
        let select = shown(self)?;
        let key = select.preview_key()?;
        let filename = select.selected.as_ref()?.to_string_lossy().into_owned();
        Some((key, Model3d { filename, offset: [0.0; 3], scale: [1.0; 3], rotation: [0.0; 3], opacity: 1.0, show: true }))
    }
}

fn line_key(s: &State, index: usize) -> Cow<'_, str> {
    shown(s).and_then(|select| select.rows.get(index)).map_or(Cow::Borrowed(""), |row| Cow::Owned(format!("select-model-{}", row.path.display())))
}

fn line(s: &State, index: usize) -> El {
    let c = &s.theme.c;
    let Some(select) = shown(s) else { return el() };
    let Some(entry) = select.rows.get(index) else { return el() };
    let on = select.selected.as_ref() == Some(&entry.path);
    let open = entry.directory && select.expanded.contains(&entry.path);
    let chevron = if entry.directory { icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CARET_RIGHT }, 12.0).color(c.ink_muted) } else { el().size(12.0, 12.0) };
    let glyph = if entry.directory { if open { &glyphs::FOLDER_OPEN } else { &glyphs::FOLDER } } else { &glyphs::FILE };
    let (pick, activate) = (entry.path.clone(), entry.path.clone());
    let directory = entry.directory;
    row().h(ROW_H)
        .pl(8.0 + entry.depth as f32 * 16.0)
        .pr(8.0)
        .gap(6.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .role("treeitem")
        .label(entry.name.clone())
        .on_press(move |s: &mut State| s.select_model_press(&pick))
        .on_double_press(move |s: &mut State| {
            if !directory {
                s.select_model_press(&activate);
                s.select_model_ok();
            }
        })
        .child(chevron)
        .child(icon(glyph, 14.0).color(c.ink_muted))
        .child(Cut::Middle.text(entry.name.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).min_w(0.0).grow(1.0))
}

fn tree(s: &State, select: &SelectModel) -> El {
    let c = &s.theme.c;
    let rows = col().key("select-model-rows").growth(GrowthSpec::default()).virtual_rows(select.rows.len(), ROW_H, line_key, line);
    let empty = select.rows.is_empty().then(|| col().px(12.0).py(4.0).child(text("This folder holds no 3D model file.").font(ty::LABEL).color(c.ink_muted).wrap()));
    let up = Button::new("Parent folder").variant(ButtonVariant::Neutral).disabled(select.root.parent().is_none()).on_press(|s: &mut State| s.select_model_up()).build(&select.kit).key("select-model-up");
    let head = row().px(8.0).py(6.0).gap(8.0).items_center().child(up).child(Cut::Head.text(select.root.display().to_string()).font(ty::LABEL).color(c.ink).min_w(0.0).shrink());
    col().grow(1.0)
        .min_h(0.0)
        .child(group_label(c, "Files"))
        .child(head)
        .child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0).px(4.0)).child(rows).children(empty))
}

fn picture(s: &State, select: &SelectModel) -> El {
    let c = &s.theme.c;
    let preview3d = &s.viewer3d.preview;
    let key = select.preview_key();
    let shows = key.as_deref().is_some_and(|key| preview3d.lib_id == key && preview3d.built.is_some());
    let note = (!shows).then(|| {
        let words = match (&preview3d.failed, key.is_some()) {
            (Some(message), true) => message.clone(),
            (None, true) => "Building the 3D view".to_owned(),
            _ => "Select a file to see it in 3D".to_owned(),
        };
        text(words).font(ty::LABEL).color(c.ink_muted).wrap()
    });
    let well = el().key("select-model-preview").h(PREVIEW_H).radius(radius::ROW).fill(c.well).clip_rounded(radius::ROW).center().children(shows.then(preview::slot)).children(note);
    let name = select.selected.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
    col().grow(1.0).min_w(0.0).px(16.0).py(12.0).gap(10.0).child(well).children(name.map(|name| text(name).font(ty::LABEL_STRONG).color(c.ink).wrap()))
}

pub fn view(s: &State, window: [f32; 2]) -> Option<El> {
    let select = shown(s)?;
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let labels: Vec<&str> = FILTERS.iter().map(|(name, _)| *name).collect();
    let filter = Select::new("select-model-filter", &labels)
        .appearance(SelectAppearance::Field)
        .width(TREE_W - 16.0)
        .current(Some(labels[select.filter]))
        .label("File filter")
        .open(select.filter_open)
        .on_toggle(|s: &mut State| dialog(s).filter_open = !dialog(s).filter_open)
        .on_close(|s: &mut State| dialog(s).filter_open = false)
        .on_choose(|s: &mut State, chosen, _| s.select_model_filter(chosen))
        .build(&select.kit, &mut layer);
    let directories = s.available_model_directories();
    let names: Vec<&str> = directories.iter().map(String::as_str).collect();
    let current = names.iter().copied().find(|name| Path::new(name) == select.root);
    let paths = Select::new("select-model-directories", &names)
        .appearance(SelectAppearance::Field)
        .width(440.0)
        .paths()
        .current(current)
        .label("Available paths")
        .open(select.directories_open)
        .on_toggle(|s: &mut State| dialog(s).directories_open = !dialog(s).directories_open)
        .on_close(|s: &mut State| dialog(s).directories_open = false)
        .on_choose(|s: &mut State, chosen, _| s.select_model_root(PathBuf::from(chosen)))
        .build(&select.kit, &mut layer);
    let paths_line = row()
        .px(16.0)
        .gap(8.0)
        .items_center()
        .child(text("Available paths").font(ty::LABEL).color(c.ink))
        .child(paths)
        .child(Button::new("Configure Paths…").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.open_configure_paths()).build(&select.kit).key("select-model-configure-paths"));
    let embed = row()
        .px(16.0)
        .pb(8.0)
        .gap(12.0)
        .items_center()
        .child(Checkbox::new(select.embed).on_toggle(|s: &mut State| s.select_model_embed()).build(&select.kit).key("select-model-embed").label("Embed model"))
        .child(text("Embed model").font(ty::LABEL).color(c.ink));
    let content = col()
        .w_full()
        .h_full()
        .py(8.0)
        .gap(8.0)
        .child(row().grow(1.0).min_h(0.0).child(col().w(TREE_W).shrink().border_sides([0.0, 0.0, 0.0, 0.5], c.rule).child(tree(s, select)).child(col().px(8.0).py(6.0).child(filter))).child(picture(s, select)))
        .child(paths_line)
        .child(embed);
    let spec = Spec {
        key: "select-model",
        scrim: "select-model-scrim",
        content: "select-model-content",
        width: Width::Fixed(WIDTH),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::select_model_close)
    };
    let primary = if select.selected.is_some() {
        Primary::Ready { key: "select-model-ok".to_owned(), label: "Use this model".to_owned(), press: State::select_model_ok }
    } else {
        Primary::Blocked { key: "select-model-ok".to_owned(), label: "Use this model".to_owned(), reason: "Select a model file.".to_owned() }
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: Some(("Cancel", State::select_model_close)),
        primary,
    };
    Some(dialog_shell::dialog(s, window, spec, Body::Fill(content), footer).children(layer).on_key(|s: &mut State, ev, tx| {
        let handled = match ev.key {
            Key::Down | Key::Up => {
                s.select_model_step(ev.key == Key::Down);
                true
            }
            Key::Enter if shown(s).is_some_and(|select| select.selected.is_some()) => {
                s.select_model_ok();
                true
            }
            _ => false,
        };
        if handled {
            tx.instant();
        }
        handled
    }))
}

pub fn scene(s: &mut State) {
    let stock = s.available_model_directories().into_iter().find(|directory| Path::new(directory).join("Resistor_THT.3dshapes").is_dir()).unwrap_or_default();
    s.open_select_model(Browse::Add, &stock);
    let select = dialog(s);
    select.expanded.insert(select.root.join("Resistor_THT.3dshapes"));
    select.rebuild();
    select.selected = select.rows.iter().find(|row| !row.directory && row.depth > 0).map(|row| row.path.clone());
    select.reveal = true;
}
