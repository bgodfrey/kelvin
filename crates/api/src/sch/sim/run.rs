// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch_sim.cpp (handleRunSimulation,
// handleGetSimulationResult) and eeschema/api/api_sch_sim_run.cpp (RUNNER::Start).

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use kelvin_engine::core::design::Design;
use kelvin_engine::sch::netlist::spice::{OPTION_ADJUST_INCLUDE_PATHS, OPTION_SAVE_ALL_DISSIPATIONS, OPTION_SAVE_ALL_EVENTS, SpiceExporter};
use kelvin_engine::sch::eeschema_helpers::LoadedSchematic;
use kelvin_engine::sch::netlist::Netlist;
use kelvin_engine::sim::generator::SpiceGenerator;
use kelvin_engine::sim::simulator::SimType;
use kelvin_engine::sim::simulator::circuit_model::{command_to_sim_type, is_sim_command};
use kelvin_engine::sim::simulator::frame::project_compatibility_mode;
use kelvin_engine::sim::simulator::ngspice::drive::Deck;
use kelvin_engine::sim::simulator::ngspice::{CompatibilityMode, Ngspice};
use regex::Regex;

use super::console::Names;
use super::netlist::{enabled, topology_problems};
use super::runner::{self, Plan, milliseconds};
use super::{Answer, analysis_name, broken_pins, changes, internal_error, models, one_line, options_from_proto, problem, reporter_problems, setup, with};
use crate::kiapi::backplane::sim::{self, ProblemKind, ProblemSeverity, RunStatus, Thinning};
use crate::kiapi::common::ApiStatusCode;
use crate::server::{bad_request, status};

const WAIT_MS: u32 = 250;
const MOST_WAIT_MS: u32 = 600_000;
const MOST_WAIT_IN_A_WINDOW_MS: u32 = 1000;
const TIMEOUT_MS: u32 = 120_000;
const MAX_RUN_POINTS: u64 = 5_000_000;
const MOST_SAVED: usize = 32;

static NAMED_VECTOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(vdb|vm|vp|vr|vi|v|i)\(\s*([^()\s]+)\s*\)").expect("a valid pattern"));

struct Commands {
    analysis: String,
    after_run: Vec<String>,
    whole: String,
    options: u32,
}

fn commands(netlist: &Netlist, request: &sim::RunSimulation) -> Answer<Commands> {
    let mut options = options_from_proto(request.options.as_ref());
    let mut whole = request.command.trim().to_owned();
    if whole.is_empty() && !request.netlist.is_empty() {
        let line = request.netlist.lines().map(str::trim).find(|line| line.starts_with('.') && is_sim_command(line));
        whole = line.ok_or_else(|| bad_request("the netlist has no analysis line and no command was given"))?.to_owned();
    }
    if whole.is_empty() {
        let (saved, saved_options) = setup::saved_command(netlist);
        if request.options.is_none() {
            options = saved_options.unwrap_or(options) | OPTION_ADJUST_INCLUDE_PATHS;
        }
        if saved.is_empty() {
            return Err(bad_request("no command given and the design has no saved analysis (SetSimulationSetup, or an analysis written on a sheet)"));
        }
        whole = saved;
    }
    let mut analysis = Vec::new();
    let mut after_run = Vec::new();
    for line in whole.split(['\r', '\n']).map(str::trim).filter(|line| !line.is_empty()) {
        let lower = line.to_lowercase();
        match () {
            () if lower.starts_with(".fft") => after_run.push(line[1..].to_owned()),
            () if lower.starts_with("fft") || lower.starts_with("linearize") => after_run.push(line.to_owned()),
            () => analysis.push(line),
        }
    }
    let analysis = analysis.join("\n");
    if !is_sim_command(&analysis) {
        let text = format!("'{}' has no analysis line (.op, .tran, .ac, .dc, .noise, .pz, .tf, .sp; fft only after a .tran line)", request.command);
        return Err(bad_request(text));
    }
    Ok(Commands { analysis, after_run, whole, options })
}

fn given_netlist(request: &sim::RunSimulation, analysis: &str) -> String {
    let mut lines: Vec<&str> = request.netlist.lines().collect();
    if !request.command.trim().is_empty() {
        match lines.iter().rposition(|line| line.trim().eq_ignore_ascii_case(".end")) {
            Some(end) => lines.insert(end, analysis),
            None => lines.extend([analysis, ".end"]),
        }
    }
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn only_saves(request: &sim::RunSimulation, commands: &Commands) -> Option<Vec<String>> {
    let options = request.options.unwrap_or_default();
    let mut saves = request.signals.clone();
    let named = request.netlist.is_empty()
        && commands.after_run.is_empty()
        && request.breaks.is_empty()
        && !saves.is_empty()
        && saves.len() <= MOST_SAVED
        && matches!(command_to_sim_type(&commands.analysis), SimType::Tran | SimType::Ac | SimType::Dc)
        && options.save_all_voltages.is_none()
        && options.save_all_currents.is_none()
        && commands.options & OPTION_SAVE_ALL_DISSIPATIONS == 0
        && !saves.iter().any(|signal| signal.contains('*'))
        && !request.directives.iter().map(|line| line.trim_start().to_lowercase()).any(|line| line.starts_with(".save") || line.starts_with(".probe"));
    if !named {
        return None;
    }
    for measure in &request.measures {
        let before = saves.len();
        saves.extend(NAMED_VECTOR.captures_iter(measure).map(|found| format!("{}({})", if found[1].eq_ignore_ascii_case("i") { "i" } else { "v" }, &found[2])));
        if saves.len() == before || measure.contains(['@', '#']) {
            return None;
        }
    }
    Some(saves)
}

fn names(exporter: &SpiceExporter) -> Names {
    let mut names = Names::default();
    for (item, model) in enabled(exporter) {
        names.devices += 1;
        names.item_refs.insert(SpiceGenerator::new(model).item_name(item).to_lowercase(), item.ref_name.clone());
        names.item_refs.entry(item.ref_name.to_lowercase()).or_insert_with(|| item.ref_name.clone());
    }
    for (net, node) in &exporter.run().net_nodes {
        names.node_nets.entry(node.to_lowercase()).or_insert_with(|| net.clone());
    }
    names
}

fn code_model_problem(text: &str, names: &Names) -> Option<sim::Problem> {
    let element = text.lines().map(str::trim_start).find(|line| line.starts_with(['a', 'A']))?.split(' ').next()?;
    let message = format!(
        "ngspice's code models (*.cm) were not found by this KiCad, so the XSPICE element {element} cannot be simulated: the runtime is missing its ngspice code-model folder"
    );
    let reference = names.item_refs.get(&element.to_lowercase()).cloned().unwrap_or_default();
    Some(sim::Problem { reference, ..problem(ProblemKind::PkCodeModels, ProblemSeverity::PsError, message) })
}

fn refused(design: &Design, netlist: &Netlist, commands: &Commands, asked: Instant) -> Option<sim::RunSimulationResponse> {
    let answer = |status: RunStatus, problems: Vec<sim::Problem>| sim::RunSimulationResponse {
        status: status as i32,
        problems,
        analysis: analysis_name(&commands.analysis),
        command: commands.whole.clone(),
        ..Default::default()
    };
    let errors = kelvin_engine::core::sync::annotation_errors(design);
    if let Some(first) = errors.first() {
        let text = format!("the schematic is not fully annotated ({} problem(s)): {}", errors.len(), one_line(first));
        return Some(answer(RunStatus::SimNetlistError, vec![problem(ProblemKind::PkNetlist, ProblemSeverity::PsError, text)]));
    }
    let problems = models::problems(netlist);
    if problems.is_empty() {
        return None;
    }
    let mut answer = answer(RunStatus::SimModelError, problems);
    let spent = milliseconds(asked.elapsed());
    answer.timings = Some(sim::Timings { netlist_ms: spent, total_ms: spent, ..Default::default() });
    Some(answer)
}

fn launch(netlist: &Netlist, request: &sim::RunSimulation, commands: Commands, asked: Instant) -> Answer<u64> {
    let raw = !request.netlist.is_empty();
    let mut changes = changes(&request.directives, &request.overrides, if raw { &[] } else { &request.breaks })?;
    changes.saves = only_saves(request, &commands).unwrap_or_default();
    let mut exporter = SpiceExporter::new(netlist, false);
    exporter.set_run(changes);
    let written = Instant::now();
    let exported = exporter.circuit_netlist(&commands.analysis, commands.options);
    let netlist_ms = if raw { 0.0 } else { milliseconds(written.elapsed()) };
    let text = if raw { given_netlist(request, &commands.analysis) } else { exported };
    let names = names(&exporter);
    let max_values = if request.max_run_points == 0 { MAX_RUN_POINTS } else { request.max_run_points };
    let mut answer = sim::RunSimulationResponse {
        problems: if raw { Vec::new() } else { reporter_problems(&exporter.reporter) },
        analysis: analysis_name(&commands.analysis),
        command: std::iter::once(&commands.analysis).chain(&commands.after_run).cloned().collect::<Vec<_>>().join("\n"),
        nodes: names.node_nets.len() as i32,
        devices: names.devices,
        max_run_points: max_values,
        saved_requested_only: exporter.run().saved_requested_only,
        timings: Some(sim::Timings { netlist_ms, ..Default::default() }),
        ..Default::default()
    };
    let ngspice = match Ngspice::locate().and_then(|ngspice| Ok((ngspice.version()?, ngspice))) {
        Ok((version, ngspice)) => {
            answer.ngspice_version = version;
            answer.code_models = ngspice.code_models().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
            ngspice
        }
        Err(error) => {
            let text = format!("ngspice could not be loaded, so nothing can be simulated by this KiCad: {}", error.0);
            answer.problems.push(problem(ProblemKind::PkNoSimulator, ProblemSeverity::PsError, text));
            return Ok(runner::fail(answer, asked, RunStatus::SimError));
        }
    };
    let topology = if raw { Vec::new() } else { topology_problems(&exporter) };
    let fail = |mut answer: sim::RunSimulationResponse, told: Option<sim::Problem>, status: RunStatus| {
        answer.problems.extend(told);
        answer.problems.extend(topology.iter().cloned());
        answer.netlist = text.clone();
        Ok(runner::fail(answer, asked, status))
    };
    if !raw && exporter.reporter.has_error() {
        return fail(answer, None, RunStatus::SimNetlistError);
    }
    answer.broken = broken_pins(exporter.run());
    let elements = || enabled(&exporter).map(|(item, model)| SpiceGenerator::new(model).item_line(item)).collect::<String>();
    if answer.code_models.is_empty()
        && let Some(told) = code_model_problem(&if raw { text.clone() } else { elements() }, &names)
    {
        return fail(answer, Some(told), RunStatus::SimModelError);
    }
    if names.devices == 0 && !raw {
        return fail(answer, Some(problem(ProblemKind::PkNetlist, ProblemSeverity::PsError, "the schematic has nothing to simulate")), RunStatus::SimNetlistError);
    }
    if topology.iter().any(|problem| problem.kind() == ProblemKind::PkNoGround) {
        return fail(answer, None, RunStatus::SimFloatingNode);
    }
    let mode = if setup::has_workbook(netlist) { project_compatibility_mode(netlist) } else { CompatibilityMode::LtPspice };
    let deck = Deck {
        before: mode.setting_commands(),
        netlist: text,
        after_load: if commands.options & OPTION_SAVE_ALL_EVENTS == 0 { vec!["esave none".to_owned()] } else { Vec::new() },
        input_dir: netlist.loaded.project_dir.clone(),
        timeout: Duration::from_millis(u64::from(timeout_ms(request))),
        max_values,
    };
    let plan = Plan {
        deck,
        command: commands.analysis,
        after_run: commands.after_run,
        signals: request.signals.clone(),
        measures: request.measures.clone(),
        include_netlist: request.include_netlist,
        max_points: request.max_points as usize,
        every_nth: request.thinning() == Thinning::ThEveryNth,
        names,
        topology,
        answer,
        asked,
    };
    Ok(runner::start(ngspice, plan))
}

fn timeout_ms(request: &sim::RunSimulation) -> u32 {
    if request.timeout_ms == 0 { TIMEOUT_MS } else { request.timeout_ms }
}

fn wait(asked: Option<u32>, most: u32, in_a_window: bool) -> Duration {
    let most = if in_a_window { MOST_WAIT_IN_A_WINDOW_MS } else { most };
    Duration::from_millis(u64::from(asked.unwrap_or(WAIT_MS).min(most)))
}

pub(super) fn start(design: &Design, loaded: &LoadedSchematic, request: &sim::RunSimulation, asked: Instant, in_a_window: bool) -> Answer<sim::RunSimulationResponse> {
    if runner::busy() {
        return Err(status(ApiStatusCode::AsBusy, "a simulation is running: collect it with GetSimulationResult or stop it with StopSimulation"));
    }
    with(loaded, |netlist| {
        let commands = commands(netlist, request)?;
        if request.netlist.is_empty()
            && let Some(answer) = refused(design, netlist, &commands, asked)
        {
            return Ok(answer);
        }
        let id = launch(netlist, request, commands, asked)?;
        runner::collect(id, wait(request.wait_ms, timeout_ms(request).saturating_add(1000), in_a_window)).ok_or_else(|| internal_error("the run was lost"))
    })
}

pub(super) fn result(request: &sim::GetSimulationResult, in_a_window: bool) -> Answer<sim::RunSimulationResponse> {
    let answer = runner::collect(request.run_id, wait(request.wait_ms, MOST_WAIT_MS, in_a_window));
    answer.ok_or_else(|| bad_request(format!("no simulation run {} (a result is kept until the next RunSimulation)", request.run_id)))
}
