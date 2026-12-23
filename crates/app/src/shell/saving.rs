use std::path::{Path, PathBuf};
use kelvin_engine::threads::Job;

use kelvin_engine::core::{DocId, Editor, Engine, LaterWrites, TextKind};

use super::{BoardChange, State, View, layers_panel, words};

const KEPT_SHEET_TITLE: &str = "Sheet not saved";

pub(super) type Deferred = Box<dyn FnOnce(&mut State)>;

pub(super) struct Written {
    files: Vec<PathBuf>,
    failure: Option<String>,
    unrecorded: Option<String>,
}

pub(super) struct Saving {
    files: Vec<PathBuf>,
    later: Vec<PathBuf>,
    documents: Vec<(DocId, PathBuf)>,
    texts: Vec<(TextKind, PathBuf)>,
    writing: Option<Job<Written>>,
    again: Option<Editor>,
}

impl Drop for Saving {
    fn drop(&mut self) {
        if let Some(writing) = self.writing.take() {
            let _ = writing.join();
        }
    }
}

fn failure_message(error: &str, written: &[PathBuf]) -> String {
    let mut message = words::save_failure(error, false);
    if !written.is_empty() {
        message.push_str(&format!(" Saved before it: {}.", names_of(written)));
    }
    message
}

fn names_of(files: &[PathBuf]) -> String {
    files.iter().filter_map(|file| file.file_name()).map(|name| name.to_string_lossy().into_owned()).collect::<Vec<_>>().join(", ")
}

impl State {
    pub(crate) fn start_first_save_backup(&mut self) {
        self.after_backup = None;
        if rune::is_headless() || self.autosave.unanswered() {
            return;
        }
        if let (Some(waker), Some(engine)) = (self.waker.clone(), self.engine.as_mut()) {
            engine.start_first_save_backup(move || waker());
        }
    }

    pub(super) fn waits_for_the_backup(&self) -> bool {
        self.waker.is_some() && self.engine.as_ref().is_some_and(Engine::first_save_backup_running)
    }

    pub(super) fn after_the_backup(&mut self, title: &str, detail: &str, then: impl FnOnce(&mut State) + 'static) {
        self.after_backup = Some(Box::new(then));
        self.say(super::feedback::Kind::Info, title, detail);
    }

    fn save_after_the_backup(&mut self, then: impl FnOnce(&mut State) + 'static) -> bool {
        if !self.waits_for_the_backup() {
            return false;
        }
        self.after_the_backup("Saving", "Kelvin saves as soon as its backup of the project as it was is ready.", then);
        true
    }

    pub(super) fn poll_backup(&mut self) -> bool {
        if self.engine.as_ref().is_some_and(Engine::first_save_backup_running) {
            return false;
        }
        let Some(then) = self.after_backup.take() else { return false };
        then(self);
        true
    }

    pub(crate) fn save(&mut self) -> bool {
        self.save_from(super::project_less_save::editor(self))
    }

    pub(crate) fn request_save(&mut self, editor: Editor) {
        super::project_less_save::save_then(self, editor, move |s| {
            s.save_from(editor);
        });
    }

    fn save_from(&mut self, editor: Editor) -> bool {
        if self.save_after_the_backup(move |s| {
            s.save_from(editor);
        }) {
            return true;
        }
        if let Some(saving) = self.saving.as_mut().filter(|saving| saving.writing.as_ref().is_some_and(|writing| !writing.is_finished())) {
            saving.again = Some(editor);
            self.say(super::feedback::Kind::Info, "Saving", "Kelvin saves again as soon as the running save ends.");
            return true;
        }
        self.save_without_waiting(editor)
    }

    fn save_without_waiting(&mut self, editor: Editor) -> bool {
        self.finish_saving();
        if super::workspace::shared::holds_back_save(self) {
            return false;
        }
        let Some(engine) = self.engine.as_mut() else { return false };
        let mut outside: Option<Vec<PathBuf>> = None;
        let saved = engine.save_board_later(editor).map_err(|error| {
            outside = error.changed_on_disk().map(|files| files.to_vec());
            error.to_string()
        });
        let kept = engine.kept_sheets().to_vec();
        let local = layers_panel::local_settings(engine, &self.appearance, &self.doc.layers, i32::from(self.doc.active_layer.0));
        let saved = saved.and_then(|(files, board)| match local {
            Ok(local) => Ok((files, board, local)),
            Err(error) => {
                board.iter().flat_map(LaterWrites::documents).for_each(|doc| engine.mark_unsaved(doc));
                board.iter().flat_map(LaterWrites::text_files).for_each(|(kind, _)| engine.mark_text_unsaved(kind));
                Err(error)
            }
        });
        self.warn_of_kept_sheets(&kept);
        match saved {
            Ok((files, None, None)) if files.is_empty() && !kept.is_empty() => {
                self.mark_the_window_unsaved_or_saved();
                true
            }
            Ok((files, None, None)) if files.is_empty() => {
                self.say(super::feedback::Kind::Info, "Nothing to save", "No document changed since the last save.");
                true
            }
            Ok((files, None, None)) => {
                self.saved(&files);
                true
            }
            Ok((mut files, mut writes, local)) => {
                if let (Some(writes), Some((path, _))) = (writes.as_mut(), &local) {
                    writes.drop_text(path);
                }
                files.extend(local.iter().map(|(path, _)| path.clone()));
                let waker = self.waker.clone();
                let documents: Vec<(DocId, PathBuf)> = writes.iter().flat_map(|writes| writes.documents().into_iter().zip(writes.files().map(Path::to_path_buf))).collect();
                let texts: Vec<(TextKind, PathBuf)> = writes.iter().flat_map(LaterWrites::text_files).collect();
                let later: Vec<PathBuf> = documents.iter().map(|(_, path)| path.clone()).chain(texts.iter().map(|(_, path)| path.clone())).chain(local.iter().map(|(path, _)| path.clone())).collect();
                let journal = self.save_journal_job(&files, writes.iter().flat_map(LaterWrites::all_files).chain(local.iter().map(|(path, _)| path.as_path())));
                let writing = self.autosave.writer().queue(move || {
                    let mut journal = journal.and_then(|job| job.start());
                    let mut noted = Vec::new();
                    let mut note = |file: &Path, text: &str| {
                        noted.push(file.to_path_buf());
                        if let Some(journal) = journal.as_mut() {
                            journal.note(file, text);
                        }
                    };
                    let mut failure = None;
                    if let Some((path, settings)) = &local {
                        let text = settings.write();
                        note(path, &text);
                        if let Err(error) = kelvin_engine::atomic_file::write(path, text.as_bytes()) {
                            failure = Some(format!("{}: {error}", path.display()));
                        }
                    }
                    if failure.is_none()
                        && let Some(writes) = &writes
                        && let Err(error) = writes.write_noting(&mut note)
                    {
                        failure = Some(error.to_string());
                    }
                    if failure.is_some() {
                        noted.pop();
                    }
                    if let Some(waker) = waker {
                        waker();
                    }
                    let unrecorded = journal.as_ref().and_then(|journal| journal.failure().map(str::to_owned));
                    Written { files: noted, failure, unrecorded }
                });
                self.saving = Some(Saving { files, later, documents, texts, writing: Some(writing), again: None });
                if self.waker.is_some() && self.first_frame {
                    return true;
                }
                self.finish_saving();
                self.engine.as_ref().is_some_and(|engine| !engine.modified().contains(&DocId::Board))
            }
            Err(error) => {
                if let Some(files) = outside.take() {
                    super::workspace::shared::external(self, &files);
                    super::workspace::shared::ask(self);
                    false
                } else {
                    self.show_save_failed(&error.to_string());
                    false
                }
            }
        }
    }

    pub(crate) fn warn_of_kept_sheets(&mut self, kept: &[String]) {
        if !kept.is_empty() {
            self.say(super::feedback::Kind::Refusal { near: None }, KEPT_SHEET_TITLE, kept.join("\n"));
        }
    }

    pub(crate) fn save_now(&mut self) -> bool {
        self.save_now_from(Editor::Board)
    }

    pub(crate) fn save_now_from(&mut self, editor: Editor) -> bool {
        let saved = self.save_without_waiting(editor);
        self.finish_saving();
        saved && self.engine.as_ref().is_some_and(|engine| !engine.modified().contains(&DocId::Board))
    }

    fn saved(&mut self, files: &[PathBuf]) {
        self.say(super::feedback::Kind::Saved, "Saved", names_of(files));
        self.written(files);
    }

    fn mark_the_window_unsaved_or_saved(&mut self) {
        self.doc.dirty = self.engine.as_ref().is_some_and(|engine| !engine.modified().is_empty() || engine.settings_modified());
    }

    fn written(&mut self, files: &[PathBuf]) {
        self.mark_the_window_unsaved_or_saved();
        self.autosave_saved(files);
        super::workspace::shared::written(self, files);
        self.vcs_refresh();
        crate::project_manager::saved(self);
    }

    fn save_failed(&mut self, documents: &[(DocId, PathBuf)], texts: &[(TextKind, PathBuf)], written: &[PathBuf], error: String) {
        if let Some(engine) = self.engine.as_mut() {
            for (doc, file) in documents {
                if !written.contains(file) {
                    engine.mark_unsaved(*doc);
                }
            }
            for (kind, file) in texts {
                if !written.contains(file) {
                    engine.mark_text_unsaved(*kind);
                }
            }
        } else if let Some(away) = self.away.as_mut() {
            let documents = documents.iter().filter(|(_, file)| !written.contains(file)).map(|(doc, _)| (Some(*doc), None));
            let texts = texts.iter().filter(|(_, file)| !written.contains(file)).map(|(kind, _)| (None, Some(*kind)));
            away.marks.extend(documents.chain(texts));
        }
        if written.is_empty() {
            self.mark_the_window_unsaved_or_saved();
        } else {
            self.written(written);
        }
        eprintln!("kelvin: save failed: {error}");
        super::confirm::display_save_error(self, &failure_message(&error, written));
    }

    pub(super) fn apply_pending_unsaved(&mut self, marks: Vec<(Option<DocId>, Option<TextKind>)>) {
        for (doc, kind) in marks {
            if let Some(engine) = self.engine.as_mut() {
                if let Some(doc) = doc {
                    engine.mark_unsaved(doc);
                }
                if let Some(kind) = kind {
                    engine.mark_text_unsaved(kind);
                }
            }
        }
    }

    pub(super) fn take_saved(&mut self) -> bool {
        let finished = self.saving.as_ref().and_then(|saving| saving.writing.as_ref()).is_some_and(Job::is_finished);
        if self.saving.is_none() || !(finished || rune::is_headless()) || self.queued_save_needs_the_engine() {
            return false;
        }
        if let Some(editor) = self.collect_saving() {
            self.save_without_waiting(editor);
        }
        true
    }

    fn queued_save_needs_the_engine(&self) -> bool {
        self.away.is_some() && self.saving.as_ref().is_some_and(|saving| saving.again.is_some())
    }

    pub(crate) fn finish_saving(&mut self) {
        if self.queued_save_needs_the_engine() {
            self.take_engine_back();
        }
        while let Some(editor) = self.collect_saving() {
            self.save_without_waiting(editor);
        }
    }

    fn collect_saving(&mut self) -> Option<Editor> {
        let mut saving = self.saving.take()?;
        let writing = saving.writing.take()?;
        let started = std::time::Instant::now();
        if !writing.is_finished() {
            kelvin_engine::frame_guard::touch("wait for a thread", || "the save".into());
        }
        let written = writing.join().unwrap_or_else(|_| Written { files: Vec::new(), failure: Some("The save stopped before it finished.".into()), unrecorded: None });
        if rune::is_headless() {
            eprintln!("kelvin: headless save wait {:.3} ms at {:.3} ms", started.elapsed().as_secs_f64() * 1000.0, self.ui.now * 1000.0);
        }
        match written.failure {
            None => {
                self.saved(&saving.files);
                if let Some(error) = written.unrecorded {
                    self.say(super::feedback::Kind::Refusal { near: None }, "Recovery record not written", format!("Your files are saved. Kelvin could not write the record it uses to recover an interrupted save.\n{error}"));
                }
                saving.again
            }
            Some(error) => {
                let kept: Vec<PathBuf> = saving.files.iter().filter(|file| !saving.later.contains(file) || written.files.contains(file)).cloned().collect();
                self.save_failed(&saving.documents, &saving.texts, &kept, error);
                None
            }
        }
    }

    pub(super) fn save_all(&mut self) {
        if self.save_after_the_backup(State::save_all) {
            return;
        }
        if !matches!(self.ui.view, View::Symbol | View::Footprint) {
            super::project_less_save::save(self);
            return;
        }
        if self.ui.view == View::Symbol && !self.commit_symbol_field() {
            return;
        }
        let symbols = self.ui.view == View::Symbol;
        let Some(engine) = self.engine.as_mut() else { return };
        let copy = engine.design().library(kelvin_engine::core::design::SCHEMATIC_COPY);
        let docs: Vec<DocId> = engine.modified().iter().copied().filter(|doc| Some(*doc) != copy).filter(|doc| if symbols { matches!(doc, DocId::SymbolLib(_)) } else { matches!(doc, DocId::Footprint(_)) }).collect();
        let mut written = Vec::new();
        let mut failure = None;
        let mut outside: Option<Vec<PathBuf>> = None;
        for doc in docs {
            if !symbols && engine.design().library_footprint(doc).board_origin.is_some() {
                continue;
            }
            match if symbols { engine.save_library(doc) } else { engine.save_footprint(doc) } {
                Ok(files) => written.extend(files),
                Err(error) => {
                    outside = error.changed_on_disk().map(|files| files.to_vec());
                    failure = Some(error.to_string());
                    break;
                }
            }
        }
        if let Some(error) = failure {
            if let Some(files) = outside.take() {
                if !written.is_empty() {
                    self.autosave_saved(&written);
                    self.refresh(BoardChange::None);
                }
                super::workspace::shared::external(self, &files);
                super::workspace::shared::ask(self);
                return;
            }
            let message = failure_message(&error, &written);
            if !written.is_empty() {
                self.autosave_saved(&written);
                self.refresh(BoardChange::None);
            }
            return self.say(super::feedback::Kind::SaveFailed, "Not saved", message);
        }
        if written.is_empty() {
            return self.say(super::feedback::Kind::Info, "Nothing to save", "No library changed since the last save.");
        }
        self.say(super::feedback::Kind::Saved, "Saved", names_of(&written));
        self.autosave_saved(&written);
        self.refresh(BoardChange::None);
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;

    fn pic_path() -> &'static str {
        crate::test_ref::demo("pic_programmer")
    }
    const SCHEMATIC: &str = "pic_programmer.kicad_sch";

    fn copied(name: &str) -> PathBuf {
        let source = Path::new(pic_path());
        let directory = crate::test_ref::scratch(&format!("saving-{name}"));
        for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|entry| entry.path().is_file()) {
            std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
        }
        directory
    }

    fn retitle(s: &mut State, title: &str) {
        let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": title }) };
        s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    }

    #[test]
    fn a_quit_without_edits_waits_for_a_running_backup_in_a_live_window() {
        let directory = copied("leaves");
        let lock = directory.join(".history").join(".repo.lock");
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        std::fs::write(&lock, "").unwrap();
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        s.waker = Some(Arc::new(|| {}));
        s.start_first_save_backup();
        assert!(crate::shell::leaving::holds(&s) && !s.unsaved_work());
        let left = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = left.clone();
        let asked = Instant::now();
        s.before_leaving_the_project(move |_| seen.set(true));
        assert!(asked.elapsed() < Duration::from_secs(2) && !left.get(), "the interface does not wait for the backup");
        std::fs::remove_file(&lock).unwrap();
        while !s.poll_backup() {
            assert!(asked.elapsed() < Duration::from_secs(120), "the backup did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(left.get() && !crate::shell::leaving::holds(&s));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_save_that_finds_the_backup_still_running_says_so_and_saves_when_it_is_ready() {
        let directory = copied("waits");
        let before = std::fs::read_to_string(directory.join(SCHEMATIC)).unwrap();
        let lock = directory.join(".history").join(".repo.lock");
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        std::fs::write(&lock, "").unwrap();
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        s.waker = Some(Arc::new(|| {}));
        s.start_first_save_backup();
        retitle(&mut s, "Saved after the backup");
        let asked = Instant::now();
        assert!(s.save());
        assert!(asked.elapsed() < Duration::from_secs(2), "the interface does not wait for the backup");
        assert!(!s.poll_backup() && s.saving.is_none());
        assert_eq!(std::fs::read_to_string(directory.join(SCHEMATIC)).unwrap(), before, "nothing is written before the backup holds the files");
        assert!(s.ui.toasts.iter().any(|toast| toast.detail.starts_with("Kelvin saves as soon as its backup")));
        std::fs::remove_file(&lock).unwrap();
        while !s.poll_backup() {
            assert!(asked.elapsed() < Duration::from_secs(120), "the backup did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        s.finish_saving();
        assert!(std::fs::read_to_string(directory.join(SCHEMATIC)).unwrap().contains("Saved after the backup"));
        let held = std::process::Command::new("git").arg("-C").arg(directory.join(".history")).args(["show", &format!("Save_before-kelvin_1:{SCHEMATIC}")]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&held.stdout), before);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn save_local_error_keeps_board_modified() {
        let directory = copied("local-fails");
        let local = directory.join("pic_programmer.kicad_prl");
        let _ = std::fs::remove_file(&local);
        let board = directory.join("pic_programmer.kicad_pcb");
        let before = std::fs::read(&board).unwrap();
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        let engine = s.engine.as_mut().unwrap();
        let footprint = engine.design().pcb().footprints[0].uuid.to_string();
        let call = kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint], "dx": 1_270_000 }) };
        engine.apply_batch(&[call]).unwrap();
        engine.backup_before_first_save().unwrap();
        std::fs::create_dir(&local).unwrap();

        assert!(!s.save_without_waiting(Editor::Board));
        assert_eq!(std::fs::read(&board).unwrap(), before, "the board was not written");
        assert!(s.engine.as_ref().unwrap().modified().contains(&DocId::Board));

        std::fs::remove_dir(&local).unwrap();
        assert!(s.save_now());
        assert_ne!(std::fs::read(&board).unwrap(), before);
        let _ = std::fs::remove_dir_all(&directory);
    }


    #[test]
    fn closing_a_project_writes_the_layer_view() {
        let directory = copied("view-close");
        let local_file = directory.join("pic_programmer.kicad_prl");
        let _ = std::fs::remove_file(&local_file);
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        let mut hidden = Vec::new();
        for row in &mut s.doc.layers {
            if row.id == crate::shell::model::LayerId::F_SILKS || i32::from(row.id.0) == kelvin_engine::pcb::layer::F_CRTYD.0 {
                row.visible = false;
                hidden.push(row.id.0);
            }
        }
        assert_eq!(hidden.len(), 2, "both layers are in the layer rows");
        s.doc.active_layer = crate::shell::model::LayerId::B_CU;
        s.before_leaving_the_project(|_| {});
        assert!(local_file.is_file(), "closing writes the local settings even though the board was not saved again");
        let mut again = State::blank();
        again.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        let board = again.engine.as_ref().unwrap().project.as_ref().unwrap().local_settings.as_ref().unwrap().board();
        let bits = kelvin_engine::pcb::layer::parse_hex_bits(&board.visible_layers, kelvin_engine::settings::layer_ids::PCB_LAYER_ID_COUNT as u32).unwrap();
        for layer in hidden {
            assert_eq!(bits & (1u128 << layer), 0, "layer {layer} stays hidden");
        }
        assert_eq!(board.active_layer, i64::from(crate::shell::model::LayerId::B_CU.0), "the active layer is the one left behind");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_untouched_project_gets_no_local_settings_file() {
        let directory = copied("view-untouched");
        let local_file = directory.join("pic_programmer.kicad_prl");
        let _ = std::fs::remove_file(&local_file);
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        s.before_leaving_the_project(|_| {});
        assert!(!local_file.exists(), "a project that was only looked at gains no local settings file");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_message_of_a_failed_save_names_the_file_that_failed_and_the_files_before_it() {
        let message = failure_message("D:/project/b.kicad_sch: Access is denied. (os error 5)", &[PathBuf::from("D:/project/a.kicad_sch"), PathBuf::from("D:/project/c.kicad_prl")]);
        assert!(message.starts_with("b.kicad_sch was not saved"), "{message}");
        assert!(message.ends_with("Saved before it: a.kicad_sch, c.kicad_prl."), "{message}");
        assert!(!failure_message("D:/project/b.kicad_sch: Access is denied.", &[]).contains("Saved before it"));
    }

    #[test]
    fn a_save_that_fails_on_the_second_sheet_keeps_only_that_sheet_unsaved() {
        let directory = copied("partial");
        let second = directory.join("pic_sockets.kicad_sch");
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        s.engine.as_mut().unwrap().backup_before_first_save().unwrap();
        retitle(&mut s, "Partly saved");
        let writable = std::fs::metadata(&second).unwrap().permissions();
        let mut locked = writable.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&second, locked).unwrap();

        s.save_without_waiting(Editor::Board);
        assert!(std::fs::read_to_string(directory.join(SCHEMATIC)).unwrap().contains("Partly saved"), "the first sheet was written");
        let unsaved = s.engine.as_ref().unwrap().modified().iter().filter(|doc| matches!(doc, DocId::Screen(_))).count();
        assert_eq!(unsaved, 1, "only the sheet that failed is still unsaved");
        assert!(s.confirm.is_open(), "the user is told");

        std::fs::set_permissions(&second, writable).unwrap();
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_second_ctrl_s_during_a_save_returns_at_once_and_saves_again_when_the_first_ends() {
        let directory = copied("again");
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        s.waker = Some(Arc::new(|| {}));
        s.first_frame = true;
        s.engine.as_mut().unwrap().backup_before_first_save().unwrap();
        s.autosave.writer().queue(|| std::thread::sleep(Duration::from_millis(1500)));
        let retitle = |s: &mut State, title: &str| {
            let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": title }) };
            s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
        };
        retitle(&mut s, "first of two");
        s.save();
        retitle(&mut s, "second of two");
        let started = Instant::now();
        assert!(s.save());
        assert!(started.elapsed() < Duration::from_millis(200), "the key returns at once: {:?}", started.elapsed());
        while s.saving.is_some() {
            s.take_saved();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(std::fs::read_to_string(directory.join(SCHEMATIC)).unwrap().contains("second of two"), "the second save wrote the later edit");
        assert!(s.engine.as_ref().unwrap().modified().is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_queued_second_save_is_not_lost_when_an_edit_holds_the_engine_as_the_first_ends() {
        let directory = copied("again-away");
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        s.waker = Some(Arc::new(|| {}));
        s.first_frame = true;
        s.engine.as_mut().unwrap().backup_before_first_save().unwrap();
        s.autosave.writer().queue(|| std::thread::sleep(Duration::from_millis(500)));
        let retitle = |s: &mut State, title: &str| {
            let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": title }) };
            s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
        };
        retitle(&mut s, "first of two");
        s.save();
        retitle(&mut s, "kept while away");
        s.save();
        s.send_away(crate::shell::engine_away::Preview::None, None, |_| crate::shell::engine_away::Returned::Scrubbed(None));
        s.finish_saving();
        assert!(std::fs::read_to_string(directory.join(SCHEMATIC)).unwrap().contains("kept while away"), "the second save ran");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_failed_save_while_the_engine_is_away_keeps_its_marks_until_the_engine_returns() {
        let directory = copied("away-fails");
        let mut s = State::blank();
        s.open_for_test(&directory.join("pic_programmer.kicad_pro"));
        s.send_away(crate::shell::engine_away::Preview::None, None, |_| crate::shell::engine_away::Returned::Scrubbed(None));
        assert!(s.engine.is_none());
        s.save_failed(
            &[(DocId::Board, directory.join("pic_programmer.kicad_pcb"))],
            &[(TextKind::Project, directory.join("pic_programmer.kicad_pro"))],
            &[],
            "the save failed".into(),
        );
        assert_eq!(s.away.as_ref().unwrap().marks.len(), 2);
        assert!(s.take_engine_back());
        let engine = s.engine.as_ref().unwrap();
        assert!(engine.modified().contains(&DocId::Board));
        assert!(engine.project_modified());
        let _ = std::fs::remove_dir_all(&directory);
    }
}
