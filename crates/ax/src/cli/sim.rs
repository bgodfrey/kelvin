use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use kelvin_engine::sch::netlist::spice::{OPTION_DEFAULT_FLAGS, SpiceExporter};
use kelvin_engine::sch::netlist::{Netlist, with_netlist};
use kelvin_engine::sim::simulator::circuit_model::{command_to_sim_type, sch_text_sim_command};
use kelvin_engine::sim::simulator::frame::{Simulation, op_point_text, op_points, sort_signals, vector_name_from_signal_name};
use kelvin_engine::sim::simulator::measure::RunExtras;
use kelvin_engine::sim::simulator::multi_run::{MultiRun, MultiRunTuner, new_multi_run_tuner, simulate_multi_run};
use kelvin_engine::sim::simulator::ngspice::Ngspice;
use kelvin_engine::sim::simulator::plot_tab::{PlotTrace, export_csv, trace_id};
use kelvin_engine::sim::simulator::workbook::{Workbook, init_workbook};
use kelvin_engine::sim::simulator::{SimType, trace, type_to_name};
use kelvin_engine::sim::spice_value::{PFX_NONE, SpiceValue};
use kelvin_engine::sim::value::format_g;
use serde_json::Value;
use kelvin_plugins::sim_summary::{axis_unit, base_name, fourier_unfit, fourier_vector, fundamental_hz, log_failure, short_of_tstop, single_analysis, solver_reason, spectrum, tuned_value};

use super::Outcome;
use super::argparse::levenshtein;
use super::sim_json as json;
use super::sim_netlist::{ac_summary, coordinates, readings, swept_summary, threshold_value, transitions};
use crate::access::shell_allows_programs;
use super::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_UNKNOWN, EXIT_OK};

const USAGE: &str = "Usage: kelvin sch sim [--help] [--command COMMAND] [--options OPTIONS] [--signal SIGNAL]... [--workbook FILE] \
                     [--tune REF=VALUE]... [--multi-run REF[=MIN:MAX:STEPS]]... [--fourier SIGNAL FUNDAMENTAL]... \
                     [--brief] [--json] [--at VALUE]... [--cross LEVEL]... \
                     [--output OUTPUT_FILE] [--timeout SECONDS] INPUT_FILE";

const HELP: &str = "Runs the simulation of a schematic with ngspice, as KiCad's simulator does

Positional arguments:
  INPUT_FILE                    Input file

Optional arguments:
  -h, --help                    Shows help message and exits
  --command COMMAND             Simulation command, such as '.tran 1u 10m'. It wins over the schematic's own. Without it,
                                --signal runs the one simulation directive that the schematic holds (none or several:
                                the error shows the --command to give), and without --signal each analysis tab of the
                                workbook runs: the project's workbook, else one tab with the schematic's directives
  --options OPTIONS             Netlist option bits of KiCad's simulator, with --command [default: 2544]
  --signal SIGNAL               A signal to export, such as 'V(/out)'; repeat for more. Writes the plot as KiCad's
                                'Export Current Plot as CSV' does
  --brief                       With up to 8 --signal: instead of CSV, print min, max and end values of a transient
                                or DC sweep, the peak and half-power crossings of an AC sweep, or the operating point
  --json                        With --signal: print one JSON object instead of CSV or text. Per signal: the sampled min,
                                max, first and final values with their sweep position (or the AC peak and half-power band),
                                each --at reading and --cross transition, with units. An extreme at the first or last sample
                                is marked 'supported': false. A request that cannot be answered is named in 'problems' with
                                a nonzero exit. Errors are JSON too. Nothing is extrapolated. Not with --workbook or --fourier
  --at VALUE                    With --signal: readings at a time, frequency or sweep value, up to 8
  --cross LEVEL                 With --signal: threshold crossings, up to 8 levels
  --workbook FILE               The workbook (.wbk) whose tabs run, in place of the project's. It cannot be combined
                                with --command, --signal, --brief, --json, --at or --cross
  --tune REF=VALUE              A tuned value for the symbol REF, such as 'R1=4.7k'; repeat for more
  --multi-run REF[=MIN:MAX:STEPS]
                                Runs once for each value of the symbol REF from MIN to MAX in STEPS steps, such as
                                'R1=1k:10k:4'; repeat for more, up to 12 runs. Without a range: half to twice the
                                value (0 to 1 for a potentiometer) in 5 steps
  --fourier SIGNAL FUNDAMENTAL  A Fourier analysis of SIGNAL at the fundamental frequency, such as 'V(/out) 1k'
                                Needs a .tran analysis that keeps at least one period
  -o, --output OUTPUT_FILE      Output file; default: standard output
  --timeout SECONDS             Seconds to wait for ngspice [default: 600]";

const MAX_SUMMARIZED: usize = 8;
const NEEDS_SIGNAL: &str = "--brief, --json, --at and --cross need --signal, such as --signal 'V(/out)'. Run without them to list the signals";

#[derive(Debug)]
struct Readout {
    sim_type: SimType,
    axis_unit: &'static str,
    signals: Vec<(String, &'static str)>,
    at: Vec<f64>,
    levels: Vec<f64>,
    brief: bool,
}

#[derive(Debug)]
struct Wanted {
    brief: bool,
    at: Vec<String>,
    cross: Vec<String>,
}

#[derive(Debug)]
struct SimArgs {
    input: String,
    command: String,
    options: u32,
    signals: Vec<String>,
    workbook: Option<String>,
    tuners: Vec<(String, f64)>,
    multi_run: Vec<(String, Option<(f64, f64, i32)>)>,
    fourier: Vec<(String, String)>,
    output: Option<String>,
    timeout: u64,
    json: bool,
    wanted: Option<Wanted>,
    readout: Option<Readout>,
}

fn wanted(signal: &str, sim_type: SimType) -> Result<(String, &'static str), String> {
    let signal = signal.trim();
    let label = base_name(signal);
    if signal.ends_with(" (phase)") || signal.ends_with(" (amplitude)") {
        return Err(format!("'{signal}': summaries read magnitudes. Ask for '{label}' and add --at for its phase at a frequency"));
    }
    if label.contains(")/") {
        return Err(format!("'{signal}': a schematic run has no ratio. Give the source 'AC 1' and read V(node)"));
    }
    let unit = match label.chars().next().map(|first| first.to_ascii_uppercase()) {
        Some('V') => "V",
        Some('I') => "A",
        Some('P') if sim_type == SimType::Ac => return Err(format!("'{signal}': power has no AC summary. Export it as CSV without --brief")),
        Some('P') => "W",
        _ => return Err(format!("'{signal}' is not a V(...), I(...) or P(...) signal")),
    };
    Ok((label.to_owned(), unit))
}

fn readout(command: &str, signals: &[String], at: &[String], cross: &[String], brief: bool) -> Result<Readout, String> {
    if signals.is_empty() {
        return Err(NEEDS_SIGNAL.to_owned());
    }
    if signals.len() > MAX_SUMMARIZED || at.len() > MAX_SUMMARIZED || cross.len() > MAX_SUMMARIZED {
        return Err(format!("with --brief, --at or --cross, give --signal, --at and --cross at most {MAX_SUMMARIZED} times each"));
    }
    let sim_type = command_to_sim_type(command);
    if !matches!(sim_type, SimType::Op | SimType::Dc | SimType::Ac | SimType::Tran) {
        return Err("--brief, --at and --cross read .op, .dc, .ac and .tran results. Run other analyses without them".to_owned());
    }
    if sim_type == SimType::Op && !cross.is_empty() {
        return Err("--cross needs a sweep. Omit --cross for an operating point.".to_owned());
    }
    let axis_unit = axis_unit(sim_type, command);
    let at = coordinates(axis_unit, at)?;
    let mut chosen = Vec::new();
    let mut problems = Vec::new();
    for signal in signals {
        match wanted(signal, sim_type) {
            Ok(signal) => chosen.push(signal),
            Err(problem) => problems.push(problem),
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let mut levels = Vec::new();
    for word in cross {
        let mut level = None;
        for (_, unit) in &chosen {
            level = Some(threshold_value(word, unit, sim_type == SimType::Ac)?);
        }
        levels.extend(level);
    }
    Ok(Readout { sim_type, axis_unit, signals: chosen, at, levels, brief })
}

fn tuned(option: &str, text: &str) -> Result<f64, String> {
    tuned_value(text).ok_or_else(|| format!("{option}: '{text}' is not a SPICE number such as 4.7k, 10u or 1Meg"))
}

fn parse(argv: &[String]) -> Result<Option<SimArgs>, String> {
    let mut args = SimArgs {
        input: String::new(),
        command: String::new(),
        options: OPTION_DEFAULT_FLAGS,
        signals: Vec::new(),
        workbook: None,
        tuners: Vec::new(),
        multi_run: Vec::new(),
        fourier: Vec::new(),
        output: None,
        timeout: 600,
        json: false,
        wanted: None,
        readout: None,
    };
    let (mut brief, mut at, mut cross) = (false, Vec::new(), Vec::new());
    let mut rest = argv.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg}: expected one argument"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--command" => {
                args.command = value()?;
                if args.command.trim().is_empty() {
                    return Err("--command: expected a simulation command, such as '.tran 1u 10m' or '.ac dec 10 1 1meg'; it is empty".to_owned());
                }
            }
            "--options" => args.options = value()?.parse().map_err(|_| "--options: expected a number".to_owned())?,
            "--signal" => args.signals.push(value()?),
            "--brief" => brief = true,
            "--json" => args.json = true,
            "--at" => at.push(value()?),
            "--cross" => cross.push(value()?),
            "--workbook" => args.workbook = Some(value()?),
            "--tune" => {
                let tune = value()?;
                let (reference, text) = tune.split_once('=').ok_or_else(|| format!("--tune: expected REF=VALUE, not '{tune}'"))?;
                args.tuners.push((reference.to_owned(), tuned("--tune", text)?));
            }
            "--multi-run" => {
                let tune = value()?;
                let multi_run = match tune.split_once('=') {
                    None => (tune, None),
                    Some((reference, range)) => {
                        let parts: Vec<&str> = range.split(':').collect();
                        let [min, max, steps] = parts[..] else {
                            return Err(format!("--multi-run: expected REF=MIN:MAX:STEPS, not '{tune}'"));
                        };
                        let steps: i32 = steps.parse().map_err(|_| format!("--multi-run: expected a number of steps, not '{steps}'"))?;
                        let range = (tuned("--multi-run", min)?, tuned("--multi-run", max)?, steps.clamp(2, 100));
                        (reference.to_owned(), Some(range))
                    }
                };
                args.multi_run.push(multi_run);
            }
            "--fourier" => {
                let signal = value()?;
                let fundamental = value().map_err(|_| "--fourier: expected two arguments".to_owned())?;
                if fundamental_hz(&fundamental).is_none() {
                    return Err(format!("--fourier: '{fundamental}' is not a positive frequency such as 1k"));
                }
                args.fourier.push((signal, fundamental));
            }
            "-o" | "--output" => args.output = Some(value()?),
            "--timeout" => args.timeout = value()?.parse().map_err(|_| "--timeout: expected a number".to_owned())?,
            other if other.starts_with('-') => return Err(format!("Unknown argument: {other}")),
            other if args.input.is_empty() => args.input = other.to_owned(),
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    if args.input.is_empty() {
        return Err("INPUT_FILE: 1 argument(s) expected. 0 provided.".to_owned());
    }
    if !args.fourier.is_empty() && !args.command.is_empty() && command_to_sim_type(&args.command) != SimType::Tran {
        return Err("--fourier needs a .tran --command, such as '.tran 1u 10m'".to_owned());
    }
    if args.json && !args.fourier.is_empty() {
        return Err("--json cannot be combined with --fourier. Run --fourier without --json to read its tables".to_owned());
    }
    let asked = brief || args.json || !at.is_empty() || !cross.is_empty();
    if asked && args.signals.is_empty() {
        return Err(NEEDS_SIGNAL.to_owned());
    }
    if args.workbook.is_some() && (asked || !args.signals.is_empty() || !args.command.is_empty()) {
        return Err("--workbook runs the tabs of that workbook; it cannot be combined with --command, --signal, --brief, --json, --at or --cross".to_owned());
    }
    if asked {
        args.wanted = Some(Wanted { brief, at, cross });
    }
    if !args.command.is_empty()
        && let Some(wanted) = &args.wanted
    {
        args.readout = Some(readout(&args.command, &args.signals, &wanted.at, &wanted.cross, wanted.brief)?);
    }
    Ok(Some(args))
}

fn report(simulation: &Simulation) -> String {
    let mut text = format!("{}\n", type_to_name(simulation.sim_type, false));
    match simulation.sim_type {
        SimType::Op => {
            text.push_str("\n\nSimulation results:\n\n");
            for point in op_points(&simulation.results) {
                let padding = if point.signal.chars().count() < 25 { 25 - point.signal.chars().count() } else { 1 };
                text.push_str(&format!("{}:{}{}\n", point.signal, " ".repeat(padding), op_point_text(&point)));
            }
        }
        SimType::Noise => {
            text.push_str("\n\nSimulation results:\n\n");
            for (vector, value) in &simulation.integrated_noise {
                text.push_str(&format!("{vector}: {}V\n", SpiceValue::new(*value, PFX_NONE).to_spice_string()));
            }
        }
        _ => {
            let mut signals = simulation.signals.clone();
            sort_signals(&mut signals);
            for signal in signals {
                text.push_str(&signal);
                text.push('\n');
            }
        }
    }
    text.push_str(&notes(simulation));
    text
}

fn next_step(simulation: &Simulation) -> Vec<String> {
    let listed = matches!(simulation.sim_type, SimType::Ac | SimType::Dc | SimType::Tran) && !simulation.signals.is_empty();
    listed.then(|| "No values yet: add --signal NAME --brief, with a name from this list".to_owned()).into_iter().collect()
}

fn notes(simulation: &Simulation) -> String {
    let mut text = String::new();
    for message in &simulation.tuner_messages {
        text.push_str(&format!("Could not apply tuned value(s): {message}\n"));
    }
    if let Some(tables) = fourier_text(simulation) {
        text.push('\n');
        text.push_str(tables);
    }
    text
}

fn fourier_text(simulation: &Simulation) -> Option<&str> {
    let log = &simulation.results.log;
    log.find("Fourier analysis for").filter(|_| simulation.sim_type == SimType::Tran).map(|at| &log[at..])
}

fn nearest(signal: &str, known: &[String]) -> String {
    let wanted: String = signal.to_ascii_lowercase().chars().take(64).collect();
    let mut choices: Vec<&str> = known.iter().map(|name| base_name(name)).collect();
    choices.sort_by_cached_key(|name| (levenshtein(&wanted, &name.to_ascii_lowercase()), name.to_string()));
    choices.dedup();
    choices.truncate(3);
    if choices.is_empty() { "Run --command without --signal to list the signals.".to_owned() } else { format!("Try {}.", choices.join(", ")) }
}

fn sweep_axis(simulation: &Simulation, readout: &Readout) -> Result<Vec<f64>, String> {
    let results = &simulation.results;
    if let Some(reason) = log_failure(&results.log) {
        return Err(format!("ngspice failed: {reason}"));
    }
    let op = readout.sim_type == SimType::Op;
    let axis = if op { Vec::new() } else { results.get_real_vector(&results.get_x_axis(readout.sim_type), None) };
    if !op && axis.is_empty() {
        return Err("ngspice returned no sweep points".to_owned());
    }
    if !axis.array_windows().all(|&[a, b]| b >= a) && !axis.array_windows().all(|&[a, b]| b <= a) {
        return Err("the sweep repeats, as with a second DC source. Vary the second value with --multi-run, or export CSV".to_owned());
    }
    if let Some(&end) = axis.last()
        && let Some(stop) = short_of_tstop(&simulation.command, end)
    {
        return Err(format!("ngspice stopped at {} s, before tstop {} s", format_g(end), format_g(stop)));
    }
    Ok(axis)
}

fn signal_values(simulation: &Simulation, sim_type: SimType, label: &str, expected: usize) -> Result<Option<Vec<(f64, f64)>>, String> {
    let (name, trace_type) = vector_name_from_signal_name(label, sim_type, &simulation.command, &BTreeMap::new());
    let vector = match name.split_once('(') {
        Some((_, inner)) if trace_type & trace::POWER != 0 => format!("{}:power", inner.trim_end_matches(')')),
        _ => name,
    };
    let values = simulation.results.get_complex_vector(&vector, None);
    if values.len() != expected {
        return Ok(None);
    }
    if values.iter().any(|(re, im)| !re.is_finite() || !im.is_finite()) {
        return Err(format!("{label} exceeded the numeric range"));
    }
    Ok(Some(values))
}

fn measured(simulation: &Simulation, readout: &Readout) -> Result<String, String> {
    let axis = sweep_axis(simulation, readout)?;
    let op = readout.sim_type == SimType::Op;
    let mut text = match (axis.first(), axis.last()) {
        (Some(first), Some(last)) => format!(
            "{}: {} points from {} to {} {}\n",
            type_to_name(readout.sim_type, false), axis.len(), format_g(*first), format_g(*last), readout.axis_unit
        ),
        _ => "DC operating point\n".to_owned(),
    };
    let expected = if op { 1 } else { axis.len() };
    let mut problems = Vec::new();
    for (label, unit) in &readout.signals {
        let Some(values) = signal_values(simulation, readout.sim_type, label, expected)? else {
            problems.push(format!("'{label}' has no data in this run. {}", nearest(label, &simulation.signals)));
            continue;
        };
        if op {
            text.push_str(&format!("{label}: {} {unit}\n", format_g(values[0].0)));
            continue;
        }
        if !readout.levels.is_empty() {
            text.push_str(&transitions(label, unit, &axis, readout.axis_unit, &values, &readout.levels));
        }
        if readout.brief && readout.sim_type == SimType::Ac {
            text.push_str(&ac_summary(label, unit, &axis, &values, true));
        } else if readout.brief {
            let real: Vec<f64> = values.iter().map(|&(re, _)| re).collect();
            text.push_str(&swept_summary(label, unit, &axis, &real, readout.axis_unit, true));
        }
        if !readout.at.is_empty() {
            text.push_str(&readings(label, unit, &axis, readout.axis_unit, &values, &readout.at)?);
        }
    }
    if problems.is_empty() { Ok(text) } else { Err(problems.join("\n")) }
}

fn measured_json(simulation: &Simulation, readout: &Readout) -> Result<Vec<Value>, String> {
    let axis = sweep_axis(simulation, readout)?;
    let op = readout.sim_type == SimType::Op;
    let expected = if op { 1 } else { axis.len() };
    let request = json::Request { axis: &axis, axis_unit: readout.axis_unit, at: &readout.at, levels: &readout.levels };
    let mut entries = Vec::new();
    for (label, unit) in &readout.signals {
        entries.push(match signal_values(simulation, readout.sim_type, label, expected)? {
            None => json::failed_signal(label, unit, &format!("'{label}' has no data in this run. {}", nearest(label, &simulation.signals))),
            Some(values) if op => json::operating_point(label, unit, values[0].0),
            Some(values) => json::swept(label, unit, &values, &request),
        });
    }
    Ok(entries)
}

fn summary(multi: &MultiRun, readout: &Readout) -> Result<String, String> {
    let mut text = String::new();
    for (index, run) in multi.runs.iter().enumerate() {
        if let Some(step) = multi.steps.get(index) {
            let values: Vec<String> = step.iter().map(|(reference, value)| format!("{reference}={}", format_g(*value))).collect();
            text.push_str(&format!("Run {}\n", values.join(" ")));
        }
        text.push_str(&measured(run, readout)?);
        text.push_str(&notes(run));
    }
    Ok(text)
}

fn summary_json(multi: &MultiRun, readout: &Readout, command: &str, mut notes: Vec<String>) -> Result<(String, bool), String> {
    let mut signals = Vec::new();
    for (index, run) in multi.runs.iter().enumerate() {
        let mut entries = measured_json(run, readout)?;
        if let Some(step) = multi.steps.get(index) {
            let values = json::object(step.iter().cloned());
            entries.iter_mut().for_each(|entry| entry["run"] = values.clone());
        }
        signals.extend(entries);
    }
    notes.extend(refused_tunes(multi));
    let kind = match readout.sim_type {
        SimType::Op => "op",
        SimType::Dc => "dc",
        SimType::Ac => "ac",
        _ => "tran",
    };
    Ok(json::reply("kelvin sch sim", json::analysis(kind, command, readout.axis_unit), signals, notes))
}

fn refused_tunes(multi: &MultiRun) -> Vec<String> {
    let mut messages: Vec<String> = multi.runs.iter().flat_map(|run| &run.tuner_messages).map(|message| format!("Could not apply tuned value(s): {message}")).collect();
    messages.dedup();
    messages
}

fn engine_fourier(fourier: &[(String, String)]) -> Vec<(String, String)> {
    fourier.iter().map(|(signal, fundamental)| (fourier_vector(signal), fundamental.clone())).collect()
}

fn unanalyzed(simulation: &Simulation, fourier: &[(String, String)]) -> Result<(), String> {
    let mut problems = Vec::new();
    for (signal, fundamental) in fourier {
        let Some(hz) = fundamental_hz(fundamental) else { continue };
        let unfit = fourier_unfit(&simulation.command, hz);
        if unfit.is_none() && spectrum(&simulation.results.log, signal, hz).is_some() {
            continue;
        }
        let why = unfit.unwrap_or_else(|| {
            let known = simulation.signals.iter().any(|name| base_name(name).eq_ignore_ascii_case(base_name(signal)));
            if known { "ngspice returned no table for it".to_owned() } else { format!("ngspice returned no table for it. {}", nearest(signal, &simulation.signals)) }
        });
        problems.push(format!("no Fourier result for {signal} at {fundamental}: {why}"));
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("\n")) }
}

fn solved(simulation: &Simulation, fourier: &[(String, String)]) -> Result<(), String> {
    if simulation.sim_type == SimType::Tran {
        unanalyzed(simulation, fourier)?;
    }
    match solver_reason(&simulation.results.log, !fourier.is_empty()) {
        Some(reason) => Err(format!("ngspice failed: {reason}")),
        None => Ok(()),
    }
}

fn csv(multi: &MultiRun, signals: &[String]) -> Result<String, String> {
    let simulation = multi.last();
    if simulation.sim_type == SimType::Op {
        return Err("An operating point has no plot to export as CSV. Add --brief to print its values.".to_owned());
    }
    let mut traces: BTreeMap<String, PlotTrace> = BTreeMap::new();
    let mut problems = Vec::new();
    for signal in signals {
        let (vector, trace_type) = vector_name_from_signal_name(signal, simulation.sim_type, &simulation.command, &BTreeMap::new());
        match multi.trace(&vector, trace_type) {
            Ok(data) => {
                traces.insert(trace_id(&vector, data.trace_type), data);
            }
            Err(error) if simulation.signals.iter().any(|name| base_name(name).eq_ignore_ascii_case(base_name(signal))) => problems.push(error.into()),
            Err(error) => problems.push(format!("{error} {}", nearest(signal, &simulation.signals))),
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    export_csv(&simulation.results.get_x_axis(simulation.sim_type), &traces).ok_or_else(|| "no signal to export".to_owned())
}

const MAX_QUOTED_COMMAND: usize = 120;

fn shown(line: &str) -> String {
    line.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_QUOTED_COMMAND).collect()
}

fn command_form(line: &str) -> String {
    if line.chars().count() <= MAX_QUOTED_COMMAND && !line.chars().any(|c| c == '\'' || c.is_control()) {
        format!("--command '{line}'")
    } else {
        "--command with that directive's text".to_owned()
    }
}

fn embedded_command(netlist: &Netlist) -> Result<(String, String), String> {
    let mut exporter = SpiceExporter::new(netlist, false);
    let command = sch_text_sim_command(&mut exporter);
    let analysis = checked_analysis(&command)?.ok_or_else(|| {
        "The schematic holds no simulation directive (a text item such as '.ac dec 10 1 1Meg'). \
         Give --command '.tran 1u 10m', --command '.ac dec 10 1 1Meg' or --command '.op'".to_owned()
    })?.to_owned();
    Ok((command, analysis))
}

fn checked_analysis(command: &str) -> Result<Option<&str>, String> {
    single_analysis(command).map_err(|(first, problem)| format!("Found {problem}. Choose one, such as {}", command_form(first)))
}

#[derive(Debug)]
struct Resolved {
    command: String,
    note: Option<String>,
    readout: Option<Readout>,
}

fn resolve(netlist: &Netlist, args: &SimArgs) -> Result<Resolved, String> {
    if !args.command.is_empty() {
        checked_analysis(&args.command)?;
        return Ok(Resolved { command: args.command.clone(), note: None, readout: None });
    }
    let (command, analysis) = embedded_command(netlist)?;
    let from = format!("the schematic's '{}'", shown(&analysis));
    if !args.fourier.is_empty() && command_to_sim_type(&command) != SimType::Tran {
        return Err(format!("--fourier needs a .tran analysis, and the analysis is {from}. Give --command, such as '.tran 1u 10m'"));
    }
    let asked = match &args.wanted {
        Some(wanted) => Some(readout(&command, &args.signals, &wanted.at, &wanted.cross, wanted.brief).map_err(|error| format!("{error}\nThe analysis is {from}. Give --command to choose another"))?),
        None => None,
    };
    Ok(Resolved { command, note: Some(format!("Simulation command from the schematic: {}", shown(&analysis))), readout: asked })
}

fn multi_run_tuners(netlist: &Netlist, args: &SimArgs) -> Result<Vec<MultiRunTuner>, String> {
    args.multi_run
        .iter()
        .map(|(reference, range)| {
            let mut tuner = new_multi_run_tuner(netlist, reference)?;
            if let Some((min, max, step_count)) = *range {
                (tuner.min, tuner.max, tuner.step_count) = (min, max, step_count);
            }
            Ok(tuner)
        })
        .collect()
}

fn run_workbook(netlist: &Netlist, ngspice: &Ngspice, args: &SimArgs, timeout: Option<Duration>) -> Result<String, String> {
    let multi_run = multi_run_tuners(netlist, args)?;
    let mut text = String::new();
    let mut workbook = match &args.workbook {
        Some(file) => {
            let mut workbook = Workbook::default();
            let contents = std::fs::read_to_string(file).map_err(|error| format!("Failed to read {file}: {error}"))?;
            workbook.load(&contents)?;
            workbook
        }
        None => {
            let (workbook, message) = init_workbook(netlist);
            if let Some(message) = message {
                text.push_str(&format!("{message}\n"));
            }
            workbook
        }
    };
    if workbook.tabs.is_empty() {
        return Err("The schematic has no simulation command and the project has no workbook. Give --command, such as '.tran 1u 10m'.".to_owned());
    }
    for (index, tab) in workbook.tabs.iter().enumerate() {
        if index == 0 && tab.last_sch_text_sim_command.is_empty() {
            let embedded = sch_text_sim_command(&mut SpiceExporter::new(netlist, false));
            if !embedded.is_empty() {
                checked_analysis(&embedded)?;
                continue;
            }
        }
        checked_analysis(&tab.sim_command)?;
    }
    let fourier = engine_fourier(&args.fourier);
    let mut transients = 0;
    for index in 0..workbook.tabs.len() {
        let run = workbook.run_tab(netlist, ngspice, index, &args.tuners, &multi_run, &fourier, timeout)?;
        transients += usize::from(run.simulation.sim_type == SimType::Tran);
        solved(&run.simulation, &args.fourier).map_err(|problem| format!("Analysis {}: {problem}", index + 1))?;
        text.push_str(&format!("Analysis {} - {}\n", index + 1, type_to_name(run.simulation.sim_type, true)));
        text.push_str(&report(&run.simulation));
        let measurements = workbook.tabs[index].plot.iter().flat_map(|plot| plot.measurements.iter());
        for ((expression, _), value) in measurements.zip(&run.measurements).filter(|((expression, _), _)| !expression.is_empty()) {
            text.push_str(&format!("{expression} = {value}\n"));
        }
        for cursor in &run.cursors {
            text.push_str(&format!("Cursor {}: {}: {}, {}\n", cursor.name, cursor.signal, cursor.x, cursor.y));
        }
        text.push('\n');
    }
    if !args.fourier.is_empty() && transients == 0 {
        return Err("--fourier needs a .tran analysis and no tab has one. Give --command, such as '.tran 1u 10m'.".to_owned());
    }
    Ok(text)
}

pub fn run(argv: &[String]) -> Outcome {
    let mut out = Outcome::default();
    let args = match parse(argv) {
        Ok(Some(args)) => args,
        Ok(None) => {
            out.out(&format!("{USAGE}\n\n{HELP}"));
            return out;
        }
        Err(error) => {
            let asked = argv.iter().any(|arg| arg == "--json");
            json::refuse(&mut out, asked, ERR_ARGS, &error);
            if !asked {
                out.err(USAGE);
            }
            return out;
        }
    };
    if let Err(refused) = shell_allows_programs("kelvin sch sim") {
        json::refuse(&mut out, args.json, ERR_ARGS, &refused);
        return out;
    }
    let ngspice = match Ngspice::locate() {
        Ok(ngspice) => ngspice,
        Err(error) => {
            json::refuse(&mut out, args.json, ERR_UNKNOWN, error.message());
            return out;
        }
    };
    if !Path::new(&args.input).is_file() {
        json::refuse(&mut out, args.json, ERR_INVALID_INPUT_FILE, &format!("Schematic file does not exist or is not accessible: {}", args.input));
        return out;
    }
    let timeout = Some(Duration::from_secs(args.timeout.max(1)));
    let (mut misuse, mut incomplete) = (false, false);
    let result = with_netlist(Path::new(&args.input), |netlist| {
        if args.command.is_empty() && args.signals.is_empty() {
            return Ok((run_workbook(netlist, &ngspice, &args, timeout)?, Vec::new()));
        }
        let Resolved { command, note, readout: inferred } = resolve(netlist, &args).inspect_err(|_| misuse = true)?;
        let extras = RunExtras { tuners: args.tuners.clone(), fourier: engine_fourier(&args.fourier), ..RunExtras::default() };
        let multi_run = multi_run_tuners(netlist, &args)?;
        let multi = simulate_multi_run(netlist, &ngspice, &command, args.options, &extras, &multi_run, timeout)?;
        for run in &multi.runs {
            solved(run, &args.fourier)?;
        }
        let mut notes: Vec<String> = note.into_iter().collect();
        let answer = match inferred.as_ref().or(args.readout.as_ref()) {
            Some(readout) if args.json => summary_json(&multi, readout, &command, notes).map(|(text, ok)| {
                incomplete = !ok;
                (format!("{text}\n"), Vec::new())
            }),
            Some(readout) => summary(&multi, readout).map(|text| (text, notes)),
            None if args.signals.is_empty() => {
                notes.extend(next_step(multi.last()));
                Ok((report(multi.last()), notes))
            }
            None => csv(&multi, &args.signals).map(|text| {
                notes.extend(refused_tunes(&multi));
                if !args.fourier.is_empty() {
                    notes.extend(multi.runs.iter().filter_map(fourier_text).map(|tables| tables.trim_end().to_owned()));
                }
                (text, notes)
            }),
        };
        Ok(answer?)
    });
    let result = result.map(|(text, warnings): (String, Vec<String>)| {
        for warning in warnings {
            out.err(&warning);
        }
        text
    });
    match (result, &args.output) {
        (Ok(text), Some(path)) => {
            if let Err(error) = kelvin_engine::atomic_file::write(Path::new(path), text.as_bytes()) {
                json::refuse(&mut out, args.json, ERR_UNKNOWN, &format!("Failed to write {path}: {error}"));
                return out;
            }
            out.code = if incomplete { ERR_UNKNOWN } else { EXIT_OK };
        }
        (Ok(text), None) => {
            out.stdout.push_str(&text);
            out.code = if incomplete { ERR_UNKNOWN } else { EXIT_OK };
        }
        (Err(error), _) => json::refuse(&mut out, args.json, if misuse { ERR_ARGS } else { ERR_UNKNOWN }, error.message()),
    }
    out
}

#[cfg(test)]
#[path = "sim_tests.rs"]
mod tests;
