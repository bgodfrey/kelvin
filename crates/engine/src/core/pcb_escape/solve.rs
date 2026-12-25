use crate::geom::V2;

use super::augment::{Most, most};
use super::field::{Field, Ground};
use super::problem::{Problem, SURFACE, Want};
use super::search::{Path, Search};

const ROUNDS: usize = 6;
const UNTANGLES: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Way {
    Rest,
    Plane { via: V2 },
    Out { layer: usize, via: Option<V2>, path: Vec<V2> },
    NoSite,
    Shut,
}

impl Way {
    pub(crate) fn via(&self) -> Option<V2> {
        match self {
            Way::Plane { via } => Some(*via),
            Way::Out { via, .. } => *via,
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Full {
    pub(crate) pins: usize,
    pub(crate) room: usize,
    pub(crate) cut: Vec<(usize, V2)>,
}

pub(crate) struct Solution {
    pub(crate) ways: Vec<Way>,
    pub(crate) full: Option<Full>,
    pub(crate) crossings: usize,
    pub(crate) pairs: (usize, usize),
}

struct Round {
    field: Field,
    most: Most,
    crossings: usize,
    pairs: (usize, usize),
}

fn leaves(field: &Field, path: &Path) -> usize {
    field.layer_of(path[0] as usize)
}

fn round(problem: &Problem, ground: &Ground, seats: &[Option<V2>], dives: &[Option<V2>], before: Option<&Round>) -> Round {
    let field = Field::new(problem, ground, dives);
    let starts: Vec<Vec<usize>> = (0..problem.pins.len()).map(|pin| field.starts(problem, pin, seats[pin].filter(|_| dives[pin].is_some()))).collect();
    let keep = |path: &Option<Path>| path.clone().filter(|path| field.allows(path));
    let kept = before.map_or_else(|| vec![None; problem.pins.len()], |before| before.most.paths.iter().map(keep).collect());
    let mut search = Search::new(problem, &field, &starts, kept);
    search.greedy();
    let mut most = most(&field, &starts, &search.paths);
    let mut search = Search::new(problem, &field, &starts, most.paths);
    search.improve();
    search.couple();
    for _ in 0..UNTANGLES {
        if !search.uncross() {
            break;
        }
        search.improve();
    }
    let (crossings, pairs) = (search.crossings(), search.pairs());
    most.paths = std::mem::take(&mut search.paths);
    drop(search);
    Round { field, most, crossings, pairs }
}

fn escaped(round: &Round) -> usize {
    round.most.paths.iter().flatten().count()
}

fn settle(problem: &Problem, ground: &Ground, seats: &[Option<V2>], mut dives: Vec<Option<V2>>) -> Round {
    let mut best = round(problem, ground, seats, &dives, None);
    for _ in 0..ROUNDS {
        let mut freed = false;
        for (pin, path) in best.most.paths.iter().enumerate() {
            if path.as_ref().is_some_and(|path| leaves(&best.field, path) == SURFACE) && dives[pin].take().is_some() {
                freed = true;
            }
        }
        if !freed {
            break;
        }
        let next = round(problem, ground, seats, &dives, Some(&best));
        if escaped(&next) < escaped(&best) {
            break;
        }
        best = next;
    }
    best
}

fn from_surface(problem: &Problem, ground: &Ground, seats: &[Option<V2>]) -> Round {
    let needs = |pin: usize| problem.pins[pin].want == Want::Plane;
    let mut dives: Vec<Option<V2>> = seats.iter().enumerate().map(|(pin, seat)| seat.filter(|_| needs(pin))).collect();
    let mut best = round(problem, ground, seats, &dives, None);
    for _ in 0..ROUNDS {
        let stuck: Vec<usize> = (0..seats.len()).filter(|&pin| best.most.paths[pin].is_none() && dives[pin].is_none() && seats[pin].is_some()).collect();
        if stuck.is_empty() {
            break;
        }
        stuck.into_iter().for_each(|pin| dives[pin] = seats[pin]);
        let next = round(problem, ground, seats, &dives, Some(&best));
        if escaped(&next) < escaped(&best) {
            break;
        }
        best = next;
    }
    best
}

pub(crate) fn solve(problem: &Problem, seats: &[Option<V2>]) -> Solution {
    let ground = Ground::new(problem, seats);
    let mut best = settle(problem, &ground, seats, seats.to_vec());
    if !problem.is_array() {
        let other = from_surface(problem, &ground, seats);
        if (escaped(&other), best.crossings) > (escaped(&best), other.crossings) {
            best = other;
        }
    }
    let ways = problem.pins.iter().enumerate().map(|(pin, data)| way(&best, data.want, seats[pin], pin)).collect();
    let full = (!best.most.behind.is_empty()).then(|| Full {
        pins: best.most.behind.len(),
        room: best.most.cut.len(),
        cut: best.most.cut.iter().map(|&node| (best.field.layer_of(node), best.field.at(node))).collect(),
    });
    Solution { ways, full, crossings: best.crossings, pairs: best.pairs }
}

fn way(round: &Round, want: Want, seat: Option<V2>, pin: usize) -> Way {
    match want {
        Want::Nothing => Way::Rest,
        Want::Plane => seat.map_or(Way::NoSite, |via| Way::Plane { via }),
        Want::Leave { .. } => match &round.most.paths[pin] {
            Some(path) => {
                let layer = leaves(&round.field, path);
                let points = path.iter().map(|&node| round.field.at(node as usize)).collect();
                Way::Out { layer, via: seat.filter(|_| layer != SURFACE), path: points }
            }
            None if seat.is_none() => Way::NoSite,
            None => Way::Shut,
        },
    }
}
