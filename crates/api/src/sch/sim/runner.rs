// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_sch_sim_run.cpp (RUNNER: Start, Collect, Stop,
// Finalize, FillCommon, Log).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kelvin_engine::sim::simulator::SimType;
use kelvin_engine::sim::simulator::circuit_model::command_to_sim_type;
use kelvin_engine::sim::simulator::ngspice::Ngspice;
use kelvin_engine::sim::simulator::ngspice::drive::{self, Deck, Driven, Stopped};

use super::console::{self, Names, text_lines};
use super::plot::Reader;
use super::{analysis_name, problem};
use crate::kiapi::backplane::sim::{self, ProblemKind, ProblemSeverity, RunStatus, Thinning};

const LOG_LINES: usize = 200;
const ANALYSES: [&str; 6] = ["tran", "ac", "dc", "sp", "noise", "op"];

pub(super) struct Plan {
    pub deck: Deck,
    pub command: String,
    pub after_run: Vec<String>,
    pub signals: Vec<String>,
    pub measures: Vec<String>,
    pub include_netlist: bool,
    pub max_points: usize,
    pub every_nth: bool,
    pub names: Names,
    pub topology: Vec<sim::Problem>,
    pub answer: sim::RunSimulationResponse,
    pub asked: Instant,
}

struct Run {
    id: u64,
    abort: Arc<AtomicBool>,
    asked: Instant,
    started: Instant,
    answer: sim::RunSimulationResponse,
    ended: bool,
}

static LATEST: Mutex<Option<Run>> = Mutex::new(None);
static ENDED: Condvar = Condvar::new();

fn latest() -> MutexGuard<'static, Option<Run>> {
    LATEST.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn milliseconds(span: Duration) -> f64 {
    span.as_micros() as f64 / 1000.0
}

pub(super) fn busy() -> bool {
    latest().as_ref().is_some_and(|run| !run.ended) || drive::busy()
}

fn begin(answer: &mut sim::RunSimulationResponse, asked: Instant, ended: bool) -> (u64, Arc<AtomicBool>) {
    let mut latest = latest();
    let id = latest.as_ref().map_or(0, |run| run.id) + 1;
    let abort = Arc::new(AtomicBool::new(false));
    answer.run_id = id;
    answer.timings.get_or_insert_default().total_ms = milliseconds(asked.elapsed());
    *latest = Some(Run { id, abort: abort.clone(), asked, started: Instant::now(), answer: answer.clone(), ended });
    (id, abort)
}

pub(super) fn fail(mut answer: sim::RunSimulationResponse, asked: Instant, status: RunStatus) -> u64 {
    answer.status = status as i32;
    begin(&mut answer, asked, true).0
}

pub(super) fn start(ngspice: Ngspice, mut plan: Plan) -> u64 {
    let (id, abort) = begin(&mut plan.answer, plan.asked, false);
    std::thread::spawn(move || {
        let kept = plan.answer.clone();
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ngspice.drive(&plan.deck, &abort, |driven| finish(&plan, driven))));
        let told = match read {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) => Err(String::from(error)),
            Err(_) => Err("reading the results failed".to_owned()),
        };
        let answer = told.unwrap_or_else(|error| {
            let mut answer = kept;
            answer.status = RunStatus::SimError as i32;
            answer.problems.push(problem(ProblemKind::PkOther, ProblemSeverity::PsError, error));
            answer
        });
        if let Some(run) = latest().as_mut().filter(|run| run.id == id) {
            run.answer = answer;
            run.answer.timings.get_or_insert_default().total_ms = milliseconds(run.asked.elapsed());
            run.ended = true;
        }
        ENDED.notify_all();
    });
    id
}

pub(super) fn collect(id: u64, wait: Duration) -> Option<sim::RunSimulationResponse> {
    let asked = |run: &Option<Run>| run.as_ref().is_some_and(|run| id == 0 || run.id == id);
    let latest = latest();
    if !asked(&latest) {
        return None;
    }
    let (latest, _) = ENDED.wait_timeout_while(latest, wait, |run| run.as_ref().is_some_and(|run| !run.ended)).unwrap_or_else(PoisonError::into_inner);
    let run = latest.as_ref()?;
    let mut answer = run.answer.clone();
    if !run.ended {
        answer.status = RunStatus::SimRunning as i32;
        answer.run_values = drive::values_produced();
        let timings = answer.timings.get_or_insert_default();
        timings.run_ms = milliseconds(run.started.elapsed());
        timings.total_ms = milliseconds(run.asked.elapsed());
    }
    Some(answer)
}

pub(super) fn stop(id: u64) -> bool {
    match latest().as_ref() {
        Some(run) if !run.ended && (id == 0 || run.id == id) => !run.abort.swap(true, Ordering::SeqCst),
        _ => false,
    }
}

fn measure(plan: &Plan, driven: &Driven, asked: &str, readable: bool, failed: bool) -> (sim::Measure, Option<sim::Problem>) {
    let mut statement = asked.trim();
    let head = |text: &str| text.split([' ', '\t']).next().unwrap_or_default().to_lowercase();
    if matches!(head(statement).as_str(), ".meas" | "meas" | ".measure" | "measure") {
        statement = statement[head(statement).len()..].trim();
    }
    let analysis = analysis_name(&plan.command).to_lowercase();
    let whole = if ANALYSES.contains(&head(statement).as_str()) { statement.to_owned() } else { format!("{analysis} {statement}") };
    let name = whole.split([' ', '\t']).filter(|word| !word.is_empty()).nth(1).unwrap_or_default().to_owned();
    let before = driven.log().len();
    if readable {
        driven.command(&format!("meas {whole}"));
    }
    let value = if readable { driven.vector(&name.to_lowercase()) } else { None };
    let value = value.and_then(|vector| match vector.data {
        kelvin_engine::sim::simulator::raw::Data::Real(values) => values.first().copied(),
        kelvin_engine::sim::simulator::raw::Data::Complex(values) => values.first().map(|value| value.0),
    });
    match value.filter(|value| !failed && !value.is_nan()) {
        Some(value) => (sim::Measure { name, value, ..Default::default() }, None),
        None => {
            let told = driven.log_since(before);
            let told: Vec<&str> = text_lines(&told).into_iter().map(str::trim).filter(|line| !line.is_empty()).collect();
            let error = if told.is_empty() { "no value".to_owned() } else { told.join("; ") };
            let problem = problem(ProblemKind::PkMeasureFailed, ProblemSeverity::PsWarning, format!("measure {name}: {error}"));
            (sim::Measure { name, value: 0.0, failed: true, error }, Some(problem))
        }
    }
}

fn read_plots(plan: &Plan, driven: &Driven, reader: &mut Reader, out: &mut sim::RunSimulationResponse, failed: bool) {
    let kind = command_to_sim_type(&plan.command);
    let current = driven.current_plot();
    let noise = current.strip_prefix("noise").and_then(|number| number.parse::<u32>().ok()).filter(|number| kind == SimType::Noise && *number >= 1);
    if let Some(number) = noise {
        let spectra = if number % 2 == 0 { number - 1 } else { number };
        driven.command(&format!("setplot noise{}", spectra + 1));
        reader.read(driven, out, kind, false);
        driven.command(&format!("setplot noise{spectra}"));
        reader.read(driven, out, kind, true);
    } else if kind != SimType::Noise && !plan.after_run.is_empty() && !failed {
        for command in &plan.after_run {
            driven.command(command);
        }
        reader.read(driven, out, SimType::Fft, true);
        out.analysis = analysis_name("fft");
    } else {
        reader.read(driven, out, kind, true);
    }
}

fn finish(plan: &Plan, driven: &Driven) -> sim::RunSimulationResponse {
    let mut out = plan.answer.clone();
    let timings = out.timings.get_or_insert_default();
    timings.load_ms = milliseconds(driven.run_started - driven.load_started);
    timings.run_ms = milliseconds(driven.run_ended - driven.run_started);
    out.run_values = drive::values_produced();
    let log = driven.log();
    let told = std::mem::take(&mut out.problems);
    let (problems, mut failed) = console::problems(&text_lines(&log), text_lines(&driven.load_log).len(), &plan.names, told);
    out.problems = problems;

    let mut reader = Reader {
        names: &plan.names,
        signals: &plan.signals,
        max_points: plan.max_points,
        every_nth: plan.every_nth,
        measured: Default::default(),
        matched: Default::default(),
        thinned: Thinning::ThNone,
        axis_end: None,
    };
    let readable = !driven.exited() && driven.current_plot() != "const";
    for asked in &plan.measures {
        let (measure, problem) = measure(plan, driven, asked, !driven.exited(), failed);
        reader.measured.insert(measure.name.to_lowercase());
        out.measures.push(measure);
        out.problems.extend(problem);
    }
    if readable {
        read_plots(plan, driven, &mut reader, &mut out, failed);
    }
    for signal in plan.signals.iter().filter(|signal| signal.trim() != "*" && !failed && !reader.matched.contains(*signal)) {
        out.problems.push(problem(ProblemKind::PkOther, ProblemSeverity::PsWarning, format!("no vector for signal '{signal}' in this run")));
    }
    if out.points == 0 && !out.values.is_empty() {
        out.points = 1;
    }
    out.thinning = reader.thinned as i32;
    failed |= out.vectors.is_empty() && out.values.is_empty();
    judge(plan, driven.stopped, reader.axis_end, failed, &mut out);
    if plan.include_netlist || matches!(out.status(), RunStatus::SimNetlistError | RunStatus::SimModelError) {
        out.netlist = plan.deck.netlist.clone();
    }
    let log = driven.log();
    let lines = text_lines(&log);
    out.log = lines[lines.len().saturating_sub(LOG_LINES)..].iter().map(|line| format!("{line}\n")).collect();
    out
}

fn judge(plan: &Plan, stopped: Option<Stopped>, axis_end: Option<(String, f64)>, failed: bool, out: &mut sim::RunSimulationResponse) {
    use ProblemKind::*;
    let has = |out: &sim::RunSimulationResponse, kinds: &[ProblemKind]| {
        out.problems.iter().any(|problem| problem.severity() == ProblemSeverity::PsError && kinds.contains(&problem.kind()))
    };
    let singular = has(out, &[PkSingularMatrix]);
    let convergence = has(out, &[PkNoConvergence]);
    let model = has(out, &[PkMissingModel, PkCodeModels, PkLibraryNotFound, PkModelNotInLibrary, PkPinMismatch]);
    let netlist = has(out, &[PkNetlist, PkBadParams]);
    let blamed = out.problems.iter().any(|problem| problem.kind() == PkSingularMatrix) || (failed && convergence);
    let floating = blamed && !plan.topology.is_empty();
    for mut problem in plan.topology.iter().cloned() {
        if blamed {
            problem.set_severity(ProblemSeverity::PsError);
        }
        out.problems.push(problem);
    }
    let mut stopped_as = |status: RunStatus, kind: ProblemKind, message: String| {
        out.problems.push(problem(kind, ProblemSeverity::PsError, message));
        status
    };
    let status = match stopped {
        Some(Stopped::Timeout) => stopped_as(RunStatus::SimTimeout, PkTimeout, format!("the run was stopped after {} ms", plan.deck.timeout.as_millis())),
        Some(Stopped::Abort) => stopped_as(RunStatus::SimAborted, PkAborted, "the run was stopped".to_owned()),
        Some(Stopped::Budget) => {
            let place = axis_end.map(|(name, end)| format!(", {name} = {}", kelvin_engine::sch::format::format_g(end, 6))).unwrap_or_default();
            let message = format!(
                "the run was stopped at {} points{place}: ngspice had produced {} values (points x saved vectors) and max_run_points is {}.  The vectors hold the run up to there.  Ask for fewer signals (only they are then saved), a shorter or coarser analysis, or a larger max_run_points",
                out.points, out.run_values, plan.deck.max_values
            );
            out.problems.push(problem(PkPointLimit, ProblemSeverity::PsError, message));
            RunStatus::SimPointLimit
        }
        None if !failed && floating => RunStatus::SimFloatingNode,
        None if !failed => {
            for problem in out.problems.iter_mut().filter(|problem| problem.kind() != PkMeasureFailed) {
                problem.set_severity(ProblemSeverity::PsWarning);
            }
            RunStatus::SimOk
        }
        None if model => RunStatus::SimModelError,
        None if netlist => RunStatus::SimNetlistError,
        None if floating => RunStatus::SimFloatingNode,
        None if singular => RunStatus::SimSingularMatrix,
        None if convergence => RunStatus::SimNoConvergence,
        None => RunStatus::SimError,
    };
    out.status = status as i32;
}
