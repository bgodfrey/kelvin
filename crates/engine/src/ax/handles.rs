
use rayon::prelude::*;

use crate::core::Engine;
use crate::kiid::Kiid;
use crate::pcb::expr::item::all_items;
use crate::sch::screen::SchItem;

use super::error::{AxError, Fault};

const SHOWN: usize = 6;
const SHORTEST: usize = 4;

fn key(uuid: Kiid) -> String {
    let hex: String = uuid.to_string().chars().filter(|c| *c != '-').collect::<String>().to_ascii_lowercase();
    hex.trim_start_matches('0').to_owned()
}

fn full_hex(uuid: Kiid) -> String {
    uuid.to_string().chars().filter(|c| *c != '-').collect::<String>().to_ascii_lowercase()
}

const LEGACY: usize = 8;

pub fn handle(uuid: Kiid) -> String {
    let key = key(uuid);
    let shown = if key.len() <= LEGACY { key.len() } else { SHOWN };
    format!("#{}", &key[..shown])
}

fn wanted(text: &str) -> Option<String> {
    let digits = text.strip_prefix("id:").unwrap_or(text).trim().strip_prefix('#')?;
    (digits.len() >= SHORTEST && digits.len() <= 32 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| digits.to_ascii_lowercase())
}

pub(super) fn every_id(engine: &Engine) -> Vec<Kiid> {
    let design = engine.design();
    let mut ids = Vec::new();
    if let Some((_, board)) = &design.board {
        ids.extend(all_items(board).into_iter().map(|item| item.uuid(board)));
    }
    if let Some(schematic) = &design.schematic {
        for path in &schematic.hierarchy {
            for item in &schematic.screens[path.screen].screen.items {
                ids.push(item.uuid());
                if let SchItem::Symbol(symbol) = item {
                    ids.extend(symbol.pins.iter().map(|pin| pin.uuid));
                }
            }
        }
    }
    ids
}

pub(super) struct HandleIndex {
    keys: Vec<(String, Kiid)>,
}

impl HandleIndex {
    pub(super) fn build(engine: &Engine) -> HandleIndex {
        HandleIndex::from_ids(every_id(engine))
    }

    pub(super) fn from_ids(ids: Vec<Kiid>) -> HandleIndex {
        let mut keys: Vec<(String, Kiid)> = ids.par_iter().map(|uuid| (key(*uuid), *uuid)).collect();
        keys.par_sort_unstable_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.to_string().cmp(&right.1.to_string())));
        keys.dedup();
        HandleIndex { keys }
    }

    pub(super) fn lookup_in(&self, text: &str) -> Result<Option<Kiid>, AxError> {
        let Some(digits) = wanted(text) else { return Ok(None) };
        let probe = digits.trim_start_matches('0');
        let (start, end) = if probe.is_empty() {
            (0, if digits.len() == 32 { self.keys.len() } else { 0 })
        } else {
            (
                self.keys.partition_point(|(candidate, _)| candidate.as_str() < probe),
                self.keys.partition_point(|(candidate, _)| candidate.as_str() < probe || candidate.starts_with(probe)),
            )
        };
        let mut found: Vec<Kiid> = self.keys[start..end].iter().map(|(_, uuid)| *uuid).collect();
        if digits.len() == 32 {
            found.retain(|uuid| full_hex(*uuid).starts_with(&digits));
        }
        match found.as_slice() {
            [one] => Ok(Some(*one)),
            [] => Err(AxError::new(Fault::NotFound, Some(text), "no item of the design has an id that starts with these digits", "check lists the handles of its violations; find with fields [id] lists full ids")),
            many => {
                let longer: Vec<String> = many.iter().map(|uuid| handle_in(self, *uuid)).collect();
                Err(AxError::new(Fault::Ambiguous, Some(text), format!("{} items have an id that starts with {text}: {}", many.len(), longer.join(", ")), "pass one of the longer handles, or the full id").choices(longer))
            }
        }
    }
}

fn shared_prefix(left: &str, right: &str) -> usize {
    left.bytes().zip(right.bytes()).take_while(|(a, b)| a == b).count()
}

pub(super) fn handle_in(index: &HandleIndex, uuid: Kiid) -> String {
    let mine = key(uuid);
    let full = || format!("#{}", full_hex(uuid));
    let start = index.keys.partition_point(|(candidate, _)| candidate.as_str() < mine.as_str());
    let mut at = None;
    let mut shared_key = false;
    for (offset, (candidate, other)) in index.keys[start..].iter().enumerate() {
        if candidate.as_str() != mine.as_str() {
            break;
        }
        if *other == uuid {
            at = Some(start + offset);
        } else {
            shared_key = true;
        }
    }
    let Some(at) = at else { return handle(uuid) };
    if shared_key || mine.len() < SHORTEST {
        return full();
    }
    if mine.len() <= LEGACY {
        let longer_neighbour = index.keys.get(at + 1).is_some_and(|(candidate, _)| candidate.len() > mine.len() && candidate.starts_with(&mine));
        return if longer_neighbour { full() } else { format!("#{mine}") };
    }
    let mut need = SHOWN;
    if at > 0 {
        need = need.max(shared_prefix(&mine, &index.keys[at - 1].0) + 1);
    }
    if let Some((candidate, _)) = index.keys.get(at + 1) {
        need = need.max(shared_prefix(&mine, candidate) + 1);
    }
    if need > mine.len() { full() } else { format!("#{}", &mine[..need]) }
}

pub fn lookup(engine: &Engine, text: &str) -> Result<Option<Kiid>, AxError> {
    if wanted(text).is_none() {
        return Ok(None);
    }
    let index = engine.ax_cache().handles.get(engine.revision(), || HandleIndex::build(engine));
    index.lookup_in(text)
}
