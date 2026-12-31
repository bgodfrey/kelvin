use serde::Serialize;

use super::{Assembly, LinkKind, Loaded, Role, Thing};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    pub role: Option<Role>,
    pub maker: String,
    pub number: String,
    pub note: String,
    pub used: Vec<String>,
    pub per_unit: u32,
    pub total: u32,
}

use crate::{fab::assembly::parts, sch::lib_symbol::str_num_cmp_ignore_case};
use std::collections::BTreeMap;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Number(String, String, String),
    Value(String, String, String),
}

impl Assembly {
    pub fn with_loose_parts(&self) -> Assembly {
        let mut full = self.clone();
        let ids = full.boards.iter().map(|b| &b.id).chain(full.things.iter().map(|t| &t.id)).chain(full.links.iter().map(|l| &l.id));
        let mut ids: std::collections::BTreeSet<_> = ids.cloned().collect();
        for link in full.links.iter_mut().filter(|link| link.thing.is_none() && link.kind != LinkKind::Mate) {
            let mut id = format!("{}-leads", link.id);
            while !ids.insert(id.clone()) {
                id.push('_');
            }
            let (name, count) = if link.kind == LinkKind::Wires { ("Wire", link.pins.len() as u32) } else { ("Cable", 1) };
            link.thing = Some(id.clone());
            full.things.push(Thing {
                id,
                name: format!("{name} for {}", link.id),
                role: Role::Cable,
                shape: None,
                places: vec![],
                quantity: Some(count),
                holes: vec![],
                grips: vec![],
                supply: None,
            });
        }
        full
    }
}

pub fn rows(loaded: &Loaded, units: u32) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut groups = BTreeMap::<Key, (Row, BTreeMap<&str, Vec<String>>)>::new();
    for link in &loaded.assembly.boards {
        rows.push(Row {
            name: format!("{} bare board", link.id),
            role: None,
            maker: String::new(),
            number: String::new(),
            note: link.project.clone(),
            used: vec![link.id.clone()],
            per_unit: 1,
            total: units,
        });
        let Some(file) = loaded.boards.get(&link.id) else { continue };
        for part in parts(&file.board, &file.file) {
            if part.dnp || part.excluded_from_bom {
                continue;
            }
            let key = if part.mpn.is_empty() {
                Key::Value(part.value.clone(), part.library, part.footprint.clone())
            } else {
                Key::Number(part.mpn.clone(), part.value.clone(), part.footprint.clone())
            };
            let (row, used) = groups.entry(key).or_insert_with(|| {
                (
                    Row {
                        name: part.value,
                        role: None,
                        maker: part.manufacturer.clone(),
                        number: part.mpn,
                        note: part.footprint,
                        used: Vec::new(),
                        per_unit: 0,
                        total: 0,
                    },
                    BTreeMap::new(),
                )
            });
            if row.maker.is_empty() {
                row.maker = part.manufacturer;
            }
            row.per_unit += 1;
            used.entry(&link.id).or_default().push(part.reference);
        }
    }
    for (mut row, used) in groups.into_values() {
        for (board, mut refs) in used {
            refs.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
            row.used.push(format!("{board}: {}", refs.join(" ")));
        }
        row.total = row.per_unit.saturating_mul(units);
        rows.push(row);
    }
    for thing in loaded.assembly.with_loose_parts().things {
        let per_unit = thing.quantity.unwrap_or_else(|| thing.places.len().max(1) as u32);
        let supply = thing.supply.unwrap_or_default();
        rows.push(Row {
            name: thing.name,
            role: Some(thing.role),
            maker: supply.maker,
            number: supply.number,
            note: supply.note,
            used: vec![thing.id],
            per_unit,
            total: per_unit.saturating_mul(units),
        });
    }
    rows
}
