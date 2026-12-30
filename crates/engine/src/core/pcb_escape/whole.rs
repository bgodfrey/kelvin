use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::pad::Pad;
use crate::pcb::track::BoardTrack;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::planes::refill;
use super::super::pcb_route_check::Joins;
use super::super::pcb_route_guard::{Guard, Harm, blamed};
use super::outline::point_to_segment;

const PUT_BACK_TRIES: usize = 24;
const PUT_BACK_TRIES_LARGE: usize = 8;
const LARGE: usize = 1_000;

type PadId = (u32, u32);

type Groups = BTreeMap<PadId, usize>;

type Poured = (Board, Joins);

struct Trial<'a> {
    board: &'a Board,
    inputs: &'a RouterInputs,
    planned: &'a [(usize, &'a BoardTrack)],
    before: Groups,
    job: &'a Job,
}

fn groups(joins: &Joins) -> Groups {
    let pads = joins.pads().enumerate().flat_map(|(group, pads)| pads.into_iter().map(move |pad| (pad, group)));
    pads.filter_map(|(pad, group)| if let ItemRef::Pad { footprint, pad } = pad { Some(((footprint, pad), group)) } else { None }).collect()
}

fn torn(before: &Groups, after: &Groups) -> Vec<Vec<PadId>> {
    let mut parts: BTreeMap<usize, BTreeMap<Option<usize>, Vec<PadId>>> = BTreeMap::new();
    for (pad, &group) in before {
        parts.entry(group).or_default().entry(after.get(pad).copied()).or_default().push(*pad);
    }
    let mut found = Vec::new();
    for parts in parts.into_values() {
        let mut parts: Vec<Vec<PadId>> = parts.into_values().collect();
        parts.sort_by_key(Vec::len);
        parts.pop();
        found.extend(parts);
    }
    found
}

fn away(item: &BoardTrack, pad: &Pad) -> (bool, i64) {
    match item {
        BoardTrack::Track(track) => (!pad.is_on_layer(track.layer), point_to_segment(pad.pos, track.start, track.end) as i64),
        BoardTrack::Via(via) => (false, point_to_segment(pad.pos, via.pos, via.pos) as i64),
    }
}

impl Trial<'_> {
    fn laid(&self, dropped: &BTreeSet<usize>) -> Result<Poured, CommandError> {
        let mut board = self.board.clone();
        board.tracks.extend(self.planned.iter().filter(|(owner, _)| !dropped.contains(owner)).map(|(_, item)| (*item).clone()));
        refill(&mut board, self.inputs, self.job, false).map_err(CommandError::Refused)?;
        let joins = Joins::new(&board);
        Ok((board, joins))
    }

    fn nearest(&self, dropped: &BTreeSet<usize>, part: &[PadId], count: usize) -> Vec<usize> {
        let pads: Vec<&Pad> = part.iter().map(|&(footprint, pad)| &self.board.footprints[footprint as usize].pads[pad as usize]).collect();
        let mut ranks: BTreeMap<usize, (bool, bool, i64)> = BTreeMap::new();
        for &(owner, item) in self.planned.iter().filter(|(owner, _)| !dropped.contains(owner)) {
            let Some((other_layer, far)) = pads.iter().map(|pad| away(item, pad)).min() else { continue };
            let rank = (item.net() == pads[0].net, other_layer, far);
            ranks.entry(owner).and_modify(|best| *best = rank.min(*best)).or_insert(rank);
        }
        let mut owners: Vec<usize> = ranks.keys().copied().collect();
        owners.sort_by_key(|owner| (ranks[owner], *owner));
        owners.truncate(count);
        owners
    }

    fn put_back(&self, dropped: &mut BTreeSet<usize>, held: &mut Poured) -> Result<(), CommandError> {
        let all: Vec<usize> = dropped.iter().copied().collect();
        let mut parts: Vec<Vec<usize>> = all.chunks(all.len().div_ceil(2)).map(<[usize]>::to_vec).collect();
        let owners: BTreeSet<usize> = self.planned.iter().map(|(owner, _)| *owner).collect();
        for _ in 0..if owners.len() > LARGE { PUT_BACK_TRIES_LARGE } else { PUT_BACK_TRIES } {
            if parts.is_empty() {
                break;
            }
            let part = parts.remove(0);
            let without: BTreeSet<usize> = dropped.iter().filter(|owner| !part.contains(owner)).copied().collect();
            let laid = self.laid(&without)?;
            if torn(&self.before, &groups(&laid.1)).is_empty() {
                *dropped = without;
                *held = laid;
            } else if part.len() > 1 {
                parts.extend(part.chunks(part.len().div_ceil(2)).map(<[usize]>::to_vec));
            }
        }
        Ok(())
    }
}

fn tearing(trial: &Trial) -> Result<(BTreeSet<usize>, Poured), CommandError> {
    let mut dropped = BTreeSet::new();
    let mut count = 1;
    let mut held = loop {
        let laid = trial.laid(&dropped)?;
        let torn = torn(&trial.before, &groups(&laid.1));
        if torn.is_empty() {
            break laid;
        }
        let nearest: Vec<usize> = torn.iter().flat_map(|part| trial.nearest(&dropped, part, count)).collect();
        dropped.extend(nearest);
        count *= 2;
    };
    if dropped.len() > 1 {
        trial.put_back(&mut dropped, &mut held)?;
    }
    Ok((dropped, held))
}

fn unfinished() -> CommandError {
    CommandError::Refused("the check of the board did not finish: nothing changed".to_string())
}

pub(in crate::core) struct Whole<'a> {
    board: &'a Board,
    inputs: &'a RouterInputs,
    guard: Arc<Guard>,
    job: &'a Job,
}

impl<'a> Whole<'a> {
    pub(in crate::core) fn of(board: &'a Board, inputs: &'a RouterInputs, job: &'a Job) -> Result<Whole<'a>, CommandError> {
        let guard = Guard::new(inputs.board_file(), inputs, board, job);
        Ok(Self::guarded(board, inputs, job, Arc::new(guard.ok_or_else(unfinished)?)))
    }

    pub(in crate::core) fn guarded(board: &'a Board, inputs: &'a RouterInputs, job: &'a Job, guard: Arc<Guard>) -> Self {
        Whole { board, inputs, guard, job }
    }

    pub(in crate::core) fn harms(&self, after: &Board) -> Result<Vec<Harm>, CommandError> {
        self.harms_but(after, |_| {})
    }

    pub(in crate::core) fn harms_but(&self, after: &Board, allow: impl Fn(&mut Vec<Harm>)) -> Result<Vec<Harm>, CommandError> {
        self.guard.harms_but(after, self.job, allow).ok_or_else(unfinished)
    }

    pub(in crate::core) fn harmful(&self, planned: &[(usize, &BoardTrack)]) -> Result<BTreeSet<usize>, CommandError> {
        let trial = Trial { board: self.board, inputs: self.inputs, planned, before: groups(self.guard.joins()), job: self.job };
        let (mut dropped, (poured, joins)) = tearing(&trial)?;
        if self.guard.harms_poured(&poured, &joins, self.job).ok_or_else(unfinished)?.is_empty() {
            return Ok(dropped);
        }
        let kept: Vec<(usize, &BoardTrack)> = planned.iter().filter(|(owner, _)| !dropped.contains(owner)).copied().collect();
        dropped.extend(self.breaking(self.board, &kept)?);
        Ok(dropped)
    }

    pub(in crate::core) fn breaking(&self, board: &Board, planned: &[(usize, &BoardTrack)]) -> Result<BTreeSet<usize>, CommandError> {
        let mut parts: BTreeMap<usize, Vec<BoardTrack>> = BTreeMap::new();
        for &(owner, item) in planned {
            parts.entry(owner).or_default().push(item.clone());
        }
        let mut dropped = BTreeSet::new();
        loop {
            let mut after = board.clone();
            after.tracks.extend(parts.values().flatten().cloned());
            let harms = if parts.is_empty() { Vec::new() } else { self.harms(&after)? };
            if harms.is_empty() {
                return Ok(dropped);
            }
            let owners: Vec<usize> = parts.keys().copied().collect();
            let laid: Vec<Vec<BoardTrack>> = parts.values().cloned().collect();
            let mut gone: Vec<usize> = blamed(&harms, &laid).into_iter().map(|index| owners[index]).collect();
            if gone.is_empty() {
                gone = owners;
            }
            gone.iter().for_each(|owner| _ = parts.remove(owner));
            dropped.extend(gone);
        }
    }
}
