use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde_json::{Value, json};

use super::*;

const NO_ROOM: &str = "no path: every way to the end is taken by other nets";
const QUICK: usize = 50;

impl Laid {
    pub(super) fn of(log: Vec<Entry>) -> Laid {
        Laid { log, failed: BTreeMap::new(), passes: Vec::new(), spent: BTreeMap::new(), stages: BTreeMap::new(), necks: BTreeMap::new(), field: FieldStats::default(), per_connection: json!({ "median_ms": 0.0, "p95_ms": 0.0, "max_ms": 0.0 }), rebuilt: false, cut: BTreeSet::new(), tool: None }
    }
}

pub(super) fn joined(log: &[Entry]) -> BTreeSet<usize> {
    log.iter().flat_map(|entry| &entry.of).copied().collect()
}

pub(super) struct Search<'a> {
    pub(super) plan: &'a Plan,
    pub(super) base_board: &'a Board,
    pub(super) inputs: &'a RouterInputs,
    pub(super) rules: &'a RefCell<Spec>,
    pub(super) job: &'a Job,
    pub(super) checkpoints: &'a mut Checkpoints,
    pub(super) closed: &'a mut BTreeSet<i32>,
}

impl Search<'_> {
    pub(super) fn after_mesh(&mut self, meshed: &[Entry]) -> Laid {
        let connections = &self.plan.connections;
        let count = connections.len();
        let done = joined(meshed);
        let searched = |index: &usize| self.checkpoints.tried.contains(&connections[*index].net);
        let failed = (0..count).filter(|index| !done.contains(index)).filter(searched).map(|index| {
            let reason = no_pad_layer(self.base_board, &connections[index], &self.plan.layers_for[index], self.plan);
            (index, reason.unwrap_or_else(|| NO_ROOM.to_string()))
        }).collect();
        let mut best = Laid { failed, ..Laid::of(meshed.to_vec()) };
        let mut closed = BTreeSet::new();
        if let Some(more) = self.guarded(meshed).and_then(|kept| self.again(Some(&kept))).filter(|more| {
            let count = joined(&more.log).len();
            count > done.len() || count == done.len() && {
                let mut spec = self.rules.borrow_mut();
                quality::measure(self.plan, &mut spec, &more.log) <= quality::measure(self.plan, &mut spec, meshed)
            }
        }) {
            best = more;
            closed = std::mem::take(self.closed);
        }
        for seed in [Some(best.log.clone()), None] {
            let held = joined(&best.log).len();
            let far_ahead = seed.is_none() && count > QUICK && held * 2 >= count;
            if held == count || far_ahead || self.job.stop() != Stop::Run {
                break;
            }
            if let Some(more) = self.again(seed.as_deref()).filter(|more| joined(&more.log).len() > held) {
                best = more;
                closed = std::mem::take(self.closed);
            }
        }
        *self.closed = closed;
        if joined(&self.checkpoints.clean).len() > joined(&best.log).len() {
            let done = joined(&self.checkpoints.clean);
            best.failed.retain(|index, _| !done.contains(index));
            if crate::backplane::compatible() {
                joined(&best.log).difference(&done).for_each(|&index| _ = best.failed.entry(index).or_insert_with(|| NO_ROOM.to_string()));
            }
            best.log = self.checkpoints.clean.clone();
        }
        best
    }

    fn settled(&mut self, mut laid: Laid) -> Option<Laid> {
        let read = settle(self.plan, self.base_board, self.inputs, &mut laid.log, &mut laid.failed, self.job);
        if read.unjoined + read.dangling_removed > 0 {
            laid.tool = None;
        }
        if self.checkpoints.holds(self.plan, self.base_board, self.inputs, &laid.log, self.job) {
            return Some(laid);
        }
        if !crate::backplane::compatible() {
            return None;
        }
        let log = std::mem::take(&mut laid.log);
        laid.log = self.checkpoints.finish(self.plan, self.base_board, self.inputs, log, &mut laid.failed, self.job);
        laid.tool = None;
        Some(laid)
    }

    fn guarded(&self, meshed: &[Entry]) -> Option<Vec<Entry>> {
        let changes: Vec<BoardChange> = meshed.iter().flat_map(|entry| entry.changes.iter().cloned()).collect();
        let close = self.plan.intent.as_ref()?.guarded_too_close(self.base_board, &changes);
        let near = |entry: &Entry| entry.of.iter().any(|&index| close.contains(&self.plan.connections[index].net));
        (!close.is_empty()).then(|| meshed.iter().filter(|entry| !near(entry)).cloned().collect())
    }

    fn again(&mut self, seed: Option<&[Entry]>) -> Option<Laid> {
        self.closed.clear();
        let more = catch_unwind(AssertUnwindSafe(|| self.run(None, seed.map(|log| Laid::of(log.to_vec())))));
        let laid = more.ok()?.ok().filter(|_| self.job.stop() == Stop::Run)?;
        self.settled(laid)
    }

    pub(super) fn run(&mut self, tool: Option<RouterTool>, seeded: Option<Laid>) -> Result<Laid, CommandError> {
        let Search { plan, base_board, inputs, rules, job, ref mut checkpoints, ref mut closed } = *self;
        let connections = &plan.connections;
        let mut limits: BTreeMap<usize, Limit> = BTreeMap::new();
        let mut pass_started = job.elapsed();
        let mut laid = lay(plan, base_board, inputs, tool, &limits, seeded, checkpoints, job, rules)?;
        if let Some(scope) = &plan.repair { scope.publish(&laid.log,job); }
        close_open_lengths(plan, base_board, inputs, &mut laid, closed, job, Some(rules));
        let mut first_check = true;
        while job.stop() == Stop::Run && laid.log != checkpoints.clean {
            job.set_phase(Phase::Checking);
            checkpoints.fills.rejoin_first = plan.full_check && plan.whole;
            let mut found = breaches(plan, base_board, inputs, &laid.log, &mut checkpoints.fills, job);
            checkpoints.fills.rejoin_first = false;
            if job.stop() != Stop::Run {
                break;
            }
            let Some(first) = found.iter().map(|&(at, _)| at).min() else { break };
            laid.tool = None;
            if std::mem::take(&mut first_check) {
                checkpoints.keep_sound(plan, base_board, inputs, &laid.log, closed, job);
            }
            if rejoin::mend(plan, base_board, inputs, &mut laid.log, &found, &mut checkpoints.fills, rules, job)? {
                continue;
            }
            let defer_cut = plan.retry && !plan.second_pass && plan.repair.is_none() && job.search_time_left().is_some()
                && !limits.is_empty() && laid.log.len() - first > found.len()
                && found.iter().all(|(_, breach)| matches!(kind_of(&breach.reason, &Value::Null), FailureKind::PlaneSplit | FailureKind::StarvedThermal));
            if job.cancelled() || defer_cut {
                for (_, breach) in &mut found {
                    breach.remedy = Remedy::Refuse;
                }
            }
            if found.iter().any(|(_, breach)| breach.remedy == Remedy::Refuse) {
                refuse(&mut laid.log, &mut laid.failed, connections, closed, &found);
                continue;
            }
            let mut limited = BTreeSet::new();
            let mut progressed = false;
            for (at, breach) in &found {
                if limited.insert(*at) {
                    progressed |= limit(&mut limits, &laid.log[*at], breach);
                }
            }
            let last_pass = job.elapsed().saturating_sub(pass_started);
            if !progressed || job.search_time_left().is_some_and(|left| left < last_pass) {
                let found: Vec<(usize, Breach)> = found.into_iter().map(|(at, breach)| (at, Breach { remedy: Remedy::Refuse, ..breach })).collect();
                refuse(&mut laid.log, &mut laid.failed, connections, closed, &found);
                continue;
            }
            let first = lowered(&laid.log, connections, closed, first);
            let again = laid.log[first..].iter().flat_map(|entry| entry.of.iter().copied()).min().unwrap_or(0);
            laid.log.truncate(first);
            laid.failed.retain(|&index, _| index < again);
            laid.stages.retain(|&index, _| index < again);
            laid.necks.retain(|&index, _| index < again);
            let done = laid.log.iter().map(|entry| entry.of.len()).sum::<usize>() + laid.failed.len();
            pass_started = job.elapsed();
            job.begin_phase(Phase::RoutingAgain, connections.len().saturating_sub(done));
            laid = lay(plan, base_board, inputs, None, &limits, Some(laid), checkpoints, job, rules)?;
            close_open_lengths(plan, base_board, inputs, &mut laid, closed, job, None);
            laid.tool = None;
        }
        Ok(laid)
    }
}

fn close_open_lengths(plan: &Plan, base_board: &Board, inputs: &RouterInputs, laid: &mut Laid, closed: &mut BTreeSet<i32>, job: &Job, rules: Option<&RefCell<Spec>>) {
    if plan.windows.is_empty() || job.cancelled() {
        return;
    }
    job.set_phase(Phase::Tuning);
    let retry = close_lengths(plan, base_board, inputs, &mut laid.log, &mut laid.failed, closed, job);
    if let Some(rules) = rules && plan.field && plan.repair.is_none() && !plan.experiment.shove_first {
        for index in retry.into_iter().take(2) {
            if job.cancelled() {
                break;
            }
            if retry::reverse(plan, base_board, inputs, laid, index, rules, job) {
                closed.insert(plan.connections[index].net);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::args::Args;
    use crate::core::route_safety_tests::zone_board;

    #[test]
    fn a_longer_saved_result_lists_the_connections_that_only_the_other_result_had() {
        let pad = |id: u32, x: f64| format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-0000000007{id:02}\") (at {x} 97.5) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"B\") (uuid \"eeeeeeee-0000-4000-8000-0000000009{id:02}\"))) ");
        let (engine, file) = zone_board("longer-saved-result", (110., 112.), &[pad(1, 102.), pad(2, 105.), pad(3, 108.)]);
        let base = engine.design().pcb().clone();
        let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
        let plan = Plan::read(&base, &file, &Args::parse(AUTOROUTE.args, &json!({"nets": ["A", "B"], "vias": false})).unwrap()).unwrap();
        let a = base.nets.iter().position(|net| net == "A").unwrap() as i32;
        let (only, others): (Vec<usize>, Vec<usize>) = (0..plan.connections.len()).partition(|&index| plan.connections[index].net == a);
        assert_eq!((only.len(), others.len()), (1, 2));
        let entry = |of: &[usize]| Entry { of: of.to_vec(), changes: Vec::new(), narrowed: None };
        let job = Job::default();
        job.cancel();
        let rules = RefCell::new(read_spec(&plan, &base, &inputs, None));
        let mut checkpoints = Checkpoints::default();
        checkpoints.clean = vec![entry(&others)];
        checkpoints.strict = true;
        let mut search = Search { plan: &plan, base_board: &base, inputs: &inputs, rules: &rules, job: &job, checkpoints: &mut checkpoints, closed: &mut BTreeSet::new() };
        let laid = search.after_mesh(&[entry(&only)]);
        assert_eq!(joined(&laid.log).into_iter().collect::<Vec<_>>(), others);
        assert_eq!(laid.failed.contains_key(&only[0]), crate::backplane::compatible());
    }
}
