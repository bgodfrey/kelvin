// Port of KiCad 10.0.8 common/build_version.cpp (GetBuildVersion) and common/string_utils.cpp (GetISO8601CurrentDateTime).

pub mod archive;
pub mod board_statistics_report;
pub mod build_bom_from_board;
pub mod export_d356;
pub mod export_footprint_associations;
pub mod export_gencad_writer;
pub mod export_hyperlynx;
pub mod export_idf;
pub mod gendrill_excellon_writer;
pub mod gendrill_gerber_writer;
pub mod gendrill_map;
pub mod gendrill_writer_base;
pub mod hash_eda;
pub mod idf_common;
pub mod ipc2581;
pub mod odb;
pub mod jobs;
mod layer_items;
#[cfg(test)]
mod refused_fill_tests;
pub mod pad_compare;
pub mod place_file_exporter;
pub mod step;
pub mod vrml;

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const BUILD_VERSION: &str = "10.0.8-kelvin";

pub const MAJOR_MINOR_PATCH_VERSION: &str = "10.0.8";

#[derive(Debug, Clone, PartialEq)]
pub struct ExportError {
    pub message: String,
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExportError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Action,
    Warning,
    Error,
}

#[derive(Debug, Clone, Default)]
pub struct Reporter {
    pub messages: Vec<(Severity, String)>,
}

impl Reporter {
    pub fn report(&mut self, message: impl Into<String>, severity: Severity) {
        self.messages.push((severity, message.into()));
    }

    pub fn has_error(&self) -> bool {
        self.messages.iter().any(|(severity, _)| *severity == Severity::Error)
    }
}

#[derive(Debug, Clone)]
pub struct BoardFile {
    pub path: PathBuf,
}

impl BoardFile {
    pub fn new(path: &Path) -> BoardFile {
        BoardFile { path: path.to_path_buf() }
    }

    pub fn name(&self) -> String {
        self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn full_name(&self) -> String {
        self.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl DateTime {
    pub fn now() -> DateTime {
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
        let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = yoe + era * 400 + i64::from(month <= 2);
        DateTime { year, month, day, hour: (rest / 3600) as u32, minute: (rest % 3600 / 60) as u32, second: (rest % 60) as u32 }
    }

    pub fn iso8601(&self) -> String {
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute, self.second)
    }

    pub fn iso8601_with_offset(&self) -> String {
        format!("{}+00:00", self.iso8601())
    }

    pub fn date_time(&self) -> String {
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute, self.second)
    }
}

pub fn fixed(value: f64, decimals: usize) -> String {
    format!("{value:.decimals$}")
}
