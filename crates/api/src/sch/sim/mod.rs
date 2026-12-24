// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch_sim.cpp (registerSimHandlers and
// what its handlers share: OptionsFromProto, OptionsToProto, AnalysisName, ReporterToProblems, ModelProblems, SetOverrides, SetRun).

mod assign;
mod console;
mod models;
mod netlist;
mod plot;
mod run;
mod runner;
mod setup;

use kelvin_engine::core::Engine;
use kelvin_engine::core::design::Design;
use kelvin_engine::core::sync::loaded_schematic;
use kelvin_engine::sch::netlist::spice::{
    OPTION_ADJUST_INCLUDE_PATHS, OPTION_ADJUST_PASSIVE_VALS, OPTION_CUR_SHEET_AS_ROOT, OPTION_SAVE_ALL_CURRENTS, OPTION_SAVE_ALL_DISSIPATIONS,
    OPTION_SAVE_ALL_EVENTS, OPTION_SAVE_ALL_VOLTAGES,
};
use kelvin_engine::sch::netlist::spice_run::{PinBreak, RunChanges};
use kelvin_engine::sch::eeschema_helpers::LoadedSchematic;
use kelvin_engine::sch::netlist::{Netlist, with_loaded};
use kelvin_engine::sim::simulator::circuit_model::command_to_sim_type;
use kelvin_engine::sim::simulator::type_to_name;
use kelvin_engine::sim::{Reporter, Severity};

use super::SchHandler;
use super::backplane::validate_document;
use crate::kiapi::backplane::sim;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus};
use crate::server::{ApiResult, bad_request, run};

const INTERNAL_ERROR: i32 = 9;

type Answer<T> = Result<T, ApiResponseStatus>;

impl SchHandler {
    pub(super) fn handle_simulation(&mut self, type_name: &str, request: &ApiRequest, engine: &mut Engine, connection: u64) -> Option<ApiResult> {
        Some(match type_name {
            "kiapi.backplane.sim.GetSimulationModels" => run(request, |client, request: sim::GetSimulationModels| {
                let loaded = open(engine, self.held(engine, connection, client), request.document.as_ref())?;
                with(&loaded, |netlist| Ok(models::list(netlist, &request)))
            }),
            "kiapi.backplane.sim.AssignSimulationModel" => run(request, |client, request| assign::assign(self, engine, connection, client, &request)),
            "kiapi.backplane.sim.GetSimulationNetlist" => run(request, |client, request: sim::GetSimulationNetlist| {
                let loaded = open(engine, self.held(engine, connection, client), request.document.as_ref())?;
                with(&loaded, |netlist| netlist::describe(netlist, &request))
            }),
            "kiapi.backplane.sim.GetSimulationSetup" => run(request, |client, request: sim::GetSimulationSetup| {
                let loaded = open(engine, self.held(engine, connection, client), request.document.as_ref())?;
                with(&loaded, |netlist| Ok(sim::SetupResponse { setup: Some(setup::pack(netlist)), ..Default::default() }))
            }),
            "kiapi.backplane.sim.SetSimulationSetup" => run(request, |_, request: sim::SetSimulationSetup| {
                validate_document(engine, engine.design(), request.document.as_ref())?;
                setup::set(engine, &request)
            }),
            "kiapi.backplane.sim.RunSimulation" => run(request, |client, request: sim::RunSimulation| {
                let started = std::time::Instant::now();
                let design = self.held(engine, connection, client);
                let loaded = open(engine, design, request.document.as_ref())?;
                run::start(design, &loaded, &request, started, engine.app_hosted())
            }),
            "kiapi.backplane.sim.GetSimulationResult" => run(request, |_, request: sim::GetSimulationResult| {
                validate_document(engine, engine.design(), request.document.as_ref())?;
                run::result(&request, engine.app_hosted())
            }),
            "kiapi.backplane.sim.StopSimulation" => run(request, |_, request: sim::StopSimulation| {
                validate_document(engine, engine.design(), request.document.as_ref())?;
                Ok(sim::StopSimulationResponse { stopping: runner::stop(request.run_id) })
            }),
            _ => return None,
        })
    }
}

fn open(engine: &Engine, design: &Design, document: Option<&ct::DocumentSpecifier>) -> Answer<LoadedSchematic> {
    validate_document(engine, design, document)?;
    loaded_schematic(design, engine.project.as_ref()).map_err(|error| bad_request(error.to_string()))
}

fn with<T>(loaded: &LoadedSchematic, answer: impl FnOnce(&Netlist) -> Answer<T>) -> Answer<T> {
    with_loaded(loaded, |netlist| Ok(answer(netlist))).map_err(bad_request)?
}

fn internal_error(message: impl Into<String>) -> ApiResponseStatus {
    ApiResponseStatus { status: INTERNAL_ERROR, error_message: message.into() }
}

fn one_line(text: &str) -> String {
    text.trim().replace('\r', "").replace('\n', "; ")
}

fn options_from_proto(asked: Option<&sim::Options>) -> u32 {
    let asked = asked.copied().unwrap_or_default();
    let flags = [
        (asked.adjust_include_paths, true, OPTION_ADJUST_INCLUDE_PATHS),
        (asked.adjust_passive_vals, true, OPTION_ADJUST_PASSIVE_VALS),
        (asked.save_all_voltages, true, OPTION_SAVE_ALL_VOLTAGES),
        (asked.save_all_currents, true, OPTION_SAVE_ALL_CURRENTS),
        (asked.save_all_dissipations, false, OPTION_SAVE_ALL_DISSIPATIONS),
        (asked.save_all_events, true, OPTION_SAVE_ALL_EVENTS),
        (asked.current_sheet_as_root, false, OPTION_CUR_SHEET_AS_ROOT),
    ];
    flags.into_iter().filter(|(asked, default, _)| asked.unwrap_or(*default)).fold(0, |options, (_, _, flag)| options | flag)
}

fn options_to_proto(options: u32) -> sim::Options {
    let has = |flag: u32| Some(options & flag != 0);
    sim::Options {
        adjust_include_paths: has(OPTION_ADJUST_INCLUDE_PATHS),
        adjust_passive_vals: has(OPTION_ADJUST_PASSIVE_VALS),
        save_all_voltages: has(OPTION_SAVE_ALL_VOLTAGES),
        save_all_currents: has(OPTION_SAVE_ALL_CURRENTS),
        save_all_dissipations: has(OPTION_SAVE_ALL_DISSIPATIONS),
        save_all_events: has(OPTION_SAVE_ALL_EVENTS),
        current_sheet_as_root: has(OPTION_CUR_SHEET_AS_ROOT),
    }
}

fn analysis_name(command: &str) -> String {
    type_to_name(command_to_sim_type(command), true).to_owned()
}

fn problem(kind: sim::ProblemKind, severity: sim::ProblemSeverity, message: impl Into<String>) -> sim::Problem {
    sim::Problem { kind: kind as i32, severity: severity as i32, message: message.into(), ..Default::default() }
}

fn reporter_problems(reporter: &Reporter) -> Vec<sim::Problem> {
    let lines = reporter.messages.iter().map(|(severity, text)| (severity, one_line(text))).filter(|(_, text)| !text.is_empty());
    lines
        .map(|(severity, text)| {
            let severity = match severity {
                Severity::Warning | Severity::Info | Severity::Action => sim::ProblemSeverity::PsWarning,
                _ => sim::ProblemSeverity::PsError,
            };
            problem(sim::ProblemKind::PkNetlist, severity, text)
        })
        .collect()
}

fn changes(directives: &[String], overrides: &[sim::Override], breaks: &[sim::Break]) -> Answer<RunChanges> {
    let mut changes = RunChanges { directives: directives.to_vec(), ..RunChanges::default() };
    for asked in overrides {
        if asked.reference.is_empty() {
            return Err(bad_request("an override needs a reference"));
        }
        changes.overrides.entry(asked.reference.clone()).or_default().push((asked.field.clone(), asked.value.clone()));
    }
    changes.breaks = breaks.iter().map(|asked| PinBreak::new(&asked.reference, &asked.pin, &asked.insert)).collect();
    Ok(changes)
}

fn broken_pins(run: &kelvin_engine::sch::netlist::spice_run::RunCircuit) -> Vec<sim::BrokenPin> {
    let pack = |pin: &kelvin_engine::sch::netlist::spice_run::BrokenPin| sim::BrokenPin {
        reference: pin.reference.clone(),
        pin: pin.pin.clone(),
        net_node: pin.net_node.clone(),
        pin_node: pin.pin_node.clone(),
        insert: pin.insert.clone(),
    };
    run.broken.iter().map(pack).collect()
}
