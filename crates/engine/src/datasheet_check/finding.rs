use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::parts::datasheet::text::Page;
use crate::vcs::sha256::hash256_hex_string;

use super::CheckError;
use super::circuit::{Circuit, natural};

const SHORTEST_QUOTE: usize = 12;
const WIDE_NET: usize = 12;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    #[serde(default)]
    pub parts: Vec<String>,
    #[serde(default)]
    pub pins: Vec<String>,
    pub claim: String,
    pub why: String,
    pub fix: String,
    #[serde(default)]
    pub datasheet: String,
    #[serde(default)]
    pub page: Option<usize>,
    #[serde(default)]
    pub quote: String,
    #[serde(default)]
    pub confidence: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub parts: Vec<String>,
    pub pins: Vec<String>,
    pub claim: String,
    pub why: String,
    pub fix: String,
    pub datasheet: String,
    pub url: String,
    pub page: Option<usize>,
    pub quote: String,
    pub confidence: Option<u8>,
    pub unproven: Option<String>,
    pub circuit: String,
    #[serde(default)]
    pub reason: Option<String>,
}

impl Finding {
    pub fn key(&self) -> (&[String], &[String]) {
        (&self.parts, &self.pins)
    }

    pub fn same_problem(&self, other: &Finding) -> bool {
        let cited = !self.quote.is_empty() && self.datasheet == other.datasheet && squash(&self.quote) == squash(&other.quote);
        self.key() == other.key() && (squash(&self.claim) == squash(&other.claim) || cited)
    }

    pub fn stale(&self, circuit: &Circuit) -> bool {
        fingerprint(circuit, &self.parts, &self.pins) != self.circuit
    }
}

impl Report {
    pub fn checked(self, circuit: &Circuit) -> Result<Finding, CheckError> {
        let mut parts: BTreeSet<String> = self.parts.iter().map(|part| part.trim().to_owned()).collect();
        let pins: BTreeSet<String> = self.pins.iter().map(|pin| pin.trim().to_owned()).collect();
        for part in &parts {
            if !circuit.parts.contains_key(part) {
                return Err(CheckError::Unknown(format!("there is no part {part:?} in the design")));
            }
        }
        for pin in &pins {
            let Some((part, _)) = circuit.pin(pin) else {
                return Err(CheckError::Unknown(format!("there is no pin {pin:?} in the design; write it as reference.number, such as U1.3")));
            };
            parts.insert(part.reference.clone());
        }
        if parts.is_empty() {
            return Err(CheckError::Unknown("name at least one part or pin of the design".to_owned()));
        }
        for (name, text) in [("claim", &self.claim), ("why", &self.why), ("fix", &self.fix)] {
            if text.trim().is_empty() {
                return Err(CheckError::Unknown(format!("`{name}` is empty")));
            }
        }
        let mut parts: Vec<String> = parts.into_iter().collect();
        parts.sort_by(|a, b| natural(a, b));
        let mut pins: Vec<String> = pins.into_iter().collect();
        pins.sort_by(|a, b| natural(a, b));
        let circuit_hash = fingerprint(circuit, &parts, &pins);
        Ok(Finding {
            parts,
            pins,
            claim: self.claim.trim().to_owned(),
            why: self.why.trim().to_owned(),
            fix: self.fix.trim().to_owned(),
            datasheet: self.datasheet.trim().to_owned(),
            url: String::new(),
            page: self.page,
            quote: self.quote.trim().to_owned(),
            confidence: self.confidence.map(|value| value.min(100)),
            unproven: None,
            circuit: circuit_hash,
            reason: None,
        })
    }
}

fn squash(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{ad}' | '|' => {}
            c if c.is_whitespace() => {}
            '\u{2010}'..='\u{2015}' | '\u{2212}' => out.push('-'),
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201c}' | '\u{201d}' => out.push('"'),
            '\u{3bc}' => out.push('\u{b5}'),
            '\u{fb01}' => out.push_str("fi"),
            '\u{fb02}' => out.push_str("fl"),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

fn page_text(page: &Page) -> String {
    squash(&page.lines.iter().flat_map(|line| line.cells.iter().map(|cell| cell.text.as_str())).collect::<Vec<_>>().join(" "))
}

pub fn unproven(pages: &[Page], page: Option<usize>, quote: &str) -> Option<String> {
    let Some(page) = page else { return Some("no datasheet page was given".to_owned()) };
    let needle = squash(quote);
    if needle.chars().count() < SHORTEST_QUOTE {
        return Some("the quoted words are too short to show anything".to_owned());
    }
    let Some(held) = page.checked_sub(1).and_then(|index| pages.get(index)) else {
        return Some(format!("the datasheet has {} pages, not a page {page}", pages.len()));
    };
    if page_text(held).contains(&needle) {
        return None;
    }
    match pages.iter().position(|other| page_text(other).contains(&needle)) {
        Some(found) => Some(format!("the quoted words are on page {}, not on page {page}", found + 1)),
        None => Some(format!("the quoted words are not on page {page} of the datasheet")),
    }
}

pub fn fingerprint(circuit: &Circuit, parts: &[String], pins: &[String]) -> String {
    let mut seen = String::new();
    let mut describe = |reference: &str| {
        match circuit.parts.get(reference) {
            Some(part) => seen.push_str(&format!("part {reference} {} {} {} {:?}\n", part.value, part.footprint, part.dnp, part.fields)),
            None => seen.push_str(&format!("part {reference} gone\n")),
        }
    };
    for part in parts {
        describe(part);
    }
    let mut wanted: Vec<String> = pins.to_vec();
    if wanted.is_empty() {
        wanted = parts.iter().filter_map(|reference| circuit.parts.get(reference)).flat_map(|part| part.pins.iter().map(move |pin| format!("{}.{}", part.reference, pin.number))).collect();
    }
    for label in &wanted {
        let Some((_, pin)) = circuit.pin(label) else {
            seen.push_str(&format!("pin {label} gone\n"));
            continue;
        };
        let generated = pin.net.starts_with("Net-(") || pin.net.starts_with("unconnected-");
        seen.push_str(&format!("pin {label} {} {} {}\n", pin.name, pin.kind, if generated { "" } else { pin.net.as_str() }));
        let members = circuit.nets.get(&pin.net).map_or(&[][..], Vec::as_slice);
        for (reference, index) in members {
            let Some(part) = circuit.parts.get(reference) else { continue };
            let other = &part.pins[*index];
            if members.len() <= WIDE_NET || other.kind == "power_out" {
                seen.push_str(&format!("  {reference}.{} {} {}\n", other.number, part.value, part.dnp));
            }
        }
    }
    hash256_hex_string(seen.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::datasheet_check::circuit::{Part, Pin, Source};
    use crate::parts::datasheet::text::{Cell, Line};

    fn page(words: &[&str]) -> Page {
        let cells = words.iter().map(|word| Cell { left: 0.0, right: 0.0, size: 10.0, base: 0.0, text: (*word).to_owned() }).collect();
        Page { number: 1, lines: vec![Line { y: 0.0, size: 10.0, cells }] }
    }

    #[test]
    fn a_quote_is_checked_on_its_own_page_across_table_cells_and_dashes() {
        let pages = [page(&["Absolute Maximum Ratings"]), page(&["VCC supply voltage", "4.5", "5.5", "V"]), page(&["Operating range \u{2013}40 to 85 C"])];
        assert_eq!(unproven(&pages, Some(2), "vcc supply voltage | 4.5 | 5.5 | V"), None);
        assert_eq!(unproven(&pages, Some(3), "operating range -40 to 85"), None);
        assert_eq!(unproven(&pages, Some(1), "VCC supply voltage 4.5"), Some("the quoted words are on page 2, not on page 1".to_owned()));
        assert_eq!(unproven(&pages, Some(2), "VCC supply voltage 3.3 to 5.5"), Some("the quoted words are not on page 2 of the datasheet".to_owned()));
        assert!(unproven(&pages, Some(2), "4.5 5.5 V").is_some(), "a few characters prove nothing");
        assert!(unproven(&pages, Some(9), "VCC supply voltage 4.5").is_some());
        assert!(unproven(&pages, None, "VCC supply voltage 4.5").is_some());
    }

    fn circuit(pull_up: &str, extra_on_ground: bool) -> Circuit {
        let pin = |number: &str, net: &str| Pin { number: number.to_owned(), name: String::new(), kind: "passive".to_owned(), net: net.to_owned() };
        let part = |reference: &str, value: &str, pins: Vec<Pin>| (reference.to_owned(), Part { reference: reference.to_owned(), value: value.to_owned(), footprint: String::new(), fields: Vec::new(), dnp: false, pins });
        let mut parts = BTreeMap::from([part("U1", "MCU", vec![pin("1", "/RESET"), pin("2", "GND")]), part("R1", pull_up, vec![pin("1", "/RESET")])]);
        for index in 0..WIDE_NET + 2 {
            parts.extend([part(&format!("C{index}"), "100n", vec![pin("1", "GND")])]);
        }
        if extra_on_ground {
            parts.extend([part("C99", "1u", vec![pin("1", "GND")])]);
        }
        let mut nets: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
        for held in parts.values() {
            for (index, pin) in held.pins.iter().enumerate() {
                nets.entry(pin.net.clone()).or_default().push((held.reference.clone(), index));
            }
        }
        Circuit { source: Source::Schematic, parts, nets }
    }

    #[test]
    fn a_change_around_a_pin_outdates_it_and_a_change_far_off_on_ground_does_not() {
        let report = |pins: &[&str]| Report { pins: pins.iter().map(|pin| (*pin).to_owned()).collect(), claim: "c".to_owned(), why: "w".to_owned(), fix: "f".to_owned(), ..Report::default() };
        let before = circuit("10k", false);
        let reset = report(&["U1.1"]).checked(&before).unwrap();
        let ground = report(&["U1.2"]).checked(&before).unwrap();
        assert!(!reset.stale(&before));
        assert!(reset.stale(&circuit("1k", false)), "the pull-up on the net changed");
        assert!(!ground.stale(&circuit("10k", true)), "one more capacitor on ground is not near the pin");
    }

    #[test]
    fn a_finding_that_names_no_real_part_or_pin_is_refused() {
        let held = circuit("10k", false);
        let said = |parts: &[&str], pins: &[&str]| Report { parts: parts.iter().map(|p| (*p).to_owned()).collect(), pins: pins.iter().map(|p| (*p).to_owned()).collect(), claim: "c".to_owned(), why: "w".to_owned(), fix: "f".to_owned(), ..Report::default() }.checked(&held);
        assert!(said(&["U9"], &[]).is_err());
        assert!(said(&[], &["U1.9"]).is_err());
        assert!(said(&[], &[]).is_err());
        assert_eq!(said(&[], &["U1.1"]).unwrap().parts, ["U1"]);
    }
}
