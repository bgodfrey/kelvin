// Port of KiCad 10.0.8 gerbview/gerbview_frame.cpp (OpenProjectFiles), gerbview/files.cpp (LoadListOfGerberAndDrillFiles, unarchiveFiles), gerbview/job_file_reader.cpp (LoadGerberJobFile), gerbview/readgerb.cpp and gerbview/excellon_read_drill_file.cpp (the messages after a read).

use crate::shell::explain::{ErrorKind, Explained, explain};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kelvin_engine::gerber::{self, ExcellonDefaults, GerberImage, JobFile, OUTDATED_JOB_FILE};
use kelvin_engine::settings::gerbview_settings::new_gerbview_settings;

use crate::dialogs::app_settings;

use super::list::{Order, layer_from_filename};

pub struct Loaded {
    pub name: String,
    pub image: Arc<GerberImage>,
    pub excellon: bool,
    pub visible: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Gerber,
    Excellon,
    Detect,
}

pub enum Report {
    Failure(Explained),
    Messages { title: String, lines: Vec<String> },
}

pub enum Step {
    Files { files: Vec<Loaded>, sort_if_first: bool },
    Zip(Vec<Loaded>),
    Job(Vec<Loaded>),
    Report(Report),
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn image_report(name: &str, image: &GerberImage, excellon: bool) -> Option<Report> {
    let mut lines = image.messages.clone();
    if !excellon && !image.items.is_empty() && image.has_missing_dcode {
        lines.push(if image.has_dcode {
            "Warning: this file has some missing D-Code definitions. Therefore the size of some items is undefined".to_owned()
        } else {
            "Warning: this file has no D-Code definition. Therefore the size of some items is undefined".to_owned()
        });
    }
    let title = if excellon { format!("Error reading EXCELLON drill file {name}") } else { format!("Errors in {name}") };
    (!lines.is_empty()).then_some(Report::Messages { title, lines })
}

fn excellon_defaults() -> ExcellonDefaults {
    let settings = app_settings(new_gerbview_settings);
    ExcellonDefaults {
        metric: settings.excellon_defaults_unit_mm,
        leading_zero: settings.excellon_defaults_lz_format,
        mm_integer_len: settings.excellon_defaults_mm_integer_len,
        mm_mantissa_len: settings.excellon_defaults_mm_mantissa_len,
        inch_integer_len: settings.excellon_defaults_inch_integer_len,
        inch_mantissa_len: settings.excellon_defaults_inch_mantissa_len,
    }
}

fn read(name: String, bytes: &[u8], excellon: bool, reports: &mut Vec<Report>) -> Option<Loaded> {
    let image = if excellon { gerber::read_excellon(bytes, excellon_defaults()) } else { gerber::read_gerber(bytes) };
    let image = match image {
        Ok(image) => image,
        Err(error) => {
            reports.push(Report::Failure(explain(ErrorKind::CannotRead, &format!("{name}: {error}"), None)));
            return None;
        }
    };
    reports.extend(image_report(&name, &image, excellon));
    Some(Loaded { name, image: Arc::new(image), excellon, visible: true })
}

fn read_list(entries: &[(PathBuf, Kind)], room: &mut usize, reports: &mut Vec<Report>) -> Vec<Loaded> {
    let mut problems = Vec::new();
    let mut files = Vec::new();
    for (index, (path, kind)) in entries.iter().enumerate() {
        if !path.is_file() {
            reports.push(Report::Failure(explain(ErrorKind::Missing, &format!("File not found: {}", path.display()), Some(path))));
            continue;
        }
        if extension(path) == "gbrjob" {
            problems.push(format!("A gerber job file cannot be loaded as a plot file {}", file_name(path)));
            continue;
        }
        if *room == 0 {
            problems.push("No more available layers in GerbView to load files".to_owned());
            problems.extend(entries[index..].iter().map(|(p, _)| format!("Not loaded: {}", file_name(p))));
            break;
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                reports.push(Report::Failure(explain(ErrorKind::CannotRead, &error.to_string(), Some(path))));
                continue;
            }
        };
        let excellon = match kind {
            Kind::Gerber => false,
            Kind::Excellon => true,
            Kind::Detect if gerber::is_excellon(&bytes) => true,
            Kind::Detect if gerber::is_rs274(&bytes) => false,
            Kind::Detect => {
                problems.push(format!("Not loaded: {}", file_name(path)));
                continue;
            }
        };
        *room -= 1;
        files.extend(read(path.display().to_string(), &bytes, excellon, reports));
    }
    if !problems.is_empty() {
        reports.push(Report::Messages { title: "Errors".into(), lines: problems });
    }
    files
}

fn read_zip(path: &Path, room: &mut usize, reports: &mut Vec<Report>) -> Vec<Loaded> {
    let mut messages = Vec::new();
    let entries = match std::fs::read(path).map_err(gerber::GerberError::from).and_then(|bytes| gerber::zip_entries(&bytes)) {
        Ok(entries) => entries,
        Err(error) => {
            reports.push(Report::Failure(explain(ErrorKind::CannotRead, &error.to_string(), Some(path))));
            return Vec::new();
        }
    };
    let mut files = Vec::new();
    let mut reported_full = false;
    for entry in entries {
        messages.extend(entry.warning.map(|warning| format!("Warning: {warning}.")));
        if extension(Path::new(&entry.name)) == "gbrjob" {
            messages.push(format!("Skipped file '{}' (gerber job file).", entry.name));
            continue;
        }
        if *room == 0 {
            if !reported_full {
                messages.push("No more available layers in GerbView to load files".to_owned());
                reported_full = true;
            }
            messages.push(format!("Not loaded: {}", entry.name));
            continue;
        }
        let mut order = layer_from_filename(&entry.name).0;
        if order == Order::Unknown {
            if gerber::is_excellon(&entry.data) {
                order = Order::Drill;
            } else if gerber::is_rs274(&entry.data) {
                order = Order::TopCopper;
            } else {
                messages.push(format!("Skipped file '{}' (unknown type).", entry.name));
                continue;
            }
        }
        *room -= 1;
        files.extend(read(entry.name.clone(), &entry.data, order == Order::Drill, reports));
    }
    if !messages.is_empty() {
        reports.push(Report::Messages { title: "Messages".into(), lines: messages });
    }
    files
}

fn read_job(path: &Path, reports: &mut Vec<Report>) -> Option<Vec<Loaded>> {
    let text = std::fs::read_to_string(path).ok()?;
    match gerber::read_job_file(&text) {
        JobFile::Files(names) => {
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
            let entries: Vec<(PathBuf, Kind)> = names.iter().map(|n| (if Path::new(n).is_absolute() { PathBuf::from(n) } else { dir.join(n) }, Kind::Gerber)).collect();
            let mut room = super::GERBER_DRAWLAYERS_COUNT;
            Some(read_list(&entries, &mut room, reports))
        }
        JobFile::Outdated => {
            reports.push(Report::Messages { title: "Messages".into(), lines: vec![OUTDATED_JOB_FILE.to_owned()] });
            None
        }
        JobFile::Unreadable => None,
    }
}

pub fn open_files(paths: &[PathBuf], room: usize) -> Vec<Step> {
    let mut room = room;
    let mut steps = Vec::new();
    let mut reports = Vec::new();
    for path in paths.iter().take(super::GERBER_DRAWLAYERS_COUNT) {
        match extension(path).as_str() {
            "zip" => steps.push(Step::Zip(read_zip(path, &mut room, &mut reports))),
            "gbrjob" => {
                if let Some(files) = read_job(path, &mut reports) {
                    room = super::GERBER_DRAWLAYERS_COUNT - files.len();
                    steps.push(Step::Job(files));
                }
            }
            _ => {
                let kind = match layer_from_filename(&path.to_string_lossy()).0 {
                    Order::Drill => Kind::Excellon,
                    Order::Unknown => Kind::Detect,
                    _ => Kind::Gerber,
                };
                steps.push(Step::Files { files: read_list(&[(path.clone(), kind)], &mut room, &mut reports), sort_if_first: true });
            }
        }
    }
    steps.extend(reports.into_iter().map(Step::Report));
    steps
}

pub fn open_list(paths: &[PathBuf], kind: Kind, room: usize) -> Vec<Step> {
    let mut room = room;
    let mut reports = Vec::new();
    let entries: Vec<(PathBuf, Kind)> = paths.iter().map(|p| (p.clone(), kind)).collect();
    let files = read_list(&entries, &mut room, &mut reports);
    let mut steps = vec![Step::Files { files, sort_if_first: true }];
    steps.extend(reports.into_iter().map(Step::Report));
    steps
}

pub enum Batch {
    Open(Vec<Step>),
    Reload { files: Vec<Loaded>, issues: Vec<(usize, String)>, reports: Vec<Report> },
}

pub fn reload(entries: &[(PathBuf, Kind)]) -> Batch {
    let mut files = Vec::with_capacity(entries.len());
    let mut issues = Vec::new();
    let mut reports = Vec::new();
    let mut room = super::GERBER_DRAWLAYERS_COUNT;
    for (index, entry) in entries.iter().enumerate() {
        let mut messages = Vec::new();
        let mut read = read_list(std::slice::from_ref(entry), &mut room, &mut messages);
        match read.pop() {
            Some(file) if !file.image.items.is_empty() || file.image.has_dcode || file.image.is_x2 => {
                files.push(file);
                reports.extend(messages);
            }
            _ => {
                let cause = match messages.first() {
                    Some(Report::Failure(issue)) => issue.cause.clone(),
                    _ => format!("{} is not a readable plot or drill file.", file_name(&entry.0)),
                };
                issues.push((index, cause));
            }
        }
    }
    Batch::Reload { files, issues, reports }
}
