use std::collections::BTreeSet;
use std::io::Read;
use std::time::Duration;

use kelvin_engine::sim::simulator::ngspice::{Ngspice, Session, SimResults};
use kelvin_engine::sim::simulator::{SimType, magnitude_to_db};
use kelvin_engine::sim::value::format_g;
use kelvin_plugins::sim_summary::{Crossing, band_edges, crossings, log_failure, number_with_unit, pick};

use super::Outcome;
use super::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_UNKNOWN};
use crate::access::shell_allows_programs;

use super::sim_json as json;

const USAGE: &str = "Usage: kelvin sim netlist FILE --signal SIGNAL... [--analysis LINE] [--timeout SECONDS] [--brief] [--json] [--at VALUE]... [--cross LEVEL]...";

const HELP: &str = "Runs a standalone SPICE netlist with ngspice and prints measurements. No project is needed and no file is written.

  FILE                 Netlist. The first line is a title
  --signal SIGNAL      'V(node)', 'V(plus,minus)' or 'I(name)' of a voltage source or inductor. Repeat up to 8 times.
                       For AC gain use 'V(out)/V(in)'. Either voltage can use two nodes. The input must be
                       nonzero across the sweep. Gain is in V/V and dB, phase relative to the input.
  --analysis LINE      Replaces the file's analysis, such as '.ac dec 100 10 1Meg', '.tran 1u 10m', '.op' or
                       '.dc V1 0 5 0.1'. Needed when the file has none or several
  --timeout SECONDS    1 to 30 [default: 10]
  --cross LEVEL        Report threshold transitions in sweep order, up to 8 levels. For example --cross 1.65V.
                       Rising enters values at or above the level. Falling leaves them. AC uses magnitude.
                       Bare levels use each signal's units. Add --brief for the sweep summary too.
  --at VALUE           Print requested readings, up to 8 per signal. Add --brief for the sweep summary too.
                       Examples: --at 1kHz --at 2kHz,
                       --at 500us or --at -1.5V. Use Hz for AC, seconds for transient, V or A for DC.
                       Bare SPICE suffixes work (1Meg = 1 MHz, 1m = 0.001). Between samples Kelvin linearly
                       interpolates the signal or complex gain and reports the interval. No extrapolation.
  --brief              Show min, max and final values for transient and DC sweeps. For AC, show the measured
                       peak, interpolated half-power crossings (up to four per direction) and bandwidth at
                       the peak when the sweep resolves both edges.
  --json               Print one JSON object instead of text: per signal the sampled min, max, first and final values
                       with their sweep position (or the AC peak and half-power band), each --at reading and each --cross
                       transition, with units. An extreme at the first or last sample is marked 'supported': false.
                       Unanswerable requests are named in 'problems' with a nonzero exit. Errors are JSON too.
                       Nothing is extrapolated. It needs no --brief.

Accepted lines: R C L V I elements (V and I take DC, AC, SIN and PULSE), .ac, .tran, .op, .dc, .end and comments.
.print, .plot, .probe, .save, .title, .meas and .four are ignored. Every other line is refused: no .control,
.include, .lib, .model, .param, subcircuits or expressions. AC results are small-signal magnitudes for the sources' AC
values, not time-domain voltages.
Diodes, transistors, op-amps and other parts that need a model: draw the circuit in a schematic with simulation models and
run kelvin sch sim FILE.kicad_sch --signal 'V(/net)' --brief, or rebuild the part from R, C, L, V and I.";

const SCHEMATIC_RUN: &str = "kelvin sch sim FILE.kicad_sch --signal 'V(/net)' --brief";
const NEEDS_MODEL: &str = "A standalone netlist reads no device model, subcircuit or parameter";
const RUNS_PROGRAMS: &str = "it can read files or run programs, which a standalone netlist never does. Remove it";
const MAX_BYTES: u64 = 64 * 1024;
const MAX_ELEMENTS: usize = 100;
const MAX_POINTS: f64 = 20_000.0;
const MAX_CYCLES: f64 = 1_000.0;
const MAX_SIGNALS: usize = 8;

#[derive(Debug, Default)]
struct Circuit {
    lines: Vec<String>,
    elements: BTreeSet<String>,
    nodes: BTreeSet<String>,
    analyses: Vec<(usize, Vec<String>)>,
    periods: Vec<(usize, f64)>,
    ignored: BTreeSet<String>,
    ac_source: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Analysis {
    Ac { sweep: &'static str, points: u32, start: f64, stop: f64 },
    Tran { step: f64, stop: f64, start: f64, max: Option<f64> },
    Op,
    Dc { source: String, start: f64, stop: f64, step: f64 },
}

impl Analysis {
    fn axis_unit(&self) -> &'static str {
        match self {
            Self::Ac { .. } => "Hz",
            Self::Tran { .. } => "s",
            Self::Dc { source, .. } if source.starts_with('v') => "V",
            Self::Dc { .. } => "A",
            Self::Op => "",
        }
    }

    fn line(&self) -> String {
        match self {
            Analysis::Ac { sweep, points, start, stop } => format!(".ac {sweep} {points} {start:e} {stop:e}"),
            Analysis::Tran { step, stop, start, max } => {
                let max = max.map_or(String::new(), |max| format!(" {max:e}"));
                format!(".tran {step:e} {stop:e} {start:e}{max}")
            }
            Analysis::Op => ".op".to_owned(),
            Analysis::Dc { source, start, stop, step } => format!(".dc {source} {start:e} {stop:e} {step:e}"),
        }
    }

    fn plot_prefix(&self) -> &'static str {
        match self {
            Analysis::Ac { .. } => "ac",
            Analysis::Tran { .. } => "tran",
            Analysis::Op => "op",
            Analysis::Dc { .. } => "dc",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Signal {
    label: String,
    vector: String,
    reference: Option<String>,
    unit: &'static str,
}

enum Probe {
    Direct(Signal),
    Gain { output: Signal, input: Signal },
}

fn number(word: &str) -> Option<f64> {
    number_with_unit(word, None)
}

fn value(word: &str) -> Result<f64, String> {
    number(word).ok_or_else(|| format!("'{word}' is not a plain SPICE number; expressions and parameters are refused"))
}

fn name(word: &str) -> Result<String, String> {
    let plain = !word.is_empty() && word.len() <= 32 && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let lower = word.to_ascii_lowercase();
    if plain && !matches!(lower.as_str(), "time" | "frequency") {
        Ok(lower)
    } else {
        Err(format!("'{word}' is not an accepted name: 1 to 32 letters, digits or '_', not 'time' or 'frequency'"))
    }
}

fn words(line: &str) -> Vec<String> {
    line.replace('(', " ( ").replace(')', " ) ").replace(',', " ").split_whitespace().map(str::to_owned).collect()
}

fn source_terms(words: &[String], periods: &mut Vec<f64>) -> Result<String, String> {
    let (mut dc, mut ac, mut wave) = (None, None, None);
    let mut at = 0;
    while at < words.len() {
        let key = words[at].to_ascii_lowercase();
        match key.as_str() {
            "dc" if dc.is_none() => {
                dc = Some(value(words.get(at + 1).ok_or("DC needs a value")?)?);
                at += 2;
            }
            "ac" if ac.is_none() => {
                let magnitude = value(words.get(at + 1).ok_or("AC needs a magnitude")?)?;
                let phase = words.get(at + 2).and_then(|word| number(word));
                ac = Some((magnitude, phase.unwrap_or(0.0)));
                at += 2 + usize::from(phase.is_some());
            }
            "sin" | "pulse" if wave.is_none() => {
                let close = words[at..].iter().position(|word| word == ")").map(|i| at + i);
                let (Some("("), Some(close)) = (words.get(at + 1).map(String::as_str), close) else {
                    return Err(format!("{} needs its values in parentheses", key.to_ascii_uppercase()));
                };
                let values = words[at + 2..close].iter().map(|word| value(word)).collect::<Result<Vec<_>, _>>()?;
                if key == "sin" {
                    if !(3..=6).contains(&values.len()) || values[2] <= 0.0 {
                        return Err("SIN takes 3 to 6 values: offset amplitude frequency [delay damping phase], frequency above 0".to_owned());
                    }
                    periods.push(1.0 / values[2]);
                } else {
                    if !(2..=7).contains(&values.len()) || values[2..].iter().any(|&time| time < 0.0) || values.get(6) == Some(&0.0) {
                        return Err("PULSE takes 2 to 7 values: v1 v2 [delay rise fall width period], times not negative, period above 0".to_owned());
                    }
                    periods.extend(values.get(6).copied());
                }
                let values: Vec<String> = values.iter().map(|value| format!("{value:e}")).collect();
                wave = Some(format!("{key}({})", values.join(" ")));
                at = close + 1;
            }
            _ if dc.is_none() && at == 0 => {
                dc = Some(value(&words[at])?);
                at += 1;
            }
            _ => return Err(format!("'{}' is not accepted on a source", words[at])),
        }
    }
    let mut terms = Vec::new();
    terms.extend(dc.map(|dc| format!("dc {dc:e}")));
    terms.extend(ac.map(|(magnitude, phase)| format!("ac {magnitude:e} {phase:e}")));
    terms.extend(wave);
    Ok(terms.join(" "))
}

fn element(circuit: &mut Circuit, line: usize, words: &[String]) -> Result<(), String> {
    let element = name(&words[0])?;
    let source = element.starts_with(['v', 'i']);
    if !source && !element.starts_with(['r', 'c', 'l']) {
        return Err(format!("'{}' is refused: only R, C, L, V and I elements are accepted. {NEEDS_MODEL}; for a device that needs one, draw the circuit in a schematic with simulation models and run `{SCHEMATIC_RUN}`, or rebuild the part from R, C, L, V and I", words[0]));
    }
    if words.len() < 3 || (!source && words.len() != 4) {
        return Err(format!("{} needs two nodes and {}", words[0], if source { "a source value" } else { "one value" }));
    }
    let (first, second) = (name(&words[1])?, name(&words[2])?);
    let terms = if source {
        let mut periods = Vec::new();
        let terms = source_terms(&words[3..], &mut periods)?;
        circuit.periods.extend(periods.into_iter().map(|period| (line, period)));
        circuit.ac_source |= terms.contains("ac ");
        terms
    } else {
        let value = value(&words[3])?;
        if value <= 0.0 {
            return Err(format!("{} needs a value above 0", words[0]));
        }
        format!("{value:e}")
    };
    if !circuit.elements.insert(element.clone()) {
        return Err(format!("{} is defined twice", words[0]));
    }
    if circuit.elements.len() > MAX_ELEMENTS {
        return Err(format!("more than {MAX_ELEMENTS} elements"));
    }
    circuit.lines.push(format!("{element} {first} {second} {terms}"));
    circuit.nodes.extend([first, second]);
    Ok(())
}

fn parse(text: &str) -> Result<Circuit, String> {
    let mut lines: Vec<(usize, String)> = Vec::new();
    for (index, raw) in text.lines().enumerate().skip(1) {
        let line = raw.split(';').next().unwrap_or_default().trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        match (line.strip_prefix('+'), lines.last_mut()) {
            (Some(rest), Some((_, previous))) => {
                previous.push(' ');
                previous.push_str(rest);
            }
            (Some(_), None) => return Err(format!("line {}: a '+' line continues nothing", index + 1)),
            (None, _) => lines.push((index + 1, line.to_owned())),
        }
    }
    let title = words(text.lines().next().unwrap_or_default());
    if title.first().is_some_and(|word| word.starts_with('.')) || (!title.is_empty() && element(&mut Circuit::default(), 1, &title).is_ok()) {
        return Err("line 1: the first line is a title, which SPICE does not read; add a title line above it".to_owned());
    }
    let mut circuit = Circuit::default();
    let mut ended = false;
    for (line, content) in lines {
        let words = words(&content);
        let Some(first) = words.first().map(|word| word.to_ascii_lowercase()) else { continue };
        if ended {
            return Err(format!("line {line}: nothing but comments may follow .end"));
        }
        match first.as_str() {
            ".end" => ended = true,
            ".ac" | ".tran" | ".op" | ".dc" => circuit.analyses.push((line, words)),
            ".print" | ".plot" | ".probe" | ".save" | ".title" | ".meas" | ".measure" | ".four" => {
                circuit.ignored.insert(first);
            }
            ".control" | ".endc" | ".include" | ".inc" | ".lib" | ".csparam" | ".osdi" => {
                return Err(format!("line {line}: '{}' is refused: {RUNS_PROGRAMS}", words[0]));
            }
            ".model" | ".subckt" | ".ends" | ".param" | ".func" | ".global" => {
                return Err(format!("line {line}: '{}' is refused. {NEEDS_MODEL}; for a circuit that needs one, draw it in a schematic with simulation models and run `{SCHEMATIC_RUN}`", words[0]));
            }
            directive if directive.starts_with('.') => {
                return Err(format!("line {line}: '{}' is refused: a standalone netlist accepts only .ac, .tran, .op, .dc and .end. Remove it", words[0]));
            }
            _ => element(&mut circuit, line, &words).map_err(|error| format!("line {line}: {error}"))?,
        }
    }
    if circuit.elements.is_empty() {
        return Err("the netlist holds no element".to_owned());
    }
    if !circuit.nodes.contains("0") && !circuit.nodes.contains("gnd") {
        return Err("no element connects to ground (node 0)".to_owned());
    }
    Ok(circuit)
}

fn analysis(words: &[String], circuit: &Circuit) -> Result<Analysis, String> {
    let kind = words.first().map(|word| word.trim_start_matches('.').to_ascii_lowercase()).unwrap_or_default();
    let rest = words.get(1..).unwrap_or_default();
    let too_many = |points: f64| format!("the analysis asks for {points:.0} points; the limit is {MAX_POINTS:.0}");
    match (kind.as_str(), rest) {
        ("op", []) => Ok(Analysis::Op),
        ("ac", [sweep, points, start, stop]) => {
            let sweep = ["dec", "oct", "lin"].into_iter().find(|known| sweep.eq_ignore_ascii_case(known)).ok_or("the .ac sweep is dec, oct or lin")?;
            let points: u32 = points.parse().ok().filter(|&n| n > 0).ok_or("the .ac point count is a whole number above 0")?;
            let (start, stop) = (value(start)?, value(stop)?);
            if !circuit.ac_source {
                return Err(".ac needs a source with an AC value, such as 'V1 in 0 AC 1'".to_owned());
            }
            if start <= 0.0 || stop < start {
                return Err(".ac needs 0 < fstart <= fstop".to_owned());
            }
            let total = match sweep {
                "dec" => f64::from(points) * (stop / start).log10() + 1.0,
                "oct" => f64::from(points) * (stop / start).log2() + 1.0,
                _ => f64::from(points),
            };
            if total > MAX_POINTS {
                return Err(too_many(total));
            }
            Ok(Analysis::Ac { sweep, points, start, stop })
        }
        ("tran", [step, stop, optional @ ..]) if optional.len() <= 2 => {
            let (step, stop) = (value(step)?, value(stop)?);
            let start = optional.first().map_or(Ok(0.0), |word| value(word))?;
            let max = optional.get(1).map(|word| value(word)).transpose()?;
            if step <= 0.0 || start < 0.0 || stop <= start || max.is_some_and(|max| max <= 0.0) {
                return Err(".tran needs tstep > 0, 0 <= tstart < tstop and tmax > 0".to_owned());
            }
            let total = (stop / step).max(max.map_or(0.0, |max| stop / max));
            if total > MAX_POINTS {
                return Err(too_many(total));
            }
            if let Some((line, _)) = circuit.periods.iter().find(|(_, period)| stop / period > MAX_CYCLES) {
                return Err(format!("line {line}: the source repeats more than {MAX_CYCLES:.0} times before tstop"));
            }
            Ok(Analysis::Tran { step, stop, start, max })
        }
        ("dc", [source, start, stop, step]) => {
            let source = name(source)?;
            if !source.starts_with(['v', 'i']) || !circuit.elements.contains(&source) {
                return Err(format!(".dc sweeps a V or I source of the netlist, not '{source}'"));
            }
            let (start, stop, step) = (value(start)?, value(stop)?, value(step)?);
            let total = (stop - start) / step + 1.0;
            if !(total.is_finite() && total >= 1.0) {
                return Err(".dc needs a step that leads from start to stop".to_owned());
            }
            if total > MAX_POINTS {
                return Err(too_many(total));
            }
            Ok(Analysis::Dc { source, start, stop, step })
        }
        _ => Err("the analysis is '.ac dec|oct|lin N fstart fstop', '.tran tstep tstop [tstart [tmax]]', '.op' or '.dc SOURCE start stop step'".to_owned()),
    }
}

fn chosen(circuit: &Circuit, requested: Option<&str>) -> Result<Analysis, String> {
    if let Some(line) = requested {
        return analysis(&words(line), circuit).map_err(|error| format!("--analysis: {error}"));
    }
    match circuit.analyses.as_slice() {
        [(line, words)] => analysis(words, circuit).map_err(|error| format!("line {line}: {error}")),
        [] => Err("the netlist has no analysis line; give --analysis".to_owned()),
        several => {
            let lines: Vec<String> = several.iter().take(4).map(|(_, words)| words.join(" ")).collect();
            let rest = if several.len() > lines.len() { format!(" ({} more)", several.len() - lines.len()) } else { String::new() };
            Err(format!("Choose one analysis with --analysis. File options include {}{rest}", lines.join(" | ")))
        }
    }
}

fn signal(word: &str, circuit: &Circuit) -> Result<Signal, String> {
    let lower = word.trim().to_ascii_lowercase();
    let inner = |prefix: &str| lower.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(')'));
    if let Some((plus, minus)) = inner("v(").and_then(|pair| pair.split_once(',')) {
        let (plus, minus) = (plus.trim(), minus.trim());
        if minus.contains(',') || plus.is_empty() || minus.is_empty() {
            return Err(format!("Expected two nodes in '{word}'. Use V(plus,minus)."));
        }
        let mut errors = Vec::new();
        for node in [plus, minus] {
            if !matches!(node, "0" | "gnd") && !circuit.nodes.contains(node) {
                errors.push(unknown_signal(&format!("V({node})"), circuit));
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        return Ok(Signal { label: format!("V({plus},{minus})"), vector: format!("v({plus})"), reference: Some(format!("v({minus})")), unit: "V" });
    }
    if let Some(node) = inner("v(").filter(|node| !matches!(*node, "0" | "gnd") && circuit.nodes.contains(*node)) {
        return Ok(Signal { label: format!("V({node})"), vector: format!("v({node})"), reference: None, unit: "V" });
    }
    if let Some(element) = inner("i(").filter(|element| element.starts_with(['v', 'l']) && circuit.elements.contains(*element)) {
        return Ok(Signal { label: format!("I({element})"), vector: format!("i({element})"), reference: None, unit: "A" });
    }
    Err(unknown_signal(word, circuit))
}

fn probe(word: &str, circuit: &Circuit, analysis: Option<&Analysis>) -> Result<Probe, String> {
    let Some((output, input)) = word.split_once('/') else {
        return signal(word, circuit).map(Probe::Direct);
    };
    if analysis.is_some_and(|kind| !matches!(kind, Analysis::Ac { .. })) {
        return Err(format!("'{word}' needs an AC sweep. Use --analysis '.ac dec 100 10 1Meg' or request the voltages separately."));
    }
    if input.contains('/') || ![output, input].iter().all(|part| part.trim().to_ascii_lowercase().starts_with("v(")) {
        return Err(format!("Expected a voltage ratio in '{word}'. Use V(out)/V(in) or V(p,n)/V(in)."));
    }
    match (signal(output, circuit), signal(input, circuit)) {
        (Ok(output), Ok(input)) => Ok(Probe::Gain { output, input }),
        (Err(a), Err(b)) => Err(format!("{a}\n{b}")),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}

fn unknown_signal(word: &str, circuit: &Circuit) -> String {
    let lower = word.trim().to_ascii_lowercase();
    let voltages = circuit.nodes.iter().filter(|node| !matches!(node.as_str(), "0" | "gnd")).map(|n| format!("V({n})"));
    let currents = circuit.elements.iter().filter(|name| name.starts_with(['v', 'l'])).map(|n| format!("I({n})"));
    let mut choices: Vec<_> = voltages.filter(|_| !lower.starts_with("i(")).chain(currents.filter(|_| !lower.starts_with("v("))).collect();
    if choices.is_empty() {
        return format!("No match for '{word}'. V(node) needs a non-ground node. I(name) needs a voltage source or inductor.");
    }
    let wanted: String = lower.chars().take(35).collect();
    choices.sort_by_cached_key(|s| super::argparse::levenshtein(&wanted, &s.to_ascii_lowercase()));
    choices.truncate(3);
    format!("Unknown signal '{word}'. Try {}.", choices.join(", "))
}

fn render(circuit: &Circuit, analysis: &Analysis) -> String {
    format!("kelvin netlist\n{}\n{}\n.end\n", circuit.lines.join("\n"), analysis.line())
}

pub(super) fn degrees((re, im): (f64, f64)) -> f64 {
    im.atan2(re).to_degrees()
}

fn listed(found: &[Crossing], rising: bool, unit: &str) -> String {
    let frequencies: Vec<f64> = found.iter().filter(|crossing| crossing.rising == rising).map(|crossing| crossing.at).collect();
    if frequencies.is_empty() {
        return "none".to_owned();
    }
    let shown: Vec<String> = frequencies.iter().take(4).map(|f| format!("{} {unit}", format_g(*f))).collect();
    let more = if frequencies.len() > 4 { format!(" and {} more", frequencies.len() - 4) } else { String::new() };
    format!("{}{more}", shown.join(", "))
}

pub(super) fn ac_summary(label: &str, unit: &str, frequency: &[f64], values: &[(f64, f64)], brief: bool) -> String {
    let magnitude: Vec<f64> = values.iter().map(|(re, im)| re.hypot(*im)).collect();
    let peak = pick(&magnitude, std::cmp::Ordering::Greater);
    let last = magnitude.len() - 1;
    let db_unit = if unit == "V/V" { "" } else { unit };
    if magnitude[peak] == 0.0 {
        return format!("{label}: 0 {unit} at every frequency\n");
    }
    let found = crossings(frequency, &magnitude, magnitude[peak] / std::f64::consts::SQRT_2);
    let warning = if peak == 0 || peak == last {
        "  Peak at sweep edge. Crossings use the measured peak only. Extend the sweep to verify the passband.\n"
    } else {
        ""
    };
    if brief {
        let band = match band_edges(&found, peak) {
            (Some(lo), Some(hi)) => format!("width {} Hz", format_g(hi - lo)),
            (None, Some(_)) => "lower edge unresolved".to_owned(),
            (Some(_), None) => "upper edge unresolved".to_owned(),
            (None, None) => "both edges unresolved".to_owned(),
        };
        let gain = if unit == "V/V" {
            format!(" ({} dB), phase {} deg", format_g(magnitude_to_db(magnitude[peak])), format_g(degrees(values[peak])))
        } else {
            String::new()
        };
        return format!(
            "{label}: peak {} {unit}{gain} at {} Hz, half power rising {}, falling {}, {band}\n{warning}",
            format_g(magnitude[peak]), format_g(frequency[peak]), listed(&found, true, "Hz"), listed(&found, false, "Hz")
        );
    }
    let edge = if peak == 0 {
        ", first point of the sweep"
    } else if peak == last {
        ", last point of the sweep"
    } else {
        ""
    };
    let mut text = format!(
        "{label}: peak {} {unit} ({} dB{db_unit}) at {} Hz{edge}, phase {} deg\n",
        format_g(magnitude[peak]),
        format_g(magnitude_to_db(magnitude[peak])),
        format_g(frequency[peak]),
        format_g(degrees(values[peak])),
    );
    text.push_str(warning);
    text.push_str(&format!("  at {} Hz: {} {unit}; at {} Hz: {} {unit}\n", format_g(frequency[0]), format_g(magnitude[0]), format_g(frequency[last]), format_g(magnitude[last])));
    if found.is_empty() {
        text.push_str("  no -3 dB point inside the sweep\n");
    } else {
        let shown: Vec<String> = found.iter().take(4).map(|f| format!("{} Hz", format_g(f.at))).collect();
        let more = if found.len() > 4 { format!(" and {} more", found.len() - 4) } else { String::new() };
        text.push_str(&format!("  -3 dB from the peak, interpolated: {}{more}\n", shown.join(", ")));
    }
    text
}

pub(super) fn swept_summary(label: &str, unit: &str, axis: &[f64], values: &[f64], axis_unit: &str, brief: bool) -> String {
    let (low, high, last) = (pick(values, std::cmp::Ordering::Less), pick(values, std::cmp::Ordering::Greater), values.len() - 1);
    let at = |i: usize| format!("{} {unit} at {} {axis_unit}", format_g(values[i]), format_g(axis[i]));
    if brief {
        return format!("{label}: min {}; max {}; end {}\n", at(low), at(high), at(last));
    }
    format!("{label}: min {}; max {}; first {}; last {}; peak to peak {} {unit}\n", at(low), at(high), at(0), at(last), format_g(values[high] - values[low]))
}

pub(super) fn coordinates(unit: &str, requested: &[String]) -> Result<Vec<f64>, String> {
    if !requested.is_empty() && unit.is_empty() {
        return Err("--at needs a sweep. Omit --at for an operating point.".to_owned());
    }
    requested.iter().map(|word| {
        let si = word.strip_suffix("MHz").map(|value| format!("{value}MegHz"));
        number_with_unit(si.as_deref().unwrap_or(word), Some(unit))
            .ok_or_else(|| format!("--at '{word}' needs a number in {unit} for this sweep"))
    }).collect()
}

pub(super) enum Source {
    Sample,
    Interpolated { from: f64, to: f64 },
}

pub(super) fn reading_at(axis: &[f64], values: &[(f64, f64)], x: f64) -> Option<((f64, f64), Source)> {
    if let Some(i) = axis.iter().position(|&t| (x - t).abs() <= 1e-11 * t.abs().max(x.abs())) {
        return Some((values[i], Source::Sample));
    }
    let i = axis.array_windows().position(|&[a, b]| a.min(b) < x && x < a.max(b))?;
    let (a, b) = (axis[i], axis[i + 1]);
    let fraction = (x - a) / (b - a);
    let blend = |u: f64, v: f64| u * (1.0 - fraction) + v * fraction;
    let ((r, j), (s, k)) = (values[i], values[i + 1]);
    Some(((blend(r, s), blend(j, k)), Source::Interpolated { from: a, to: b }))
}

pub(super) fn outside_range(x: f64, axis: &[f64], axis_unit: &str) -> String {
    format!("--at {} {axis_unit} is outside the sampled range of {} to {} {axis_unit}. Extend the sweep or choose a point inside it.", format_g(x), format_g(axis[0]), format_g(axis[axis.len() - 1]))
}

pub(super) fn readings(label: &str, unit: &str, axis: &[f64], axis_unit: &str, values: &[(f64, f64)], at: &[f64]) -> Result<String, String> {
    let mut text = String::new();
    for &x in at {
        let ((re, im), source) = reading_at(axis, values, x).ok_or_else(|| outside_range(x, axis, axis_unit))?;
        let source = match source {
            Source::Sample => "sample".to_owned(),
            Source::Interpolated { from, to } => format!("interpolated from {} to {} {axis_unit}", format_g(from), format_g(to)),
        };
        let ac = axis_unit == "Hz";
        let value = if ac { re.hypot(im) } else { re };
        if !value.is_finite() {
            return Err(format!("{label} exceeded the numeric range at {} {axis_unit}", format_g(x)));
        }
        let phase = if ac && value > 0.0 {
            let db_unit = if unit == "V/V" { "" } else { unit };
            format!(" ({} dB{db_unit}), phase {} deg", format_g(magnitude_to_db(value)), format_g(degrees((re, im))))
        } else {
            String::new()
        };
        text.push_str(&format!("{label} at {} {axis_unit}: {} {unit}{phase} ({source})\n", format_g(x), format_g(value)));
    }
    Ok(text)
}

fn thresholds(analysis: &Analysis, signals: &[Probe], requested: &[String]) -> Result<Vec<f64>, String> {
    if !requested.is_empty() && matches!(analysis, Analysis::Op) {
        return Err("--cross needs a sweep. Omit --cross for an operating point.".to_owned());
    }
    requested.iter().map(|word| {
        let mut level = None;
        for probe in signals {
            let unit = match probe {
                Probe::Direct(signal) => signal.unit,
                Probe::Gain { .. } => "V/V",
            };
            level = Some(threshold_value(word, unit, matches!(analysis, Analysis::Ac { .. }))?);
        }
        level.ok_or_else(|| "--cross needs a signal".to_owned())
    }).collect()
}

pub(super) fn threshold_value(word: &str, unit: &str, ac: bool) -> Result<f64, String> {
    let value = number_with_unit(word, Some(unit))
        .ok_or_else(|| format!("--cross '{word}' needs a number in {unit}. Omit the unit for mixed signals."))?;
    if ac && value <= 0.0 {
        return Err("--cross needs a positive magnitude for AC".to_owned());
    }
    Ok(value)
}

pub(super) fn level_crossings(axis: &[f64], axis_unit: &str, values: &[(f64, f64)], level: f64) -> Vec<Crossing> {
    let ac = axis_unit == "Hz";
    let samples: Vec<_> = values.iter().map(|&(re, im)| if ac { re.hypot(im) } else { re }).collect();
    if ac {
        return crossings(axis, &samples, level);
    }
    samples.windows(2).enumerate().filter_map(|(index, pair)| {
        let rising = pair[1] >= level;
        if (pair[0] >= level) == rising {
            return None;
        }
        let fraction = (level - pair[0]) / (pair[1] - pair[0]);
        let at = axis[index] + fraction * (axis[index + 1] - axis[index]);
        Some(Crossing { index, at, rising })
    }).collect()
}

pub(super) fn transitions(label: &str, unit: &str, axis: &[f64], axis_unit: &str, values: &[(f64, f64)], levels: &[f64]) -> String {
    let mut text = String::new();
    for &level in levels {
        let found = level_crossings(axis, axis_unit, values, level);
        text.push_str(&format!("{label} at threshold {} {unit}: rising {}, falling {}\n", format_g(level), listed(&found, true, axis_unit), listed(&found, false, axis_unit)));
    }
    text
}

fn sweep_axis(results: &SimResults, analysis: &Analysis) -> Result<Vec<f64>, String> {
    if let Some(reason) = log_failure(&results.log) {
        return Err(format!("ngspice failed: {reason}"));
    }
    if !results.current_plot.starts_with(analysis.plot_prefix()) {
        let tail: Vec<&str> = results.log.lines().rev().take(4).collect();
        return Err(format!("ngspice produced no {} result: {}", analysis.plot_prefix(), tail.join(" | ")));
    }
    let axis_name = match analysis {
        Analysis::Ac { .. } => results.get_x_axis(SimType::Ac),
        Analysis::Tran { .. } => results.get_x_axis(SimType::Tran),
        Analysis::Dc { .. } => results.get_x_axis(SimType::Dc),
        Analysis::Op => String::new(),
    };
    let axis = if axis_name.is_empty() { Vec::new() } else { results.get_real_vector(&axis_name, None) };
    if !matches!(analysis, Analysis::Op) && axis.is_empty() {
        return Err("ngspice returned no sweep points".to_owned());
    }
    if let (Analysis::Tran { stop, .. }, Some(&end)) = (analysis, axis.last())
        && end < stop * (1.0 - 1e-6)
    {
        return Err(format!("ngspice stopped at {} s, before tstop {} s", format_g(end), format_g(*stop)));
    }
    Ok(axis)
}

fn samples(results: &SimResults, expected: usize, vector: &str) -> Result<Vec<(f64, f64)>, String> {
    if matches!(vector, "v(0)" | "v(gnd)") {
        return Ok(vec![(0.0, 0.0); expected]);
    }
    let values = results.get_complex_vector(vector, None);
    if values.len() != expected || values.iter().any(|(re, im)| !re.is_finite() || !im.is_finite()) {
        return Err(format!("ngspice returned no usable data for {vector}"));
    }
    Ok(values)
}

fn read_signal(results: &SimResults, expected: usize, signal: &Signal) -> Result<Vec<(f64, f64)>, String> {
    let mut values = samples(results, expected, &signal.vector)?;
    if let Some(reference) = &signal.reference {
        for ((re, im), (r, i)) in values.iter_mut().zip(samples(results, expected, reference)?) {
            *re -= r;
            *im -= i;
            if !re.is_finite() || !im.is_finite() {
                return Err(format!("{} exceeded the numeric range", signal.label));
            }
        }
    }
    Ok(values)
}

fn gain_samples(results: &SimResults, expected: usize, axis: &[f64], output: &Signal, input: &Signal) -> Result<Vec<(f64, f64)>, String> {
    let mut values = read_signal(results, expected, output)?;
    for ((sample, (re, im)), &hz) in values.iter_mut().zip(read_signal(results, expected, input)?).zip(axis) {
        let scale = re.abs().max(im.abs());
        if scale == 0.0 {
            return Err(format!("Gain is undefined because {} is zero at {} Hz. Check the input nodes or choose a different reference.", input.label, format_g(hz)));
        }
        let (a, b) = (sample.0 / scale, sample.1 / scale);
        let (c, d) = (re / scale, im / scale);
        let norm = c * c + d * d;
        *sample = ((a * c + b * d) / norm, (b * c - a * d) / norm);
        if !sample.0.hypot(sample.1).is_finite() {
            return Err(format!("Gain exceeded the numeric range at {} Hz", format_g(hz)));
        }
    }
    Ok(values)
}

fn measure(results: &SimResults, analysis: &Analysis, signals: &[Probe], brief: bool, at: &[f64], levels: &[f64]) -> Result<String, String> {
    let axis = sweep_axis(results, analysis)?;
    let axis_unit = analysis.axis_unit();
    let mut text = match analysis {
        Analysis::Op => "DC operating point\n".to_owned(),
        _ => {
            let kind = match analysis {
                Analysis::Ac { .. } => "AC".to_owned(),
                Analysis::Dc { source, .. } => format!("DC sweep of {source}"),
                _ => "Transient".to_owned(),
            };
            format!("{kind}: {} points from {} to {} {axis_unit}\n", axis.len(), format_g(axis[0]), format_g(axis[axis.len() - 1]))
        }
    };
    let expected = if matches!(analysis, Analysis::Op) { 1 } else { axis.len() };
    for probe in signals {
        let signal = match probe {
            Probe::Direct(signal) => signal,
            Probe::Gain { output, input } => {
                let values = gain_samples(results, expected, &axis, output, input)?;
                let label = format!("{}/{}", output.label, input.label);
                if (at.is_empty() && levels.is_empty()) || brief {
                    text.push_str(&ac_summary(&label, "V/V", &axis, &values, brief));
                }
                if !at.is_empty() {
                    text.push_str(&readings(&label, "V/V", &axis, axis_unit, &values, at)?);
                }
                if !levels.is_empty() {
                    text.push_str(&transitions(&label, "V/V", &axis, axis_unit, &values, levels));
                }
                continue;
            }
        };
        let values = read_signal(results, expected, signal)?;
        if !levels.is_empty() {
            text.push_str(&transitions(&signal.label, signal.unit, &axis, axis_unit, &values, levels));
        }
        if (at.is_empty() && levels.is_empty()) || brief {
            match analysis {
                Analysis::Ac { .. } => text.push_str(&ac_summary(&signal.label, signal.unit, &axis, &values, brief)),
                Analysis::Op => text.push_str(&format!("{}: {} {}\n", signal.label, format_g(values[0].0), signal.unit)),
                _ => {
                    let real: Vec<_> = values.iter().map(|&(re, _)| re).collect();
                    text.push_str(&swept_summary(&signal.label, signal.unit, &axis, &real, axis_unit, brief));
                }
            }
        }
        if !at.is_empty() {
            text.push_str(&readings(&signal.label, signal.unit, &axis, axis_unit, &values, at)?);
        }
    }
    Ok(text)
}

fn measure_json(results: &SimResults, analysis: &Analysis, signals: &[Probe], at: &[f64], levels: &[f64]) -> Result<Vec<serde_json::Value>, String> {
    let axis = sweep_axis(results, analysis)?;
    let expected = if matches!(analysis, Analysis::Op) { 1 } else { axis.len() };
    let request = json::Request { axis: &axis, axis_unit: analysis.axis_unit(), at, levels };
    Ok(signals
        .iter()
        .map(|probe| {
            let (label, unit, values) = match probe {
                Probe::Direct(signal) => (signal.label.clone(), signal.unit, read_signal(results, expected, signal)),
                Probe::Gain { output, input } => (format!("{}/{}", output.label, input.label), "V/V", gain_samples(results, expected, &axis, output, input)),
            };
            match values {
                Err(message) => json::failed_signal(&label, unit, &message),
                Ok(values) if matches!(analysis, Analysis::Op) => json::operating_point(&label, unit, values[0].0),
                Ok(values) => json::swept(&label, unit, &values, &request),
            }
        })
        .collect())
}

fn simulate(netlist: String, timeout: Duration) -> Result<SimResults, String> {
    let unavailable = |cause: String| format!("Simulator unavailable: {}. No simulation ran and nothing was estimated. Set KELVIN_NGSPICE to the ngspice shared library.", cause.trim_end_matches('.'));
    let ngspice = Ngspice::locate().map_err(|error| unavailable(error.into()))?;
    ngspice.run(&Session { netlist, timeout: Some(timeout), ..Session::default() }).map_err(|error| format!("ngspice: {error}"))
}

#[derive(Debug, PartialEq)]
struct SimArgs {
    file: String,
    signals: Vec<String>,
    at: Vec<String>,
    cross: Vec<String>,
    analysis: Option<String>,
    timeout: u64,
    brief: bool,
    json: bool,
}

fn arguments(argv: &[String]) -> Result<Option<SimArgs>, String> {
    if argv.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(None);
    }
    let Some(("netlist", rest)) = argv.split_first().map(|(command, rest)| (command.as_str(), rest)) else {
        return Err("expected 'netlist' after 'sim'".to_owned());
    };
    let mut args = SimArgs { file: String::new(), signals: Vec::new(), at: Vec::new(), cross: Vec::new(), analysis: None, timeout: 10, brief: false, json: false };
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        let mut given = || rest.next().cloned().ok_or_else(|| format!("{arg}: expected one argument"));
        match arg.as_str() {
            "--signal" => args.signals.push(given()?),
            "--cross" if args.cross.len() < 8 => args.cross.push(given()?),
            "--cross" => return Err("give --cross at most 8 times".to_owned()),
            "--at" if args.at.len() < 8 => args.at.push(given()?),
            "--at" => return Err("give --at at most 8 times".to_owned()),
            "--analysis" if args.analysis.is_none() => args.analysis = Some(given()?),
            "--brief" if !args.brief => args.brief = true,
            "--json" if !args.json => args.json = true,
            "--timeout" => args.timeout = given()?.parse().ok().filter(|seconds| (1..=30).contains(seconds)).ok_or("--timeout: 1 to 30 seconds")?,
            other if !other.starts_with('-') && args.file.is_empty() => args.file = other.to_owned(),
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    if args.file.is_empty() {
        return Err("FILE is missing".to_owned());
    }
    if !(1..=MAX_SIGNALS).contains(&args.signals.len()) {
        return Err(format!("give --signal 1 to {MAX_SIGNALS} times, such as --signal 'V(out)'"));
    }
    Ok(Some(args))
}

fn read(file: &str) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("cannot read {file}: {error}");
    if !std::fs::metadata(file).map_err(failed)?.is_file() {
        return Err(format!("{file} is not a regular file"));
    }
    let mut text = String::new();
    std::fs::File::open(file).map_err(failed)?.take(MAX_BYTES + 1).read_to_string(&mut text).map_err(failed)?;
    if text.len() as u64 > MAX_BYTES {
        return Err(format!("{file} is larger than {MAX_BYTES} bytes"));
    }
    Ok(text)
}

fn prepare(text: &str, args: &SimArgs) -> Result<(Circuit, Analysis, Vec<Probe>), String> {
    let circuit = parse(text)?;
    let analysis = chosen(&circuit, args.analysis.as_deref());
    let mut signals = Vec::new();
    let mut errors = Vec::new();
    for word in &args.signals {
        match probe(word, &circuit, analysis.as_ref().ok()) {
            Ok(signal) => signals.push(signal),
            Err(problem) => errors.push(problem),
        }
    }
    match analysis {
        Ok(analysis) if errors.is_empty() => Ok((circuit, analysis, signals)),
        choice => Err(choice.err().into_iter().chain(errors).collect::<Vec<_>>().join("\n")),
    }
}

pub fn run(argv: &[String]) -> Outcome {
    let mut out = Outcome::default();
    let args = match arguments(argv) {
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
    let as_json = args.json;
    if let Err(refused) = shell_allows_programs("kelvin sim netlist") {
        json::refuse(&mut out, as_json, ERR_ARGS, &refused);
        return out;
    }
    let (circuit, analysis, signals) = match read(&args.file).and_then(|text| prepare(&text, &args)) {
        Ok(prepared) => prepared,
        Err(error) => {
            json::refuse(&mut out, as_json, ERR_INVALID_INPUT_FILE, &error);
            return out;
        }
    };
    let (at, levels) = match coordinates(analysis.axis_unit(), &args.at).and_then(|at| {
        thresholds(&analysis, &signals, &args.cross).map(|levels| (at, levels))
    }) {
        Ok(points) => points,
        Err(error) => {
            json::refuse(&mut out, as_json, ERR_ARGS, &error);
            return out;
        }
    };
    let ignored = (!circuit.ignored.is_empty()).then(|| format!("Ignored: {}", circuit.ignored.iter().cloned().collect::<Vec<_>>().join(" ")));
    let simulated = simulate(render(&circuit, &analysis), Duration::from_secs(args.timeout));
    if as_json {
        match simulated.and_then(|results| measure_json(&results, &analysis, &signals, &at, &levels)) {
            Ok(entries) => {
                let (text, ok) = json::reply("kelvin sim netlist", json::analysis(analysis.plot_prefix(), &analysis.line(), analysis.axis_unit()), entries, ignored.into_iter().collect());
                out.out(&text);
                out.code = if ok { 0 } else { ERR_UNKNOWN };
            }
            Err(error) => json::refuse(&mut out, true, ERR_UNKNOWN, &error),
        }
        return out;
    }
    match simulated.and_then(|results| measure(&results, &analysis, &signals, args.brief, &at, &levels)) {
        Ok(mut text) => {
            if let Some(ignored) = ignored {
                text.push_str(&format!("{ignored}\n"));
            }
            out.out(&text);
        }
        Err(error) => {
            out.err(&error);
            out.code = ERR_UNKNOWN;
        }
    }
    out
}

#[cfg(test)]
#[path = "sim_netlist_tests.rs"]
mod tests;
