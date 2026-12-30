use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use serde_json::{Value, json};

use crate::fab::stitch::{self, Request, Setting, Stitched, Way};
use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, Via};
use crate::router::pns_kicad_iface::BoardChange;

use super::CommandError;
use super::commands::merge_filled;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::job::Job;
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{PAD_ERROR, planes::PlaneMap, route};
use super::pcb_route_auto_job::in_route_pool;
use super::pcb_route_intent::DesignIntent;
use super::pcb_route_limits::apply_to_board;

const LONGEST_TRY: Duration = Duration::from_secs(20);
const SAMPLE: i32 = 100_000;
const ANTIPAD: i32 = 350_000;
const LOST: usize = 5;
const SUSPECT: f64 = 1_500_000.0;
const MOST_SUSPECTS: usize = 12;
const KEPT_FOR_SAVING: Duration = Duration::from_secs(45);

pub(super) struct Room {
    pub(super) board: Board,
    pub(super) vias: Vec<Via>,
    pub(super) report: Value,
    pub(super) violations: usize,
}

struct State {
    board: Board,
    opens: usize,
    found: BTreeMap<DrcCode, usize>,
}

impl State {
    fn of(board: Board, setting: &Setting) -> State {
        let mut found = BTreeMap::new();
        for violation in stitch::violations(&board, setting) {
            *found.entry(violation.code).or_default() += 1;
        }
        State { opens: opens(&board), board, found }
    }

    fn no_worse(&self, board: Board, setting: &Setting) -> Option<State> {
        if opens(&board) > self.opens {
            return None;
        }
        let next = State::of(board, setting);
        next.found.iter().all(|(code, count)| *count <= self.found.get(code).copied().unwrap_or(0)).then_some(next)
    }
}

fn opens(board: &Board) -> usize {
    ConnectivityData::build(&mut board.clone()).unconnected_edges().len()
}

fn vias_on(board: &Board, signals: &[i32]) -> usize {
    board.tracks.iter().filter(|item| matches!(item, BoardTrack::Via(via) if signals.contains(&via.net))).count()
}

pub(super) fn may_move(before: &Board, after: &Board, signals: &[i32]) -> bool {
    !crate::backplane::compatible() || vias_on(after, signals) <= vias_on(before, signals)
}

fn without_return(board: &Board, signals: &[i32]) -> Vec<V2> {
    let map = PlaneMap::with_small_pours(board);
    let vias: Vec<(V2, i64)> = board.tracks.iter().filter_map(|item| match item {
        BoardTrack::Via(via) => Some((via.pos, i64::from(via.padstack.copper_layer(F_CU).shape.size.x / 2 + ANTIPAD))),
        BoardTrack::Track(_) => None,
    }).collect();
    let in_antipad = |at: V2| vias.iter().any(|&(via, reach)| (i64::from(via.x - at.x)).pow(2) + (i64::from(via.y - at.y)).pow(2) <= reach * reach);
    let mut missing = Vec::new();
    for item in board.tracks.iter().filter(|item| signals.contains(&item.net())) {
        let BoardTrack::Track(track) = item else { continue };
        let along = track.end - track.start;
        let steps = along.euclidean_norm() / SAMPLE + 1;
        let at = |step: i32| track.start + V2::new((i64::from(along.x) * i64::from(step) / i64::from(steps)) as i32, (i64::from(along.y) * i64::from(step) / i64::from(steps)) as i32);
        missing.extend((0..steps).map(at).filter(|&at| map.has_gap(track.layer, at) && !in_antipad(at)));
    }
    missing
}

pub(super) fn keep_returns(board: &Board, setting: &Setting, signals: &[i32], stitched: &mut Stitched) -> usize {
    let Some(mut filled) = stitched.filled.take() else { return 0 };
    let known: HashSet<V2> = without_return(&stitch::with_vias(board, &[], setting), signals).into_iter().collect();
    let lost_in = |filled: &Board| without_return(filled, signals).into_iter().filter(|at| !known.contains(at)).collect::<Vec<V2>>();
    let mut lost = lost_in(&filled);
    let (mut harmless, mut left_out) = (HashSet::new(), 0);
    while lost.len() >= LOST && harmless.len() < MOST_SUSPECTS {
        let away = |via: &Via| lost.iter().map(|at| f64::from(at.x - via.pos.x).hypot(f64::from(at.y - via.pos.y))).fold(f64::INFINITY, f64::min);
        let near = stitched.vias.iter().enumerate().filter(|(_, via)| !harmless.contains(&via.uuid)).map(|(index, via)| (away(via), index));
        let Some((_, suspect)) = near.filter(|&(away, _)| away <= SUSPECT).min_by(|a, b| a.0.total_cmp(&b.0)) else { break };
        let mut rest = stitched.vias.clone();
        let via = rest.remove(suspect);
        let trial = stitch::with_vias(board, &rest, setting);
        let still = lost_in(&trial);
        if still.len() + LOST > lost.len() {
            harmless.insert(via.uuid);
            continue;
        }
        (stitched.vias, filled, lost) = (rest, trial, still);
        left_out += 1;
    }
    if left_out > 0 {
        stitched.counts.violations_after = stitch::violations(&filled, setting).len();
    }
    stitched.filled = Some(filled);
    left_out
}

fn ends(item: &BoardTrack) -> Vec<V2> {
    match item {
        BoardTrack::Track(track) => vec![track.start, track.end],
        BoardTrack::Via(via) => vec![via.pos],
    }
}

pub(super) fn blocks(item: &BoardTrack, at: V2, reach: f64) -> bool {
    let (distance, half) = match item {
        BoardTrack::Track(track) => {
            let middle = track.mid.unwrap_or(track.end);
            (Seg::new(track.start, middle).distance(at).min(Seg::new(middle, track.end).distance(at)), track.width / 2)
        }
        BoardTrack::Via(via) => (Seg::new(via.pos, via.pos).distance(at), via.padstack.copper_layer(F_CU).shape.size.x / 2),
    };
    f64::from(distance - half) < reach
}

fn stretch(board: &Board, way: &Way, reach: f64) -> Option<HashSet<Kiid>> {
    let mine: Vec<&BoardTrack> = board.tracks.iter().filter(|item| way.nets.contains(&item.net())).collect();
    let mut at: HashMap<(i32, V2), Vec<usize>> = HashMap::new();
    for (index, item) in mine.iter().enumerate() {
        ends(item).into_iter().for_each(|end| at.entry((item.net(), end)).or_default().push(index));
    }
    let on_a_pad = |net: i32, end: V2| board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|pad| pad.net == net && pad.hit_test(end, 0, PAD_ERROR));
    let mut gone: BTreeSet<usize> = (0..mine.len()).filter(|&index| blocks(mine[index], way.spot, reach)).collect();
    let mut queue: Vec<usize> = gone.iter().copied().collect();
    while let Some(index) = queue.pop() {
        let net = mine[index].net();
        for end in ends(mine[index]) {
            let here = &at[&(net, end)];
            let tracks = here.iter().filter(|&&other| matches!(mine[other], BoardTrack::Track(_))).count();
            if tracks > 2 || on_a_pad(net, end) {
                continue;
            }
            queue.extend(here.iter().copied().filter(|&other| gone.insert(other)));
        }
    }
    let locked = |item: &BoardTrack| match item {
        BoardTrack::Track(track) => track.locked,
        BoardTrack::Via(via) => via.locked,
    };
    (!gone.iter().any(|&index| locked(mine[index]))).then(|| gone.into_iter().map(|index| mine[index].uuid()).collect())
}

fn moved(design: &Design, inputs: &RouterInputs, trial: &Board, nets: &BTreeSet<i32>, check: &str, left: Option<Duration>) -> Result<Board, CommandError> {
    let names: Vec<&str> = nets.iter().map(|&net| trial.net_name(net)).collect();
    let args = super::pcb_route_contract::parse(&json!({ "nets": names, "check": check }))?;
    let job = Job::with_limit(left.map_or(LONGEST_TRY, |left| left.min(LONGEST_TRY)));
    let mut inputs = inputs.clone();
    let intent = DesignIntent::read(design, &inputs, &args)?;
    if let Some(intent) = &intent {
        inputs.add_clearance_rules(&intent.clearance_rules(&args)?);
    }
    let (mut base, plan) = super::pcb_route_repair::prepare(trial, design.file(DocId::Board), &args, &inputs, intent, &job)?;
    let (routed, _) = route(&plan, &base, &inputs, None, &job)?;
    apply_to_board(&mut base, &routed.changes);
    Ok(base)
}

pub(super) fn make(commit: &Commit, setting: &Setting, request: &Request, size: (i32, i32), start: Board) -> Result<Room, CommandError> {
    let (design, job) = (commit.design(), commit.run_job_arc());
    let inputs = RouterInputs::of(design, commit.staged_project().as_deref(), None, None);
    in_route_pool(|| make_here(design, &inputs, &job, setting, request, size, start))
}

fn make_here(design: &Design, inputs: &RouterInputs, job: &Job, setting: &Setting, request: &Request, (diameter, drill): (i32, i32), start: Board) -> Result<Room, CommandError> {
    let nets = crate::pcb::net_settings::NetSettings::load(setting.project, &start.legacy);
    let clearance = |board: &Board, net: i32| nets.effective_net_class(board.net_name(net)).clearance.get();
    let allowed = without_return(&start, &request.signals).len();
    let mut now = State::of(start, setting);
    let (mut vias, mut made, mut left, mut done) = (Vec::new(), Vec::new(), Vec::new(), HashSet::new());
    let kept = job.time_left().map_or(Duration::ZERO, |left| KEPT_FOR_SAVING.min(left / 2));
    let time = || job.time_left().map(|left| left.saturating_sub(kept));
    let not_tried = loop {
        let mut blocked = stitch::blocked(&now.board, setting, request).map_err(|error| CommandError::Refused(error.to_string()))?;
        blocked.retain(|(at, _)| !done.contains(at));
        if blocked.is_empty() || job.cancelled() || time() == Some(Duration::ZERO) {
            break blocked.len();
        }
        let (at, ways) = blocked.remove(0);
        done.insert(at);
        let mut found = None;
        for way in ways {
            let widest = way.nets.iter().map(|&net| clearance(&now.board, net)).fold(clearance(&now.board, request.net), i32::max);
            let Some(gone) = stretch(&now.board, &way, f64::from(diameter / 2 + widest)) else { continue };
            let via = stitch::through_via(way.spot, request.net, diameter, drill);
            let mut cleared = now.board.clone();
            cleared.tracks.retain(|item| !gone.contains(&item.uuid()));
            cleared.tracks.push(BoardTrack::Via(via.clone()));
            let mut next = None;
            for check in if way.nets.is_empty() { &["fast"][..] } else { &["fast", "full"] } {
                let mut trial = cleared.clone();
                if !way.nets.is_empty() {
                    let Ok(routed) = moved(design, inputs, &trial, &way.nets, check, time()) else { break };
                    if !may_move(&now.board, &routed, &request.signals) || opens(&routed) > now.opens {
                        continue;
                    }
                    trial.tracks = routed.tracks;
                }
                let filled = stitch::with_vias(&trial, &[], setting);
                if without_return(&filled, &request.signals).len() > allowed {
                    break;
                }
                next = now.no_worse(filled, setting);
                if next.is_some() {
                    break;
                }
            }
            if let Some(next) = next {
                found = Some((next, via, way));
                break;
            }
        }
        let place = [f64::from(at.x) / 1e6, f64::from(at.y) / 1e6];
        match found {
            Some((next, via, way)) => {
                made.push(json!({ "at": place, "moved": way.nets.iter().map(|&net| now.board.net_name(net)).collect::<Vec<_>>() }));
                (now, vias) = (next, [vias, vec![via]].concat());
            }
            None => left.push(place),
        }
    };
    let report = json!({ "placed": vias.len(), "beside": made, "still_without": left, "not_tried": not_tried });
    Ok(Room { violations: now.found.values().sum(), board: now.board, vias, report })
}

pub(super) fn land(commit: &mut Commit, mut after: Board) -> Result<(), CommandError> {
    super::pcb_route::apply(commit, changes_between(commit.design().pcb(), &after))?;
    let mut tracks: HashMap<Kiid, BoardTrack> = after.tracks.iter().map(|item| (item.uuid(), item.clone())).collect();
    let ordered: Vec<BoardTrack> = commit.design().pcb().tracks.iter().filter_map(|item| tracks.remove(&item.uuid())).collect();
    after.tracks = ordered.into();
    merge_filled(commit, &after)
}

pub(super) fn changes_between(before: &Board, after: &Board) -> Vec<BoardChange> {
    let kept: HashSet<Kiid> = after.tracks.iter().map(BoardTrack::uuid).collect();
    let known: HashMap<Kiid, &BoardTrack> = before.tracks.iter().map(|item| (item.uuid(), item)).collect();
    let removed = before.tracks.iter().map(BoardTrack::uuid).filter(|id| !kept.contains(id)).map(BoardChange::Remove);
    let written = after.tracks.iter().filter_map(|item| match known.get(&item.uuid()) {
        None => Some(BoardChange::Add { item: item.clone(), group: None }),
        Some(old) if *old != item => Some(BoardChange::Modify(item.clone())),
        Some(_) => None,
    });
    removed.chain(written).collect()
}
