use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_DNP, Footprint};

use super::schematic::Schematic;
use super::setup::{Link, Load, PinRef, Question, Setup, Supply, VOLTS_UNSTATED, is_connector};
use super::source::{Board as Sources, Power, resolve};

const MOST_SERIES_OHMS: f64 = 200.0;
const PASSIVE_OHMS: f64 = 0.1;
const SWITCH_OHMS: f64 = 0.1;
const UNKNOWN_VOLTS: f64 = 3.3;
const OWN_DRAW_PADS: usize = 32;
const JUMPER_OHMS: f64 = 0.01;
const FILTER_OHMS: f64 = 5.0;
const FILTER_DROP_VOLTS: f64 = 0.1;
const CURRENT_FIELDS: [&str; 4] = ["Current", "Icc", "Supply Current", "Imax"];

#[derive(Debug, Clone)]
pub(super) struct Pin {
    pub number: String,
    pub net: i32,
    pub kind: String,
    pub name: String,
}

pub(super) struct Part<'a> {
    pub footprint: &'a Footprint,
    pub reference: String,
    pub pins: Vec<Pin>,
}

impl Part<'_> {
    pub fn letters(&self) -> String {
        self.reference.chars().take_while(|letter| letter.is_ascii_alphabetic()).collect()
    }

    pub fn connector(&self) -> bool {
        is_connector(&self.reference)
    }

    fn chip(&self) -> bool {
        matches!(self.letters().as_str(), "U" | "IC")
    }

    fn untyped(&self) -> bool {
        self.chip() && !self.pins.iter().any(|pin| pin.kind.starts_with("power_"))
    }

    fn draws_through(&self, pin: &Pin, supply: &BTreeSet<i32>, ground: &BTreeSet<i32>, given: &BTreeSet<i32>) -> bool {
        pin.kind.starts_with("power_in")
            || (self.chip() && given.contains(&pin.net))
            || (self.untyped() && self.pins.len() >= 3 && supply.contains(&pin.net) && self.pins.iter().any(|other| ground.contains(&other.net)))
    }

    fn pin_ref(&self, number: &str) -> PinRef {
        PinRef::new(&self.reference, number)
    }

    fn numbers(&self, wanted: impl Fn(&Pin) -> bool) -> Vec<PinRef> {
        let found: BTreeSet<&str> = self.pins.iter().filter(|pin| wanted(pin)).map(|pin| pin.number.as_str()).collect();
        found.into_iter().map(|number| self.pin_ref(number)).collect()
    }
}

pub(super) fn is_ground(name: &str) -> bool {
    let short = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    short.contains("GND") || short == "VSS" || short == "0V"
}

pub(crate) fn volts_in_name(name: &str) -> Option<f64> {
    let short = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    let letters: Vec<char> = short.chars().collect();
    for (at, &letter) in letters.iter().enumerate() {
        if letter != 'V' || at == 0 || !letters[at - 1].is_ascii_digit() {
            continue;
        }
        let mut start = at;
        while start > 0 && (letters[start - 1].is_ascii_digit() || letters[start - 1] == '.') {
            start -= 1;
        }
        let whole: String = letters[start..at].iter().collect();
        let after: String = letters[at + 1..].iter().take_while(|letter| letter.is_ascii_digit()).collect();
        let text = if after.is_empty() { whole } else { format!("{whole}.{after}") };
        if let Ok(volts) = text.parse::<f64>()
            && volts > 0.0
            && volts <= 60.0
        {
            return Some(volts);
        }
    }
    short.contains("VBUS").then_some(5.0)
}

pub(crate) fn ohms_in_value(value: &str) -> Option<f64> {
    let first = value.split([' ', '/', ',', '_']).find(|&word| word != "R")?.trim_end_matches(['Ω']).trim_end_matches("ohm");
    let scale = |letter: char| match letter {
        'R' | 'r' => Some(1.0),
        'm' => Some(1e-3),
        'k' | 'K' => Some(1e3),
        'M' => Some(1e6),
        _ => None,
    };
    if let Some((at, letter)) = first.char_indices().find(|&(_, letter)| scale(letter).is_some()) {
        let (whole, part) = (&first[..at], &first[at + letter.len_utf8()..]);
        let number = if part.is_empty() { whole.to_string() } else { format!("{whole}.{part}") };
        return number.parse::<f64>().ok().map(|number| number * scale(letter).unwrap_or(1.0));
    }
    first.parse().ok()
}

fn amps_in_field(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches(['A', 'a']);
    let (number, scale) = match text.chars().last()? {
        'm' => (&text[..text.len() - 1], 1e-3),
        'u' => (&text[..text.len() - 1], 1e-6),
        'µ' => (&text[..text.len() - 'µ'.len_utf8()], 1e-6),
        _ => (text, 1.0),
    };
    number.trim().parse::<f64>().ok().map(|number| number * scale)
}

pub(super) struct Bridge {
    part: usize,
    nets: [i32; 2],
    ohms: f64,
    switch: bool,
    guessed: Option<String>,
}

fn bridges(parts: &[Part], names: &[String], ground: &BTreeSet<i32>) -> Vec<Bridge> {
    let mut found = Vec::new();
    for (index, part) in parts.iter().enumerate().filter(|(_, part)| part.footprint.attributes & FP_DNP == 0) {
        let letters = part.letters();
        let nets: BTreeSet<i32> = part.pins.iter().map(|pin| pin.net).filter(|net| *net > 0 && !ground.contains(net)).collect();
        let nets: Vec<i32> = nets.into_iter().collect();
        if nets.len() == 2 {
            let pair = [nets[0], nets[1]];
            match letters.as_str() {
                "R" => {
                    if let Some(ohms) = ohms_in_value(part.footprint.value())
                        && ohms <= MOST_SERIES_OHMS
                    {
                        let (ohms, guessed) = if ohms > 0.0 { (ohms, None) } else { (JUMPER_OHMS, Some("a 0 ohm jumper is taken as 0.01 ohm".to_string())) };
                        found.push(Bridge { part: index, nets: pair, ohms, switch: false, guessed });
                    }
                }
                "FB" | "L" | "F" => {
                    let reason = "a bead, coil or fuse with no DC resistance stated is taken as 0.1 ohm".to_string();
                    found.push(Bridge { part: index, nets: pair, ohms: PASSIVE_OHMS, switch: false, guessed: Some(reason) });
                }
                _ => {}
            }
        }
        let regulates = part.pins.iter().any(|pin| pin.kind.starts_with("power_out"));
        if (letters == "U" || letters == "Q") && !regulates {
            let inputs: BTreeSet<i32> =
                part.pins.iter().filter(|pin| pin.kind.starts_with("power_in") && !ground.contains(&pin.net)).map(|pin| pin.net).collect();
            let outputs: BTreeSet<i32> = part
                .pins
                .iter()
                .filter(|pin| !pin.kind.starts_with("power_") && pin.net > 0 && !ground.contains(&pin.net))
                .filter(|pin| !inputs.contains(&pin.net) && volts_in_name(&names[pin.net as usize]).is_some())
                .map(|pin| pin.net)
                .collect();
            if let (1, Some(&input), 1, Some(&output)) = (inputs.len(), inputs.first(), outputs.len(), outputs.first()) {
                let reason = "a switch or protection chip between two supplies is taken as 0.1 ohm".to_string();
                found.push(Bridge { part: index, nets: [input, output], ohms: SWITCH_OHMS, switch: true, guessed: Some(reason) });
            }
        }
    }
    found
}

pub(super) fn spread(from: &BTreeSet<i32>, bridges: &[Bridge], reached: &mut BTreeMap<i32, Option<usize>>) {
    let mut queue: VecDeque<i32> = from.iter().copied().collect();
    for &net in from {
        reached.entry(net).or_insert(None);
    }
    while let Some(net) = queue.pop_front() {
        for (index, bridge) in bridges.iter().enumerate() {
            let other = match bridge.nets {
                [a, b] if a == net => b,
                [a, b] if b == net => a,
                _ => continue,
            };
            if let std::collections::btree_map::Entry::Vacant(slot) = reached.entry(other) {
                slot.insert(Some(index));
                queue.push_back(other);
            }
        }
    }
}

pub(super) fn supply_name(name: &str) -> bool {
    let short = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    volts_in_name(name).is_some() || short.starts_with('+') || ["VCC", "VDD", "VBUS", "VIN", "VBAT"].iter().any(|word| short.starts_with(word))
}

fn type_regulator_pins(parts: &mut [Part], names: &[String], ground: &BTreeSet<i32>) {
    let numbered = |name: &str, words: &[&str]| {
        let name = name.to_ascii_uppercase();
        words.iter().any(|word| name.strip_prefix(word).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '_')))
    };
    for part in parts.iter_mut().filter(|part| part.chip()) {
        if part.pins.iter().any(|pin| pin.kind.starts_with("power_out")) || !part.pins.iter().any(|pin| ground.contains(&pin.net)) {
            continue;
        }
        let out = |pin: &Pin| pin.net > 0 && !ground.contains(&pin.net) && numbered(&pin.name, &["VOUT", "OUT", "VO", "SW", "LX"]);
        let feeds = |pin: &Pin| pin.net > 0 && !ground.contains(&pin.net) && numbered(&pin.name, &["VIN", "IN", "PVIN", "AVIN"]) && supply_name(&names[pin.net as usize]);
        if !part.pins.iter().any(out) || !part.pins.iter().any(feeds) {
            continue;
        }
        let switching = |pin: &Pin| out(pin) && numbered(&pin.name, &["SW", "LX"]);
        let switched = part.pins.iter().any(switching);
        for pin in &mut part.pins {
            if if switched { switching(pin) } else { out(pin) } {
                pin.kind = "power_out".to_string();
            } else if feeds(pin) {
                pin.kind = "power_in".to_string();
            }
        }
    }
}

fn total_is_none(out: &BTreeSet<i32>, draws: &BTreeMap<(usize, i32), (f64, Option<String>)>, group: &BTreeMap<i32, i32>) -> bool {
    !draws.keys().any(|(_, net)| out.contains(&group[net]))
}

fn volts_in_value(value: &str) -> Option<f64> {
    let value = value.to_ascii_uppercase();
    let digits = |text: &str| text.chars().take_while(|letter| letter.is_ascii_digit()).collect::<String>();
    let fixed = value.match_indices("78").chain(value.match_indices("79")).find_map(|(at, _)| {
        let rest = value[at + 2..].trim_start_matches(['L', 'M', 'S']);
        (digits(rest).len() == 2).then(|| digits(rest).parse::<f64>().ok()).flatten()
    });
    let suffix = || value.rsplit_once('-')?.1.trim_end_matches('V').parse::<f64>().ok().filter(|volts| (0.5..=24.0).contains(volts) && value.contains('.'));
    fixed.filter(|volts| (3.0..=24.0).contains(volts)).or_else(suffix)
}

fn voltage_question(parts: &[Part], names: &[String], supply: &Supply) -> Option<Question> {
    let pin = supply.pins.first()?;
    let part = parts.iter().find(|part| part.reference == pin.reference)?;
    let net = &names[part.pins.iter().find(|other| other.number == pin.pad)?.net as usize];
    let text = format!("What voltage does {} put on {net}? Nothing in the design states it.", pin.reference);
    Some(Question { net: net.clone(), text, candidates: vec![pin.reference.clone()] })
}

fn load_guess(part: &Part, schematic: &Schematic) -> (f64, Option<String>) {
    for name in CURRENT_FIELDS {
        let in_schematic = || schematic.fields.get(&part.reference)?.iter().find(|(field, _)| field == name).map(|(_, text)| text.as_str());
        if let Some(amps) = part.footprint.field_text(name).or_else(in_schematic).and_then(amps_in_field) {
            return (amps, None);
        }
    }
    let pads = part.pins.len();
    let (amps, kind) = match part.letters().as_str() {
        "D" => (0.005, "a diode or LED".to_string()),
        _ if pads >= 32 => (0.05, format!("a chip with {pads} pads")),
        _ if pads >= 8 => (0.01, format!("a chip with {pads} pads")),
        _ => (0.002, "a small chip".to_string()),
    };
    (amps, Some(format!("no current is stated; {kind} is taken as {} mA on each supply", amps * 1e3)))
}

pub fn guess_setup(board: &Board) -> Setup {
    guess(board, &Schematic::default(), &[]).unwrap_or_default()
}

pub fn guess_setup_with(board: &Board, schematic: &Schematic, powers: &[Power]) -> Result<Setup, String> {
    guess(board, schematic, powers)
}

fn without_markup(name: &str) -> String {
    name.replace("_{", "").replace("^{", "").replace("~{", "").replace('}', "")
}

fn parts_of<'a>(board: &'a Board, schematic: &Schematic) -> Vec<Part<'a>> {
    board
        .footprints
        .iter()
        .map(|footprint| {
            let reference = footprint.reference().to_string();
            let pins = footprint
                .pads
                .iter()
                .filter(|pad| !pad.number.is_empty())
                .map(|pad| {
                    let key = (reference.clone(), pad.number.clone());
                    let or = |own: &str, other: &BTreeMap<(String, String), String>| if own.is_empty() { other.get(&key).cloned().unwrap_or_default() } else { own.to_string() };
                    Pin { number: pad.number.clone(), net: pad.net, kind: or(&pad.pin_type, &schematic.pin_types), name: without_markup(&or(&pad.pin_function, &schematic.pin_names)) }
                })
                .collect();
            Part { footprint, reference, pins }
        })
        .collect()
}

fn guess(board: &Board, schematic: &Schematic, powers: &[Power]) -> Result<Setup, String> {
    let mut parts = parts_of(board, schematic);
    let ground: BTreeSet<i32> = (0..board.nets.len() as i32).filter(|&net| is_ground(&board.nets[net as usize])).collect();
    type_regulator_pins(&mut parts, &board.nets, &ground);
    let pins = || parts.iter().flat_map(|part| part.pins.iter());
    let earth = ground.iter().copied().max_by_key(|&net| (pins().filter(|pin| pin.net == net).count(), -net));
    let on_earth = |pin: &Pin| Some(pin.net) == earth;
    let on_nets = |kind: &str| -> BTreeSet<i32> {
        pins().filter(|pin| pin.kind.starts_with(kind) && pin.net > 0 && !ground.contains(&pin.net)).map(|pin| pin.net).collect()
    };
    let unused: BTreeSet<i32> = (0..board.nets.len() as i32).filter(|&net| board.nets[net as usize].starts_with("unconnected-(")).collect();
    let outputs: BTreeSet<i32> = on_nets("power_out").difference(&unused).copied().collect();
    let nets_in = |marked: &BTreeSet<String>| -> BTreeSet<i32> {
        (1..board.nets.len() as i32).filter(|&net| !ground.contains(&net) && marked.contains(&board.nets[net as usize])).collect()
    };
    let mut supply: BTreeSet<i32> = outputs.union(&on_nets("power_in")).copied().collect();
    supply.extend(nets_in(&schematic.flagged));
    supply.extend(nets_in(&schematic.power_nets));
    supply.extend((1..board.nets.len() as i32).filter(|&net| !ground.contains(&net) && supply_name(&board.nets[net as usize])));
    supply.retain(|net| !unused.contains(net));
    let answers = resolve(powers, &parts, &supply, &ground)?;
    let given: BTreeSet<i32> = answers.iter().map(|answer| answer.net).collect();
    supply.extend(&given);
    let mut chips: BTreeMap<i32, BTreeSet<usize>> = BTreeMap::new();
    for (index, part) in parts.iter().enumerate().filter(|(_, part)| !part.connector()) {
        for pin in part.pins.iter().filter(|pin| supply.contains(&pin.net) && part.draws_through(pin, &supply, &ground, &given)) {
            chips.entry(pin.net).or_default().insert(index);
        }
    }
    let mut wanted: Vec<(i32, usize)> = chips.iter().map(|(&net, parts)| (net, parts.len())).collect();
    wanted.sort_by_key(|&(net, count)| (std::cmp::Reverse(count), net));
    let bridges = bridges(&parts, &board.nets, &ground);

    let mut reached = BTreeMap::new();
    spread(&outputs.union(&given).copied().collect(), &bridges, &mut reached);
    let sources = Sources { parts: &parts, names: &board.nets, ground: &ground, supply: &supply, bridges: &bridges };
    let mut found = sources.sources(&wanted, &mut reached);
    if wanted.is_empty() && answers.is_empty() && parts.iter().any(Part::chip) {
        let candidates: Vec<String> = parts.iter().filter(|part| part.connector()).map(|part| part.reference.clone()).take(6).collect();
        if !candidates.is_empty() {
            let text = format!("Which pad does power come in at, and at what voltage? No chip is on a net that is named or marked as a supply. The connectors are {}.", candidates.join(", "));
            found.questions.push(Question { net: String::new(), text, candidates });
        }
    }
    let mut used = BTreeSet::new();
    for &(net, _) in wanted.iter().filter(|(net, _)| reached.contains_key(net)) {
        let mut at = net;
        while let Some(&Some(index)) = reached.get(&at) {
            used.insert(index);
            let [a, b] = bridges[index].nets;
            at = if a == at { b } else { a };
        }
    }

    let group = {
        let mut group: BTreeMap<i32, i32> = reached.keys().map(|&net| (net, net)).collect();
        for &index in &used {
            let [a, b] = bridges[index].nets;
            let (from, to) = (group[&a].max(group[&b]), group[&a].min(group[&b]));
            group.values_mut().filter(|value| **value == from).for_each(|value| *value = to);
        }
        group
    };
    let group_volts = |net: i32| {
        group.iter().filter(|(_, head)| **head == group[&net]).find_map(|(&other, _)| volts_in_name(&board.nets[other as usize]))
    };

    let mut setup = Setup::default();
    let regulators: BTreeSet<usize> = (0..parts.len()).filter(|&at| parts[at].pins.iter().any(|pin| pin.kind.starts_with("power_out") && outputs.contains(&pin.net))).collect();
    let mut draws: BTreeMap<(usize, i32), (f64, Option<String>)> = BTreeMap::new();
    for (index, part) in parts.iter().enumerate() {
        if regulators.contains(&index) || part.connector() {
            continue;
        }
        let nets: BTreeSet<i32> =
            part.pins.iter().filter(|pin| part.draws_through(pin, &supply, &ground, &given) && group.contains_key(&pin.net)).map(|pin| pin.net).collect();
        let switched: BTreeSet<i32> = used.iter().filter(|&&bridge| bridges[bridge].part == index).map(|&bridge| bridges[bridge].nets[0]).collect();
        for net in nets.difference(&switched) {
            let (mut amps, mut reason) = load_guess(part, schematic);
            let filter = reached.get(net).copied().flatten().map(|bridge| bridges[bridge].ohms).filter(|&ohms| ohms > FILTER_OHMS);
            if let Some(ohms) = filter
                && reason.is_some()
                && amps > FILTER_DROP_VOLTS / ohms
            {
                amps = FILTER_DROP_VOLTS / ohms;
                reason = Some(format!("no current is stated; a supply fed through {ohms} ohm is taken to lose 0.1 V in it"));
            }
            draws.insert((index, *net), (amps, reason));
        }
    }
    for _ in 0..regulators.len().max(1) {
        for &index in &regulators {
            let part = &parts[index];
            let out: BTreeSet<i32> = part.pins.iter().filter(|pin| pin.kind.starts_with("power_out") && group.contains_key(&pin.net)).map(|pin| group[&pin.net]).collect();
            let feeding = |head: i32| {
                regulators.iter().filter(|&&other| parts[other].pins.iter().any(|pin| pin.kind.starts_with("power_out") && group.get(&pin.net) == Some(&head))).count()
            };
            let own = (total_is_none(&out, &draws, &group) || part.pins.len() >= OWN_DRAW_PADS).then(|| load_guess(part, schematic));
            let assumed = own.as_ref().is_some_and(|(_, reason)| reason.is_some()) || out.iter().any(|&head| draws.iter().any(|((other, net), (_, reason))| *other != index && group[net] == head && reason.is_some()));
            let passed: f64 = out
                .iter()
                .map(|&head| draws.iter().filter(|((_, net), _)| group[net] == head).map(|(_, (amps, _))| amps).sum::<f64>() / feeding(head).max(1) as f64)
                .sum();
            let total = passed + own.map_or(0.0, |(amps, _)| amps);
            let inputs: BTreeSet<i32> =
                part.pins.iter().filter(|pin| pin.kind.starts_with("power_in") && group.contains_key(&pin.net)).map(|pin| pin.net).collect();
            let count = inputs.len().max(1) as f64;
            for net in inputs {
                let reason = assumed.then(|| "a regulator is taken to pass its output current straight on from its input".to_string());
                draws.insert((index, net), (total / count, reason));
            }
        }
    }

    let mut returns: BTreeMap<PinRef, f64> = BTreeMap::new();
    let mut return_reason = BTreeMap::new();
    for (&(index, net), (amps, reason)) in &draws {
        let part = &parts[index];
        let into = part.numbers(|pin| pin.net == net && part.draws_through(pin, &supply, &ground, &given));
        for pin in &into {
            setup.loads.push(Load { pin: pin.clone(), amps: amps / into.len() as f64, peak_amps: None, guessed: reason.clone(), source: String::new() });
        }
        let back = part.numbers(on_earth);
        if !regulators.contains(&index) {
            for pin in &back {
                *returns.entry(pin.clone()).or_default() -= amps / back.len() as f64;
                if reason.is_some() {
                    return_reason.insert(pin.clone(), "the current that came in goes back out through ground".to_string());
                }
            }
        }
    }

    let mut anchors = BTreeSet::new();
    let stated = |named: Option<f64>, given: Option<f64>, from: &str| -> (f64, Option<String>) {
        let volts = given.or(named).unwrap_or(UNKNOWN_VOLTS);
        let unnamed = if given.or(named).is_some() { String::new() } else { format!(", at 3.3 V because {VOLTS_UNSTATED}") };
        (volts, (!from.is_empty() || !unnamed.is_empty()).then(|| format!("{from}{unnamed}").trim_start_matches(", ").to_string()))
    };
    for (&net, &socket) in &found.sockets {
        let mut held = Vec::new();
        for part in parts.iter().filter(|part| part.connector() && part.reference == parts[socket].reference) {
            held.extend(part.numbers(|pin| pin.net == net));
            anchors.extend(part.numbers(on_earth));
        }
        let (volts, guessed) = stated(group_volts(net), None, "a connector is taken to feed this supply");
        setup.supplies.push(Supply { pins: held, volts, return_pins: Vec::new(), sense: None, guessed, source: String::new() });
    }
    for answer in &answers {
        let part = &parts[answer.part];
        let pins = part.numbers(|pin| pin.net == answer.net && answer.pads.contains(&pin.number));
        let (volts, guessed) = stated(group.get(&answer.net).and_then(|_| group_volts(answer.net)).or_else(|| volts_in_name(&board.nets[answer.net as usize])), answer.volts, "");
        anchors.extend(part.numbers(on_earth));
        setup.supplies.push(Supply { pins, volts, return_pins: Vec::new(), sense: None, guessed, source: String::new() });
    }
    for &index in &regulators {
        let part = &parts[index];
        let nets: BTreeSet<i32> = part.pins.iter().filter(|pin| pin.kind.starts_with("power_out") && group.contains_key(&pin.net)).map(|pin| pin.net).collect();
        for net in nets.into_iter().filter(|net| !given.contains(net)) {
            let named = group_volts(net).or_else(|| volts_in_value(part.footprint.value()));
            if named.is_none() && total_is_none(&BTreeSet::from([group[&net]]), &draws, &group) {
                continue;
            }
            setup.supplies.push(Supply {
                pins: part.numbers(|pin| pin.net == net && pin.kind.starts_with("power_out")),
                volts: named.unwrap_or(UNKNOWN_VOLTS),
                return_pins: part.numbers(on_earth),
                sense: None,
                guessed: named.is_none().then(|| format!("{VOLTS_UNSTATED}, so 3.3 V is assumed")),
                source: String::new(),
            });
        }
    }
    if anchors.is_empty() {
        anchors.extend(regulators.iter().flat_map(|&index| parts[index].numbers(on_earth)));
    }
    if !anchors.is_empty() && !setup.supplies.is_empty() {
        let anchors: Vec<PinRef> = anchors.into_iter().collect();
        returns.retain(|pin, _| !anchors.contains(pin));
        setup.supplies.push(Supply { pins: anchors, volts: 0.0, return_pins: Vec::new(), sense: None, guessed: None, source: String::new() });
    }
    for (pin, amps) in returns {
        let guessed = return_reason.remove(&pin);
        setup.loads.push(Load { pin, amps, peak_amps: None, guessed, source: String::new() });
    }
    for &index in &used {
        let bridge = &bridges[index];
        let part = &parts[bridge.part];
        setup.links.push(Link {
            part: part.reference.clone(),
            a: part.numbers(|pin| pin.net == bridge.nets[0] && (!bridge.switch || pin.kind.starts_with("power_in"))),
            b: part.numbers(|pin| pin.net == bridge.nets[1] && (!bridge.switch || !(pin.kind.starts_with("power_in") || pin.kind.starts_with("input")))),
            ohms: bridge.ohms,
            guessed: bridge.guessed.clone(),
            source: String::new(),
        });
    }
    let mut questions: Vec<Question> = setup.supplies.iter().filter(|supply| supply.stated_volts().is_none()).filter_map(|supply| voltage_question(&parts, &board.nets, supply)).collect();
    questions.extend(found.questions);
    setup.questions = questions;
    Ok(setup)
}
