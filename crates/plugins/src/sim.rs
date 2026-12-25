use std::cmp;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kelvin_engine::core::Engine;
use kelvin_engine::sch::eeschema_helpers::LoadedSchematic;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::netlist::spice::{OPTION_DEFAULT_FLAGS, OPTION_ONLY_COMMAND, SpiceExporter, convert_to_spice_markup};
use kelvin_engine::sch::netlist::with_loaded;
use kelvin_engine::sim::simulator::circuit_model::{command_to_sim_type, sch_text_sim_command};
use kelvin_engine::sim::simulator::frame::noise_source;
use kelvin_engine::sim::simulator::ngspice::{CANCELLED, CancelFlag, Live, NOT_FOUND};
use kelvin_engine::sim::simulator::queries::{RunRequest, run_request, run_text, simulation_input};
use kelvin_engine::sim::simulator::text_run;
use kelvin_engine::sim::strict;
use kelvin_engine::sim::simulator::{SimType, is_plottable};
use kelvin_engine::sim::types::Type;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::Failure;
use crate::sim_summary::{axis_unit, band_edges, base_name, crossings, fourier_unfit, fourier_vector, fundamental_hz, noise_unit, pick, short_of_tstop, solver_reason, spectrum, tuned_value};

pub(crate) const TARGET: &str = "kelvin.sim.run";
pub(crate) const DEFAULT_TIMEOUT: u64 = 30;
const MAX_TIMEOUT: u64 = 300;
const DEFAULT_POINTS: usize = 64;
const MAX_POINTS: usize = 256;
const CAP_BYTES: usize = 3 * 1024;
const DETAIL_CAP_BYTES: usize = 12 * 1024;
const KEEP_NAMES: usize = 40;
const KEEP_PROBLEMS: usize = 10;
const KEEP_CROSSINGS: usize = 4;
const MAX_LIST: usize = 32;
const MAX_FOURIER: usize = 8;
const KEEP_HARMONICS: usize = 4;
const MAX_TEXT: usize = 256;
const MAX_COMMAND: usize = 4096;
const MAX_NETLIST: usize = 256 << 10;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimRun {
    #[serde(default)]
    pub netlist: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub signals: Option<Vec<String>>,
    #[serde(default)]
    pub measure: Option<Vec<String>>,
    #[serde(default)]
    pub tune: Option<Map<String, Value>>,
    #[serde(default)]
    pub fourier: Option<Vec<String>>,
    #[serde(default)]
    pub timeout: Option<u64>,
    #[serde(default)]
    pub points: Option<usize>,
    #[serde(default)]
    pub detail: Option<bool>,
    #[serde(default)]
    pub brief: Option<bool>,
    #[serde(default)]
    pub ngspice: Option<String>,
}

fn bad(cause: String, hint: &str) -> Failure {
    Failure::new("bad arguments", TARGET, cause, hint)
}

fn texts(values: &Option<Vec<String>>) -> Vec<String> {
    values.clone().unwrap_or_default()
}

fn within_limits(args: &SimRun) -> Result<(), Failure> {
    if args.command.as_ref().is_some_and(|command| command.len() > MAX_COMMAND) {
        return Err(bad(format!("command is longer than {MAX_COMMAND} bytes"), "keep one analysis in command"));
    }
    if let Some(netlist) = &args.netlist {
        if netlist.len() > MAX_NETLIST {
            return Err(bad(format!("netlist is longer than {MAX_NETLIST} bytes"), "keep model files in the project and .include them"));
        }
        if args.tune.is_some() {
            return Err(bad("tune works on the open schematic, not on netlist".to_string(), "edit the value in the netlist"));
        }
    }
    let plain = |text: &str| text.len() <= MAX_TEXT && !text.chars().any(|c| c.is_control() && c != '\t');
    let references: Vec<String> = args.tune.iter().flat_map(|tune| tune.keys().cloned()).collect();
    for (name, values, most) in [
        ("signals", args.signals.as_deref().unwrap_or_default(), MAX_LIST),
        ("measure", args.measure.as_deref().unwrap_or_default(), MAX_LIST),
        ("fourier", args.fourier.as_deref().unwrap_or_default(), MAX_FOURIER),
        ("tune", references.as_slice(), MAX_LIST),
    ] {
        if values.len() > most {
            return Err(bad(format!("{name} has {} entries; the most is {most}", values.len()), "split the request into several runs"));
        }
        if !values.iter().all(|text| plain(text)) {
            return Err(bad(format!("an entry of {name} is longer than {MAX_TEXT} bytes or holds a line break"), "give one short value for each entry"));
        }
    }
    Ok(())
}

fn tuners(tune: &Option<Map<String, Value>>) -> Result<Vec<(String, f64)>, Failure> {
    let Some(tune) = tune else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for (reference, value) in tune {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => return Err(bad(format!("the tuned value of {reference} is neither a number nor text"), "tune values look like \"4.7k\" or 4700")),
        };
        let Some(value) = tuned_value(&text) else {
            return Err(bad(format!("the tuned value of {reference}, '{}', is not a SPICE number", short(&text)), "tune values look like \"4.7k\", \"10u\" or \"1Meg\""));
        };
        out.push((reference.clone(), value));
    }
    Ok(out)
}

struct Fourier {
    signal: String,
    fundamental: String,
    hz: f64,
}

fn fourier(values: &Option<Vec<String>>) -> Result<Vec<Fourier>, Failure> {
    let mut out = Vec::new();
    for text in texts(values) {
        let Some((signal, fundamental)) = text.rsplit_once('=') else {
            return Err(bad(format!("'{text}' is not SIGNAL=FUNDAMENTAL"), "fourier entries look like \"V(/out)=1k\""));
        };
        let Some(hz) = fundamental_hz(fundamental) else {
            return Err(bad(format!("the fundamental of '{text}' is not a positive frequency"), "fourier entries look like \"V(/out)=1k\""));
        };
        out.push(Fourier { signal: signal.trim().to_owned(), fundamental: fundamental.trim().to_owned(), hz });
    }
    Ok(out)
}

fn round6(value: f64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        return value;
    }
    format!("{value:.5e}").parse().unwrap_or(value)
}

fn num(value: f64) -> Value {
    serde_json::Number::from_f64(round6(value)).map_or(Value::Null, Value::Number)
}

fn rows<'a>(reply: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    reply[key].as_array().into_iter().flatten()
}

fn value_of(row: &Value) -> Value {
    row["value"].as_f64().map_or(Value::Null, num)
}

fn pairs(trace: &Value) -> (Vec<f64>, Vec<f64>) {
    rows(trace, "x").zip(rows(trace, "y")).filter_map(|(x, y)| Some((x.as_f64()?, y.as_f64()?))).unzip()
}

fn decided(mut out: Value, gain: bool, xs: &[f64], ys: &[f64]) -> Value {
    if ys.is_empty() {
        return out;
    }
    let top = pick(ys, cmp::Ordering::Greater);
    if !gain {
        let bottom = pick(ys, cmp::Ordering::Less);
        for (key, at, index) in [("min", "min_at", bottom), ("max", "max_at", top), ("final", "final_at", ys.len() - 1)] {
            out[key] = num(ys[index]);
            out[at] = num(xs[index]);
        }
        return out;
    }
    out["peak"] = num(ys[top]);
    out["peak_at"] = num(xs[top]);
    if ys[top] <= 0.0 {
        return out;
    }
    let found = crossings(xs, ys, ys[top] / std::f64::consts::SQRT_2);
    let (lower, upper) = band_edges(&found, top);
    let mut omitted = 0;
    for (key, rising) in [("half_power_rising", true), ("half_power_falling", false)] {
        let at: Vec<f64> = found.iter().filter(|crossing| crossing.rising == rising).map(|crossing| crossing.at).collect();
        omitted += at.len().saturating_sub(KEEP_CROSSINGS);
        out[key] = at.into_iter().take(KEEP_CROSSINGS).map(num).collect();
    }
    if omitted > 0 {
        out["crossings_omitted"] = json!(omitted);
    }
    out["width"] = lower.zip(upper).map_or(Value::Null, |(low, high)| num(high - low));
    if top == 0 || top == ys.len() - 1 {
        out["note"] = json!("peak at sweep edge; extend the sweep to verify the passband");
    }
    out
}

fn solver_failure(reply: &Value, fourier: bool) -> Option<String> {
    let log: Vec<&str> = reply["log"].as_str().unwrap_or_default().lines().filter(|line| !line.to_ascii_lowercase().contains("meas")).collect();
    solver_reason(&log.join("\n"), fourier)
}

fn measured_signal(expr: &str) -> Option<&str> {
    let (_, rest) = expr.split_once(' ')?;
    Some(rest[..=rest.find(')')?].trim())
}

fn findings(reply: &Value, known: &[String], failure: Option<&str>) -> Vec<String> {
    let mut found: Vec<String> = failure.map(|reason| short(&format!("ngspice reported a failure, so do not rely on these numbers: {reason}"))).into_iter().collect();
    let command = reply["command"].as_str().unwrap_or_default();
    if let Some(end) = reply["traces"][0]["x"].as_array().and_then(|xs| xs.last()).and_then(Value::as_f64)
        && let Some(stop) = short_of_tstop(command, end)
    {
        found.push(format!("ngspice stopped at {} s, before tstop {} s", round6(end), round6(stop)));
    }
    for row in rows(reply, "measurements").filter(|row| row["value"].is_null()) {
        let expr = row["expr"].as_str().unwrap_or_default();
        let unknown = measured_signal(expr).filter(|named| !known.iter().any(|name| base_name(name).eq_ignore_ascii_case(base_name(named))));
        found.push(short(&match unknown {
            Some(named) => format!("no value for measurement {expr}; no signal {named}; nearest: {}", nearest(named, known).join(", ")),
            None => format!("no value for measurement {expr}; check its signal name and that the sweep reaches it"),
        }));
    }
    found
}

fn downsample(xs: &[f64], ys: &[f64], budget: usize) -> Vec<Value> {
    let n = xs.len().min(ys.len());
    if n == 0 || budget == 0 {
        return Vec::new();
    }
    if n <= budget || budget == 1 {
        let take = if budget == 1 { 1 } else { n };
        return (0..take).map(|i| json!([num(xs[i]), num(ys[i])])).collect();
    }
    let mut idx: Vec<usize> = (0..budget).map(|i| i * (n - 1) / (budget - 1)).collect();
    idx.dedup();
    let lowest = (0..n).filter(|&i| ys[i].is_finite()).reduce(|best, i| if ys[i] < ys[best] { i } else { best });
    let highest = (0..n).filter(|&i| ys[i].is_finite()).reduce(|best, i| if ys[i] > ys[best] { i } else { best });
    for at in [lowest, highest].into_iter().flatten() {
        if idx.contains(&at) {
            continue;
        }
        let slot = idx.iter().enumerate().filter(|(k, _)| *k > 0 && *k + 1 < idx.len()).min_by_key(|(_, v)| v.abs_diff(at)).map(|(k, _)| k);
        if let Some(slot) = slot {
            idx[slot] = at;
        }
    }
    idx.sort_unstable();
    idx.dedup();
    idx.into_iter().map(|i| json!([num(xs[i]), num(ys[i])])).collect()
}

pub(crate) fn distance(wanted: &[char], known: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=known.len()).collect();
    for (i, wc) in wanted.iter().enumerate() {
        let mut next = vec![i + 1];
        for (j, kc) in known.iter().enumerate() {
            let cost = usize::from(wc != kc);
            next.push((row[j] + cost).min(row[j + 1] + 1).min(next[j] + 1));
        }
        row = next;
    }
    row[known.len()]
}

fn nearest(wanted: &str, known: &[String]) -> Vec<String> {
    let lowered: Vec<char> = wanted.to_lowercase().chars().collect();
    let mut scored: Vec<(usize, &String)> = known.iter().map(|name| (distance(&lowered, &name.to_lowercase().chars().collect::<Vec<_>>()), name)).collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored.into_iter().take(3).map(|(_, name)| name.clone()).collect()
}

fn short(text: &str) -> String {
    if text.chars().count() <= 300 {
        text.to_owned()
    } else {
        let cut: String = text.chars().take(297).collect();
        format!("{cut}...")
    }
}

fn unit_of(signal: &str, key: &str) -> &'static str {
    if key.contains(":power") {
        "W"
    } else if signal.starts_with("V(") {
        "V"
    } else if signal.starts_with("I(") {
        "A"
    } else {
        ""
    }
}

fn names_of(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

fn problems_of(reply: &Value, missing: &[String], known: &[String], extra: &[String]) -> Vec<String> {
    let mut problems: Vec<String> = Vec::new();
    for signal in missing {
        let near = nearest(signal, known);
        if known.contains(signal) {
            problems.push(short(&format!("no data for signal {signal} in this run")));
        } else if near.is_empty() {
            problems.push(short(&format!("no signal {signal}")));
        } else {
            problems.push(short(&format!("no signal {signal}; nearest: {}", near.join(", "))));
        }
    }
    for problem in names_of(&reply["problems"]) {
        if !missing.iter().any(|signal| problem.contains(base_name(signal))) && !problem.contains("has no plot") {
            problems.push(short(&problem));
        }
    }
    for message in names_of(&reply["tuner_messages"]) {
        problems.push(short(&format!("could not apply tuned value(s): {message}")));
    }
    problems.extend(extra.iter().map(|note| short(note)));
    problems.truncate(KEEP_PROBLEMS);
    problems
}

fn bounded(reply: &Value, requested: &[String], fourier: &[Fourier], points: usize, cap: usize, brief: bool, cancelled: bool, extra: &[String]) -> Value {
    let mut known = names_of(&reply["signals"]);
    if known.is_empty() {
        for point in rows(reply, "operating_points") {
            if let Some(name) = point["signal"].as_str().filter(|name| !known.iter().any(|item| item.as_str() == *name)) {
                known.push(name.to_owned());
            }
        }
    }
    let traced: Vec<String> = rows(reply, "traces").filter_map(|trace| trace["signal"].as_str().map(str::to_owned)).collect();
    let command = reply["command"].as_str().unwrap_or_default();
    let sim_type = command_to_sim_type(command);
    let x_unit = axis_unit(sim_type, command);
    let current_source = sim_type == SimType::Noise && noise_source(command).to_ascii_uppercase().starts_with('I');
    let op = sim_type == SimType::Op;
    let mut operating: Vec<&Value> = rows(reply, "operating_points").collect();
    let operated: Vec<String> = operating.iter().filter_map(|point| point["signal"].as_str().map(str::to_owned)).collect();
    let answered = |signal: &String| {
        let among = |names: &[String]| names.iter().any(|name| name.eq_ignore_ascii_case(signal));
        traced.contains(signal) || if op { among(&operated) } else { (cancelled || !is_plottable(sim_type)) && among(&known) }
    };
    let missing: Vec<String> = requested.iter().filter(|signal| !answered(signal)).cloned().collect();
    let asked = |point: &Value| requested.iter().any(|signal| point["signal"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(signal)));
    if brief && !requested.is_empty() {
        operating.retain(|point| asked(point));
    } else if !requested.is_empty() {
        operating.sort_by_key(|point| !asked(point));
    }
    let total_traces = rows(reply, "traces").count();
    let total_measurements = rows(reply, "measurements").count();
    let unread = total_traces == 0 && total_measurements == 0 && operated.is_empty() && fourier.is_empty();
    let no_values = !cancelled && unread && !op && !is_plottable(sim_type);
    let unmeasured = rows(reply, "measurements").any(|row| row["value"].is_null());
    let failure = if cancelled { None } else { solver_failure(reply, !fourier.is_empty()) };
    let mut found = if cancelled { Vec::new() } else { findings(reply, &known, failure.as_deref()) };
    let log = reply["log"].as_str().unwrap_or_default();
    let mut spectra = Vec::new();
    let mut unanalyzed = false;
    for asked in fourier {
        let Fourier { signal, hz, .. } = asked;
        let at = format!("{signal} at {} Hz", round6(*hz));
        let unfit = fourier_unfit(command, *hz);
        match unfit.is_none().then(|| spectrum(log, signal, *hz)).flatten() {
            Some(table) => {
                if table.distortion.is_none() {
                    found.push(short(&format!("THD of {at} is not defined: the fundamental is zero or lost in noise; check that a source drives it")));
                }
                spectra.push((signal, *hz, table));
            }
            None => {
                unanalyzed = true;
                let why = unfit.unwrap_or_else(|| {
                    if cancelled {
                        "the run was cancelled".to_owned()
                    } else if known.iter().any(|name| base_name(name).eq_ignore_ascii_case(base_name(signal))) {
                        "ngspice returned no table for it".to_owned()
                    } else {
                        format!("ngspice returned no table for it; nearest signals: {}", nearest(signal, &known).join(", "))
                    }
                });
                found.push(short(&format!("no Fourier result for {at}: {why}")));
            }
        }
    }
    if no_values {
        found.push(short(&format!("{TARGET} returns no values for this analysis; use .op, .dc, .ac, .tran or .noise")));
    } else if !cancelled && unread && requested.is_empty() && reply["integrated_noise"].as_array().is_none_or(Vec::is_empty) {
        let example = known.iter().find(|name| name.starts_with("V(/")).or_else(|| known.first());
        if let Some(example) = example {
            found.push(short(&format!("no values yet: pass signals or measure, such as signals: [\"{example}\"]")));
        }
    }
    let listing = !brief || (requested.is_empty() && unread);
    let build = |budget: usize, keep_harmonics: usize, keep_traces: usize, keep_measurements: usize, keep_ops: usize, keep_signals: usize| {
        let mut signals: Vec<Value> = known.iter().take(keep_signals).map(|name| json!(name)).collect();
        if known.len() > keep_signals {
            signals.push(json!(format!("{} more", known.len() - keep_signals)));
        }
        let operating_points: Vec<Value> = operating
            .iter()
            .take(keep_ops)
            .map(|point| {
                let signal = point["signal"].as_str().unwrap_or_default();
                json!({ "name": signal, "value": value_of(point), "unit": unit_of(signal, point["key"].as_str().unwrap_or_default()) })
            })
            .collect();
        let measurements: Vec<Value> = rows(reply, "measurements")
            .take(keep_measurements)
            .map(|row| json!({ "expr": row["expr"], "value": value_of(row), "unit": row["units"], "text": row["text"] }))
            .collect();
        let traces: Vec<Value> = rows(reply, "traces")
            .take(keep_traces)
            .map(|trace| {
                let (xs, ys) = pairs(trace);
                let signal = trace["signal"].as_str().unwrap_or_default();
                let unit = if sim_type == SimType::Noise { noise_unit(signal, current_source) } else { trace["y_unit"].as_str().unwrap_or_default() };
                if brief {
                    let mut out = json!({ "signal": signal, "unit": unit, "x_unit": x_unit });
                    if let Some(sweeps) = trace["sweeps"].as_u64().filter(|sweeps| *sweeps > 1) {
                        out["sweeps"] = json!(sweeps);
                    }
                    return decided(out, sim_type == SimType::Ac && signal.ends_with(" (gain)") && unit != "dB", &xs, &ys);
                }
                let finite: Vec<f64> = ys.iter().copied().filter(|value| value.is_finite()).collect();
                json!({
                    "signal": signal,
                    "unit": unit,
                    "min": finite.iter().copied().reduce(f64::min).map_or(Value::Null, num),
                    "max": finite.iter().copied().reduce(f64::max).map_or(Value::Null, num),
                    "final": ys.last().copied().map_or(Value::Null, num),
                    "points": downsample(&xs, &ys, budget),
                })
            })
            .collect();
        let mut problems = Vec::new();
        for (name, kept, total) in [("traces", traces.len(), total_traces), ("measurements", measurements.len(), total_measurements)] {
            if kept < total {
                problems.push(format!("{} of {total} {name} left out to fit the reply; ask for fewer or set detail: true", total - kept));
            }
        }
        if operating_points.len() < operating.len() {
            problems.push(format!("{} of {} operating points left out; name the ones you need in signals", operating.len() - operating_points.len(), operating.len()));
        }
        if spectra.iter().any(|(_, _, table)| table.harmonics.len() > keep_harmonics) {
            problems.push(format!("Fourier harmonics above number {} and all phases left out to fit the reply; set detail: true", keep_harmonics - 1));
        }
        problems.extend(found.iter().cloned());
        problems.extend(problems_of(reply, &missing, if op { &operated } else { &known }, extra));
        problems.truncate(KEEP_PROBLEMS);
        let mut out = json!({
            "type": reply["type"].as_str().unwrap_or_default(),
            "command": reply["command"].as_str().unwrap_or_default(),
            "ok": !cancelled && failure.is_none() && missing.is_empty() && !unmeasured && !unanalyzed && !no_values,
            "operating_points": operating_points,
            "measurements": measurements,
            "traces": traces,
            "problems": problems,
        });
        let noise: Vec<Value> = rows(reply, "integrated_noise")
            .map(|row| {
                let name = row["vector"].as_str().unwrap_or_default();
                let unit = if current_source && name.starts_with("inoise") { "A" } else { "V" };
                json!({ "name": name, "value": value_of(row), "unit": unit })
            })
            .collect();
        if !noise.is_empty() {
            out["integrated_noise"] = Value::Array(noise);
        }
        if !spectra.is_empty() {
            out["fourier"] = spectra
                .iter()
                .map(|(signal, hz, table)| {
                    let column = |at: usize| table.harmonics.iter().take(keep_harmonics).map(|row| num(row[at])).collect::<Vec<_>>();
                    let mut entry = json!({ "signal": signal, "unit": unit_of(signal, &fourier_vector(signal)), "fundamental_hz": num(*hz), "thd_percent": table.distortion.map_or(Value::Null, num), "magnitude": column(1) });
                    if !brief && table.harmonics.len() <= keep_harmonics {
                        entry["phase_deg"] = Value::Array(column(2));
                    }
                    entry
                })
                .collect();
        }
        if listing {
            out["signals"] = Value::Array(signals);
        }
        if cancelled {
            out["cancelled"] = json!(true);
        }
        out
    };
    let (mut budget, mut keep_harmonics, mut keep_traces, mut keep_measurements, mut keep_ops, mut keep_signals) = (points.max(1), usize::MAX, total_traces, usize::MAX, KEEP_NAMES, KEEP_NAMES);
    loop {
        let reply = build(budget, keep_harmonics, keep_traces, keep_measurements, keep_ops, keep_signals);
        if serde_json::to_string(&reply).map_or(usize::MAX, |text| text.len()) <= cap {
            return reply;
        }
        if !brief && budget > 8 {
            budget = (budget / 2).max(8);
        } else if !spectra.is_empty() && keep_harmonics > KEEP_HARMONICS {
            keep_harmonics = KEEP_HARMONICS;
        } else if brief && keep_traces > 1 {
            keep_traces -= 1;
        } else if keep_traces > 1 {
            keep_traces = 1;
        } else if keep_traces == 1 {
            keep_traces = 0;
        } else if keep_measurements > 10 {
            keep_measurements = 10;
        } else if keep_measurements > 0 {
            keep_measurements = 0;
        } else if keep_ops > 0 {
            keep_ops = 0;
        } else if keep_signals > 0 {
            keep_signals = 0;
        } else {
            return reply;
        }
    }
}

enum Source {
    Schematic(Box<LoadedSchematic>),
    Netlist(String),
}

fn analysis_command(source: &Source, explicit: Option<&str>) -> Result<String, Failure> {
    let command = match (explicit, source) {
        (Some(given), _) if given.trim().is_empty() => return Err(bad("command is blank".to_owned(), "omit command to use the schematic's analysis")),
        (Some(given), Source::Schematic(_)) => given.to_owned(),
        (given, Source::Netlist(netlist)) => text_run::analysis_of(netlist, given.unwrap_or_default()).map_err(|error| failure(error.into()))?,
        (None, Source::Schematic(loaded)) => with_loaded(loaded, |netlist| Ok(sch_text_sim_command(&mut SpiceExporter::new(netlist, false))))
            .map_err(|why| failed(why.into(), Some(loaded)))?,
    };
    if let Err((_, problem)) = crate::sim_summary::single_analysis(&command) {
        return Err(bad(problem, "choose one analysis in command, for example {command: '.op'}"));
    }
    Ok(command)
}

fn gain_by_default(command: &str, signals: &mut [String]) -> Vec<String> {
    let mut decibels = Vec::new();
    if command_to_sim_type(command) != SimType::Ac {
        return decibels;
    }
    for signal in signals {
        if base_name(signal) != signal.as_str() {
            continue;
        }
        let part = signal.split_once('(').and_then(|(kind, name)| {
            let quantity = kind.get(..1)?;
            let suffix = match kind.get(1..)?.to_ascii_lowercase().as_str() {
                "p" | "ph" => " (phase)",
                "" | "m" | "db" => " (gain)",
                _ => return None,
            };
            Some((format!("{}({name}{suffix}", quantity.to_ascii_uppercase()), kind.len() == 3 && suffix == " (gain)"))
        });
        let Some((named, in_db)) = part else { continue };
        if in_db {
            decibels.push(named.clone());
        }
        *signal = named;
    }
    decibels
}

fn in_decibels(reply: &mut Value, signals: &[String]) {
    for trace in reply["traces"].as_array_mut().into_iter().flatten().filter(|trace| signals.iter().any(|name| trace["signal"] == name.as_str())) {
        trace["y_unit"] = json!("dB");
        for y in trace["y"].as_array_mut().into_iter().flatten() {
            *y = y.as_f64().filter(|gain| *gain > 0.0).map_or(Value::Null, |gain| json!(20.0 * gain.log10()));
        }
    }
}

fn net_names(loaded: &LoadedSchematic) -> Vec<String> {
    let found = with_loaded(loaded, |netlist| {
        let mut exporter = SpiceExporter::new(netlist, false);
        exporter.read_schematic_and_libraries();
        Ok(exporter.nets().iter().map(|net| convert_to_spice_markup(net)).collect())
    });
    found.unwrap_or_default()
}

fn on_sheet_nets(text: &str, nets: &[String]) -> String {
    let full = |name: &str| {
        if name == "0" || name.contains('/') || nets.iter().any(|net| net.eq_ignore_ascii_case(name)) {
            return None;
        }
        let mut ends = nets.iter().filter(|net| net.rsplit_once('/').is_some_and(|(_, last)| last.eq_ignore_ascii_case(name)));
        let only = ends.next().filter(|_| ends.next().is_none());
        nets.iter().find(|net| net.strip_prefix('/').is_some_and(|rest| rest.eq_ignore_ascii_case(name))).or(only)
    };
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('(') {
        let kind = before.rsplit(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default();
        out.push_str(before);
        out.push('(');
        rest = after;
        if kind.starts_with(['v', 'V'])
            && let Some((inside, tail)) = after.split_once(')')
        {
            if !kind.eq_ignore_ascii_case("v") {
                out.truncate(out.len() - kind.len() - 1);
                out.push_str(&kind.to_ascii_lowercase());
                out.push('(');
            }
            let named: Vec<&str> = inside.split(',').map(str::trim).map(|name| full(name).map_or(name, String::as_str)).collect();
            out.push_str(&named.join(","));
            out.push(')');
            rest = tail;
        }
    }
    out + rest
}

fn missing_models(loaded: &LoadedSchematic) -> Vec<String> {
    let found = with_loaded(loaded, |netlist| {
        let mut exporter = SpiceExporter::new(netlist, false);
        exporter.read_schematic_and_libraries();
        let mut refs: Vec<String> = Vec::new();
        for (item, model) in exporter.items() {
            if model.get_type() == Type::None && !item.ref_name.is_empty() && !item.ref_name.starts_with('#') && !refs.contains(&item.ref_name) {
                refs.push(item.ref_name.clone());
            }
        }
        Ok(refs)
    });
    found.unwrap_or_default()
}

pub(crate) fn failed(cause: String, loaded: Option<&LoadedSchematic>) -> Failure {
    if cause.contains(strict::REFUSED) {
        return Failure::new("needs level all", TARGET, cause, "use R, C, L, V, I, D, Q, M and X lines with .model and .subckt, or ask the user to start the server with `kelvin mcp --level all`");
    }
    let lacking = loaded.map(missing_models).unwrap_or_default();
    let cause = if lacking.is_empty() {
        cause
    } else {
        format!("{cause}\nno simulation model on: {}", lacking.join(", "))
    };
    failure(cause)
}

pub(crate) fn failure(cause: String) -> Failure {
    Failure::new("simulation failed", TARGET, cause, "fix the schematic, then run again; kelvin.sim.run changes nothing")
}

pub(crate) fn cancelled(command: Option<&str>, notes: &[String]) -> Value {
    json!({
        "type": "",
        "command": command.unwrap_or_default(),
        "ok": false,
        "cancelled": true,
        "signals": [],
        "operating_points": [],
        "measurements": [],
        "traces": [],
        "problems": notes,
    })
}

fn without_plain_connectors(loaded: &mut LoadedSchematic) -> Vec<String> {
    let mut names = BTreeSet::new();
    for held in &mut loaded.schematic.screens {
        for item in &mut held.screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let plain = (symbol.lib_id.lib_nickname.starts_with("Connector") || symbol.lib_id.lib_nickname == "Mechanical") && !symbol.fields.iter().any(|field| field.name.starts_with("Sim.") && !field.text.text.is_empty());
            if plain && !symbol.excluded_from_sim {
                symbol.excluded_from_sim = true;
                names.insert(symbol.instances.first().map_or_else(|| symbol.prefix.clone(), |instance| instance.reference.clone()));
            }
        }
    }
    names.into_iter().collect()
}

pub fn run(engine: &Engine, args: SimRun, stop: impl Fn() -> bool + Sync) -> Result<Value, Failure> {
    let folder = engine.design().dir.clone();
    run_on(|| simulation_input(engine).map_err(|error| Failure::new("simulation failed", TARGET, error.to_string(), "open a schematic first, or pass netlist: the SPICE text")), &folder, args, stop)
}

pub(crate) fn run_on(load: impl FnOnce() -> Result<LoadedSchematic, Failure>, folder: &Path, args: SimRun, stop: impl Fn() -> bool + Sync) -> Result<Value, Failure> {
    let mut left_out = Vec::new();
    let load = || {
        let mut loaded = load()?;
        left_out = without_plain_connectors(&mut loaded);
        Ok(loaded)
    };
    let mut reply = run_loaded(load, folder, args, stop)?;
    if !left_out.is_empty() {
        reply["left_out"] = json!(format!("{}: connectors have no simulation model", left_out.join(", ")));
    }
    Ok(reply)
}

fn run_loaded(load: impl FnOnce() -> Result<LoadedSchematic, Failure>, folder: &Path, args: SimRun, stop: impl Fn() -> bool + Sync) -> Result<Value, Failure> {
    let points = args.points.unwrap_or(DEFAULT_POINTS).clamp(1, MAX_POINTS);
    within_limits(&args)?;
    let cap = if args.detail.unwrap_or(false) { DETAIL_CAP_BYTES } else { CAP_BYTES };
    let brief = args.brief.unwrap_or(false);
    let timeout = args.timeout.unwrap_or(DEFAULT_TIMEOUT).clamp(1, MAX_TIMEOUT);
    let mut requested = texts(&args.signals);
    let mut analyses = fourier(&args.fourier)?;
    let flag = Arc::new(AtomicBool::new(stop()));
    let done = AtomicBool::new(false);
    let stopped_at: Mutex<Option<Instant>> = Mutex::new(flag.load(Ordering::Relaxed).then(Instant::now));
    let live_last: Arc<Mutex<Option<Value>>> = Arc::new(Mutex::new(None));
    let capture = {
        let live_last = live_last.clone();
        Live(Some(Arc::new(move |reply: Value| {
            *live_last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reply);
        })))
    };
    let result = std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                if !flag.load(Ordering::Relaxed) && stop() {
                    *stopped_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
                    flag.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let result = (|| {
            let source = match &args.netlist {
                Some(netlist) => Source::Netlist(netlist.clone()),
                None => Source::Schematic(Box::new(load()?)),
            };
            let command = analysis_command(&source, args.command.as_deref())?;
            let mut measured = texts(&args.measure);
            let named = |text: &String| text.contains('(') && !text.contains("(/");
            let nets = match &source {
                Source::Schematic(loaded) if requested.iter().chain(&measured).chain(analyses.iter().map(|asked| &asked.signal)).any(named) => net_names(loaded),
                _ => Vec::new(),
            };
            for text in requested.iter_mut().chain(&mut measured).chain(analyses.iter_mut().map(|asked| &mut asked.signal)) {
                *text = on_sheet_nets(text, &nets);
            }
            let decibels = gain_by_default(&command, &mut requested);
            let request = RunRequest {
                command,
                options: OPTION_DEFAULT_FLAGS | OPTION_ONLY_COMMAND,
                timeout,
                signals: requested.clone(),
                tuners: tuners(&args.tune)?,
                measurements: measured.iter().map(|text| text.replace(" (gain)", "")).collect(),
                fourier: analyses.iter().map(|asked| (fourier_vector(&asked.signal), asked.fundamental.clone())).collect(),
                ngspice: args.ngspice,
                cancel: CancelFlag(Some(flag.clone())),
                live: capture,
                ..RunRequest::default()
            };
            let mut reply = match &source {
                Source::Schematic(loaded) => run_request(loaded, &request),
                Source::Netlist(netlist) => run_text(netlist, folder, &request),
            };
            if let Ok(reply) = &mut reply {
                in_decibels(reply, &decibels);
            }
            Ok::<_, Failure>((source, reply))
        })();
        done.store(true, Ordering::Relaxed);
        let _ = watch.join();
        result
    });
    let (source, result) = result?;
    let text = result.as_ref().err().map_or_else(String::new, ToString::to_string);
    if text.contains(CANCELLED) {
        let halted = stopped_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner).map(|at| at.elapsed());
        let mut notes = vec!["cancelled".to_owned()];
        if let Some(took) = halted.filter(|took| *took > Duration::from_secs(2)) {
            notes.push(format!("stopped; ngspice took {} s to end", took.as_secs()));
        }
        let partial = live_last.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        return Ok(match partial {
            Some(reply) => bounded(&reply, &requested, &analyses, points, cap, brief, true, &notes),
            None => cancelled(args.command.as_deref(), &notes),
        });
    }
    match result {
        Ok(reply) => Ok(bounded(&reply, &requested, &analyses, points, cap, brief, false, &[])),
        Err(error) => {
            let cause = error.to_string();
            if cause.contains(NOT_FOUND) || cause.contains("shared library") {
                Err(Failure::new("simulation failed", TARGET, "ngspice is not installed; install it or set `ngspice` to its path", "set ngspice to the shared library, such as /opt/homebrew/lib/libngspice.dylib, or install ngspice"))
            } else if cause.contains("no simulation command") {
                Err(Failure::new("simulation failed", TARGET, cause, "pass command, such as \".tran 1u 5m\", or add a simulation directive to the schematic"))
            } else {
                let loaded = match &source {
                    Source::Schematic(loaded) => Some(&**loaded),
                    Source::Netlist(_) => None,
                };
                Err(match loaded {
                    None if !cause.contains(strict::REFUSED) => Failure { hint: "fix the netlist, then run again; its first line is the title".to_string(), ..failed(cause, None) },
                    loaded => failed(cause, loaded),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    
    
    

    use kelvin_engine::core::Engine;
    use serde_json::{Value, json};

    use super::{SimRun, bounded, run};

    fn ngspice_path() -> Option<String> {
        if kelvin_engine::sim::simulator::ngspice::Ngspice::locate_with(None).is_ok() {
            return None;
        }
        let mut candidates: Vec<PathBuf> = ["/opt/homebrew/lib/libngspice.dylib", "/opt/homebrew/lib/libngspice.0.dylib", "/usr/local/lib/libngspice.dylib", "/usr/lib/libngspice.so", "/usr/lib/libngspice.so.0"].iter().map(PathBuf::from).collect();
        if let Some(dir) = kelvin_engine::project::env_vars::install_bin_dir() {
            candidates.push(dir.join("ngspice.dll"));
        }
        candidates.into_iter().find(|path| path.is_file()).map(|path| path.display().to_string())
    }

    fn engine(fixture: &str) -> Engine {
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture).join(format!("{fixture}.kicad_sch"));
        Engine::open(&file).unwrap()
    }

    fn args(value: Value) -> SimRun {
        let mut value = value;
        if value.get("ngspice").is_none() {
            value["ngspice"] = json!(ngspice_path());
        }
        serde_json::from_value(value).unwrap()
    }

    fn script_value(engine: &mut Engine, source: &str) -> Value {
        let outcome = crate::run(engine, crate::run::Script::agent(source, crate::Caller::User), crate::Mode::Apply);
        match outcome.result {
            Ok(value) => value.unwrap_or(Value::Null),
            Err(failure) => panic!("{failure}"),
        }
    }

    fn operating(reply: &Value, name: &str) -> Value {
        reply["operating_points"].as_array().unwrap().iter().find(|point| point["name"] == name).unwrap_or_else(|| panic!("no operating point {name} in {reply}")).clone()
    }

    #[test]
    fn an_rc_divider_operating_point_is_the_hand_value() {
        assert!(ngspice_path().is_some() || kelvin_engine::sim::simulator::ngspice::Ngspice::locate_with(None).is_ok(), "ngspice is not installed for this test");
        let direct = engine("sim-divider");
        let reply = run(&direct, args(json!({ "command": ".op", "signals": ["V(/out)"] })), || false).unwrap();
        let point = operating(&reply, "V(/out)");
        assert!((point["value"].as_f64().unwrap() - 3.0).abs() < 1e-6, "{point}");
        assert_eq!(point["unit"], "V");
        assert_eq!(reply["ok"], true);
        assert!(serde_json::to_string(&reply).unwrap().len() <= 3 * 1024, "{reply}");
        let mut scripted = engine("sim-divider");
        let value = script_value(&mut scripted, "return kelvin.sim.run({command: '.op', signals: ['V(/out)']})");
        let point = operating(&value, "V(/out)");
        assert!((point["value"].as_f64().unwrap() - 3.0).abs() < 1e-6, "{value}");
        let measured = run(&direct, args(json!({ "command": ".tran 1u 1m", "signals": ["V(/out)"], "measure": ["MAX V(/out)"] })), || false).unwrap();
        let row = &measured["measurements"][0];
        assert_eq!(row["unit"], "V", "{measured}");
        assert!((row["value"].as_f64().unwrap() - 3.0).abs() < 1e-4, "{measured}");
        assert_eq!(measured["traces"][0]["signal"], "V(/out)");
        assert!((measured["traces"][0]["max"].as_f64().unwrap() - 3.0).abs() < 1e-4, "{measured}");
    }

    #[test]
    fn contract_a_failed_short_or_empty_measurement_is_said_in_problems() {
        let reply = json!({
            "type": "TRAN", "command": ".tran 1u 5m", "signals": ["V(/out)"], "operating_points": [], "problems": [], "tuner_messages": [], "log": "Error: measure meas_result_0 failed\nWarning: singular matrix:  check node out\n",
            "measurements": [{ "expr": "MAX V(/gone)", "units": "V", "value": null, "text": "?" }],
            "traces": [{ "signal": "V(/out)", "y_unit": "V", "sweeps": 1, "x": [0.0, 0.001], "y": [0.0, 3.0] }],
        });
        let brief = bounded(&reply, &[], &[], 64, 3 * 1024, true, false, &[]);
        let problems = brief["problems"].to_string();
        assert!(problems.contains("singular matrix") && problems.contains("before tstop 0.005 s") && problems.contains("MAX V(/gone)"), "{problems}");
        assert!(!problems.contains("meas_result"), "{problems}");
        assert_eq!(brief["ok"], false);
    }

    fn reply(command: &str, signals: Value, operating: Value, traces: Value, measurements: Value) -> Value {
        json!({ "type": "", "command": command, "signals": signals, "operating_points": operating, "measurements": measurements, "traces": traces, "problems": [], "tuner_messages": [], "log": "" })
    }

    fn asked(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn contract_a_solver_failure_is_never_ok_in_either_reply() {
        let mut failed = reply(".tran 1u 1m", json!(["V(/out)"]), json!([]), json!([{ "signal": "V(/out)", "y_unit": "V", "sweeps": 1, "x": [0.0, 0.001], "y": [0.0, 3.0] }]), json!([]));
        failed["log"] = json!("Warning: singular matrix:  check node out\n");
        for brief in [false, true] {
            let out = bounded(&failed, &asked(&["V(/out)"]), &[], 64, 3 * 1024, brief, false, &[]);
            assert_eq!(out["ok"], false, "{out}");
            assert!(out["problems"].to_string().contains("singular matrix"), "{out}");
        }
    }

    #[test]
    fn contract_oversized_and_multi_line_requests_are_refused_before_a_run() {
        let engine = engine("sim-divider");
        for request in [
            json!({ "signals": vec!["V(/out)"; 33] }),
            json!({ "measure": ["MAX V(/out)\nshell true"] }),
            json!({ "command": ".op".repeat(2000) }),
            json!({ "command": " " }),
            json!({ "command": ".tran 1u 10m\n.ac dec 10 1 1Meg" }),
            json!({ "tune": { "R1": "4k7" } }),
        ] {
            let args: SimRun = serde_json::from_value(request.clone()).unwrap();
            let refused = run(&engine, args, || false).expect_err(&request.to_string()).to_string();
            assert!(refused.contains("bad arguments"), "{refused}");
        }
    }

}
