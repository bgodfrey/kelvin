use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::archiver;
use super::backup::{self, AutoBackup, BackupFormat, BackupLocation};
use super::platform::LocalTime;
use crate::vcs::{HistoryConfig, LocalHistory, local_history_dir};

const MARK: &str = "-before-kelvin-";
const HISTORY_TAG: &str = "Save_before-kelvin_1";
const HISTORY_TITLE: &str = "Before Kelvin's first save";
const LOCK_PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub struct BackupFailed {
    pub folder: PathBuf,
    pub cause: String,
}

type Outcome = Result<(), BackupFailed>;

#[derive(Debug, Default)]
pub struct FirstSave(Stage);

#[derive(Debug, Default)]
enum Stage {
    #[default]
    Due,
    Running(Arc<AtomicBool>, JoinHandle<Outcome>),
    Ready(Outcome),
    Done,
}

fn take(project: &Path) -> Outcome {
    backup_before_first_save(project, &AutoBackup::load(), LocalTime::now()).map(drop)
}

fn joined(project: &Path, running: JoinHandle<Outcome>) -> Outcome {
    running.join().unwrap_or_else(|_| Err(BackupFailed { folder: project.to_path_buf(), cause: "the backup stopped before it finished".to_owned() }))
}

impl FirstSave {
    pub fn start(&mut self, project: PathBuf, done: impl FnOnce() + Send + 'static) {
        if !matches!(self.0, Stage::Due) {
            return;
        }
        let finished = Arc::new(AtomicBool::new(false));
        let flag = finished.clone();
        let running = std::thread::Builder::new().name("kelvin-first-save-backup".into()).spawn(move || {
            let outcome = take(&project);
            flag.store(true, Ordering::Release);
            done();
            outcome
        });
        if let Ok(running) = running {
            self.0 = Stage::Running(finished, running);
        }
    }

    pub fn skip(&mut self) {
        self.0 = Stage::Done;
    }

    pub fn running(&self) -> bool {
        matches!(&self.0, Stage::Running(finished, _) if !finished.load(Ordering::Acquire))
    }

    pub fn wait(&mut self) {
        self.0 = match std::mem::replace(&mut self.0, Stage::Done) {
            Stage::Running(_, running) => Stage::Ready(joined(Path::new(""), running)),
            other => other,
        };
    }

    pub fn complete(&mut self, project: &Path) -> Outcome {
        match std::mem::replace(&mut self.0, Stage::Done) {
            Stage::Due => take(project),
            Stage::Running(_, running) => joined(project, running),
            Stage::Ready(outcome) => outcome,
            Stage::Done => Ok(()),
        }
    }
}

fn links_a_project_file(directory: &Path) -> bool {
    archiver::files_to_archive(directory, false).iter().any(|(name, path)| name.contains(".kicad_") && std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()))
}

fn into_local_history(directory: &Path, location: BackupLocation) -> Option<PathBuf> {
    if links_a_project_file(directory) {
        return None;
    }
    let config = history_config(location);
    let history = LocalHistory::with_config(directory, config.clone());
    if history.recovery_offer().is_some() {
        return None;
    }
    let asked = Instant::now();
    while !history.mark_the_files_on_disk_as_saved(HISTORY_TITLE) {
        if !history.is_locked() || asked.elapsed() > LOCK_PATIENCE {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    history.tag_head(HISTORY_TAG).then(|| local_history_dir(&config, directory))
}

fn history_config(location: BackupLocation) -> HistoryConfig {
    let location = match location {
        BackupLocation::ProjectDir => 0,
        BackupLocation::UserDir => 1,
    };
    HistoryConfig::from_settings(true, 0, location, HistoryConfig::default().user_settings)
}

fn already_in_local_history(directory: &Path, location: BackupLocation) -> bool {
    LocalHistory::with_config(directory, history_config(location)).has_tag(HISTORY_TAG)
}

fn zip_copy(folder: &Path, prefix: &str) -> Option<PathBuf> {
    std::fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        (name.starts_with(prefix) && name.ends_with(".zip")).then(|| entry.path())
    })
}

pub fn existing_copy(project: &Path, location: BackupLocation) -> Option<PathBuf> {
    let directory = project.parent()?;
    let folder = backup::backup_root(project, location)?;
    let stem = project.file_stem()?.to_string_lossy();
    let prefix = format!("{stem}{MARK}");
    if let Some(copy) = zip_copy(&folder, &prefix)
        && let Ok(bytes) = std::fs::read(&copy)
        && let Ok(entries) = super::zip::entries(&bytes)
        && entries.iter().any(|entry| entry.name == project.file_name().unwrap_or_default().to_string_lossy())
        && entries.iter().any(|entry| entry.name == format!("{stem}.kicad_pcb"))
    {
        return Some(copy);
    }
    already_in_local_history(directory, location).then(|| local_history_dir(&history_config(location), directory))
}

pub fn backup_before_first_save(project_file: &Path, settings: &AutoBackup, now: LocalTime) -> Result<Option<PathBuf>, BackupFailed> {
    if !settings.enabled || !project_file.is_file() {
        return Ok(None);
    }
    let (Some(folder), Some(directory), Some(stem)) = (backup::backup_root(project_file, settings.location), project_file.parent(), project_file.file_stem()) else {
        return Ok(None);
    };
    let prefix = format!("{}{MARK}", stem.to_string_lossy());
    if zip_copy(&folder, &prefix).is_some() {
        return Ok(None);
    }
    if settings.format == BackupFormat::Incremental {
        if already_in_local_history(directory, settings.location) {
            return Ok(None);
        }
        if let Some(history) = into_local_history(directory, settings.location) {
            return Ok(Some(history));
        }
    }
    zip_into(&folder, directory, &format!("{prefix}{}.zip", now.backup_stamp())).map(Some)
}

fn zip_into(folder: &Path, directory: &Path, name: &str) -> Result<PathBuf, BackupFailed> {
    let failed = |cause: String| BackupFailed { folder: folder.to_path_buf(), cause };
    std::fs::create_dir_all(folder).map_err(|error| failed(error.kind().to_string()))?;
    let target = folder.join(name);
    let reports = archiver::archive(directory, &target, false, false).map_err(|error| failed(error.to_string()))?;
    if let Some(cause) = backup::unread_files(reports, directory).into_iter().next() {
        let _ = std::fs::remove_file(&target);
        return Err(failed(cause));
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(enabled: bool, format: BackupFormat) -> AutoBackup {
        AutoBackup { enabled, format, location: BackupLocation::ProjectDir, limit_total_files: 0, limit_daily_files: 0, min_interval: 0, limit_total_size: 0 }
    }

    fn at(second: u32) -> LocalTime {
        LocalTime { year: 2026, month: 12, day: 4, hour: 1, minute: 2, second }
    }

    fn project(name: &str) -> (PathBuf, PathBuf) {
        let directory = crate::test_ref::scratch(&format!("first-save-{name}"));
        let project = directory.join("amp.kicad_pro");
        std::fs::write(&project, "{}").unwrap();
        std::fs::write(directory.join("amp.kicad_pcb"), "(kicad_pcb as the user left it)").unwrap();
        (directory, project)
    }

    #[test]
    fn with_the_zip_format_the_files_as_they_were_are_zipped_once_into_the_backup_folder_of_kicad() {
        let (directory, project) = project("zip");
        #[cfg(unix)]
        std::os::unix::fs::symlink(directory.join("on-a-drive-that-is-gone"), directory.join("shared.kicad_sym")).unwrap();

        assert_eq!(backup_before_first_save(&project, &settings(false, BackupFormat::Zip), at(1)).unwrap(), None);
        assert_eq!(existing_copy(&project, BackupLocation::ProjectDir), None);
        let written = backup_before_first_save(&project, &settings(true, BackupFormat::Zip), at(2)).unwrap().expect("the first save backs up");
        assert_eq!(existing_copy(&project, BackupLocation::ProjectDir).as_ref(), Some(&written));
        assert_eq!(written, directory.join("amp-backups").join("amp-before-kelvin-2026-12-04_010202.zip"));
        std::fs::write(directory.join("amp.kicad_pcb"), "(kicad_pcb changed)").unwrap();
        assert_eq!(backup_before_first_save(&project, &settings(true, BackupFormat::Zip), at(3)).unwrap(), None, "one backup for each project");

        let out = directory.join("out");
        crate::project::archiver::unarchive(&written, &out).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("amp.kicad_pcb")).unwrap(), "(kicad_pcb as the user left it)");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn with_the_incremental_format_the_files_as_they_were_go_into_the_local_history_and_no_backup_folder_appears() {
        let (directory, project) = project("history");
        let incremental = settings(true, BackupFormat::Incremental);
        assert_eq!(backup_before_first_save(&project, &incremental, at(1)).unwrap(), Some(directory.join(".history")));
        assert_eq!(existing_copy(&project, incremental.location), Some(directory.join(".history")));
        assert!(!directory.join("amp-backups").exists());
        std::fs::write(directory.join("amp.kicad_pcb"), "(kicad_pcb changed)").unwrap();
        assert_eq!(backup_before_first_save(&project, &incremental, at(2)).unwrap(), None, "one backup for each project");
        let history = LocalHistory::new(&directory);
        assert!(history.recovery_offer().is_none(), "the backup is a saved state, not unsaved work");
        let tagged = std::process::Command::new("git").arg("-C").arg(directory.join(".history")).args(["show", "Save_before-kelvin_1:amp.kicad_pcb"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&tagged.stdout), "(kicad_pcb as the user left it)");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn a_project_with_a_linked_file_is_zipped_because_the_history_would_hold_only_the_link() {
        let (directory, project) = project("linked");
        let shared = directory.join("elsewhere");
        std::fs::write(&shared, "(kicad_sym shared)").unwrap();
        std::os::unix::fs::symlink(&shared, directory.join("shared.kicad_sym")).unwrap();
        let written = backup_before_first_save(&project, &settings(true, BackupFormat::Incremental), at(1)).unwrap().unwrap();
        assert_eq!(written.extension().unwrap(), "zip");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_backup_that_runs_in_the_background_is_waited_for_by_the_first_save_and_taken_once() {
        let (directory, project) = project("background");
        let (send, done) = std::sync::mpsc::channel();
        let mut first = FirstSave::default();
        first.start(project.clone(), move || send.send(()).unwrap());
        first.complete(&project).unwrap();
        assert!(done.try_recv().is_ok(), "the save returned only after the backup had finished");
        assert!(!first.running());
        let made = std::fs::read_dir(&directory).unwrap().filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name == ".history" || name == "amp-backups").count();
        assert_eq!(made, 1);
        let _ = std::fs::remove_dir_all(&directory);
    }
}
