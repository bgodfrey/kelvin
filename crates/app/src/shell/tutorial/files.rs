use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

const FOLDER: &str = "first-board";
const PROGRESS: &str = "tutorial.json";
const PROJECT: &str = "first-board.kicad_pro";

macro_rules! asset {
    ($name:literal) => {
        ($name, include_bytes!(concat!("../../../assets/tutorial/", $name)).as_slice())
    };
}

const FILES: [(&str, &[u8]); 10] = [
    asset!("first-board.kicad_pro"),
    asset!("first-board.kicad_sch"),
    asset!("first-board.kicad_pcb"),
    asset!("sym-lib-table"),
    asset!("fp-lib-table"),
    asset!("Tutorial.kicad_sym"),
    asset!("Tutorial.pretty/LED_D5.0mm.kicad_mod"),
    asset!("Tutorial.pretty/PinHeader_1x02_P2.54mm_Vertical.kicad_mod"),
    asset!("Tutorial.pretty/R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal.kicad_mod"),
    (PROGRESS, b"{}"),
];

#[derive(Clone, Default, PartialEq)]
pub(super) struct Progress {
    pub paused: bool,
    pub checked: Option<Checked>,
    pub viewed: Option<u64>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Checked {
    pub board: u64,
    pub at: u64,
}

fn root() -> Option<PathBuf> {
    Some(kelvin_engine::project::user_settings_dir()?.join("tutorial"))
}

fn folder(root: &Path, number: u32) -> PathBuf {
    root.join(if number < 2 { FOLDER.to_owned() } else { format!("{FOLDER}-{number}") })
}

fn latest(root: &Path) -> u32 {
    let mut number = 1;
    while folder(root, number + 1).exists() {
        number += 1;
    }
    number
}

pub(super) fn belongs(project: &Path) -> bool {
    root().is_some_and(|root| project.starts_with(root)) && project.file_name().is_some_and(|name| name == PROJECT)
}

pub(super) fn prepare(fresh: bool) -> io::Result<PathBuf> {
    let root = root().ok_or_else(|| io::Error::other("Kelvin has no settings folder to keep the tutorial in."))?;
    let mut number = latest(&root);
    if fresh && folder(&root, number).exists() {
        number += 1;
    }
    let dir = folder(&root, number);
    std::fs::create_dir_all(dir.join("Tutorial.pretty"))?;
    if !dir.join(PROGRESS).exists() {
        for (name, bytes) in FILES {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(name)) {
                Ok(mut file) => file.write_all(bytes)?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(dir.join(PROJECT))
}

pub(super) fn read(project: &Path) -> io::Result<Progress> {
    let text = std::fs::read_to_string(project.with_file_name(PROGRESS))?;
    let value: Value = serde_json::from_str(&text).map_err(io::Error::other)?;
    let checked = value["checked"]["board"].as_u64().zip(value["checked"]["at"].as_u64()).map(|(board, at)| Checked { board, at });
    Ok(Progress { paused: value["paused"].as_bool().unwrap_or(false), checked, viewed: value["viewed"].as_u64() })
}

pub(super) fn write(project: &Path, progress: &Progress) -> io::Result<()> {
    let checked = progress.checked.map(|checked| json!({ "board": checked.board, "at": checked.at }));
    let value = json!({ "paused": progress.paused, "checked": checked, "viewed": progress.viewed });
    kelvin_engine::atomic_file::write(&project.with_file_name(PROGRESS), value.to_string().as_bytes()).map_err(io::Error::other)
}

pub(super) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn written_since(dir: &Path, since: u64, depth: u8, found: &mut [bool; 2]) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                written_since(&path, since, depth - 1, found);
            }
            continue;
        }
        let kind = match path.extension().and_then(|extension| extension.to_str()) {
            Some("gbr" | "gtl" | "gbl" | "gm1") => 0,
            Some("drl") => 1,
            _ => continue,
        };
        let fresh = entry.metadata().and_then(|data| data.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).is_some_and(|at| at.as_secs() >= since);
        found[kind] |= fresh;
    }
}

pub(super) fn exported(project: &Path, since: u64) -> [bool; 2] {
    let mut found = [false; 2];
    if let Some(dir) = project.parent() {
        written_since(dir, since, 2, &mut found);
    }
    found
}
