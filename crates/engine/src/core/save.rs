use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::pcb::board::Board;
use crate::backplane::merge::Conflict;
use crate::project::first_save::BackupFailed;
use crate::sch;

use super::{ChangedOnDisk, DiskStamps, DocId, EMPTY_DRAWING_SHEET_FILE, Engine, SaveError, draft, symbol_edit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editor {
    Board,
    Schematic,
}

impl Engine {
    fn save_allowed(&self) -> Result<(), SaveError> {
        self.refuse_write()?;
        if self.poisoned.is_some() {
            return Err(SaveError { path: self.design.dir.clone(), error: io::Error::other("Kelvin hit an internal error and the design in memory may be damaged. Save a copy under another name, or reload the project") });
        }
        match self.drafting.is_some() {
            true => Err(SaveError { path: self.design.dir.clone(), error: io::Error::other(draft::BUSY) }),
            false => Ok(()),
        }
    }

    pub fn save_footprint(&mut self, doc: DocId) -> Result<Vec<PathBuf>, SaveError> {
        self.save_allowed()?;
        let DocId::Footprint(index) = doc else { panic!("{doc:?} is not a library footprint") };
        let entry = &self.design.library_footprints[index];
        let (path, loaded_from) = (entry.file(), entry.on_disk.as_ref().map(|(file, _)| file.clone()));
        self.check_disk(std::slice::from_ref(&path))?;
        self.backup_before_first_save()?;
        let written = self.design.save_library_footprint(index).map_err(|error| SaveError { path, error })?;
        self.disk.note(written.iter().map(PathBuf::as_path));
        self.disk.renote(loaded_from.iter().map(PathBuf::as_path).filter(|file| !file.exists()));
        self.modified.remove(&doc);
        Ok(written)
    }

    pub fn save_library(&mut self, doc: DocId) -> Result<Vec<PathBuf>, SaveError> {
        self.save_allowed()?;
        if !self.modified.contains(&doc) {
            return Ok(Vec::new());
        }
        self.check_disk(&[self.design.file(doc).to_path_buf()])?;
        self.backup_before_first_save()?;
        self.write_document(doc)
    }

    pub(super) fn write_document(&mut self, doc: DocId) -> Result<Vec<PathBuf>, SaveError> {
        let path = self.design.file(doc).to_path_buf();
        if path.as_os_str().is_empty() {
            self.saved_document(doc);
            return Ok(Vec::new());
        }
        crate::atomic_file::write_text(&path, &self.design.render(doc)).map_err(|error| SaveError { path: path.clone(), error })?;
        self.disk.note([path.as_path()]);
        self.record_run_save(doc);
        if let DocId::SymbolLib(index) = doc {
            let table = self.design.libraries[index].table_row.clone().unwrap_or_default();
            symbol_edit::write_table_row(&mut self.design, index).map_err(|error| SaveError { path: table, error })?;
        }
        self.saved_document(doc);
        Ok(vec![path])
    }

    pub fn disk_changes(&self) -> Vec<PathBuf> {
        self.disk.changed(&self.held_files())
    }

    pub fn allow_shared_file_replacement(&self, files: &[PathBuf]) -> impl FnOnce() + use<> {
        self.disk.allow_replacement(files)
    }

    pub fn save_conflicts(&self) -> Vec<PathBuf> {
        self.disk.conflicts(&self.files_to_write(Editor::Board))
    }

    pub fn holds_any(&self, files: &[PathBuf]) -> bool {
        let held = self.held_files();
        files.iter().any(|file| held.iter().any(|held| crate::same_file_on_disk(held, file)))
    }

    pub(super) fn holds_under(&self, folder: &Path) -> bool {
        self.held_files().iter().any(|held| {
            held.ancestors().skip(1).any(|above| {
                let above = if above.as_os_str().is_empty() { Path::new(".") } else { above };
                crate::same_file_on_disk(above, folder)
            })
        })
    }

    fn held_files(&self) -> Vec<PathBuf> {
        let mut files = self.stamped_files();
        files.extend(self.files_to_write(Editor::Board));
        files.sort();
        files.dedup();
        files
    }

    pub fn wrote(&self, file: &Path) -> bool {
        self.disk.is_current(file)
    }

    pub fn accept_disk_change(&self, file: &Path) {
        self.disk.renote([file]);
    }

    pub fn drop_library(&mut self, doc: DocId) {
        match doc {
            DocId::SymbolLib(index) => drop(self.design.swap_library_file(index, PathBuf::new())),
            DocId::Footprint(index) => {
                let entry = &mut self.design.library_footprints[index];
                (entry.footprint, entry.on_disk) = (None, None);
            }
            _ => panic!("{doc:?} is not a library document"),
        }
        self.modified.remove(&doc);
        for entries in [&mut self.undo, &mut self.redo] {
            entries.retain_mut(|entry| {
                entry.pickers.retain(|picker| picker.doc() != Some(doc));
                !entry.pickers.is_empty()
            });
        }
        self.next_revision();
    }

    pub fn renote_project_written_as(&self, text: &str) {
        if let Some(project) = &self.project {
            self.disk.renote_holding(&project.path, text);
        }
    }

    pub fn accept_disk_changes(&self) {
        self.disk.note_known();
    }

    pub(crate) fn stamped_files(&self) -> Vec<PathBuf> {
        let design = &self.design;
        let project = self.project.as_ref().map(|project| project.path.clone());
        let board = design.board.as_ref().map(|(path, _)| path.clone());
        let sheets = design.schematic.iter().flat_map(|schematic| 0..schematic.screens.len()).map(|index| design.file(DocId::Screen(index)).to_path_buf());
        let drawing_sheet = design.drawing_sheet_doc.as_ref().map(|doc| doc.path.clone());
        let beside = |extension: &str| self.project.as_ref().map(|project| project.path.with_extension(extension)).filter(|file| file.is_file());
        let unread_board = board.is_none().then(|| beside("kicad_pcb")).flatten();
        let unread_sheet = design.schematic.is_none().then(|| beside("kicad_sch")).flatten();
        project.into_iter().chain(design.drc_rules_file()).chain(board).chain(super::distances::path(design)).chain(design.plan_file()).chain(sheets).chain(drawing_sheet).chain(unread_board).chain(unread_sheet).collect()
    }

    pub(crate) fn files_to_write(&self, editor: Editor) -> Vec<PathBuf> {
        let design = &self.design;
        let mut files: Vec<PathBuf> = self
            .modified
            .iter()
            .map(|&doc| match doc {
                DocId::Footprint(index) => design.library_footprints[index].file(),
                _ => design.file(doc).to_path_buf(),
            })
            .collect();
        if self.modified.contains(&DocId::Board) {
            files.extend(super::distances::path(design));
            files.extend(design.plan_to_write().map(|(file, _)| file));
        }
        if self.writes_every_sheet(editor) && let Some(schematic) = &design.schematic {
            files.extend((0..schematic.screens.len()).map(|index| design.file(DocId::Screen(index)).to_path_buf()));
        }
        files.retain(|file| !self.left_hierarchy(file));
        files.retain(|file| design.schematic.as_ref().is_none_or(|schematic| schematic.kept_from_writing(file).is_none()));
        if self.project_modified || !files.is_empty() {
            files.extend(self.project.as_ref().map(|project| project.path.clone()));
        }
        if self.drc_rules_modified {
            files.extend(design.drc_rules_file());
        }
        files.sort();
        files.dedup();
        files
    }

    fn left_hierarchy(&self, file: &std::path::Path) -> bool {
        let Some(schematic) = self.design.schematic.as_ref().filter(|_| crate::backplane::compatible()) else { return false };
        let screen = schematic.screens.iter().position(|loaded| loaded.file == file);
        screen.is_some_and(|screen| !schematic.hierarchy.iter().any(|path| path.screen == screen))
    }

    pub(crate) fn check_disk(&self, files: &[PathBuf]) -> Result<(), SaveError> {
        self.disk.check(files)
    }

    pub fn save(&mut self) -> Result<Vec<PathBuf>, SaveError> {
        self.save_writing_board(true, Editor::Board).map(|(written, _)| written)
    }

    pub fn save_board_later(&mut self, editor: Editor) -> Result<(Vec<PathBuf>, Option<LaterWrites>), SaveError> {
        self.save_writing_board(false, editor)
    }

    pub fn writes_every_sheet(&self, editor: Editor) -> bool {
        let Some(schematic) = &self.design.schematic else { return false };
        let older = schematic.screens[schematic.top_levels[0].screen].screen.version < crate::backplane::schematic_file_version();
        editor == Editor::Schematic || self.modified.iter().any(|doc| matches!(doc, DocId::Screen(_))) || (older && self.design.board.is_none())
    }

    pub fn kept_sheets(&self) -> &[String] {
        &self.kept_sheets
    }

    fn keep_incomplete_sheets(&mut self, every_sheet: bool) -> BTreeSet<DocId> {
        self.kept_sheets.clear();
        let mut held = BTreeSet::new();
        let Some(schematic) = &self.design.schematic else { return held };
        for (index, loaded) in schematic.screens.iter().enumerate() {
            let doc = DocId::Screen(index);
            if self.left_hierarchy(&loaded.file) {
                self.modified.remove(&doc);
                continue;
            }
            let edited = self.modified.contains(&doc);
            if !edited && !every_sheet {
                continue;
            }
            match schematic.kept_from_writing(&loaded.file) {
                Some(why) => {
                    self.kept_sheets.push(why);
                    if edited {
                        held.insert(doc);
                    }
                }
                None => {
                    self.modified.insert(doc);
                }
            }
        }
        held
    }

    fn saved_document(&mut self, doc: DocId) {
        self.save_points.insert(doc, self.newest_revision);
        self.modified.remove(&doc);
    }

    pub fn mark_unsaved(&mut self, doc: DocId) {
        self.save_points.insert(doc, self.newest_revision);
        self.modified.insert(doc);
        if let Some(marked) = &mut self.drafting {
            marked.insert(doc);
        }
    }

    pub(super) fn save_writing_board(&mut self, board_now: bool, editor: Editor) -> Result<(Vec<PathBuf>, Option<LaterWrites>), SaveError> {
        self.save_allowed()?;
        let mut later = LaterWrites { stamps: self.disk.clone(), ..LaterWrites::default() };
        match self.write_modified(board_now, editor, &mut later) {
            Ok(written) => {
                for doc in later.documents() {
                    self.record_run_save(doc);
                }
                Ok((written, (!later.is_empty()).then_some(later)))
            }
            Err(error) => {
                later.documents().into_iter().for_each(|doc| self.mark_unsaved(doc));
                later.text_files().into_iter().for_each(|(kind, _)| self.mark_text_unsaved(kind));
                Err(error)
            }
        }
    }

    fn write_modified(&mut self, board_now: bool, editor: Editor, later: &mut LaterWrites) -> Result<Vec<PathBuf>, SaveError> {
        if self.design.schematic.is_some() {
            let used = self.design.refdes_tracker.serialize();
            let written = self.project.as_ref().and_then(|project| project.file.get("schematic.used_designators")).and_then(|value| value.as_str()).unwrap_or_default();
            if used != written {
                self.project_modified = true;
            }
        }
        self.merge_settings_from_disk();
        self.check_disk(&self.files_to_write(editor))?;
        let held = self.keep_incomplete_sheets(self.writes_every_sheet(editor));
        if self.settings_moved && !self.modified.is_empty() {
            self.project_modified = true;
        }
        let board_saved = self.modified.contains(&DocId::Board);
        let sheet_saved = self.modified.iter().any(|doc| matches!(doc, DocId::Screen(_)));
        if !self.modified.is_empty() || self.project_modified || self.drc_rules_modified {
            self.backup_before_first_save()?;
        }
        self.keep_files_of_run();
        let mut plan = if board_saved { self.design.plan_after_board()? } else { None };
        let mut written = Vec::new();
        loop {
            if !self.modified.contains(&DocId::Board)
                && let Some((path, text)) = plan.take()
            {
                written.push(path.clone());
                if board_now {
                    if let Err(error) = write_plan(&path, &text, &self.disk) {
                        self.mark_unsaved(DocId::Board);
                        return Err(error);
                    }
                } else {
                    later.plan = Some((path, text));
                }
            }
            let Some(doc) = self.modified.iter().copied().find(|doc| !held.contains(doc)) else { break };
            if let DocId::Footprint(_) = doc {
                written.extend(self.save_footprint(doc)?);
                continue;
            }
            let path = self.design.file(doc).to_path_buf();
            if doc == DocId::Board && let Some((file, locks)) = self.design.distance_file() {
                if board_now {
                    super::distances::save(&path, &self.design.render(doc), &file, &locks, &self.disk)?;
                } else {
                    later.distances = Some((file.clone(), locks));
                    later.writes.push((doc, path.clone(), LaterWrite::Board(self.design.board_snapshot().unwrap())));
                }
                written.extend([path, file]);
                self.saved_document(doc);
                continue;
            }
            if !board_now && !path.as_os_str().is_empty() {
                let write = match doc {
                    DocId::Board => self.design.board_snapshot().map(LaterWrite::Board),
                    DocId::Screen(index) => self.design.schematic.as_ref().map(|schematic| LaterWrite::Screen(schematic.screens[index].screen.clone(), schematic.save_context(index))),
                    _ => None,
                };
                if let Some(write) = write {
                    written.push(path.clone());
                    later.writes.push((doc, path, write));
                    self.saved_document(doc);
                    continue;
                }
            }
            written.extend(self.write_document(doc)?);
        }
        if board_saved {
            written.extend(self.save_board_project_into(later_if(board_now, &mut *later))?);
        }
        if sheet_saved {
            written.extend(self.save_legacy_schematic_project()?);
        }
        if let (true, Some(path)) = (self.drc_rules_modified, self.design.drc_rules_file()) {
            let written_rules = match &self.design.drc_rules {
                Some(text) => crate::atomic_file::write(&path, text.as_bytes()),
                None if path.exists() => std::fs::remove_file(&path),
                None => Ok(()),
            };
            written_rules.map_err(|error| SaveError { path: path.clone(), error })?;
            self.disk.note([path.as_path()]);
            self.settings_read.wrote_rules(self.design.drc_rules.as_deref());
            self.drc_rules_modified = false;
            written.push(path);
        }
        written.extend(self.save_project_into(later_if(board_now, &mut *later))?);
        Ok(written)
    }

    pub fn write_drc_rules(&mut self, text: &str) -> Result<Vec<Conflict>, SaveError> {
        self.save_allowed()?;
        let Some(path) = self.design.drc_rules_file() else {
            return Err(SaveError { path: self.design.dir.clone(), error: io::Error::other("the design has no board, so it has no design rules file") });
        };
        self.backup_before_first_save()?;
        crate::atomic_file::write(&path, text.as_bytes()).map_err(|error| SaveError { path: path.clone(), error })?;
        self.disk.note([path.as_path()]);
        Ok(self.take_rules(text))
    }

    pub fn mark_text_unsaved(&mut self, kind: TextKind) {
        match kind {
            TextKind::Project => {
                self.project_modified = true;
                self.settings_read.project_not_written();
                if self.drafting.is_some() {
                    self.project_marked_in_draft = true;
                }
            }
            TextKind::Local => self.local_settings_moved = true,
        }
    }

    pub fn use_empty_drawing_sheet(&mut self) {
        self.design.drawing_sheet = crate::project::drawing_sheet::DrawingSheet::empty_sheet();
        self.empty_drawing_sheet_pending = true;
        self.project_modified = true;
    }

    pub fn start_first_save_backup(&mut self, done: impl FnOnce() + Send + 'static) {
        if let Some(project) = self.project.as_ref().map(|project| project.path.clone()) {
            self.first_save.start(project, done);
        }
    }

    pub fn skip_first_save_backup(&mut self) {
        self.first_save.skip();
    }

    pub fn first_save_backup_running(&self) -> bool {
        self.first_save.running()
    }

    pub fn wait_for_first_save_backup(&mut self) {
        self.first_save.wait();
    }

    pub fn backup_before_first_save(&mut self) -> Result<(), SaveError> {
        let Some(project) = self.project.as_ref().map(|project| project.path.clone()) else { return Ok(()) };
        self.first_save.complete(&project).map_err(|failed: BackupFailed| SaveError {
            path: project,
            error: io::Error::other(format!("Kelvin could not write its backup into {} ({}). Save again to save without a backup, or turn off automatic backup in Preferences", failed.folder.display(), failed.cause)),
        })
    }

    pub fn save_project(&mut self) -> Result<Option<PathBuf>, SaveError> {
        self.merge_settings_from_disk();
        if (self.project_modified || self.empty_drawing_sheet_pending) && let Some(project) = &self.project {
            self.check_disk(std::slice::from_ref(&project.path))?;
        }
        let written = self.save_project_into(None)?;
        Ok(written.into_iter().next())
    }

    pub fn save_simulation_settings(&mut self, workbook: &str, model_mode: usize) -> Result<(), SaveError> {
        if let Some(project) = &mut self.project {
            project.file.set("schematic.ngspice.workbook_filename", json!(workbook));
            project.file.set("schematic.ngspice.model_mode", json!(model_mode));
            self.project_modified = true;
        }
        self.save_project().map(|_| ())
    }

    fn save_project_into(&mut self, later: Option<&mut LaterWrites>) -> Result<Vec<PathBuf>, SaveError> {
        self.save_allowed()?;
        if self.project_modified || self.empty_drawing_sheet_pending {
            self.backup_before_first_save()?;
        }
        let mut written = None;
        if self.empty_drawing_sheet_pending
            && let Some(project) = &mut self.project
        {
            let sheet = self.design.dir.join(EMPTY_DRAWING_SHEET_FILE);
            if !sheet.exists() {
                crate::atomic_file::write_text(&sheet, crate::project::drawing_sheet::EMPTY_DRAWING_SHEET).map_err(|error| SaveError { path: sheet.clone(), error })?;
            }
            project.file.set("schematic.page_layout_descr_file", json!(EMPTY_DRAWING_SHEET_FILE));
            project.schematic_drawing_sheet_file = Some(sheet);
            self.empty_drawing_sheet_pending = false;
        }
        if self.project_modified
            && let Some(project) = &mut self.project
        {
            if let Some(schematic) = &self.design.schematic {
                project.file.set("schematic.variants", schematic.variants.descriptions_json());
                project.file.set("schematic.used_designators", json!(self.design.refdes_tracker.serialize()));
            }
            project.file.apply_defaults(self.design.board.is_some(), self.design.schematic.is_some());
            let text = project.file.write();
            match later {
                Some(later) => {
                    self.settings_read.will_write_project(&text);
                    later.texts.push((TextKind::Project, project.path.clone(), text));
                }
                None => {
                    crate::atomic_file::write(&project.path, text.as_bytes()).map_err(|error| SaveError { path: project.path.clone(), error })?;
                    self.disk.note([project.path.as_path()]);
                    self.settings_read.wrote_project(&text);
                }
            }
            written = Some(project.path.clone());
            self.settings_moved = false;
        }
        self.project_modified = false;
        Ok(written.into_iter().collect())
    }
}

fn later_if(board_now: bool, later: &mut LaterWrites) -> Option<&mut LaterWrites> {
    (!board_now).then_some(later)
}

fn write_plan(path: &Path, text: &str, stamps: &DiskStamps) -> Result<(), SaveError> {
    crate::atomic_file::write(path, text.as_bytes()).map_err(|error| SaveError { path: path.to_path_buf(), error })?;
    stamps.note([path]);
    Ok(())
}

enum LaterWrite {
    Board(std::sync::Arc<Board>),
    Screen(crate::pcb::shared::Shared<sch::screen::Screen>, sch::SaveContext),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Project,
    Local,
}

#[derive(Default)]
pub struct LaterWrites {
    distances: Option<(PathBuf, String)>,
    writes: Vec<(DocId, PathBuf, LaterWrite)>,
    texts: Vec<(TextKind, PathBuf, String)>,
    plan: Option<(PathBuf, String)>,
    stamps: DiskStamps,
}

impl DiskStamps {
    fn check(&self, files: &[PathBuf]) -> Result<(), SaveError> {
        let changed = self.conflicts(files);
        match changed.first().cloned() {
            Some(path) => Err(SaveError { path, error: io::Error::other(ChangedOnDisk(changed)) }),
            None => Ok(()),
        }
    }
}

impl LaterWrites {
    pub fn documents(&self) -> Vec<DocId> {
        self.writes.iter().map(|(doc, _, _)| *doc).collect()
    }

    pub fn files(&self) -> impl Iterator<Item = &std::path::Path> {
        self.writes.iter().map(|(_, path, _)| path.as_path())
    }

    pub fn text_files(&self) -> Vec<(TextKind, PathBuf)> {
        self.texts.iter().map(|(kind, path, _)| (*kind, path.clone())).collect()
    }

    pub fn distance_pair(&self) -> Option<(&Path, &Path)> {
        let (sidecar, _) = self.distances.as_ref()?;
        let (_, board, _) = self.writes.iter().find(|(doc, _, _)| *doc == DocId::Board)?;
        Some((board, sidecar))
    }

    pub fn plan_pair(&self) -> Option<(&Path, &Path)> {
        let (plan, _) = self.plan.as_ref()?;
        let (_, board, _) = self.writes.iter().find(|(doc, _, _)| *doc == DocId::Board)?;
        Some((board, plan))
    }

    pub fn all_files(&self) -> impl Iterator<Item = &std::path::Path> {
        self.files().chain(self.distances.iter().chain(&self.plan).map(|(file, _)| file.as_path())).chain(self.texts.iter().map(|(_, path, _)| path.as_path()))
    }

    pub fn drop_text(&mut self, path: &std::path::Path) {
        self.texts.retain(|(_, kept, _)| kept != path);
    }

    pub(super) fn push_text(&mut self, kind: TextKind, path: PathBuf, text: String) {
        self.texts.push((kind, path, text));
    }

    fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.texts.is_empty()
    }

    pub fn write(&self) -> Result<(), SaveError> {
        self.write_noting(|_, _| {})
    }

    pub fn write_noting(&self, mut note: impl FnMut(&std::path::Path, &str)) -> Result<(), SaveError> {
        for (_, path, write) in &self.writes {
            let text = match write {
                LaterWrite::Board(board) => crate::pcb::write_board(board),
                LaterWrite::Screen(screen, context) => sch::write_screen(screen, context),
            };
            if matches!(write, LaterWrite::Board(_)) && let Some((plan, _)) = &self.plan {
                self.stamps.check(std::slice::from_ref(plan))?;
            }
            if matches!(write, LaterWrite::Board(_)) && let Some((file, locks)) = &self.distances {
                self.stamps.check(&[path.clone(), file.clone()])?;
                note(file, locks);
                note(path, &text);
                super::distances::save(path, &text, file, locks, &self.stamps)?;
            } else {
                self.stamps.check(std::slice::from_ref(path))?;
                note(path, &text);
                crate::atomic_file::write_text(path, &text).map_err(|error| SaveError { path: path.clone(), error })?;
                self.stamps.note([path.as_path()]);
            }
            if matches!(write, LaterWrite::Board(_)) && let Some((path, text)) = &self.plan {
                note(path, text);
                write_plan(path, text, &self.stamps)?;
            }
        }
        for (_, path, text) in &self.texts {
            self.stamps.check(std::slice::from_ref(path))?;
            note(path, text);
            crate::atomic_file::write(path, text.as_bytes()).map_err(|error| SaveError { path: path.clone(), error })?;
            self.stamps.note([path.as_path()]);
        }
        Ok(())
    }
}
