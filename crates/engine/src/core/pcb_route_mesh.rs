use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;

use super::CommandError;
use super::job::Job;
use super::pcb_escape::whole::Whole;
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{Checked, Checkpoints, Entry, Plan};
use super::pcb_route_spec::Spec;
use super::pcb_route_verify::board_with;

pub(super) mod blind;
mod couples;
mod crew;
mod distance;
mod exits;
mod ground;
mod halo;
mod heap;
mod detour;
mod hunt;
mod judge;
mod lattice;
mod lay;
mod limited;
mod negotiate;
mod nets;
pub(super) mod openings;
mod ordinary;
mod polish;
mod pours;
mod row;
mod skirts;
mod search;
mod setup;
mod spacing;
mod stubs;
mod style;
mod timed;
mod walls;
mod warm;
mod ways;
mod web;

use couples::Couple;
use hunt::Hunt;
use judge::{Baseline, Cut, Judge, Lost, Scar, Verdict};
use lay::Laid;
pub(super) use lay::laid_narrower;
use negotiate::Mesh;
use nets::Net;
use warm::Warm;
use polish::Change;

const CHECKS: usize = 10;
const FIRST_PRESSURE: u32 = 300;
const REPAIR_PRESSURE: u32 = 6_000;
const PATIENCE: usize = 4;
const HARVESTS: usize = 30;
const FIRST_TIMED_ROUND: usize = 12;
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
const DENSE: usize = 2_500;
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

#[derive(Default)]
struct Tried {
    effort: usize,
    open: Option<usize>,
    bad: BTreeSet<usize>,
    trapped: BTreeSet<i32>,
    state: Option<(Board, Warm)>,
}

struct Request<'a> {
    plan: &'a Plan,
    base: &'a Board,
    original: &'a Board,
    fixed: &'a [Entry],
    pending: Cell<Option<detour::Pending>>,
    inputs: &'a RouterInputs,
    spec: &'a RefCell<Spec>,
    job: &'a Job,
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

pub(super) fn route(plan: &Plan, original: &Board, inputs: &RouterInputs, spec: &RefCell<Spec>, job: &Job, checkpoints: &mut Checkpoints) -> Result<(), CommandError> {
    let starts = starts(plan, original, &spec.borrow());
    if starts.is_empty() {
        return Ok(());
    }
    let mut wanted: BTreeSet<_> = starts.keys().copied().collect();
    wanted.extend(plan.windows.keys().copied());
    let dense = plan.connections.len() > DENSE;
    let timed = !plan.windows.is_empty();
    let shield = if dense && !timed { Some(row::screen(plan, original, inputs, spec, &wanted, job)?) } else { None };
    let mut couples = couples::couples(shield.as_ref().unwrap_or(original), inputs, plan, &wanted, dense, job)?;
    let requested = shield.as_ref().map(|_| Hunt::counts(&couples));
    drop(shield);
    let mut fixed = Vec::new();
    if timed || dense {
        let Some(guard) = checkpoints.guard(plan, original, inputs, job) else { return Ok(()) };
        let whole = Whole::guarded(original, inputs, job, guard.clone());
        if timed && dense && !couples.is_empty() {
            couples::complete(plan, original, inputs, spec, &whole, &mut couples, job)?;
            couples::close_ends(plan, original, inputs, spec, &whole, &mut couples, job)?;
        } else {
            couples::screen(&mut couples, original, &whole, timed)?;
        }
        if timed {
            let paired = couples::with_couples(original, &couples.iter().collect::<Vec<_>>());
            fixed = timed::route(plan, &paired, inputs, spec, job, &guard)?;
        }
    }
    let with_lengths = (!fixed.is_empty()).then(|| board_with(original, &fixed));
    let base = with_lengths.as_ref().unwrap_or(original);
    let request = &Request { plan, base, original, fixed: &fixed, pending: Cell::default(), inputs, spec, job };
    let crowded = plan.connections.len() > CROWDED;
    let recipes = RECIPES.map(|recipe| if crowded { Recipe { first_via_length: recipe.via_length, ..recipe } } else { recipe });
    let mut hunt = Hunt::of(request, &starts, couples, requested);
    let mut best = recipes[0];
    for recipe in recipes {
        if hunt.is_over(checkpoints) {
            break;
        }
        if hunt.with(recipe, checkpoints)? {
            best = recipe;
        }
    }
    if !hunt.kept.is_empty() && !hunt.is_over(checkpoints) {
        hunt.without_pairs(best, checkpoints)?;
    }
    if dense && !timed && plan.full_check && !job.cancelled() {
        checkpoints.recouple(plan, original, inputs, job)?;
    }
    Ok(())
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

struct Inspection {
    checked: Checked,
    laid: Vec<Laid>,
    board: Board,
}

fn dense_timed(plan: &Plan) -> bool {
    plan.connections.len() > DENSE && !plan.windows.is_empty()
}

impl Desk<'_> {
    fn save_initial(&self, mesh: &Mesh<'_>, checkpoints: &mut Checkpoints) {
        let Request { plan, original, inputs, job, fixed, .. } = *self.request;
        if (!self.couples.is_empty() || !fixed.is_empty())
            && self.judge.placed(mesh, &[]).faults() == 0
            && let Some(board) = self.judge.pour(&[])
            && self.judge.poured(mesh, &[], &board).faults() == 0
            && let Ok(checked) = self.judge.checked(&[], self.couples, fixed, &board, mesh)
            && !checked.log.is_empty()
        {
            checkpoints.save(plan, original, inputs, checked.log, job);
        }
    }

    fn offer(&self, checked: Checked, checkpoints: &mut Checkpoints) -> bool {
        let Request { plan, original, inputs, job, .. } = *self.request;
        let accepted = checkpoints.offer(plan, original, inputs, checked, job, &mut self.request.spec.borrow_mut());
        if accepted {
            self.request.pending.set(None);
        }
        accepted
    }

    fn submit(&self, mesh: &mut Mesh<'_>, checked: Checked, checkpoints: &mut Checkpoints) {
        let improving = checked.open > 0 && checkpoints.held_open().is_some_and(|old| checked.open < old);
        if self.offer(checked, checkpoints) && !detour::defer(self, mesh, improving) {
            limited::extend(self, mesh, checkpoints, improving, &[]);
            detour::extend(self, mesh, checkpoints);
        }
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

    fn inspect(&self, mesh: &mut Mesh<'_>, hasty: bool) -> Option<Result<Inspection, Verdict>> {
        let laid = lay::lay(mesh, self.base);
        let placed = self.judge.placed(mesh, &laid);
        if placed.faults() > placed.couples.len() {
            return Some(Err(placed)).filter(|_| !self.request.job.cancelled());
        }
        let board = self.judge.pour(&laid)?;
        let repair = dense_timed(self.request.plan) && placed.faults() == 0;
        let mut islands = Vec::new();
        let mut poured = self.judge.screen(mesh, &laid, &board, repair.then_some(&mut islands));
        if repair && poured.faults() == 0 {
            if let Some(pass) = self.reconnect(mesh, &laid, &board, &islands) {
                retie(mesh, &pass.board, self.base.tracks.len());
                return Some(Ok(pass));
            }
            if !islands.is_empty() {
                poured = self.judge.poured(mesh, &laid, &board);
            }
        }
        poured.couples.extend(placed.couples);
        retie(mesh, &board, self.base.tracks.len());
        Some(self.finish(mesh, &laid, &board, poured, hasty)?.map(|checked| Inspection { checked, laid, board }))
    }

    fn finish(&self, mesh: &Mesh<'_>, laid: &[Laid], board: &Board, mut verdict: Verdict, hasty: bool) -> Option<Found> {
        let found = if verdict.faults() > 0 {
            if hasty || dense_timed(self.request.plan) {
                verdict.lost.extend(self.judge.splits(mesh, board));
            }
            Err(verdict)
        } else {
            self.judge.checked(laid, self.couples, self.request.fixed, board, mesh).map(|checked| self.respace(mesh, laid, board, checked))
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
            if dense_timed(self.request.plan) && !ordinary::rejoin(mesh).is_empty() {
                mesh.prune();
            }
            self.salvage(mesh, checkpoints, hasty);
        }
        mesh.adopt(live);
        mesh.unreachable = unreachable;
        open
    }

    fn nearby_pair(&self, mesh: &Mesh<'_>, lost: &Lost, wider: usize) -> Option<Cut> {
        let layers = mesh.lattice.layers.iter().copied().filter(|&layer| {
            self.base.zones.iter().any(|zone| zone.net == lost.net && !zone.is_rule_area && zone.layers.contains(layer))
        });
        let nearest = self.couples.iter().enumerate().filter(|(_, pair)| !pair.nets.contains(&lost.net)).filter_map(|(index, pair)| {
            let distance = layers.clone().filter_map(|layer| pair.distance_to(Some(layer), lost.at)).min()?;
            Some((distance, index))
        }).min()?;
        (nearest.0 < mesh.lattice.pitch * (wider.min(128) as i32 + 4)).then_some(Cut::Couple(nearest.1))
    }

    fn salvage(&self, mesh: &mut Mesh<'_>, checkpoints: &mut Checkpoints, hasty: bool) {
        let mut wider = 1;
        for turn in 0..HARVESTS {
            let Verdict { mut bad, mut couples, detached, mut lost, .. } = match self.inspect(mesh, hasty) {
                None => return,
                Some(Ok(pass)) => {
                    if pass.checked.open > 0 && dense_timed(self.request.plan) {
                        let before = checkpoints.held_open();
                        exits::recover(self, mesh, pass, checkpoints);
                        let Request { plan, original, inputs, job, spec, .. } = *self.request;
                        if plan.full_check && before != checkpoints.held_open() && !job.cancelled() {
                            checkpoints.reinforce(plan, original, inputs, job, &mut spec.borrow_mut());
                        }
                    } else {
                        self.submit(mesh, pass.checked, checkpoints);
                    }
                    return;
                }
                Some(Err(verdict)) => verdict,
            };
            lost.extend(detached.into_iter().map(|(net, _, at)| Lost { net, at, cut: None }));
            if !lost.is_empty() {
                if turn > SURE_CUTS {
                    lost.iter_mut().for_each(|lost| lost.cut = None);
                } else if self.request.plan.connections.len() > DENSE && !self.couples.is_empty() {
                    for pad in lost.iter_mut().filter(|pad| pad.cut.is_none()) {
                        pad.cut = self.nearby_pair(mesh, pad, wider);
                    }
                }
                let named: Vec<usize> = lost.iter().filter_map(|lost| if let Some(Cut::Couple(couple)) = lost.cut { Some(couple) } else { None }).collect();
                let cutters = self.cutters(mesh, &lost, wider);
                if cutters.is_empty() {
                    if named.is_empty() {
                        couples.extend(0..self.couples.len());
                    } else {
                        couples.extend(named);
                    }
                } else if !dense_timed(self.request.plan) {
                    couples.extend(named);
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
            if crate::backplane::compatible() {
                mesh.shed(&bad);
            }
            if !couples.is_empty() {
                let kept: Vec<&Couple> = self.couples.iter().enumerate().filter(|(index, _)| !couples.contains(index)).map(|(_, &couple)| couple).collect();
                let base = couples::with_couples(self.request.base, &kept);
                let desk = Desk { request: self.request, base: &base, couples: &kept, judge: self.judge.over(&base, couples::owners(&kept)) };
                return desk.salvage(mesh, checkpoints, hasty);
            }
        }
    }

    fn settle(&self, mesh: &mut Mesh<'_>, mut changes: Vec<Change>, looks: &mut usize) -> (usize, Option<Checked>) {
        while !changes.is_empty() {
            let found = if *looks > 0 { self.inspect(mesh, false) } else { None };
            *looks = looks.saturating_sub(1);
            let verdict = match found {
                None => {
                    mesh.revert(&changes, &mut Vec::new());
                    return (0, None);
                }
                Some(Ok(pass)) if mesh.open() == 0 => return (changes.len(), Some(pass.checked)),
                Some(found) => found.err().unwrap_or_default(),
            };
            let named: BTreeSet<usize> = verdict.bad.iter().map(|&(net, _)| net).collect();
            let (undone, mut kept): (Vec<Change>, Vec<Change>) = changes.into_iter().partition(|change| named.contains(&change.net));
            if undone.is_empty() && kept.len() > 1 {
                let later = kept.split_off(kept.len() / 2);
                mesh.revert(&later, &mut kept);
                let (settled, _) = self.settle(mesh, kept, looks);
                let later = mesh.apply(later);
                let (more, checked) = self.settle(mesh, later, looks);
                return (settled + more, checked);
            }
            if undone.is_empty() {
                mesh.revert(&kept, &mut Vec::new());
                return (0, None);
            }
            mesh.revert(&undone, &mut kept);
            changes = kept;
        }
        (0, None)
    }

    fn polish(&self, mesh: &mut Mesh<'_>, via_cost: u32, checkpoints: &mut Checkpoints) {
        let job = self.request.job;
        for _ in 0..POLISHES {
            let vias = mesh.vias();
            let changes = mesh.polish(via_cost);
            let (settled, checked) = self.settle(mesh, changes, &mut LOOKS.clone());
            if settled > 0 && let Some(checked) = checked.or_else(|| self.inspect(mesh, false)?.ok().map(|pass| pass.checked)) {
                self.submit(mesh, checked, checkpoints);
            }
            let now = mesh.vias();
            if job.cancelled() || 100 * vias.saturating_sub(now) < vias {
                break;
            }
        }
    }
}

fn attempt(request: &Request<'_>, recipe: Recipe, starts: &BTreeMap<i32, V2>, trapped: &BTreeSet<i32>, couples: &[&Couple], warm: Option<Warm>, last: bool, baseline: &OnceCell<Baseline>, checkpoints: &mut Checkpoints) -> Result<Tried, CommandError> {
    let Request { plan, base: before, original, inputs, spec, job, .. } = *request;
    let base = &couples::with_couples(before, couples);
    let judge = Judge::new(plan, original, base, couples::owners(couples), inputs, job, checkpoints.guard(plan, original, inputs, job), baseline);
    let survey = setup::Survey { plan, base, inputs, starts, trapped, recipe, coupled: base.tracks.len() - before.tracks.len(), job };
    let (mut crew, styles) = survey.prepare(&mut spec.borrow_mut())?;
    let Some(lattice) = survey.lattice(&styles) else {
        return Ok(Tried::default());
    };
    let mut mesh = survey.mesh(&lattice, styles, &mut crew, spec, &judge.known.bridged);
    drop(crew);
    if job.cancelled() {
        return Ok(Tried::default());
    }
    retie(&mut mesh, base, base.tracks.len());
    let mut order: Vec<usize> = (0..mesh.nets.len()).collect();
    order.sort_by_key(|&index| (mesh.nets[index].bounds(&lattice).map_or(0, |bounds| bounds.span()), index));
    let desk = Desk { request, base, couples, judge };
    let mut best: Option<(usize, usize, Vec<Net>)> = None;
    let mut delivered = false;
    let timed = dense_timed(plan);
    if timed && job.latest().is_none() {
        desk.save_initial(&mesh, checkpoints);
    }
    let mut next = EARLY_HARVEST;
    let whole = mesh.open();
    let step = whole / WORTH_A_HARVEST;
    let mut harvested = if whole > LARGE { whole / 2 } else { whole };
    let (mut clean, mut halved) = (false, false);
    let mut steady = (usize::MAX / 4, 0);
    let first = usize::from(warm.is_some_and(|warm| warm.into(&mut mesh)));
    let mut trapped = BTreeSet::new();
    let ended = |mesh: Mesh<'_>, open, bad, trapped| Tried { effort: mesh.effort(), open, bad, trapped, state: Some((desk.judge.with_copper(&lay::lay(&mesh, base)), Warm::of(mesh))) };
    for check in first..CHECKS {
        let mut between = |mesh: &mut Mesh<'_>, completed| {
            if timed {
                if check == 0 && completed == Some(FIRST_TIMED_ROUND) && checkpoints.held_open().is_none() {
                    harvested = desk.harvest(mesh, checkpoints, usize::MAX, false).unwrap_or(harvested);
                    next = mesh.effort() + mesh.effort() / 2;
                    halved = true;
                }
                if job.search_time_left().is_none_or(|left| left * 4 > job.elapsed()) {
                    return;
                }
            }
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
        trapped.extend(mesh.unreachable.iter().map(|&(index, _)| &mesh.nets[index]).filter(|net| !net.poured).map(|net| net.code));
        if mesh.prune() > 0 {
            mesh.repair();
        }
        if best.as_ref().is_some_and(|&(_, at, _)| check > at + PATIENCE) {
            break;
        }
        let Some(found) = desk.look(&mut mesh) else { break };
        let inspected = found.is_ok();
        let mut verdict = match found {
            Ok(checked) => {
                desk.submit(&mut mesh, checked, checkpoints);
                Verdict::default()
            }
            Err(verdict) => verdict,
        };
        if !verdict.couples.is_empty() {
            if plan.connections.len() <= DENSE && checkpoints.held_open().is_none() && job.search_time_left().is_some_and(|left| left < job.elapsed() * RESTARTS) {
                desk.harvest(&mut mesh, checkpoints, usize::MAX, true);
            }
            detour::resume(&desk, &mut mesh, checkpoints);
            return Ok(ended(mesh, None, verdict.couples, trapped));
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
            delivered = inspected;
            let improve = !timed || checkpoints.held_open().is_none() || check % 3 == 0 || open + faults < 100;
            let ready = if timed { check > 0 } else { !desk.has_time() };
            if !delivered && improve && open + faults > 0 && mesh.effort() > FIRST_HARVEST && ready {
                delivered = true;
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
        survey.pair_preferences(&mut mesh, &mut spec.borrow_mut(), true);
        desk.polish(&mut mesh, (POLISHED_VIA_LENGTH / lattice.pitch) as u32 * search::STEP, checkpoints);
    } else if let Some((_, _, nets)) = best.filter(|_| !clean) {
        mesh.adopt(nets);
    }
    let blockers = couples::blockers(couples, &mesh, |stuck| {
        let starts = &starts.iter().filter(|(net, _)| stuck.contains(net)).map(|(&net, &at)| (net, at)).collect();
        ways::in_the_way(&setup::Survey { base: before, starts, coupled: 0, ..survey }, spec, &desk.judge.known.bridged, couples, &mesh)
    })?;
    if !clean && !delivered && (blockers.is_empty() || !desk.has_time()) {
        desk.harvest(&mut mesh, checkpoints, usize::MAX, false);
    }
    detour::resume(&desk, &mut mesh, checkpoints);
    let open = mesh.open();
    Ok(ended(mesh, Some(open), blockers, trapped))
}
