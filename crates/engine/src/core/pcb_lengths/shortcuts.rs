use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::describe::track_length;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Track};

use super::super::job::Job;
use super::super::pcb_escape::problem::apart;
use super::super::pcb_route_spec::Spec;
use super::contacts::Contacts;
use super::room::{Piece, Room};

const PARTS: usize = 8;
const LEAST: f64 = 1_000.0;
const CHOICES: usize = 8;
const SQUARE: f64 = -0.01;
const WAITING: usize = 65_536;
const POLLED: usize = 1_024;

struct Run {
    tracks: Vec<Track>,
    points: Vec<V2>,
}

pub(super) struct Shortcut {
    pub(super) saved: f64,
    pub(super) replaced: Vec<Track>,
    pub(super) line: Vec<V2>,
}

fn key(at: V2) -> (i32, i32) {
    (at.x, at.y)
}

fn runs(board: &Board, net: i32, measured: Option<&HashSet<Kiid>>, contacts: &Contacts, job: &Job) -> Vec<Run> {
    let mut tracks = Vec::new();
    let mut joints: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    let mut closed = HashSet::new();
    for item in board.tracks.iter().filter(|item| item.net() == net) {
        if job.cancelled() {
            return Vec::new();
        }
        match item {
            BoardTrack::Track(track) if !track.locked && measured.is_none_or(|measured| measured.contains(&track.uuid)) && contacts.between(track).next().is_none() => {
                [track.start, track.end].iter().for_each(|&end| joints.entry(key(end)).or_default().push(tracks.len()));
                closed.extend([track.start, track.end].into_iter().filter(|&end| contacts.holds_pad(track, end)).map(key));
                tracks.push(track.clone());
            }
            BoardTrack::Track(track) => closed.extend([key(track.start), key(track.end)]),
            BoardTrack::Via(via) => {
                closed.insert(key(via.pos));
            }
        }
    }
    let next = |at: V2, from: usize| match joints[&key(at)][..] {
        [a, b] if !closed.contains(&key(at)) && a != b => Some(if a == from { b } else { a }).filter(|&other| tracks[other].layer == tracks[from].layer && tracks[other].width == tracks[from].width),
        _ => None,
    };
    let mut taken = vec![false; tracks.len()];
    let mut found = Vec::new();
    for (first, track) in tracks.iter().enumerate() {
        let open = [track.start, track.end].into_iter().find(|&end| next(end, first).is_none());
        let Some(start) = open.filter(|_| !taken[first]) else { continue };
        let mut run = Run { tracks: Vec::new(), points: vec![start] };
        let mut at = Some((start, first));
        while let Some((from, index)) = at {
            taken[index] = true;
            let to = if tracks[index].start == from { tracks[index].end } else { tracks[index].start };
            run.tracks.push(tracks[index].clone());
            run.points.push(to);
            at = next(to, index).filter(|&other| !taken[other]).map(|other| (to, other));
        }
        found.push(run);
    }
    found
}

fn ways(a: V2, b: V2) -> [Vec<V2>; 2] {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let slant = dx.abs().min(dy.abs());
    let diagonal = V2::new(slant * dx.signum(), slant * dy.signum());
    [V2::new(a.x + diagonal.x, a.y + diagonal.y), V2::new(b.x - diagonal.x, b.y - diagonal.y)].map(|corner| {
        let mut line = vec![a, corner, b];
        line.dedup();
        line
    })
}

fn way_length(a: V2, b: V2) -> f64 {
    let (dx, dy) = (f64::from(b.x - a.x).abs(), f64::from(b.y - a.y).abs());
    dx.max(dy) + dx.min(dy) * (std::f64::consts::SQRT_2 - 1.0)
}

fn toward(a: V2, b: V2) -> (f64, f64) {
    let long = apart(a, b).max(1.0);
    (f64::from(b.x - a.x) / long, f64::from(b.y - a.y) / long)
}

fn blunt(line: &[V2]) -> bool {
    line.windows(3).all(|at| {
        let (into, out) = (toward(at[0], at[1]), toward(at[1], at[2]));
        into.0 * out.0 + into.1 * out.1 > SQUARE
    })
}

struct Stop {
    track: usize,
    part: usize,
    at: V2,
    far: f64,
}

impl Run {
    fn stops(&self) -> Vec<Stop> {
        let mut stops = Vec::new();
        let mut far = 0.0;
        for (index, track) in self.tracks.iter().enumerate() {
            let (a, b) = (self.points[index], self.points[index + 1]);
            let long = track_length(track);
            let parts = if track.mid.is_some() { 1 } else { PARTS.min((long / f64::from(track.width)) as usize).max(1) };
            stops.extend((0..parts).map(|part| {
                let share = part as f64 / parts as f64;
                let at = V2::new(a.x + (f64::from(b.x - a.x) * share).round() as i32, a.y + (f64::from(b.y - a.y) * share).round() as i32);
                Stop { track: index, part, at, far: far + long * share }
            }));
            far += long;
        }
        stops.push(Stop { track: self.tracks.len(), part: 0, at: self.points[self.tracks.len()], far });
        stops
    }

    fn lines(&self, from: &Stop, to: &Stop) -> impl Iterator<Item = Vec<V2>> + use<> {
        let head = (from.part > 0).then(|| self.points[from.track]);
        let tail = (to.part > 0).then(|| self.points[to.track + 1]);
        ways(from.at, to.at).into_iter().map(move |way| head.into_iter().chain(way).chain(tail).collect::<Vec<V2>>()).filter(|line| blunt(line))
    }
}

#[derive(Clone, Copy)]
struct Choice {
    saved: f64,
    run: usize,
    from: usize,
    to: usize,
}

struct Finder<'a, F> {
    runs: Vec<(Run, Vec<Stop>)>,
    excess: f64,
    fits: F,
    job: &'a Job,
    waiting: Vec<Choice>,
    kept: Vec<(Choice, Vec<V2>)>,
}

impl<F: FnMut(&Track, &[V2]) -> bool> Finder<'_, F> {
    fn rank(&self, one: &Choice, other: &Choice) -> Ordering {
        let misses = |choice: &Choice| choice.saved < self.excess;
        let by_length = if misses(one) { other.saved.total_cmp(&one.saved) } else { one.saved.total_cmp(&other.saved) };
        misses(one).cmp(&misses(other)).then(by_length).then((one.run, one.from, one.to).cmp(&(other.run, other.from, other.to)))
    }

    fn may_win(&self, choice: &Choice) -> bool {
        self.kept.len() < CHOICES || self.rank(choice, &self.kept[CHOICES - 1].0).is_lt()
    }

    fn settle(&mut self) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.sort_unstable_by(|one, other| self.rank(one, other));
        for (index, choice) in waiting.drain(..).enumerate() {
            if !self.may_win(&choice) || index.is_multiple_of(POLLED) && self.job.cancelled() {
                break;
            }
            let (run, stops) = &self.runs[choice.run];
            let (from, to) = (&stops[choice.from], &stops[choice.to]);
            let track = &run.tracks[from.track];
            for line in run.lines(from, to).filter(|line| (self.fits)(track, line)).collect::<Vec<_>>() {
                let at = self.kept.partition_point(|(kept, _)| self.rank(kept, &choice).is_le());
                self.kept.insert(at, (choice, line));
                self.kept.truncate(CHOICES);
            }
        }
        self.waiting = waiting;
    }

    fn look(&mut self, run: usize, from: usize) {
        for to in from + 1..self.runs[run].1.len() {
            let stops = &self.runs[run].1;
            let (one, other) = (&stops[from], &stops[to]);
            let choice = Choice { saved: other.far - one.far - way_length(one.at, other.at), run, from, to };
            if other.track > one.track && choice.saved > LEAST && self.may_win(&choice) {
                self.waiting.push(choice);
                if self.waiting.len() == WAITING {
                    self.settle();
                }
            }
        }
    }

    fn best(mut self) -> Vec<Shortcut> {
        for run in 0..self.runs.len() {
            for from in 0..self.runs[run].1.len() {
                if self.job.cancelled() {
                    return Vec::new();
                }
                self.look(run, from);
            }
        }
        self.settle();
        let shortcut = |(choice, line): (Choice, Vec<V2>)| {
            let (run, stops) = &self.runs[choice.run];
            let (from, to) = (&stops[choice.from], &stops[choice.to]);
            Shortcut { saved: choice.saved, replaced: run.tracks[from.track..to.track + usize::from(to.part > 0)].to_vec(), line }
        };
        self.kept.into_iter().map(shortcut).collect()
    }
}

pub(super) fn best(board: &Board, room: &Room, spec: &mut Spec, layers: &[PcbLayerId], (net, measured): (i32, Option<&HashSet<Kiid>>), excess: f64, job: &Job) -> Vec<Shortcut> {
    let runs = runs(board, net, measured, &Contacts::of(board, net, layers), job).into_iter().map(|run| {
        let stops = run.stops();
        (run, stops)
    });
    let fits = |track: &Track, line: &[V2]| {
        let Some(layer) = layers.iter().position(|&layer| layer == track.layer) else { return false };
        line.windows(2).all(|pair| {
            let piece = Piece { layer, a: pair[0], b: pair[1], radius: track.width / 2 };
            let gaps: BTreeMap<i32, i32> = room.beside(&piece).into_iter().map(|other| (other, if other > 0 { spec.sizes(other, track.layer, pair[0]).clearance } else { 0 })).collect();
            let own = spec.sizes(net, track.layer, pair[0]).clearance;
            room.clear(&piece, |other| (other != net).then(|| gaps[&other].max(own)), &[])
        })
    };
    Finder { runs: runs.collect(), excess, fits, job, waiting: Vec::new(), kept: Vec::new() }.best()
}
