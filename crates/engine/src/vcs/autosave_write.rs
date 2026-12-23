// Port of KiCad 10.0.8 common/eda_base_frame.cpp (doAutoSave) and the restore of common/dialogs/dialog_autosave_recovery.cpp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::recovery_offer::DraftNote;
use super::sha256::hash256_hex_string;
use super::{HistoryConfig, HistoryFileData, HistoryManager, LocalHistory};
use crate::core::{DocId, Engine};
use crate::pcb::board::Board;
use crate::pcb::write_board;
use crate::sch::write_screen;

pub const AUTOSAVE_BASELINE: &str = "Saved files";

pub type AutosaveBlobs = Vec<(String, String)>;

pub fn relative_to_project(directory: &Path, file: &Path) -> Option<String> {
    Some(file.strip_prefix(directory).ok()?.to_string_lossy().replace('\\', "/"))
}

pub enum Content {
    Later(Box<dyn FnOnce() -> String + Send>),
    Board(Arc<Board>),
}

pub struct Snapshot {
    dir: PathBuf,
    pub files: Vec<(String, PathBuf, Content)>,
    pub kept_back: bool,
    pub route_candidate: bool,
    moved: Vec<String>,
    stamps: Vec<(String, PathBuf, Option<(u64, SystemTime)>)>,
}

fn stamp(file: &Path) -> Option<(u64, SystemTime)> {
    std::fs::metadata(file).ok().and_then(|meta| Some((meta.len(), meta.modified().ok()?)))
}

impl Snapshot {
    pub(crate) fn of_rendered(dir: PathBuf, files: Vec<(String, PathBuf, String)>) -> Snapshot {
        let files = files.into_iter().map(|(relative, file, text)| (relative, file, Content::Later(Box::new(move || text)))).collect();
        Snapshot { dir, files, kept_back: false, route_candidate: false, moved: Vec::new(), stamps: Vec::new() }
    }

    pub(crate) fn rendered(self) -> Vec<(String, PathBuf, String)> {
        self.files.into_iter().map(|(relative, file, content)| (relative, file, content.text())).collect()
    }
}

impl Content {
    fn text(self) -> String {
        match self {
            Content::Later(render) => render(),
            Content::Board(board) => write_board(&board),
        }
    }
}

pub fn autosave_snapshot(engine: &Engine) -> Snapshot {
    let design = engine.design();
    let mut kept_back = false;
    let files: Vec<(String, PathBuf, Content)> = engine
        .modified()
        .iter()
        .filter(|doc| matches!(doc, DocId::Screen(_) | DocId::Board))
        .filter_map(|&doc| {
            let file = design.file(doc).to_path_buf();
            let relative = relative_to_project(&design.dir, &file)?;
            let content = match doc {
                DocId::Board => Content::Board(design.board_snapshot()?),
                DocId::Screen(index) => {
                    let schematic = design.schematic.as_ref()?;
                    if schematic.kept_from_writing(&file).is_some() {
                        kept_back = true;
                        return None;
                    }
                    let (screen, context) = (schematic.screens[index].screen.clone(), schematic.save_context(index));
                    Content::Later(Box::new(move || write_screen(&screen, &context)))
                }
                _ => return None,
            };
            Some((relative, file, content))
        })
        .collect();
    let moved = engine.disk_changes().iter().filter_map(|file| relative_to_project(&design.dir, file)).collect();
    let stamps = files.iter().map(|(relative, file, _)| (relative.clone(), file.clone(), stamp(file))).collect();
    Snapshot { dir: design.dir.clone(), files, kept_back, route_candidate: false, moved, stamps }
}

fn drafted(snapshot: Snapshot) -> (PathBuf, Vec<HistoryFileData>, impl FnOnce() -> DraftNote) {
    let Snapshot { dir, files, moved, stamps, route_candidate, .. } = snapshot;
    let drafted: Vec<String> = files.iter().map(|(relative, ..)| relative.clone()).collect();
    let files: Vec<HistoryFileData> = files
        .into_iter()
        .map(|(relative_path, source, content)| {
            HistoryFileData { relative_path, content: content.text().into_bytes(), source_path: Some(source), prettify: None }
        })
        .collect();
    let note = move || {
        let moved = moved.into_iter().chain(stamps.into_iter().filter(|(_, file, seen)| stamp(file) != *seen).map(|(relative, ..)| relative)).collect();
        DraftNote { files: drafted, moved, route_candidate }
    };
    (dir, files, note)
}

impl LocalHistory {
    pub fn mark_the_files_as_opened(&self, baseline: Option<AutosaveBlobs>) -> BTreeMap<String, Vec<u8>> {
        let Some(mut as_opened) = baseline.or_else(|| self.kept_baseline()) else { return BTreeMap::new() };
        if self.mark_as_saved(as_opened.clone(), &[], AUTOSAVE_BASELINE) {
            self.drop_kept_baseline();
            return BTreeMap::new();
        }
        self.keep_baseline(&as_opened);
        self.drop_what_a_save_has_written_since(&mut as_opened, &[]);
        as_opened.into_iter().filter_map(|(path, blob)| Some((path, self.blob(&blob)?))).collect()
    }
}

pub fn commit_save_under_draft(manager: &mut HistoryManager, tags: &[(&str, &str)], draft: Snapshot, files_at_open: &[String]) -> bool {
    let Some(&(title, _)) = tags.first() else { return false };
    let kinds: Vec<&str> = tags.iter().map(|(_, kind)| *kind).collect();
    let (_, files, note) = drafted(draft);
    if let Some(as_opened) = manager.history().kept_baseline() {
        let edited: Vec<&str> = files.iter().map(|file| file.relative_path.as_str()).collect();
        if manager.history().mark_as_saved(as_opened, &edited, AUTOSAVE_BASELINE) {
            manager.history().drop_kept_baseline();
        }
    }
    let committed = manager.commit_save_under_draft(title, &kinds, &files);
    if !committed && let Err(error) = manager.history().commit_in_background("Autosave", &files, false) {
        eprintln!("kelvin: local history: {error}");
    }
    manager.history().note_the_files_under_the_autosave(files_at_open, &note());
    committed
}

pub fn autosave_write(snapshot: Snapshot, config: &HistoryConfig, baseline: Option<AutosaveBlobs>, files_at_open: &[String]) -> bool {
    if snapshot.files.is_empty() {
        return snapshot.kept_back;
    }
    if config.enabled {
        let history = LocalHistory::with_config(&snapshot.dir, config.clone());
        if let Some(as_opened) = baseline.or_else(|| history.kept_baseline()) {
            let edited: Vec<&str> = snapshot.files.iter().map(|(relative, ..)| relative.as_str()).collect();
            if !history.mark_as_saved(as_opened.clone(), &edited, AUTOSAVE_BASELINE) {
                history.keep_baseline(&as_opened);
                return false;
            }
            history.drop_kept_baseline();
        }
    }
    let (dir, files, note) = drafted(snapshot);
    let config = config.clone();
    let mut manager = HistoryManager::new(LocalHistory::with_config(&dir, config.clone()));
    let contents: Vec<(PathBuf, String)> = match config.enabled {
        true => Vec::new(),
        false => files.iter().filter_map(|file| Some((file.source_path.clone()?, hash256_hex_string(&file.content)))).collect(),
    };
    manager.register_saver(1, Box::new(move |_, data| data.extend(files.clone())), Default::default());
    let written = match config.enabled {
        true => manager.run_registered_savers_and_commit("Autosave", "") && manager.wait_for_pending_save(),
        false => manager.run_registered_savers_as_autosave_files(),
    };
    let note = note();
    let noted = match config.enabled {
        true => manager.history().note_the_files_under_the_autosave(files_at_open, &note),
        false => manager.history().note_the_base_of_autosave_files(&manager.autosave_pairs(), &contents, &note),
    };
    written && noted
}

pub fn restore_autosave_files(stale: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (autosave, source) in stale {
        match crate::atomic_file::copy(autosave, source) {
            Ok(_) => {
                let _ = std::fs::remove_file(autosave);
            }
            Err(_) => failures.push(format!("Failed to recover auto-saved file '{}'.", source.display())),
        }
    }
    failures
}
