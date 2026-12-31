use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::history_config::autosave_root;
use super::local_history::{HistoryLock, collect_project_files, is_project_directory, swap_lock_path};
use super::sha256::hash256_hex_string;
use super::{LocalHistory, SnapshotResult};

const VIEW_STATE_EXTENSION: &str = ".kicad_prl";
const OPENED: &str = "open";
const DISK_UNDER_AUTOSAVE: &str = "kelvin-disk-under-autosave";
const SAVE_JOURNAL: &str = "kelvin-save-journal";
const PENDING_BASELINE: &str = "kelvin-pending-baseline";
const WAITING_QUESTION: &str = "kelvin-waiting-question";
const DRAFTED: &str = "draft";
const ROUTE_CANDIDATE: &str = "route-candidate";
const AUTOSAVE_BASES: &str = "kelvin-autosave-base";
const HISTORY_ROUTE_MANIFEST: &str = "route-draft.json";
const AUTOSAVE_ROUTE_MANIFEST: &str = "_autosave-route-draft.json";

#[derive(Default)]
pub(super) struct DraftNote {
    pub(super) files: Vec<String>,
    pub(super) moved: Vec<String>,
    pub(super) route_candidate: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DraftState {
    pub files: Vec<String>,
    pub changed: Vec<String>,
    pub route_candidate: bool,
}

#[derive(Default)]
struct UnderAutosave {
    recorded: bool,
    on_disk: HashMap<String, String>,
    opened: HashSet<String>,
    drafted: HashSet<String>,
    route_candidate: bool,
}

pub struct SaveJournal {
    journal: PathBuf,
    project: PathBuf,
    record: String,
    failure: Option<String>,
}

impl SaveJournal {
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    fn write(&mut self) {
        if let Err(error) = crate::atomic_file::write(&self.journal, self.record.as_bytes()) {
            self.failure = Some(format!("{}: {error}", self.journal.display()));
        }
    }

    pub fn note(&mut self, file: &Path, text: &str) {
        let mut bytes = Vec::with_capacity(text.len());
        if crate::richio::write_text_mode(&mut bytes, text.as_bytes()).is_ok() {
            self.add(file, &bytes);
        }
    }

    fn add(&mut self, file: &Path, bytes: &[u8]) {
        let Ok(relative) = file.strip_prefix(&self.project) else { return };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative.ends_with(VIEW_STATE_EXTENSION) {
            return;
        }
        self.record.push_str(&format!("{}\t{relative}\n", hash256_hex_string(bytes)));
        self.write();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryOffer {
    pub head: String,
    pub autosaved: SystemTime,
    pub saved: SystemTime,
    pub changed_since: Vec<(String, Option<SystemTime>)>,
    pub left_alone: Vec<String>,
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

impl LocalHistory {
    fn commit_time(&self, commit: &str) -> Option<u64> {
        self.git.try_run(&["log", "-1", "--format=%ct", commit])?.trim().parse().ok()
    }

    fn marked_saves(&self) -> HashSet<String> {
        let refs = self.git.try_run(&["for-each-ref", "--format=%(objectname)", "refs/tags/Last_Save_*"]).unwrap_or_default();
        refs.lines().map(str::to_owned).collect()
    }

    fn latest_marked_ancestor(&self, head: &str) -> Option<String> {
        let marks = self.marked_saves();
        if marks.is_empty() {
            return None;
        }
        let ancestors = self.git.try_run(&["rev-list", head])?;
        ancestors.lines().find(|commit| marks.contains(*commit)).map(str::to_owned)
    }

    fn blobs(&self, commit: &str) -> Option<BTreeMap<String, String>> {
        let listing = self.git.try_run(&["ls-tree", "-r", "-z", commit])?;
        Some(listing.split('\0').filter_map(|record| record.split_once('\t')).filter_map(|(about, path)| Some((path.to_owned(), about.split(' ').nth(2)?.to_owned()))).collect())
    }

    pub fn store_blob(&self, bytes: &[u8]) -> Option<String> {
        let blob = self.git.run_with(&["hash-object", "-w", "--no-filters", "--stdin"], &[], bytes, None).ok()?;
        Some(blob.trim().to_owned())
    }

    pub fn store_file(&self, file: &Path) -> Option<String> {
        let input = format!("{}\n", file.display());
        let blob = self.git.run_with(&["hash-object", "-w", "--no-filters", "--stdin-paths"], &[], input.as_bytes(), None).ok()?;
        Some(blob.trim().to_owned())
    }

    fn blobs_on_disk<'a>(&self, paths: impl Iterator<Item = &'a String>) -> Option<HashMap<&'a str, String>> {
        let present: Vec<&String> = paths.filter(|path| self.project.join(path).is_file()).collect();
        let input: String = present.iter().map(|path| format!("{}\n", self.project.join(path).display())).collect();
        let output = self.git.run_with(&["hash-object", "--no-filters", "--stdin-paths"], &[], input.as_bytes(), None).ok()?;
        let hashes: Vec<&str> = output.lines().collect();
        (hashes.len() == present.len()).then(|| present.into_iter().map(String::as_str).zip(hashes.into_iter().map(str::to_owned)).collect())
    }

    fn modified_seconds(&self, path: &str) -> Option<u64> {
        std::fs::metadata(self.project.join(path)).and_then(|meta| meta.modified()).ok().map(seconds)
    }

    pub(super) fn note_the_files_under_the_autosave(&self, opened: &[String], draft: &DraftNote) -> bool {
        let head = self.head_hash();
        let Some(held) = self.blobs(&head) else { return true };
        let Some(on_disk) = self.blobs_on_disk(held.keys()) else { return true };
        let on_disk = on_disk.iter().filter(|(path, _)| !draft.moved.iter().any(|moved| moved.as_str() == **path)).map(|(path, blob)| format!("{blob}\t{path}\n"));
        let opened = opened.iter().map(|path| format!("{OPENED}\t{path}\n"));
        let drafted = draft.files.iter().map(|path| format!("{DRAFTED}\t{path}\n"));
        let candidate = draft.route_candidate.then(|| format!("{ROUTE_CANDIDATE}\t\n"));
        let record: String = std::iter::once(format!("{head}\n")).chain(opened).chain(drafted).chain(candidate).chain(on_disk).collect();
        let file = self.history.join(DISK_UNDER_AUTOSAVE);
        let Err(error) = crate::atomic_file::write(&file, record.as_bytes()) else { return true };
        let _ = crate::fs_retry::remove_file(&file);
        eprintln!("kelvin: local history: {}: {error}", file.display());
        false
    }

    fn under_autosave(&self, head: &str) -> UnderAutosave {
        let record = std::fs::read_to_string(self.history.join(DISK_UNDER_AUTOSAVE)).unwrap_or_default();
        let mut under = UnderAutosave::default();
        let mut lines = record.lines();
        if lines.next() == Some(head) {
            under.recorded = true;
            for (what, path) in lines.filter_map(|line| line.split_once('\t')) {
                match what {
                    OPENED => {
                        under.opened.insert(path.to_owned());
                    }
                    DRAFTED => {
                        under.drafted.insert(path.to_owned());
                    }
                    ROUTE_CANDIDATE => under.route_candidate = true,
                    blob => {
                        under.on_disk.insert(path.to_owned(), blob.to_owned());
                    }
                }
            }
        }
        under
    }

    pub fn start_save_journal(&self, written: &[PathBuf]) -> Option<SaveJournal> {
        let head = self.head_hash();
        if !self.config.enabled || head.is_empty() {
            return None;
        }
        let mut journal = SaveJournal { journal: self.history.join(SAVE_JOURNAL), project: self.project.clone(), record: format!("{head}\n"), failure: None };
        journal.write();
        for file in written {
            if let Ok(bytes) = std::fs::read(file) {
                journal.add(file, &bytes);
            }
        }
        Some(journal)
    }

    pub fn drop_save_journal(&self) {
        let _ = std::fs::remove_file(self.history.join(SAVE_JOURNAL));
    }

    pub fn keep_baseline(&self, as_opened: &[(String, String)]) {
        let record: String = std::iter::once(format!("{}\n", std::process::id())).chain(as_opened.iter().map(|(path, blob)| format!("{blob}\t{path}\n"))).collect();
        let file = self.history.join(PENDING_BASELINE);
        if let Err(error) = crate::atomic_file::write(&file, record.as_bytes()) {
            let _ = crate::fs_retry::remove_file(&file);
            eprintln!("kelvin: local history: {}: {error}", file.display());
        }
    }

    pub(super) fn kept_baseline(&self) -> Option<Vec<(String, String)>> {
        let record = std::fs::read_to_string(self.history.join(PENDING_BASELINE)).ok()?;
        let mut lines = record.lines();
        (lines.next()? == std::process::id().to_string()).then(|| lines.filter_map(|line| line.split_once('\t')).map(|(blob, path)| (path.to_owned(), blob.to_owned())).collect())
    }

    pub(super) fn drop_kept_baseline(&self) {
        let _ = std::fs::remove_file(self.history.join(PENDING_BASELINE));
    }

    fn written_by_an_unfinished_save(&self, held: &BTreeMap<String, String>) -> (HashSet<String>, HashSet<String>) {
        let record = std::fs::read_to_string(self.history.join(SAVE_JOURNAL)).unwrap_or_default();
        let mut lines = record.lines();
        let Some(before) = lines.next().and_then(|head| self.blobs(head)) else { return Default::default() };
        let written: HashSet<String> = lines
            .filter_map(|line| line.split_once('\t'))
            .take_while(|(hash, path)| std::fs::read(self.project.join(path)).is_ok_and(|bytes| hash256_hex_string(&bytes) == *hash))
            .map(|(_, path)| path.to_owned())
            .collect();
        let nothing_newer = written.iter().filter(|path| held.get(*path) == before.get(*path)).cloned().collect();
        (written, nothing_newer)
    }

    pub fn recovery_offer(&self) -> Option<RecoveryOffer> {
        self.checked_recovery_offer().map(|(offer, _)| offer)
    }

    pub fn checked_recovery_offer(&self) -> Option<(RecoveryOffer, BTreeMap<String, Option<String>>)> {
        let head = self.head_hash();
        if head.is_empty() {
            return None;
        }
        let mark = self.latest_marked_ancestor(&head)?;
        if mark == head {
            return None;
        }
        let autosaved = self.commit_time(&head)?;
        let (held, saved_then) = (self.blobs(&head)?, self.blobs(&mark)?);
        let on_disk = self.blobs_on_disk(held.keys())?;
        let replaced: Vec<&String> = held.iter().filter(|(path, blob)| on_disk.get(path.as_str()) != Some(blob)).map(|(path, _)| path).collect();
        let (own, nothing_newer) = self.written_by_an_unfinished_save(&held);
        let unsaved: Vec<&String> = replaced.iter().copied().filter(|path| saved_then.get(*path) != held.get(*path) && !nothing_newer.contains(*path)).collect();
        let UnderAutosave { on_disk: under, opened, .. } = self.under_autosave(&head);
        let written_over_since = |path: &String| !own.contains(path) && on_disk.get(path.as_str()).zip(under.get(path)).is_some_and(|(now, then)| now != then);
        if unsaved.is_empty() || (unsaved.iter().all(|path| written_over_since(path)) && !self.question_waits(&mark, &head)) {
            return None;
        }
        let was_there = |path: &str| opened.is_empty() || opened.contains(path);
        let left_alone: Vec<String> = held.iter().filter(|(path, blob)| nothing_newer.contains(*path) || (!was_there(path) && saved_then.get(*path) == Some(*blob))).map(|(path, _)| path.clone()).collect();
        let changed_since: Vec<(String, Option<SystemTime>)> = replaced
            .iter()
            .filter(|path| !left_alone.contains(path) && !own.contains(**path))
            .filter(|path| match on_disk.get(path.as_str()) {
                None => was_there(path) && saved_then.contains_key(path.as_str()),
                now => !path.ends_with(VIEW_STATE_EXTENSION) && now != saved_then.get(path.as_str()),
            })
            .map(|path| ((*path).clone(), self.modified_seconds(path).map(at)))
            .collect();
        let saved = replaced.iter().filter(|path| !path.ends_with(VIEW_STATE_EXTENSION) && !left_alone.contains(**path) && !own.contains(**path)).filter_map(|path| self.modified_seconds(path)).filter(|written| *written <= autosaved).max().or_else(|| self.commit_time(&mark))?;
        let expected = held.keys().map(|path| (path.clone(), on_disk.get(path.as_str()).cloned())).collect();
        Some((RecoveryOffer { head, autosaved: at(autosaved), saved: at(saved), changed_since, left_alone }, expected))
    }

    pub fn keep_the_question(&self, offer: &RecoveryOffer) {
        let file = self.history.join(WAITING_QUESTION);
        if let Err(error) = crate::atomic_file::write(&file, offer.head.as_bytes()) {
            eprintln!("kelvin: local history: {}: {error}", file.display());
        }
    }

    fn question_waits(&self, mark: &str, head: &str) -> bool {
        let Ok(asked) = std::fs::read_to_string(self.history.join(WAITING_QUESTION)) else { return false };
        self.git.try_run(&["rev-list", &format!("{mark}..{head}")]).is_some_and(|since| since.lines().any(|commit| commit == asked))
    }

    fn lock_offer(&self, offer: &RecoveryOffer, expected: &BTreeMap<String, Option<String>>) -> Result<HistoryLock, String> {
        let lock = HistoryLock::acquire(&self.history)?;
        if !self.checked_recovery_offer().is_some_and(|(current, disk)| current == *offer && disk == *expected) {
            return Err(format!("Recovery changed. Reopen the project to refresh the offer. Draft snapshot: {}", offer.head));
        }
        Ok(lock)
    }

    pub fn decline_offer(&self, offer: &RecoveryOffer, expected: &BTreeMap<String, Option<String>>) -> Result<(), String> {
        let _lock = self.lock_offer(offer, expected)?;
        if !self.mark_as_saved_locked(Vec::new(), &[], "Declined restore") {
            return Err(format!("Could not record your choice in local history. Check free space and reopen the project. Draft snapshot: {}", offer.head));
        }
        Ok(())
    }

    pub(super) fn blob(&self, object: &str) -> Option<Vec<u8>> {
        self.git.output(&["cat-file", "blob", object]).ok().filter(|output| output.status.success()).map(|output| output.stdout)
    }

    fn blob_bytes(&self, commit: &str, path: &str) -> Result<Vec<u8>, String> {
        self.blob(&format!("{commit}:{path}")).ok_or_else(|| format!("Cannot read {path} from the recovery copy"))
    }

    fn matches_the_route_manifest(&self, board_of_the_draft: impl FnOnce(&str) -> Option<Vec<u8>>) -> bool {
        let file = match self.config.enabled {
            true => self.history.join(HISTORY_ROUTE_MANIFEST),
            false => autosave_root(&self.config, &self.project).join(AUTOSAVE_ROUTE_MANIFEST),
        };
        let Some(manifest) = std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok()) else { return false };
        let (Some(board), Some(sha256)) = (manifest["board"].as_str(), manifest["sha256"].as_str()) else { return false };
        board_of_the_draft(board).is_some_and(|bytes| hash256_hex_string(&bytes) == sha256)
    }

    pub fn draft_state(&self, offer: &RecoveryOffer) -> DraftState {
        let held = self.blobs(&offer.head).unwrap_or_default();
        let saved = self.latest_marked_ancestor(&offer.head).and_then(|mark| self.blobs(&mark)).unwrap_or_default();
        let under = self.under_autosave(&offer.head);
        let drafted = |path: &String| match under.drafted.is_empty() {
            true => saved.get(path) != held.get(path),
            false => under.drafted.contains(path),
        };
        let files: Vec<String> = self.files_of_the_offer(offer).into_iter().filter(drafted).collect();
        let (own, _) = self.written_by_an_unfinished_save(&held);
        let changed = {
            let on_disk = self.blobs_on_disk(files.iter()).unwrap_or_default();
            let moved = |path: &&String| !under.recorded || !own.contains(*path) && on_disk.get(path.as_str()) != under.on_disk.get(*path);
            files.iter().filter(moved).cloned().collect()
        };
        let route_candidate = under.route_candidate || self.matches_the_route_manifest(|board| files.iter().any(|path| path == board).then(|| self.blob_bytes(&offer.head, board).ok()).flatten());
        DraftState { files, changed, route_candidate }
    }

    pub fn draft_files(&self, offer: &RecoveryOffer, expected: &BTreeMap<String, Option<String>>) -> Result<(DraftState, BTreeMap<PathBuf, Vec<u8>>), String> {
        let _lock = self.lock_offer(offer, expected)?;
        let state = self.draft_state(offer);
        let files = state.files.iter().map(|path| self.blob_bytes(&offer.head, path).map(|bytes| (self.project.join(path), bytes))).collect::<Result<_, String>>()?;
        Ok((state, files))
    }

    fn autosave_bases(&self) -> PathBuf {
        self.config.user_settings.join(AUTOSAVE_BASES).join(hash256_hex_string(self.project.to_string_lossy().as_bytes()))
    }

    pub(super) fn note_the_base_of_autosave_files(&self, pairs: &[(PathBuf, PathBuf)], written: &[(PathBuf, String)], draft: &DraftNote) -> bool {
        let file = self.autosave_bases();
        let record = std::fs::read_to_string(&file).unwrap_or_default();
        let mut lines: BTreeMap<String, String> = record.lines().filter_map(|line| line.rsplit_once('\t')).map(|(about, source)| (source.to_owned(), about.to_owned())).collect();
        let hash = |path: &Path| std::fs::read(path).ok().map(|bytes| hash256_hex_string(&bytes));
        for (copy, source) in pairs {
            let Some((_, wanted)) = written.iter().find(|(known, _)| known == source) else { continue };
            let key = source.to_string_lossy().into_owned();
            if super::relative_to_project(&self.project, source).is_some_and(|relative| draft.moved.contains(&relative)) {
                lines.remove(&key);
            } else if hash(copy).as_ref() == Some(wanted) {
                let base = hash(source).unwrap_or_default();
                if base != *wanted && let Ok(saved) = std::fs::metadata(source).and_then(|file| file.modified())
                    && let Ok(file) = std::fs::symlink_metadata(copy)
                    && file.is_file() && file.modified().is_ok_and(|time| time == saved)
                    && let Err(error) = std::fs::File::options().write(true).open(copy).and_then(|draft| draft.set_modified(saved + Duration::from_micros(1)))
                {
                    eprintln!("Could not mark '{}' newer than the saved file. {error}", copy.display());
                    return false;
                }
                let kind = if draft.route_candidate { ROUTE_CANDIDATE } else { DRAFTED };
                lines.insert(key, format!("{wanted}\t{base}\t{kind}"));
            }
        }
        let record: String = lines.iter().map(|(source, about)| format!("{about}\t{source}\n")).collect();
        let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| crate::atomic_file::write(&file, record.as_bytes()));
        let Err(error) = written else { return true };
        let _ = crate::fs_retry::remove_file(&file);
        eprintln!("kelvin: local history: {}: {error}", file.display());
        false
    }

    pub fn autosave_file_draft(&self, stale: &[(PathBuf, PathBuf)]) -> Result<(DraftState, BTreeMap<PathBuf, Vec<u8>>), String> {
        let record = std::fs::read_to_string(self.autosave_bases()).unwrap_or_default();
        let (mut state, mut files) = (DraftState::default(), BTreeMap::new());
        let mut paired = stale.to_vec();
        let mut boards = BTreeMap::new();
        for (copy, source) in stale {
            if source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb"))
                && let (Some(locks), Some(file)) = (super::distance_sidecar(copy), super::distance_sidecar(source)) {
                if !stale.iter().any(|(_, target)| target == &file) {
                    if locks.try_exists().map_err(|error| error.to_string())? {
                        paired.push((locks, file.clone()));
                    } else if file.try_exists().map_err(|error| error.to_string())? {
                        return Err(format!("Missing distance recovery copy for '{}'.", source.display()));
                    }
                }
                boards.insert(file, copy);
            }
        }
        for (copy, source) in &paired {
            let bytes = match boards.get(source) {
                Some(board) => crate::core::distances::recovery_bytes(board, copy),
                None => std::fs::read(copy),
            }.map_err(|error| format!("{}: {error}", copy.display()))?;
            let relative = super::relative_to_project(&self.project, source).unwrap_or_else(|| source.to_string_lossy().into_owned());
            let key = source.to_string_lossy();
            let about: Vec<&str> = record.lines().filter_map(|line| line.rsplit_once('\t')).find(|(_, known)| *known == key).map(|(about, _)| about.split('\t').collect()).unwrap_or_default();
            let base = std::fs::read(source).ok().map(|bytes| hash256_hex_string(&bytes)).unwrap_or_default();
            match about[..] {
                [held, under, kind] if held == hash256_hex_string(&bytes) && under == base => state.route_candidate |= kind == ROUTE_CANDIDATE,
                _ => state.changed.push(relative.clone()),
            }
            state.files.push(relative);
            files.insert(source.clone(), bytes);
        }
        state.route_candidate |= self.matches_the_route_manifest(|board| files.get(&self.project.join(board)).cloned());
        Ok((state, files))
    }

    pub fn restore_offer(&self, offer: &RecoveryOffer, expected: &BTreeMap<String, Option<String>>) -> Result<(), String> {
        let _lock = self.lock_offer(offer, expected)?;
        self.restore_locked(&offer.head, &offer.left_alone, Some(expected))
    }

    pub(super) fn disk_matches(&self, expected: &BTreeMap<String, Option<String>>) -> bool {
        self.blobs_on_disk(expected.keys()).is_some_and(|disk| expected.iter().all(|(path, blob)| disk.get(path.as_str()) == blob.as_ref()))
    }

    pub fn files_of_the_offer(&self, offer: &RecoveryOffer) -> Vec<String> {
        let Some(held) = self.blobs(&offer.head) else { return Vec::new() };
        let Some(on_disk) = self.blobs_on_disk(held.keys()) else { return Vec::new() };
        held.iter().filter(|(path, blob)| !path.ends_with(VIEW_STATE_EXTENSION) && !offer.left_alone.contains(path) && on_disk.get(path.as_str()) != Some(blob)).map(|(path, _)| path.clone()).collect()
    }

    pub fn is_locked(&self) -> bool {
        self.history.join(".repo.lock").exists() || (cfg!(windows) && swap_lock_path(&self.history).exists())
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.git.succeeds(&["rev-parse", "--verify", "-q", &format!("refs/tags/{tag}")])
    }

    pub fn tag_head(&self, tag: &str) -> bool {
        self.git.run(&["update-ref", &format!("refs/tags/{tag}"), &self.head_hash()]).is_ok()
    }

    pub fn mark_the_files_on_disk_as_saved(&self, title: &str) -> bool {
        self.mark_as_saved(Vec::new(), &[], title)
    }

    pub fn saved_content(&self, path: &str) -> Option<Vec<u8>> {
        let mark = self.latest_marked_ancestor(&self.head_hash())?;
        self.blob(&format!("{mark}:{path}"))
    }

    pub(super) fn drop_what_a_save_has_written_since(&self, as_opened: &mut Vec<(String, String)>, edited: &[&str]) {
        let saves: Vec<BTreeMap<String, String>> = ["sch", "pcb"].iter().filter_map(|kind| self.blobs(&format!("refs/tags/Last_Save_{kind}"))).collect();
        let paths: Vec<String> = as_opened.iter().map(|(path, _)| path.clone()).collect();
        let Some(on_disk) = self.blobs_on_disk(paths.iter()) else { return };
        as_opened.retain(|(path, blob)| {
            let saved_since = !edited.contains(&path.as_str()) && on_disk.get(path.as_str()).is_some_and(|now| saves.iter().any(|save| save.get(path) == Some(now)));
            !saved_since && self.git.succeeds(&["cat-file", "-e", blob])
        });
    }

    pub fn mark_as_saved(&self, as_opened: Vec<(String, String)>, edited: &[&str], title: &str) -> bool {
        if !self.config.enabled || !is_project_directory(&self.project) || !self.init() {
            return false;
        }
        let Ok(_lock) = HistoryLock::acquire(&self.history) else { return false };
        self.mark_as_saved_locked(as_opened, edited, title)
    }

    fn mark_as_saved_locked(&self, mut as_opened: Vec<(String, String)>, edited: &[&str], title: &str) -> bool {
        self.drop_what_a_save_has_written_since(&mut as_opened, edited);
        if self.commit_holding_locked(&collect_project_files(&self.project), &as_opened, title) == SnapshotResult::Error {
            return false;
        }
        self.marked_saves().contains(&self.head_hash()) || self.tag_save_at_head("project")
    }
}
