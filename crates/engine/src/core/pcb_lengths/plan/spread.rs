use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::pcb::track::{BoardTrack, Track};

use crate::core::pcb_escape::problem::apart;
use super::super::contacts::Contacts;
use super::super::host::{dot, toward};
use super::{Changed, Matcher, Piece, Signal, State};

const SHIFTS: [f64; 6] = [2_000_000.0, 1_400_000.0, 1_000_000.0, 700_000.0, 500_000.0, 350_000.0];
const REACH: f64 = 2_000_000.0;
const SHORTEST: f64 = 1_000_000.0;
const DEEPEST: usize = 3;
const PARALLEL: f64 = 1e-3;
const FLAT: f64 = 0.1;

const SPANS: [(f64, f64); 6] = [(0.0, 1.0), (0.0, 0.75), (0.25, 1.0), (0.0, 0.5), (0.25, 0.75), (0.5, 1.0)];

type Way = (f64, f64);

#[derive(Clone, Copy)]
struct Shift {
    out: Way,
    far: f64,
    span: (f64, f64),
}

impl Shift {
    fn every(out: Way) -> Vec<Shift> {
        let mut all: Vec<Shift> = SHIFTS.iter().flat_map(|&far| SPANS.map(|span| Shift { out, far, span })).collect();
        all.sort_by(|a, b| (b.far * (b.span.1 - b.span.0)).total_cmp(&(a.far * (a.span.1 - a.span.0))));
        all
    }
}

fn from(a: V2, b: V2) -> Way {
    (f64::from(b.x) - f64::from(a.x), f64::from(b.y) - f64::from(a.y))
}

fn moved(at: V2, way: Way, far: f64) -> V2 {
    V2::new(at.x + (way.0 * far).round() as i32, at.y + (way.1 * far).round() as i32)
}

fn beside(track: &Track, out: Way, other: &Track) -> bool {
    let along = toward(track.start, track.end);
    let there = toward(other.start, other.end);
    let across = dot(from(track.start, other.start), out);
    let [a, b] = [other.start, other.end].map(|at| dot(from(track.start, at), along));
    let shared = a.max(b).min(apart(track.start, track.end)) - a.min(b).max(0.0);
    other.layer == track.layer && other.mid.is_none() && (along.0 * there.1 - along.1 * there.0).abs() < PARALLEL && across > 0.0 && across < REACH && shared > SHORTEST
}

pub(super) struct Bent {
    removed: Vec<Track>,
    added: Vec<Track>,
}

impl Bent {
    pub(super) fn changed(&self) -> Changed {
        Changed { removed: self.removed.iter().map(|track| track.uuid).collect(), added: self.added.iter().cloned().map(BoardTrack::Track).collect() }
    }
}

impl Matcher<'_> {
    fn next_to(&self, track: &Track, out: Way, nets: &BTreeSet<i32>) -> Vec<Track> {
        let mut found: Vec<Track> = self.work.tracks.iter().filter_map(|item| match item {
            BoardTrack::Track(other) if nets.contains(&other.net) && other.net != track.net && beside(track, out, other) => Some(other.clone()),
            _ => None,
        }).collect();
        found.sort_by_key(|other| (dot(from(track.start, other.start), out) as i64, other.start.x, other.start.y));
        found
    }

    fn sole_neighbour(&self, track: &Track, end: V2, contacts: &Contacts) -> Option<Track> {
        let ends = self.work.tracks.iter().filter(|item| item.net() == track.net && item.uuid() != track.uuid);
        let mut touching = ends.filter(|item| match item {
            BoardTrack::Track(other) => other.start == end || other.end == end,
            BoardTrack::Via(via) => via.pos == end,
        });
        match (touching.next(), touching.next()) {
            (Some(BoardTrack::Track(other)), None) if other.layer == track.layer && other.mid.is_none() && !other.locked && other.width == track.width && !other.has_solder_mask && other.local_solder_mask_margin.is_none() && contacts.between(other).next().is_none() && !contacts.holds_pad(track, end) => Some(other.clone()),
            _ => None,
        }
    }

    fn corner(&self, track: &Track, (end, inward): (V2, Way), (shift, kept): (Shift, f64), contacts: &Contacts) -> (Vec<V2>, Option<Track>) {
        if let Some(other) = self.sole_neighbour(track, end, contacts).filter(|_| kept == 0.0) {
            let far = if other.start == end { other.end } else { other.start };
            let way = toward(far, end);
            let climb = dot(way, shift.out);
            if climb.abs() > FLAT && apart(far, end) + shift.far / climb > f64::from(track.width) {
                return (vec![far, moved(end, way, shift.far / climb)], Some(other));
            }
        }
        let first = moved(end, inward, kept.max(f64::from(track.width)));
        (vec![end, first, moved(moved(first, inward, shift.far), shift.out, shift.far)], None)
    }

    fn bent(&self, track: &Track, shift: Shift) -> Option<Bent> {
        let contacts = Contacts::of(&self.work, track.net, &[track.layer]);
        if track.locked || track.has_solder_mask || track.local_solder_mask_margin.is_some() || contacts.between(track).next().is_some() {
            return None;
        }
        let along = toward(track.start, track.end);
        let long = apart(track.start, track.end);
        let (mut line, before) = self.corner(track, (track.start, along), (shift, shift.span.0 * long), &contacts);
        let (mut rest, after) = self.corner(track, (track.end, (-along.0, -along.1)), (shift, (1.0 - shift.span.1) * long), &contacts);
        if dot(from(*line.last()?, *rest.last()?), along) < SHORTEST / 2.0 {
            return None;
        }
        rest.reverse();
        line.extend(rest);
        let added = line.windows(2).filter(|pair| pair[0] != pair[1]).map(|pair| {
            Track { start: pair[0], end: pair[1], uuid: crate::kiid::Kiid::random(), ..track.clone() }
        }).collect();
        Some(Bent { removed: [Some(track.clone()), before, after].into_iter().flatten().collect(), added })
    }

    pub(super) fn apply(&mut self, bent: &Bent) {
        self.swap(&bent.removed, &bent.added);
    }

    fn swap(&mut self, removed: &[Track], added: &[Track]) {
        removed.iter().for_each(|track| self.room.remove_track(track));
        for track in added {
            let layer = self.layers.iter().position(|&layer| layer == track.layer).expect("a signal layer");
            self.room.add_track(&Piece { layer, a: track.start, b: track.end, radius: track.width / 2 }, track.net);
        }
        self.work.tracks.retain(|item| !removed.iter().any(|track| track.uuid == item.uuid()));
        self.work.tracks.extend(added.iter().cloned().map(BoardTrack::Track));
    }

    fn slide(&mut self, track: &Track, shift: Shift, nets: &BTreeSet<i32>, deep: usize) -> Option<Vec<Bent>> {
        if self.job.cancelled() || !self.work.tracks.iter().any(|t| t.uuid() == track.uuid) {
            return None;
        }
        let layer = self.layers.iter().position(|&layer| layer == track.layer)?;
        let bent = self.bent(track, shift)?;
        let mut slid = Vec::new();
        if deep > 0 {
            for other in self.next_to(track, shift.out, nets) {
                slid.extend(self.slide(&other, Shift { span: (0.0, 1.0), ..shift }, nets, deep - 1).unwrap_or_default());
            }
        }
        let pieces = bent.added.iter().map(|t| Piece { layer, a: t.start, b: t.end, radius: t.width / 2 });
        let own = self.spec.sizes(track.net, track.layer, track.start).clearance;
        let gaps: BTreeMap<_, _> = pieces.clone().flat_map(|piece| self.room.beside(&piece)).filter(|&net| net > 0 && net != track.net)
            .map(|net| (net, self.spec.sizes(net, track.layer, track.start).clearance.max(own))).collect();
        let gap = |net: i32| (net != track.net).then(|| gaps.get(&net).copied().unwrap_or(own));
        if bent.removed.iter().all(|old| self.work.tracks.iter().any(|item| item.uuid() == old.uuid)) && pieces.into_iter().all(|piece| self.room.clear(&piece, gap, &[])) {
            self.swap(&bent.removed, &bent.added);
            slid.push(bent);
            return Some(slid);
        }
        slid.iter().rev().for_each(|bent| self.swap(&bent.added, &bent.removed));
        None
    }

    pub(super) fn spread(&mut self, signals: &[Signal], short: &[usize]) -> Vec<(usize, Bent)> {
        let alone = signals.iter().enumerate().filter(|(_, signal)| signal.partners.is_empty() && signal.window.is_none() && signal.state != State::Open);
        let owners: BTreeMap<i32, usize> = alone.flat_map(|(index, signal)| signal.nets.iter().map(move |&net| (net, index))).collect();
        let nets: BTreeSet<i32> = owners.keys().copied().collect();
        if owners.values().copied().collect::<BTreeSet<_>>().len() < 2 {
            return Vec::new();
        }
        let every: Vec<i32> = nets.iter().copied().collect();
        let part = self.part(&self.work, &every);
        let whole = std::mem::replace(&mut self.work, part);
        let mut slid = Vec::new();
        for &index in short {
            if self.job.cancelled() || signals[index].nets.iter().any(|net| !nets.contains(net)) {
                continue;
            }
            let mut hosts: Vec<Track> = self.work.tracks.iter().filter_map(|item| match item {
                BoardTrack::Track(track) if signals[index].nets.contains(&track.net) && !track.locked && track.mid.is_none() && apart(track.start, track.end) > SHORTEST => Some(track.clone()),
                _ => None,
            }).collect();
            hosts.sort_by(|a, b| apart(b.start, b.end).total_cmp(&apart(a.start, a.end)).then((a.start.x, a.start.y).cmp(&(b.start.x, b.start.y))));
            for host in hosts {
                let along = toward(host.start, host.end);
                for out in [(-along.1, along.0), (along.1, -along.0)] {
                    for other in self.next_to(&host, out, &nets) {
                        let found = Shift::every(out).into_iter().find_map(|shift| self.slide(&other, shift, &nets, DEEPEST));
                        slid.extend(found.into_iter().flatten());
                    }
                }
            }
        }
        self.work = whole;
        slid.into_iter().map(|bent| (owners[&bent.removed[0].net], bent)).collect()
    }
}
