use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_DNP, FP_EXCLUDE_FROM_BOM};
use crate::sch::eeschema_helpers::LoadedSchematic;
use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;

use super::super::schematic::{Sheets, field_text};
use super::super::schematic_nets::nets;
use super::super::{Change, DiffError, ItemKind, Status, diff_schematics};
use super::Report;
use super::board::{by_reference, grouped, net_rows};

fn named(change: &Change, name: &str) -> Option<String> {
    change.properties.iter().find(|property| property.name == name).map(|property| property.after.clone())
}

fn symbol_words(change: &Change) -> Vec<String> {
    change
        .properties
        .iter()
        .filter(|property| property.name != "reference")
        .filter(|property| {
            let name = property.name.as_str();
            let blank = |text: &str| text.is_empty() || text == "~";
            matches!(name, "value" | "footprint" | "library symbol" | "body style" | "unit" | "DNP" | "excluded from BOM" | "excluded from board")
                || name.starts_with("pin ")
                || (name.starts_with("field ") && !matches!(name, "field Description" | "field Datasheet") && !(blank(&property.before) && blank(&property.after)))
        })
        .map(crate::vcs::diff::Property::sentence)
        .collect()
}

pub fn brief_schematics(before: &LoadedSchematic, after: &LoadedSchematic) -> Result<Value, DiffError> {
    let diff = diff_schematics(before, after)?;
    let (mut added, mut removed, mut renamed, mut changed, mut nets, mut sheets) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut ignored = 0usize;
    for change in &diff.changes {
        let name = change.name.clone();
        match change.kind {
            ItemKind::Symbol | ItemKind::Sheet if name.ends_with(" power symbol") => ignored += 1,
            ItemKind::Symbol => match change.status {
                Status::Added => added.push((name.clone(), format!("{name} {}", change.description))),
                Status::Removed => removed.push((name.clone(), format!("{name} {}", change.description))),
                Status::Moved | Status::Changed => {
                    if let Some(new) = change.properties.iter().find(|property| property.name == "reference") {
                        renamed.push((name.clone(), format!("{} -> {} ({})", new.before, new.after, change.description)));
                    }
                    let words = symbol_words(change);
                    if !words.is_empty() {
                        changed.push((name.clone(), words.join("; ")));
                    } else if named(change, "reference").is_none() {
                        ignored += 1;
                    }
                }
            },
            ItemKind::Sheet => {
                if change.status == Status::Added || change.status == Status::Removed {
                    sheets.push((name.clone(), format!("{} sheet {name} ({})", change.status.word(), change.description)));
                } else {
                    ignored += 1;
                }
            }
            ItemKind::Net => {
                let mut words = Vec::new();
                for property in &change.properties {
                    match property.name.as_str() {
                        "renamed from" => words.push(format!("renamed from {}", property.after)),
                        "connects" => words.push(format!("gained {}", property.after.replace(',', ""))),
                        "connected" => words.push(format!("was {}", property.after.replace(',', ""))),
                        "disconnects" => words.push(format!("lost {}", property.after.replace(',', ""))),
                        _ => {}
                    }
                }
                let kind = match change.status {
                    Status::Added => "added ",
                    Status::Removed => "removed ",
                    Status::Moved | Status::Changed => "",
                };
                nets.push((name.clone(), format!("{kind}{name}: {}", words.join("; "))));
            }
            _ => ignored += 1,
        }
    }
    for rows in [&mut added, &mut removed, &mut renamed, &mut changed, &mut nets] {
        rows.sort_by(|a, b| by_reference(&a.0, &b.0));
    }
    let mut report = Report::default();
    report.rows("symbols_added", 20, added);
    report.rows("symbols_removed", 20, removed);
    report.rows("symbols_renamed", 12, renamed);
    report.rows("symbols_changed", 30, grouped(changed));
    report.rows("nets", 18, nets);
    report.rows("sheets", 6, sheets);
    if report.is_empty() {
        report.head("summary", "no changes to symbols, their values and footprints, or which pins are on which net");
    }
    if ignored > 0 {
        report.tail("unchanged", format!("connections aside, {ignored} other moves or drawing edits (wires, texts, positions) are not listed"));
    }
    Ok(report.finish())
}

#[derive(PartialEq)]
struct Part {
    value: String,
    footprint: String,
    dnp: bool,
}

fn schematic_parts(loaded: &LoadedSchematic) -> BTreeMap<String, (Part, bool)> {
    let sheets = Sheets::new(loaded);
    let mut parts = BTreeMap::new();
    for sheet in &loaded.schematic.hierarchy {
        for item in &sheets.screen(sheet.screen).items {
            let SchItem::Symbol(symbol) = item else { continue };
            let reference = symbol.instance(&sheet.path).map(|instance| instance.reference.clone()).filter(|reference| !reference.is_empty()).unwrap_or_else(|| sheets.reference(sheet.screen, symbol));
            if reference.starts_with('#') || symbol.excluded_from_board {
                continue;
            }
            let part = Part { value: field_text(symbol, FieldId::Value).to_owned(), footprint: field_text(symbol, FieldId::Footprint).to_owned(), dnp: symbol.dnp };
            parts.insert(reference, (part, symbol.excluded_from_bom));
        }
    }
    parts
}

pub fn brief_cross(schematic: &LoadedSchematic, board: &Board) -> Result<Value, DiffError> {
    let symbols = schematic_parts(schematic);
    let footprints: BTreeMap<String, (Part, bool)> = board
        .footprints
        .iter()
        .filter(|footprint| !footprint.reference().is_empty() && footprint.attributes & crate::pcb::footprint::FP_BOARD_ONLY == 0)
        .map(|footprint| {
            let part = Part { value: footprint.value().to_owned(), footprint: footprint.fpid.format(), dnp: footprint.attributes & FP_DNP != 0 };
            (footprint.reference().to_owned(), (part, footprint.attributes & FP_EXCLUDE_FROM_BOM != 0))
        })
        .collect();
    let mut report = Report::default();
    report.head("compared", "the schematic against the board (schematic -> board)");
    let only = |from: &BTreeMap<String, (Part, bool)>, other: &BTreeMap<String, (Part, bool)>| {
        let mut rows: Vec<(String, String)> = from.iter().filter(|(name, _)| !other.contains_key(*name)).map(|(name, (part, _))| (name.clone(), format!("{name} {} {}", part.value, part.footprint))).collect();
        rows.sort_by(|a, b| by_reference(&a.0, &b.0));
        rows
    };
    report.rows("only_in_schematic", 20, only(&symbols, &footprints));
    report.rows("only_on_board", 20, only(&footprints, &symbols));
    let mut differs: Vec<(String, String)> = Vec::new();
    let mut same = 0usize;
    for (name, (symbol, excluded)) in &symbols {
        let Some((footprint, left_out)) = footprints.get(name) else { continue };
        let mut words = Vec::new();
        for (what, a, b) in [("value", &symbol.value, &footprint.value), ("footprint", &symbol.footprint, &footprint.footprint)] {
            if a != b {
                words.push(format!("{what} {a} -> {b}"));
            }
        }
        if symbol.dnp != footprint.dnp {
            words.push(format!("DNP {} -> {}", symbol.dnp, footprint.dnp));
        }
        if excluded != left_out {
            words.push(format!("excluded from BOM {excluded} -> {left_out}"));
        }
        if words.is_empty() {
            same += 1;
        } else {
            differs.push((name.clone(), format!("{name}: {}", words.join("; "))));
        }
    }
    differs.sort_by(|a, b| by_reference(&a.0, &b.0));
    report.rows("parts_differ", 30, differs);
    let wanted: HashMap<String, BTreeSet<String>> = nets(&Sheets::new(schematic), &HashMap::new())?
        .into_iter()
        .map(|(name, net)| (name, net.pins.into_values().map(|pin| pin.label).collect()))
        .collect();
    let mut held: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for footprint in board.footprints.iter() {
        for pad in &footprint.pads {
            let name = board.net_name(pad.net);
            if !name.is_empty() && !name.starts_with("unconnected-(") && !pad.number.is_empty() {
                held.entry(name.to_owned()).or_default().insert(format!("{}.{}", footprint.reference(), pad.number));
            }
        }
    }
    let wanted: BTreeMap<String, BTreeSet<String>> = wanted
        .into_iter()
        .map(|(name, pins)| (name, pins.into_iter().filter(|pin| pin.split_once('.').is_some_and(|(part, _)| footprints.contains_key(part))).collect::<BTreeSet<_>>()))
        .filter(|(_, pins)| !pins.is_empty())
        .collect();
    let renames: BTreeMap<String, String> = wanted
        .iter()
        .filter(|(name, _)| !held.contains_key(*name))
        .filter_map(|(name, pins)| held.iter().find(|(other, on_board)| *on_board == pins && !wanted.contains_key(*other)).map(|(other, _)| (name.clone(), other.clone())))
        .collect();
    let agreeing = wanted.iter().filter(|(name, pins)| held.get(renames.get(*name).unwrap_or(*name)) == Some(pins)).count();
    report.rows("nets_differ", 18, net_rows(&wanted, &held, &renames));
    if report.is_empty() {
        report.head("summary", "the board matches the schematic in parts, values, footprints and pin nets");
    }
    report.tail("unchanged", format!("{same} parts and {agreeing} nets agree"));
    Ok(report.finish())
}
