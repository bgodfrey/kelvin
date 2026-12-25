use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};

use crate::core::Engine;
use crate::core::{find_vcs_command, vcs_command};
use crate::sch::screen::SchItem;

use super::super::error::{AxError, Fault};
use super::super::names::Names;
use super::Finding;

pub const AUTHOR: &str = "Kelvin review";
const SCH_IU_PER_MM: f64 = 10_000.0;
const PCB_IU_PER_MM: f64 = 1_000_000.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Pinned {
    pub board: usize,
    pub schematic: usize,
    pub already: usize,
    pub file: String,
}

struct Spot {
    file: String,
    x_mm: f64,
    y_mm: f64,
    note: String,
}

fn relative(dir: &Path, file: &Path) -> String {
    file.strip_prefix(dir).unwrap_or(file).to_string_lossy().replace('\\', "/")
}

fn key(finding: &Finding) -> String {
    format!("{} · {}:", finding.check, finding.label)
}

fn note(finding: &Finding) -> String {
    format!("{} {}", key(finding), finding.what)
}

fn symbol_spot(engine: &Engine, names: &Names, finding: &Finding) -> Option<Spot> {
    let schematic = engine.design().schematic.as_ref()?;
    let dir = &engine.design().dir;
    finding.parts.iter().find_map(|part| {
        let at = names.symbols(part).ok()?.first()?;
        let screen = &schematic.screens[at.screen];
        let SchItem::Symbol(symbol) = screen.screen.items.get(at.item)? else { return None };
        Some(Spot { file: relative(dir, &screen.file), x_mm: f64::from(symbol.position.x) / SCH_IU_PER_MM, y_mm: f64::from(symbol.position.y) / SCH_IU_PER_MM, note: note(finding) })
    })
}

fn refused(error: impl std::fmt::Display) -> AxError {
    AxError::new(Fault::BadArgument, Some("pin"), format!("review pins were not written: {error}"), "run the review without `pin`")
}

pub fn pin(engine: &Engine, names: &Names, findings: &[Finding]) -> Result<Pinned, AxError> {
    if find_vcs_command("vcs.pin_add").is_none() {
        return Err(AxError::new(Fault::BadArgument, Some("pin"), "this Kelvin build keeps no review pins", "run the review without `pin`"));
    }
    let design = engine.design();
    let board_file = design.board.as_ref().map(|(path, _)| relative(&design.dir, path)).unwrap_or_default();
    let listed = vcs_command(Some(engine), "vcs.review", &json!({})).map_err(refused)?;
    let open: Vec<(String, String)> = listed["pins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pin| pin["author"] == AUTHOR && pin["resolved"] != Value::Bool(true))
        .map(|pin| (pin["file"].as_str().unwrap_or_default().to_owned(), pin["note"].as_str().unwrap_or_default().to_owned()))
        .collect();
    let mut pinned = Pinned { file: listed["path"].as_str().unwrap_or_default().to_owned(), ..Pinned::default() };
    for finding in findings {
        let key = key(finding);
        let on_board = Spot { file: board_file.clone(), x_mm: f64::from(finding.at.x) / PCB_IU_PER_MM, y_mm: f64::from(finding.at.y) / PCB_IU_PER_MM, note: note(finding) };
        for (spot, schematic) in std::iter::once((on_board, false)).chain(symbol_spot(engine, names, finding).map(|spot| (spot, true))) {
            if open.iter().any(|(file, note)| *file == spot.file && note.starts_with(&key)) {
                pinned.already += 1;
                continue;
            }
            vcs_command(Some(engine), "vcs.pin_add", &json!({ "file": spot.file, "x_mm": spot.x_mm, "y_mm": spot.y_mm, "author": AUTHOR, "note": spot.note })).map_err(refused)?;
            if schematic {
                pinned.schematic += 1;
            } else {
                pinned.board += 1;
            }
        }
    }
    Ok(pinned)
}
