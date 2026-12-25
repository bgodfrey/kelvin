use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::kiid::Kiid;
use crate::sch::connectivity::items::ItemType;
use crate::sch::netlist::with_loaded;

use super::schematic::Sheets;
use super::{joined, Change, DiffError, ItemKind, Property, SheetPair, Status, RENAMED_FROM};

pub(super) type PinKey = (Vec<Kiid>, Kiid, String);

pub(super) struct Pin {
    pub label: String,
    screen: usize,
    symbol: Kiid,
}

#[derive(Default)]
pub(super) struct Net {
    pub pins: BTreeMap<PinKey, Pin>,
    items: Vec<(usize, Kiid)>,
}

pub(super) fn nets(sheets: &Sheets, aliases: &HashMap<Kiid, Kiid>) -> Result<BTreeMap<String, Net>, DiffError> {
    let loaded = sheets.loaded;
    let known = |id: Kiid| aliases.get(&id).copied().unwrap_or(id);
    with_loaded(loaded, |netlist| {
        let (graph, design) = (&netlist.graph, netlist.design);
        let mut nets: BTreeMap<String, Net> = BTreeMap::new();
        for ((name, _), subgraphs) in graph.net_map.iter() {
            if name.starts_with("unconnected-(") {
                continue;
            }
            let net = nets.entry(name.clone()).or_default();
            for &subgraph in subgraphs {
                let sheet = graph.subgraphs[subgraph].sheet;
                for &item in &graph.subgraphs[subgraph].items {
                    let item = graph.item(item);
                    if item.ty != ItemType::Pin {
                        if let Some(source) = design.screen(item.screen).items.get(item.index) {
                            net.items.push((item.screen, source.uuid()));
                        }
                        continue;
                    }
                    let symbol = design.symbol(item.screen, item.index);
                    let reference = design.symbol_ref(item.screen, symbol, sheet, false);
                    if reference.starts_with('#') {
                        continue;
                    }
                    let number = item.pin.as_ref().map(|pin| pin.number.clone()).unwrap_or_default();
                    let key = (design.sheets[sheet].path.0.iter().map(|&id| known(id)).collect(), known(symbol.uuid), number.clone());
                    net.pins.insert(key, Pin { label: format!("{reference}.{number}"), screen: item.screen, symbol: symbol.uuid });
                }
            }
        }
        nets.retain(|_, net| !net.pins.is_empty());
        Ok(nets)
    })
    .map_err(|error| DiffError::Parse { path: loaded.project_dir.display().to_string(), message: error.into() })
}

fn automatic(name: &str) -> bool {
    name.starts_with("Net-(")
}

fn worth_naming(name: &str, net: &Net) -> bool {
    net.pins.len() > 1 || !automatic(name)
}

fn listed<'a>(pins: impl Iterator<Item = &'a Pin>) -> String {
    const SHOWN: usize = 8;
    let mut labels: Vec<&str> = pins.map(|pin| pin.label.as_str()).collect();
    labels.sort_by(|a, b| crate::pcb::sort::str_num_cmp(a, b).cmp(&0));
    labels.dedup();
    match labels.len() {
        n if n <= SHOWN => labels.join(", "),
        n => format!("{} and {} more", labels[..SHOWN].join(", "), n - SHOWN),
    }
}

struct Located<'a, 'b> {
    sheets: &'b Sheets<'a>,
    old_side: bool,
    pairs: &'b [SheetPair],
}

impl Located<'_, '_> {
    fn sheet_of(&self, screen: usize) -> usize {
        self.pairs.iter().position(|pair| if self.old_side { pair.before } else { pair.after } == Some(screen)).unwrap_or(0)
    }

    fn place(&self, change: &mut Change, ids: &[(usize, Kiid)]) {
        let Some(&(screen, _)) = ids.first() else { return };
        change.sheet = self.sheet_of(screen);
        let wanted: BTreeSet<Kiid> = ids.iter().filter(|(on, _)| *on == screen).map(|&(_, id)| id).collect();
        let mut area = None;
        for item in self.sheets.screen(screen).items.iter().filter(|item| wanted.contains(&item.uuid())) {
            area = joined(area, self.sheets.area(screen, item));
        }
        let ids = wanted.into_iter().collect();
        if self.old_side {
            change.before = ids;
            change.before_area = area;
        } else {
            change.after = ids;
            change.after_area = area;
        }
    }
}

fn symbols<'a>(pins: impl Iterator<Item = (&'a PinKey, &'a Pin)>) -> Vec<(usize, Kiid)> {
    pins.map(|(_, pin)| (pin.screen, pin.symbol)).collect()
}

fn record(status: Status, name: &str) -> Change {
    let mut change = Change::new(status, ItemKind::Net, name);
    change.net = name.to_string();
    change
}

pub(super) fn net_changes(before: &Sheets, after: &Sheets, pairs: &[SheetPair], aliases: &HashMap<Kiid, Kiid>) -> Result<Vec<Change>, DiffError> {
    let old: Vec<(String, Net)> = nets(before, aliases)?.into_iter().collect();
    let new: Vec<(String, Net)> = nets(after, &HashMap::new())?.into_iter().collect();
    let mut owner: HashMap<&PinKey, usize> = HashMap::new();
    for (at, (_, net)) in new.iter().enumerate() {
        for key in net.pins.keys() {
            owner.insert(key, at);
        }
    }
    let mut candidates: Vec<(usize, bool, usize, usize)> = Vec::new();
    for (was, (name, net)) in old.iter().enumerate() {
        let mut shared: BTreeMap<usize, usize> = BTreeMap::new();
        for key in net.pins.keys() {
            if let Some(&is) = owner.get(key) {
                *shared.entry(is).or_default() += 1;
            }
        }
        candidates.extend(shared.into_iter().map(|(is, count)| (count, new[is].0 == *name, was, is)));
    }
    candidates.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then((a.2, a.3).cmp(&(b.2, b.3))));
    let mut old_match: Vec<Option<usize>> = vec![None; old.len()];
    let mut new_taken = vec![false; new.len()];
    for (_, _, was, is) in candidates {
        if old_match[was].is_none() && !new_taken[is] {
            old_match[was] = Some(is);
            new_taken[is] = true;
        }
    }
    let was_side = Located { sheets: before, old_side: true, pairs };
    let is_side = Located { sheets: after, old_side: false, pairs };
    let mut changes = Vec::new();
    for (was, (old_name, old_net)) in old.iter().enumerate() {
        let Some(is) = old_match[was] else {
            if worth_naming(old_name, old_net) {
                let mut change = record(Status::Removed, old_name);
                change.properties.push(Property::new("connected", "", listed(old_net.pins.values())));
                let mut ids = old_net.items.clone();
                ids.extend(symbols(old_net.pins.iter()));
                was_side.place(&mut change, &ids);
                changes.push(change);
            }
            continue;
        };
        let (new_name, new_net) = &new[is];
        let gained: Vec<(&PinKey, &Pin)> = new_net.pins.iter().filter(|(key, _)| !old_net.pins.contains_key(*key)).collect();
        let lost: Vec<(&PinKey, &Pin)> = old_net.pins.iter().filter(|(key, _)| !new_net.pins.contains_key(*key)).collect();
        let renamed = old_name != new_name && !(automatic(old_name) && automatic(new_name));
        if gained.is_empty() && lost.is_empty() && !renamed {
            continue;
        }
        let mut change = record(Status::Changed, new_name);
        if renamed {
            change.properties.push(Property::new(RENAMED_FROM, "", old_name.clone()));
        }
        if !gained.is_empty() {
            change.properties.push(Property::new("connects", "", listed(gained.iter().map(|(_, pin)| *pin))));
        }
        if !lost.is_empty() {
            change.properties.push(Property::new("disconnects", "", listed(lost.iter().map(|(_, pin)| *pin))));
        }
        let gained_ids = if gained.is_empty() && lost.is_empty() { new_net.items.clone() } else { symbols(gained.into_iter()) };
        is_side.place(&mut change, &gained_ids);
        let sheet = change.sheet;
        was_side.place(&mut change, &symbols(lost.into_iter()));
        if !gained_ids.is_empty() {
            change.sheet = sheet;
        }
        changes.push(change);
    }
    for (is, (name, net)) in new.iter().enumerate() {
        if new_taken[is] || !worth_naming(name, net) {
            continue;
        }
        let mut change = record(Status::Added, name);
        change.properties.push(Property::new("connects", "", listed(net.pins.values())));
        let mut ids = net.items.clone();
        ids.extend(symbols(net.pins.iter()));
        is_side.place(&mut change, &ids);
        changes.push(change);
    }
    Ok(changes)
}
