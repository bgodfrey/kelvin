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

const JUST_NEWER: std::time::Duration = std::time::Duration::from_micros(1);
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
    let mut files: Vec<(String, PathBuf, Content)> = engine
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
    if engine.modified().contains(&DocId::Board) && let Some((file, text)) = design.distance_file()
        && let Some(relative) = relative_to_project(&design.dir, &file) {
        files.push((relative, file, Content::Later(Box::new(move || text))));
    }
    if engine.modified().contains(&DocId::Board) && let Some((file, text)) = design.plan_to_write()
        && let Some(relative) = relative_to_project(&design.dir, &file) {
        files.push((relative, file, Content::Later(Box::new(move || text))));
    }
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

pub fn autosave_write(mut snapshot: Snapshot, config: &HistoryConfig, baseline: Option<AutosaveBlobs>, files_at_open: &[String]) -> bool {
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
    if !config.enabled {
        let root = super::autosave_root(config, &snapshot.dir);
        let mut extra = Vec::new();
        for (name, board, _) in &snapshot.files {
            if !board.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb")) {
                continue;
            }
            let copy = super::history_savers::resolve_autosave_destination(&root, name, config.location);
            let (Some(file), Some(locks)) = (super::distance_sidecar(board), super::distance_sidecar(&copy)) else { return false };
            if snapshot.files.iter().any(|(_, path, _)| path == &file) {
                continue;
            }
            let bytes = match crate::core::distances::recovery_bytes(board, &file) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound && locks.exists() => b"[]".to_vec(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return false,
            };
            let Ok(text) = String::from_utf8(bytes) else { return false };
            let Some(relative) = relative_to_project(&snapshot.dir, &file) else { return false };
            snapshot.stamps.push((relative.clone(), file.clone(), stamp(&file)));
            extra.push((relative, file, Content::Later(Box::new(move || text))));
        }
        snapshot.files.extend(extra);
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
    if !written && !config.enabled {
        return false;
    }
    let note = note();
    let noted = match config.enabled {
        true => manager.history().note_the_files_under_the_autosave(files_at_open, &note),
        false => manager.history().note_the_base_of_autosave_files(&manager.autosave_pairs(), &contents, &note),
    };
    written && noted
}

pub fn keep_beside(snapshot: Snapshot, beside: impl Fn(&Path) -> PathBuf) -> Vec<String> {
    let is_board = |file: &Path| file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb"));
    let mut targets: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    for (_, board, _) in snapshot.files.iter().filter(|(_, file, _)| is_board(file)) {
        let target = beside(board);
        targets.extend(super::distance_sidecar(board).zip(super::distance_sidecar(&target)));
        targets.insert(crate::pcb::plan::BoardPlan::path_for(board), crate::pcb::plan::BoardPlan::path_for(&target));
        targets.insert(board.clone(), target);
    }
    let mut failures = Vec::new();
    for (_, file, text) in snapshot.rendered() {
        let target = targets.remove(&file).unwrap_or_else(|| beside(&file));
        let written = target.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| crate::atomic_file::write(&target, text.as_bytes()));
        if let Err(error) = written {
            failures.push(format!("{}: {error}", target.display()));
        }
    }
    failures
}

pub fn saved_after_the_copy(copy: &Path, source: &Path) -> bool {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
    let ahead = modified(copy).zip(modified(source)).and_then(|(copy, source)| copy.duration_since(source).ok());
    ahead.is_some_and(|ahead| ahead <= JUST_NEWER)
}

pub fn keep_autosave_files_newer(asked: &[(PathBuf, PathBuf)], saved: &[PathBuf]) {
    let raise = |copy: &Path, source: &Path| {
        let written = std::fs::metadata(source).and_then(|meta| meta.modified())?;
        std::fs::File::options().write(true).open(copy)?.set_modified(written + JUST_NEWER)
    };
    for (copy, source) in asked.iter().filter(|(_, source)| saved.contains(source)) {
        let sidecars = super::distance_sidecar(copy).zip(super::distance_sidecar(source)).filter(|(copy, source)| copy.exists() && source.exists());
        for (copy, source) in std::iter::once((copy.clone(), source.clone())).chain(sidecars) {
            if let Err(error) = raise(&copy, &source) {
                eprintln!("Could not mark '{}' newer than the saved file. {error}", copy.display());
            }
        }
    }
}

fn restore_board(copy: &Path, board: &Path, stale: &[(PathBuf, PathBuf)]) -> Result<bool, String> {
    use crate::core::distances;
    let Some(file) = distances::sidecar(board) else { return Ok(false) };
    let explicit = stale.iter().find(|(_, source)| source == &file);
    let Some(lock_copy) = explicit.map(|(copy, _)| copy.clone()).or_else(|| distances::sidecar(copy)) else { return Ok(false) };
    if copy == board || lock_copy == file || lock_copy == board || copy == file {
        return Err(format!("Recovery copies must be separate from '{}'.", board.display()));
    }
    if explicit.is_none() && !lock_copy.try_exists().map_err(|e| e.to_string())? {
        if file.try_exists().map_err(|e| e.to_string())? {
            return Err(format!("Missing distance recovery copy for '{}'.", board.display()));
        }
        return Ok(false);
    }
    let check_newer = explicit.is_none() && !super::history_savers::newer_or_equal(&lock_copy, &file);
    distances::restore(board, copy, &file, &lock_copy, check_newer).map_err(|error| error.to_string())?;
    for path in [copy, lock_copy.as_path()] {
        std::fs::remove_file(path).map_err(|error| format!("Recovered '{}', but could not remove '{}': {error}", board.display(), path.display()))?;
    }
    Ok(true)
}

pub fn restore_autosave_files(stale: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (autosave, source) in stale {
        if source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb")) {
            match restore_board(autosave, source, stale) {
                Ok(true) => continue,
                Err(error) => { failures.push(error); continue; }
                Ok(false) => {}
            }
        } else if source.parent().and_then(Path::file_name).is_some_and(|dir| dir == ".kelvin")
            && source.file_name().is_some_and(|name| name.to_string_lossy().ends_with(".distances.json")) {
            if !stale.iter().any(|(_, board)| crate::core::distances::sidecar(board).as_ref() == Some(source)) {
                failures.push(format!("Missing board recovery copy for '{}'.", source.display()));
            }
            continue;
        }
        match crate::atomic_file::copy(autosave, source) {
            Ok(_) => {
                let _ = std::fs::remove_file(autosave);
            }
            Err(_) => failures.push(format!("Failed to recover auto-saved file '{}'.", source.display())),
        }
    }
    failures
}
