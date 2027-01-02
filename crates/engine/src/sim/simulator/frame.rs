// Port of KiCad 10.0.8 eeschema/sim/simulator_frame.cpp (LoadSimulator, StartSimulation) and
// eeschema/sim/simulator_frame_ui.cpp (rebuildSignalsList, sortSignals, vectorNameFromSignalName, updateTrace,
// getXAxisType, getNoiseSource, and the reports of OnSimRefresh), without the window.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::io_error::IoError;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::netlist::Netlist;
use crate::sch::netlist::spice::{
    OPTION_SAVE_ALL_CURRENTS, OPTION_SAVE_ALL_DISSIPATIONS, OPTION_SAVE_ALL_EVENTS, OPTION_SAVE_ALL_VOLTAGES, SpiceExporter, Supplied,
};
use crate::sch::netlist::spice_run::net_node_name;
use crate::sch::std_sort;
use crate::sim::generator::SpiceGenerator;
use crate::sim::spice_value::SpiceValue;
use crate::sim::value;

use super::circuit_model::{command_to_sim_type, parse_dc_command, parse_noise_command, sch_text_sim_command, vector_to_signal};
use super::diagnose::{Circuit, Problem};
use super::measure::{
    RunExtras, fourier_command, measure_commands, measurement_result_name, parse_measurement, tuner_commands, user_signal_commands,
};
use super::ngspice::{CompatibilityMode, Live, Ngspice, Session, SimResults};
use super::press::command_for_sources;
use super::{SimType, is_plottable, trace};

#[derive(Debug, Clone, PartialEq)]
pub struct Simulation {
    pub command: String,
    pub sim_type: SimType,
    pub options: u32,
    pub netlist: String,
    pub signals: Vec<String>,
    pub results: SimResults,
    pub integrated_noise: Vec<(String, f64)>,
    pub measurements: Vec<Option<f64>>,
    pub tuner_messages: Vec<String>,
    pub supplied: Vec<Supplied>,
    pub warnings: Vec<Problem>,
    pub failure: Option<Problem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub vector: String,
    pub trace_type: u32,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub sweep_count: usize,
    pub sweep_size: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpPoint {
    pub vector: String,
    pub signal: String,
    pub trace_type: u32,
    pub value: f64,
}

pub fn project_compatibility_mode(netlist: &Netlist) -> CompatibilityMode {
    netlist
        .loaded
        .project
        .as_ref()
        .and_then(|project| project.get("schematic.ngspice.model_mode"))
        .and_then(|value| value.as_i64())
        .and_then(CompatibilityMode::from_setting)
        .unwrap_or(CompatibilityMode::LtPspice)
}

pub fn simulate(
    netlist: &Netlist,
    ngspice: &Ngspice,
    command: &str,
    options: u32,
    extras: &RunExtras,
    timeout: Option<Duration>,
) -> Result<Simulation, IoError> {
    let mut exporter = SpiceExporter::for_run(netlist);
    let sch_command = sch_text_sim_command(&mut exporter);
    let command = if !command.trim().is_empty() {
        command.to_string()
    } else if !sch_command.is_empty() {
        sch_command.clone()
    } else {
        exporter.read_schematic_and_libraries();
        refuse_export_errors(&exporter)?;
        command_for_sources(&exporter)?
    };
    let sim_type = command_to_sim_type(&command);
    let (circuit_command, after_run) = if sim_type == SimType::Fft {
        if command_to_sim_type(&sch_command) != SimType::Tran {
            return Err(IoError::new("You must run a TRAN simulation first; its results will be used for the fast Fourier transform."));
        }
        (sch_command, command.split('\n').map(str::to_string).collect())
    } else {
        (command.clone(), Vec::new())
    };
    let text = exporter.circuit_netlist(&circuit_command, options);
    refuse_export_errors(&exporter)?;
    let mut after_load = Vec::new();
    if options & OPTION_SAVE_ALL_EVENTS == 0 {
        after_load = vec!["echo Command: esave none".to_string(), "esave none".to_string()];
    }
    let (tuner_commands, tuner_messages) = tuner_commands(&exporter, &extras.tuners);
    after_load.extend(tuner_commands);
    let mut after_run = after_run;
    after_run.extend(user_signal_commands(&extras.user_defined_signals, &net_names(&exporter, sim_type, options)));
    let measured = is_plottable(sim_type) && extras.measurements.iter().any(|text| !text.is_empty());
    if measured {
        if sim_type == SimType::Noise {
            after_run.push("setplot previous".to_string());
        }
        for (row, text) in extras.measurements.iter().enumerate().filter(|(_, text)| !text.is_empty()) {
            after_run.extend(measure_commands(sim_type, row, &parse_measurement(sim_type, text).0));
        }
        if sim_type == SimType::Noise {
            after_run.push("setplot next".to_string());
        }
    }
    after_run.extend(extras.fourier.iter().map(|(signal, fundamental)| fourier_command(signal, fundamental)));
    let signals = signals(&exporter, sim_type, options);
    let live = Live(extras.live.0.clone().map(|show| {
        let partial = Simulation {
            command: command.clone(),
            sim_type,
            options,
            netlist: text.clone(),
            signals: signals.clone(),
            results: SimResults { log: String::new(), plots: Vec::new(), current_plot: String::new() },
            integrated_noise: Vec::new(),
            measurements: vec![None; extras.measurements.len()],
            tuner_messages: tuner_messages.clone(),
            supplied: exporter.supplied().to_vec(),
            warnings: Vec::new(),
            failure: None,
        };
        std::sync::Arc::new(move |results: SimResults| show(Simulation { results, ..partial.clone() })) as std::sync::Arc<dyn Fn(SimResults) + Send + Sync>
    }));
    let session = Session {
        before: project_compatibility_mode(netlist).setting_commands(),
        netlist: text.clone(),
        after_load,
        after_run,
        input_dir: Some(netlist.loaded.project_dir.clone()),
        timeout,
        live,
    };
    let mut results = ngspice.run_with(&session, extras.cancel.0.as_deref())?;
    let mut integrated_noise = Vec::new();
    if sim_type == SimType::Noise {
        for vector in results.all_vectors() {
            let value = results.get_real_vector(&vector, Some(1)).first().copied().unwrap_or(f64::NAN);
            integrated_noise.push((vector, value));
        }
        if let Some(number) = results.current_plot.strip_prefix("noise").and_then(|n| n.parse::<i64>().ok()) {
            results.current_plot = format!("noise{}", number - 1);
        }
    }
    let measurements = extras
        .measurements
        .iter()
        .enumerate()
        .map(|(row, text)| {
            let result = results.get_gain_vector(&measurement_result_name(row), None).first().copied();
            result.filter(|_| measured && !text.is_empty())
        })
        .collect();
    let circuit = Circuit::new(&exporter);
    let singular = results.log.to_ascii_lowercase().contains("singular matrix");
    let failure = if !has_values(&results) {
        circuit.failure(None, &results.log, &command)
    } else if singular {
        circuit.no_ground()
    } else {
        None
    };
    let mut warnings = if failure.is_some() { Vec::new() } else { circuit.warnings() };
    let failure = failure.or_else(|| {
        if sim_type == SimType::Op && singular {
            let index = warnings.iter().position(|problem| problem.kind == "floating")?;
            Some(warnings.remove(index))
        } else {
            None
        }
    });
    let supplied = exporter.supplied().to_vec();
    Ok(Simulation { command, sim_type, options, netlist: text, signals, results, integrated_noise, measurements, tuner_messages, supplied, warnings, failure })
}

fn refuse_export_errors(exporter: &SpiceExporter) -> Result<(), IoError> {
    if exporter.reporter.has_error() { Err(IoError::new(format!("Errors during netlist generation.\n{}", exporter.reporter.text()))) } else { Ok(()) }
}

fn has_values(results: &SimResults) -> bool {
    results.current_plot != "const" && results.plot(&results.current_plot).is_some_and(|plot| plot.raw.vectors.iter().any(|vector| !vector.data.is_empty()))
}

pub fn failure_of(netlist: &Netlist, message: &str, command: &str) -> Option<Problem> {
    let mut exporter = SpiceExporter::for_run(netlist);
    exporter.read_schematic_and_libraries();
    Circuit::new(&exporter).failure(Some(message), "", command)
}

fn net_names(exporter: &SpiceExporter, sim_type: SimType, options: u32) -> Vec<String> {
    let sim_type = if sim_type == SimType::Unknown { SimType::Tran } else { sim_type };
    if options & OPTION_SAVE_ALL_VOLTAGES == 0 || !matches!(sim_type, SimType::Tran | SimType::Dc | SimType::Ac | SimType::Fft) {
        return Vec::new();
    }
    let unconnected = "unconnected-(".replace('(', "_");
    exporter
        .nets()
        .iter()
        .map(|net| net_node_name(net))
        .filter(|net_name| net_name != "GND" && net_name != "0" && !net_name.starts_with(&unconnected))
        .collect()
}

pub fn sort_signals(signals: &mut [String]) {
    std_sort::sort_by(signals, |lhs, rhs| {
        let (l, r) = (lhs.to_uppercase().starts_with('V'), rhs.to_uppercase().starts_with('V'));
        if l != r {
            return l;
        }
        str_num_cmp_ignore_case(lhs, rhs).is_lt()
    });
}

pub fn signals(exporter: &SpiceExporter, sim_type: SimType, options: u32) -> Vec<String> {
    let sim_type = if sim_type == SimType::Unknown { SimType::Tran } else { sim_type };
    let mut signals = Vec::new();
    let mut add_signal = |name: String| match sim_type {
        SimType::Ac => {
            signals.push(format!("{name} (gain)"));
            signals.push(format!("{name} (phase)"));
        }
        SimType::Sp => {
            signals.push(format!("{name} (amplitude)"));
            signals.push(format!("{name} (phase)"));
        }
        _ => signals.push(name),
    };
    for net_name in net_names(exporter, sim_type, options) {
        add_signal(format!("V({net_name})"));
    }
    if options & OPTION_SAVE_ALL_CURRENTS != 0 && matches!(sim_type, SimType::Tran | SimType::Dc | SimType::Ac) {
        for (item, model) in exporter.items() {
            for name in SpiceGenerator::new(model).current_names(item) {
                add_signal(name);
            }
        }
    }
    if options & OPTION_SAVE_ALL_DISSIPATIONS != 0 && matches!(sim_type, SimType::Tran | SimType::Dc) {
        for (item, model) in exporter.items() {
            if model.get_pin_count() >= 2 {
                add_signal(format!("P({})", SpiceGenerator::new(model).item_name(item)));
            }
        }
    }
    if sim_type == SimType::Noise {
        add_signal("inoise_spectrum".to_string());
        add_signal("onoise_spectrum".to_string());
    }
    if sim_type == SimType::Sp {
        let mut portnums = Vec::new();
        for (item, model) in exporter.items() {
            if !SpiceGenerator::new(model).item_name(item).starts_with('V') {
                continue;
            }
            let portnum = model.find_param("portnum").map(|param| value::to_spice(&param.value)).unwrap_or_default();
            if !portnum.is_empty() {
                portnums.push(portnum);
            }
        }
        for portnum1 in &portnums {
            for portnum2 in &portnums {
                add_signal(format!("S_{portnum1}_{portnum2}"));
            }
        }
    }
    for directive in exporter.directives() {
        for line in directive.split(['\r', '\n']).filter(|line| !line.is_empty()) {
            let line = line.to_uppercase();
            let Some(params) = line.strip_prefix(".SAVE").or_else(|| line.strip_prefix(".PROBE")) else { continue };
            for param in params.split([' ', '\t']).filter(|param| !param.is_empty()) {
                add_signal(param.to_string());
            }
        }
    }
    signals
}

pub fn x_axis_type(sim_type: SimType) -> u32 {
    match sim_type {
        SimType::Ac | SimType::Sp | SimType::Fft | SimType::Noise => trace::LIN_FREQUENCY,
        SimType::Dc => trace::SWEEP,
        SimType::Tran => trace::TIME,
        _ => trace::UNKNOWN,
    }
}

pub fn noise_source(command: &str) -> String {
    parse_noise_command(command).map(|noise| noise.source).unwrap_or_default()
}

fn looks_like_power(expression: &str) -> bool {
    let upper = expression.to_uppercase();
    upper.contains(":POWER") || (upper.contains('*') && upper.contains("V(") && upper.contains("I("))
}

pub fn vector_name_from_signal_name(
    signal: &str,
    sim_type: SimType,
    command: &str,
    user_defined_signals: &BTreeMap<i32, String>,
) -> (String, u32) {
    let mut trace_type = trace::UNKNOWN;
    if sim_type == SimType::Noise {
        trace_type = if noise_source(command).to_uppercase().starts_with('I') { trace::CURRENT } else { trace::VOLTAGE };
    } else {
        match signal.to_uppercase().chars().next() {
            Some('V') => trace_type = trace::VOLTAGE,
            Some('I') => trace_type = trace::CURRENT,
            Some('P') => trace_type = trace::POWER,
            _ => {}
        }
    }
    let mut name = signal;
    let suffixes = [(" (amplitude)", trace::SP_AMP), (" (gain)", trace::AC_GAIN), (" (phase)", trace::AC_PHASE)];
    if let Some((stripped, bits)) = suffixes.iter().find_map(|(candidate, bits)| name.strip_suffix(candidate).map(|stripped| (stripped, *bits))) {
        name = stripped;
        trace_type |= bits;
    }
    for (id, user_signal) in user_defined_signals {
        if name == user_signal {
            if looks_like_power(user_signal) {
                trace_type = (trace_type & (trace::AC_GAIN | trace::AC_PHASE | trace::SP_AMP)) | trace::POWER;
            }
            return (super::workbook::vector_name_from_signal_id(*id), trace_type);
        }
    }
    (name.to_string(), trace_type)
}

pub fn trace_data(simulation: &Simulation, vector: &str, trace_type: u32) -> Result<Trace, IoError> {
    let sim_type = command_to_sim_type(&simulation.command);
    let trace_type = (trace_type & trace::Y_AXIS_MASK) | x_axis_type(sim_type);
    let results = &simulation.results;
    let sim_vector = if trace_type & trace::POWER != 0 {
        let inner = vector.split_once('(').map_or("", |(_, rest)| rest);
        let inner = inner.rfind(')').map_or("", |at| &inner[..at]);
        format!("{inner}:power")
    } else {
        vector.to_string()
    };
    if !is_plottable(sim_type) {
        return Err(IoError::new(format!("A {} analysis has no plot.", super::type_to_name(sim_type, true))));
    }
    let x_axis = results.get_x_axis(sim_type);
    let x = results.get_gain_vector(&x_axis, None);
    let size = Some(x.len());
    let y = match sim_type {
        SimType::Ac if trace_type & trace::AC_GAIN != 0 => results.get_gain_vector(&sim_vector, size),
        SimType::Ac if trace_type & trace::AC_PHASE != 0 => results.get_phase_vector(&sim_vector, size),
        SimType::Sp if trace_type & trace::SP_AMP != 0 => results.get_gain_vector(&sim_vector, size),
        SimType::Sp if trace_type & trace::AC_PHASE != 0 => results.get_phase_vector(&sim_vector, size),
        SimType::Ac | SimType::Sp => return Err(IoError::new(format!("The signal '{vector}' needs a (gain), (amplitude) or (phase) suffix."))),
        SimType::Dc => results.get_gain_vector(&sim_vector, None),
        _ => results.get_gain_vector(&sim_vector, size),
    };
    if y.is_empty() || y.len() < x.len() {
        return Err(IoError::new(format!("The simulation has no vector '{sim_vector}'.")));
    }
    let mut sweep_count = 1;
    let mut sweep_size = usize::MAX;
    if sim_type == SimType::Dc && let Some((_, source2)) = parse_dc_command(&simulation.command).filter(|(_, source2)| !source2.source.is_empty()) {
        let steps = (source2.vend.to_double() - source2.vstart.to_double()) / source2.vincrement.to_double();
        sweep_count = (steps.round() as i64 + 1).max(1) as usize;
        sweep_size = x.len() / sweep_count;
    }
    Ok(Trace { vector: vector.to_string(), trace_type, x, y, sweep_count, sweep_size })
}

pub fn op_points(results: &SimResults) -> Vec<OpPoint> {
    let mut points = Vec::new();
    for vector in results.all_vectors() {
        let Some(&value) = results.get_real_vector(&vector, Some(1)).first() else { continue };
        let (trace_type, signal) = vector_to_signal(&vector);
        points.push(OpPoint { vector, signal, trace_type, value });
    }
    points
}

pub fn op_point_text(point: &OpPoint) -> String {
    let unit = match point.trace_type {
        trace::VOLTAGE => "V",
        trace::CURRENT => "A",
        trace::POWER => "W",
        _ => "?",
    };
    format!("{}{unit}", SpiceValue::new(point.value, crate::sim::spice_value::PFX_NONE).to_spice_string())
}
