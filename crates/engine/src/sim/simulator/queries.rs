use crate::io_error::IoError;
use crate::core::FileArg;
use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::{ArgDef, ArgKind, Args, CommandError, Engine};
use crate::geom::V2;
use crate::sch::connectivity::items::{ItemType, test_segment_hit};
use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic_with};
use crate::sch::netlist::spice::{OPTION_ADJUST_INCLUDE_PATHS, OPTION_SAVE_ALL_VOLTAGES, SpiceExporter, Supplied, SuppliedAs};
use crate::sch::netlist::spice_run::net_node_name;
use crate::sch::netlist::with_loaded;
use crate::sim::generator::SpiceGenerator;

use super::diagnose::Problem;
use super::frame::{OpPoint, Simulation, failure_of, op_point_text, op_points, sort_signals, trace_data, vector_name_from_signal_name};
use super::measure::{RunExtras, measurement_text, parse_measurement};
use super::multi_run::{MultiRun, MultiRunTuner, new_multi_run_tuner, simulate_multi_run};
use crate::sim::spice_value::{SpiceValue, SpiceValueFormat};
use crate::sim::value;
use crate::settings::color4d::wx_colour_set;
use super::plot_tab::{PlotTrace, export_csv, set_trace_data, trace_id};
use super::ngspice::{CancelFlag, Live, Ngspice};
use super::workbook::{TabRun, Workbook, init_workbook};
use super::{SimType, text_run, trace, type_to_name};

pub(super) const DEFAULT_OPTIONS: &str = "2544";

pub const SIM_ARGS: [ArgDef; 3] = [
    ArgDef::new(
        "command",
        ArgKind::Text,
        "The simulation command, such as '.tran 1u 10m' or '.ac dec 10 1 1meg'. Empty: the simulation directives of the \
         schematic. An FFT command ('linearize v(out)\\nfft v(out)') runs on the schematic's .tran directive.",
    )
    .default("\"\""),
    ArgDef::new(
        "options",
        ArgKind::Integer,
        "The netlist options of NETLIST_EXPORTER_SPICE as bits: 0x10 adjust include paths, 0x40 save all voltages, 0x80 \
         save all currents, 0x100 save all dissipations, 0x400 schematic simulation command, 0x800 save all events.",
    )
    .default(DEFAULT_OPTIONS),
    ArgDef::new("timeout", ArgKind::Integer, "Seconds to wait for ngspice.").default("600"),
];

pub const RUN_ARGS: [ArgDef; 11] = [
    SIM_ARGS[0],
    SIM_ARGS[1],
    SIM_ARGS[2],
    ArgDef::new("signals", ArgKind::Texts, "Signals as sim.signals names them, such as [\"V(/out)\"]; each comes back in `traces` from the same run. Left out, traces is empty."),
    ArgDef::new("tuners", ArgKind::Texts, "Tuned values as REF=VALUE, such as R1=4.7k; the run applies them to the symbols as the simulator's tuner does. Left out, none."),
    ArgDef::new("multi_run", ArgKind::Texts, "Multi-run tuners as REF=MIN:MAX:STEPS, such as R1=1k:10k:5: the analysis runs for each combination of the steps, up to 12, and a trace holds one sweep for each run, with `run_labels` naming them. Left out, one run."),
    ArgDef::new("measurements", ArgKind::Texts, "Measurements as the simulator's Add Measurement writes them, such as 'RMS V(/out)' or 'MAX V(/out)'; the reply lists a value for each. Left out, none."),
    ArgDef::new("measurement_formats", ArgKind::Texts, "One value format for each entry of measurements, in the same order: the significant digits, then ~ and the unit for automatic scaling (3~V) or a scaled unit (4mV). Left out, or \"\" for an entry, 3 digits with automatic scaling."),
    ArgDef::new("user_signals", ArgKind::Texts, "User-defined signals as expressions, such as 'V(/out) / V(/in)'; list one in `signals` to get its trace. Left out, none."),
    ArgDef::new("fourier", ArgKind::Texts, "Fourier analyses as SIGNAL=FUNDAMENTAL, such as V(/out)=1k; ngspice prints each in the log of the reply. Left out, none."),
    ArgDef::new("ngspice", ArgKind::Text, "The ngspice shared library to load. Without it: the KELVIN_NGSPICE variable, the folders beside the application, the folder of KiCad, then the PATH.").file(FileArg::Reads),
];

pub const PROBE_ARGS: [ArgDef; 4] = [
    ArgDef::new("x", ArgKind::Integer, "The pointer position on the sheet, in sheet units of 100 nm.").required(),
    ArgDef::new("y", ArgKind::Integer, "The pointer position on the sheet, in sheet units of 100 nm.").required(),
    ArgDef::new("threshold", ArgKind::Integer, "The distance in sheet units within which a wire or pin is hit.").default("0"),
    ArgDef::new("document", ArgKind::Text, "The schematic file of the sheet that the position is on, such as power.kicad_sch; without it, the root sheet."),
];

pub const TUNER_ARGS: [ArgDef; 1] = [ArgDef::new("reference", ArgKind::Text, "The reference of the symbol to tune, such as R1.").required()];

pub const NGSPICE_ARGS: [ArgDef; 1] = [ArgDef::new("path", ArgKind::Text, "A path to try. Without it: the places that sim.run searches.").file(FileArg::Path)];

pub const TRACE_ARGS: [ArgDef; 4] = [
    SIM_ARGS[0],
    SIM_ARGS[1],
    SIM_ARGS[2],
    ArgDef::new("signal", ArgKind::Text, "A signal as sim.signals names it, such as 'V(/out)' or 'V(/out) (gain)'.").required(),
];

pub(super) fn loaded_schematic(engine: &Engine) -> Result<LoadedSchematic, CommandError> {
    let design = engine.design();
    let schematic = design.schematic.as_ref().ok_or_else(|| CommandError::Refused("the project has no schematic".to_string()))?;
    let root_file = schematic.screens[schematic.top_levels[0].screen].file.clone();
    load_schematic_with(&root_file, |_, _| Ok(schematic.clone())).map_err(|error| CommandError::Text(error.to_string()))
}

#[derive(Debug, Clone, Default)]
pub struct RunRequest {
    pub command: String,
    pub options: u32,
    pub timeout: u64,
    pub signals: Vec<String>,
    pub tuners: Vec<(String, f64)>,
    pub multi_run: Vec<(String, f64, f64, i32)>,
    pub measurements: Vec<String>,
    pub measurement_formats: Vec<String>,
    pub user_signals: Vec<String>,
    pub fourier: Vec<(String, String)>,
    pub ngspice: Option<String>,
    pub cancel: CancelFlag,
    pub live: Live<Value>,
}

impl RunRequest {
    fn live_simulation(&self) -> Live<Simulation> {
        let Some(show) = self.live.0.clone() else { return Live::default() };
        let request = RunRequest { live: Live::default(), ..self.clone() };
        Live(Some(std::sync::Arc::new(move |simulation: Simulation| {
            let reply = run_reply(&MultiRun { steps: Vec::new(), runs: vec![simulation] }, &request, true);
            show(reply);
        })))
    }
}

fn user_signal_map(request: &RunRequest) -> BTreeMap<i32, String> {
    request.user_signals.iter().enumerate().map(|(id, signal)| (id as i32, signal.clone())).collect()
}

pub fn simulation_input(engine: &Engine) -> Result<LoadedSchematic, CommandError> {
    loaded_schematic(engine)
}

fn run_simulation_of(loaded: &LoadedSchematic, request: &RunRequest) -> Result<MultiRun, CommandError> {
    let ngspice = Ngspice::locate_with(request.ngspice.as_deref()).map_err(|error| CommandError::Refused(error.into()))?;
    let timeout = Some(Duration::from_secs(request.timeout.max(1)));
    let extras = RunExtras { user_defined_signals: user_signal_map(request), measurements: request.measurements.clone(), fourier: request.fourier.clone(), tuners: request.tuners.clone(), cancel: request.cancel.clone(), live: request.live_simulation(), ..RunExtras::default() };
    let multi_run: Vec<MultiRunTuner> =
        request.multi_run.iter().map(|(reference, min, max, step_count)| MultiRunTuner { reference: reference.clone(), min: *min, max: *max, step_count: *step_count }).collect();
    with_loaded(loaded, |netlist| simulate_multi_run(netlist, &ngspice, &request.command, request.options, &extras, &multi_run, timeout)).map_err(CommandError::from)
}

fn signal_request(args: &Args) -> Result<RunRequest, CommandError> {
    let options = u32::try_from(args.int("options")).map_err(|_| CommandError::argument("options", "must be a positive 32-bit number".to_string()))?;
    Ok(RunRequest { command: args.text("command").to_owned(), options, timeout: args.int("timeout").max(1) as u64, ..RunRequest::default() })
}

fn op_point_json(point: &OpPoint) -> Value {
    let inner = |signal: &str| signal.get(2..signal.len() - 1).unwrap_or_default().to_owned();
    let key = match point.trace_type {
        trace::VOLTAGE | trace::CURRENT => inner(&point.signal),
        trace::POWER => format!("{}:power", inner(&point.signal)),
        _ => point.signal.clone(),
    };
    json!({ "signal": point.signal, "key": key, "vector": point.vector, "value": point.value, "text": op_point_text(point) })
}

fn csv_of(simulation: &Simulation, signals: &[String], user_signals: &BTreeMap<i32, String>) -> Option<String> {
    let mut traces: BTreeMap<String, PlotTrace> = BTreeMap::new();
    for signal in signals {
        let (vector, trace_type) = vector_name_from_signal_name(signal, simulation.sim_type, &simulation.command, user_signals);
        let data = set_trace_data(simulation.sim_type, trace_data(simulation, &vector, trace_type).ok()?);
        traces.insert(trace_id(&vector, data.trace_type), data);
    }
    export_csv(&simulation.results.get_x_axis(simulation.sim_type), &traces)
}

pub fn sim_probe(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let loaded = loaded_schematic(engine)?;
    let point = V2::new(args.int("x") as i32, args.int("y") as i32);
    let threshold = args.int("threshold") as i32;
    let screen = match args.opt_text("document") {
        Some(name) => loaded
            .schematic
            .screens
            .iter()
            .position(|screen| screen.file.file_name().is_some_and(|file| file.to_string_lossy() == name))
            .ok_or_else(|| CommandError::argument("document", format!("the schematic has no sheet file {name:?}")))?,
        None => loaded.schematic.top_levels[0].screen,
    };
    let found = with_loaded(&loaded, |netlist| {
        let items = &netlist.graph.table.items;
        let pin = items.iter().find(|item| item.screen == screen && item.ty == ItemType::Pin && item.position().x.abs_diff(point.x) as i32 <= threshold && item.position().y.abs_diff(point.y) as i32 <= threshold);
        if let Some(pin) = pin {
            let symbol = netlist.design.symbol(pin.screen, pin.index);
            let reference = netlist.design.symbol_ref(pin.screen, symbol, 0, false);
            let number = pin.pin.as_ref().and_then(|data| data.lib.as_ref()).map(|lib| lib.number.clone()).unwrap_or_default();
            let mut exporter = SpiceExporter::for_run(netlist);
            exporter.circuit_netlist(".op", 0);
            let signal = exporter.items().iter().find(|(item, _)| item.ref_name == reference).and_then(|(item, model)| {
                let names = SpiceGenerator::new(model).current_names(item);
                match names.len() {
                    0 => None,
                    1 => names.into_iter().next(),
                    _ => model.find_model_pin_index(&number).and_then(|index| names.into_iter().nth(index)),
                }
            });
            return Ok(json!({ "kind": "current", "signal": signal, "reference": reference }));
        }
        let wire = items.iter().position(|item| {
            item.screen == screen && matches!(item.ty, ItemType::Wire | ItemType::Junction) && test_segment_hit(point, item.start, item.end, threshold + item.pen_width / 2)
        });
        let net = wire.and_then(|id| netlist.graph.subgraph_for_item(id)).map(|sg| net_node_name(&netlist.graph.subgraph_net_name(sg)));
        let signal = net.filter(|net| net != "GND" && net != "0").map(|net| format!("V({net})"));
        Ok(json!({ "kind": "voltage", "signal": signal }))
    })?;
    Ok(found)
}

pub fn sim_tuner(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let loaded = loaded_schematic(engine)?;
    let reference = args.text("reference");
    with_loaded(&loaded, |netlist| {
        let tuner = new_multi_run_tuner(netlist, reference)?;
        let mut exporter = SpiceExporter::for_run(netlist);
        exporter.read_schematic_and_libraries();
        let value = exporter
            .items()
            .iter()
            .find(|(item, _)| item.ref_name == reference)
            .and_then(|(_, model)| model.get_tuner_param())
            .map_or(tuner.min, |param| SpiceValue::parse(&value::to_spice(&param.value)).to_double());
        Ok(json!({ "reference": reference, "value": value, "min": tuner.min, "max": tuner.max }))
    })
    .map_err(CommandError::from)
}

pub fn sim_ngspice(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let found = Ngspice::locate_with(args.opt_text("path"));
    Ok(json!({ "found": found.is_ok(), "path": found.as_ref().ok().map(|ngspice| ngspice.library().display().to_string()), "problem": found.err().map(String::from) }))
}

pub const WORKER_QUERIES: [&str; 3] = ["sim.run", "sim.signals", "sim.trace"];

pub fn worker_query(loaded: &LoadedSchematic, name: &str, args: &Value) -> Result<Value, CommandError> {
    let run: fn(&LoadedSchematic, &Args) -> Result<Value, CommandError> = match name {
        "sim.run" => |loaded, args| run_request(loaded, &run_request_of(args)?),
        "sim.signals" => |loaded, args| signals_of(loaded, &signal_request(args)?),
        "sim.trace" => |loaded, args| trace_of(loaded, &signal_request(args)?, args.text("signal")),
        _ => return Err(CommandError::UnknownCommand(name.to_string())),
    };
    let def = crate::core::find_query(name).ok_or_else(|| CommandError::UnknownCommand(name.to_string()))?;
    run(loaded, &Args::parse(def.args, args)?)
}

pub fn sim_run(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let request = run_request_of(args)?;
    run_request(&loaded_schematic(engine)?, &request)
}

fn run_request_of(args: &Args) -> Result<RunRequest, CommandError> {
    let mut tuners = Vec::new();
    for text in args.texts("tuners") {
        let (reference, value) = text.split_once('=').ok_or_else(|| CommandError::argument("tuners", format!("'{text}' is not REF=VALUE")))?;
        tuners.push((reference.trim().to_owned(), SpiceValue::parse(value.trim()).to_double()));
    }
    let mut multi_run = Vec::new();
    for text in args.texts("multi_run") {
        let bad = || CommandError::argument("multi_run", format!("'{text}' is not REF=MIN:MAX:STEPS"));
        let (reference, range) = text.split_once('=').ok_or_else(bad)?;
        let mut parts = range.split(':');
        let (Some(min), Some(max), Some(steps), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return Err(bad()) };
        let steps: i32 = steps.trim().parse().map_err(|_| bad())?;
        multi_run.push((reference.trim().to_owned(), SpiceValue::parse(min.trim()).to_double(), SpiceValue::parse(max.trim()).to_double(), steps));
    }
    let mut fourier = Vec::new();
    for text in args.texts("fourier") {
        let (signal, fundamental) = text.rsplit_once('=').ok_or_else(|| CommandError::argument("fourier", format!("'{text}' is not SIGNAL=FUNDAMENTAL")))?;
        fourier.push((signal.trim().to_owned(), fundamental.trim().to_owned()));
    }
    let options = u32::try_from(args.int("options")).map_err(|_| CommandError::argument("options", "must be a positive 32-bit number".to_string()))?;
    Ok(RunRequest {
        command: args.text("command").to_owned(),
        options,
        timeout: args.int("timeout").max(1) as u64,
        signals: args.texts("signals").to_vec(),
        tuners,
        multi_run,
        measurements: args.texts("measurements").to_vec(),
        measurement_formats: args.texts("measurement_formats").to_vec(),
        fourier,
        user_signals: args.texts("user_signals").to_vec(),
        ngspice: args.opt_text("ngspice").map(str::to_owned),
        cancel: CancelFlag::default(),
        live: Live::default(),
    })
}

pub fn run_request(loaded: &LoadedSchematic, request: &RunRequest) -> Result<Value, CommandError> {
    let multi = run_simulation_of(loaded, request)?;
    Ok(run_reply(&multi, request, false))
}

pub fn run_with_traces(loaded: &LoadedSchematic, mut request: RunRequest, default_count: usize) -> Result<(Value, Vec<String>), CommandError> {
    let multi = run_simulation_of(loaded, &request)?;
    if request.signals.is_empty() {
        let last = multi.last();
        request.signals = default_signals(&last.signals, last.sim_type, default_count);
    }
    Ok((run_reply(&multi, &request, false), request.signals))
}

fn default_rank(signal: &str) -> u8 {
    let net = signal.strip_prefix("V(").and_then(|rest| rest.split(')').next()).unwrap_or_default().to_lowercase();
    let name = net.rsplit('/').next().unwrap_or_default();
    if net.starts_with("net-") {
        3
    } else if name.contains("out") {
        0
    } else if name.starts_with("in") || name.starts_with("vin") || name.starts_with("sig") {
        1
    } else if name.starts_with(['+', '-']) || ["vcc", "vdd", "vee", "vss"].iter().any(|rail| name.starts_with(rail)) {
        4
    } else {
        2
    }
}

fn default_signals(offered: &[String], sim_type: SimType, count: usize) -> Vec<String> {
    let mut signals: Vec<&String> = offered.iter().filter(|signal| signal.starts_with("V(") || sim_type == SimType::Noise).collect();
    signals.sort_by_key(|signal| default_rank(signal));
    signals.into_iter().take(count).cloned().collect()
}

pub fn run_text(netlist: &str, folder: &std::path::Path, request: &RunRequest) -> Result<Value, CommandError> {
    let ngspice = Ngspice::locate_with(request.ngspice.as_deref()).map_err(|error| CommandError::Refused(error.into()))?;
    let extras = RunExtras { measurements: request.measurements.clone(), fourier: request.fourier.clone(), cancel: request.cancel.clone(), ..RunExtras::default() };
    let timeout = Some(Duration::from_secs(request.timeout.max(1)));
    let run = text_run::simulate(&ngspice, netlist, &request.command, &extras, folder, timeout).map_err(|error| CommandError::Refused(error.into()))?;
    Ok(run_reply(&MultiRun { steps: Vec::new(), runs: vec![run] }, request, false))
}

fn measurements_json(simulation: &Simulation, request: &RunRequest) -> Vec<Value> {
    request
        .measurements
        .iter()
        .enumerate()
        .filter(|(_, expr)| !expr.is_empty())
        .map(|(row, expr)| {
            let value = simulation.measurements.get(row).copied().flatten();
            let mut format = SpiceValueFormat::from_string(request.measurement_formats.get(row).map_or("", String::as_str));
            let units = parse_measurement(simulation.sim_type, expr).1;
            if let Some(units) = &units {
                format.update_units(units);
            }
            json!({ "row": row, "expr": expr, "units": units, "value": value, "format": format.to_format_string(), "text": measurement_text(value, &format) })
        })
        .collect()
}

fn run_reply(multi: &MultiRun, request: &RunRequest, live: bool) -> Value {
    let simulation = multi.last();
    let chosen = &request.signals;
    let user_signals = user_signal_map(request);
    let results = &simulation.results;
    let mut signals = simulation.signals.clone();
    sort_signals(&mut signals);
    let operating_points = if simulation.sim_type == SimType::Op { operating_points(simulation, false) } else { Vec::new() };
    let plot = results.plot(&results.current_plot);
    let mut problems: Vec<String> = Vec::new();
    let mut traces = Vec::new();
    for signal in chosen {
        match trace_json(multi, signal, &user_signals) {
            Ok(trace) => traces.push(trace),
            Err(error) => {
                let problem = error.to_string();
                if !problems.contains(&problem) {
                    problems.push(problem);
                }
            }
        }
    }
    json!({
        "traces": traces,
        "chosen": chosen,
        "csv": if live { None } else { csv_of(simulation, chosen, &user_signals) },
        "measurements": measurements_json(simulation, request),
        "problems": if live { Vec::new() } else { problems },
        "tuner_messages": simulation.tuner_messages,
        "command": simulation.command,
        "type": type_to_name(simulation.sim_type, true),
        "analysis": type_to_name(simulation.sim_type, false),
        "plot": results.current_plot,
        "plot_name": plot.map(|plot| plot.raw.plot_name.clone()),
        "points": plot.and_then(|plot| plot.raw.vectors.first()).map(|vector| vector.data.len()),
        "x_axis": results.get_x_axis(simulation.sim_type),
        "vectors": results.all_vectors(),
        "signals": signals,
        "operating_points": operating_points,
        "integrated_noise": simulation.integrated_noise.iter().map(|(vector, value)| json!({ "vector": vector, "value": value })).collect::<Vec<_>>(),
        "netlist": simulation.netlist,
        "log": results.log,
        "supplied_models": simulation.supplied.iter().map(supplied_json).collect::<Vec<_>>(),
        "warnings": simulation.warnings.iter().map(Problem::to_json).collect::<Vec<_>>(),
        "failure": simulation.failure.as_ref().map(Problem::to_json),
    })
}

fn supplied_json(supplied: &Supplied) -> Value {
    let kind = match supplied.supplied_as {
        SuppliedAs::Model => "model",
        SuppliedAs::KicadDefault => "default",
        SuppliedAs::Open => "open",
    };
    json!({ "reference": supplied.reference, "part": supplied.part, "about": supplied.about, "kind": kind })
}

fn operating_points(simulation: &Simulation, voltages_only: bool) -> Vec<Value> {
    if simulation.failure.is_some() {
        return Vec::new();
    }
    let floating: Vec<String> = simulation.warnings.iter().filter(|problem| problem.kind == "floating").flat_map(|problem| &problem.nets).map(|net| net_node_name(net).to_lowercase()).collect();
    op_points(&simulation.results)
        .iter()
        .filter(|point| point.value.is_finite())
        .filter(|point| if point.trace_type == trace::VOLTAGE { !floating.contains(&point.vector.to_lowercase()) } else { !voltages_only })
        .map(op_point_json)
        .collect()
}

pub fn wire_voltages(loaded: &LoadedSchematic, request: &RunRequest) -> Result<Value, CommandError> {
    let options = OPTION_ADJUST_INCLUDE_PATHS | OPTION_SAVE_ALL_VOLTAGES;
    let request = RunRequest { command: ".op".to_owned(), options, signals: Vec::new(), multi_run: Vec::new(), measurements: Vec::new(), fourier: Vec::new(), ..request.clone() };
    let multi = run_simulation_of(loaded, &request)?;
    let simulation = multi.last();
    let points = operating_points(simulation, true);
    Ok(json!({
        "operating_points": points,
        "supplied_models": simulation.supplied.iter().map(supplied_json).collect::<Vec<_>>(),
        "warnings": simulation.warnings.iter().map(Problem::to_json).collect::<Vec<_>>(),
        "failure": simulation.failure.as_ref().map(Problem::to_json),
        "log": simulation.results.log,
    }))
}

pub fn explain_failure(loaded: &LoadedSchematic, message: &str, command: &str) -> Option<Value> {
    with_loaded(loaded, |netlist| Ok(failure_of(netlist, message, command))).ok().flatten().map(|problem| problem.to_json())
}

pub fn sim_signals(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let request = signal_request(args)?;
    signals_of(&loaded_schematic(engine)?, &request)
}

fn signals_of(loaded: &LoadedSchematic, request: &RunRequest) -> Result<Value, CommandError> {
    let multi = run_simulation_of(loaded, request)?;
    let simulation = multi.last();
    let mut signals = simulation.signals.clone();
    sort_signals(&mut signals);
    Ok(json!({ "command": simulation.command, "type": type_to_name(simulation.sim_type, true), "signals": signals }))
}

pub const WORKBOOK_ARGS: [ArgDef; 3] = [
    ArgDef::new("file", ArgKind::Text, "A workbook (.wbk) file to load. Left out, the workbook that the project names; without one, or when it is missing, one analysis from the schematic's simulation directives.").file(FileArg::Path),
    ArgDef::new("run", ArgKind::Bool, "Run every analysis. Left out, false.").default("false"),
    SIM_ARGS[2],
];

pub const WORKBOOK_TEXT_ARGS: [ArgDef; 3] = [
    ArgDef::new(
        "tabs",
        ArgKind::Json,
        "A list of {command, signals, colors, cursors, measurements}: the analysis tabs of the workbook, each with its simulation command, the signals it plots, as sim.signals names them, the colors of those traces (#rrggbb, one for each signal, null keeps the color that KiCad gives), the cursors, cursor 1 and cursor 2 first (null for a cursor that is not set; a number is an x position on every trace, {x, signal} puts the cursor on that one signal), and its measurements as {expr, format}: the expression as Add Measurement writes it and its value format. Each member may be left out, for example [{\"command\":\".tran 1u 10m\",\"signals\":[\"V(/out)\"]}].",
    )
    .required(),
    ArgDef::new("user_signals", ArgKind::Texts, "The user-defined signals of the workbook, as expressions such as V(/out) / V(/in). Left out, none."),
    ArgDef::new("cursor_formats", ArgKind::Json, "A list of {x, y} value formats, one for each cursor slot in the order cursor 1, cursor 2, the difference, then cursor 3 onwards. A format is the significant digits and the range, such as [{\"x\":\"3~s\",\"y\":\"3~V\"}]. A slot or member left out keeps the default."),
];

pub fn sim_workbook_text(_engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let tabs = args.json("tabs").as_array().ok_or_else(|| CommandError::argument("tabs", "a list of tabs is expected".to_string()))?;
    let mut workbook = Workbook::default();
    let user_signals: BTreeMap<i32, String> = args.texts("user_signals").iter().enumerate().map(|(id, signal)| (id as i32, signal.clone())).collect();
    workbook.user_defined_signals = user_signals.clone();
    let cursor_count = tabs.iter().map(|tab| tab["cursors"].as_array().map_or(0, Vec::len)).max().unwrap_or(0).max(2) as i32;
    while workbook.custom_cursors_cnt <= cursor_count {
        workbook.create_new_cursor();
    }
    for (slot, formats) in args.opt_json("cursor_formats").and_then(Value::as_array).into_iter().flatten().enumerate() {
        if let Some(target) = workbook.cursor_formats.get_mut(slot) {
            for (axis, key) in ["x", "y"].into_iter().enumerate() {
                if let Some(format) = formats[key].as_str() {
                    target[axis] = SpiceValueFormat::from_string(format);
                }
            }
        }
    }
    for tab in tabs {
        let command = tab["command"].as_str().unwrap_or_default();
        let signals = tab["signals"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let colors = tab["colors"].as_array();
        let new = workbook.new_sim_tab(command);
        let sim_type = new.sim_type();
        let cursors: Vec<(i64, f64, Option<String>)> = tab["cursors"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(at, cursor)| {
                let (x, signal) = if cursor.is_object() { (cursor["x"].as_f64()?, cursor["signal"].as_str().map(str::to_owned)) } else { (cursor.as_f64()?, None) };
                Some((at as i64 + 1, x, signal))
            })
            .collect();
        if let Some(plot) = new.plot.as_mut() {
            for (at, signal) in signals.enumerate() {
                let (vector, trace_type) = vector_name_from_signal_name(signal, sim_type, command, &user_signals);
                plot.get_or_add_trace(sim_type, command, &vector, trace_type);
                let colour = colors.and_then(|colors| colors.get(at)).and_then(Value::as_str).and_then(wx_colour_set);
                let id = trace_id(&vector, trace_type);
                if let Some(colour) = colour.filter(|_| plot.traces.contains_key(&id)) {
                    plot.set_trace_color(&id, colour);
                }
            }
            for (number, x, signal) in &cursors {
                match signal {
                    Some(signal) => {
                        let (vector, trace_type) = vector_name_from_signal_name(signal, sim_type, command, &user_signals);
                        if let Some(trace) = plot.traces.get_mut(&trace_id(&vector, trace_type)) {
                            trace.cursors.insert(*number, *x);
                        }
                    }
                    None => plot.traces.values_mut().for_each(|trace| {
                        trace.cursors.insert(*number, *x);
                    }),
                }
            }
            if let Some(setup) = tab.get("plot_setup") {
                plot.dotted_secondary = setup["dotted"].as_bool().unwrap_or(false);
                plot.grid_shown = setup["grid"].as_bool().unwrap_or(true);
                plot.legend_shown = setup["legend"].as_bool().unwrap_or(false);
                for (side, value) in [("top", &mut plot.margins.top), ("right", &mut plot.margins.right), ("bottom", &mut plot.margins.bottom), ("left", &mut plot.margins.left)] {
                    if let Some(margin) = setup["margins"][side].as_i64() {
                        *value = margin;
                    }
                }
                for (axis, scale) in setup["fixed"].as_array().into_iter().flatten().enumerate().take(plot.y_scales.len()) {
                    if let (Some(min), Some(max)) = (scale[0].as_f64(), scale[1].as_f64()) {
                        plot.set_y_scale(axis, (min, max));
                    }
                }
            }
            plot.measurements.extend(tab["measurements"].as_array().into_iter().flatten().filter_map(|m| Some((m["expr"].as_str()?.to_owned(), m["format"].as_str().unwrap_or_default().to_owned()))));
        }
    }
    Ok(json!({ "workbook": workbook.save() }))
}

fn tab_json(workbook: &Workbook, index: usize, run: Option<&TabRun>) -> Value {
    let tab = &workbook.tabs[index];
    let mut tab_js = json!({
        "tab": index + 1,
        "analysis": type_to_name(tab.sim_type(), true),
        "command": tab.sim_command,
        "options": tab.sim_options,
    });
    if let Some(plot) = &tab.plot {
        let traces: Vec<Value> = plot
            .traces
            .iter()
            .map(|(id, trace)| {
                let mut trace_js = json!({ "signal": trace.display_name(), "vector": trace.name, "trace_type": trace.trace_type });
                if let Some(data) = run.and_then(|run| run.traces.get(id)) {
                    trace_js["x"] = json!(data.x);
                    trace_js["y"] = json!(data.y);
                }
                trace_js
            })
            .collect();
        let measurements: Vec<Value> = plot
            .measurements
            .iter()
            .enumerate()
            .map(|(row, (expr, format))| {
                let mut measurement = json!({ "expr": expr, "format": format });
                if let Some(value) = run.and_then(|run| run.measurements.get(row)) {
                    measurement["value"] = json!(value);
                }
                measurement
            })
            .collect();
        let saved = |number: i64| plot.traces.values().find_map(|trace| trace.cursors.get(&number).copied());
        tab_js["saved_cursors"] = json!((1..i64::from(workbook.custom_cursors_cnt.max(3))).map(saved).collect::<Vec<_>>());
        let saved_signal = |number: i64| plot.traces.values().find(|trace| trace.cursors.contains_key(&number)).map(|trace| trace.display_name());
        tab_js["saved_cursor_signals"] = json!((1..i64::from(workbook.custom_cursors_cnt.max(3))).map(saved_signal).collect::<Vec<_>>());
        tab_js["traces"] = json!(traces);
        tab_js["measurements"] = json!(measurements);
        tab_js["plot_setup"] = json!({
            "dotted": plot.dotted_secondary,
            "grid": plot.grid_shown,
            "legend": plot.legend_shown,
            "margins": { "top": plot.margins.top, "right": plot.margins.right, "bottom": plot.margins.bottom, "left": plot.margins.left },
            "fixed": plot.y_scales.iter().map(|scale| scale.map(|(min, max)| json!([min, max]))).collect::<Vec<_>>(),
        });
    }
    if let Some(run) = run {
        tab_js["x_axis"] = json!(run.simulation.results.get_x_axis(run.simulation.sim_type));
        tab_js["cursors"] = json!(run.cursors.iter().map(|c| json!({ "cursor": c.name, "signal": c.signal, "x": c.x, "y": c.y })).collect::<Vec<_>>());
        tab_js["log"] = json!(run.simulation.results.log);
    }
    tab_js
}

pub fn sim_workbook(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let loaded = loaded_schematic(engine)?;
    let timeout = Some(Duration::from_secs(args.int("timeout").max(1) as u64));
    let run = args.bool("run");
    let ngspice = if run { Some(Ngspice::locate().map_err(|error| CommandError::Refused(error.into()))?) } else { None };
    with_loaded(&loaded, |netlist| {
        let (mut workbook, message) = match args.opt_text("file") {
            Some(file) => {
                let contents = std::fs::read_to_string(file).map_err(|error| IoError::new(format!("Failed to read {file}: {error}")))?;
                let mut workbook = Workbook::default();
                workbook.load(&contents)?;
                (workbook, None)
            }
            None => init_workbook(netlist),
        };
        let mut tabs = Vec::new();
        for index in 0..workbook.tabs.len() {
            let tab_run = match &ngspice {
                Some(ngspice) => Some(workbook.run_tab(netlist, ngspice, index, &[], &[], &[], timeout)?),
                None => None,
            };
            tabs.push(tab_json(&workbook, index, tab_run.as_ref()));
        }
        Ok(json!({
            "message": message,
            "tabs": tabs,
            "user_defined_signals": workbook.user_defined_signals.values().collect::<Vec<_>>(),
            "cursor_formats": workbook.cursor_formats.iter().map(|[x, y]| json!({ "x": x.to_format_string(), "y": y.to_format_string() })).collect::<Vec<_>>(),
            "workbook": workbook.save(),
        }))
    })
    .map_err(|error| CommandError::Text(error.into()))
}

fn trace_json(multi: &MultiRun, signal: &str, user_signals: &BTreeMap<i32, String>) -> Result<Value, CommandError> {
    let simulation = multi.last();
    let (vector, trace_type) = vector_name_from_signal_name(signal, simulation.sim_type, &simulation.command, user_signals);
    let (data, run_labels) = multi.combined(&vector, trace_type).map_err(|error| CommandError::Refused(error.into()))?;
    let y_unit = match data.trace_type & trace::Y_AXIS_MASK {
        t if t & trace::AC_PHASE != 0 => "rad",
        t if t & trace::VOLTAGE != 0 => "V",
        t if t & trace::CURRENT != 0 => "A",
        t if t & trace::POWER != 0 => "W",
        _ => "",
    };
    Ok(json!({
        "command": simulation.command,
        "type": type_to_name(simulation.sim_type, true),
        "signal": signal,
        "vector": data.vector,
        "x_axis": simulation.results.get_x_axis(simulation.sim_type),
        "y_unit": y_unit,
        "sweeps": data.sweep_count,
        "sweep_size": (data.sweep_size != usize::MAX).then_some(data.sweep_size),
        "run_labels": run_labels,
        "x": data.x,
        "y": data.y,
    }))
}

pub fn sim_trace(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let request = signal_request(args)?;
    trace_of(&loaded_schematic(engine)?, &request, args.text("signal"))
}

fn trace_of(loaded: &LoadedSchematic, request: &RunRequest, signal: &str) -> Result<Value, CommandError> {
    let last = run_simulation_of(loaded, request)?.last().clone();
    trace_json(&MultiRun { steps: Vec::new(), runs: vec![last] }, signal, &BTreeMap::new())
}
