use std::collections::{BTreeMap, HashMap};

use crate::font::strings::unescape_string;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::track::BoardTrack;

use super::super::names::pad_label;
use super::parts::{Class, Parts, is_power_in, is_power_pin, pin_type};
use super::rails::{Rail, Rails};
use super::{Cause, DECOUPLING_REACH_MM, Evidence, POWER_TRACK_LENGTH_MM, POWER_TRACK_MM, Pass, RailRow, Raw, count, distance_mm, listed, round};

#[derive(Debug, Clone)]
pub(crate) struct DecouplingPair {
    pub ic_pad: (usize, usize),
    pub cap_pad: (usize, usize),
    pub rail: i32,
    pub ground: i32,
    pub distance_nm: i64,
}

struct Decoupler {
    pad: (usize, usize),
    ground: i32,
    reference: String,
    value: String,
    at: V2,
}

pub(super) fn power(board: &Board, rails: &Rails, parts: &Parts) -> (Pass, Vec<RailRow>) {
    let mut pads: BTreeMap<i32, Vec<(usize, usize)>> = BTreeMap::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        for (p, pad) in footprint.pads.iter().enumerate() {
            if rails.is_power(pad.net) {
                pads.entry(pad.net).or_default().push((f, p));
            }
        }
    }
    let mut found = Vec::new();
    let name = |net: i32| unescape_string(board.net_name(net));
    for (&net, on) in &pads {
        if let [(f, p)] = on[..] {
            let footprint = &board.footprints[f];
            let net_name = name(net);
            found.push(Raw::new(Cause::RailWithOnePad, footprint.pads[p].pos, vec![footprint.reference().to_owned()], vec![net_name.clone()], format!("{}, {}", pad_label(footprint, p), net_name), format!("{net_name} reaches one pad only; a rail with one pad feeds nothing"), format!("connect at least one more pad to {net_name}, or remove its only pad")));
        }
    }
    let mut by_volts: BTreeMap<i64, Vec<i32>> = BTreeMap::new();
    for &net in pads.keys().filter(|net| pads[net].len() > 1) {
        if let Rail::Power(Some(volts)) = rails.rail(net) {
            by_volts.entry((volts * 1000.0).round() as i64).or_default().push(net);
        }
    }
    for (millivolts, nets) in &by_volts {
        let spelled: Vec<String> = nets.iter().map(|&net| name(net)).collect();
        let mut forms: Vec<String> = spelled.iter().map(|net| net.trim_start_matches('+').replace(['.', '_'], "").to_ascii_uppercase()).collect();
        forms.sort();
        forms.dedup();
        if nets.len() > 1 && forms.len() < nets.len() {
            let (f, p) = pads[&nets[0]][0];
            found.push(Raw::new(
                Cause::OneVoltageTwoNames,
                board.footprints[f].pads[p].pos,
                Vec::new(),
                spelled.clone(),
                spelled.join(", "),
                format!("{} all name {} V; if they are one rail they are not joined, if they are two rails name them apart", spelled.join(" and "), *millivolts as f64 / 1000.0),
                format!("join {} if they are one rail, or name them apart", spelled.join(" and ")),
            ));
        }
    }
    let mut narrowest: HashMap<i32, (i32, V2, usize)> = HashMap::new();
    let limit = (POWER_TRACK_MM * 1e6) as i32;
    for track in &board.tracks {
        let BoardTrack::Track(track) = track else { continue };
        if track.width >= limit || !rails.is_power(track.net) || distance_mm(track.start, track.end) < POWER_TRACK_LENGTH_MM {
            continue;
        }
        let entry = narrowest.entry(track.net).or_insert((track.width, track.start, 0));
        entry.2 += 1;
        if track.width < entry.0 {
            entry.0 = track.width;
            entry.1 = track.start;
        }
    }
    let mut thin: Vec<(&i32, &(i32, V2, usize))> = narrowest.iter().collect();
    thin.sort_by_key(|(net, _)| **net);
    for (&net, &(width, at, many)) in thin {
        let net_name = name(net);
        let measured = round(f64::from(width) / 1e6, 3);
        let detail = format!("{} of {} over {POWER_TRACK_LENGTH_MM} mm long {} under {POWER_TRACK_MM} mm wide, narrowest {} mm; check the current they carry", count(many, "track"), net_name, if many == 1 { "is" } else { "are" }, measured);
        found.push(Raw::new(Cause::ThinPowerTrack, at, Vec::new(), vec![net_name.clone()], net_name.clone(), detail, format!("widen the {net_name} tracks to at least {POWER_TRACK_MM} mm")).sized(many as f64).with_evidence(Evidence { measured, limit: POWER_TRACK_MM, unit: "mm" }));
    }
    let rows = pads
        .iter()
        .map(|(&net, on)| RailRow {
            net: name(net),
            volts: match rails.rail(net) {
                Rail::Power(volts) => volts,
                _ => None,
            },
            pads: on.len(),
            fed_by: fed_by(board, parts, net),
        })
        .collect();
    (Pass { looked_at: pads.len(), not_judged: 0, found }, rows)
}

fn is_test_point(footprint: &Footprint) -> bool {
    super::letters(footprint.reference()) == "TP" || footprint.fpid.format().to_ascii_lowercase().contains("testpoint")
}

fn fed_by(board: &Board, parts: &Parts, net: i32) -> String {
    let mut feeds: Vec<String> = board
        .footprints
        .iter()
        .filter(|footprint| footprint.pads.iter().any(|pad| pad.net == net && pin_type(pad) == "power_out"))
        .map(|footprint| footprint.reference().to_owned())
        .collect();
    if feeds.is_empty() {
        feeds = board.footprints.iter().enumerate().filter(|(f, footprint)| parts.is(*f, Class::Connector) && !is_test_point(footprint) && footprint.pads.iter().any(|pad| pad.net == net)).map(|(_, footprint)| format!("{} (connector)", footprint.reference())).take(1).collect();
    }
    feeds.join(", ")
}

pub(super) fn decoupling(board: &Board, rails: &Rails, parts: &Parts) -> Pass {
    check_decoupling(board, rails, parts, |_| {})
}

pub(crate) fn decoupling_pairs(board: &Board, rails: &Rails, parts: &Parts) -> Vec<DecouplingPair> {
    let mut pairs = Vec::new();
    check_decoupling(board, rails, parts, |pair| pairs.push(pair));
    pairs
}

fn check_decoupling(board: &Board, rails: &Rails, parts: &Parts, mut paired: impl FnMut(DecouplingPair)) -> Pass {
    let mut decouplers: HashMap<i32, Vec<Decoupler>> = HashMap::new();
    for (f, footprint) in board.footprints.iter().enumerate().filter(|(f, _)| parts.is(*f, Class::Capacitor)) {
        let [a, b] = [&footprint.pads[0], &footprint.pads[1]];
        for (p, rail, ground) in [(0, a, b), (1, b, a)] {
            if rails.is_power(rail.net) && rails.is_ground(ground.net) {
                decouplers.entry(rail.net).or_default().push(Decoupler { pad: (f, p), ground: ground.net, reference: board.footprints[f].reference().to_owned(), value: footprint.value().to_owned(), at: rail.pos });
            }
        }
    }
    let mut looked_at = 0;
    let mut not_judged = 0;
    let mut found = Vec::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        let grounded = footprint.pads.iter().any(|pad| rails.is_ground(pad.net));
        let powered = footprint.pads.iter().any(|pad| rails.is_power(pad.net));
        let undeclared = parts.is(f, Class::Other) && footprint.pads.len() > 2 && !footprint.pads.iter().any(is_power_pin);
        if (undeclared && grounded && powered) || (parts.is(f, Class::Active) && !grounded && powered) {
            not_judged += 1;
        }
        if !parts.is(f, Class::Active) || !grounded {
            continue;
        }
        let mut by_rail: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
        for (p, pad) in footprint.pads.iter().enumerate() {
            if is_power_in(pad) && rails.is_power(pad.net) {
                by_rail.entry(pad.net).or_default().push(p);
            }
        }
        for (net, pins) in by_rail {
            looked_at += pins.len();
            let rail = unescape_string(board.net_name(net));
            let Some(caps) = decouplers.get(&net) else {
                let at = footprint.pads[pins[0]].pos;
                let names: Vec<String> = pins.iter().map(|&p| pad_label(footprint, p)).collect();
                let detail = format!("no capacitor joins {rail} to ground anywhere on the board; {} has {} on it", footprint.reference(), count(pins.len(), "power pin"));
                found.push(Raw::new(Cause::NoCapacitor, at, vec![footprint.reference().to_owned()], vec![rail.clone()], format!("{}, {}", listed(&names, 3), rail), detail, format!("add a capacitor from {rail} to ground near {}", footprint.reference())).sized(f64::MAX));
                continue;
            };
            let mut far: Vec<(usize, f64, &Decoupler)> = Vec::new();
            for &p in &pins {
                let pos = footprint.pads[p].pos;
                let nearest = caps.iter().map(|cap| (distance_mm(pos, cap.at), cap)).min_by(|a, b| a.0.total_cmp(&b.0)).expect("a rail with decouplers has one");
                paired(DecouplingPair { ic_pad: (f, p), cap_pad: nearest.1.pad, rail: net, ground: nearest.1.ground, distance_nm: (nearest.0 * 1e6).round() as i64 });
                if nearest.0 > DECOUPLING_REACH_MM {
                    far.push((p, nearest.0, nearest.1));
                }
            }
            if let Some(&(worst, distance, cap)) = far.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                let names: Vec<String> = far.iter().map(|(p, _, _)| pad_label(footprint, *p)).collect();
                let pins_said = if far.len() == pins.len() { count(pins.len(), "power pin") } else { format!("{} of {} power pins", far.len(), pins.len()) };
                let detail = format!("{pins_said} on {rail} {} no capacitor within {DECOUPLING_REACH_MM} mm; nearest is {} ({}) at {} mm", if far.len() == 1 { "has" } else { "have" }, cap.reference, cap.value, round(distance, 1));
                found.push(Raw::new(Cause::FarCapacitor, footprint.pads[worst].pos, vec![footprint.reference().to_owned(), cap.reference.clone()], vec![rail.clone()], format!("{}, {}", listed(&names, 3), cap.reference), detail, format!("move {} within {DECOUPLING_REACH_MM} mm of {}", cap.reference, pad_label(footprint, worst))).sized(distance).with_evidence(Evidence { measured: round(distance, 3), limit: DECOUPLING_REACH_MM, unit: "mm" }));
            }
        }
    }
    Pass { looked_at, not_judged, found }
}
