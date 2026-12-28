pub mod catalog;
mod drawings;
pub mod sources;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::core::Engine;
use crate::core::sync::{netlist_of_loaded, schematic_for_netlist};
use crate::sch::common::unescape_string;
use crate::sch::lib_symbol::LibItem;
use crate::sch::parse_symbol_lib;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub quantity: u32,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub reference: String,
    pub mpn: String,
    pub symbol: String,
    pub footprint: String,
    pub pins: Vec<Pin>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub number: String,
    pub signal: String,
    pub connection: Connection,
    pub page: usize,
    pub line: usize,
    pub quote: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Net(String),
    NoConnect,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub quantity: u32,
    pub libraries: Vec<Library>,
    pub datasheets: Vec<Datasheet>,
    pub offers: Vec<Offer>,
    pub intent: Vec<Intent>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    pub nickname: String,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Datasheet {
    pub mpn: String,
    pub symbol: String,
    pub footprint: String,
    pub source: String,
    pub date: String,
    pub pages: Vec<String>,
    #[serde(skip)]
    drawing: Option<&'static drawings::Drawing>,
}

impl Datasheet {
    pub fn pin_basis(&self) -> Option<&'static str> {
        self.drawing.map(|drawing| drawing.basis)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub mpn: String,
    pub source: String,
    pub date: String,
    pub stock: u32,
    pub quantity: u32,
    pub currency: String,
    pub unit_price_micros: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub reference: String,
    pub mpn: String,
    pub number: String,
    pub connection: Connection,
}

#[derive(Debug)]
pub struct PlanError(String);

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlanError {}

fn valid(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && !text.contains(char::is_control)
}

fn dated(source: &str, date: &str) -> bool {
    if !valid(source) || date.len() != 10 || !date.is_ascii() {
        return false;
    }
    let mut fields = date.split('-');
    let mut field = |len| fields.next().filter(|s| s.len() == len && s.bytes().all(|b| b.is_ascii_digit())).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let (year, month, day) = (field(4), field(2), field(2));
    let days = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    year > 0 && day > 0 && day <= days
}

fn unique<'a, T>(mut matches: impl Iterator<Item = &'a T>, kind: &str, key: &str) -> Result<&'a T, PlanError> {
    matches.next().filter(|_| matches.next().is_none()).ok_or_else(|| PlanError(format!("Expected one {kind} for {key}")))
}

impl Plan {
    pub fn check(&self, evidence: &Evidence) -> Result<(), PlanError> {
        if self.parts.is_empty() || self.quantity == 0 || self.quantity != evidence.quantity {
            return Err(PlanError("Missing parts or incorrect build quantity".into()));
        }
        let mut intent = BTreeMap::new();
        for row in &evidence.intent {
            if intent.insert((&row.reference, &row.number), row).is_some() {
                return Err(PlanError(format!("Duplicate intent for {} pin {}", row.reference, row.number)));
            }
        }
        let mut libraries = BTreeMap::new();
        let mut references = BTreeSet::new();
        let mut demand = BTreeMap::<&str, u32>::new();
        for part in &self.parts {
            let reference = &part.reference;
            if !valid(reference) || !references.insert(reference) || !valid(&part.mpn) || part.pins.is_empty() {
                return Err(PlanError(format!("Invalid or duplicate part {reference}")));
            }
            let count = demand.entry(&part.mpn).or_default();
            *count = count.checked_add(self.quantity).ok_or_else(|| PlanError(format!("Quantity overflow for {reference}")))?;
            let sheet = unique(evidence.datasheets.iter().filter(|s| s.mpn == part.mpn), "datasheet", &part.mpn)?;
            if !dated(&sheet.source, &sheet.date)
                || sheet.symbol != part.symbol
                || sheet.footprint != part.footprint
                || !part.footprint.split_once(':').is_some_and(|(lib, item)| valid(lib) && valid(item) && !item.contains(':'))
            {
                return Err(PlanError(format!("Datasheet or package mismatch for {reference}")));
            }
            let (nickname, name) = part
                .symbol
                .split_once(':')
                .filter(|(lib, item)| valid(lib) && valid(item) && !item.contains(':'))
                .ok_or_else(|| PlanError(format!("Invalid symbol for {reference}")))?;
            if !libraries.contains_key(nickname) {
                let source = unique(evidence.libraries.iter().filter(|l| l.nickname == nickname), "library", nickname)?;
                libraries.insert(nickname, parse_symbol_lib(&source.text).map_err(|e| PlanError(format!("{nickname} library error: {e}")))?);
            }
            let library = &libraries[nickname];
            let symbol = unique(library.symbols.iter().filter(|s| s.name == name), "symbol", &part.symbol)?;
            let symbol = library.flatten(symbol);
            let mut pins = BTreeMap::new();
            for item in &symbol.items {
                if let LibItem::Pin(pin) = item {
                    if pins.insert(&pin.number, &pin.name).is_some_and(|previous| previous != &pin.name) {
                        return Err(PlanError(format!("Ambiguous {reference} pin {}", pin.number)));
                    }
                }
            }
            for pin in &part.pins {
                let number = &pin.number;
                let Some(name) = pins.remove(number) else {
                    return Err(PlanError(format!("Unknown or repeated {reference} pin {number}")));
                };
                if !valid(number) || !valid(&pin.signal) || (!name.is_empty() && name != "~" && name != &pin.signal) {
                    return Err(PlanError(format!("Wrong signal for {reference} pin {number}")));
                }
                let line = pin.page.checked_sub(1).and_then(|i| sheet.pages.get(i)).and_then(|page| page.lines().nth(pin.line.checked_sub(1)?));
                let mut words = pin.quote.split_whitespace();
                let valid_source = match sheet.drawing {
                    Some(drawing) => drawing.confirms(part, pin, &sheet.source, line),
                    None => line == Some(pin.quote.as_str()) && words.next() == Some(number.as_str()) && words.next() == Some(pin.signal.as_str()),
                };
                if !valid_source {
                    return Err(PlanError(format!("Invalid citation for {reference} pin {number}")));
                }
                if !intent.remove(&(reference, number)).is_some_and(|row| row.mpn == part.mpn && row.connection == pin.connection)
                    || matches!(&pin.connection, Connection::Net(net) if !valid(net) || net.starts_with("unconnected-("))
                {
                    return Err(PlanError(format!("Wrong connection or part for {reference} pin {number}")));
                }
            }
            if let Some(number) = pins.keys().next() {
                return Err(PlanError(format!("Missing {reference} pin {number}")));
            }
        }
        if let Some((reference, number)) = intent.keys().next() {
            return Err(PlanError(format!("Missing intended {reference} pin {number}")));
        }
        for (mpn, quantity) in demand {
            let offer = unique(evidence.offers.iter().filter(|o| o.mpn == mpn), "offer", mpn)?;
            if !dated(&offer.source, &offer.date)
                || offer.quantity != quantity
                || offer.stock < quantity
                || offer.unit_price_micros == 0
                || offer.currency.len() != 3
                || !offer.currency.bytes().all(|b| b.is_ascii_uppercase())
            {
                return Err(PlanError(format!("Invalid price, stock or provenance for {mpn}")));
            }
        }
        Ok(())
    }

    pub fn verify(&self, evidence: &Evidence, engine: &Engine, mounting_holes: u8) -> Result<(), PlanError> {
        self.check(evidence)?;
        let loaded = schematic_for_netlist(engine).map_err(|e| PlanError(e.to_string()))?;
        let netlist = netlist_of_loaded(&loaded).map_err(|e| PlanError(e.to_string()))?;
        if netlist.components.len() != self.parts.len() + usize::from(mounting_holes) {
            return Err(PlanError("Schematic part count differs from plan".into()));
        }
        for index in 1..=mounting_holes {
            let reference = format!("H{index}");
            let hole = unique(netlist.components.iter().filter(|c| c.reference == reference), "mounting hole", &reference)?;
            if hole.library != "Mechanical" || hole.name != "MountingHole" || !hole.nets.is_empty()
                || hole.fpid.format() != "MountingHole:MountingHole_2.2mm_M2"
                || self.parts.iter().any(|part| part.reference == reference)
            {
                return Err(PlanError(format!("Unexpected mounting hardware at {reference}")));
            }
        }
        for part in &self.parts {
            let reference = &part.reference;
            let component = unique(netlist.components.iter().filter(|c| c.reference == *reference), "component", reference)?;
            if component.fpid.format() != part.footprint
                || format!("{}:{}", component.library, component.name) != part.symbol
                || component.properties.contains_key("dnp")
                || component.fields.iter().any(|(key, value)| key.eq_ignore_ascii_case("mpn") && value != &part.mpn)
                || component.nets.len() != part.pins.len()
            {
                return Err(PlanError(format!("Schematic part differs from plan for {reference}")));
            }
            for pin in &part.pins {
                let actual = unique(component.nets.iter().filter(|n| n.pin_name == pin.number), "schematic pin", &format!("{reference}.{}", pin.number))?;
                let nc = actual.pin_type.ends_with("+no_connect");
                let matches = match &pin.connection {
                    Connection::NoConnect => nc,
                    Connection::Net(net) => !nc && unescape_string(&actual.net_name) == *net,
                };
                if !matches || !actual.pin_function.is_empty() && actual.pin_function != format!("{}_{}", pin.signal, pin.number) {
                    return Err(PlanError(format!("Schematic differs at {reference} pin {}", pin.number)));
                }
            }
        }
        Ok(())
    }
}
