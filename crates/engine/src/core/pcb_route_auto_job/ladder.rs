use super::*;
use crate::core::pcb_route_auto::ClockRoom;
use crate::core::pcb_route_contract::{caller_set, parse};
use crate::core::pcb_route_protect::Protect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    No,
    All,
    Head,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Strategy {
    other_order: bool,
    cross_planes: bool,
    shove: bool,
    refused: Refused,
}

const STRATEGIES: [Strategy; 4] = [
    Strategy { other_order: true, cross_planes: false, shove: false, refused: Refused::No },
    Strategy { other_order: false, cross_planes: true, shove: false, refused: Refused::No },
    Strategy { other_order: false, cross_planes: false, shove: true, refused: Refused::No },
    Strategy { other_order: false, cross_planes: true, shove: true, refused: Refused::No },
];

const REFUSED_FIRST: [Strategy; 2] = [
    Strategy { other_order: false, cross_planes: false, shove: false, refused: Refused::All },
    Strategy { other_order: false, cross_planes: false, shove: false, refused: Refused::Head },
];

impl Strategy {
    fn options(self) -> Value {
        let mut options = Map::new();
        if self.other_order {
            options.insert("search_order".into(), json!("alternate"));
        }
        if self.shove {
            options.insert("shove".into(), json!(true));
        }
        if self.cross_planes {
            options.insert("plane_cost".into(), json!(false));
        }
        match self.refused {
            Refused::No => {}
            Refused::All => {
                options.insert("order".into(), json!("refused_first"));
            }
            Refused::Head => {
                options.insert("order".into(), json!("first_refused_net"));
            }
        }
        Value::Object(options)
    }
}

struct Rung {
    plan: Plan,
    world: Board,
    wants: Vec<Want>,
}

fn rung(plan: &Plan, base: &Board, first: &Routed, args: &Args, strategy: Strategy) -> Option<Rung> {
    if strategy.cross_planes && (!plan.plane_cost || plan.planes().is_empty() || caller_set(args, "plane_cost")) {
        return None;
    }
    if strategy.shove && (caller_set(args, "shove") || !first.changes.iter().any(|change| matches!(change, BoardChange::Add { .. }))) {
        return None;
    }
    let mut world = if strategy.shove { plan.world_board(base) } else { base.clone() };
    apply_to_board(&mut world, &first.changes);
    let mut again = plan.clone();
    if !restrict(&mut again, &world, &first.open.retriable) {
        return None;
    }
    if strategy.other_order {
        again.experiment = Experiment { direction: 4, turns: 50, shove_first: false, force_rebuild: false };
    }
    if strategy.cross_planes {
        let may_cross: Vec<bool> = again.connections.iter().map(|connection| again.net_intent(connection.net).is_none_or(|intent| !intent.forbid_plane_split || intent.inferred_role())).collect();
        let mut kept = may_cross.iter();
        again.connections.retain(|_| kept.next() == Some(&true));
        let mut kept = may_cross.iter();
        again.layers_for.retain(|_| kept.next() == Some(&true));
        again.plane_cost = false;
        if again.connections.is_empty() {
            return None;
        }
    }
    if strategy.shove {
        let mut opened = request(args);
        opened["shove"] = json!(true);
        again.protect = Protect::read(&world, &parse(&opened).ok()?).ok()?;
        again.shove = true;
    }
    again.second_pass = true;
    again.prepared = 0;
    let wants = again.connections.iter().map(|connection| Want::of(&world, connection)).collect();
    Some(Rung { plan: again, world, wants })
}

struct Climb<T> {
    best: Option<(usize, Strategy, T)>,
    rows: Vec<Value>,
    not_run: Vec<Value>,
    halted: Option<&'static str>,
}

fn halting_time(job: &Job, limit: Option<Duration>) -> Option<Duration> {
    limit.map(|limit| limit.saturating_sub(job.elapsed())).into_iter().chain(job.search_time_left()).min()
}

fn halted(job: &Job, limit: Option<Duration>, need: Duration) -> Option<&'static str> {
    if job.stop() != Stop::Run {
        return Some("the second attempt was stopped");
    }
    let short = job.cancelled() || halting_time(job, limit).is_some_and(|left| left < need);
    short.then_some("not enough time is left for a second attempt")
}

fn climb<R, T>(mut rungs: impl Iterator<Item = (Strategy, R)>, wanted: usize, job: &Job, limit: Option<Duration>, estimate: Duration, mut attempt: impl FnMut(&R) -> Result<(usize, T), String>) -> Climb<T> {
    let mut climbed = Climb { best: None, rows: Vec::new(), not_run: Vec::new(), halted: None };
    let mut slowest: Option<Duration> = None;
    while climbed.best.as_ref().is_none_or(|(gain, ..)| *gain < wanted) {
        let Some((strategy, rung)) = rungs.next() else { break };
        if let Some(why) = halted(job, limit, slowest.unwrap_or(estimate).saturating_mul(2)) {
            climbed.halted.get_or_insert(why);
            climbed.not_run.push(strategy.options());
            continue;
        }
        let started = job.elapsed();
        let outcome = attempt(&rung);
        let took = job.elapsed().saturating_sub(started);
        slowest = Some(slowest.map_or(took, |known| known.max(took)));
        let mut row = json!({"options": strategy.options()});
        match outcome.and_then(|found| if job.stop() == Stop::Run { Ok(found) } else { Err("the second attempt was stopped".to_string()) }) {
            Ok((gain, found)) => {
                row["connected"] = json!(gain);
                if climbed.best.as_ref().is_none_or(|(best, ..)| gain > *best) {
                    climbed.best = Some((gain, strategy, found));
                }
            }
            Err(because) => row["because"] = json!(because),
        }
        climbed.rows.push(row);
    }
    climbed
}

fn estimate(job: &Job, from: Duration, tried: usize, connections: usize) -> Duration {
    let history = job.history();
    let end = job.elapsed();
    let (mut search, mut rest) = (Duration::ZERO, Duration::ZERO);
    for (index, &(phase, since)) in history.iter().enumerate() {
        let took = history.get(index + 1).map_or(end, |&(_, next)| next).saturating_sub(since.max(from));
        if phase.counts_connections() {
            search += took;
        } else {
            rest += took;
        }
    }
    rest + search.mul_f64(tried as f64 / connections.max(1) as f64)
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Lost,
    NoGain,
    Check(String),
}

impl Refusal {
    fn words(self, attempt: &str, earlier: &str) -> String {
        match self {
            Refusal::Lost => format!("the {attempt} attempt loses a connection the {earlier} made"),
            Refusal::NoGain => format!("the {attempt} attempt connects no more of the requested connections"),
            Refusal::Check(error) => error,
        }
    }
}

fn disturbs(plan: &Plan, base: &Board, changes: &[BoardChange]) -> bool {
    let protected = |id: Kiid| base.tracks.iter().any(|item| item.uuid() == id && !plan.movable(base, item));
    changes.iter().any(|change| match change {
        BoardChange::Add { .. } => false,
        BoardChange::Remove(id) => protected(*id),
        BoardChange::Modify(item) => protected(item.uuid()),
        BoardChange::MoveFootprint { .. } => true,
    })
}

fn judge(plan: &Plan, base: &Board, inputs: &RouterInputs, mut kept: Board, mut tried: Board, job: &Job) -> Result<usize, Refusal> {
    let wants: Vec<Want> = plan.connections.iter().map(|connection| Want::of(base, connection)).collect();
    for board in [&mut kept, &mut tried] {
        crate::core::pcb_route_auto::planes::refill(board, inputs, job, false).map_err(Refusal::Check)?;
    }
    let before = Joins::new(&kept);
    let after = Joins::new(&tried);
    let was = made(&kept, &wants, &before);
    let now = made(&tried, &wants, &after);
    if before.lost_pad(&after).is_some() || was.iter().zip(&now).any(|(&was, &now)| was && !now) {
        return Err(Refusal::Lost);
    }
    let count = |made: &[bool]| made.iter().filter(|&&made| made).count();
    let gain = count(&now).saturating_sub(count(&was));
    if gain == 0 {
        return Err(Refusal::NoGain);
    }
    crate::core::pcb_route_verify::check_refilled(&plan.file, inputs, kept, &tried, before, after, job).map_err(|error| Refusal::Check(error.to_string()))?;
    Ok(gain)
}

fn safer(plan: &Plan, base: &Board, inputs: &RouterInputs, first: &[BoardChange], second: &[BoardChange], job: &Job) -> Result<usize, String> {
    if disturbs(plan, base, second) {
        return Err("the second attempt changes protected copper".into());
    }
    if second.is_empty() {
        return Err(Refusal::NoGain.words("second", "first one"));
    }
    let mut kept = base.clone();
    apply_to_board(&mut kept, first);
    let mut tried = kept.clone();
    apply_to_board(&mut tried, second);
    judge(plan, base, inputs, kept, tried, job).map_err(|refusal| refusal.words("second", "first one"))
}

fn moved(world: &Board, changes: &[BoardChange]) -> usize {
    let known: HashSet<Kiid> = world.tracks.iter().map(BoardTrack::uuid).collect();
    changes
        .iter()
        .filter(|change| match change {
            BoardChange::Remove(id) => known.contains(id),
            BoardChange::Modify(item) => known.contains(&item.uuid()),
            _ => false,
        })
        .count()
}

fn added_copper(base: &Board, changes: &[BoardChange]) -> (usize, i64) {
    let before: HashSet<Kiid> = base.tracks.iter().map(BoardTrack::uuid).collect();
    let mut after = base.clone();
    apply_to_board(&mut after, changes);
    after.tracks.iter().filter(|item| !before.contains(&item.uuid())).fold((0, 0), |(vias, length), item| match item {
        BoardTrack::Via(_) => (vias + 1, length),
        BoardTrack::Track(track) => (vias, length + crate::pcb::drc::describe::track_length(track).round() as i64),
    })
}

fn discarded(mut routed: Routed) -> Routed {
    routed.changes.clear();
    routed.entries.clear();
    for key in ["routed", "vias", "length_nm"] {
        routed.output[key] = json!(0);
    }
    routed.output["stopped"] = json!("discarded");
    routed.output["cancelled"] = json!(true);
    routed
}

type Second = (Routed, Vec<Want>, usize);

fn strategies(plan: &Plan, base: &Board, inputs: &RouterInputs, first: &Routed, args: &Args, job: &Job, from: Duration) -> Climb<Second> {
    let tried = first.open.retriable.len();
    let mut strategies = STRATEGIES;
    if first.output["failed"].as_array().is_some_and(|rows| rows.len() == tried && rows.iter().all(|row| row["kind"] == "plane_split")) {
        strategies.sort_by_key(|strategy| (!strategy.cross_planes, strategy.shove));
    }
    let rungs = strategies.into_iter().filter_map(|strategy| Some((strategy, rung(plan, base, first, args, strategy)?)));
    climb(rungs, tried, job, super::time_limit(args), estimate(job, from, tried, plan.connections.len()), |rung| {
        let (second, _) = route(&rung.plan, &rung.world, inputs, None, job).map_err(|error| error.to_string())?;
        if job.stop() != Stop::Run {
            return Err("the second attempt was stopped".to_string());
        }
        let gain = safer(plan, base, inputs, &first.changes, &second.changes, job)?;
        let moved = moved(&rung.world, &second.changes);
        Ok((gain, (second, rung.wants.clone(), moved)))
    })
}

fn both(plan: &Plan, base: &Board, first: &Routed, (mut second, wants, moved): Second) -> Routed {
    second.shoved = plan.shove || moved > 0;
    let mut out = compose(first, second, &wants, false);
    if moved > 0 {
        let (vias, length) = added_copper(base, &out.changes);
        out.output["vias"] = json!(vias);
        out.output["length_nm"] = json!(length);
    }
    out
}

pub(super) fn retry(plan: &Plan, base: &Board, source: Option<&Board>, inputs: &RouterInputs, first: Routed, args: &Args, job: &Job) -> Routed {
    if !args.bool("retry") || plan.repair.is_some() || first.open.retriable.is_empty() || !first.output["stopped"].is_null() {
        return first;
    }
    let tried = first.open.retriable.len();
    let limit = super::time_limit(args);
    let whole_pass = job.elapsed();
    let climbed = strategies(plan, base, inputs, &first, args, job, Duration::ZERO);
    if job.discarded() {
        return discarded(first);
    }
    let blocker = first.output["failed"][0].clone();
    let initial = if climbed.best.is_some() && tried > 1 { reorder::refused(&first, base) } else { Vec::new() };
    let (mut attempts, mut not_run, mut halted) = (climbed.rows, climbed.not_run, climbed.halted);
    let mut report = json!({"tried": tried, "kept": climbed.best.is_some()});
    let mut connected = 0;
    let mut out = match climbed.best {
        Some((gain, strategy, second)) => {
            connected = gain;
            report["options"] = strategy.options();
            if second.2 > 0 {
                report["moved"] = json!(second.2);
            }
            both(plan, base, &first, second)
        }
        None => first,
    };
    if crate::backplane::compatible() && out.output["stopped"].is_null() {
        let run = chain::Run { plan, base, inputs, args, limit, job, clock_room: plan.clock_room };
        let open: BTreeSet<i32> = out.open.retriable.iter().map(|want| want.net).collect();
        for net in open.into_iter().take(chain::MOST_NETS) {
            if job.stop() != Stop::Run || job.cancelled() {
                break;
            }
            let (found, tries) = run.from(&out.changes, net);
            let mut row = json!({"options": {"in_turn": plan.net_names[net as usize]}, "tries": tries});
            match found {
                Some(found) => {
                    row["connected"] = json!(found.gain);
                    row["nets"] = json!(found.path.iter().map(|&net| plan.net_names[net as usize].as_str()).collect::<Vec<_>>());
                    connected += found.gain;
                    report["kept"] = json!(true);
                    out = chain::adopt(plan, base, &out, &found);
                    match moved(base, &out.changes) {
                        0 => {}
                        moved => report["moved"] = json!(moved),
                    }
                    job.keep_draft(base, &out.changes, usize::try_from(out.output["routed"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX));
                }
                None => row["because"] = json!("no net beside it could take another way"),
            }
            attempts.push(row);
        }
        let starts: [(Value, &dyn Fn() -> Option<(Board, Plan)>); 3] = [
            (json!({"clock_lines": "narrow"}), &|| saved::with_clock_room(&run, ClockRoom::Narrow)),
            (json!({"clock_lines": "apart"}), &|| saved::with_clock_room(&run, ClockRoom::Ignored)),
            (json!({"pours": "as_saved"}), &|| saved::from_saved(&run, source?)),
        ];
        for (options, start) in starts {
            if out.open.retriable.is_empty() || job.stop() != Stop::Run || job.cancelled() || halting_time(job, limit).is_some_and(|left| left <= whole_pass) {
                break;
            }
            let Some((start, again)) = start() else { continue };
            let mut row = json!({"options": options});
            match saved::better(&run, &start, &again, &out) {
                Ok((gain, found)) => {
                    row["connected"] = json!(gain);
                    connected += gain;
                    report["kept"] = json!(true);
                    report["options"] = options;
                    let moved = moved(base, &found.changes);
                    report.as_object_mut().expect("the report is an object").remove("moved");
                    if moved > 0 {
                        report["moved"] = json!(moved);
                    }
                    out = found;
                    out.shoved |= moved > 0;
                }
                Err(because) => row["because"] = json!(because),
            }
            job.keep_draft(base, &out.changes, usize::try_from(out.output["routed"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX));
            attempts.push(row);
        }
        if job.discarded() {
            return discarded(out);
        }
    }
    let reorders = if job.stop() == Stop::Run { reorder::rungs(plan, base, &out, &initial) } else { Vec::new() };
    if !reorders.is_empty() {
        let again = climb(reorders.into_iter(), out.open.retriable.len(), job, limit, whole_pass, |rung| reorder::attempt(plan, base, inputs, &out, rung, job));
        if job.discarded() {
            return discarded(out);
        }
        attempts.extend(again.rows);
        not_run.extend(again.not_run);
        halted = halted.or(again.halted);
        if let Some((gain, strategy, found)) = again.best {
            connected += gain;
            report["kept"] = json!(true);
            report["options"] = strategy.options();
            report["reordered"] = reorder::evidence(plan, &found);
            match found.moved {
                0 => {
                    report.as_object_mut().expect("the report is an object").remove("moved");
                }
                moved => report["moved"] = json!(moved),
            }
            out = reorder::adopt(&out, found);
            let routed = usize::try_from(out.output["routed"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
            job.keep_draft(base, &out.changes, routed);
        }
    }
    if report["kept"] == true {
        report["connected"] = json!(connected);
    } else {
        report["because"] = match attempts.as_slice() {
            [only] if halted.is_none() => only["because"].clone(),
            _ => json!(halted.unwrap_or(if attempts.is_empty() { "the failed connections cannot be searched again" } else { "no search strategy connected more of the requested connections" })),
        };
        report["blocker"] = json!({"net": blocker["net"], "kind": blocker["kind"], "item": blocker["blocker"], "fix": blocker["fix"]});
    }
    report["attempts"] = Value::Array(attempts);
    if !not_run.is_empty() {
        report["not_run"] = Value::Array(not_run);
    }
    out.output["elapsed_ms"] = json!(u64::try_from(job.elapsed().as_millis()).unwrap_or(u64::MAX));
    out.output["retry"] = report;
    out
}

mod chain;
mod reorder;
mod saved;

#[cfg(test)]
mod tests;
