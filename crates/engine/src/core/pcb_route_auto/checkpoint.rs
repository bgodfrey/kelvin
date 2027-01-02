use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{BaseFills, Board, Entry, Job, Plan, RouterInputs, added_length, joined, settle, vias_in, written};
use crate::core::job::{Checkpoint, Stop};
use crate::core::pcb_route_guard::{Guard, Harm, blamed};
use crate::core::pcb_route_limits::{CopperIds, refuse};
use crate::core::pcb_route_verify::{MEASURED, Remedy, board_with, breaches};
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::BoardChange;

const STUCK_ROUNDS: usize = 8;
const BREAKS: &str = "the finished board would break a design rule or split a pad group";

type Score = (usize, usize, Reverse<usize>, super::quality::Quality, usize, i64);

#[derive(Clone)]
pub(in crate::core) struct Checked {
    pub(in crate::core) open: usize,
    pub(in crate::core) board_open: usize,
    pub(in crate::core) pairs: usize,
    pub(in crate::core) log: Vec<Entry>,
    pub(in crate::core) tried: BTreeSet<i32>,
}

impl Checked {
    fn score(&self, plan: &Plan, spec: &mut super::Spec) -> Score {
        let changes: Vec<_> = self.log.iter().flat_map(|entry| entry.changes.iter().cloned()).collect();
        (self.board_open, self.open, Reverse(self.pairs), super::quality::measure(plan, spec, &self.log), vias_in(&self.log), added_length(&changes))
    }
}

pub(in crate::core) struct Checkpoints {
    pub(super) fills: BaseFills,
    pub(super) clean: Vec<Entry>,
    held: Option<Score>,
    pub(super) tried: BTreeSet<i32>,
    pub(super) strict: bool,
    guard: Option<Option<Arc<Guard>>>,
    next: usize,
    last: Duration,
}

impl Default for Checkpoints {
    fn default() -> Self {
        Self { fills: BaseFills::default(), clean: Vec::new(), held: None, tried: BTreeSet::new(), strict: false, guard: None, next: 1, last: Duration::ZERO }
    }
}

fn routed(log: &[Entry]) -> usize {
    log.iter().map(|entry| entry.of.len()).sum()
}

fn copper(entry: &Entry) -> Vec<BoardTrack> {
    entry.changes.iter().filter_map(written).cloned().collect()
}

impl Checkpoints {
    pub(in crate::core) fn guard(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, job: &Job) -> Option<Arc<Guard>> {
        self.guard.get_or_insert_with(|| Guard::new(&plan.file, inputs, board, job).map(Arc::new)).clone()
    }

    pub(super) fn holds(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, log: &[Entry], job: &Job) -> bool {
        self.guard(plan, board, inputs, job).is_some_and(|guard| guard.passes(&board_with(board, log), job))
    }

    pub(in crate::core) fn held_copper(&self) -> Option<(usize, &[Entry])> {
        let (_, _, Reverse(pairs), ..) = self.held?;
        Some((pairs, &self.clean))
    }

    pub(in crate::core) fn save(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, log: Vec<Entry>, job: &Job) -> bool {
        if crate::core::pcb_route_verify::high_voltage::check(plan, board, &log, inputs, job).is_err() {
            return false;
        }
        self.publish(board, log, job)
    }

    pub(in crate::core) fn offer(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, checked: Checked, job: &Job, spec: &mut super::Spec) -> bool {
        if self.held.is_some_and(|(board_open, open, pairs, ..)| (board_open, open, pairs) < (checked.board_open, checked.open, Reverse(checked.pairs))) {
            return false;
        }
        let score = checked.score(plan, spec);
        if self.held.is_some_and(|held| held <= score) || !self.save(plan, board, inputs, checked.log, job) {
            return false;
        }
        self.held = Some(score);
        job.reach(routed(&self.clean));
        self.tried.extend(checked.tried);
        true
    }

    pub(in crate::core) fn reinforce(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, job: &Job, spec: &mut super::Spec) {
        if job.stop() != Stop::Run || self.clean.is_empty() {
            return;
        }
        let Some(guard) = self.guard(plan, board, inputs, job) else { return };
        let (_, _, trial) = super::warnings(
            plan, board, inputs, &self.clean, &mut self.fills, job, true, spec,
            |trial, _| guard.passes(&board_with(board, trial), job),
        );
        if let Some(log) = trial {
            self.save(plan, board, inputs, log, job);
        }
    }

    pub(in crate::core) fn recouple(&mut self, plan: &Plan, original: &Board, inputs: &RouterInputs, job: &Job) -> Result<(), super::CommandError> {
        if !matches!(self.held, Some((0, 0, Reverse(1..), ..))) || job.stop() != Stop::Run {
            return Ok(());
        }
        let board = board_with(original, &self.clean);
        let movable = self
            .clean
            .iter()
            .flat_map(|entry| &entry.changes)
            .filter_map(|change| match change {
                BoardChange::Add { item, .. } if !plan.protect.kept(&board, item) => Some(item.uuid()),
                _ => None,
            })
            .collect();
        let Some(patch) = crate::core::pcb_pair::recover(&board, inputs, &movable, job)? else { return Ok(()) };
        let mut log = self.clean.clone();
        let replaced = |change: &BoardChange| matches!(change, BoardChange::Add { item, .. } if patch.remove.contains(&item.uuid()));
        if patch.add.iter().any(|item| {
            let crate::pcb::track::BoardTrack::Track(t) = item else { return true };
            !plan.allows(t.net, t.layer) || plan.net_intent(t.net).and_then(|i| i.min_width_nm).is_some_and(|min| t.width < min) || plan.protect.kept(&board, item)
        }) {
            return Ok(());
        }
        let mut ids = CopperIds::new(&board, []);
        let mut replace = BTreeMap::new();
        for (index, entry) in log.iter_mut().enumerate() {
            for item in entry.changes.iter().filter(|change| replaced(change)).filter_map(written) {
                replace.entry(item.net()).or_insert(index);
            }
            entry.changes.retain(|change| !replaced(change));
        }
        for mut item in patch.add {
            let Some(&idx) = replace.get(&item.net()) else { return Ok(()) };
            ids.assign(&mut item);
            log[idx].changes.push(BoardChange::Add { item, group: None });
        }
        let mut credit = Vec::new();
        for entry in log.iter_mut().filter(|e| e.changes.is_empty()) {
            credit.append(&mut entry.of);
        }
        for i in credit {
            let Some(&idx) = replace.get(&plan.connections[i].net) else { return Ok(()) };
            log[idx].of.push(i);
        }
        log.retain(|e| !e.changes.is_empty());
        let mut after = board_with(original, &log);
        if super::planes::refill(&mut after, inputs, job, true).is_err() {
            return Ok(());
        }
        let joins = crate::core::pcb_route_check::Joins::new(&after);
        if joins.unconnected_nets().next().is_none()
            && self.guard(plan, original, inputs, job).and_then(|guard| guard.harms_poured(&after, &joins, job)).is_some_and(|v| v.is_empty())
            && crate::core::pcb_route_verify::high_voltage::check(plan, original, &log, inputs, job).is_ok()
        {
            self.publish(original, log, job);
        }
        Ok(())
    }

    pub(super) fn keep_sound(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, log: &[Entry], closed: &BTreeSet<i32>, job: &Job) {
        if !self.strict || plan.repair.is_some() || routed(log) <= routed(&self.clean) {
            return;
        }
        let start = Instant::now();
        let sound = self.sound_part(plan, board, inputs, log.to_vec(), closed, job);
        if let Some(mut sound) = sound {
            let read = settle(plan, board, inputs, &mut sound, &mut BTreeMap::new(), job);
            if routed(&sound) > routed(&self.clean)
                && (read.unjoined + read.dangling_removed == 0 || self.holds(plan, board, inputs, &sound, job))
                && crate::core::pcb_route_verify::high_voltage::check(plan, board, &sound, inputs, job).is_ok()
                && job.stop() == Stop::Run
            {
                self.publish(board, sound, job);
            }
        }
        self.last = job.elapsed();
        self.fills.timing.checkpoint_s += start.elapsed().as_secs_f64();
    }

    fn sound_part(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, mut log: Vec<Entry>, closed: &BTreeSet<i32>, job: &Job) -> Option<Vec<Entry>> {
        let guard = self.guard(plan, board, inputs, job)?;
        let mut fills = BaseFills::default();
        let (mut fewest, mut stuck) = (usize::MAX, 0);
        while routed(&log) > routed(&self.clean) && stuck < STUCK_ROUNDS && !job.cancelled() {
            let start = Instant::now();
            let harms = guard.harms(&board_with(board, &log), job)?;
            job.note_check(start.elapsed());
            if harms.is_empty() {
                return Some(log);
            }
            stuck = if harms.len() < fewest { 0 } else { stuck + 1 };
            fewest = fewest.min(harms.len());
            let before = log.len();
            if harms.iter().any(|harm| matches!(harm, Harm::Rule(violation) if MEASURED.contains(&violation.code))) {
                let mut found = breaches(plan, board, inputs, &log, &mut fills, job);
                if job.stop() != Stop::Run {
                    return None;
                }
                found.iter_mut().for_each(|(_, breach)| breach.remedy = Remedy::Refuse);
                refuse(&mut log, &mut BTreeMap::new(), &plan.connections, closed, &found);
            } else {
                let laid: Vec<Vec<BoardTrack>> = log.iter().map(copper).collect();
                let gone = blamed(&harms, &laid);
                let mut slot = 0;
                log.retain(|_| {
                    slot += 1;
                    !gone.contains(&(slot - 1))
                });
            }
            if log.len() == before {
                return None;
            }
        }
        None
    }

    pub(super) fn finish(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, log: Vec<Entry>, failed: &mut BTreeMap<usize, String>, job: &Job) -> Vec<Entry> {
        if log == self.clean {
            return log;
        }
        let was = joined(&log);
        let kept = self.guard(plan, board, inputs, job).and_then(|guard| guard.keep(log, |log| board_with(board, log), copper, job));
        let kept = kept.and_then(|mut kept| {
            let read = settle(plan, board, inputs, &mut kept, failed, job);
            (read.unjoined + read.dangling_removed == 0 || self.holds(plan, board, inputs, &kept, job)).then_some(kept)
        });
        let log = kept.filter(|kept| joined(kept).len() >= joined(&self.clean).len()).unwrap_or_else(|| self.clean.clone());
        let now = joined(&log);
        failed.retain(|index, _| !now.contains(index));
        was.difference(&now).for_each(|&index| _ = failed.entry(index).or_insert_with(|| BREAKS.to_string()));
        log
    }

    pub(in crate::core) fn held_open(&self) -> Option<usize> {
        self.held.map(|(_, open, ..)| open)
    }

    pub(super) fn missing_area(&self) -> bool {
        self.held.is_some_and(|(board_open, open, ..)| open == 0 && board_open > 0)
    }

    fn gains(&self, log: &[Entry]) -> bool {
        if self.held.is_some() { routed(log) > routed(&self.clean) } else { log.len() > self.clean.len() }
    }

    fn publish(&mut self, board: &Board, checked: Vec<Entry>, job: &Job) -> bool {
        let changes: Vec<_> = checked.iter().flat_map(|entry| entry.changes.iter().cloned()).collect();
        let snapshot = Arc::new(Checkpoint {
            unfilled: false,
            clean_len: checked.len(),
            routed: routed(&checked),
            vias: vias_in(&checked),
            length_nm: added_length(&changes),
            elapsed_ms: job.elapsed().as_millis() as u64,
            changes: Arc::new(changes),
        });
        if !job.publish(snapshot.clone()) {
            return false;
        }
        job.keep_draft(board, &snapshot.changes, snapshot.routed);
        self.clean = checked;
        true
    }

    pub(super) fn consider(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, log: &[Entry], job: &Job) {
        if plan.repair.is_some() || plan.connections.len() == 1 || job.cancelled() || !self.gains(log) {
            return;
        }
        let delay = if self.last.is_zero() { 2 } else { 10 };
        let timed = job.elapsed().saturating_sub(self.last) >= Duration::from_secs(delay);
        #[cfg(test)]
        let timed = timed && job.stop_at_checkpoint.is_none();
        if log.len() < self.next && !timed {
            return;
        }
        if log.len() >= self.next {
            self.next = self.next.saturating_mul(2).max(8);
        }
        let start = Instant::now();
        if self.fills.checkpoint_clean(plan, board, inputs, log, job) && job.stop() == Stop::Run {
            let mut checked = log.to_vec();
            let read = settle(plan, board, inputs, &mut checked, &mut BTreeMap::new(), job);
            if read.unjoined == 0 && read.dangling_removed == 0
                && crate::core::pcb_route_verify::high_voltage::check(plan, board, &checked, inputs, job).is_ok()
                && (!self.strict || self.holds(plan, board, inputs, &checked, job))
                && job.stop() == Stop::Run
            {
                self.publish(board, checked, job);
                #[cfg(test)]
                if job.stop_at_checkpoint == Some(log.len()) {
                    job.cancel();
                }
            }
        }
        job.note_check(start.elapsed());
        self.last = job.elapsed();
        self.fills.timing.checkpoint_s += start.elapsed().as_secs_f64();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::core::args::Args;
    use crate::core::pcb_route_auto::AUTOROUTE;
    use crate::core::route_safety_tests::zone_board;
    use crate::router::pns_kicad_iface::BoardChange;

    #[test]
    fn a_track_that_cuts_a_pour_does_not_keep_the_sound_tracks_from_being_saved() {
        let pad = |id: u32, x: f64| format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-0000000006{id:02}\") (at {x} 97.5) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-0000000007{id:02}\"))) ");
        let segment = |id: u32, net: &str, from: (f64, f64), to: (f64, f64)| format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"F.Cu\") (net \"{net}\") (uuid \"eeeeeeee-0000-4000-8000-0000000008{id:02}\")) ", from.0, from.1, to.0, to.1);
        let parts = [pad(1, 102.), pad(2, 106.), segment(1, "A", (110., 98.), (110., 112.)), segment(2, "B", (102., 97.5), (106., 97.5))];
        let (engine, file) = zone_board("sound-part", (110., 112.), &parts);
        let mut base = engine.design().pcb().clone();
        let tracks = std::mem::take(&mut base.tracks).into_inner();
        let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
        let plan = Plan::read(&base, &file, &Args::parse(AUTOROUTE.args, &json!({"nets": ["A", "B"], "vias": false})).unwrap()).unwrap();
        let of = |net: i32| plan.connections.iter().position(|connection| connection.net == net).unwrap();
        let sound = base.nets.iter().position(|net| net == "B").unwrap() as i32;
        let log: Vec<Entry> = tracks.into_iter().map(|item| Entry { of: vec![of(item.net())], changes: vec![BoardChange::Add { item, group: None }], narrowed: None }).collect();
        assert_eq!(log.len(), 2);

        let mut checkpoints = Checkpoints { strict: true, ..Checkpoints::default() };
        checkpoints.keep_sound(&plan, &base, &inputs, &log, &BTreeSet::new(), &Job::default());

        assert_eq!(joined(&checkpoints.clean), BTreeSet::from([of(sound)]));
    }
}
