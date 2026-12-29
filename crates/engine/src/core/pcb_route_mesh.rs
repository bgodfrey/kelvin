use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;

use super::CommandError;
use super::job::Job;
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{Checked, Checkpoints, Plan};
use super::pcb_route_spec::Spec;

mod couples;
mod crew;
mod distance;
mod ground;
mod halo;
mod heap;
mod hunt;
mod judge;
mod lattice;
mod lay;
mod negotiate;
mod nets;
pub(super) mod openings;
mod polish;
mod pours;
mod search;
mod setup;
mod stubs;
mod style;
mod walls;
mod warm;
mod ways;
mod web;

use couples::Couple;
use hunt::Hunt;
use judge::{Cut, Judge, Lost, Scar, Verdict};
use lay::Laid;
use negotiate::Mesh;
use nets::Net;
use warm::Warm;
use polish::Change;

const CHECKS: usize = 10;
const FIRST_PRESSURE: u32 = 300;
const REPAIR_PRESSURE: u32 = 6_000;
const PATIENCE: usize = 4;
const HARVESTS: usize = 30;
const RESTARTS: u32 = 4;
const WORTH_A_HARVEST: usize = 20;
const LARGE: usize = 500;
const SURE_CUTS: usize = 15;
const FIRST_HARVEST: usize = 40_000_000;
const EARLY_HARVEST: usize = 4_000_000;
const POLISHES: usize = 8;
const LOOKS: usize = 40;
const POLISHED_VIA_LENGTH: i32 = 6_000_000;
const CROWDED: usize = 3_000;
const PAIRED_CONNECTIONS: usize = 2_500;
const EFFORT: usize = 400_000_000;

#[derive(Clone, Copy)]
struct Recipe {
    cells: i32,
    via_length: i32,
    first_via_length: i32,
}

const RECIPES: [Recipe; 4] = [
    Recipe { cells: 4, via_length: 1_500_000, first_via_length: 12_000_000 },
    Recipe { cells: 6, via_length: 1_500_000, first_via_length: 6_000_000 },
    Recipe { cells: 4, via_length: 800_000, first_via_length: 800_000 },
    Recipe { cells: 5, via_length: 1_500_000, first_via_length: 1_500_000 },
];

struct Tried {
    effort: usize,
    open: Option<usize>,
    bad: BTreeSet<usize>,
    state: Option<(Board, Warm)>,
}

pub(super) struct Request<'a> {
    pub(super) plan: &'a Plan,
    pub(super) base: &'a Board,
    pub(super) inputs: &'a RouterInputs,
    pub(super) spec: &'a RefCell<Spec>,
    pub(super) job: &'a Job,
}

fn starts(plan: &Plan, base: &Board, spec: &Spec) -> BTreeMap<i32, V2> {
    let kept = |net: i32| !plan.windows.contains_key(&net) && !spec.net(net).is_some_and(|net| net.counted);
    let mut starts: BTreeMap<i32, V2> = BTreeMap::new();
    for connection in plan.connections.iter().filter(|connection| kept(connection.net)) {
        starts.entry(connection.net).or_insert(connection.from);
    }
    for &net in plan.plane_nets.iter().filter(|&&net| kept(net)) {
        let pads = base.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == net);
        if let Some(at) = pads.map(|pad| pad.pos).next() {
            starts.entry(net).or_insert(at);
        }
    }
    starts
}

pub(super) fn route(request: &Request<'_>, checkpoints: &mut Checkpoints) -> Result<(), CommandError> {
    let Request { plan, base, inputs, spec, job } = *request;
    let starts = starts(plan, base, &spec.borrow());
    if starts.is_empty() {
        return Ok(());
    }
    let crowded = plan.connections.len() > CROWDED;
    let recipes = RECIPES.map(|recipe| if crowded { Recipe { first_via_length: recipe.via_length, ..recipe } } else { recipe });
    let finish_first = plan.connections.len() > PAIRED_CONNECTIONS && job.search_time_left().is_some();
    let couples = if finish_first { Vec::new() } else { couples::couples(base, inputs, &starts.keys().copied().collect(), job)? };
    let mut hunt = Hunt::of(request, &starts, couples);
    let mut best = recipes[0];
    for recipe in recipes {
        if hunt.is_over(checkpoints) {
            return Ok(());
        }
        if hunt.with(recipe, checkpoints)? {
            best = recipe;
        }
    }
    if hunt.kept.is_empty() || hunt.is_over(checkpoints) {
        return Ok(());
    }
    hunt.without_pairs(best, checkpoints)
}

fn retie(mesh: &mut Mesh<'_>, board: &Board, base_tracks: usize) {
    let mut bare = board.clone();
    bare.tracks.truncate(base_tracks);
    let data = ConnectivityData::build(&mut bare);
    for index in 0..mesh.nets.len() {
        let net = &mesh.nets[index];
        if !net.poured && net.groups > 0 {
            continue;
        }
        let ties = nets::ties(&bare, &data, mesh.lattice, &mesh.walls[net.style], net, base_tracks);
        let net = &mut mesh.nets[index];
        (net.terminals, net.groups, net.zones, net.cover) = (ties.terminals, ties.groups, ties.zones, ties.cover);
        mesh.unreachable.retain(|&(other, _)| other != index);
    }
}

struct Desk<'a> {
    request: &'a Request<'a>,
    base: &'a Board,
    couples: &'a [&'a Couple],
    judge: Judge<'a>,
}

type Found = Result<Checked, Verdict>;

impl Desk<'_> {
    fn offer(&self, checked: Checked, checkpoints: &mut Checkpoints) -> bool {
        let Request { plan, base, inputs, job, .. } = *self.request;
        checkpoints.offer(plan, base, inputs, checked, job)
    }

    fn look(&self, mesh: &mut Mesh<'_>) -> Option<Found> {
        let placed = self.judge.placed(mesh, &lay::lay(mesh, self.base));
        mesh.remove(&placed.bad);
        let laid = lay::lay(mesh, self.base);
        let board = self.judge.pour(&laid)?;
        let mut verdict = self.judge.poured(mesh, &laid, &board);
        retie(mesh, &board, self.base.tracks.len());
        placed.scars.iter().for_each(|scar| mesh.scar(scar));
        verdict.couples.extend(placed.couples);
        verdict.lost.extend(placed.lost);
        verdict.unowned += placed.bad.len();
        self.finish(mesh, &laid, &board, verdict, false)
    }

    fn inspect(&self, mesh: &mut Mesh<'_>, hasty: bool) -> Option<Found> {
        let laid = lay::lay(mesh, self.base);
        let placed = self.judge.placed(mesh, &laid);
        if placed.faults() > placed.couples.len() {
            return Some(Err(placed)).filter(|_| !self.request.job.cancelled());
        }
        let board = self.judge.pour(&laid)?;
        let mut poured = self.judge.poured(mesh, &laid, &board);
        poured.couples.extend(placed.couples);
        retie(mesh, &board, self.base.tracks.len());
        self.finish(mesh, &laid, &board, poured, hasty)
    }

    fn finish(&self, mesh: &Mesh<'_>, laid: &[Laid], board: &Board, mut verdict: Verdict, hasty: bool) -> Option<Found> {
        let found = if verdict.faults() > 0 {
            if hasty {
                verdict.lost.extend(self.judge.splits(mesh, board));
            }
            Err(verdict)
        } else {
            self.judge.checked(laid, self.couples, board, mesh)
        };
        Some(found).filter(|_| !self.request.job.cancelled())
    }

    fn cutters(&self, mesh: &Mesh<'_>, lost: &[Lost], count: usize) -> BTreeSet<(usize, usize)> {
        lost.iter().flat_map(|&Lost { net, at, cut }| {
            match cut {
                Some(Cut::Path(path)) => return vec![path],
                Some(Cut::Couple(_)) => return Vec::new(),
                None => {}
            }
            let pours: Vec<bool> = mesh.lattice.layers.iter().map(|&layer| self.base.zones.iter().any(|zone| zone.net == net && !zone.is_rule_area && zone.layers.contains(layer))).collect();
            mesh.nearby(net, at, &pours, count)
        }).collect()
    }

    fn has_time(&self) -> bool {
        let job = self.request.job;
        !self.couples.is_empty() && job.search_time_left().is_none_or(|left| left > job.elapsed())
    }

    fn shun(&self, mesh: &Mesh<'_>, verdict: &mut Verdict, count: usize) {
        for lost in &verdict.lost {
            let net = lost.net;
            for (index, slot) in self.cutters(mesh, std::slice::from_ref(lost), count) {
                let over = mesh.nets[index].paths[slot].nodes.iter().copied().filter(|&node| self.judge.cuts(net, mesh.lattice.layers[mesh.lattice.split(node).0], mesh.lattice.at(node)));
                verdict.scars.extend(over.map(|node| {
                    let (layer, x, y) = mesh.lattice.split(node);
                    Scar { layers: layer..layer + 1, at: (x, y), reach: judge::SCAR_REACH, depth: judge::SCAR }
                }));
                verdict.bad.insert((index, slot));
            }
        }
    }

    fn harvest(&self, mesh: &mut Mesh<'_>, checkpoints: &mut Checkpoints, most: usize, hasty: bool) -> Option<usize> {
        let live = mesh.nets.clone();
        let unreachable = mesh.unreachable.clone();
        mesh.prune();
        let open = Some(mesh.open()).filter(|&open| open <= most);
        if open.is_some() {
            self.salvage(mesh, checkpoints, hasty);
        }
        mesh.adopt(live);
        mesh.unreachable = unreachable;
        open
    }

    fn salvage(&self, mesh: &mut Mesh<'_>, checkpoints: &mut Checkpoints, hasty: bool) {
        let mut wider = 1;
        for turn in 0..HARVESTS {
            let Verdict { mut bad, mut couples, detached, mut lost, .. } = match self.inspect(mesh, hasty) {
                None => return,
                Some(Ok(checked)) => {
                    self.offer(checked, checkpoints);
                    return;
                }
                Some(Err(verdict)) => verdict,
            };
            lost.extend(detached.into_iter().map(|(net, _, at)| Lost { net, at, cut: None }));
            if !lost.is_empty() {
                if turn > SURE_CUTS {
                    lost.iter_mut().for_each(|lost| lost.cut = None);
                }
                let named: Vec<usize> = lost.iter().filter_map(|lost| if let Some(Cut::Couple(couple)) = lost.cut { Some(couple) } else { None }).collect();
                let cutters = self.cutters(mesh, &lost, wider);
                if !named.is_empty() {
                    couples.extend(named);
                } else if cutters.is_empty() {
                    couples.extend(0..self.couples.len());
                }
                bad.extend(cutters);
                if lost.iter().any(|lost| lost.cut.is_none()) {
                    wider *= 2;
                }
            }
            if bad.is_empty() && couples.is_empty() {
                return;
            }
            mesh.remove(&bad);
            if !couples.is_empty() {
                let kept: Vec<&Couple> = self.couples.iter().enumerate().filter(|(index, _)| !couples.contains(index)).map(|(_, &couple)| couple).collect();
                let base = couples::with_couples(self.request.base, &kept);
                let desk = Desk { request: self.request, base: &base, couples: &kept, judge: self.judge.over(&base, couples::owners(&kept)) };
                return desk.salvage(mesh, checkpoints, hasty);
            }
        }
    }

    fn settle(&self, mesh: &mut Mesh<'_>, mut changes: Vec<Change>, looks: &mut usize) -> usize {
        while !changes.is_empty() {
            let found = if *looks > 0 { self.inspect(mesh, false) } else { None };
            *looks = looks.saturating_sub(1);
            let verdict = match found {
                None => {
                    mesh.revert(&changes, &mut Vec::new());
                    return 0;
                }
                Some(Ok(_)) if mesh.open() == 0 => return changes.len(),
                Some(found) => found.err().unwrap_or_default(),
            };
            let named: BTreeSet<usize> = verdict.bad.iter().map(|&(net, _)| net).collect();
            let (undone, mut kept): (Vec<Change>, Vec<Change>) = changes.into_iter().partition(|change| named.contains(&change.net));
            if undone.is_empty() && kept.len() > 1 {
                let later = kept.split_off(kept.len() / 2);
                mesh.revert(&later, &mut kept);
                let settled = self.settle(mesh, kept, looks);
                let later = mesh.apply(later);
                return settled + self.settle(mesh, later, looks);
            }
            if undone.is_empty() {
                mesh.revert(&kept, &mut Vec::new());
                return 0;
            }
            mesh.revert(&undone, &mut kept);
            changes = kept;
        }
        0
    }

    fn polish(&self, mesh: &mut Mesh<'_>, via_cost: u32, checkpoints: &mut Checkpoints) {
        let job = self.request.job;
        for _ in 0..POLISHES {
            let vias = mesh.vias();
            let changes = mesh.polish(via_cost);
            let settled = self.settle(mesh, changes, &mut LOOKS.clone());
            if settled > 0 && let Some(Ok(checked)) = self.inspect(mesh, false) {
                self.offer(checked, checkpoints);
            }
            let now = mesh.vias();
            if job.cancelled() || 100 * vias.saturating_sub(now) < vias {
                break;
            }
        }
    }
}

fn attempt(request: &Request<'_>, recipe: Recipe, starts: &BTreeMap<i32, V2>, couples: &[&Couple], warm: Option<Warm>, last: bool, checkpoints: &mut Checkpoints) -> Result<Tried, CommandError> {
    let Request { plan, base: before, inputs, spec, job } = *request;
    let base = &couples::with_couples(before, couples);
    let judge = Judge::new(plan, before, base, couples::owners(couples), inputs, job, checkpoints.guard(plan, before, inputs, job));
    let survey = setup::Survey { plan, base, inputs, starts, recipe, coupled: base.tracks.len() - before.tracks.len(), job };
    let (tool, styles) = survey.styles(&mut spec.borrow_mut())?;
    let mut crew = crew::Crew::of(tool, &plan.world_board(base), inputs)?;
    let Some(lattice) = survey.lattice(&styles) else {
        return Ok(Tried { effort: 0, open: None, bad: BTreeSet::new(), state: None });
    };
    let mut mesh = survey.mesh(&lattice, styles, &mut crew, spec, &judge.bridged);
    drop(crew);
    if job.cancelled() {
        return Ok(Tried { effort: 0, open: None, bad: BTreeSet::new(), state: None });
    }
    retie(&mut mesh, base, base.tracks.len());
    let mut order: Vec<usize> = (0..mesh.nets.len()).collect();
    order.sort_by_key(|&index| (mesh.nets[index].bounds(&lattice).map_or(0, |bounds| bounds.span()), index));
    let desk = Desk { request, base, couples, judge };
    let mut best: Option<(usize, usize, Vec<Net>)> = None;
    let mut next = EARLY_HARVEST;
    let whole = mesh.open();
    let step = whole / WORTH_A_HARVEST;
    let mut harvested = if whole > LARGE { whole / 2 } else { whole };
    let (mut clean, mut halved) = (false, false);
    let mut steady = (usize::MAX / 4, 0);
    let first = usize::from(warm.is_some_and(|warm| warm.into(&mut mesh)));
    let ended = |mesh: Mesh<'_>, open: Option<usize>, bad: BTreeSet<usize>| Tried { effort: mesh.effort(), open, bad, state: Some((desk.judge.with_copper(&lay::lay(&mesh, base)), Warm::of(mesh))) };
    for check in first..CHECKS {
        let mut between = |mesh: &mut Mesh<'_>| {
            let empty_late = || checkpoints.held_open().is_none() && job.search_time_left().is_some_and(|left| left < job.elapsed() / 2);
            let hurried = !halved && if couples.is_empty() { empty_late() } else { !desk.has_time() };
            halved |= hurried;
            if hurried || mesh.effort() >= next {
                if !desk.has_time() {
                    let most = if hurried { usize::MAX } else { harvested.saturating_sub(step) };
                    harvested = desk.harvest(mesh, checkpoints, most, hurried && couples.is_empty()).unwrap_or(harvested);
                }
                next = mesh.effort() + (mesh.effort() / 2).max(FIRST_HARVEST);
            }
        };
        mesh.negotiate(&order, check == 0, if check == 0 { FIRST_PRESSURE } else { REPAIR_PRESSURE * check as u32 }, &mut between);
        mesh.prune();
        if best.as_ref().is_some_and(|&(_, at, _)| check > at + PATIENCE) {
            break;
        }
        let Some(found) = desk.look(&mut mesh) else { break };
        let mut verdict = match found {
            Ok(checked) => {
                desk.offer(checked, checkpoints);
                Verdict::default()
            }
            Err(verdict) => verdict,
        };
        if !verdict.couples.is_empty() {
            if checkpoints.held_open().is_none() && job.search_time_left().is_some_and(|left| left < job.elapsed() * RESTARTS) {
                desk.harvest(&mut mesh, checkpoints, usize::MAX, true);
            }
            return Ok(ended(mesh, None, verdict.couples));
        }
        let open = mesh.open();
        verdict.lost.retain(|lost| open == 0 || !starts.contains_key(&lost.net));
        let faults = verdict.faults();
        let meshed = plan.connections.iter().filter(|connection| starts.contains_key(&connection.net)).count();
        job.reach(meshed.saturating_sub(open + faults));
        desk.shun(&mesh, &mut verdict, 1 << check);
        mesh.learn(verdict);
        if best.as_ref().is_none_or(|(least, ..)| open + faults < *least) {
            best = Some((open + faults, check, mesh.nets.clone()));
            if open + faults > 0 && mesh.effort() > FIRST_HARVEST && !desk.has_time() {
                desk.harvest(&mut mesh, checkpoints, usize::MAX, false);
            }
        }
        if 4 * (open + faults) <= 3 * steady.0 {
            steady = (open + faults, check);
        }
        clean = open + faults == 0;
        if clean || !couples.is_empty() && check > steady.1 + 1 {
            break;
        }
    }
    if clean && last {
        desk.polish(&mut mesh, (POLISHED_VIA_LENGTH / lattice.pitch) as u32 * search::STEP, checkpoints);
    } else if let Some((_, _, nets)) = best.filter(|_| !clean) {
        mesh.adopt(nets);
    }
    let blockers = couples::blockers(couples, &mesh, |stuck| {
        let starts = &starts.iter().filter(|(net, _)| stuck.contains(net)).map(|(&net, &at)| (net, at)).collect();
        ways::in_the_way(&setup::Survey { base: before, starts, coupled: 0, ..survey }, spec, &desk.judge.bridged, couples, &mesh)
    })?;
    if !clean && (blockers.is_empty() || !desk.has_time()) {
        desk.harvest(&mut mesh, checkpoints, usize::MAX, false);
    }
    let open = mesh.open();
    Ok(ended(mesh, Some(open), blockers))
}
