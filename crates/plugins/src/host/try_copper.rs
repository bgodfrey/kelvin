use std::collections::{BTreeMap, HashMap, HashSet};

use kelvin_engine::ax::{CheckArgs, RuleGroup, Spot, mm};
use kelvin_engine::core::{Applied, Call, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::sch::common::unescape_string;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Apply, Host, Prepared};
use crate::error::Failure;
use crate::policy::Permission;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Trial {
    Copper,
    Labels,
}

impl Trial {
    fn target(self) -> &'static str {
        match self {
            Self::Copper => "kelvin.tryCopper",
            Self::Labels => "kelvin.tryLabels",
        }
    }
}
const COMMANDS: [&str; 3] = ["board.add_track", "board.add_via", "item.delete"];
const MAX_CANDIDATES: usize = 8;
const MAX_CALLS: usize = 64;
const LISTED: usize = 8;
const UNCONNECTED: &str = "unconnected_items";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidates {
    candidates: Vec<Vec<Call>>,
    #[serde(default)]
    preview: bool,
}

type Key = (&'static str, &'static str, u64, u64, Vec<String>, String);

struct Seen {
    rule: &'static str,
    severity: &'static str,
    spot: Spot,
}

impl Seen {
    fn key(&self, trial: Trial) -> Key {
        let mut uuids = self.spot.uuids.clone();
        uuids.sort();
        let marker = if trial == Trial::Labels && self.rule == "silk_overlap" && uuids.len() == 2 && uuids[0] != uuids[1] {
            (0, 0)
        } else {
            (self.spot.x.to_bits(), self.spot.y.to_bits())
        };
        (self.rule, self.severity, marker.0, marker.1, uuids, self.spot.detail.clone())
    }

    fn report(&self, added: &HashSet<&str>) -> Value {
        let existing: Vec<&String> = self.spot.uuids.iter().filter(|uuid| !added.contains(uuid.as_str())).collect();
        json!({ "rule": self.rule, "severity": self.severity, "at": [self.spot.x, self.spot.y], "detail": self.spot.detail, "items": self.spot.items, "existing": existing })
    }
}

struct State {
    violations: Vec<Seen>,
    unconnected: Vec<Seen>,
    capped: Vec<&'static str>,
    joins: BTreeMap<(u32, u32), usize>,
}

fn state(engine: &Engine, trial: Trial) -> Result<State, Failure> {
    let unverified = |cause: String| Failure::new(if trial == Trial::Copper { "cannot verify copper" } else { "cannot verify labels" }, trial.target(), cause, "fix what the check names; kelvin.drc() shows it");
    let report = engine
        .ax()
        .check(&CheckArgs { identities: true, per_rule: Some(usize::MAX), ..CheckArgs::default() })
        .map_err(|error| unverified(error.cause))?
        .run_aside();
    if let Some(unread) = report.unread {
        return Err(unverified(unread));
    }
    let mut state = State { violations: Vec::new(), unconnected: Vec::new(), capped: Vec::new(), joins: if trial == Trial::Copper { joins(engine.design().pcb()) } else { BTreeMap::new() } };
    for RuleGroup { rule, severity, capped, violations, .. } in report.rules {
        if capped {
            state.capped.push(rule);
        }
        let list = if rule == UNCONNECTED { &mut state.unconnected } else { &mut state.violations };
        list.extend(violations.into_iter().map(|spot| Seen { rule, severity, spot }));
    }
    Ok(state)
}

fn joins(board: &Board) -> BTreeMap<(u32, u32), usize> {
    let mut board = board.clone();
    ConnectivityData::build_keeping_nets(&mut board).pad_clusters(&mut board)
}

fn disconnected(board: &Board, before: &BTreeMap<(u32, u32), usize>, after: &BTreeMap<(u32, u32), usize>) -> Vec<Value> {
    let mut first: HashMap<usize, (u32, u32)> = HashMap::new();
    let mut said = HashSet::new();
    let mut split = Vec::new();
    for (&key, &cluster) in before {
        let kept = *first.entry(cluster).or_insert(key);
        if after.get(&kept) == after.get(&key) || !said.insert((cluster, after.get(&key))) {
            continue;
        }
        let pad = |(footprint, pad): (u32, u32)| {
            let footprint = &board.footprints[footprint as usize];
            let pad = &footprint.pads[pad as usize];
            (format!("{}.{}", footprint.reference(), pad.number), at(pad.pos), pad.net)
        };
        let ((from, from_at, net), (to, to_at, _)) = (pad(kept), pad(key));
        split.push(json!({ "net": unescape_string(board.net_name(net)), "pads": [from, to], "at": [from_at, to_at] }));
    }
    split
}

fn at(point: V2) -> [f64; 2] {
    [mm(point.x.into()), mm(point.y.into())]
}

fn new_since<'a>(before: &[Seen], after: &'a [Seen], trial: Trial) -> Vec<&'a Seen> {
    let mut held: HashMap<Key, usize> = HashMap::new();
    for seen in before {
        *held.entry(seen.key(trial)).or_default() += 1;
    }
    after
        .iter()
        .filter(|seen| match held.get_mut(&seen.key(trial)) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .collect()
}

fn locked_copper(board: &Board) -> Vec<BoardTrack> {
    let mut held: HashSet<Kiid> = board.generators.iter().filter(|generator| generator.locked).flat_map(|generator| generator.members.iter().copied()).collect();
    let mut open: Vec<Kiid> = board.groups.iter().filter(|group| group.locked).map(|group| group.uuid).chain(held.iter().copied()).collect();
    while let Some(id) = open.pop() {
        for group in board.groups.iter().filter(|group| group.uuid == id) {
            for &member in &group.members {
                if held.insert(member) {
                    open.push(member);
                }
            }
        }
    }
    board
        .tracks
        .iter()
        .filter(|item| {
            let locked = match item {
                BoardTrack::Track(track) => track.locked,
                BoardTrack::Via(via) => via.locked,
            };
            locked || held.contains(&item.uuid())
        })
        .cloned()
        .collect()
}

fn changed_locked(before: &[BoardTrack], board: &Board) -> Vec<Value> {
    let now: HashMap<Kiid, &BoardTrack> = board.tracks.iter().map(|item| (item.uuid(), item)).collect();
    before
        .iter()
        .filter(|item| now.get(&item.uuid()).copied() != Some(item))
        .map(|item| {
            let point = match item {
                BoardTrack::Track(track) => track.start,
                BoardTrack::Via(via) => via.pos,
            };
            json!({ "id": item.uuid().to_string(), "at": at(point) })
        })
        .collect()
}

fn within(candidate: usize, mut failure: Failure) -> Failure {
    failure.target = format!("candidates[{candidate}] {}", failure.target);
    failure
}

fn rejected(candidate: usize, reason: &str, mut detail: Value) -> Value {
    detail["candidate"] = json!(candidate);
    detail["ok"] = json!(false);
    detail["reason"] = json!(reason);
    detail
}

fn checked_state(engine: &Engine, trial: Trial) -> Result<State, Failure> {
    let before = state(engine, trial)?;
    if !before.capped.is_empty() {
        let cause = format!("DRC stopped at its report limit for {}, so a new violation could not be seen", before.capped.join(", "));
        return Err(Failure::new(if trial == Trial::Copper { "cannot verify copper" } else { "cannot verify labels" }, trial.target(), cause, "resolve the reported violations before trying alternatives"));
    }
    Ok(before)
}

impl Host<'_> {
    pub(super) fn label_positions(&mut self, request: Candidates) -> Result<Value, Failure> {
        let trial = Trial::Labels;
        let Candidates { candidates, preview } = request;
        self.permitted(trial, preview)?;
        if candidates.is_empty() || candidates.len() > MAX_CANDIDATES {
            return Err(Failure::new("bad arguments", trial.target(), "invalid label count", "pass 1 to 8 labels"));
        }
        let groups = candidates.into_iter().enumerate().map(|(i, calls)| {
            self.preflight(calls.into_iter().map(|call| vec![call]).collect(), preview, trial).map_err(|mut err| {
                err.target = format!("labels[{i}] {}", err.target);
                err
            })
        }).collect::<Result<Vec<_>, _>>()?;
        let start = self.state.draft.mark();
        let outcome = (|| {
            let baseline = checked_state(self.engine, trial)?;
            let locked = locked_copper(self.engine.design().pcb());
            let mut chosen = Vec::new();
            for (i, group) in groups.iter().enumerate() {
                let mut choice = self.choose(group, preview, trial, &baseline, &locked)?;
                let Some(index) = choice["accepted"].as_u64() else {
                    return Ok(json!({"accepted":null, "blocked_label":i, "applied":false, "tried":choice["tried"].take()}));
                };
                chosen.push(index);
            }
            Ok(json!({"accepted":chosen, "applied":!preview}))
        })();
        if !matches!(&outcome, Ok(value) if value["applied"] == true) {
            self.engine.rewind_draft(&mut self.state.draft, start);
        }
        outcome
    }

    pub(super) fn try_candidates(&mut self, trial: Trial, request: Candidates) -> Result<Value, Failure> {
        let Candidates { candidates, preview } = request;
        self.permitted(trial, preview)?;
        let candidates = self.preflight(candidates, preview, trial)?;
        let start = self.state.draft.mark();
        let tried = self.try_in_turn(&candidates, preview, trial);
        if !matches!(&tried, Ok(value) if value["applied"] == true) {
            self.engine.rewind_draft(&mut self.state.draft, start);
        }
        tried
    }

    fn permitted(&mut self, trial: Trial, preview: bool) -> Result<(), Failure> {
        self.state.permissions.require(Permission::BoardRead, trial.target())?;
        if !preview {
            self.state.permissions.require(Permission::BoardWrite, trial.target())?;
        }
        Ok(())
    }

    fn preflight(&mut self, candidates: Vec<Vec<Call>>, preview: bool, trial: Trial) -> Result<Vec<Prepared>, Failure> {
        let shape = |cause: String| if trial == Trial::Labels {
            Failure::new("bad arguments", trial.target(), cause, "pass 1 to 8 layouts of 1 to 64 labels with text, at and layer")
        } else { Failure::example("bad arguments", trial.target(), cause, "pass 1 to 8 candidates of 1 to 64 calls", "kelvin.tryCopper({candidates: [[{command: \"board.add_via\", args: {at: [mm(10), mm(10)]}}]]})") };
        if candidates.is_empty() || candidates.len() > MAX_CANDIDATES {
            return Err(shape(format!("there are {} candidates", candidates.len())));
        }
        if self.engine.design().board.is_none() {
            return Err(shape("the open design has no board".to_string()));
        }
        for (index, calls) in candidates.iter().enumerate() {
            if calls.is_empty() || calls.len() > MAX_CALLS {
                return Err(shape(format!("candidates[{index}] has {} calls", calls.len())));
            }
            if trial == Trial::Labels {
                for (at, call) in calls.iter().enumerate() {
                    if call.command != "board.add_text" || !matches!(call.args["layer"].as_str(), Some("F.SilkS" | "B.SilkS")) || call.args.get("document").is_some() {
                        return Err(shape(format!("candidates[{index}][{at}] must place text on F.SilkS or B.SilkS of the open board")));
                    }
                }
            } else if let Some((at, call)) = calls.iter().enumerate().find(|(_, call)| !COMMANDS.contains(&call.command.as_str())) {
                return Err(Failure::new("not allowed in a candidate", format!("candidates[{index}] calls[{at}] {}", call.command), "a candidate only adds tracks and vias and deletes copper", format!("use {}", COMMANDS.join(", "))));
            }
        }
        let copper: HashSet<String> = self.engine.design().pcb().tracks.iter().map(|item| item.uuid().to_string()).collect();
        let locked: HashSet<String> = locked_copper(self.engine.design().pcb()).iter().map(|item| item.uuid().to_string()).collect();
        let mut prepared = Vec::with_capacity(candidates.len());
        for (index, calls) in candidates.into_iter().enumerate() {
            let ready = self.prepare(Apply { calls, preview }).map_err(|failure| within(index, failure))?;
            for (at, call) in ready.calls.iter().enumerate().filter(|(_, call)| call.command == "item.delete") {
                for id in call.args["ids"].as_array().into_iter().flatten() {
                    let id = id.as_str().unwrap_or_default();
                    if !copper.contains(id) || locked.contains(id) {
                        let cause = if locked.contains(id) { format!("{id} is locked") } else { format!("{id} is not a track or via") };
                        return Err(Failure::new("not allowed in a candidate", format!("candidates[{index}] calls[{at}] item.delete"), cause, "delete only unlocked tracks, arcs and vias: kelvin.find({kind: \"track\"}) lists them"));
                    }
                }
            }
            prepared.push(ready);
        }
        Ok(prepared)
    }

    fn refill(&mut self, preview: bool) -> Result<(), Failure> {
        if self.engine.design().pcb().zones.is_empty() {
            return Ok(());
        }
        let fill = [Call { command: "zone.fill".to_string(), args: json!({}) }];
        let applied = self.extend(&fill, &fill, preview).map_err(|failure| Failure::new("cannot verify copper", Trial::Copper.target(), format!("the zones could not be refilled: {}", failure.cause), failure.hint))?;
        let report = applied.output.first().unwrap_or(&Value::Null);
        if report["refill_converged"] != true || !report["refused"].as_array().is_some_and(Vec::is_empty) {
            let why = report["warnings"][0].as_str().unwrap_or("The zone refill did not converge.");
            return Err(Failure::new("cannot verify copper", Trial::Copper.target(), why, "No candidate was kept. Inspect kelvin.drc({refill:true}).zone_fill and correct the pours before retrying."));
        }
        Ok(())
    }

    fn still_wanted(&self, trial: Trial) -> Result<(), Failure> {
        if self.state.clock.must_interrupt() || self.state.interrupt.as_ref().is_some_and(|interrupt| interrupt.is_cancelled()) {
            return Err(Failure::new("cancelled", trial.target(), "the run was stopped before the candidates were verified", "run fewer candidates"));
        }
        Ok(())
    }

    fn try_in_turn(&mut self, candidates: &[Prepared], preview: bool, trial: Trial) -> Result<Value, Failure> {
        let start = self.state.draft.mark();
        if trial == Trial::Copper { self.refill(preview)?; }
        let before = checked_state(self.engine, trial)?;
        let locked = locked_copper(self.engine.design().pcb());
        self.engine.rewind_draft(&mut self.state.draft, start);
        self.choose(candidates, preview, trial, &before, &locked)
    }

    fn choose(&mut self, candidates: &[Prepared], preview: bool, trial: Trial, before: &State, locked: &[BoardTrack]) -> Result<Value, Failure> {
        let start = self.state.draft.mark();
        let mut tried = Vec::new();
        for (index, candidate) in candidates.iter().enumerate() {
            self.still_wanted(trial)?;
            if candidate.given.len() > self.state.limits.changes.saturating_sub(self.state.changes) {
                return Err(Failure::new("too many changes", trial.target(), "the next alternative would exceed the command limit", "use fewer positions per label or fewer commands per candidate"));
            }
            self.state.changes += candidate.given.len();
            match self.try_one(candidate, preview, before, locked, trial)? {
                Ok(applied) => {
                    tried.push(json!({ "candidate": index, "ok": true }));
                    return Ok(json!({ "accepted": index, "applied": !preview, "tried": tried, "diff": applied.diff }));
                }
                Err((reason, detail)) => {
                    self.engine.rewind_draft(&mut self.state.draft, start.clone());
                    tried.push(rejected(index, reason, detail));
                }
            }
        }
        Ok(json!({ "accepted": null, "applied": false, "tried": tried }))
    }

    #[allow(clippy::type_complexity)]
    fn try_one(&mut self, candidate: &Prepared, preview: bool, before: &State, locked: &[BoardTrack], trial: Trial) -> Result<Result<Applied, (&'static str, Value)>, Failure> {
        let applied = match self.extend(&candidate.given, &candidate.calls, preview).and_then(|applied| crate::sugar::check_nets(self.engine, &candidate.given, &candidate.nets, &applied).map(|()| applied)) {
            Ok(applied) => applied,
            Err(failure) => {
                self.still_wanted(trial)?;
                return Ok(Err(("command_failed", json!({ "call": failure.target, "cause": failure.cause, "hint": failure.hint }))));
            }
        };
        let moved = changed_locked(locked, self.engine.design().pcb());
        if !moved.is_empty() {
            return Ok(Err(("locked_copper", json!({ "items": moved }))));
        }
        if trial == Trial::Copper { self.refill(preview)?; }
        let after = state(self.engine, trial)?;
        self.still_wanted(trial)?;
        if !after.capped.is_empty() {
            return Ok(Err(("report_limit", json!({ "rules": after.capped }))));
        }
        let violations = new_since(&before.violations, &after.violations, trial);
        let split = disconnected(self.engine.design().pcb(), &before.joins, &after.joins);
        let unconnected = if after.unconnected.len() > before.unconnected.len() { new_since(&before.unconnected, &after.unconnected, trial) } else { Vec::new() };
        if violations.is_empty() && split.is_empty() && unconnected.is_empty() {
            return Ok(Ok(applied));
        }
        let added: HashSet<&str> = applied.diff.added.iter().map(|change| change.id.as_str()).collect();
        let listed = |seen: &[&Seen]| seen.iter().take(LISTED).map(|seen| seen.report(&added)).collect::<Vec<_>>();
        Ok(Err((
            "checks_failed",
            json!({
                "violations": listed(&violations),
                "violations_total": violations.len(),
                "disconnected": split.iter().take(LISTED).collect::<Vec<_>>(),
                "disconnected_total": split.len(),
                "unconnected": listed(&unconnected),
                "unconnected_total": unconnected.len(),
            }),
        )))
    }
}

#[cfg(test)]
mod tests;
