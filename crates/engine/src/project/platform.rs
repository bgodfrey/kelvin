// Port of KiCad 10.0.8 libs/kiplatform/os/{windows,unix}/{environment,io}.cpp and the wxWidgets calls that
// lockfile.h, project_archiver.cpp and settings_manager.cpp make: local time, user and host names, the documents
// folder, and hidden files.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl LocalTime {
    pub fn now() -> LocalTime {
        LocalTime::at(SystemTime::now())
    }

    pub fn at(time: SystemTime) -> LocalTime {
        local_time(time)
    }

    pub fn backup_stamp(&self) -> String {
        format!("{:04}-{:02}-{:02}_{:02}{:02}{:02}", self.year, self.month, self.day, self.hour, self.minute, self.second)
    }

    pub fn parse_backup_stamp(text: &str) -> Option<LocalTime> {
        let b = text.as_bytes();
        if b.len() != 17 || b[4] != b'-' || b[7] != b'-' || b[10] != b'_' {
            return None;
        }
        let digits = |from: usize, to: usize| -> Option<u32> {
            let part = &text[from..to];
            part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok())?
        };
        let time = LocalTime {
            year: digits(0, 4)? as i32,
            month: digits(5, 7)?,
            day: digits(8, 10)?,
            hour: digits(11, 13)?,
            minute: digits(13, 15)?,
            second: digits(15, 17)?,
        };
        let valid = (1..=12).contains(&time.month)
            && time.day >= 1
            && time.day <= days_in_month(time.year, time.month)
            && time.hour < 24
            && time.minute < 60
            && time.second < 61;
        valid.then_some(time)
    }

    pub fn ticks(&self) -> i64 {
        days_from_civil(self.year, self.month, self.day) * 86_400 + i64::from(self.hour * 3600 + self.minute * 60 + self.second)
    }

    pub fn same_date(&self, other: &LocalTime) -> bool {
        (self.year, self.month, self.day) == (other.year, other.month, other.day)
    }

    pub fn as_dos(&self) -> (u16, u16) {
        let year = (self.year - 1980).clamp(0, 127) as u16;
        let date = (year << 9) | ((self.month as u16) << 5) | self.day as u16;
        let time = ((self.hour as u16) << 11) | ((self.minute as u16) << 5) | (self.second as u16 / 2);
        (date, time)
    }

    pub fn from_dos(date: u16, time: u16) -> LocalTime {
        LocalTime {
            year: 1980 + i32::from(date >> 9),
            month: u32::from((date >> 5) & 0x0f),
            day: u32::from(date & 0x1f),
            hour: u32::from(time >> 11),
            minute: u32::from((time >> 5) & 0x3f),
            second: u32::from(time & 0x1f) * 2,
        }
    }
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(if month <= 2 { year - 1 } else { year });
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    (year, month, day)
}

fn utc(seconds: i64) -> LocalTime {
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let rest = seconds.rem_euclid(86_400) as u32;
    LocalTime { year, month, day, hour: rest / 3600, minute: rest / 60 % 60, second: rest % 60 }
}

fn unix_seconds(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs() as i64,
        Err(before) => -(before.duration().as_secs_f64().ceil() as i64),
    }
}

pub fn local_offset() -> i64 {
    let now = SystemTime::now();
    local_time(now).ticks() - unix_seconds(now)
}

#[cfg(windows)]
mod sys {
    #[repr(C)]
    #[derive(Default)]
    pub struct SystemTime {
        pub year: u16,
        pub month: u16,
        pub day_of_week: u16,
        pub day: u16,
        pub hour: u16,
        pub minute: u16,
        pub second: u16,
        pub milliseconds: u16,
    }

    #[repr(C)]
    pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn SystemTimeToTzSpecificLocalTime(zone: *const u8, universal: *const SystemTime, local: *mut SystemTime) -> i32;
        pub fn GetFileAttributesW(name: *const u16) -> u32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        pub fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: *mut u8, path: *mut *mut u16) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        pub fn CoTaskMemFree(memory: *mut u16);
    }

    pub const FOLDERID_DOCUMENTS: Guid = Guid(0xFDD3_9AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7]);
    pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    pub const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
}

#[cfg(unix)]
mod sys {
    #[repr(C)]
    pub struct Tm {
        pub sec: i32,
        pub min: i32,
        pub hour: i32,
        pub mday: i32,
        pub mon: i32,
        pub year: i32,
        pub wday: i32,
        pub yday: i32,
        pub isdst: i32,
        pub gmtoff: i64,
        pub zone: *const u8,
    }

    unsafe extern "C" {
        pub fn localtime_r(time: *const i64, result: *mut Tm) -> *mut Tm;
        pub fn gethostname(name: *mut u8, len: usize) -> i32;
    }
}

#[cfg(windows)]
pub fn local_time(time: SystemTime) -> LocalTime {
    let u = utc(unix_seconds(time));
    let universal = sys::SystemTime {
        year: u.year as u16,
        month: u.month as u16,
        day: u.day as u16,
        hour: u.hour as u16,
        minute: u.minute as u16,
        second: u.second as u16,
        ..sys::SystemTime::default()
    };
    let mut local = sys::SystemTime::default();
    // Forced by the platform API: both pointers name live `SYSTEMTIME` values of the layout Windows defines; a null zone is the current one.
    let ok = unsafe { sys::SystemTimeToTzSpecificLocalTime(std::ptr::null(), &universal, &mut local) };
    if ok == 0 {
        return u;
    }
    LocalTime {
        year: i32::from(local.year),
        month: u32::from(local.month),
        day: u32::from(local.day),
        hour: u32::from(local.hour),
        minute: u32::from(local.minute),
        second: u32::from(local.second),
    }
}

#[cfg(unix)]
pub fn local_time(time: SystemTime) -> LocalTime {
    let seconds = unix_seconds(time);
    let mut tm = std::mem::MaybeUninit::<sys::Tm>::uninit();
    // Forced by the platform API: `localtime_r` writes a whole `struct tm` into the buffer and returns null on failure.
    let result = unsafe { sys::localtime_r(&raw const seconds, tm.as_mut_ptr()) };
    if result.is_null() {
        return utc(seconds);
    }
    // Forced by the platform API: a non-null result means the buffer is initialized.
    let tm = unsafe { tm.assume_init() };
    LocalTime {
        year: tm.year + 1900,
        month: (tm.mon + 1) as u32,
        day: tm.mday as u32,
        hour: tm.hour as u32,
        minute: tm.min as u32,
        second: tm.sec as u32,
    }
}

pub fn user_id() -> String {
    let name = if cfg!(windows) { "USERNAME" } else { "USER" };
    std::env::var(name).unwrap_or_default()
}

#[cfg(windows)]
pub fn host_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

#[cfg(unix)]
pub fn host_name() -> String {
    let mut buffer = [0u8; 256];
    // Forced by the platform API: the length is the buffer's, so `gethostname` writes inside it.
    if unsafe { sys::gethostname(buffer.as_mut_ptr(), buffer.len()) } != 0 {
        return String::new();
    }
    let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
    let name = String::from_utf8_lossy(&buffer[..end]).into_owned();
    name.split('.').next().unwrap_or_default().to_string()
}

#[cfg(windows)]
pub fn documents_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut path: *mut u16 = std::ptr::null_mut();
    // Forced by the platform API: the GUID is a static, and Windows allocates `path`, which `CoTaskMemFree` releases after the copy.
    unsafe {
        if sys::SHGetKnownFolderPath(&sys::FOLDERID_DOCUMENTS, 0, std::ptr::null_mut(), &mut path) != 0 || path.is_null() {
            if !path.is_null() {
                sys::CoTaskMemFree(path);
            }
            return None;
        }
        let len = (0..).take_while(|&i| *path.add(i) != 0).count();
        let wide = std::slice::from_raw_parts(path, len).to_vec();
        sys::CoTaskMemFree(path);
        Some(PathBuf::from(std::ffi::OsString::from_wide(&wide)))
    }
}

#[cfg(unix)]
pub fn documents_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if cfg!(target_os = "macos") {
        return Some(home.join("Documents"));
    }
    let dirs = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let configured = dirs.lines().find_map(|line| line.strip_prefix("XDG_DOCUMENTS_DIR=")).map(|value| value.trim_matches('"').replace("$HOME", &home.to_string_lossy()));
    Some(configured.map_or_else(|| home.join("Documents"), PathBuf::from))
}

#[cfg(windows)]
pub fn is_hidden(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // Forced by the platform API: `wide` is a null-terminated path that lives across the call.
    let attributes = unsafe { sys::GetFileAttributesW(wide.as_ptr()) };
    attributes != sys::INVALID_FILE_ATTRIBUTES && attributes & sys::FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(unix)]
pub fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

pub fn user_document_path() -> Option<PathBuf> {
    let base = match std::env::var_os("KICAD_DOCUMENTS_HOME") {
        Some(home) => PathBuf::from(home),
        None => documents_dir()?,
    };
    Some(base.join("KiCad").join(format!("{}.0", super::env_vars::KICAD_MAJOR_VERSION)))
}

pub fn user_templates_path() -> Option<PathBuf> {
    Some(user_document_path()?.join("template"))
}

pub fn default_user_projects_path() -> Option<PathBuf> {
    Some(user_document_path()?.join("projects"))
}

pub fn dir_entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| !is_hidden(path)).collect();
    paths.sort();
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_stamps_parse_as_wx_does() {
        let t = LocalTime { year: 2026, month: 11, day: 17, hour: 9, minute: 5, second: 7 };
        assert_eq!(t.backup_stamp(), "2026-11-17_090507");
        assert_eq!(LocalTime::parse_backup_stamp("2026-11-17_090507"), Some(t));
        assert_eq!(LocalTime::parse_backup_stamp("2026-02-30_090507"), None);
        assert_eq!(LocalTime::parse_backup_stamp("copy"), None);
        assert_eq!(LocalTime::from_dos(t.as_dos().0, t.as_dos().1), LocalTime { second: 6, ..t });
    }
}
