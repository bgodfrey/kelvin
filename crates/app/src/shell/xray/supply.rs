use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::xray::{Load, PinRef, Question, Schematic, Setup, Supply, guess_setup_with};

use super::panel::{net_named, short_net};

pub(super) const CHOSEN: &str = "chosen in X-ray";
const GUESSED_AMPS: f64 = 0.01;
const SMALL_CONNECTOR: usize = 3;
const SOCKET_PADS: usize = 16;
const MOST_CANDIDATES: usize = 12;

#[derive(Clone)]
pub(super) struct Candidate {
    pub part: String,
    pub pins: Vec<PinRef>,
    pub net: String,
    pub volts: Option<f64>,
    pub at: [i32; 2],
    pub why: String,
    pub socket: bool,
}

fn short(net: &str) -> String {
    net.rsplit('/').next().unwrap_or(net).to_ascii_uppercase()
}

fn ground_or_nothing(net: &str) -> bool {
    let name = short(net);
    name.is_empty() || name.contains("GND") || name == "VSS" || name == "0V" || net.starts_with("unconnected-")
}

pub(super) fn volts_named(net: &str) -> Option<f64> {
    let name = short(net);
    let text = name.trim_start_matches(['+', '-']);
    let digits = |from: &str| from.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>();
    let whole = digits(text);
    if let Some(rest) = text[whole.len()..].strip_prefix('V')
        && !whole.is_empty()
    {
        let tail = digits(rest);
        let joined = if tail.is_empty() { whole } else { format!("{whole}.{tail}") };
        return joined.parse().ok().filter(|&volts| volts > 0.0 && volts <= 60.0);
    }
    name.contains("VBUS").then_some(5.0)
}

fn looks_like_power(net: &str) -> bool {
    let name = short(net);
    volts_named(net).is_some() || name.starts_with('+') || ["VCC", "VDD", "VIN", "VBUS", "VBAT", "PWR", "POWER"].iter().any(|word| name.contains(word))
}

fn letters(footprint: &Footprint) -> String {
    footprint.reference().chars().take_while(char::is_ascii_alphabetic).collect()
}

pub(super) fn names_a_connector(reference: &str) -> bool {
    matches!(reference.trim_end_matches(|c: char| c.is_ascii_digit()), "J" | "P" | "CN" | "USB" | "X" | "BT" | "CON")
}

fn connector(footprint: &Footprint) -> bool {
    names_a_connector(footprint.reference())
}

fn pads_by_net<'a>(board: &'a Board, footprint: &'a Footprint) -> BTreeMap<&'a str, Vec<(&'a str, &'a str, [i32; 2])>> {
    let mut found: BTreeMap<&str, Vec<(&str, &str, [i32; 2])>> = BTreeMap::new();
    for pad in footprint.pads.iter().filter(|pad| !pad.number.is_empty()) {
        let Some(net) = usize::try_from(pad.net).ok().and_then(|code| board.nets.get(code)).filter(|net| !ground_or_nothing(net)) else { continue };
        found.entry(net).or_default().push((&pad.number, &pad.pin_function, [pad.pos.x, pad.pos.y]));
    }
    found
}

const SIGNAL_WORDS: [&str; 18] = ["SCK", "SCL", "SDA", "MOSI", "MISO", "TX", "RX", "RXD", "TXD", "RST", "RESET", "MCLR", "PGD", "PGC", "TCK", "TMS", "TDI", "TDO"];

pub(super) fn a_signal(name: &str) -> bool {
    let name = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    let words = || name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words().any(|word| SIGNAL_WORDS.contains(&word) || word == "VPP" || word == "D" || ["CLK", "CLOCK", "DATA", "SWD", "SWCLK", "PROG"].iter().any(|part| word.contains(part)))
}

fn socket(footprint: &Footprint) -> bool {
    let text = format!("{} {}", footprint.value(), footprint.fpid.item).to_ascii_uppercase();
    footprint.pads.len() > SOCKET_PADS || ["SOCKET", "SUPP", "ZIF", "DIP-"].iter().any(|word| text.contains(word))
}

fn made(board: &Board, footprint: &Footprint, net: &str, why: String) -> Option<Candidate> {
    let pads = pads_by_net(board, footprint).remove(net)?;
    let at = pads.first()?.2;
    let part = footprint.reference().to_string();
    let numbers: BTreeSet<&str> = pads.iter().map(|(number, _, _)| *number).collect();
    let pins = numbers.into_iter().map(|number| PinRef::new(&part, number)).collect();
    let socket = connector(footprint) && socket(footprint);
    let why = if socket { format!("{why} It is a socket, so power usually leaves here.") } else { why };
    Some(Candidate { part, pins, net: net.to_string(), volts: volts_named(net), at, why, socket })
}

fn why_here(board: &Board, footprint: &Footprint, net: &str) -> Option<String> {
    let pads = pads_by_net(board, footprint).remove(net)?;
    if a_signal(net) || pads.iter().all(|(_, function, _)| a_signal(function)) {
        return None;
    }
    if let Some((_, function, _)) = pads.iter().find(|(_, function, _)| looks_like_power(function)) {
        return Some(format!("One of its pins is called {function}."));
    }
    if looks_like_power(net) {
        return Some(format!("{} is named like a power line.", short_net(net)));
    }
    (footprint.pads.len() <= SMALL_CONNECTOR && pads_by_net(board, footprint).len() == 1).then(|| format!("A {}-pin connector: apart from ground, it has only this wire, so power may come in here.", footprint.pads.len()))
}

pub(super) fn candidate(board: &Board, footprint: &Footprint, net: &str) -> Option<Candidate> {
    let why = why_here(board, footprint, net).unwrap_or_else(|| "You picked it on the board.".to_string());
    made(board, footprint, net, why)
}

fn footprint_named<'a>(board: &'a Board, reference: &str) -> Option<&'a Footprint> {
    board.footprints.iter().map(|footprint| &**footprint).find(|footprint| footprint.reference() == reference)
}

pub(super) fn has_supply(board: &Board, setup: &Setup, net: &str) -> bool {
    !net.is_empty() && answered(board, setup, net)
}

fn asked_about(board: &Board, question: &Question, voltage_only: bool) -> Vec<Candidate> {
    let why = if voltage_only {
        format!("It is connected to {}. The design does not say how many volts that is.", net_named(board, &question.net))
    } else {
        format!("It is connected to {}. Nothing in the design says where that gets its power.", net_named(board, &question.net))
    };
    question
        .candidates
        .iter()
        .filter_map(|reference| footprint_named(board, reference))
        .filter(|footprint| !connector(footprint) || why_here(board, footprint, &question.net).is_some())
        .filter_map(|footprint| made(board, footprint, &question.net, why.clone()))
        .collect()
}

pub(super) fn candidates(board: &Board, questions: &[Question], setup: Option<&Setup>) -> Vec<Candidate> {
    let voltage_only = |net: &str| setup.is_some_and(|setup| has_supply(board, setup, net));
    let mut found: Vec<Candidate> = questions.iter().flat_map(|question| asked_about(board, question, voltage_only(&question.net))).collect();
    let mut others: Vec<(usize, Candidate)> = board
        .footprints
        .iter()
        .filter(|footprint| connector(footprint))
        .flat_map(|footprint| {
            pads_by_net(board, footprint).keys().filter_map(|net| Some((footprint.pads.len(), made(board, footprint, net, why_here(board, footprint, net)?)?))).collect::<Vec<_>>()
        })
        .filter(|(_, other)| !found.iter().any(|known| known.part == other.part && known.net == other.net))
        .collect();
    others.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.part.cmp(&b.1.part)).then_with(|| a.1.net.cmp(&b.1.net)));
    found.extend(others.into_iter().map(|(_, candidate)| candidate));
    found.sort_by_key(|candidate| (candidate.socket, !footprint_named(board, &candidate.part).is_some_and(connector)));
    found.truncate(MOST_CANDIDATES);
    found
}

pub(super) fn answered(board: &Board, setup: &Setup, net: &str) -> bool {
    setup.supplies.iter().flat_map(|supply| &supply.pins).any(|pin| {
        footprint_named(board, &pin.reference)
            .and_then(|footprint| footprint.pads.iter().find(|pad| pad.number == pin.pad))
            .and_then(|pad| board.nets.get(usize::try_from(pad.net).ok()?))
            .is_some_and(|found| found == net)
    })
}

fn chosen_nets(board: &Board, setup: &Setup) -> BTreeSet<String> {
    setup
        .supplies
        .iter()
        .filter(|supply| supply.source == CHOSEN)
        .filter_map(|supply| supply.pins.first())
        .filter_map(|pin| {
            let footprint = board.footprints.iter().find(|footprint| footprint.reference() == pin.reference)?;
            let pad = footprint.pads.iter().find(|pad| pad.number == pin.pad)?;
            board.nets.get(usize::try_from(pad.net).ok()?).cloned()
        })
        .collect()
}

pub(super) fn add_loads(board: &Board, setup: &mut Setup) {
    let nets = chosen_nets(board, setup);
    for footprint in &board.footprints {
        if connector(footprint) || matches!(letters(footprint).as_str(), "R" | "C" | "L" | "FB" | "F" | "TP" | "H") {
            continue;
        }
        let part = footprint.reference();
        for (net, pads) in pads_by_net(board, footprint).into_iter().filter(|(net, _)| nets.contains(*net)) {
            let pins: BTreeSet<PinRef> = pads.iter().map(|(number, _, _)| PinRef::new(part, number)).collect();
            if setup.loads.iter().any(|load| pins.contains(&load.pin)) {
                continue;
            }
            let amps = GUESSED_AMPS / pins.len() as f64;
            let reason = format!("no current is stated on {net}");
            setup.loads.extend(pins.into_iter().map(|pin| Load { pin, amps, peak_amps: None, guessed: Some(reason.clone()), source: String::new() }));
        }
    }
}

pub(super) fn without_added_loads(board: &Board, schematic: &Schematic, setup: &Setup) -> Setup {
    let guess = guess_setup_with(board, schematic, &[]).unwrap_or_default();
    let mut out = setup.clone();
    out.loads.retain(|load| load.guessed.is_none() || guess.loads.iter().any(|known| known.pin == load.pin));
    out
}

pub(super) fn with_supply(setup: &mut Setup, candidate: &Candidate, volts: f64) {
    setup.supplies.retain(|supply| !supply.pins.iter().any(|pin| candidate.pins.contains(pin)));
    setup.supplies.push(Supply { pins: candidate.pins.clone(), volts, return_pins: Vec::new(), sense: None, guessed: None, source: CHOSEN.to_string() });
}
