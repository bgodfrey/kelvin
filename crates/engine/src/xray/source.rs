use std::collections::{BTreeMap, BTreeSet};

use super::guess::{Bridge, Part, Pin, spread, volts_in_name};
use super::setup::Question;

#[derive(Debug, Clone, PartialEq)]
pub struct Power {
    pub part: String,
    pub pad: Option<String>,
    pub volts: Option<f64>,
}

impl std::str::FromStr for Power {
    type Err = String;

    fn from_str(text: &str) -> Result<Power, String> {
        let wrong = || format!("{text}: write PART, PART.PAD or PART=VOLTS, for example J1=5");
        let (place, volts) = match text.split_once('=') {
            Some((place, volts)) => {
                let volts = volts.trim().trim_end_matches(['V', 'v']).parse::<f64>().ok().filter(|volts| *volts > 0.0 && volts.is_finite());
                (place, Some(volts.ok_or_else(wrong)?))
            }
            None => (text, None),
        };
        let (part, pad) = match place.split_once('.') {
            Some((part, pad)) => (part, Some(pad.to_string())),
            None => (place, None),
        };
        if part.is_empty() {
            return Err(wrong());
        }
        Ok(Power { part: part.to_string(), pad, volts })
    }
}

#[derive(Debug, Clone)]
pub(super) struct Answer {
    pub part: usize,
    pub net: i32,
    pub pads: BTreeSet<String>,
    pub volts: Option<f64>,
}

pub(super) fn resolve(powers: &[Power], parts: &[Part], supply: &BTreeSet<i32>, ground: &BTreeSet<i32>) -> Result<Vec<Answer>, String> {
    let mut answers = Vec::new();
    for power in powers {
        let part = parts.iter().position(|part| part.reference.eq_ignore_ascii_case(&power.part)).ok_or_else(|| format!("{}: the board has no such part", power.part))?;
        let live = || parts[part].pins.iter().filter(|pin| pin.net > 0 && !ground.contains(&pin.net));
        let wanted: BTreeSet<i32> = match &power.pad {
            Some(pad) => live().filter(|pin| pin.number.eq_ignore_ascii_case(pad)).map(|pin| pin.net).collect(),
            None => {
                let marked: BTreeSet<i32> = live().map(|pin| pin.net).filter(|net| supply.contains(net)).collect();
                if marked.is_empty() { live().map(|pin| pin.net).collect() } else { marked }
            }
        };
        if wanted.is_empty() || (wanted.len() > 1 && !wanted.iter().all(|net| supply.contains(net))) {
            let pads: Vec<String> = live().take(12).map(|pin| match pin.name.as_str() {
                "" => format!("{}.{}", parts[part].reference, pin.number),
                name => format!("{}.{} ({name})", parts[part].reference, pin.number),
            }).collect();
            return Err(format!("{}: name the pad where power enters, one of {}", power.part, pads.join(", ")));
        }
        for net in wanted {
            let pads = live().filter(|pin| pin.net == net).map(|pin| pin.number.clone()).collect();
            answers.push(Answer { part, net, pads, volts: power.volts });
        }
    }
    Ok(answers)
}

const MOST_SOCKET_PADS: usize = 32;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Likely {
    No,
    OnlyPower,
    Named,
}

fn likely(part: &Part, group: &BTreeMap<i32, Option<usize>>, ground: &BTreeSet<i32>, made_here: bool) -> Likely {
    let text = format!("{} {}", part.footprint.value(), part.footprint.fpid.item).to_ascii_uppercase();
    let letters = part.letters();
    let big = part.pins.len() > MOST_SOCKET_PADS && letters != "BUS";
    if big || text.contains("USB_A") || text.contains("USB-A") {
        return Likely::No;
    }
    let says = ["USB", "BARREL", "JACK_DC", "DC_JACK", "BATTERY", "SCREW", "POWER", "PWR", "SUPPLY"].iter().any(|word| text.contains(word));
    let pin_says = part.pins.iter().any(|pin| group.contains_key(&pin.net) && ["VBUS", "VIN", "VBAT"].iter().any(|word| pin.name.to_ascii_uppercase().starts_with(word)));
    if says || pin_says || letters == "BT" || letters == "BUS" {
        return Likely::Named;
    }
    let connected = || part.pins.iter().filter(|pin| pin.net > 0 && !pin.kind.contains("no_connect"));
    let only_power = connected().any(|pin| ground.contains(&pin.net)) && connected().all(|pin| ground.contains(&pin.net) || group.contains_key(&pin.net));
    let pads = |wanted: &dyn Fn(i32) -> bool| part.pins.iter().filter(|pin| wanted(pin.net)).count();
    let heavy = pads(&|net| group.contains_key(&net)) >= 2 && pads(&|net| ground.contains(&net)) >= 2;
    if only_power && (!made_here || heavy) { Likely::OnlyPower } else { Likely::No }
}

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

pub(super) struct Found {
    pub sockets: BTreeMap<i32, usize>,
    pub questions: Vec<Question>,
}

pub(super) struct Board<'a> {
    pub parts: &'a [Part<'a>],
    pub names: &'a [String],
    pub ground: &'a BTreeSet<i32>,
    pub supply: &'a BTreeSet<i32>,
    pub bridges: &'a [Bridge],
}

fn takes_in(pin: &Pin) -> bool {
    let name = pin.name.to_ascii_uppercase();
    pin.kind.starts_with("power_in") || ["IN", "VIN", "PVIN", "AVIN", "VDD", "VCC"].iter().any(|word| name.starts_with(word))
}

impl Board<'_> {
    fn maker(&self, part: &Part, group: &BTreeMap<i32, Option<usize>>) -> bool {
        matches!(part.letters().as_str(), "U" | "IC" | "Q")
            && part.pins.iter().any(|pin| group.contains_key(&pin.net) && !takes_in(pin))
            && part.pins.iter().any(|pin| !group.contains_key(&pin.net) && self.supply.contains(&pin.net))
    }

    pub fn sources(&self, wanted: &[(i32, usize)], reached: &mut BTreeMap<i32, Option<usize>>) -> Found {
        let mut found = Found { sockets: BTreeMap::new(), questions: Vec::new() };
        let mut asked = BTreeSet::new();
        for &(net, chips) in wanted {
            if reached.contains_key(&net) || asked.contains(&net) {
                continue;
            }
            let mut group = BTreeMap::new();
            spread(&BTreeSet::from([net]), self.bridges, &mut group);
            let touching = |part: &&Part| part.pins.iter().any(|pin| group.contains_key(&pin.net));
            let connectors: Vec<usize> = (0..self.parts.len()).filter(|&at| self.parts[at].connector() && touching(&&self.parts[at])).collect();
            let made_here = self.parts.iter().any(|part| self.maker(part, &group));
            let scores: Vec<(usize, Likely)> = connectors.iter().map(|&at| (at, likely(&self.parts[at], &group, self.ground, made_here))).collect();
            let best = scores.iter().map(|&(_, score)| score).fold(Likely::No, |a, b| if b > a { b } else { a });
            let top: Vec<usize> = scores.iter().filter(|&&(_, score)| score == best && score > Likely::No).map(|&(at, _)| at).collect();
            if let [at] = top[..]
                && let Some(pin) = self.parts[at].pins.iter().find(|pin| group.contains_key(&pin.net))
            {
                found.sockets.insert(pin.net, at);
                spread(&BTreeSet::from([pin.net]), self.bridges, reached);
                continue;
            }
            asked.extend(group.keys().copied());
            let elsewhere = |part: &Part| part.pins.iter().any(|pin| !group.contains_key(&pin.net) && self.supply.contains(&pin.net));
            let lone = chips == 1 && connectors.is_empty() && !made_here && self.parts.iter().any(|part| elsewhere(part) && part.pins.iter().any(|pin| pin.net == net));
            if lone {
                continue;
            }
            found.questions.push(self.question(net, chips, &group, &connectors));
        }
        found
    }

    fn question(&self, net: i32, chips: usize, group: &BTreeMap<i32, Option<usize>>, connectors: &[usize]) -> Question {
        let name = &self.names[net as usize];
        let mut candidates: Vec<String> = connectors.iter().map(|&at| self.parts[at].reference.clone()).collect();
        candidates.extend(self.parts.iter().filter(|part| !part.connector() && self.maker(part, group)).map(|part| part.reference.clone()));
        candidates.truncate(6);
        let touch = if candidates.is_empty() {
            "No connector or regulator is on it, so name the pad where it enters as PART.PAD".to_string()
        } else {
            format!("{} {} it", listed(&candidates), if candidates.len() == 1 { "touches" } else { "touch" })
        };
        let volts = if volts_in_name(name).is_some() { "" } else { " and at what voltage" };
        let drawing = if chips == 1 { "1 chip draws".to_string() } else { format!("{chips} chips draw") };
        let text = format!("Where does power come into {name}{volts}? {drawing} from it. {touch}.");
        Question { net: name.clone(), text, candidates }
    }
}
