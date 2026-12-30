use std::collections::VecDeque;

use super::*;
use crate::core::pcb_route_auto::planes::refill;
use crate::core::pcb_route_verify::violations;
use crate::core::stitch_room::{blocks, changes_between};
use crate::pcb::connectivity::{ConnectivityData, UnconnectedEdge};
use crate::pcb::drc::code::DrcCode;
use crate::pcb::expr::item::find_by_uuid;

pub(super) const MOST_NETS: usize = 4;
const NEAR: f64 = 1_600_000.0;
const MOST_ITEMS: usize = 45;
const MOST_TRIES: usize = 40;
const LONGEST_ROUTE: Duration = Duration::from_secs(20);
const LONGEST_MEND: Duration = Duration::from_secs(60);

pub(super) struct Run<'a> {
    pub(super) plan: &'a Plan,
    pub(super) base: &'a Board,
    pub(super) inputs: &'a RouterInputs,
    pub(super) args: &'a Args,
    pub(super) limit: Option<Duration>,
    pub(super) job: &'a Job,
    pub(super) clock_room: ClockRoom,
}

pub(super) struct Found {
    pub(super) changes: Vec<BoardChange>,
    pub(super) path: Vec<i32>,
    pub(super) gain: usize,
}

struct Stage {
    board: Board,
    path: Vec<i32>,
    blocker: Option<i32>,
}

fn opens(board: &Board) -> Vec<UnconnectedEdge> {
    let poured: BTreeSet<i32> = board.zones.iter().filter(|zone| !zone.is_rule_area).map(|zone| zone.net).collect();
    let mut edges = ConnectivityData::build(&mut board.clone()).unconnected_edges();
    edges.retain(|edge| !poured.contains(&edge.net));
    edges
}

fn blocker(board: &Board, output: &Value) -> Option<i32> {
    let id = rows_of(output, "failed").find_map(|row| row["neck"]["blocker_uuid"].as_str().and_then(Kiid::parse))?;
    board.tracks.iter().find(|item| item.uuid() == id).map(BoardTrack::net).or_else(|| {
        find_by_uuid(board, &id)?;
        board.footprints.iter().flat_map(|footprint| &footprint.pads).find(|pad| pad.uuid == id).map(|pad| pad.net)
    })
}

fn split_pour(board: &Board, output: &Value) -> Option<i32> {
    let row = rows_of(output, "failed").find(|row| row["kind"] == "plane_split")?;
    board.find_net_by_name(row["blocker"].as_str()?.strip_suffix(" pour")?)
}

struct Laid {
    board: Board,
    blocker: Option<i32>,
    split: Option<i32>,
}

impl Run<'_> {
    fn alone(&self, board: &Board, net: i32) -> Option<Laid> {
        self.lay(board, Some(net), LONGEST_ROUTE)
    }

    fn lay(&self, board: &Board, net: Option<i32>, longest: Duration) -> Option<Laid> {
        let mut options = request(self.args);
        let map = options.as_object_mut()?;
        map.retain(|key, _| !matches!(key.as_str(), "items" | "max_seconds" | "scope" | "shove"));
        if let Some(net) = net {
            map.insert("nets".into(), json!([board.net_name(net)]));
        }
        map.insert("retry".into(), json!(false));
        map.insert("check".into(), json!("fast"));
        let args = parse(&options).ok()?;
        let left = halting_time(self.job, self.limit).map_or(longest, |left| left.min(longest));
        let job = Job::with_limit(left);
        let (mut routed, mut plan) = crate::core::pcb_route_repair::prepare(board, &self.plan.file, &args, self.inputs, self.plan.intent.clone(), &job).ok()?;
        plan.clock_room = self.clock_room;
        let (found, _) = route(&plan, &routed, self.inputs, None, &job).ok()?;
        let (blocker, split) = (blocker(&routed, &found.output), split_pour(&routed, &found.output));
        apply_to_board(&mut routed, &found.changes);
        Some(Laid { board: routed, blocker, split })
    }

    fn parted(&self, start: &Board, laid: &Board) -> Option<i32> {
        let count = |board: &Board| {
            let mut filled = board.clone();
            refill(&mut filled, self.inputs, self.job, false).ok()?;
            let mut open: BTreeMap<i32, usize> = BTreeMap::new();
            ConnectivityData::build(&mut filled).unconnected_edges().iter().for_each(|edge| *open.entry(edge.net).or_default() += 1);
            Some(open)
        };
        let (before, after) = (count(start)?, count(laid)?);
        after.into_iter().find(|(net, open)| before.get(net).copied().unwrap_or(0) < *open).map(|(net, _)| net)
    }

    fn mended(&self, start: &Board, net: i32, pour: i32) -> Option<Found> {
        if self.plan.net_intent(net).is_some_and(|intent| intent.forbid_plane_split) {
            return None;
        }
        let mut open = start.clone();
        open.zones.retain(|zone| zone.is_rule_area || zone.net != pour);
        let mut board = start.clone();
        board.tracks = self.alone(&open, net)?.board.tracks;
        refill(&mut board, self.inputs, self.job, false).ok()?;
        let (changes, gain) = self.accepted(start, self.lay(&board, None, LONGEST_MEND)?.board)?;
        Some(Found { changes, path: vec![net, pour], gain })
    }

    fn may_go(&self, board: &Board, net: i32) -> bool {
        let known: HashSet<Kiid> = self.base.tracks.iter().map(BoardTrack::uuid).collect();
        let mine: Vec<&BoardTrack> = board.tracks.iter().filter(|item| item.net() == net).collect();
        let poured = board.zones.iter().any(|zone| !zone.is_rule_area && zone.net == net);
        let bound = self.plan.windows.contains_key(&net) || self.plan.net_intent(net).is_some_and(|intent| intent.protect || intent.skip || intent.pair_mate.is_some());
        !poured && !bound && (1..=MOST_ITEMS).contains(&mine.len()) && mine.iter().all(|item| !known.contains(&item.uuid()) || self.plan.movable(self.base, item))
    }

    fn neighbours(&self, stage: &Stage, open: &[UnconnectedEdge]) -> Vec<i32> {
        let net = stage.path[stage.path.len() - 1];
        let ends: Vec<V2> = open.iter().filter(|edge| edge.net == net).flat_map(|edge| [edge.source_pos, edge.target_pos]).collect();
        let mut sizes: BTreeMap<i32, usize> = BTreeMap::new();
        stage.board.tracks.iter().for_each(|item| *sizes.entry(item.net()).or_default() += 1);
        let near: BTreeSet<i32> = stage.board.tracks.iter().filter(|item| ends.iter().any(|&end| blocks(item, end, NEAR))).map(BoardTrack::net).collect();
        let mut nets: Vec<i32> = near.into_iter().filter(|net| Some(*net) != stage.blocker).collect();
        nets.sort_by_key(|net| (sizes[net], *net));
        stage.blocker.into_iter().chain(nets).filter(|net| *net > 0 && !stage.path.contains(net) && self.may_go(&stage.board, *net)).collect()
    }

    fn without_loose_ends(&self, mut board: Board) -> Option<Board> {
        let kept: HashSet<Kiid> = self.base.tracks.iter().filter(|item| !self.plan.movable(self.base, item)).map(BoardTrack::uuid).collect();
        let zones: Vec<u32> = board.zones.iter().enumerate().filter(|(_, zone)| !zone.is_rule_area).map(|(index, _)| index as u32).collect();
        loop {
            refill(&mut board, self.inputs, self.job, false).ok()?;
            let loose: HashSet<Kiid> = violations(&self.plan.file, self.inputs.project_file(), self.inputs.rules(), board.clone(), Some(&[DrcCode::DanglingTrack, DrcCode::DanglingVia]), &zones, self.job)
                .into_iter().flat_map(|violation| violation.items).filter(|id| !kept.contains(id)).collect();
            let before = board.tracks.len();
            board.tracks.retain(|item| !loose.contains(&item.uuid()));
            if board.tracks.len() == before {
                return Some(board);
            }
        }
    }

    fn accepted(&self, start: &Board, board: Board) -> Option<(Vec<BoardChange>, usize)> {
        let board = self.without_loose_ends(board)?;
        let changes = changes_between(self.base, &board);
        if disturbs(self.plan, self.base, &changes) {
            return None;
        }
        let mut tried = self.base.clone();
        apply_to_board(&mut tried, &changes);
        let gain = judge(self.plan, self.base, self.inputs, start.clone(), tried, self.job).ok()?;
        Some((changes, gain))
    }

    pub(super) fn from(&self, laid: &[BoardChange], net: i32) -> (Option<Found>, usize) {
        let mut start = self.base.clone();
        apply_to_board(&mut start, laid);
        let Some(Laid { board, blocker, split }) = self.alone(&start, net) else { return (None, 0) };
        if let Some(found) = split.or_else(|| self.parted(&start, &board)).and_then(|pour| self.mended(&start, net, pour)) {
            return (Some(found), 1);
        }
        let most = opens(&board).len();
        let mut queue = VecDeque::from([Stage { board, path: vec![net], blocker }]);
        let (mut seen, mut tries, mut slowest) = (BTreeSet::from([net]), 0, Duration::ZERO);
        while let Some(stage) = queue.pop_front() {
            let open = opens(&stage.board);
            for other in self.neighbours(&stage, &open) {
                if tries == MOST_TRIES || halted(self.job, self.limit, slowest.saturating_mul(2)).is_some() {
                    return (None, tries);
                }
                tries += 1;
                let since = self.job.elapsed();
                let next = self.swapped(&stage, other, &open);
                slowest = slowest.max(self.job.elapsed().saturating_sub(since));
                let Some((next, left)) = next else { continue };
                let path = next.path.clone();
                if left < most && let Some((changes, gain)) = self.accepted(&start, next.board.clone()) {
                    return (Some(Found { changes, path, gain }), tries);
                }
                if left == most && seen.insert(other) {
                    queue.push_back(next);
                }
            }
        }
        (None, tries)
    }

    fn swapped(&self, stage: &Stage, other: i32, open: &[UnconnectedEdge]) -> Option<(Stage, usize)> {
        let net = stage.path[stage.path.len() - 1];
        let of = |edges: &[UnconnectedEdge], net: i32| edges.iter().filter(|edge| edge.net == net).count();
        let mut board = stage.board.clone();
        board.tracks.retain(|item| item.net() != other);
        let board = self.alone(&board, net)?.board;
        if of(&opens(&board), net) >= of(open, net) {
            return None;
        }
        let Laid { board, blocker, .. } = self.alone(&board, other)?;
        let path = stage.path.iter().copied().chain([other]).collect();
        let left = opens(&board).len();
        Some((Stage { board, path, blocker }, left))
    }
}

pub(super) fn adopt(plan: &Plan, base: &Board, current: &Routed, found: &Found) -> Routed {
    let mut out = current.clone();
    let net = found.path[0];
    let of: HashMap<Kiid, i32> = base.tracks.iter().map(|item| (item.uuid(), item.net())).collect();
    let net_of = |change: &BoardChange| match change {
        BoardChange::Add { item, .. } | BoardChange::Modify(item) => Some(item.net()),
        BoardChange::Remove(id) => of.get(id).copied(),
        BoardChange::MoveFootprint { .. } => None,
    };
    if !out.entries.iter().any(|entry| entry.net == net) {
        out.entries.push(RoutedNet { net, net_name: plan.net_names[net as usize].clone(), connections: 0, changes: Vec::new() });
    }
    for entry in &mut out.entries {
        entry.connections += if entry.net == net { found.gain } else { 0 };
        entry.changes = found.changes.iter().filter(|change| net_of(change) == Some(entry.net)).cloned().collect();
    }
    out.changes.clone_from(&found.changes);
    out.shoved |= moved(base, &found.changes) > 0;
    let (vias, length) = added_copper(base, &found.changes);
    out.output["vias"] = json!(vias);
    out.output["length_nm"] = json!(length);
    let mut after = base.clone();
    apply_to_board(&mut after, &found.changes);
    let joins = Joins::new(&after);
    let done = made(&after, &out.open.retriable, &joins);
    let closed: Vec<Want> = out.open.retriable.iter().zip(&done).filter(|(_, done)| **done).map(|(want, _)| *want).collect();
    out.output["routed"] = json!(current.output["routed"].as_u64().unwrap_or(0) + closed.len() as u64);
    out.open.retriable.retain(|want| !closed.iter().any(|done| (done.from, done.to) == (want.from, want.to)));
    if let Some(rows) = out.output["failed"].as_array_mut() {
        rows.retain(|row| !closed.iter().any(|want| row["at"] == json!([want.from.x, want.from.y]) && row["to"] == json!([want.to.x, want.to.y])));
    }
    out
}
