// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_frame.cpp: the multi-board editors, the system
// schematic and the 3D assembly, as one window of the app.

mod assembly;
mod assembly_view;
mod changes;
mod connect;
mod diagram;
mod document;
mod form;
mod pins;
pub mod scene;
pub mod scenes;
mod system;
mod system_view;
mod view;

use std::path::{Path, PathBuf};

use kelvin_api::multiboard::UnsavedMultiBoard;
use kelvin_engine::multiboard::assembly::Assembly;
use kelvin_engine::multiboard::schematic::Schematic;
use kelvin_engine::same_file::same_file_on_disk;
use rune::{Chord, FileDialogOptions, Key, KeyEvent, Tx};

use crate::shell::State;
use crate::shell::confirm::{Reply, unsaved_changes};
use crate::shell::feedback::Kind;
use document::{Document, Model, OnDisk};

pub use view::view;

pub use scene::MULTIBOARD_MARK;

pub const TITLE: &str = "Multi-board system";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    System,
    Assembly,
}

#[derive(Default)]
pub struct MultiBoard {
    page: Page,
    system: system::System,
    assembly: assembly::AssemblyPage,
    form: form::Form,
    connect: Option<connect::Connect>,
    note: Option<(String, bool)>,
    conflict_told: bool,
}

impl MultiBoard {
    pub(super) fn modified(&self) -> bool {
        self.system.doc.as_ref().is_some_and(Document::modified) || self.assembly.doc.as_ref().is_some_and(Document::modified)
    }

    fn say(&mut self, words: impl Into<String>, error: bool) {
        self.note = Some((words.into(), error));
    }

    fn file(&self) -> Option<&Path> {
        match self.page {
            Page::System => self.system.doc.as_ref().map(|doc| doc.file.as_path()),
            Page::Assembly => self.assembly.doc.as_ref().map(|doc| doc.file.as_path()),
        }
    }
}

pub(crate) fn is_document(path: &Path) -> bool {
    kelvin_engine::backplane::compatible() && path.extension().is_some_and(|extension| extension == Schematic::EXTENSION || extension == Assembly::EXTENSION)
}

fn open_window(s: &mut State) -> &mut MultiBoard {
    s.multiboard.get_or_insert_default()
}

fn documents_in(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut found: Vec<PathBuf> = entries.filter(|path| path.extension().is_some_and(|known| known == extension)).collect();
    found.sort();
    found
}

impl State {
    pub(crate) fn open_multi_board(&mut self) {
        let fresh = self.multiboard.is_none();
        open_window(self);
        if !fresh {
            return;
        }
        let folder = self.multi_board_folder().unwrap_or_default();
        for extension in [Schematic::EXTENSION, Assembly::EXTENSION] {
            if let [only] = documents_in(&folder, extension).as_slice()
                && self.multiboard.as_ref().is_some_and(|open| open.file().is_none())
            {
                self.multi_board_load(&only.clone());
            }
        }
    }

    pub(crate) fn close_multi_board(&mut self) {
        self.multi_board_before_losing("closing", |s| s.multiboard = None);
    }

    fn multi_board_before_losing(&mut self, doing: &str, then: impl FnOnce(&mut State) + 'static) {
        let Some(open) = self.multiboard.as_ref().filter(|open| open.modified()) else { return then(self) };
        let names = [open.system.doc.as_ref().filter(|doc| doc.modified()).map(Document::name), open.assembly.doc.as_ref().filter(|doc| doc.modified()).map(Document::name)];
        let names: Vec<String> = names.into_iter().flatten().collect();
        unsaved_changes(self, &format!("Save changes to \"{}\" before {doing}?", names.join("\" and \"")), false, move |s, reply, _| match reply {
            Reply::Yes if s.multi_board_save_all() => then(s),
            Reply::No => then(s),
            _ => {}
        });
    }

    pub(crate) fn multi_board_open_file(&mut self, path: &Path) {
        let path = path.to_path_buf();
        let kind = path.extension().is_some_and(|extension| extension == Schematic::EXTENSION);
        let open = open_window(self);
        let shown = if kind { open.system.doc.as_ref().map(|doc| &doc.file) } else { open.assembly.doc.as_ref().map(|doc| &doc.file) };
        if shown.is_some_and(|shown| same_file_on_disk(shown, &path)) {
            open.page = if kind { Page::System } else { Page::Assembly };
            return;
        }
        self.multi_board_before_losing("opening another one", move |s| {
            if let Some(open) = s.multiboard.as_mut() {
                **open = MultiBoard::default();
            }
            s.multi_board_load(&path);
        });
    }

    fn multi_board_load(&mut self, path: &Path) {
        let is_system = path.extension().is_some_and(|extension| extension == Schematic::EXTENSION);
        let failed = if is_system { self.system_load(path) } else { self.assembly_load(path) }.err();
        let open = open_window(self);
        open.page = if is_system { Page::System } else { Page::Assembly };
        if let Some(error) = failed {
            open.say(error, true);
        }
    }

    fn system_load(&mut self, path: &Path) -> Result<(), String> {
        let doc = Document::<Schematic>::open(path.to_path_buf())?;
        self.system_show(doc);
        Ok(())
    }

    fn assembly_load(&mut self, path: &Path) -> Result<(), String> {
        let doc = Document::<Assembly>::open(path.to_path_buf())?;
        self.assembly_show(doc);
        Ok(())
    }

    fn multi_board_show_page(&mut self, page: Page) {
        let open = open_window(self);
        open.page = page;
        let linked = match page {
            Page::System if open.system.doc.is_none() => open.assembly.doc.as_ref().map(|doc| &doc.model).filter(|model| !model.schematic_path.is_empty()).map(|model| model.resolve_path(&model.schematic_path)),
            Page::Assembly if open.assembly.doc.is_none() => open.system.doc.as_ref().map(|doc| &doc.model).filter(|model| !model.assembly_path.is_empty()).map(|model| model.resolve_path(&model.assembly_path)),
            _ => None,
        };
        if let Some(path) = linked.filter(|path| path.is_file()) {
            self.multi_board_load(&path);
        }
    }

    fn multi_board_folder(&self) -> Option<PathBuf> {
        let shown = self.multiboard.as_ref().and_then(|open| open.system.doc.as_ref().map(|doc| doc.file.clone()).or_else(|| open.assembly.doc.as_ref().map(|doc| doc.file.clone())));
        let shown = shown.and_then(|file| file.parent().map(Path::to_path_buf));
        shown.or_else(|| Some(self.engine.as_ref()?.design().dir.clone())).filter(|folder| !folder.as_os_str().is_empty())
    }

    pub(crate) fn multi_board_choose(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Open Multi-Board Document".into(), directory: self.multi_board_folder(), ..FileDialogOptions::default() }
            .filter("Multi-board documents", &[Schematic::EXTENSION, Assembly::EXTENSION]);
        tx.open_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.multi_board_open_file(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    fn multi_board_create(&mut self, page: Page, tx: &mut Tx) {
        let (kind, extension, name) = match page {
            Page::System => (Schematic::KIND, Schematic::EXTENSION, Schematic::UNTITLED),
            Page::Assembly => (Assembly::KIND, Assembly::EXTENSION, Assembly::UNTITLED),
        };
        let options = FileDialogOptions { title: format!("New {kind}"), directory: self.multi_board_folder(), file_name: Some(name.into()), ..FileDialogOptions::default() }.filter(kind, &[extension]);
        tx.save_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.multi_board_create_at(page, &path.with_extension(extension)),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    fn multi_board_create_at(&mut self, page: Page, path: &Path) {
        if path.exists() {
            return open_window(self).say(format!("{} already exists. Open it, or choose another name.", path.file_name().unwrap_or_default().to_string_lossy()), true);
        }
        let made = match page {
            Page::System => Document::create(path.to_path_buf()).map(|doc| self.system_show(doc)),
            Page::Assembly => Document::create(path.to_path_buf()).map(|doc| self.assembly_show(doc)),
        };
        let open = open_window(self);
        open.page = page;
        open.note = made.err().map(|error| (error, true));
    }

    fn multi_board_save(&mut self) -> bool {
        let page = open_window(self).page;
        self.multi_board_save_page(page)
    }

    fn multi_board_save_all(&mut self) -> bool {
        let open = open_window(self);
        let (system, assembly) = (open.system.doc.as_ref().is_some_and(Document::modified), open.assembly.doc.as_ref().is_some_and(Document::modified));
        (!system || self.multi_board_save_page(Page::System)) && (!assembly || self.multi_board_save_page(Page::Assembly))
    }

    fn multi_board_save_page(&mut self, page: Page) -> bool {
        fn save<D: Model>(doc: &mut Option<Document<D>>) -> Option<Result<String, String>> {
            let doc = doc.as_mut()?;
            let verified = if doc.changed_on_disk() && doc.modified() { Err(format!("{} was changed on disk by another program. Close it without saving to load that version.", doc.name())) } else { Ok(()) };
            Some(verified.and_then(|()| doc.save()).map(|()| doc.name()))
        }
        let open = open_window(self);
        let saved = match page {
            Page::System => save(&mut open.system.doc),
            Page::Assembly => save(&mut open.assembly.doc),
        };
        match saved {
            Some(Ok(name)) => {
                open.say(format!("Saved {name}"), false);
                true
            }
            Some(Err(error)) => {
                open.say(error, true);
                false
            }
            None => true,
        }
    }

    fn multi_board_step(&mut self, back: bool) {
        match open_window(self).page {
            Page::System => self.system_step(back),
            Page::Assembly => self.assembly_step_history(back),
        }
    }

    pub(crate) fn multi_board_follow_disk(&mut self) -> bool {
        let Some(open) = self.multiboard.as_mut() else { return false };
        let system = open.system.doc.as_mut().map(Document::follow_disk);
        let assembly = open.assembly.doc.as_mut().map(Document::follow_disk);
        let (system_new, assembly_new) = (matches!(system, Some(Ok(OnDisk::Reloaded))), matches!(assembly, Some(Ok(OnDisk::Reloaded))));
        let outcomes = [system, assembly];
        let conflict = outcomes.iter().any(|outcome| matches!(outcome, Some(Ok(OnDisk::Conflict))));
        let failed = outcomes.into_iter().flatten().find_map(Result::err);
        if conflict && !open.conflict_told {
            open.say("The file was changed on disk while it has unsaved edits here.", true);
        }
        open.conflict_told = conflict;
        if let Some(error) = failed {
            open.say(error, true);
        }
        if system_new {
            open.say("Reloaded: the file was changed outside this window.", false);
            self.system_changed();
        }
        if assembly_new {
            open_window(self).say("Reloaded: the file was changed outside this window.", false);
            self.assembly_changed();
        }
        system_new || assembly_new || conflict
    }

    pub(crate) fn multi_board_unsaved(&self) -> Vec<UnsavedMultiBoard> {
        let Some(open) = &self.multiboard else { return Vec::new() };
        let system = open.system.doc.as_ref().filter(|doc| doc.modified()).map(|doc| UnsavedMultiBoard { path: doc.file.clone(), source: doc.model.text() });
        let assembly = open.assembly.doc.as_ref().filter(|doc| doc.modified()).map(|doc| UnsavedMultiBoard { path: doc.file.clone(), source: doc.model.text() });
        system.into_iter().chain(assembly).collect()
    }

    pub(crate) fn multi_board_poll(&mut self) -> bool {
        if self.multiboard.is_none() {
            return false;
        }
        let worked = self.system_poll() | self.assembly_poll() | self.assembly().stage.labels_moved();
        form::follow_selection(self) | worked
    }
}

const KEYS: [(&str, fn(&mut State, &mut Tx)); 6] = [
    ("mod+s", |s, _| {
        s.multi_board_save();
    }),
    ("mod+o", |s, tx| s.multi_board_choose(tx)),
    ("mod+z", |s, _| s.multi_board_step(true)),
    ("mod+shift+z", |s, _| s.multi_board_step(false)),
    ("mod+y", |s, _| s.multi_board_step(false)),
    ("mod+w", |s, _| s.close_multi_board()),
];

pub(crate) fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(open) = s.multiboard.as_mut() else { return false };
    if s.confirm.is_open() || s.ui.palette_open {
        return false;
    }
    let in_text = tx.focused().is_some_and(|key| key.starts_with(form::FIELD));
    if event.key == Key::Escape {
        return if open.connect.take().is_some() || open.system.dismiss() {
            true
        } else {
            match open.page {
                Page::System => open.system.clear_selection(),
                Page::Assembly => open.assembly.clear_selection(),
            }
        };
    }
    if open.system.asks() || open.connect.is_some() {
        return false;
    }
    if !in_text && matches!(event.key, Key::Delete | Key::Backspace) {
        match open.page {
            Page::System => s.system_delete_selected(),
            Page::Assembly => s.assembly_delete_selected(),
        }
        return true;
    }
    let known = KEYS.iter().find(|(chord, _)| chord.parse::<Chord>().is_ok_and(|chord| chord.matches(event)));
    let Some((_, run)) = known.filter(|(chord, _)| !in_text || *chord == "mod+s") else { return false };
    run(s, tx);
    true
}
