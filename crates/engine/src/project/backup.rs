// Port of the zip backups of KiCad 10.0.8 common/settings/settings_manager.cpp: GetBackupRootForProject,
// projectKeySuffix, BackupProject and TriggerBackupIfNeeded.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::settings::common_settings::new_common_settings;

use super::archiver::{self, ArchiveError, Report};
use super::open::user_settings_dir;
use super::platform::LocalTime;

pub const PROJECT_BACKUPS_DIR_SUFFIX: &str = "-backups";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupFormat {
    Incremental,
    Zip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupLocation {
    ProjectDir,
    UserDir,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutoBackup {
    pub enabled: bool,
    pub format: BackupFormat,
    pub location: BackupLocation,
    pub limit_total_files: usize,
    pub limit_daily_files: usize,
    pub min_interval: i64,
    pub limit_total_size: u64,
}

impl AutoBackup {
    pub fn load() -> AutoBackup {
        let mut common = new_common_settings();
        let _ = common.load_from_file(user_settings_dir().as_deref());
        let v = &common.values;
        AutoBackup {
            enabled: v.auto_backup_enabled,
            format: if v.auto_backup_format == 1 { BackupFormat::Zip } else { BackupFormat::Incremental },
            location: if v.auto_backup_location == 1 { BackupLocation::UserDir } else { BackupLocation::ProjectDir },
            limit_total_files: 0,
            limit_daily_files: 0,
            min_interval: 0,
            limit_total_size: v.auto_backup_limit_total_size,
        }
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    crate::vcs::sha256::hash256_hex_string(data)
}

fn project_name(project_file: &Path) -> String {
    project_file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn project_key_suffix(project_file: &Path) -> String {
    let hash = sha256_hex(project_file.to_string_lossy().as_bytes());
    format!("{}-{}", project_name(project_file), &hash[..12])
}

pub fn backup_root(project_file: &Path, location: BackupLocation) -> Option<PathBuf> {
    match location {
        BackupLocation::ProjectDir => {
            let dir = project_file.parent()?;
            Some(dir.join(format!("{}{PROJECT_BACKUPS_DIR_SUFFIX}", project_name(project_file))))
        }
        BackupLocation::UserDir => Some(user_settings_dir()?.join("backups").join(project_key_suffix(project_file))),
    }
}

pub fn backup_project(project_file: &Path, root: &Path, now: LocalTime) -> Result<(PathBuf, Vec<String>), ArchiveError> {
    let target = root.join(format!("{}-{}.zip", project_name(project_file), now.backup_stamp()));
    std::fs::create_dir_all(root).map_err(|error| ArchiveError::Create { path: root.to_path_buf(), error })?;
    let dir = project_file.parent().unwrap_or(Path::new(""));
    let reports = archiver::archive(dir, &target, false, false)?;
    Ok((target, unread_files(reports, dir)))
}

pub(super) fn unread_files(reports: Vec<Report>, directory: &Path) -> Vec<String> {
    let dangling = archiver::files_to_archive(directory, false).iter().filter(|(_, path)| !path.exists()).count();
    reports.into_iter().filter_map(|report| if let Report::Error(cause) = report { Some(cause) } else { None }).skip(dangling).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BackupOutcome {
    Disabled,
    IncrementalFormat,
    TooSoon,
    Unchanged,
    Written {
        file: PathBuf,
        removed: Vec<PathBuf>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        unread: Vec<String>,
    },
}

pub fn trigger_backup_if_needed(project_file: &Path, settings: &AutoBackup, now: LocalTime) -> Result<BackupOutcome, ArchiveError> {
    if !settings.enabled {
        return Ok(BackupOutcome::Disabled);
    }
    if settings.format != BackupFormat::Zip {
        return Ok(BackupOutcome::IncrementalFormat);
    }
    let Some(root) = backup_root(project_file, settings.location) else { return Ok(BackupOutcome::Disabled) };
    std::fs::create_dir_all(&root).map_err(|error| ArchiveError::Create { path: root.clone(), error })?;
    let prefix = format!("{}-", project_name(project_file));
    let mod_time = |file: &Path| -> Option<LocalTime> {
        let name = file.file_stem()?.to_string_lossy().replace(&prefix, "");
        LocalTime::parse_backup_stamp(&name)
    };
    let mut files: Vec<(PathBuf, LocalTime)> = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "zip")
                && let Some(time) = mod_time(&path)
            {
                files.push((path, time));
            }
        }
    }
    files.sort_by_key(|(_, time)| std::cmp::Reverse(time.ticks()));
    if let Some((_, last)) = files.first()
        && now.ticks() - last.ticks() < settings.min_interval
    {
        return Ok(BackupOutcome::TooSoon);
    }
    let (target, unread) = backup_project(project_file, &root, now)?;
    files.insert(0, (target.clone(), now));
    if files.len() >= 2 && archiver::are_zip_archives_identical(&files[0].0, &files[1].0) {
        let _ = std::fs::remove_file(&files[0].0);
        return Ok(BackupOutcome::Unchanged);
    }
    let mut removed = Vec::new();
    if settings.limit_total_files > 0 {
        while files.len() > settings.limit_total_files {
            let (file, _) = files.pop().expect("the list is longer than the limit");
            let _ = std::fs::remove_file(&file);
            removed.push(file);
        }
    }
    if settings.limit_total_size > 0 {
        let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
        let mut total: u64 = files.iter().map(|(f, _)| size(f)).sum();
        while total > settings.limit_total_size {
            let Some((file, _)) = files.pop() else { break };
            total -= size(&file);
            let _ = std::fs::remove_file(&file);
            removed.push(file);
        }
    }
    if settings.limit_daily_files > 0 && files.len() > 1 {
        let mut day = files[0].1;
        let mut count = 1;
        for (file, time) in files.iter().skip(1) {
            if time.same_date(&day) {
                count += 1;
                if count > settings.limit_daily_files {
                    let _ = std::fs::remove_file(file);
                    removed.push(file.clone());
                }
            } else {
                day = *time;
                count = 1;
            }
        }
    }
    Ok(BackupOutcome::Written { file: target, removed, unread })
}
