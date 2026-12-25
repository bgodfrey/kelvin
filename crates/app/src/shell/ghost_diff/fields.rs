use std::collections::{HashMap, HashSet};

use kelvin_engine::core::Design;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::sch::field::{FieldId, symbol_field_item_id};
use kelvin_engine::sch::screen::SchItem;

use crate::shell::net_name::display_net;

const NOTHING: &str = "None";

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub id: Kiid,
    pub label: String,
    pub rows: Vec<Row>,
}

pub struct Snapshot {
    label: String,
    rows: Vec<(String, String)>,
}

fn yes(on: bool) -> String {
    (if on { "Yes" } else { "No" }).to_owned()
}

pub fn read(design: &Design, ids: &HashSet<Kiid>) -> HashMap<Kiid, Snapshot> {
    let mut out = HashMap::new();
    if let Some((_, board)) = design.board.as_ref() {
        for footprint in board.footprints.iter().filter(|footprint| ids.contains(&footprint.uuid)) {
            let mut rows = vec![
                ("Library part".to_owned(), footprint.fpid.format()),
                ("Locked".to_owned(), yes(footprint.locked)),
                ("Do not populate".to_owned(), yes(footprint.is_dnp())),
                ("Exclude from BOM".to_owned(), yes(footprint.is_excluded_from_bom())),
                ("Exclude from position files".to_owned(), yes(footprint.is_excluded_from_pos_files())),
            ];
            rows.extend(footprint.fields.iter().map(|field| (field.name(), field.text.base.text.clone())));
            out.insert(footprint.uuid, Snapshot { label: footprint.reference().to_owned(), rows });
        }
        for track in board.tracks.iter().filter(|track| ids.contains(&track.uuid())) {
            let (label, net, locked) = match track {
                BoardTrack::Track(t) => ("Track", t.net, Some(t.locked)),
                BoardTrack::Via(v) => ("Via", v.net, None),
            };
            let mut rows = vec![("Net".to_owned(), display_net(board.net_name(net)))];
            rows.extend(locked.map(|locked| ("Locked".to_owned(), yes(locked))));
            out.insert(track.uuid(), Snapshot { label: label.to_owned(), rows });
        }
        for zone in board.zones.iter().filter(|zone| ids.contains(&zone.uuid)) {
            let rows = vec![
                ("Net".to_owned(), display_net(board.net_name(zone.net))),
                ("Name".to_owned(), zone.name.clone()),
                ("Priority".to_owned(), zone.priority.to_string()),
                ("Locked".to_owned(), yes(zone.locked)),
            ];
            out.insert(zone.uuid, Snapshot { label: "Zone".to_owned(), rows });
        }
    }
    if let Some(schematic) = design.schematic.as_ref() {
        for loaded in &schematic.screens {
            for item in &loaded.screen.items {
                let SchItem::Symbol(symbol) = item else { continue };
                let named = ids.contains(&symbol.uuid) || (0..symbol.fields.len()).any(|index| ids.contains(&symbol_field_item_id(symbol.uuid, index)));
                if !named {
                    continue;
                }
                let mut rows = vec![
                    ("Library part".to_owned(), symbol.lib_id.format()),
                    ("Do not populate".to_owned(), yes(symbol.dnp)),
                    ("Exclude from BOM".to_owned(), yes(symbol.excluded_from_bom)),
                    ("Exclude from board".to_owned(), yes(symbol.excluded_from_board)),
                ];
                rows.extend(symbol.fields.iter().map(|field| (field.display_name().into_owned(), field.text.text.clone())));
                let label = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or_else(String::new, |field| field.text.text.clone());
                out.insert(symbol.uuid, Snapshot { label, rows });
            }
        }
    }
    out
}

fn keyed(rows: &[(String, String)]) -> Vec<((String, usize), &str)> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    rows.iter()
        .map(|(name, value)| {
            let nth = seen.entry(name.as_str()).or_insert(0);
            *nth += 1;
            ((name.clone(), *nth), value.as_str())
        })
        .collect()
}

fn rows_between(was: &Snapshot, now: &Snapshot) -> Vec<Row> {
    let (was_rows, now_rows) = (keyed(&was.rows), keyed(&now.rows));
    let after = |key: &(String, usize)| now_rows.iter().find(|(other, _)| other == key).map(|(_, value)| *value);
    let before = |key: &(String, usize)| was_rows.iter().find(|(other, _)| other == key).map(|(_, value)| *value);
    let mut rows = Vec::new();
    for (key, was_value) in &was_rows {
        let now_value = after(key).unwrap_or(NOTHING);
        if *was_value != now_value {
            rows.push(Row { name: key.0.clone(), before: (*was_value).to_owned(), after: now_value.to_owned() });
        }
    }
    for (key, now_value) in now_rows.iter().filter(|(key, _)| before(key).is_none()) {
        rows.push(Row { name: key.0.clone(), before: NOTHING.to_owned(), after: (*now_value).to_owned() });
    }
    rows
}

pub fn changes(order: &[Kiid], before: &HashMap<Kiid, Snapshot>, after: &HashMap<Kiid, Snapshot>) -> Vec<Edit> {
    order
        .iter()
        .filter_map(|id| {
            let (was, now) = (before.get(id)?, after.get(id)?);
            let rows = rows_between(was, now);
            (!rows.is_empty()).then(|| Edit { id: *id, label: was.label.clone(), rows })
        })
        .collect()
}
