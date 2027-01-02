use std::collections::BTreeMap;

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::track::BoardTrack;

use super::chip_swap::{Chip, Move};

pub(super) struct Found {
    pub(super) swaps: Vec<Move>,
    pub(super) refused: Vec<(&'static str, [String; 2], String)>,
}

pub(super) struct Change {
    pub(super) saved: i64,
    pub(super) crossings: i64,
}

impl Change {
    pub(super) fn saves_mm(&self) -> f64 {
        (self.saved as f64 / 1e3).round() / 1e3
    }
}

pub(super) struct Airlines {
    pads: BTreeMap<String, (V2, i32)>,
    ends: BTreeMap<i32, Vec<V2>>,
    others: Vec<(i32, Seg)>,
}

fn every<T: Clone>(items: &[T]) -> impl Iterator<Item = [T; 2]> + '_ {
    items.iter().enumerate().flat_map(|(index, one)| items[index + 1..].iter().map(move |other| [one.clone(), other.clone()]))
}

fn pairs_of(chip: &Chip) -> Vec<[String; 2]> {
    let pin = |net: &str| {
        let mut pins = chip.component.nets.iter().filter(|held| held.net_name == net);
        pins.next().filter(|_| pins.next().is_none()).map(|held| held.pin_name.clone())
    };
    let pair = |net: &str| match match_dp_suffix(net) {
        (1, mate, _) => Some([pin(net)?, pin(&mate)?]),
        _ => None,
    };
    chip.component.nets.iter().filter_map(|net| pair(&net.net_name)).collect()
}

pub(super) fn legal(chip: &Chip, kind: &str) -> Found {
    let asked = |name: &str| kind == "all" || kind == name;
    let mut found = Found { swaps: Vec::new(), refused: Vec::new() };
    if asked("gates") {
        for [one, other] in every(&chip.unit_names()) {
            match chip.gates(&one, &other) {
                Ok(swap) => found.swaps.push(swap),
                Err(why) => found.refused.push(("gates", [one, other], why.to_string())),
            }
        }
    }
    if asked("pairs") {
        for [one, other] in every(&pairs_of(chip)) {
            match chip.pairs(&one, &other) {
                Ok(swap) => found.swaps.push(swap),
                Err(why) => found.refused.push(("pairs", [one.join("/"), other.join("/")], why.to_string())),
            }
        }
    }
    if asked("pins") {
        let paired: Vec<String> = pairs_of(chip).into_iter().flatten().collect();
        let pins: Vec<String> = chip.component.nets.iter().map(|net| net.pin_name.clone()).filter(|number| !paired.contains(number)).filter(|number| chip.pin(number).is_ok() && chip.free(number).is_ok()).collect();
        found.swaps.extend(every(&pins).filter_map(|[one, other]| chip.pins(&one, &other).ok()));
    }
    found
}

fn nearest(at: V2, ends: &[V2]) -> Option<V2> {
    ends.iter().copied().min_by_key(|&end| ((end - at).squared_euclidean_norm(), end.x, end.y))
}

impl Airlines {
    pub(super) fn of(chip: &Chip, data: &ConnectivityData) -> Airlines {
        let footprint = &chip.board.footprints[chip.footprint];
        let pads = footprint.pads.iter().map(|pad| (pad.number.clone(), (pad.pos, pad.net))).collect();
        let mut ends: BTreeMap<i32, Vec<V2>> = BTreeMap::new();
        for (_, other) in chip.board.footprints.iter().enumerate().filter(|(index, _)| *index != chip.footprint) {
            other.pads.iter().filter(|pad| pad.net > 0).for_each(|pad| ends.entry(pad.net).or_default().push(pad.pos));
        }
        for track in &chip.board.tracks {
            let held = ends.entry(track.net()).or_default();
            match track {
                BoardTrack::Track(track) => held.extend([track.start, track.end]),
                BoardTrack::Via(via) => held.push(via.pos),
            }
        }
        let others = data.unconnected_edges().iter().map(|edge| (edge.net, Seg::new(edge.source_pos, edge.target_pos))).collect();
        Airlines { pads, ends, others }
    }

    fn lines(&self, pins: &[(V2, i32)]) -> Vec<(i32, Seg)> {
        pins.iter().filter_map(|&(at, net)| Some((net, Seg::new(at, nearest(at, self.ends.get(&net)?)?)))).collect()
    }

    fn crossings(&self, own: &[(i32, Seg)]) -> i64 {
        let cross = |a: &(i32, Seg), b: &(i32, Seg)| a.0 != b.0 && a.1.intersect(&b.1, true, false).is_some();
        let among = own.iter().enumerate().map(|(index, one)| own[index + 1..].iter().filter(|other| cross(one, other)).count()).sum::<usize>();
        let outside = |line: &&(i32, Seg)| !own.iter().any(|(net, _)| *net == line.0);
        let around = self.others.iter().filter(outside).map(|other| own.iter().filter(|one| cross(one, other)).count()).sum::<usize>();
        (among + around) as i64
    }

    pub(super) fn change(&self, swap: &Move) -> Change {
        let held = |number: &String| self.pads.get(number).copied().unwrap_or((V2::ZERO, 0));
        let before: Vec<(V2, i32)> = swap.pins.iter().flatten().map(held).collect();
        let after: Vec<(V2, i32)> = swap.pins.iter().flat_map(|[a, b]| [(held(a).0, held(b).1), (held(b).0, held(a).1)]).collect();
        let (before, after) = (self.lines(&before), self.lines(&after));
        let length = |lines: &[(i32, Seg)]| lines.iter().map(|(_, line)| f64::from(line.b.x - line.a.x).hypot(f64::from(line.b.y - line.a.y)).round() as i64).sum::<i64>();
        Change { saved: length(&before) - length(&after), crossings: self.crossings(&before) - self.crossings(&after) }
    }
}
