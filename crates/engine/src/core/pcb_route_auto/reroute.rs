use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

use super::stitch::Pass;
use super::{CommandError, Entry, Job, Plan, RouterInputs, Spec};
use crate::core::pcb_route_limits::{built_on, written};
use crate::core::pcb_route_verify::{BaseFills, board_with};
use crate::geom::seg::Seg;
use crate::pcb::board::Board;
use crate::pcb::layer::{F_CU, PcbLayerId};
use crate::pcb::track::BoardTrack;

const MOVES: usize = 16;
const RIPS_EACH: usize = 2;
const AT_ONCE: usize = 4;

struct Copper {
    net: i32,
    layer: Option<PcbLayerId>,
    seg: Seg,
    half: i32,
}

fn copper(entry: &Entry) -> impl Iterator<Item = Copper> + '_ {
    entry.changes.iter().filter_map(written).map(|item| match item {
        BoardTrack::Track(track) => Copper { net: track.net, layer: Some(track.layer), seg: Seg::new(track.start, track.end), half: track.width / 2 },
        BoardTrack::Via(via) => Copper { net: via.net, layer: None, seg: Seg::new(via.pos, via.pos), half: via.width(F_CU) / 2 },
    })
}

impl Pass<'_> {
    fn in_the_way(&mut self, log: &[Entry], path: &Entry) -> Vec<usize> {
        let wanted: Vec<Copper> = copper(path).collect();
        let mut found = Vec::new();
        for (slot, entry) in log.iter().enumerate() {
            let meets = copper(entry).any(|other| {
                wanted.iter().any(|new| {
                    if other.net == new.net || other.layer.zip(new.layer).is_some_and(|(a, b)| a != b) {
                        return false;
                    }
                    let layer = new.layer.or(other.layer).unwrap_or(F_CU);
                    let clearance = self.rules.borrow_mut().sizes(new.net, layer, new.seg.a).clearance;
                    other.seg.distance_seg(&new.seg) < other.half + new.half + clearance
                })
            });
            if meets {
                found.push(slot);
            }
        }
        found
    }

    fn make_room(&mut self, log: &[Entry], index: usize) -> Result<Option<Vec<Entry>>, CommandError> {
        let mut trial = log.to_vec();
        let mut waiting = VecDeque::from([index]);
        let mut ripped: BTreeMap<usize, usize> = BTreeMap::new();
        for _ in 0..MOVES {
            let Some(next) = waiting.pop_front() else { return self.settled(trial) };
            if self.job.cancelled() {
                break;
            }
            let connection = self.plan.connections[next];
            let board = board_with(self.base, &trial);
            if self.lay(&mut trial, &board, &[connection], vec![next])? {
                continue;
            }
            let mut alone = Vec::new();
            if !self.lay(&mut alone, self.base, &[connection], vec![next])? {
                break;
            }
            let slots = self.in_the_way(&trial, &alone[0]);
            let movable = slots.iter().all(|&slot| matches!(trial[slot].of.as_slice(), [other] if *other != index && ripped.get(other).copied().unwrap_or(0) < RIPS_EACH));
            if slots.is_empty() || slots.len() > AT_ONCE || !movable || built_on(&trial, &slots) {
                break;
            }
            for &slot in slots.iter().rev() {
                let other = trial.remove(slot).of[0];
                *ripped.entry(other).or_default() += 1;
                waiting.push_front(other);
            }
            let board = board_with(self.base, &trial);
            if !self.lay(&mut trial, &board, &[connection], vec![next])? {
                break;
            }
        }
        Ok(None)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn recover(plan: &Plan, base: &Board, inputs: &RouterInputs, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>, rules: &RefCell<Spec>, fills: &mut BaseFills, job: &Job) -> Result<bool, CommandError> {
    if !plan.field || !plan.vias || !plan.full_check || plan.repair.is_some() || log.is_empty() {
        return Ok(false);
    }
    let mut pass = Pass { plan, base, inputs, rules, fills, job };
    let mut recovered = false;
    let open: Vec<usize> = failed.keys().copied().filter(|&index| !plan.windows.contains_key(&plan.connections[index].net)).collect();
    for index in open {
        if job.cancelled() {
            break;
        }
        if let Some(trial) = pass.make_room(log, index)? {
            *log = trial;
            failed.remove(&index);
            recovered = true;
        }
    }
    Ok(recovered)
}
