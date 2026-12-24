// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch_sim.cpp (workbookPath, readWorkbook,
// tabCommand, tabCommands, compatibilityName, traceTypeOf, packSetup, SavedCommand, handleSetSimulationSetup).

use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::core::sync::loaded_schematic;
use kelvin_engine::project::json as nlohmann;
use kelvin_engine::sch::netlist::Netlist;
use kelvin_engine::sch::netlist::spice::{
    OPTION_ADJUST_INCLUDE_PATHS, OPTION_ADJUST_PASSIVE_VALS, OPTION_SAVE_ALL_CURRENTS, OPTION_SAVE_ALL_DISSIPATIONS, OPTION_SAVE_ALL_EVENTS,
    OPTION_SAVE_ALL_VOLTAGES, SpiceExporter,
};
use kelvin_engine::sim::simulator::circuit_model::{command_to_sim_type, is_sim_command, sch_text_sim_command};
use kelvin_engine::sim::simulator::{SimType, trace};
use serde_json::{Value, json};

use super::{Answer, analysis_name, internal_error, options_from_proto, options_to_proto, with};
use crate::kiapi::backplane::sim;
use crate::server::bad_request;

const WORKBOOK: &str = "schematic.ngspice.workbook_filename";
const MODE: &str = "schematic.ngspice.model_mode";
const COMPATIBILITY: [&str; 6] = ["user", "ngspice", "pspice", "ltspice", "ltpspice", "hspice"];

struct Stored {
    name: String,
    path: Option<PathBuf>,
    mode: usize,
}

fn stored(netlist: &Netlist) -> Stored {
    let loaded = netlist.loaded;
    let Some(project) = &loaded.project else { return Stored { name: String::new(), path: None, mode: 0 } };
    let name = project.get(WORKBOOK).and_then(Value::as_str).unwrap_or_default().to_owned();
    let file = if name.is_empty() { format!("{}.wbk", loaded.schematic.project_name) } else { name.clone() };
    let mode = project.get(MODE).and_then(Value::as_u64).and_then(|mode| usize::try_from(mode).ok()).filter(|mode| *mode < COMPATIBILITY.len());
    Stored { name, path: Some(loaded.project_dir.join(file)), mode: mode.unwrap_or(4) }
}

pub(super) fn has_workbook(netlist: &Netlist) -> bool {
    !stored(netlist).name.is_empty()
}

fn read_workbook(path: Option<&Path>) -> Option<Value> {
    nlohmann::parse(&std::fs::read_to_string(path?).ok()?).ok().filter(Value::is_object)
}

fn list<'v>(value: &'v Value, key: &str) -> impl Iterator<Item = &'v Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn tab_command(tab: &Value) -> (String, u32) {
    let mut options = OPTION_ADJUST_PASSIVE_VALS | OPTION_SAVE_ALL_EVENTS;
    let mut command = String::new();
    for line in list(tab, "commands").filter_map(Value::as_str) {
        match line {
            ".kicad adjustpaths" => options |= OPTION_ADJUST_INCLUDE_PATHS,
            ".save all" => options |= OPTION_SAVE_ALL_VOLTAGES,
            ".probe alli" => options |= OPTION_SAVE_ALL_CURRENTS,
            ".probe allp" => options |= OPTION_SAVE_ALL_DISSIPATIONS,
            ".kicad esavenone" => options &= !OPTION_SAVE_ALL_EVENTS,
            line => command.push_str(line.trim_end()),
        }
    }
    (command, options)
}

fn tab_commands(command: &str, options: u32) -> Value {
    let lines = [
        (OPTION_ADJUST_INCLUDE_PATHS, ".kicad adjustpaths"),
        (OPTION_SAVE_ALL_VOLTAGES, ".save all"),
        (OPTION_SAVE_ALL_CURRENTS, ".probe alli"),
        (OPTION_SAVE_ALL_DISSIPATIONS, ".probe allp"),
    ];
    let asked = lines.into_iter().filter(|(flag, _)| options & flag != 0).map(|(_, line)| line);
    let events = (options & OPTION_SAVE_ALL_EVENTS == 0).then_some(".kicad esavenone");
    std::iter::once(command).chain(asked).chain(events).collect()
}

fn trace_type(signal: &str, command: &str) -> u32 {
    let upper = signal.to_uppercase();
    let kind = match () {
        () if upper.starts_with('I') && upper.contains('(') => trace::CURRENT,
        () if upper.starts_with("P(") => trace::POWER,
        () => trace::VOLTAGE,
    };
    match command_to_sim_type(command) {
        SimType::Tran => kind | trace::TIME,
        SimType::Dc => kind | trace::SWEEP,
        SimType::Ac => trace::AC_GAIN | trace::LIN_FREQUENCY,
        SimType::Noise | SimType::Sp | SimType::Fft => kind | trace::LIN_FREQUENCY,
        _ => kind,
    }
}

fn sheet_command(exporter: &mut SpiceExporter) -> String {
    sch_text_sim_command(exporter).trim().to_owned()
}

pub(super) fn saved_command(netlist: &Netlist) -> (String, Option<u32>) {
    let workbook = read_workbook(stored(netlist).path.as_deref()).unwrap_or_default();
    let saved = list(&workbook, "tabs").map(tab_command).find(|(command, _)| !command.is_empty());
    match saved {
        Some((command, options)) => (command, Some(options)),
        None => (sheet_command(&mut SpiceExporter::new(netlist, false)), None),
    }
}

fn pack_tab(tab: &Value) -> sim::Analysis {
    let (command, options) = tab_command(tab);
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    sim::Analysis {
        analysis: analysis_name(&command),
        command,
        options: Some(options_to_proto(options)),
        signals: list(tab, "traces").filter_map(|trace| text(trace, "signal")).collect(),
        measurements: list(tab, "measurements")
            .map(|measurement| sim::Measurement { expr: text(measurement, "expr").unwrap_or_default(), format: text(measurement, "format").unwrap_or_default() })
            .collect(),
    }
}

pub(super) fn pack(netlist: &Netlist) -> sim::Setup {
    let stored = stored(netlist);
    let workbook = read_workbook(stored.path.as_deref()).unwrap_or_default();
    let mut exporter = SpiceExporter::new(netlist, false);
    let schematic_command = sheet_command(&mut exporter);
    sim::Setup {
        tabs: list(&workbook, "tabs").map(pack_tab).collect(),
        user_defined_signals: list(&workbook, "user_defined_signals").filter_map(Value::as_str).map(str::to_owned).collect(),
        workbook: stored.name,
        workbook_path: stored.path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(),
        schematic_command,
        schematic_directives: exporter.directives().iter().filter(|line| !is_sim_command(line)).cloned().collect(),
        compatibility: netlist.loaded.project.as_ref().map(|_| COMPATIBILITY[stored.mode].to_owned()).unwrap_or_default(),
        tuners: Vec::new(),
    }
}

fn write_tab(tab: &mut Value, command: &str, request: &sim::SetSimulationSetup) {
    tab["analysis"] = json!(analysis_name(command));
    tab["commands"] = tab_commands(command, options_from_proto(request.options.as_ref()));
    let kept = |signal: &String| list(tab, "traces").filter(|trace| trace["signal"] == json!(signal)).last().cloned();
    let traces: Value = request.signals.iter().map(|signal| kept(signal).unwrap_or_else(|| json!({ "trace_type": trace_type(signal, command), "signal": signal }))).collect();
    if !request.signals.is_empty() || tab.get("traces").is_none() {
        tab["traces"] = traces;
    }
    if !request.measurements.is_empty() || tab.get("measurements").is_none() {
        tab["measurements"] = request.measurements.iter().map(|measurement| json!({ "expr": measurement.expr, "format": measurement.format })).collect();
    }
}

fn edit_tabs(tabs: &mut Vec<Value>, command: &str, request: &sim::SetSimulationSetup) -> Answer<i32> {
    let count = tabs.len();
    let asked = request.tab.map(|tab| usize::try_from(tab).unwrap_or(usize::MAX));
    if request.remove {
        let index = asked.filter(|index| *index < count).ok_or_else(|| bad_request("remove needs an existing tab"))?;
        tabs.remove(index);
        return Ok(index as i32);
    }
    if command.is_empty() {
        return Ok(-1);
    }
    let index = match asked {
        Some(index) if index > count => return Err(bad_request(format!("tab {} is out of range (0..{count})", request.tab()))),
        Some(index) => index,
        None => tabs.iter().position(|tab| command_to_sim_type(&tab_command(tab).0) == command_to_sim_type(command)).unwrap_or(count),
    };
    if index == count {
        tabs.push(json!({}));
    }
    write_tab(&mut tabs[index], command, request);
    Ok(index as i32)
}

pub(super) fn set(engine: &mut Engine, request: &sim::SetSimulationSetup) -> Answer<sim::SetupResponse> {
    let command = request.command.trim();
    if !request.remove && command.is_empty() && request.compatibility.is_none() {
        return Err(bad_request("no command given"));
    }
    if !command.is_empty() && !is_sim_command(command) {
        return Err(bad_request(format!("'{}' is not an analysis command (.op, .tran, .ac, .dc, .noise, .pz, .tf, .sp, fft)", request.command)));
    }
    let load = |engine: &Engine| loaded_schematic(engine.design(), engine.project.as_ref()).map_err(|error| bad_request(error.to_string()));
    let loaded = load(engine)?;
    let stored = with(&loaded, |netlist| Ok(stored(netlist)))?;
    let path = stored.path.ok_or_else(|| bad_request("the schematic has no project to keep a workbook with"))?;
    let mode = match &request.compatibility {
        Some(name) => COMPATIBILITY.iter().position(|known| known == name).ok_or_else(|| {
            bad_request(format!("unknown compatibility '{name}' (user, ngspice, pspice, ltspice, ltpspice, hspice)"))
        })?,
        None => stored.mode,
    };
    let mut workbook = read_workbook(Some(&path)).unwrap_or_else(|| json!({ "version": 8, "tabs": [], "user_defined_signals": [], "custom_cursors": 2 }));
    if !workbook["tabs"].is_array() {
        workbook["tabs"] = json!([]);
    }
    let before = workbook.clone();
    let tab = edit_tabs(workbook["tabs"].as_array_mut().expect("made an array above"), command, request)?;
    let changed = workbook != before || mode != stored.mode || stored.name.is_empty();
    if changed {
        std::fs::write(&path, nlohmann::dump(&workbook))
            .map_err(|_| internal_error(format!("could not write the workbook {}", path.display())))?;
        let name = path.strip_prefix(&loaded.project_dir).unwrap_or(&path).to_string_lossy().into_owned();
        engine.save_simulation_settings(&name, mode).map_err(|error| internal_error(error.to_string()))?;
    }
    let setup = with(&load(engine)?, |netlist| Ok(pack(netlist)))?;
    Ok(sim::SetupResponse { setup: Some(setup), tab, changed })
}
