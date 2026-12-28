use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use kelvin_engine::core::{DocId, Engine, Item, pcb_item, sch_item};
use kelvin_engine::kiid::Kiid;
use serde::{Deserialize, Serialize};

pub const MARK: &str = ".kelvin/bot-cursor";
const MAX_BYTES: u64 = 4096;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Location {
    pub revision: u64,
    pub document: String,
    pub id: String,
    pub at: [i32; 2],
    pub label: String,
}

fn mark(root: &Path) -> Option<PathBuf> {
    let file = root.join(MARK);
    if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) || !file.parent()?.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return None;
    }
    file.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES).then_some(file)
}

pub fn read(root: &Path) -> io::Result<Option<Location>> {
    let Some(path) = mark(root) else { return Ok(None) };
    let mut data = Vec::new();
    fs::File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut data)?;
    if data.is_empty() || data.len() as u64 > MAX_BYTES { return Ok(None); }
    serde_json::from_slice(&data).map(Some).map_err(io::Error::other)
}

fn locate(engine: &Engine, since: u64) -> Option<Location> {
    let design = engine.design();
    let edits = engine.edits_after(since);
    let primary = edits.notes.iter().rev().find(|note| note.items.iter().any(|item| item.kind != "zone"));
    let note = primary.or_else(|| edits.notes.last())?;
    note.items.iter().rev().filter(|item| primary.is_none() || item.kind != "zone").find_map(|change| {
        let (doc, slot) = design.find_one(Kiid::parse(&change.id)?).ok()?;
        let (at, label) = match (doc, design.get(doc, slot)) {
            (DocId::Board, Item::Board(item)) => (pcb_item::position(item.as_ref())?, pcb_item::label(item.as_ref(), design.pcb())),
            (DocId::Screen(_), Item::Sch(item)) => (sch_item::position(&item)?, sch_item::label(&item, None)),
            _ => return None,
        };
        let label = if label.trim().is_empty() { change.kind } else { &label };
        let label = label.chars().filter(|c| !c.is_control()).take(60).collect();
        Some(Location { revision: engine.revision(), id: change.id.clone(), document: design.name(doc), at: [at.x, at.y], label })
    })
}

pub fn publish(engine: &Engine, since: u64) -> io::Result<()> {
    if engine.revision() == since { return Ok(()); }
    let Some(path) = mark(Path::new(".")) else { return Ok(()) };
    let data = locate(engine, since).map(|p| serde_json::to_vec(&p)).transpose()?.unwrap_or_default();
    kelvin_engine::atomic_file::replace_entry(&path, if data.len() as u64 <= MAX_BYTES { &data } else { &[] })
}
