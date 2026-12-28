use std::collections::{BTreeMap, BTreeSet, HashMap};

use kelvin_engine::core::Author;
use kelvin_engine::core::design::DocId;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::screen::SchItem;

use super::{State, View};
use crate::shell::model::{Units, field_length};

const PARTS_SAID: usize = 6;
const ITEMS_SAID: usize = 6;
const PINS_SAID: usize = 8;

#[derive(Clone, PartialEq)]
struct Row {
    at: Option<(i32, i32, i64, bool)>,
    value: String,
    drawn: String,
    footprint: String,
}

type Snapshot = BTreeMap<String, Row>;

struct Known {
    revision: u64,
    looked_at: (&'static str, Option<usize>, BTreeSet<Kiid>),
    parts: Snapshot,
}

#[derive(Default)]
pub(in crate::shell) struct Told {
    opened: Snapshot,
    by: BTreeMap<u64, Known>,
}

impl Told {
    pub(super) fn forget(&mut self, session: u64) {
        self.by.remove(&session);
    }
}

fn mm(nm: i32) -> String {
    field_length((i64::from(nm) + 500 * i64::from(nm.signum())) / 1000 * 1000, Units::Mm)
}

fn listed(names: &[String], most: usize) -> String {
    let mut text = names[..names.len().min(most)].join(",");
    if names.len() > most {
        text.push_str(&format!(" and {} more", names.len() - most));
    }
    text
}

impl State {
    fn footprints_by_reference(&self) -> HashMap<&str, &Footprint> {
        self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| board.footprints.iter().map(|one| (one.reference(), &**one)).collect()).unwrap_or_default()
    }

    fn drawn_values(&self) -> HashMap<Kiid, &str> {
        let Some(design) = self.engine.as_ref().map(|engine| engine.design()) else { return HashMap::new() };
        design
            .schematic
            .iter()
            .flat_map(|schematic| &schematic.hierarchy)
            .flat_map(|sheet| &design.screen(DocId::Screen(sheet.screen)).items)
            .filter_map(|item| match item {
                SchItem::Symbol(symbol) => symbol.fields.iter().find(|field| field.id == FieldId::Value).map(|field| (symbol.uuid, field.text.text.as_str())),
                _ => None,
            })
            .collect()
    }

    fn snapshot(&self) -> Snapshot {
        let footprints = self.footprints_by_reference();
        let drawn = self.drawn_values();
        self.doc
            .components
            .iter()
            .map(|part| {
                let at = footprints.get(part.reference.as_str()).map(|fp| (fp.pos.x, fp.pos.y, (fp.orient.degrees() * 1000.0).round() as i64, fp.layer == kelvin_engine::pcb::layer::B_CU));
                let drawn = part.symbols.first().and_then(|symbol| drawn.get(&symbol.id)).map_or_else(|| part.value.clone(), |value| (*value).to_owned());
                (part.reference.clone(), Row { at, value: part.value.clone(), drawn, footprint: part.footprint.clone() })
            })
            .collect()
    }

    pub(in crate::shell) fn remember_what_was_opened(&mut self) {
        self.agents.told.opened = self.snapshot();
        self.agents.told.by.clear();
    }

    fn twins(&self, reference: &str) -> Vec<String> {
        let Some(part) = self.doc.components.iter().find(|one| one.reference == reference) else { return Vec::new() };
        let shared: BTreeSet<Kiid> = part.symbols.iter().map(|symbol| symbol.id).collect();
        self.doc.components.iter().filter(|other| other.reference != reference && other.symbols.iter().any(|symbol| shared.contains(&symbol.id))).map(|other| other.reference.clone()).collect()
    }

    fn chosen_parts(&self) -> Vec<String> {
        let current = self.sheets.as_ref().map(|sheets| sheets.current);
        let mut chosen: Vec<_> = self.doc
            .components
            .iter()
            .filter(|part| {
                part.footprint_id.is_some_and(|id| self.selected.contains(&id))
                    || self.ui.view == View::Schematic && part.symbols.iter().any(|symbol| Some(symbol.sheet) == current && self.selected.contains(&symbol.id))
            })
            .map(|part| (part.symbols.first().map(|symbol| symbol.sheet), part.reference.clone()))
            .collect();
        chosen.sort();
        chosen.into_iter().map(|(_, reference)| reference).collect()
    }

    fn chosen_symbols(&self) -> BTreeSet<Kiid> {
        let chosen = self.chosen_parts();
        self.doc.components.iter().filter(|part| chosen.contains(&part.reference)).flat_map(|part| part.symbols.iter().map(|symbol| symbol.id)).collect()
    }

    fn part_line(&self, reference: &str, footprints: &HashMap<&str, &Footprint>) -> Option<String> {
        let part = self.doc.components.iter().find(|one| one.reference == reference)?;
        let footprint = part.footprint.split_once(':').map_or(part.footprint.as_str(), |(_, name)| name);
        let mut line = format!("{reference} {} {footprint}", part.value);
        if let Some(fp) = footprints.get(reference) {
            line.push_str(&format!(" at {},{} rot {}", mm(fp.pos.x), mm(fp.pos.y), fp.orient.degrees().round()));
            let board = self.engine.as_ref()?.design().pcb();
            let pins: Vec<String> = fp.pads.iter().filter(|pad| !pad.number.is_empty() && pad.net > 0 && !board.net_name(pad.net).starts_with("unconnected-(")).take(PINS_SAID).map(|pad| format!("{}={}", pad.number, board.net_name(pad.net))).collect();
            if !pins.is_empty() {
                line.push_str(&format!(" pins {}", pins.join(" ")));
            }
        }
        if let Some(sheet) = part.symbols.first().and_then(|symbol| self.sheets.as_ref().and_then(|sheets| sheets.entries.get(symbol.sheet))).filter(|sheet| sheet.depth > 0) {
            line.push_str(&format!(" on sheet {}", sheet.name));
        }
        Some(line)
    }

    pub(in crate::shell) fn here_line(&self) -> String {
        let mut line = match self.ui.view {
            View::Board => "board".to_owned(),
            View::Schematic => {
                let sheet = self.sheets.as_ref().and_then(|sheets| sheets.entries.get(sheets.current));
                format!("schematic sheet {}", sheet.map_or_else(String::new, |sheet| if sheet.depth == 0 { "/".to_owned() } else { sheet.name.clone() }))
            }
            other => other.name().to_owned(),
        };
        let mut counterparts: BTreeSet<String> = BTreeSet::new();
        let (mut selected, mut rest) = (Vec::new(), Vec::new());
        let footprints = self.footprints_by_reference();
        for reference in self.chosen_parts() {
            if counterparts.contains(&reference) {
                continue;
            }
            let twins = self.twins(&reference);
            counterparts.extend(twins.iter().cloned());
            if selected.len() == PARTS_SAID {
                rest.push(reference);
                continue;
            }
            let Some(mut part) = self.part_line(&reference, &footprints) else { continue };
            if !twins.is_empty() {
                part.push_str(&format!(" (shared sheet, also {})", listed(&twins, 8)));
            }
            selected.push(part);
        }
        if !rest.is_empty() {
            selected.push(format!("also {}", listed(&rest, 30)));
        }
        let ofparts: BTreeSet<Kiid> = self.doc.components.iter().flat_map(|part| part.symbols.iter().map(|symbol| symbol.id).chain(part.footprint_id)).collect();
        let mut others: Vec<String> = self.selected.iter().filter(|id| !ofparts.contains(id)).filter_map(|&id| crate::shell::tools::board::description(self, id).map(|(_, words)| words)).collect();
        others.sort();
        if !others.is_empty() {
            selected.push(listed(&others, ITEMS_SAID));
        }
        if !selected.is_empty() {
            line.push_str(&format!("; selected {}", selected.join("; ")));
        }
        line
    }

    fn person_line(&mut self, since: u64, name: &str, was: &Snapshot, now: &Snapshot) -> Option<String> {
        let engine = self.engine.as_ref()?;
        let after = engine.edits_after(since);
        let theirs: Vec<_> = after.notes.iter().filter(|note| !matches!(&note.author, Some(Author::Agent { name: own }) if own == name)).collect();
        if theirs.is_empty() {
            return None;
        }
        let touched: BTreeSet<Kiid> = theirs.iter().flat_map(|note| note.items.iter().filter_map(|change| Kiid::parse(&change.id))).collect();
        let mut names: BTreeSet<&String> = self.doc.components.iter().filter(|part| part.footprint_id.iter().chain(part.symbols.iter().map(|symbol| &symbol.id)).any(|id| touched.contains(id))).map(|part| &part.reference).collect();
        names.extend(was.keys().filter(|reference| !now.contains_key(*reference)));
        let mut moves: BTreeMap<(i32, i32), Vec<String>> = BTreeMap::new();
        let mut rest = Vec::new();
        let mut moved = Vec::new();
        let mut unexplained = Vec::new();
        for reference in names {
            let told = (moves.values().map(Vec::len).sum::<usize>(), rest.len());
            match (was.get(reference), now.get(reference)) {
                (Some(a), Some(b)) => {
                    if let (Some(x), Some(y)) = (a.at, b.at) && x != y {
                        moved.push(reference.clone());
                        if (x.0, x.1) != (y.0, y.1) {
                            moves.entry((y.0 - x.0, y.1 - x.1)).or_default().push(reference.clone());
                        }
                        if x.2 != y.2 {
                            rest.push(format!("{reference} rotation {}>{}", x.2 as f64 / 1000.0, y.2 as f64 / 1000.0));
                        }
                        if x.3 != y.3 {
                            rest.push(format!("{reference} flipped to the {}", if y.3 { "back" } else { "front" }));
                        }
                    }
                    if a.value != b.value {
                        rest.push(format!("{reference} value {}>{}", a.value, b.value));
                    } else if a.drawn != b.drawn {
                        rest.push(format!("{reference} schematic value {}>{}", a.drawn, b.drawn));
                    }
                    if a.footprint != b.footprint {
                        rest.push(format!("{reference} footprint {}>{}", a.footprint, b.footprint));
                    }
                }
                (None, Some(_)) => rest.push(format!("added {reference}")),
                (Some(_), None) => rest.push(format!("removed {reference}")),
                (None, None) => {}
            }
            if told == (moves.values().map(Vec::len).sum::<usize>(), rest.len()) {
                unexplained.push(reference.clone());
            }
        }
        if !unexplained.is_empty() {
            rest.insert(0, format!("edited {}", listed(&unexplained, 20)));
        }
        let mut said: Vec<String> = moves.into_iter().map(|((dx, dy), refs)| format!("moved {} by dx={} dy={} mm", listed(&refs, 20), mm(dx), mm(dy))).collect();
        said.extend(rest.into_iter().take(12));
        if said.is_empty() {
            let mut labels: Vec<&str> = theirs.iter().map(|note| note.label.as_str()).collect();
            labels.dedup();
            said.push(format!("{} ({} items)", labels.join(", "), touched.len()));
        }
        let mut line = said.join("; ");
        if !moved.is_empty() {
            let open = self.engine.as_mut()?.query("board.ratsnest", &serde_json::json!({ "limit": 0 })).ok().and_then(|reply| reply["total"].as_u64()).unwrap_or(0);
            if open > 0 {
                line.push_str(&format!("; {open} connections open now, kelvin.board.reroute({{parts:{}}}) lays the copper of the moved parts again", serde_json::json!(moved)));
            }
        }
        Some(line)
    }

    pub(super) fn news_for(&mut self, session: u64, name: &str) -> Option<String> {
        let revision = self.engine.as_ref()?.revision();
        let parts = self.snapshot();
        let looked_at = (self.ui.view.name(), self.sheets.as_ref().filter(|_| self.ui.view == View::Schematic).map(|sheets| sheets.current), self.chosen_symbols());
        let told = self.agents.told.by.remove(&session);
        let mut news = Vec::new();
        if told.as_ref().is_none_or(|told| told.looked_at != looked_at) {
            news.push(format!("here: {}", self.here_line()));
        }
        let since = told.as_ref().map_or(0, |told| told.revision);
        if since != revision {
            let was = told.map_or_else(|| self.agents.told.opened.clone(), |told| told.parts);
            if let Some(line) = self.person_line(since, name, &was, &parts) {
                news.push(format!("person: {line}"));
            }
        }
        self.agents.told.by.insert(session, Known { revision, looked_at, parts });
        (!news.is_empty()).then(|| news.join("\n"))
    }
}
