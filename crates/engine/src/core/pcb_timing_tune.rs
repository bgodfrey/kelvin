use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::generator::{Generator, TuningMode};
use crate::pcb::timing::{Arrival, Group, Judged, PER_PS, Report, Verdict};
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pcb_tuning_pattern::{PatternChange, PatternEdit, PlaceOptions, Regenerated, place, regenerate};

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::job::Job;
use super::pcb_generators::{stage_edited, stage_placed};
use super::pcb_lengths::first_harm;
use super::pcb_route::RouterInputs;
use super::pcb_timing::{ps, refused, report_on, saved};

pub(super) const RETUNE: CommandDef = CommandDef {
    name: "board.retune_receiver",
    effects: &[],
    title: "Retune one receiver",
    description: "Brings the arrival time of one receiver of a saved timing group into its window by changing only the copper that no other \
                  receiver of the group uses. It edits the delay pattern on that branch, or places one on its longest straight track when \
                  the signal is early. Refuses when another receiver would move, when a board rule or a connection would break, or when the \
                  branch has no room, and says how much is missing. The reply gives the time of every receiver before and after.",
    args: &[
        ArgDef::new("group", ArgKind::Text, "The name of the saved timing group.").required(),
        ArgDef::new("receiver", ArgKind::Text, "The receiver pad, such as U3.1.").required(),
        ArgDef::new("driver", ArgKind::Text, "The driver pad, when more than one reaches the receiver. Omit otherwise."),
        ArgDef::new("to_ps", ArgKind::Number, "The arrival time to reach, in picoseconds. Omit for the middle of the receiver's window."),
    ],
    kicad_actions: &[],
    run: retune,
};

const CLOSE: i64 = PER_PS / 5;
const INSIDE: i64 = PER_PS;
const AIMS: usize = 6;
const STRETCHES: usize = 6;
const LEAST_STRETCH: f64 = 1_000_000.0;
const END_INSET: f64 = 50_000.0;
const SIDE_OFFSET: f64 = 20_000.0;
const AMPLITUDES: [Option<i32>; 3] = [None, Some(2_000_000), Some(4_000_000)];

struct Goal {
    target: i64,
    least: i64,
    most: i64,
}

impl Goal {
    fn of(judged: &Judged, asked: Option<f64>, name: &str) -> Result<Goal, CommandError> {
        if let Some(asked) = asked {
            if !(0.0..=1e6).contains(&asked) {
                return Err(CommandError::bad_argument("to_ps", "Enter a target between 0 and 1,000,000 ps."));
            }
            let target = (asked * PER_PS as f64).round() as i64;
            return Ok(Goal { target, least: target - CLOSE, most: target + CLOSE });
        }
        match (judged.verdict, judged.least, judged.most) {
            (Verdict::Incomplete, ..) => Err(refused(judged.why.clone().unwrap_or_else(|| format!("{name} has no complete time.")))),
            (Verdict::NoLimit, ..) | (_, None, None) => Err(refused(format!("{name} has no limit to meet. Give the group a limit, or give to_ps."))),
            (Verdict::Met, ..) => Err(refused(format!("{name} already meets its limit."))),
            (_, Some(least), Some(most)) => Ok(Goal { target: least + (most - least) / 2, least, most }),
            (_, Some(least), None) => Ok(Goal { target: least + INSIDE, least, most: i64::MAX }),
            (_, None, Some(most)) => Ok(Goal { target: most - INSIDE, least: i64::MIN, most }),
        }
    }

    fn holds(&self, delay: i64) -> bool {
        (self.least..=self.most).contains(&delay)
    }
}

enum Host<'a> {
    Pattern(&'a Generator),
    Stretch { track: &'a Track, side: f64, amplitude: Option<i32> },
}

struct Tuner<'a> {
    board: &'a Board,
    inputs: &'a RouterInputs,
    group: &'a Group,
    before: &'a [Arrival],
    at: usize,
    goal: Goal,
}

struct Trial {
    made: Regenerated,
    after: Vec<(Option<i64>, bool)>,
}

fn part(board: &Board, arrivals: &[Arrival]) -> Board {
    let nets: BTreeSet<i32> = arrivals.iter().flat_map(|arrival| &arrival.nets).filter_map(|net| board.find_net_by_name(net)).collect();
    let mut part = board.clone();
    part.footprints.retain(|footprint| footprint.pads.iter().any(|pad| nets.contains(&pad.net)));
    part.tracks.retain(|item| nets.contains(&item.net()));
    part.zones.clear();
    part.drawings.clear();
    part
}

fn changed(board: &Board, changes: &[PatternChange]) -> Board {
    let mut after = board.clone();
    let gone: BTreeSet<Kiid> = changes.iter().filter_map(|change| if let PatternChange::Remove(id) = change { Some(*id) } else { None }).collect();
    after.tracks.retain(|item| !gone.contains(&item.uuid()));
    after.tracks.extend(changes.iter().filter_map(|change| if let PatternChange::Add { item, .. } = change { Some(item.clone()) } else { None }));
    after
}

fn length(track: &Track) -> f64 {
    f64::from(track.end.x - track.start.x).hypot(f64::from(track.end.y - track.start.y))
}

impl<'a> Tuner<'a> {
    fn report(&self, board: &Board) -> Result<Report, CommandError> {
        let mut part = part(board, self.before);
        let connectivity = ConnectivityData::build_keeping_nets(&mut part);
        report_on(&part, &connectivity, self.inputs.project_file(), self.group)
    }

    fn attempt(&self, host: &Host, ask: i64) -> Result<Regenerated, String> {
        let options = PlaceOptions { override_custom_rules: Some(true), time_domain: Some(true), target_delay: Some(ask), ..PlaceOptions::default() };
        let (project, rules, connected) = (self.inputs.project_file(), self.inputs.rules(), self.inputs.auto_track_width());
        match host {
            Host::Pattern(generator) => regenerate(self.board, project, rules, connected, generator, PatternEdit::Edit(Box::new(options))),
            Host::Stretch { track, side, amplitude } => {
                let (long, start) = (length(track), track.start);
                let (ux, uy) = (f64::from(track.end.x - start.x) / long, f64::from(track.end.y - start.y) / long);
                let along = |distance: f64, sideways: f64| {
                    V2::new((f64::from(start.x) + ux * distance - uy * sideways).round() as i32, (f64::from(start.y) + uy * distance + ux * sideways).round() as i32)
                };
                let options = PlaceOptions { max_amplitude: *amplitude, ..options };
                place(self.board, project, rules, connected, track, TuningMode::Single, along(END_INSET, 0.0), along(long - END_INSET, side * SIDE_OFFSET), &options)
            }
        }
    }

    fn aim(&self, host: &Host) -> Result<Trial, String> {
        let mut ask = self.before[self.at].counted();
        let mut nearest: Option<i64> = None;
        for _ in 0..AIMS {
            let made = self.attempt(host, ask.max(0))?;
            let reached = made.delay.ok_or_else(|| "the pattern does not tune delay".to_owned())?;
            let report = self.report(&changed(self.board, &made.changes)).map_err(|error| error.to_string())?;
            let same = |arrival: &Arrival, index: usize| report.arrivals.get(index).is_some_and(|now| (&now.driver, &now.receiver) == (&arrival.driver, &arrival.receiver));
            if report.arrivals.len() != self.before.len() || !self.before.iter().enumerate().all(|(index, arrival)| same(arrival, index)) {
                return Err("the new copper changes which receivers the drivers reach".to_owned());
            }
            let Some(delay) = report.arrivals[self.at].delay() else { return Err("the new copper has no single way to the receiver".to_owned()) };
            if self.goal.holds(delay) && (delay - self.goal.target).abs() <= CLOSE.max((self.goal.most.saturating_sub(self.goal.least)) / 4) {
                let after = report.arrivals.iter().zip(self.before).map(|(now, was)| (now.delay(), now.delay() == was.delay() && now.counted() == was.counted())).collect();
                return Ok(Trial { made, after });
            }
            if nearest.is_some_and(|held| (held - self.goal.target).abs() <= (delay - self.goal.target).abs()) {
                break;
            }
            nearest = Some(delay);
            ask = reached + self.goal.target - delay;
        }
        let nearest = nearest.unwrap_or_default();
        Err(format!("it comes to {} ps at best", ps(nearest)))
    }

    fn hosts(&self) -> Vec<Host<'a>> {
        let others: BTreeSet<Kiid> = self.before.iter().enumerate().filter(|(index, _)| *index != self.at).flat_map(|(_, arrival)| &arrival.items).copied().collect();
        let own: BTreeSet<Kiid> = self.before[self.at].items.iter().filter(|id| !others.contains(id)).copied().collect();
        let held = self.board.group_locked_items();
        let free = |generator: &&Generator| !generator.locked && !held.contains(&generator.uuid) && generator.pattern.tuning_mode != TuningMode::DiffPairSkew;
        let alone = |generator: &&Generator| generator.members.iter().any(|id| own.contains(id)) && !generator.members.iter().any(|id| others.contains(id));
        let mut hosts: Vec<Host> = self.board.generators.iter().filter(free).filter(alone).map(Host::Pattern).collect();
        if self.before[self.at].counted() > self.goal.target {
            return hosts;
        }
        let patterned: BTreeSet<Kiid> = self.board.generators.iter().flat_map(|generator| &generator.members).copied().collect();
        let mut stretches: Vec<&Track> = self
            .board
            .tracks
            .iter()
            .filter_map(|item| match item {
                BoardTrack::Track(track) if track.mid.is_none() && !track.locked && own.contains(&track.uuid) && !held.contains(&track.uuid) && !patterned.contains(&track.uuid) && length(track) >= LEAST_STRETCH => Some(track),
                _ => None,
            })
            .collect();
        stretches.sort_by(|a, b| length(b).total_cmp(&length(a)).then(a.uuid.cmp(&b.uuid)));
        for track in stretches.into_iter().take(STRETCHES) {
            hosts.extend(AMPLITUDES.into_iter().flat_map(|amplitude| [1.0, -1.0].map(|side| Host::Stretch { track, side, amplitude })));
        }
        hosts
    }

    fn run(&self, job: &Job) -> Result<(bool, Trial), CommandError> {
        let arrival = &self.before[self.at];
        let off = ps(self.goal.target - arrival.counted());
        let hosts = self.hosts();
        let mut why = if off < 0.0 {
            format!("its own branch has no delay pattern to shorten, so its track must get {} ps shorter", -off)
        } else {
            "its own branch has no unlocked straight track of 1 mm or more".to_owned()
        };
        for host in &hosts {
            if job.cancelled() {
                return Err(refused("The retuning was stopped. Nothing changed.".to_owned()));
            }
            let trial = match self.aim(host) {
                Ok(trial) => trial,
                Err(reason) => {
                    why = reason;
                    continue;
                }
            };
            if let Some((moved, _)) = self.before.iter().zip(&trial.after).enumerate().find(|(index, (_, (_, same)))| *index != self.at && !same).map(|(_, held)| held) {
                why = format!("{} would move too", moved.receiver);
                continue;
            }
            if let Some(harm) = first_harm(self.board, self.inputs, &changed(self.board, &trial.made.changes), &trial.made.changes, job)? {
                why = harm;
                continue;
            }
            return Ok((matches!(host, Host::Pattern(_)), trial));
        }
        Err(refused(format!("{} arrives at {} ps and needs {} ps: {why}. Nothing changed.", arrival.receiver, ps(arrival.counted()), ps(self.goal.target))))
    }
}

fn retune(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let connectivity = design.open_connectivity()?;
    let board = design.pcb();
    let project = commit.staged_project();
    let file = project.as_deref().map(|project| &project.file);
    let group = saved(file, args.text("group"))?;
    let report = report_on(board, connectivity, file, &group)?;
    let receiver = args.text("receiver");
    let driver = args.opt_text("driver");
    let mut found = report.arrivals.iter().enumerate().filter(|(_, arrival)| arrival.receiver == receiver && driver.is_none_or(|driver| arrival.driver == driver));
    let (at, arrival) = match (found.next(), found.next()) {
        (Some(one), None) => one,
        (None, _) => return Err(CommandError::argument("receiver", format!("no driver of {} reaches {receiver}", group.name))),
        (Some(_), Some(_)) => return Err(CommandError::argument("driver", format!("more than one driver reaches {receiver}. Name the one to retune"))),
    };
    if arrival.delay().is_none() {
        return Err(refused(format!("{receiver} has no complete time. {}", arrival.missing.join(". "))));
    }
    let goal = Goal::of(&report.judged[at], args.opt_number("to_ps"), receiver)?;
    let inputs = RouterInputs::of(design, project.as_deref(), None, None);
    let job = commit.run_job_arc();
    let target = goal.target;
    let tuner = Tuner { board, inputs: &inputs, group: &group, before: &report.arrivals, at, goal };
    let (edited, trial) = tuner.run(&job)?;
    let rows: Vec<Value> = report.arrivals.iter().zip(&trial.after).map(|(was, (now, _))| json!({ "driver": was.driver, "receiver": was.receiver, "before_ps": was.delay().map(ps), "after_ps": now.map(ps) })).collect();
    let said = json!({
        "receiver": receiver,
        "driver": arrival.driver,
        "before_ps": arrival.delay().map(ps),
        "after_ps": trial.after[at].0.map(ps),
        "target_ps": ps(target),
        "how": if edited { "edited the delay pattern on the branch" } else { "placed a delay pattern on the branch" },
        "pattern": trial.made.generator.uuid,
        "receivers": rows,
    });
    drop(project);
    if edited { stage_edited(commit, trial.made)? } else { stage_placed(commit, trial.made)? }
    commit.output(said);
    Ok(())
}
