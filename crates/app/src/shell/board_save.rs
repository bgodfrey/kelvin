// Port of KiCad 10.0.8 pcbnew/files.cpp (PCB_EDIT_FRAME::SaveBoard with aSaveAs and aSaveCopy, AskSaveBoardFileName) and eeschema/files-io.cpp (SCH_EDIT_FRAME::SaveProject with aSaveAs): Save As... and Save a Copy... ask for the board file name, write the board and, in a project, the project files that go with it; the schematic editor writes a copy of the sheets and the project.

use std::path::{Path, PathBuf};

use kelvin_engine::core::DocId;
use rune::{FileDialogOptions, Tx};

use super::{State, View, workspace};
use crate::shell::feedback::Kind;

impl State {
    pub(super) fn request_save_board(&mut self, copy: bool) {
        if self.refused_view_only("Not saved") {
            return;
        }
        let ready = self.engine.as_ref().is_some_and(|engine| match self.ui.view {
            View::Board => engine.design().board.is_some(),
            View::Schematic => engine.design().schematic.is_some(),
            _ => false,
        });
        if ready {
            self.finish_placement_for_save();
            self.save_board_requested = Some(copy);
        } else {
            self.say(Kind::Refusal { near: None }, "Save", "Open a board or a schematic first.");
        }
    }

    pub fn take_save_board(&mut self, tx: &mut Tx) -> bool {
        let Some(copy) = self.save_board_requested.take() else { return false };
        let schematic = self.ui.view == View::Schematic;
        let Some(file) = self.engine.as_ref().and_then(|engine| match &engine.design().schematic {
            Some(sheets) if schematic => Some(sheets.screens[sheets.top_levels[0].screen].file.clone()),
            _ => engine.design().board.as_ref().map(|(path, _)| path.clone()),
        }) else {
            return false;
        };
        let (title, kind, extension) = if schematic { ("Save Schematic File As", "KiCad schematic files", "kicad_sch") } else { ("Save Board File As", "KiCad board files", "kicad_pcb") };
        let options = FileDialogOptions {
            title: title.into(),
            directory: file.parent().map(Path::to_path_buf),
            file_name: file.file_name().map(|name| name.to_string_lossy().into_owned()),
            ..FileDialogOptions::default()
        }
        .filter(kind, &[extension]);
        tx.save_file(options, move |s: &mut State, result: rune::FileDialogResult, tx: &mut Tx| {
            let Ok(Some(path)) = result else { return };
            let save = move |s: &mut State, path: PathBuf| if schematic { s.save_schematic_to(&path, copy) } else { s.save_board_to(&path, copy) };
            if kelvin_engine::flatpak::shared_alone(&path) {
                crate::project_manager::shared_folder(tx, &path, save);
            } else {
                save(s, path);
            }
        });
        true
    }

    pub fn save_schematic_to(&mut self, path: &Path, copy: bool) {
        if copy {
            let Some(engine) = self.engine.as_ref() else { return };
            match engine.save_schematic_copy(path) {
                Ok((written, kept)) => {
                    self.say(Kind::Info, "Saved a copy", written.first().map(|file| file.display().to_string()).unwrap_or_default());
                    self.warn_of_kept_sheets(&kept);
                }
                Err(error) => self.show_save_failed(&error.to_string()),
            }
            return;
        }
        self.finish_saving();
        if self.unsaved_beside_the_schematic() {
            let path = path.to_path_buf();
            return self.before_dropping_the_project("closing", State::save_beside_the_schematic, move |s| s.write_schematic_to(&path));
        }
        self.write_schematic_to(path);
    }

    fn unsaved_beside_the_schematic(&self) -> bool {
        let documents = self.engine.as_ref().is_some_and(|engine| {
            let documents = engine.design().documents();
            let edited = engine.modified().iter().any(|&doc| match doc {
                DocId::Screen(_) => false,
                DocId::SymbolLib(_) => !engine.design().file(doc).as_os_str().is_empty(),
                _ => documents.contains(&doc),
            });
            edited || engine.drc_rules_modified()
        });
        documents || (self.symbol_editor.schematic_symbol.is_some() && self.symbol_editor.edited)
    }

    fn save_beside_the_schematic(&mut self) -> bool {
        if workspace::shared::holds_back_save(self) {
            return false;
        }
        let Some(engine) = self.engine.as_mut() else { return false };
        let saved = engine.save_all_but_schematic();
        let kept = engine.kept_sheets().to_vec();
        self.warn_of_kept_sheets(&kept);
        if let Err(error) = saved {
            if let Some(files) = error.changed_on_disk().map(|files| files.to_vec()) {
                workspace::shared::external(self, &files);
                workspace::shared::ask(self);
                return false;
            }
            self.show_save_failed(&error.to_string());
            return false;
        }
        !self.unsaved_beside_the_schematic()
    }

    fn write_schematic_to(&mut self, path: &Path) {
        let Some(engine) = self.engine.as_ref() else { return };
        let (written, kept) = match engine.save_schematic_copy(path) {
            Ok(written) => written,
            Err(error) => return self.show_save_failed(&error.to_string()),
        };
        if !kept.is_empty() {
            return self.warn_of_kept_sheets(&kept);
        }
        let Some(root) = written.first().cloned() else { return };
        let project: Option<PathBuf> = written.iter().find(|file| file.extension().is_some_and(|extension| extension == "kicad_pro")).cloned();
        self.keep_view = Some(View::Schematic);
        match project {
            Some(project) => crate::project_manager::open_in_place(self, project, false),
            None => self.switch_project(Some(root.clone())),
        }
        self.say(Kind::Saved, "Saved", root.display().to_string());
    }

    pub fn save_board_to(&mut self, path: &Path, copy: bool) {
        self.finish_saving();
        if !copy && self.unsaved_beside_the_board() {
            let path = path.to_path_buf();
            return self.before_dropping_the_project("closing", State::save_beside_the_board, move |s| s.write_board_to(&path, false));
        }
        self.write_board_to(path, copy);
    }

    fn unsaved_beside_the_board(&self) -> bool {
        let documents = self.engine.as_ref().is_some_and(|engine| {
            let documents = engine.design().documents();
            let edited = engine.modified().iter().any(|&doc| match doc {
                DocId::Board => false,
                DocId::SymbolLib(_) => !engine.design().file(doc).as_os_str().is_empty(),
                _ => documents.contains(&doc),
            });
            edited || engine.drc_rules_modified()
        });
        documents || (self.symbol_editor.schematic_symbol.is_some() && self.symbol_editor.edited)
    }

    fn save_beside_the_board(&mut self) -> bool {
        if workspace::shared::holds_back_save(self) {
            return false;
        }
        let Some(engine) = self.engine.as_mut() else { return false };
        let saved = engine.save_all_but_board();
        let kept = engine.kept_sheets().to_vec();
        self.warn_of_kept_sheets(&kept);
        if let Err(error) = saved {
            if let Some(files) = error.changed_on_disk().map(|files| files.to_vec()) {
                workspace::shared::external(self, &files);
                workspace::shared::ask(self);
                return false;
            }
            self.show_save_failed(&error.to_string());
            return false;
        }
        !self.unsaved_beside_the_board()
    }

    fn write_board_to(&mut self, path: &Path, copy: bool) {
        let Some(engine) = self.engine.as_ref() else { return };
        let written = match engine.save_board_copy(path, engine.project.is_some()) {
            Ok(written) => written,
            Err(error) => return self.show_save_failed(&error.to_string()),
        };
        let Some(board) = written.first() else { return };
        if copy {
            return self.say(Kind::Info, "Saved a copy", board.display().to_string());
        }
        let project: Option<PathBuf> = written.iter().find(|file| file.extension().is_some_and(|extension| extension == "kicad_pro")).cloned();
        self.keep_view = Some(View::Board);
        match project {
            Some(project) => crate::project_manager::open_in_place(self, project, false),
            None => self.switch_project(Some(board.clone())),
        }
        self.say(Kind::Saved, "Saved", board.display().to_string());
    }
}
