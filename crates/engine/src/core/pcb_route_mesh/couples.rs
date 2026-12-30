use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_escape::chip::signal_stack;
use super::super::pcb_escape::whole::Whole;
use super::super::pcb_pair;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::{Connection, Entry, PAD_ERROR};
use super::super::pcb_route_limits::{CopperIds, written};
use super::{Plan, Request, Spec};
use super::negotiate::Mesh;

mod approach;

pub(super) use approach::close_ends;

const SHARE: u32 = 4;

#[derive(Clone)]
pub(super) struct Couple {
    pub(super) nets: [i32; 2],
    pub(super) copper: Vec<BoardTrack>,
}

fn pair_layers(base: &Board, plan: &Plan, nets: &BTreeSet<i32>) -> Vec<PcbLayerId> {
    signal_stack(base).into_iter().filter(|&layer| nets.iter().any(|&net| plan.allows(net, layer))).collect()
}

pub(super) fn couples(base: &Board, inputs: &RouterInputs, plan: &Plan, nets: &BTreeSet<i32>, dense: bool, job: &Job) -> Result<Vec<Couple>, CommandError> {
    let layers = pair_layers(base, plan, nets);
    if layers.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids = CopperIds::new(base, []);
    let joined = match pcb_pair::plan(base, inputs, Some(nets), &layers, dense, (job, SHARE)) {
        Err(_) if job.cancelled() => return Ok(Vec::new()),
        joined => joined?,
    };
    Ok(joined.into_iter().filter(|joined| joined.nets.iter().all(|net| nets.contains(net))).filter_map(|joined| {
        let mut copper = joined.laid.ok()?.copper;
        if copper.iter().any(|item| matches!(item, BoardTrack::Track(track) if !plan.allows(track.net, track.layer))) {
            return None;
        }
        copper.iter_mut().for_each(|item| ids.assign(item));
        Some(Couple { nets: joined.nets, copper })
    }).collect())
}

pub(super) fn complete(plan: &Plan, board: &Board, inputs: &RouterInputs, spec: &RefCell<Spec>, whole: &Whole<'_>, proposals: &mut Vec<Couple>, job: &Job) -> Result<(), CommandError> {
    let mut missing: BTreeSet<_> = proposals.iter().filter(|p| p.nets.iter().all(|n| !plan.windows.contains_key(n))).flat_map(|p| p.nets).collect();
    let mut branches = branch_candidates(proposals, &missing);
    join_leads(plan, board, inputs, spec, proposals, job)?;
    check_pairs(plan, proposals, board, inputs, spec, job);
    let mut rejected = proposals.clone();
    screen(proposals, board, whole, true)?;
    rejected.retain(|r| !proposals.iter().any(|p| p.nets == r.nets) && r.nets.iter().all(|net| !plan.windows.contains_key(net)));
    let (repairs, detours) = super::skirts::adjust(board, rejected, &mut spec.borrow_mut());
    let restore = |proposals: &mut Vec<Couple>, repairs: Vec<Vec<Couple>>| -> Result<(), CommandError> {
        for retry in repairs {
            if job.cancelled() {
                break;
            }
            if proposals.iter().any(|p| retry.iter().any(|r| r.nets == p.nets)) {
                continue;
            }
            let anchored = with_couples(board, &proposals.iter().collect::<Vec<_>>());
            restore_pair(plan, &anchored, inputs, spec, proposals, retry, job)?;
        }
        Ok(())
    };
    restore(proposals, repairs)?;
    for _ in 0..2 {
        missing.retain(|net| !proposals.iter().any(|pair| pair.nets.contains(net)));
        if missing.is_empty() || job.cancelled() {
            break;
        }
        let anchored = with_couples(board, &proposals.iter().collect::<Vec<_>>());
        let mut fresh = couples(&anchored, inputs, plan, &missing, true, job)?;
        if fresh.is_empty() {
            break;
        }
        branches.extend(branch_candidates(&fresh, &missing));
        join_leads(plan, &anchored, inputs, spec, &mut fresh, job)?;
        check_pairs(plan, &mut fresh, &anchored, inputs, spec, job);
        screen(&mut fresh, &anchored, &Whole::of(&anchored, inputs, job)?, true)?;
        if fresh.is_empty() {
            break;
        }
        proposals.extend(fresh);
    }
    restore(proposals, detours)?;
    for [mut a, mut b] in branches.into_iter().rev() {
        if job.cancelled() {
            break;
        }
        if proposals.iter().any(|pair| pair.nets == a.nets) {
            continue;
        }
        let anchored = with_couples(board, &proposals.iter().collect::<Vec<_>>());
        if pcb_pair::complete_branch(plan, &anchored, inputs, &mut spec.borrow_mut(), a.nets, [&mut a.copper, &mut b.copper], job)? {
            restore_pair(plan, &anchored, inputs, spec, proposals, vec![a, b], job)?;
        }
    }
    Ok(())
}

fn branch_candidates(pairs: &[Couple], missing: &BTreeSet<i32>) -> Vec<[Couple; 2]> {
    let mut sections = BTreeMap::<_, Vec<&Couple>>::new();
    for pair in pairs.iter().filter(|p| p.nets.iter().all(|n| missing.contains(n))) {
        sections.entry(pair.nets).or_default().push(pair);
    }
    sections.into_values().filter_map(|parts| {
        let [a, b] = parts.as_slice() else { return None };
        Some([(*b).clone(), (*a).clone()])
    }).collect()
}

fn restore_pair(plan: &Plan, anchored: &Board, inputs: &RouterInputs, spec: &RefCell<Spec>, proposals: &mut Vec<Couple>, mut retry: Vec<Couple>, job: &Job) -> Result<(), CommandError> {
    let mut ids = CopperIds::new(anchored, []);
    for item in retry.iter_mut().flat_map(|pair| &mut pair.copper) {
        ids.assign(item);
    }
    let count = retry.len();
    check_pairs(plan, &mut retry, anchored, inputs, spec, job);
    if retry.len() != count || job.cancelled()
        || !retry.iter().flat_map(|pair| &pair.copper).all(|item| approach::allowed(plan, anchored, &mut spec.borrow_mut(), item))
    {
        return Ok(());
    }
    screen(&mut retry, anchored, &Whole::of(anchored, inputs, job)?, true)?;
    if retry.len() == count {
        proposals.extend(retry);
    }
    Ok(())
}

fn join_leads(plan: &Plan, board: &Board, inputs: &RouterInputs, spec: &RefCell<Spec>, pairs: &mut [Couple], job: &Job) -> Result<(), CommandError> {
    let mut trial = with_couples(board, &pairs.iter().collect::<Vec<_>>());
    let coupled = trial.tracks.len() - board.tracks.len();
    let missing: BTreeSet<_> = ConnectivityData::build(&mut trial).unconnected_edges().iter().map(|edge| edge.net).collect();
    let mut starts = BTreeMap::new();
    for c in &plan.connections {
        if missing.contains(&c.net) && !plan.windows.contains_key(&c.net) && pairs.iter().any(|p| p.nets.contains(&c.net)) {
            starts.entry(c.net).or_insert(c.from);
        }
    }
    if starts.is_empty() {
        return Ok(());
    }
    let survey = super::setup::Survey { plan, base: &trial, inputs, starts: &starts, trapped: &BTreeSet::new(), recipe: super::RECIPES[2], coupled, job };
    for entry in super::timed::links(&survey, spec, false)? {
        let net = plan.connections[entry.of[0]].net;
        if let Some(pair) = pairs.iter_mut().find(|pair| pair.nets.contains(&net)) {
            pair.copper.extend(entry.changes.iter().filter_map(written).cloned());
        }
    }
    Ok(())
}

fn stop_at_junction(item: &mut BoardTrack, trial: &Board) -> bool {
    let BoardTrack::Track(t) = item else { return false };
    if t.mid.is_some() {
        return false;
    }
    let line = Seg::new(t.start, t.end);
    for other in &trial.tracks {
        let BoardTrack::Track(b) = other else { continue };
        if b.uuid == t.uuid || b.net != t.net || b.layer != t.layer || b.mid.is_some() {
            continue;
        }
        let Some(at) = line.intersect(&Seg::new(b.start, b.end), true, false) else { continue };
        if t.start == at || t.end == at || (t.end - t.start).cross(at - t.start) != 0 || (b.end - b.start).cross(at - b.start) != 0 {
            continue;
        }
        for tip in [&mut t.start, &mut t.end] {
            if (*tip - at).euclidean_norm() < b.width / 2 {
                *tip = at;
                return true;
            }
        }
    }
    false
}

fn check_pairs(plan: &Plan, couples: &mut Vec<Couple>, board: &Board, inputs: &RouterInputs, spec: &RefCell<Spec>, job: &Job) {
    use super::super::pcb_route_couple::length_of;
    use super::super::pcb_route_verify::{PAIRED, PLACEMENT, SIZES, violations};
    use crate::pcb::drc::code::DrcCode;

    let codes: Vec<_> = PLACEMENT.iter().chain(&PAIRED).chain(&SIZES).copied().collect();
    for retry in [true, false] {
        let proposed = couples.iter().collect::<Vec<_>>();
        let owner = owners(&proposed);
        let trial = with_couples(board, &proposed);
        let found = violations(inputs.board_file(), inputs.project_file(), inputs.rules(), trial.clone(), Some(&codes), &[], job);
        let mut blocked = BTreeSet::new();
        let mut trim = BTreeSet::new();
        let mut moved = false;
        for report in found {
            let Some(&i) = report.items.iter().find_map(|id| owner.get(id)) else { continue };
            let nets = couples[i].nets;
            blocked.insert(nets);
            if retry && report.code == DrcCode::Clearance && nets.iter().all(|net| !plan.windows.contains_key(net)) {
                for item in &mut couples[i].copper {
                    if report.items.contains(&item.uuid()) {
                        moved |= stop_at_junction(item, &trial);
                    }
                }
            }
            if retry && report.code == DrcCode::DiffPairUncoupledLengthTooLong {
                if nets.iter().all(|net| plan.windows.get(net).is_some_and(|rules| rules.len() > 1)) {
                    trim.insert((nets, None));
                } else if nets.iter().all(|net| !plan.windows.contains_key(net)) {
                    let [a, b] = nets.map(|net| length_of(&trial, &[], net));
                    if a != b {
                        trim.insert((nets, Some(nets[usize::from(a < b)])));
                    }
                }
            }
        }
        for (nets, net) in trim {
            let mut copper = couples.iter().filter(|c| c.nets == nets).flat_map(|c| c.copper.iter().cloned()).collect();
            let changed = match net {
                Some(net) => pcb_pair::contact(board, &mut copper, net) || pcb_pair::shorten(&trial, &mut copper, nets),
                None => pcb_pair::reunite(&trial, inputs, plan, &mut spec.borrow_mut(), &mut copper, nets),
            };
            if changed {
                for pair in couples.iter_mut().filter(|c| c.nets == nets) {
                    pair.copper.clear();
                }
                for item in copper {
                    couples[owner[&item.uuid()]].copper.push(item);
                }
                moved = true;
            }
        }
        if !moved {
            couples.retain(|pair| !pair.copper.is_empty() && !blocked.contains(&pair.nets));
            return;
        }
    }
}

pub(super) fn screen(couples: &mut Vec<Couple>, board: &Board, whole: &Whole<'_>, complete: bool) -> Result<(), CommandError> {
    if couples.is_empty() {
        return Ok(());
    }
    let mut trial = with_couples(board, &couples.iter().collect::<Vec<_>>());
    let graph = ConnectivityData::build(&mut trial);
    let mut index = board.tracks.len();
    for couple in couples.iter_mut() {
        couple.copper.retain(|item| {
            let at = ItemRef::Track(index as u32);
            index += 1;
            !matches!(item, BoardTrack::Via(_)) || graph.test_track_endpoint_dangling(&trial, at, true).is_none()
        });
    }
    if complete {
        let missed: BTreeSet<_> = graph.unconnected_edges().iter().map(|edge| edge.net).collect();
        couples.retain(|couple| couple.nets.iter().all(|net| !missed.contains(net)));
    }
    drop(graph);
    drop(trial);
    let planned: Vec<_> = couples.iter().enumerate().flat_map(|(i, couple)| couple.copper.iter().map(move |track| (i, track))).collect();
    let bad = whole.harmful(&planned)?;
    let blocked: BTreeSet<_> = bad.iter().map(|&i| couples[i].nets).collect();
    *couples = std::mem::take(couples).into_iter().enumerate()
        .filter(|(i, couple)| !bad.contains(i) && (!complete || !blocked.contains(&couple.nets)))
        .map(|(_, couple)| couple).collect();
    Ok(())
}

pub(super) struct Tip {
    pub(super) item: ItemRef,
    pub(super) layer: PcbLayerId,
    pub(super) at: V2,
    pub(super) back: V2,
}

pub(super) fn tips(base: &Board, coupled: usize) -> BTreeMap<i32, Vec<Tip>> {
    let first = base.tracks.len() - coupled;
    let mut ends: BTreeMap<(i32, i32, i32), Vec<(usize, &Track)>> = BTreeMap::new();
    let mut joined = BTreeSet::new();
    for (index, item) in base.tracks.iter().enumerate().skip(first) {
        match item {
            BoardTrack::Track(track) => {
                for at in [track.start, track.end] {
                    ends.entry((track.net, at.x, at.y)).or_default().push((index, track));
                }
            }
            BoardTrack::Via(via) => {
                joined.insert((via.net, via.pos.x, via.pos.y));
            }
        }
    }
    let mut tips: BTreeMap<i32, Vec<Tip>> = BTreeMap::new();
    for ((net, x, y), ends) in ends {
        let at = V2::new(x, y);
        let mut pads = base.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == net);
        if let [(index, track)] = ends[..] && !joined.contains(&(net, x, y)) && !pads.any(|pad| pad.hit_test_on_layer(at, 0, track.layer, PAD_ERROR)) {
            let back = if track.start == at { track.end } else { track.start };
            tips.entry(net).or_default().push(Tip { item: ItemRef::Track(index as u32), layer: track.layer, at, back });
        }
    }
    tips
}

pub(super) fn with_couples(base: &Board, couples: &[&Couple]) -> Board {
    let mut board = base.clone();
    board.tracks.extend(couples.iter().flat_map(|couple| couple.copper.iter().cloned()));
    board
}

pub(super) fn again(request: &Request<'_>, finished: &Board, couples: &[&Couple], nets: &BTreeSet<i32>) -> Result<Vec<Couple>, CommandError> {
    let fixed = request.base.tracks.len() + couples.iter().map(|couple| couple.copper.len()).sum::<usize>();
    let mut board = finished.clone();
    let mut index = 0;
    board.tracks.retain(|item| {
        index += 1;
        index <= fixed || !nets.contains(&item.net())
    });
    self::couples(&board, request.inputs, request.plan, nets, request.plan.connections.len() > super::DENSE, request.job)
}

pub(super) fn blockers(couples: &[&Couple], mesh: &Mesh<'_>, in_the_way: impl FnOnce(&BTreeSet<i32>) -> Result<BTreeSet<usize>, CommandError>) -> Result<BTreeSet<usize>, CommandError> {
    let stuck = mesh.stuck();
    let holds = |nets: [i32; 2]| nets.iter().any(|net| stuck.contains(net));
    let mut blockers: BTreeSet<usize> = (0..couples.len()).filter(|&couple| holds(couples[couple].nets)).collect();
    let paired = |net: &i32| couples.iter().any(|couple| couple.nets.contains(net));
    let single: BTreeSet<i32> = stuck.iter().copied().filter(|net| !paired(net)).collect();
    if !couples.is_empty() && !single.is_empty() {
        blockers.extend(in_the_way(&single)?);
    }
    Ok(blockers)
}

impl Couple {
    pub(super) fn distance_to(&self, layer: Option<PcbLayerId>, at: V2) -> Option<i32> {
        self.copper.iter().filter_map(|item| match item {
            BoardTrack::Track(track) => layer.is_none_or(|layer| layer == track.layer).then(|| Seg::new(track.start, track.end).distance(at)),
            BoardTrack::Via(via) => Some((via.pos - at).euclidean_norm()),
        }).min()
    }
}

pub(super) fn owners(couples: &[&Couple]) -> BTreeMap<Kiid, usize> {
    let owned = |(index, couple): (usize, &&Couple)| couple.copper.iter().map(|item| (item.uuid(), index)).collect::<Vec<_>>();
    couples.iter().enumerate().flat_map(owned).collect()
}

pub(super) fn entries(couples: &[&Couple], connections: &[Connection]) -> Vec<Entry> {
    couples.iter().map(|couple| {
        let of = (0..connections.len()).filter(|&index| couple.nets.contains(&connections[index].net)).collect();
        Entry { of, changes: couple.copper.iter().cloned().map(|item| BoardChange::Add { item, group: None }).collect(), narrowed: None }
    }).collect()
}
