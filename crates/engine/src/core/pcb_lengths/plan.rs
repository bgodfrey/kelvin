use std::collections::{BTreeMap, BTreeSet, HashSet};

use rayon::prelude::*;

use crate::backplane::compatible;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::report::Violation;
use crate::pcb::layer::{LayerType, PcbLayerId};
use crate::pcb::track::BoardTrack;
use crate::router::pcb_tuning_pattern::PatternChange;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_escape::chip::signal_stack;
use super::super::pcb_escape::frame::Frame;
use super::super::pcb_escape::laid::{push_track, refused};
use super::super::pcb_escape::outline::Bounds;
use super::super::pcb_escape::problem::Rules;
use super::super::pcb_escape::walls::Walls;
use super::super::pcb_escape::whole::Whole;
use super::super::pcb_pair::windows;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_guard::{Harm, blamed};
use super::super::pcb_route_spec::{Spec, Window};
use super::super::pcb_route_tune::{measured, whole_length};
use super::super::pcb_route_verify::violations;
use super::bumps::choose;
use super::chain::Chains;
use super::delay::{as_inner_track, scale};
use super::host::{Bump, Host};
use super::room::{Piece, Room};
use super::shortcuts::{self, Shortcut};

mod spread;

const OF_NETS: [DrcCode; 3] = [DrcCode::LengthOutOfRange, DrcCode::SkewOutOfRange, DrcCode::DiffPairUncoupledLengthTooLong];
const MOST_HOSTS: usize = 12;
const TRIES: usize = 4;
const SHORTCUTS: usize = 4;
const PASSES: usize = 3;
const ORDERS: usize = 4;
const CLOSER: i64 = 4;
const WOBBLE: i64 = 50_000;
const SKEW: i64 = 50_000;
const SKEW_BUMP: f64 = 4.0;
const NEARER: usize = 2;

#[derive(PartialEq)]
pub(super) enum State {
    Matched,
    Open,
    TooLong,
    Short,
    Refused,
}

pub(super) struct Signal {
    pub(super) nets: Vec<i32>,
    pub(super) partners: Vec<i32>,
    pub(super) window: Option<Window>,
    skew: bool,
    pub(super) before: i64,
    pub(super) after: i64,
    pub(super) ends: Option<(i64, i64)>,
    pub(super) asked: i64,
    target: i64,
    within: i64,
    pub(super) state: State,
}

pub(super) struct Matched {
    pub(super) signals: Vec<Signal>,
    pub(super) added: Vec<BoardTrack>,
    pub(super) removed: BTreeSet<Kiid>,
}

#[derive(Clone)]
pub(super) struct Goal {
    pub(super) target: Option<i64>,
    pub(super) within: i64,
    pub(super) closest: bool,
    pub(super) chip: BTreeMap<i32, i64>,
    pub(super) outer: Option<f64>,
}

#[derive(Clone, Default)]
struct Changed {
    added: Vec<BoardTrack>,
    removed: BTreeSet<Kiid>,
}

impl Changed {
    fn on(&self, board: &Board) -> Board {
        let mut board = board.clone();
        board.tracks.retain(|item| !self.removed.contains(&item.uuid()));
        board.tracks.extend(self.added.iter().cloned());
        board
    }

    fn then(mut self, next: Changed) -> Changed {
        self.added.retain(|item| !next.removed.contains(&item.uuid()));
        self.added.extend(next.added);
        self.removed.extend(next.removed);
        self
    }
}

struct Matcher<'a> {
    inputs: &'a RouterInputs,
    goal: &'a Goal,
    by_height: bool,
    job: &'a Job,
    chains: Chains,
    spec: Spec,
    layers: Vec<PcbLayerId>,
    room: Room,
    work: Board,
    empty: Board,
}

impl Matcher<'_> {
    fn part(&self, whole: &Board, nets: &[i32]) -> Board {
        let mut board = self.empty.clone();
        let known: BTreeSet<i32> = nets.iter().flat_map(|&net| [Some(net), self.spec.net(net).and_then(|spec| spec.partner)]).flatten().collect();
        board.nets.iter_mut().enumerate().filter(|(code, _)| !known.contains(&(*code as i32))).for_each(|(_, name)| name.clear());
        board.footprints = whole.footprints.iter().filter(|footprint| footprint.pads.iter().any(|pad| nets.contains(&pad.net))).cloned().collect();
        board.tracks = whole.tracks.iter().filter(|item| nets.contains(&item.net())).cloned().collect::<Vec<_>>().into();
        board
    }

    fn length(&self, whole: &Board, nets: &[i32], window: Option<&Window>) -> (i64, Option<HashSet<Kiid>>) {
        let board = self.part(whole, nets);
        match window {
            Some(window) => measured(&board, self.inputs, nets[0], window).map_or((0, None), |found| (found.length, Some(found.items))),
            None => {
                let chip: i64 = nets.iter().filter_map(|net| self.goal.chip.get(net)).sum();
                let copper = match self.goal.outer {
                    Some(outer) => as_inner_track(&board, nets, outer, self.by_height),
                    None => nets.iter().map(|&net| whole_length(&board, self.inputs, net)).sum(),
                };
                (copper + self.chains.bridged(nets) + chip, None)
            }
        }
    }

    fn sides(&self, board: &Board, signal: &Signal) -> Vec<i64> {
        let sides = [&signal.nets, &signal.partners].into_iter().filter(|nets| !nets.is_empty());
        sides.map(|nets| self.length(board, nets, signal.window.as_ref()).0).collect()
    }

    fn every_side(&self, board: &Board, signals: &[Signal]) -> Vec<Vec<i64>> {
        signals.par_iter().map(|signal| self.sides(board, signal)).collect()
    }

    fn longest_others(&self, board: &Board, signals: &[Signal]) -> BTreeMap<Option<String>, i64> {
        let asked: BTreeSet<&str> = signals.iter().filter(|signal| signal.skew).filter_map(|signal| Some(signal.window.as_ref()?.rule.as_str())).collect();
        let own: BTreeSet<i32> = signals.iter().flat_map(|signal| signal.nets.iter().chain(&signal.partners)).copied().collect();
        let mut longest = BTreeMap::new();
        for net in (1..board.nets.len() as i32).filter(|net| !asked.is_empty() && !own.contains(net)) {
            for (window, _) in windows(&self.spec, net).into_iter().filter(|(window, skew)| *skew && asked.contains(window.rule.as_str())) {
                let length = self.length(board, &[net], Some(&window)).0;
                longest.entry(Some(window.rule)).and_modify(|held: &mut i64| *held = length.max(*held)).or_insert(length);
            }
        }
        longest
    }

    fn shorten(&mut self, net: i32, window: Option<&Window>, most: i64) -> Changed {
        let mut changed = Changed::default();
        for _ in 0..SHORTCUTS {
            let (length, measured) = self.length(&self.work, &[net], window);
            if length <= most || self.job.cancelled() {
                break;
            }
            let choices = shortcuts::best(&self.work, &self.room, &mut self.spec, &self.layers, (net, measured.as_ref()), (length - most) as f64, self.job);
            let apart = |board: &Board| unjoined(&self.part(board, &[net])).len();
            let before = apart(&self.work);
            let tried = choices.into_iter().map(|shortcut| {
                let track = &shortcut.replaced[0];
                let mut next = Changed { added: Vec::new(), removed: shortcut.replaced.iter().map(|track| track.uuid).collect() };
                shortcut.line.windows(2).for_each(|pair| push_track(&mut next.added, pair[0], pair[1], track.layer, track.width, net));
                let shorter = next.on(&self.work);
                (shortcut, next, shorter)
            });
            let as_planned = |(shortcut, _, shorter): &(Shortcut, Changed, Board)| (length - self.length(shorter, &[net], window).0 - (shortcut.saved * scale(self.goal.outer, shortcut.replaced[0].layer)) as i64).abs() <= SKEW && apart(shorter) <= before;
            let Some((shortcut, next, shorter)) = tried.into_iter().find(as_planned) else { break };
            let track = &shortcut.replaced[0];
            let layer = self.layers.iter().position(|&layer| layer == track.layer).expect("a signal layer");
            shortcut.replaced.iter().for_each(|track| self.room.remove_track(track));
            shortcut.line.windows(2).for_each(|pair| self.room.add_track(&Piece { layer, a: pair[0], b: pair[1], radius: track.width / 2 }, net));
            self.work = shorter;
            changed = changed.then(next);
        }
        changed
    }

    fn bring(&mut self, signal: &Signal) -> Changed {
        let mut changed = Changed::default();
        for &net in signal.nets.iter().chain(&signal.partners).filter(|_| signal.nets.len() == 1) {
            changed = changed.then(self.shorten(net, signal.window.as_ref(), signal.target + signal.within - WOBBLE.min(signal.within / 2)));
        }
        changed.then(self.lengthen(signal))
    }

    fn reach(&mut self, pairs: &[(i32, Option<i32>)], window: Option<&Window>, (target, within): (i64, i64), tallest: Option<f64>) -> Changed {
        let nets: Vec<i32> = pairs.iter().map(|&(net, _)| net).collect();
        let (before, measured) = self.length(&self.work, &nets, window);
        let mut hosts: Vec<Host> = pairs.iter().flat_map(|&pair| Host::of(&self.work, &self.room, &mut self.spec, &self.layers, pair)).collect();
        hosts.retain(|host| measured.as_ref().is_none_or(|measured| host.ids().any(|id| measured.contains(&id))));
        hosts.sort_by(|a, b| b.length.total_cmp(&a.length));
        hosts.truncate(MOST_HOSTS);
        let mut asked = target - before;
        let mut best = (asked.abs(), Vec::new(), Changed::default());
        for _ in 0..TRIES {
            let bumps = choose(&hosts, &self.room, asked as f64, tallest, self.job);
            let changed = drawn(&hosts, &bumps);
            let missing = target - self.length(&changed.on(&self.work), &nets, window).0;
            if missing.abs() < best.0 {
                best = (missing.abs(), bumps, changed);
            }
            asked += missing;
            if missing.abs() <= within / CLOSER || missing == target - before || asked <= 0 || self.job.cancelled() {
                break;
            }
        }
        let (_, bumps, changed) = best;
        for (host, bumps) in hosts.iter().zip(&bumps).filter(|(_, bumps)| !bumps.is_empty()) {
            host.lanes.iter().for_each(|lane| self.room.remove_track(&lane.track));
            host.occupy(&mut self.room, bumps);
        }
        self.work = changed.on(&self.work);
        changed
    }

    fn runs_apart(&mut self, pairs: &[(i32, Option<i32>)], length: i64) -> bool {
        let hosts = pairs.iter().flat_map(|&pair| Host::of(&self.work, &self.room, &mut self.spec, &self.layers, pair));
        compatible() && hosts.map(|host| host.length).sum::<f64>() * 2.0 < length as f64
    }

    fn lengthen(&mut self, signal: &Signal) -> Changed {
        let goal = (signal.target, signal.within);
        let pairs: Vec<(i32, Option<i32>)> = signal.nets.iter().map(|&net| (net, self.spec.net(net).and_then(|spec| spec.partner).filter(|partner| signal.partners.contains(partner)))).collect();
        let window = signal.window.as_ref();
        if signal.partners.is_empty() {
            return self.reach(&pairs, window, goal, None);
        }
        let sides = [&signal.nets, &signal.partners].map(|nets| self.length(&self.work, nets, window).0);
        if self.runs_apart(&pairs, sides[0].min(sides[1])) {
            return [(&signal.nets, sides[0]), (&signal.partners, sides[1])].into_iter().filter(|(_, length)| goal.0 - length > SKEW).fold(Changed::default(), |changed, (nets, _)| {
                let alone: Vec<(i32, Option<i32>)> = nets.iter().map(|&net| (net, None)).collect();
                changed.then(self.reach(&alone, window, (goal.0, SKEW), None))
            });
        }
        let common = goal.0 - sides[0].max(sides[1]);
        let mut changed = if common > goal.1 { self.reach(&pairs, window, (sides[0] + common, goal.1), None) } else { Changed::default() };
        let sides = [&signal.nets, &signal.partners].map(|nets| self.length(&self.work, nets, window).0);
        let (short, length, long) = if sides[0] < sides[1] { (&signal.nets, sides[0], sides[1]) } else { (&signal.partners, sides[1], sides[0]) };
        let long = long.min(goal.0 + goal.1 - WOBBLE.min(goal.1 / 2));
        let alone: Vec<(i32, Option<i32>)> = short.iter().map(|&net| (net, None)).collect();
        if long - length > SKEW {
            changed = changed.then(self.reach(&alone, window, (long, SKEW), Some(SKEW_BUMP)));
        }
        if self.length(&self.work, short, window).0 < goal.0 - goal.1 {
            changed = changed.then(self.reach(&alone, window, (long, SKEW), None));
        }
        changed
    }
}

impl Matcher<'_> {
    fn in_order(&mut self, signals: &[Signal], order: &[usize]) -> Vec<(usize, Changed)> {
        let mut changes = Vec::new();
        for _ in 0..PASSES {
            let sides = self.every_side(&self.work, signals);
            let off = |&index: &usize| sides[index].iter().any(|length| (length - signals[index].target).abs() > signals[index].within);
            for index in order.iter().copied().filter(off) {
                if self.job.cancelled() {
                    break;
                }
                let changed = self.bring(&signals[index]);
                changes.push((index, changed));
            }
        }
        changes
    }

    fn best_of_orders(&mut self, signals: &[Signal], mut order: Vec<usize>) -> Tuned {
        let start = (self.room.clone(), self.work.clone());
        let mut best = Tuned { missing: i64::MAX, short: Vec::new(), changes: Vec::new() };
        for _ in 0..ORDERS {
            let changes = self.in_order(signals, &order);
            let sides = self.every_side(&self.work, signals);
            let missing = |index: usize| sides[index].iter().map(|length| (signals[index].target - signals[index].within - length).max(0)).max().unwrap_or(0);
            let off = |index: usize| sides[index].iter().map(|length| ((signals[index].target - length).abs() - signals[index].within).max(0)).max().unwrap_or(0);
            let all: i64 = order.iter().map(|&index| off(index)).sum();
            if all >= best.missing {
                break;
            }
            let (mut next, rest): (Vec<usize>, Vec<usize>) = order.iter().partition(|&&index| missing(index) > 0);
            best = Tuned { missing: all, short: next.clone(), changes };
            let done = next.is_empty();
            next.extend(rest);
            if done || next == order || self.job.cancelled() {
                break;
            }
            order = next;
            (self.room, self.work) = start.clone();
        }
        best
    }

    fn with_room_made(&mut self, signals: &[Signal], order: &[usize]) -> (Changes, Option<Changes>) {
        let start = (self.room.clone(), self.work.clone());
        let best = self.best_of_orders(signals, order.to_vec());
        if best.short.is_empty() || self.job.cancelled() {
            return (best.changes, None);
        }
        (self.room, self.work) = start.clone();
        let slid = self.spread(signals, &best.short);
        let mut count = 1;
        while best.missing > 0 && count < 2 * slid.len() && !self.job.cancelled() {
            let some = &slid[..count.min(slid.len())];
            (self.room, self.work) = start.clone();
            some.iter().for_each(|(_, bent)| self.apply(bent));
            let next = self.best_of_orders(signals, order.to_vec());
            if next.missing == 0 {
                let slides = some.iter().map(|(owner, bent)| (*owner, bent.changed()));
                return (slides.chain(next.changes).collect(), Some(best.changes));
            }
            count *= 2;
        }
        (best.changes, None)
    }
}

type Changes = Vec<(usize, Changed)>;

struct Tuned {
    missing: i64,
    short: Vec<usize>,
    changes: Vec<(usize, Changed)>,
}

fn joined(changes: &[(usize, Changed)]) -> Changed {
    changes.iter().fold(Changed::default(), |all, (_, next)| all.then(next.clone()))
}

fn drawn(hosts: &[Host], bumps: &[Vec<Bump>]) -> Changed {
    let mut changed = Changed::default();
    for (host, bumps) in hosts.iter().zip(bumps).filter(|(_, bumps)| !bumps.is_empty()) {
        changed.removed.extend(host.ids());
        for (track, line) in host.drawn(bumps) {
            line.windows(2).for_each(|pair| push_track(&mut changed.added, pair[0], pair[1], track.layer, track.width, track.net));
        }
    }
    changed
}

fn unjoined(board: &Board) -> Vec<i32> {
    ConnectivityData::build(&mut board.clone()).unconnected_edges().iter().map(|edge| edge.net).collect()
}

fn signals(board: &Board, spec: &Spec, chains: &Chains, nets: &BTreeSet<i32>, by_rule: bool) -> Vec<Signal> {
    let unjoined: BTreeSet<i32> = unjoined(board).into_iter().collect();
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for &net in nets {
        if seen.contains(&net) {
            continue;
        }
        let partner = spec.net(net).and_then(|spec| spec.partner);
        let windows_of = |net: i32| if by_rule { windows(spec, net) } else { Vec::new() };
        let of_partner = partner.map_or_else(Vec::new, windows_of);
        let windows = windows_of(net);
        let chain = |net: i32| if windows.is_empty() && of_partner.is_empty() { chains.from(net) } else { vec![net] };
        let (nets, partners) = (chain(net), partner.map_or_else(Vec::new, chain));
        seen.extend(nets.iter().chain(&partners).copied());
        let open = nets.iter().chain(&partners).any(|net| unjoined.contains(net));
        let of_net: BTreeSet<String> = windows.iter().map(|(window, _)| window.rule.clone()).collect();
        for (window, skew) in of_partner.into_iter().filter(|(window, _)| !of_net.contains(&window.rule)) {
            let state = if open { State::Open } else { State::Matched };
            found.push(Signal { nets: partners.clone(), partners: Vec::new(), window: Some(window), skew, before: 0, after: 0, ends: None, asked: 0, target: 0, within: 0, state });
        }
        let kinds: Vec<(Option<Window>, bool)> = if windows.is_empty() { vec![(None, false)] } else { windows.into_iter().map(|(window, skew)| (Some(window), skew)).collect() };
        found.extend(kinds.into_iter().map(|(window, skew)| Signal { nets: nets.clone(), partners: partners.clone(), window, skew, before: 0, after: 0, ends: None, asked: 0, target: 0, within: 0, state: if open { State::Open } else { State::Matched } }));
    }
    found
}

fn aim(signals: &mut [Signal], goal: &Goal, mut longest: BTreeMap<Option<String>, i64>) {
    let group = |signal: &Signal| signal.window.as_ref().map(|window| window.rule.clone());
    for signal in signals.iter().filter(|signal| signal.skew || signal.state != State::Open) {
        let held = longest.entry(group(signal)).or_default();
        *held = (*held).max(signal.before);
    }
    let mut most_of: BTreeMap<(i32, i64), i64> = BTreeMap::new();
    for signal in signals.iter().filter(|signal| !signal.skew) {
        if let Some(most) = signal.window.as_ref().and_then(|window| window.max) {
            for &net in signal.nets.iter().chain(&signal.partners) {
                most_of.entry((net, signal.before)).and_modify(|held| *held = most.min(*held)).or_insert(most);
            }
        }
    }
    for signal in signals {
        let longest = longest.get(&group(signal)).copied().unwrap_or_default();
        (signal.target, signal.within) = match signal.window.as_ref().map(|window| (window.min, window.max)) {
            Some((Some(min), Some(max))) => (min + (max - min) / 2, (max - min) / 2),
            Some((Some(min), None)) => (min.max(signal.before), goal.within),
            Some((None, Some(most))) if signal.skew => (longest, goal.within.max(most / 2).min(most)),
            Some((None, Some(most))) if signal.before <= most => (signal.before, most - signal.before),
            Some((None, Some(most))) => (most - goal.within.min(most / 2), goal.within.min(most / 2)),
            _ => (goal.target.unwrap_or(longest), goal.within),
        };
        let most = signal.nets.iter().chain(&signal.partners).filter_map(|&net| most_of.get(&(net, signal.before))).min();
        signal.asked = signal.target;
        signal.target = most.map_or(signal.target, |&most| signal.target.min(most - signal.within));
    }
}

fn room(board: &Board, design: &BoardDesignSettings, layers: &[PcbLayerId]) -> Room {
    let area = Bounds::whole(board);
    let rules = Rules { width: 0, clearance: 0, via: 0, drill: 0, hole_gap: 0, hole_clearance: design.hole_clearance };
    Room::new(Walls::new(board, design, Frame::whole_board(), area, layers, rules).collect(|_, _| false, |_| 0))
}

type Mark = (DrcCode, Option<String>, BTreeSet<i32>);
type Known = Vec<(Mark, Vec<Kiid>)>;

fn mark(violation: &Violation, net_of: &BTreeMap<Kiid, i32>) -> Mark {
    (violation.code, violation.rule.as_ref().map(|rule| rule.name.clone()), violation.items.iter().filter_map(|id| net_of.get(id)).copied().collect())
}

fn long_known(board: &Board, inputs: &RouterInputs, job: &Job) -> Known {
    let net_of: BTreeMap<Kiid, i32> = board.tracks.iter().map(|item| (item.uuid(), item.net())).collect();
    let found = violations(inputs.board_file(), inputs.project_file(), inputs.rules(), board.clone(), Some(&OF_NETS), &[], job);
    found.into_iter().filter(|violation| !violation.excluded).map(|violation| (mark(&violation, &net_of), violation.items)).collect()
}

fn new_harms(whole: &Whole, known: &Known, after: &Board, changes: &[(usize, Changed)]) -> Result<Vec<Harm>, CommandError> {
    let net_of: BTreeMap<Kiid, i32> = after.tracks.iter().map(|item| (item.uuid(), item.net())).collect();
    let mut old: BTreeMap<&Mark, usize> = BTreeMap::new();
    for (mark, _) in known.iter().filter(|(_, items)| changes.iter().any(|(_, changed)| items.iter().any(|id| changed.removed.contains(id)))) {
        *old.entry(mark).or_default() += 1;
    }
    whole.harms_but(after, |harms| {
        let mut old = old.clone();
        harms.retain(|harm| match harm {
            Harm::Rule(violation) => match old.get_mut(&mark(violation, &net_of)).filter(|left| **left > 0) {
                Some(left) => {
                    *left -= 1;
                    false
                }
                None => true,
            },
            Harm::Split { .. } => true,
        });
    })
}

fn harmed(whole: &Whole, known: &Known, after: &Board, changes: &[(usize, Changed)]) -> Result<BTreeSet<usize>, CommandError> {
    let harms = new_harms(whole, known, after, changes)?;
    if harms.is_empty() {
        return Ok(BTreeSet::new());
    }
    let laid: Vec<Vec<BoardTrack>> = changes.iter().map(|(_, changed)| changed.added.clone()).collect();
    let found: BTreeSet<usize> = blamed(&harms, &laid).into_iter().map(|index| changes[index].0).collect();
    Ok(if found.is_empty() { changes.iter().map(|(index, _)| *index).collect() } else { found })
}

fn faults(board: &Board, bare: &Board, inputs: &RouterInputs, (signals, changes): (&[Signal], &[(usize, Changed)]), job: &Job) -> Result<BTreeSet<usize>, CommandError> {
    let removed: BTreeSet<Kiid> = changes.iter().flat_map(|(_, changed)| changed.removed.iter().copied()).collect();
    let mut without = bare.clone();
    without.tracks.retain(|item| !removed.contains(&item.uuid()));
    let planned: Vec<(usize, &BoardTrack)> = changes.iter().flat_map(|(signal, changed)| changed.added.iter().map(move |item| (*signal, item))).filter(|(_, item)| !removed.contains(&item.uuid())).collect();
    let mut bad: BTreeSet<usize> = refused(&without, inputs, &planned, job)?.into_iter().map(|bad| bad.owner).collect();
    let cut = unjoined(&joined(changes).on(board));
    bad.extend(changes.iter().map(|(index, _)| *index).filter(|&index| signals[index].nets.iter().chain(&signals[index].partners).any(|net| cut.contains(net))));
    Ok(bad)
}

impl Matched {
    pub(super) fn spread(&self) -> i64 {
        let ends = self.signals.iter().filter_map(|signal| signal.ends);
        ends.clone().map(|(_, most)| most).max().unwrap_or_default() - ends.map(|(least, _)| least).min().unwrap_or_default()
    }

    fn reached(&self) -> Option<i64> {
        self.signals.iter().filter(|signal| matches!(signal.state, State::Short | State::Refused)).filter_map(|signal| Some(signal.ends?.0)).min().filter(|_| self.signals.iter().all(|signal| signal.window.is_none()))
    }
}

pub(super) fn plan(board: &Board, inputs: &RouterInputs, nets: &BTreeSet<i32>, goal: &Goal, job: &Job) -> Result<Matched, CommandError> {
    let mut best = plan_for(board, inputs, nets, goal, job)?;
    let mut reached = best.reached();
    for _ in 0..NEARER {
        let Some(target) = reached.filter(|_| goal.closest && !job.cancelled()) else { break };
        let next = plan_for(board, inputs, nets, &Goal { target: Some(target), ..goal.clone() }, job)?;
        reached = next.reached().filter(|&lower| lower < target);
        if next.spread() + WOBBLE < best.spread() {
            best = next;
        }
    }
    Ok(best)
}

fn layers_of(board: &Board, signals: &[Signal]) -> Vec<PcbLayerId> {
    let own: BTreeSet<i32> = signals.iter().flat_map(|signal| signal.nets.iter().chain(&signal.partners)).copied().collect();
    let used: BTreeSet<PcbLayerId> = board.tracks.iter().filter_map(|item| match item {
        BoardTrack::Track(track) if compatible() && own.contains(&track.net) && board.layer_type(track.layer) != LayerType::Power => Some(track.layer),
        _ => None,
    }).collect();
    let signal = signal_stack(board);
    let mut layers = board.enabled_layers.cu_stack();
    layers.retain(|layer| signal.contains(layer) || used.contains(layer));
    layers
}

fn plan_for(board: &Board, inputs: &RouterInputs, nets: &BTreeSet<i32>, goal: &Goal, job: &Job) -> Result<Matched, CommandError> {
    let design = BoardDesignSettings::load(inputs.project_file(), board);
    let every: BTreeSet<i32> = (1..board.nets.len() as i32).collect();
    let spec = Spec::read(board, inputs.board_file(), inputs.project_file(), inputs.rules(), &every, Some(job));
    let chains = Chains::of(board, &spec);
    let mut signals = signals(board, &spec, &chains, nets, goal.target.is_none() && goal.chip.is_empty() && goal.outer.is_none());
    let layers = layers_of(board, &signals);
    let mut bare = board.clone();
    bare.zones.retain(|zone| zone.is_rule_area || zone.is_teardrop_area());
    let held = board.group_locked_items();
    bare.tracks.iter_mut().filter(|item| held.contains(&item.uuid())).for_each(|item| match item {
        BoardTrack::Track(track) => track.locked = true,
        BoardTrack::Via(via) => via.locked = true,
    });
    let mut empty = bare.clone();
    empty.footprints.clear();
    empty.tracks.clear();
    empty.drawings.clear();
    let mut matcher = Matcher { empty, inputs, goal, by_height: design.use_height_for_length_calcs, job, chains, room: room(board, &design, &layers), layers, spec, work: bare.clone() };
    let sides = matcher.every_side(&bare, &signals);
    for (signal, sides) in signals.iter_mut().zip(sides) {
        signal.before = sides.into_iter().max().unwrap_or_default();
    }
    let others = matcher.longest_others(board, &signals);
    aim(&mut signals, goal, others);
    let mut order: Vec<usize> = (0..signals.len()).filter(|&index| signals[index].state != State::Open).collect();
    order.sort_by_key(|&index| (signals[index].before - signals[index].target, index));
    let (mut changes, mut fallback) = matcher.with_room_made(&signals, &order);
    let mut bad = BTreeSet::new();
    let check = if changes.is_empty() { None } else { Some((Whole::of(board, inputs, job)?, long_known(board, inputs, job))) };
    while let Some((whole, known)) = check.as_ref().filter(|_| !changes.is_empty()) {
        let mut found = faults(board, &bare, inputs, (&signals, &changes), job)?;
        if found.is_empty() {
            found = harmed(whole, known, &joined(&changes).on(board), &changes)?;
        }
        if found.is_empty() {
            break;
        }
        if let Some(original) = fallback.take() {
            changes = original;
            continue;
        }
        let spoiled: BTreeSet<i32> = found.iter().flat_map(|&index| signals[index].nets.iter().chain(&signals[index].partners).copied()).collect();
        changes.retain(|(index, _)| signals[*index].nets.iter().chain(&signals[*index].partners).all(|net| !spoiled.contains(net)));
        bad.extend(found);
    }
    let whole = joined(&changes);
    let after = whole.on(&bare);
    let sides = matcher.every_side(&after, &signals);
    for ((index, signal), sides) in signals.iter_mut().enumerate().zip(sides).filter(|((_, signal), _)| signal.state != State::Open) {
        signal.ends = sides.iter().copied().min().zip(sides.iter().copied().max());
        signal.after = sides.into_iter().max_by_key(|length| (length - signal.target).abs()).unwrap_or_default();
        signal.state = match signal.after - signal.target {
            _ if bad.contains(&index) => State::Refused,
            over if over > signal.within => State::TooLong,
            _ if signal.after < signal.asked - signal.within => State::Short,
            _ => State::Matched,
        };
    }
    let own: BTreeSet<Kiid> = board.tracks.iter().map(BoardTrack::uuid).collect();
    Ok(Matched { signals, added: whole.added, removed: whole.removed.intersection(&own).copied().collect() })
}

pub(in crate::core) fn first_harm(board: &Board, inputs: &RouterInputs, after: &Board, changes: &[PatternChange], job: &Job) -> Result<Option<String>, CommandError> {
    let mut changed = Changed::default();
    for change in changes {
        match change {
            PatternChange::Add { item, .. } => changed.added.push(item.clone()),
            PatternChange::Remove(id) => drop(changed.removed.insert(*id)),
        }
    }
    let (whole, known) = (Whole::of(board, inputs, job)?, long_known(board, inputs, job));
    let harms = new_harms(&whole, &known, after, &[(0, changed)])?;
    Ok(harms.first().map(|harm| match harm {
        Harm::Rule(violation) => format!("the new copper would fail the design rules check: {}", violation.message),
        Harm::Split { net, .. } => format!("the new copper would cut {}", board.net_name(*net)),
    }))
}
