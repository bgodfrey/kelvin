// Port of KiCad 10.0.8 common/eda_base_frame.cpp (the auto-save timer, doAutoSave, buildRecoveredFileName and CheckForAutosaveFiles) and common/dialogs/dialog_autosave_recovery.cpp.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::task::Poll;
use std::thread::JoinHandle;

use kelvin_engine::threads::{Job, Worker};
use std::time::SystemTime;

use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::project::backup::AutoBackup;
use kelvin_engine::project::lockfile::held_by_another_process_in;
use kelvin_engine::project::platform::{LocalTime, local_time};
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::common_settings::new_common_settings;
use kelvin_engine::vcs::{AUTOSAVE_BASELINE as BASELINE, AutosaveBlobs as Stored, HistoryConfig, HistoryFileData, HistoryManager, LocalHistory, RecoveryOffer, SaveJournal, autosave_snapshot as snapshot, autosave_write as write, commit_save_under_draft, keep_autosave_files_newer, keep_beside, project_file_names, relative_to_project as relative_to, saved_after_the_copy};
use crate::shell::feedback::Kind;
pub use kelvin_engine::vcs::restore_autosave_files as restore;

use rune::Waker;

use crate::shell::State;
use crate::shell::confirm::{Answer, Dialog, Icon, Reply, show};
use crate::shell::keymap::Action;
use crate::shell::open;

const RECOVERED_EXTENSIONS: [&str; 3] = ["kicad_sch", "kicad_pcb", "kicad_plan"];

#[derive(Default)]
pub struct AsOpened {
    documents: Option<JoinHandle<Stored>>,
    read: Option<Receiver<()>>,
    files: Vec<String>,
    settings: Option<Loaded>,
}

#[derive(Clone)]
struct Loaded {
    config: HistoryConfig,
    interval: i32,
    size_limit: u64,
}

const SETTINGS_LIFE: f64 = 30.0;
const PACK_RETRY: f64 = 600.0;

#[cfg(test)]
pub(crate) static SETTINGS_READ_ON: std::sync::Mutex<Vec<std::thread::ThreadId>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(crate) mod kill_point {
    use std::path::{Path, PathBuf};

    pub(crate) static STOP_BEFORE_THE_UNSAVED_DRAFT: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

    pub(crate) static THE_HISTORY_LOCK_IS_FREED_AFTER_THE_BASELINE: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

    pub(super) fn free_the_history_lock_after_the_baseline(dir: &Path) {
        if THE_HISTORY_LOCK_IS_FREED_AFTER_THE_BASELINE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|freed| freed == dir) {
            let _ = std::fs::remove_file(dir.join(".history").join(".repo.lock"));
        }
    }

    pub(super) fn stops_before_the_unsaved_draft(dir: &Path) -> bool {
        STOP_BEFORE_THE_UNSAVED_DRAFT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|stopped| stopped == dir)
    }
}

impl Loaded {
    fn read() -> Loaded {
        #[cfg(test)]
        SETTINGS_READ_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(std::thread::current().id());
        let mut common = new_common_settings();
        let _ = common.load_from_file(user_settings_dir().as_deref());
        let values = &common.values;
        Loaded {
            config: HistoryConfig::from_settings(values.auto_backup_enabled, values.auto_backup_format, values.auto_backup_location, HistoryConfig::default().user_settings),
            interval: values.system_local_history_debounce,
            size_limit: values.auto_backup_limit_total_size,
        }
    }
}

impl AsOpened {
    pub fn wait_until_read(&mut self) {
        if let Some(read) = self.read.take() {
            let _ = read.recv();
        }
    }
}

pub fn as_opened(engine: &Engine, in_the_app: bool) -> AsOpened {
    let directory = &engine.design().dir;
    let settings = Loaded::read();
    let history = LocalHistory::with_config(&directory, settings.config.clone());
    if !in_the_app || !settings.config.enabled || !history.init() {
        return AsOpened { settings: Some(settings), ..AsOpened::default() };
    }
    let names: Vec<(String, PathBuf)> = documents(engine).into_iter().filter_map(|file| Some((relative_to(&directory, &file)?, file))).collect();
    let (done, read) = channel();
    let documents = std::thread::Builder::new()
        .name("history-open".into())
        .spawn(move || {
            history.sweep_baseline_copies();
            let baselines: Vec<_> = names.into_iter().filter_map(|(name, file)| Some((name, history.baseline_of(&file)?))).collect();
            let _ = done.send(());
            baselines.into_iter().filter_map(|(name, baseline)| Some((name, history.store_baseline(baseline)?))).collect()
        })
        .ok();
    AsOpened { documents, read: Some(read), files: project_file_names(&directory), settings: Some(settings) }
}

fn stored(taken: Option<JoinHandle<Stored>>) -> Option<Stored> {
    taken.map(|taken| taken.join().unwrap_or_default())
}

#[derive(Default)]
pub struct Autosave {
    due: Option<f64>,
    done_at_revision: Option<u64>,
    ticks: u64,
    ticks_at_save: u64,
    writing: Option<Job<bool>>,
    writer: Option<Worker>,
    history: Option<Worker>,
    packer: Option<Worker>,
    packing: Option<(Job<()>, Arc<AtomicBool>)>,
    pack_after: f64,
    writing_for_tick: bool,
    failed: bool,
    reported: bool,
    unmarked: Option<JoinHandle<Stored>>,
    files_at_open: Arc<[String]>,
    pub(crate) copied_at: Option<SystemTime>,
    settings: Option<Loaded>,
    reading: Option<Receiver<Loaded>>,
    read_at: f64,
    checking: Option<Checking>,
    unanswered: bool,
    asked: Vec<(PathBuf, PathBuf)>,
    next_title: Option<String>,
    pub(crate) restoring: Option<RecoveryCopy>,
}

#[derive(Default)]
pub(crate) struct RecoveryCopy {
    done: Option<Receiver<bool>>,
    of: (u64, u64),
}

struct Checking {
    found: Receiver<Found>,
    directory: PathBuf,
    then: Box<dyn FnOnce(&mut State, bool)>,
}

type CheckedOffer = (RecoveryOffer, std::collections::BTreeMap<String, Option<String>>);

struct Found {
    history: LocalHistory,
    offer: Option<CheckedOffer>,
}

pub struct JournalJob {
    dir: PathBuf,
    config: HistoryConfig,
    written: Vec<PathBuf>,
    running: Option<Job<bool>>,
}

impl JournalJob {
    pub fn start(self) -> Option<SaveJournal> {
        if let Some(running) = self.running {
            let _ = running.join();
        }
        LocalHistory::with_config(&self.dir, self.config).start_save_journal(&self.written)
    }
}

fn look_for_a_crash(config: HistoryConfig, directory: &Path) -> Found {
    let history = LocalHistory::with_config(directory, config.clone());
    let offer = history.checked_recovery_offer().filter(|_| config.enabled);
    Found { history, offer }
}

impl Autosave {
    #[cfg(test)]
    pub(crate) fn as_files_for_tests(&mut self) {
        let mut config = HistoryConfig::load();
        config.enabled = false;
        self.settings = Some(Loaded { config, interval: 1, size_limit: 0 });
    }

    fn finish(&mut self) {
        if let Some(writing) = self.writing.take() {
            if !writing.is_finished() {
                kelvin_engine::frame_guard::touch("wait for a thread", || "the autosave".into());
            }
            let written = writing.join().unwrap_or(false);
            if std::mem::take(&mut self.writing_for_tick) {
                self.failed |= !written;
                self.reported &= !written;
                if !written {
                    self.done_at_revision = None;
                }
            }
        }
    }

    pub fn engine_replaced(&mut self) {
        self.finish();
        self.done_at_revision = None;
        self.due = None;
    }

    pub(crate) fn unanswered(&self) -> bool {
        self.unanswered
    }

    fn answered(&mut self, cancelled: bool) {
        self.unanswered = cancelled;
        if !cancelled {
            self.asked.clear();
            self.due = None;
            self.done_at_revision = None;
            self.reported = false;
        }
    }

    pub fn title_next_save(&mut self, title: String) {
        self.next_title = Some(title);
    }

    pub fn opened(&mut self, as_opened: AsOpened) {
        self.writer().warm();
        self.history().warm();
        self.unmarked = as_opened.documents;
        self.files_at_open = as_opened.files.into();
        self.settings = as_opened.settings;
        self.reading = None;
        self.done_at_revision = None;
        self.due = None;
        self.copied_at = None;
        self.restoring = None;
    }

    pub fn writer(&mut self) -> &mut Worker {
        self.writer.get_or_insert_with(|| Worker::new("kelvin-save"))
    }

    fn history(&mut self) -> &mut Worker {
        self.history.get_or_insert_with(|| Worker::new("kelvin-history"))
    }

    fn pack_beside_the_frame(&mut self, dir: PathBuf, now: f64) {
        let Loaded { config, size_limit, .. } = self.loaded();
        if self.packing.as_ref().is_some_and(|(packing, _)| !packing.is_finished()) {
            return;
        }
        if self.packing.take().is_some_and(|(_, failed)| failed.load(Ordering::Acquire)) {
            self.pack_after = now + PACK_RETRY;
        }
        if !config.enabled || size_limit == 0 || now < self.pack_after {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let packer = self.packer.get_or_insert_with(|| Worker::new("kelvin-history-pack"));
        let packing = packer.queue(move || {
            if LocalHistory::with_config(&dir, config).pack_loose_objects(size_limit / 4, &stopped).is_err() {
                stopped.store(true, Ordering::Release);
            }
        });
        self.packing = Some((packing, stop));
    }

    pub(crate) fn stop_packing(&mut self) {
        if let Some((packing, stop)) = self.packing.take() {
            stop.store(true, Ordering::Release);
            let _ = packing.join();
        }
    }

    fn take_running(&mut self) -> Option<Job<bool>> {
        self.writing_for_tick = false;
        self.writing.take()
    }

    pub(crate) fn writing_project(&self) -> bool {
        self.unmarked.as_ref().is_some_and(|work| !work.is_finished()) || self.writing.as_ref().is_some_and(|work| !work.is_finished())
    }

    fn writing(&mut self) -> bool {
        if self.writing.as_ref().is_some_and(Job::is_finished) {
            self.finish();
        }
        self.writing.is_some()
    }

    fn loaded(&mut self) -> Loaded {
        self.settings.get_or_insert_with(Loaded::read).clone()
    }

    fn config(&mut self) -> HistoryConfig {
        self.loaded().config
    }

    fn refresh_settings(&mut self, now: f64) -> bool {
        if let Some(reading) = &self.reading {
            match reading.try_recv() {
                Ok(loaded) => {
                    self.settings = Some(loaded);
                    self.reading = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.reading = None,
            }
        }
        if self.settings.is_none() || now - self.read_at < SETTINGS_LIFE {
            return false;
        }
        self.read_at = now;
        let (send, reading) = channel();
        kelvin_engine::threads::run_on_thread_or_here("autosave-settings", move || {
            let _ = send.send(Loaded::read());
        });
        self.reading = Some(reading);
        true
    }
}

impl Drop for Autosave {
    fn drop(&mut self) {
        self.finish();
        stored(self.unmarked.take());
    }
}

pub fn documents(engine: &Engine) -> Vec<PathBuf> {
    let design = engine.design();
    let screens = design.schematic.iter().flat_map(|_| (0..design.schematic().screens.len()).map(DocId::Screen));
    screens.chain(design.board.iter().map(|_| DocId::Board)).map(|doc| design.file(doc).to_path_buf()).chain(design.plan_file()).collect()
}

fn unsaved_documents(engine: &Engine) -> Vec<PathBuf> {
    let design = engine.design();
    let plan = design.plan_file().filter(|_| engine.modified().contains(&DocId::Board));
    engine.modified().iter().filter(|doc| matches!(doc, DocId::Screen(_) | DocId::Board)).map(|&doc| design.file(doc).to_path_buf()).chain(plan).collect()
}

fn project_state_files(engine: &Engine) -> Vec<PathBuf> {
    let project = engine.project.iter().flat_map(|project| [project.path.clone(), project.path.with_extension("kicad_prl")]);
    let tables = ["sym-lib-table", "fp-lib-table"].map(|table| engine.design().dir.join(table));
    project.chain(engine.design().drc_rules_file()).chain(tables).collect()
}

fn commit_save(dir: &Path, config: HistoryConfig, sources: Vec<PathBuf>, not_written: Vec<PathBuf>, baseline: Option<JoinHandle<Stored>>, tags: &[(&str, &str)], draft: Option<(kelvin_engine::vcs::AutosaveSnapshot, &[String])>) -> bool {
    let history = LocalHistory::with_config(dir, config.clone());
    let unmarked = history.mark_the_files_as_opened(stored(baseline));
    #[cfg(test)]
    kill_point::free_the_history_lock_after_the_baseline(dir);
    let mut manager = HistoryManager::new(history.clone());
    let root = dir.to_path_buf();
    let saver = move |_: &Path, data: &mut Vec<HistoryFileData>| {
        data.extend(sources.iter().filter_map(|source| {
            let relative_path = source.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");
            let (content, source_path) = match not_written.contains(source) {
                true => (unmarked.get(&relative_path).cloned().or_else(|| history.saved_content(&relative_path))?, None),
                false => (std::fs::read(source).ok()?, Some(source.clone())),
            };
            Some(HistoryFileData { relative_path, content, source_path, prettify: None })
        }));
    };
    manager.register_saver(1, Box::new(saver), Default::default());
    let Some(((title, tag), more)) = tags.split_first().map(|(first, more)| (*first, more)) else { return false };
    let marked = match draft {
        Some((draft, files_at_open)) => commit_save_under_draft(&mut manager, tags, draft, files_at_open),
        None => {
            let committed = manager.run_registered_savers_and_commit(title, tag);
            let history = LocalHistory::with_config(dir, config.clone());
            committed && more.iter().all(|(_, tag)| history.tag_save(tag))
        }
    };
    let history = LocalHistory::with_config(dir, config);
    if marked {
        manager.wait_for_pending_save();
        history.drop_save_journal();
    }
    marked
}

fn project_folder(directory: &Path) -> String {
    directory.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn after_crash(s: &mut State, history: LocalHistory, checked: CheckedOffer, directory: &Path, then: impl FnOnce(&mut State, bool) + 'static) {
    let folder = project_folder(directory);
    let of = if folder.is_empty() { String::new() } else { format!(" of {folder}") };
    let offer = &checked.0;
    let later = kept_beside(directory, Some(offer.autosaved));
    let autosaved = stamp(Some(offer.autosaved));
    let saved = stamp(Some(offer.saved));
    let changed_since = offer.changed_since.clone();
    let answer = move |s: &mut State, answer: Answer| {
        let result = match answer.reply {
            Reply::Yes => history.restore_offer(&checked.0, &checked.1),
            Reply::No => history.decline_offer(&checked.0, &checked.1),
            Reply::Ok | Reply::Cancel => return then(s, true),
        };
        if let Err(error) = result {
            let error = if error.contains(&checked.0.head) { error } else { format!("{error}\nDraft snapshot: {}", checked.0.head) };
            then(s, true);
            s.say(Kind::Refusal { near: None }, "Auto-save recovery", error);
        } else {
            then(s, false);
        }
    };
    let dialog = if !changed_since.is_empty() {
        let what_happened = |changed: &Option<SystemTime>| changed.map_or_else(|| "deleted; restoring brings it back".to_owned(), |changed| format!("changed {}", stamp(Some(changed))));
        let files: Vec<String> = changed_since.iter().map(|(file, changed)| format!("{file}\n      {}", what_happened(changed))).collect();
        Dialog::new("Recover unsaved changes", &format!("An auto-save{of} holds changes that were never saved, but restoring it would also replace project files that changed outside it."), answer)
            .extra(&format!("Auto-saved   {autosaved}\n\nKeeping the current files changes nothing; the auto-save stays in the local history. Restoring puts the auto-saved copies over the files below and keeps a copy of the current files in the local history.\n\n{}{later}", files.join("\n")))
            .icon(Icon::Warning)
            .buttons(&[(Reply::No, "Keep Current Files"), (Reply::Yes, "Restore Auto-save")], Some(Reply::No))
            .destructive(Reply::Yes)
    } else {
        Dialog::new("Recover unsaved changes", &format!("Kelvin found unsaved changes{of} from your last session that are newer than the saved project files."), answer)
            .extra(&format!("Auto-saved   {autosaved}\nProject files last saved   {saved}\n\nThis can happen if your previous session ended unexpectedly.\n\nRestore brings back the auto-saved changes. Discard keeps the project files as last saved.{later}"))
            .icon(Icon::Question)
            .buttons(&[(Reply::Yes, "Restore"), (Reply::No, "Discard")], Some(Reply::Yes))
            .destructive(Reply::No)
    };
    show(s, dialog);
}

fn written(time: LocalTime) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", time.year, time.month, time.day, time.hour, time.minute, time.second)
}

fn keep_project_file(dir: &Path, path: &Path, config: HistoryConfig) -> bool {
    match path.try_exists() {
        Ok(true) => {}
        Ok(false) => return true,
        Err(_) => return false,
    }
    let Some(relative_path) = relative_to(dir, path) else { return false };
    let file = HistoryFileData { relative_path, source_path: Some(path.to_path_buf()), ..HistoryFileData::default() };
    let enabled = config.enabled;
    let mut manager = HistoryManager::new(LocalHistory::with_config(dir, config));
    manager.register_saver(1, Box::new(move |_, data| data.push(file.clone())), Default::default());
    match enabled {
        true => manager.run_registered_savers_and_commit("Before a plugin replaced text variables", "") && manager.wait_for_pending_save(),
        false => manager.run_registered_savers_as_autosave_files(),
    }
}

pub(crate) fn stamp(time: Option<SystemTime>) -> String {
    time.map_or_else(|| "(missing)".to_owned(), |time| written(local_time(time)))
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

pub fn recovered_file_name(source: &Path, stamp: &str) -> PathBuf {
    let name = source.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let extension = source.extension().map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
    let candidate = |suffix: String| source.with_file_name(format!("{name}.recovered.{stamp}{suffix}{extension}"));
    let mut recovered = candidate(String::new());
    let mut sequence = 1;
    while recovered.exists() || (source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb"))
        && kelvin_engine::vcs::distance_sidecar(&recovered).is_some_and(|path| path.exists())) {
        recovered = candidate(format!(".{sequence}"));
        sequence += 1;
    }
    recovered
}

fn kept_beside(directory: &Path, draft: Option<SystemTime>) -> String {
    let wanted = |name: &String| name.contains(".recovered.") && (name.ends_with(".kicad_sch") || name.ends_with(".kicad_pcb"));
    let mut names: Vec<String> = project_file_names(directory).into_iter().filter(|name| wanted(name) && modified(&directory.join(name)) > draft).collect();
    names.sort();
    if names.is_empty() { String::new() } else { format!("\n\nUnsaved work of a later session is kept in its own files:\n{}", names.join("\n")) }
}

fn file_stamp(time: Option<SystemTime>) -> String {
    stamp(time).replace(['-', ':'], "").replace(' ', "_")
}

pub fn keep_current(stale: &[(PathBuf, PathBuf)]) {
    for (autosave, source) in stale {
        if source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb"))
            && let Some(locks) = kelvin_engine::vcs::distance_sidecar(autosave)
            && locks.parent().is_some_and(|parent| !parent.is_symlink()) {
            let _ = std::fs::remove_file(locks);
        }
        let _ = std::fs::remove_file(autosave);
    }
}

pub fn keep_both(stale: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (autosave, source) in stale {
        let target = recovered_file_name(source, &file_stamp(modified(autosave)));
        if source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb"))
            && kelvin_engine::vcs::distance_sidecar(source).is_some_and(|file| file.exists())
            && !kelvin_engine::vcs::distance_sidecar(autosave).is_some_and(|file| file.exists()) {
            failures.push(format!("Missing distance recovery copy for '{}'.", source.display()));
            continue;
        }
        failures.extend(restore(&[(autosave.clone(), target)]));
    }
    failures
}

fn keep_what_was_saved_since(stale: Vec<(PathBuf, PathBuf)>) -> (Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let mut failures = Vec::new();
    let kept = |(copy, source): &(PathBuf, PathBuf)| {
        if !saved_after_the_copy(copy, source) {
            return true;
        }
        let target = recovered_file_name(source, &file_stamp(modified(source)));
        let sidecar = kelvin_engine::vcs::distance_sidecar(source).filter(|file| file.exists()).zip(kelvin_engine::vcs::distance_sidecar(&target));
        let failed = std::iter::once((source.clone(), target)).chain(sidecar).find_map(|(from, to)| kelvin_engine::atomic_file::copy(&from, &to).err().map(|error| format!("Not restored: the saved version of '{}' could not be kept. {error}", from.display())));
        let keeps = failed.is_none();
        failures.extend(failed);
        keeps
    };
    let stale = stale.into_iter().filter(kept).collect();
    (stale, failures)
}

fn rows(stale: &[(PathBuf, PathBuf)]) -> Vec<String> {
    stale.iter().map(|(autosave, source)| format!("{}   saved {}   copy {}", source.file_name().unwrap_or_default().to_string_lossy(), stamp(modified(source)), stamp(modified(autosave)))).collect()
}

impl State {
    pub fn autosave_tick(&mut self, now: f64) -> bool {
        if self.tour.is_some() {
            return false;
        }
        if self.take_autosave_check() {
            return true;
        }
        if self.autosave.refresh_settings(now)
            && let Some(engine) = &self.engine
        {
            self.autosave.pack_beside_the_frame(engine.design().dir.clone(), now);
        }
        if self.autosave.writing() {
            return false;
        }
        if std::mem::take(&mut self.autosave.failed) && !std::mem::replace(&mut self.autosave.reported, true) {
            let save = self.keymap.caps(Action::Save).join(if cfg!(target_os = "macos") { "" } else { "+" });
            self.say(Kind::Refusal { near: None }, "Autosave failed", format!("Kelvin could not write its recovery copy of your unsaved changes. Save with {save} to keep them."));
            return true;
        }
        if self.carrying_placement() || self.engine.as_ref().is_some_and(Engine::first_save_backup_running) {
            return false;
        }
        let Some(engine) = self.engine.as_ref().filter(|engine| !engine.drafting() && engine.poisoned().is_none()) else { return false };
        let revision = engine.revision();
        if engine.modified().is_empty() || self.autosave.done_at_revision == Some(revision) {
            self.autosave.due = None;
            return false;
        }
        match self.autosave.due {
            None => {
                let interval = self.autosave.loaded().interval;
                self.autosave.due = (interval > 0).then(|| now + f64::from(interval));
                false
            }
            Some(due) if now >= due => {
                self.autosave.due = None;
                self.autosave.done_at_revision = Some(revision);
                if self.autosave.unanswered {
                    if std::mem::replace(&mut self.autosave.reported, true) {
                        return false;
                    }
                    self.say(Kind::Info, "Auto-save is paused", "The recovery question of this project has no answer yet, and an auto-save would replace the copy that it is about. Save to keep your changes; the question comes back when you open the project again.");
                    return true;
                }
                let snapshot = snapshot(engine);
                if snapshot.files.is_empty() {
                    return false;
                }
                self.autosave.ticks += 1;
                let baseline = self.autosave.unmarked.take();
                let files_at_open = self.autosave.files_at_open.clone();
                let config = self.autosave.config();
                self.autosave.writing = Some(self.autosave.history().queue(move || write(snapshot, &config, stored(baseline), &files_at_open)));
                self.autosave.writing_for_tick = true;
                self.autosave.copied_at = Some(SystemTime::now());
                false
            }
            Some(_) => false,
        }
    }

    pub fn save_journal_job<'a>(&mut self, files: &[PathBuf], later: impl Iterator<Item = &'a Path>) -> Option<JournalJob> {
        let mut config = self.autosave.config();
        config.enabled &= !self.autosave.unanswered;
        let engine = self.engine.as_ref()?;
        let later: Vec<&Path> = later.collect();
        let written: Vec<PathBuf> = files.iter().filter(|file| !later.contains(&file.as_path())).cloned().collect();
        self.autosave.ticks_at_save = self.autosave.ticks;
        Some(JournalJob { dir: engine.design().dir.clone(), config, written, running: self.autosave.take_running() })
    }

    pub fn autosave_saved(&mut self, saved: &[PathBuf]) {
        let previous = self.autosave.take_running();
        let Some(engine) = self.engine.as_ref() else {
            self.autosave.writing = previous;
            return;
        };
        let sources = documents(engine);
        let state_files = project_state_files(engine);
        let dir = engine.design().dir.clone();
        let config = self.autosave.config();
        self.autosave.due = None;
        if !engine.modified().is_empty() {
            self.autosave.done_at_revision = None;
        }
        let newer: Vec<PathBuf> = if self.autosave.ticks == self.autosave.ticks_at_save {
            Vec::new()
        } else {
            unsaved_documents(engine)
        };
        let commits = config.enabled && !saved.is_empty();
        let agent_title = self.autosave.next_title.take();
        if saved.is_empty() || self.autosave.unanswered {
            keep_autosave_files_newer(&self.autosave.asked, saved);
            self.autosave.writing = previous;
            return;
        }
        let baseline = commits.then(|| self.autosave.unmarked.take()).flatten();
        let unsaved = ((commits || !newer.is_empty()) && !engine.modified().is_empty() && !engine.drafting() && !self.carrying_placement()).then(|| snapshot(engine));
        let files_at_open = self.autosave.files_at_open.clone();
        let plan = engine.design().plan_file().filter(|plan| saved.contains(&plan.with_extension("kicad_pcb")) && !engine.modified().contains(&DocId::Board));
        let saved = saved.to_vec();
        let work = move || {
            if let Some(previous) = previous {
                let _ = previous.join();
            }
            let forget: Vec<PathBuf> = saved.iter().chain(&plan).filter(|file| sources.contains(file) && !newer.contains(file)).cloned().collect();
            if !forget.is_empty() {
                HistoryManager::new(LocalHistory::with_config(&dir, config.clone())).remove_autosave_files_of(&forget);
            }
            if !commits {
                return unsaved.is_none_or(|unsaved| write(unsaved, &config, None, &files_at_open));
            }
            let not_written: Vec<PathBuf> = sources.iter().filter(|source| !saved.contains(source)).cloned().collect();
            let mut history_files = sources;
            history_files.extend(state_files);
            let others: Vec<PathBuf> = saved.iter().filter(|file| !history_files.contains(file)).cloned().collect();
            history_files.extend(others);
            let mut tags: Vec<(&str, &str)> = [("kicad_pcb", "PCB Save", "pcb"), ("kicad_sch", "SCH Save", "sch")]
                .into_iter()
                .filter(|(extension, ..)| saved.iter().any(|file| file.extension().is_some_and(|ext| ext == *extension)))
                .map(|(_, title, tag)| (title, tag))
                .collect();
            if tags.is_empty() {
                tags.push(("Project Save", "project"));
            }
            if let Some(title) = &agent_title {
                tags[0].0 = title;
            }
            let (draft, unsaved) = match unsaved {
                Some(snapshot) if !snapshot.files.is_empty() => (Some(snapshot), None),
                other => (None, other),
            };
            let draft = draft.map(|snapshot| (snapshot, &files_at_open[..]));
            let committed = commit_save(&dir, config.clone(), history_files, not_written, baseline, &tags, draft);
            #[cfg(test)]
            if kill_point::stops_before_the_unsaved_draft(&dir) {
                return committed;
            }
            if let Some(unsaved) = unsaved {
                write(unsaved, &config, None, &files_at_open);
            }
            committed
        };
        self.autosave.writing = Some(self.autosave.history().queue(work));
    }

    #[cfg(test)]
    pub(crate) fn finish_autosave_for_test(&mut self) {
        self.autosave.finish();
    }

    pub(crate) fn run_autosave(&mut self, config: &HistoryConfig) -> bool {
        if self.autosave.unanswered || self.engine.as_ref().is_some_and(|engine| engine.poisoned().is_some()) {
            return false;
        }
        self.autosave.finish();
        let Some(snapshot) = self.engine.as_ref().map(snapshot) else { return false };
        let baseline = self.autosave.unmarked.take_if(|_| !snapshot.files.is_empty());
        write(snapshot, config, stored(baseline), &self.autosave.files_at_open)
    }

    pub(crate) fn recovery_copy(&mut self, copy: &mut RecoveryCopy, project_file: bool) -> Poll<bool> {
        if !self.autosave.writing() {
            self.finish_placement_for_save();
            let of = (self.engine_nonce, self.engine.as_ref().map_or(0, Engine::revision));
            if let Some(done) = copy.done.take() {
                let kept = done.try_recv().unwrap_or(false);
                if !kept || copy.of == of {
                    return Poll::Ready(kept);
                }
            }
            let config = self.autosave.config();
            let Some(engine) = self.engine.as_ref() else { return Poll::Ready(true) };
            let unsaved = engine.modified().iter().any(|doc| matches!(doc, DocId::Screen(_) | DocId::Board));
            let project = engine.project.as_ref().filter(|_| project_file).map(|project| project.path.clone());
            if !unsaved && project.is_none() {
                return Poll::Ready(true);
            }
            if unsaved && (self.autosave.unanswered || engine.poisoned().is_some()) {
                return Poll::Ready(false);
            }
            let dir = engine.design().dir.clone();
            let snapshot = unsaved.then(|| snapshot(engine));
            let baseline = self.autosave.unmarked.take_if(|_| snapshot.as_ref().is_some_and(|snapshot| !snapshot.files.is_empty()));
            let files_at_open = self.autosave.files_at_open.clone();
            let (send, done) = channel();
            self.autosave.writing = Some(self.autosave.history().queue(move || {
                let kept = project.is_none_or(|project| keep_project_file(&dir, &project, config.clone()))
                    && snapshot.is_none_or(|snapshot| write(snapshot, &config, stored(baseline), &files_at_open));
                let _ = send.send(kept);
                kept
            }));
            *copy = RecoveryCopy { done: Some(done), of };
        }
        if let Some(waker) = self.waker.clone() {
            drop(self.autosave.history().queue(move || waker()));
        }
        Poll::Pending
    }

    pub(crate) fn wait_for_the_history(&mut self) {
        self.autosave.finish();
        if let Some(engine) = self.engine.as_mut() {
            engine.wait_for_first_save_backup();
        }
    }

    pub fn close_autosave(&mut self, keep_unsaved: bool) {
        self.autosave.stop_packing();
        self.finish_placement_for_save();
        self.autosave.finish();
        if let Some(product) = self.product.as_mut().filter(|_| !keep_unsaved) {
            product.discard();
        }
        let Some(engine) = self.engine.as_mut() else { return };
        engine.wait_for_first_save_backup();
        let config = self.autosave.config();
        if keep_unsaved {
            if self.autosave.unanswered {
                self.keep_beside_the_draft();
            } else {
                self.run_autosave(&config);
            }
            return;
        }
        let Some(engine) = self.engine.as_ref() else { return };
        if self.manager.edited_by_another_process(&engine.design().dir) {
            return;
        }
        let history = LocalHistory::with_config(&engine.design().dir, config);
        if self.autosave.unanswered {
            return;
        }
        HistoryManager::new(history.clone()).remove_autosave_files_of(&unsaved_documents(engine));
        if self.engine.as_ref().is_some_and(|engine| crate::shell::workspace::another_tab_holds(self, &engine.design().dir)) {
            return;
        }
        history.close_project(AutoBackup::load().limit_total_size);
        if history.recovery_offer().is_some() {
            history.mark_the_files_on_disk_as_saved(BASELINE);
        }
    }

    fn keep_beside_the_draft(&self) {
        let Some(engine) = self.engine.as_ref().filter(|engine| engine.poisoned().is_none()) else { return };
        let now = file_stamp(Some(SystemTime::now()));
        for error in keep_beside(snapshot(engine), |file| recovered_file_name(file, &now)) {
            eprintln!("kelvin: the unsaved work could not be kept: {error}");
        }
    }

    pub fn open_project(&mut self, path: PathBuf, waker: Waker) {
        self.finish_saving();
        let directory = if path.is_dir() { path.clone() } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
        if crate::embed::on() {
            return self.open_and_then_ask(path, &directory, waker);
        }
        self.check_autosave(&directory, move |s, cancelled| {
            if cancelled {
                crate::project_manager::close_current(s);
                crate::project_manager::launch(s);
            } else {
                s.opening = open::spawn(path, s.look(), waker, s.ui.now);
            }
        });
    }

    fn open_and_then_ask(&mut self, path: PathBuf, directory: &Path, waker: Waker) {
        self.opening = open::spawn(path, self.look(), waker, self.ui.now);
        self.autosave.unanswered = true;
        self.check_autosave(directory, |s, cancelled| {
            s.autosave.answered(cancelled);
            s.start_first_save_backup();
        });
    }

    pub fn check_autosave(&mut self, directory: &Path, then: impl FnOnce(&mut State, bool) + 'static) {
        self.autosave.finish();
        self.autosave.checking = None;
        if crate::shell::workspace::another_tab_holds(self, directory) {
            return then(self, false);
        }
        if self.manager.held_elsewhere || held_by_another_process_in(directory) {
            self.say(Kind::Info, "Project is open elsewhere", "Another Kelvin is editing it, so its unsaved changes are not offered here.");
            return then(self, false);
        }
        let config = self.autosave.config();
        if self.waker.is_none() || rune::is_headless() {
            let found = look_for_a_crash(config, directory);
            return self.after_the_check(directory.to_path_buf(), found, Box::new(then));
        }
        let (send, found) = channel();
        let (waker, searched) = (self.waker.clone(), directory.to_path_buf());
        kelvin_engine::threads::run_on_thread_or_here("autosave-check", move || {
            let _ = send.send(look_for_a_crash(config, &searched));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.autosave.checking = Some(Checking { found, directory: directory.to_path_buf(), then: Box::new(then) });
    }

    pub(crate) fn take_autosave_check(&mut self) -> bool {
        let Some(checking) = &self.autosave.checking else { return false };
        let found = match checking.found.try_recv() {
            Ok(found) => Some(found),
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        let Some(Checking { directory, then, .. }) = self.autosave.checking.take() else { return false };
        match found {
            Some(found) => self.after_the_check(directory, found, then),
            None => then(self, false),
        }
        true
    }

    fn after_the_check(&mut self, directory: PathBuf, found: Found, then: Box<dyn FnOnce(&mut State, bool)>) {
        match found.offer {
            Some(offer) => {
                if self.autosave.unanswered {
                    found.history.keep_the_question(&offer.0);
                }
                let asked = directory.clone();
                after_crash(self, found.history, offer, &asked, move |s, cancelled| {
                if cancelled {
                    then(s, true);
                } else {
                    s.check_autosave_files(&directory, then);
                }
            })
            }
            None => self.check_autosave_files(&directory, then),
        }
    }

    fn check_autosave_files(&mut self, directory: &Path, then: impl FnOnce(&mut State, bool) + 'static) {
        let manager = HistoryManager::new(LocalHistory::with_config(directory, self.autosave.config()));
        let stale = manager.find_stale_autosave_files(&RECOVERED_EXTENSIONS);
        if stale.is_empty() {
            then(self, false);
            return;
        }
        if self.autosave.unanswered {
            self.autosave.asked = stale.clone();
        }
        let rows = rows(&stale);
        let since: Vec<String> = stale.iter().filter(|(copy, source)| saved_after_the_copy(copy, source)).filter_map(|(_, source)| relative_to(directory, source)).collect();
        let draft = if since.is_empty() { stale.iter().filter_map(|(copy, _)| modified(copy)).max() } else { None };
        let mut later = kept_beside(directory, draft);
        if !since.is_empty() {
            later.push_str(&format!("\n\nSaved again after the copy was made; Restore keeps that version in a file of its own:\n{}", since.join("\n")));
        }
        let place = project_folder(directory);
        let place = if place.is_empty() { String::new() } else { format!(" in {place}") };
        let dialog = Dialog::new("Recover auto-saved files", &format!("Kelvin found auto-saved copies{place} that are newer than the saved files.{later}"), move |s, answer| {
            let stale: Vec<(PathBuf, PathBuf)> = answer.marked.iter().map(|&index| stale[index].clone()).collect();
            let failures = match answer.reply {
                Reply::Yes => {
                    let (stale, mut failures) = keep_what_was_saved_since(stale);
                    failures.extend(restore(&stale));
                    failures
                }
                Reply::No => {
                    keep_current(&stale);
                    Vec::new()
                }
                Reply::Ok => keep_both(&stale),
                Reply::Cancel => Vec::new(),
            };
            if let Some(failure) = failures.first() {
                s.say(Kind::Refusal { near: None }, "Auto-save recovery", failure);
            }
            then(s, answer.reply == Reply::Cancel);
        })
        .icon(Icon::Question)
        .buttons(&[(Reply::Yes, "Restore Auto-saved"), (Reply::No, "Keep Current"), (Reply::Ok, "Keep Both"), (Reply::Cancel, "Cancel Open")], Some(Reply::No))
        .destructive(Reply::Yes)
        .checklist(rows)
        .cancel_means_cancel(true);
        show(self, dialog);
    }
}

pub mod scenes {
    use super::*;

    pub fn recovery(s: &mut State) {
        let Some(directory) = s.engine.as_ref().map(|engine| engine.design().dir.clone()) else { return };
        s.check_autosave(&directory, |_, _| {});
    }

    fn offered(s: &mut State, changed_since: Vec<(String, Option<SystemTime>)>) {
        let Some(directory) = s.engine.as_ref().map(|engine| &engine.design().dir) else { return };
        let at = |seconds: u64| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        let offer = RecoveryOffer { head: String::new(), autosaved: at(1_796_400_000), saved: at(1_796_398_200), changed_since, left_alone: Vec::new() };
        let directory = directory.clone();
        after_crash(s, LocalHistory::with_config(&directory, HistoryConfig::load()), (offer, Default::default()), &directory, |_, _| {});
    }

    pub fn unsaved_after_crash(s: &mut State) {
        offered(s, Vec::new());
    }

    pub fn unsaved_over_newer_files(s: &mut State) {
        let changed = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_796_403_600);
        offered(s, ["jetson-agx-thor-baseboard.kicad_pcb", "jetson-agx-thor-baseboard.kicad_pro"].map(|file| (file.to_owned(), Some(changed))).to_vec());
    }

    pub fn recovery_none_checked(s: &mut State) {
        recovery(s);
        crate::shell::confirm::mark_rows(s, None, false);
    }

    pub fn cancel_open(s: &mut State) {
        let Some(directory) = s.engine.as_ref().map(|engine| engine.design().dir.clone()) else { return };
        s.switch_project(None);
        s.workspace = Box::default();
        s.open_project(directory.join("pic_programmer.kicad_pro"), std::sync::Arc::new(|| {}));
        if s.confirm.is_open() {
            crate::shell::confirm::answer(s, crate::shell::confirm::Reply::Cancel);
            if s.engine.is_none() && crate::project_manager::welcome_shown(s) {
                crate::project_manager::welcome::stage_demo_cards(s);
            }
        }
    }
}

#[cfg(test)]
mod tests;
