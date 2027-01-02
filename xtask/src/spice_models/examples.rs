use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::path::Path;
use std::time::Duration;

use kelvin_engine::sim::Reporter;
use kelvin_engine::sim::includes::{LibLines, inline};
use kelvin_engine::sim::generator::{SpiceGenerator, SpiceItem};
use kelvin_engine::sim::lib_mgr::{SimLibMgr, sim_environment};
use kelvin_engine::sim::model::{SIM_PINS_FIELD, SimField};
use kelvin_engine::sim::simulator::ngspice::{CompatibilityMode, Ngspice, Session, SimResults};

use super::corpus::{Entry, Example, Files, points};
use super::pspice_data;

const BAND: f64 = 0.05;
const MOST_OUTSIDE: f64 = 0.02;
const LOCKED: &str = "is locked to";

struct Device {
    include: String,
    model_line: String,
    item: SpiceItem,
    model: kelvin_engine::sim::model::SimModel,
}

fn device(entry: &Entry, files: &Files) -> Result<Device, String> {
    let mut manager = SimLibMgr::new(Some(files.folder.clone()), sim_environment(&BTreeMap::new(), Some(&files.folder)));
    let mut reporter = Reporter::default();
    let library = files.library.file_name().and_then(|name| name.to_str()).expect("the library has a name");
    manager.create_library_model(library, entry.model, &[], None, 0, &[], &mut reporter).map_err(|error| error.to_string())?;
    if reporter.has_error() {
        return Err(reporter.text());
    }
    let names: Vec<String> = manager.libraries.values().find_map(|library| library.find_model(entry.model)).map(|model| if model.get_pin_count() > 0 { model.get_pins().iter().map(|pin| pin.model_pin_name.clone()).collect() } else { model.get_pin_names().into_iter().filter(|name| !name.starts_with('<')).collect() }).unwrap_or_default();
    let numbers: Vec<String> = (1..=names.len()).map(|number| number.to_string()).collect();
    let pins = numbers.iter().zip(&names).map(|(number, name)| format!("{number}={name}")).collect::<Vec<_>>().join(" ");
    let fields = [SimField::new("Sim.Library", library), SimField::new("Sim.Name", entry.model), SimField::new(SIM_PINS_FIELD, &pins)];
    let found = manager.create_library_model(library, entry.model, &fields, None, 0, &numbers, &mut reporter).map_err(|error| error.to_string())?;
    if reporter.has_error() {
        return Err(reporter.text());
    }
    let mut item = SpiceItem { ref_name: "1".into(), pin_numbers: numbers, base_model_name: found.name, ..SpiceItem::default() };
    item.model_name = SpiceGenerator::new(&found.model).model_name(&item);
    let include = format!(".include \"{}\"\n", files.library.display());
    Ok(Device { include, model_line: SpiceGenerator::new(&found.model).model_line(&item), item, model: found.model })
}

impl Device {
    fn deck(&self, nodes: &[&str], circuit: &str) -> Result<String, String> {
        if nodes.len() != self.item.pin_numbers.len() {
            return Err(format!("the model has {} pins, the example {}", self.item.pin_numbers.len(), nodes.len()));
        }
        let item = SpiceItem { pin_net_names: nodes.iter().map(|node| (*node).to_owned()).collect(), ..self.item.clone() };
        Ok(format!(".title example\n{}{}{circuit}{}.end\n", self.include, self.model_line, SpiceGenerator::new(&self.model).item_line(&item)))
    }
}

fn simulate(netlist: String, folder: &Path) -> Result<SimResults, String> {
    let ngspice = Ngspice::locate().map_err(|error| error.to_string())?;
    let before = CompatibilityMode::LtPspice.setting_commands();
    let netlist = inline(&netlist, Some(folder), LibLines::of(&before)).map_err(|error| error.to_string())?;
    let session = Session { before, netlist, input_dir: Some(folder.to_owned()), timeout: Some(Duration::from_secs(200)), ..Session::default() };
    let results = ngspice.run(&session).map_err(|error| error.to_string())?;
    Ok(results)
}

fn complaint(log: &str) -> String {
    let wanted = ["error", "unknown", "can't", "cannot", "unable", "singular", "too small", "aborted", "no such", "undefined", "fatal"];
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|line| wanted.iter().any(|word| line.to_lowercase().contains(word))).take(3).collect();
    if lines.is_empty() { "no result and no message".to_owned() } else { lines.join(" | ") }
}

fn joined(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim_end) {
        match (line.strip_prefix('+'), lines.last_mut()) {
            (Some(rest), Some(last)) => {
                last.push(' ');
                last.push_str(rest);
            }
            _ => lines.push(line.to_owned()),
        }
    }
    lines
}

// Forced by ngspice: a node named `gnd` is node 0, and in PSpice it is a node of its own.
fn plain(node: &str) -> String {
    if node.eq_ignore_ascii_case("gnd") {
        return "GND_".to_owned();
    }
    node.to_uppercase().chars().map(|c| if c == '+' { 'P' } else if c == '-' { 'N' } else if c.is_alphanumeric() { c } else { '_' }).collect()
}

fn nodes_of(words: &[&str]) -> usize {
    match words[0].chars().next().map(|c| c.to_ascii_uppercase()) {
        Some('X') => words.len() - 2,
        Some('E' | 'G') => 4,
        _ => 2,
    }
}

struct Bench {
    circuit: String,
    device_nodes: Vec<String>,
    free: BTreeMap<String, String>,
}

fn bench(netlist: &str) -> Result<Bench, String> {
    let mut bench = Bench { circuit: String::new(), device_nodes: Vec::new(), free: BTreeMap::new() };
    let mut links = Vec::new();
    for line in joined(netlist).iter().filter(|line| line.starts_with(|c: char| c.is_ascii_alphabetic())) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 3 {
            return Err(format!("incomplete example line {line}"));
        }
        let count = nodes_of(&words);
        if count >= words.len() {
            return Err(format!("missing connection in {line}"));
        }
        let nodes: Vec<String> = words[1..=count].iter().map(|node| plain(node)).collect();
        bench.free.extend(words[1..=count].iter().filter(|node| **node != "0").map(|node| (node.to_uppercase(), plain(node))));
        if words[0].starts_with(['X', 'x']) {
            if !bench.device_nodes.is_empty() {
                return Err("the example uses multiple subcircuits".into());
            }
            bench.device_nodes = nodes;
            continue;
        }
        if words[0].starts_with(['V', 'v']) {
            links.push((nodes[0].clone(), nodes[1].clone()));
        }
        bench.circuit.push_str(&format!("{} {} {}\n", plain(words[0]), nodes.join(" "), words[count + 1..].join(" ")));
    }
    let mut held = BTreeSet::from(["0".to_owned()]);
    while let Some((a, b)) = links.iter().find(|(a, b)| held.contains(a) != held.contains(b)) {
        held.extend([a.clone(), b.clone()]);
    }
    bench.free.retain(|_, node| !held.contains(node));
    if bench.device_nodes.is_empty() { Err("the netlist has no subcircuit".into()) } else { Ok(bench) }
}

fn number(text: &str) -> Option<f64> {
    text.starts_with(|c: char| c.is_ascii_digit() || c == '.').then(|| kelvin_engine::sim::spice_value::SpiceValue::parse(text).to_double())
}

struct Analysis {
    command: String,
    logarithmic: bool,
}

fn analysis(profile: &str, gear_steps: Option<u32>) -> Result<Analysis, String> {
    let line = joined(profile).into_iter().find(|line| [".tran", ".ac"].iter().any(|word| line.to_lowercase().starts_with(word))).ok_or("the profile has no analysis")?;
    let words: Vec<&str> = line.split_whitespace().collect();
    if words[0].eq_ignore_ascii_case(".ac") {
        return Ok(Analysis { command: line.clone(), logarithmic: true });
    }
    let times: Vec<f64> = words[1..].iter().map_while(|word| number(word)).collect();
    let stop = *times.get(1).ok_or("the profile has no stop time")?;
    let step = stop / f64::from(gear_steps.unwrap_or(1000));
    let most = times.get(3).copied().unwrap_or(f64::INFINITY).min(step);
    let solver = if gear_steps.is_some() { ".options method=gear maxord=2\n" } else { "" };
    let skip = if words.iter().any(|word| word.eq_ignore_ascii_case("skipbp")) { " uic" } else { "" };
    Ok(Analysis { command: format!("{solver}.tran {step:e} {stop:e} 0 {most:e}{skip}"), logarithmic: false })
}

fn at(x: &[f64], y: &[f64], wanted: f64) -> f64 {
    let after = x.partition_point(|x| *x < wanted);
    if after == 0 {
        return y[0];
    }
    if after == x.len() {
        return y[after - 1];
    }
    let (x0, x1) = (x[after - 1], x[after]);
    if x1 == x0 { y[after] } else { y[after - 1] + (y[after] - y[after - 1]) * (wanted - x0) / (x1 - x0) }
}

fn outside(sweep: &[f64], theirs: &[f64], ours: &[f64], scale: f64) -> (f64, f64) {
    let misses: Vec<f64> = theirs.iter().zip(ours).map(|(a, b)| (a - b).abs() / scale).collect();
    let span = sweep[sweep.len() - 1] - sweep[0];
    let out: f64 = (1..sweep.len()).map(|i| (sweep[i] - sweep[i - 1]) * (f64::from(misses[i] > BAND) + f64::from(misses[i - 1] > BAND)) / 2.0).sum();
    (out / span, misses.iter().copied().fold(0.0, f64::max))
}

type Outcome = Result<(bool, String, Vec<String>), String>;

fn waveform(entry: &Entry, files: &Files, setup: &str, [netlist, profile, data]: [&str; 3]) -> Outcome {
    let text = |name: &str| files.member(name).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    let bench = bench(&text(netlist)?)?;
    let mut nodes: Vec<&str> = bench.device_nodes.iter().map(String::as_str).collect();
    let mut gear = None;
    match setup.split_whitespace().collect::<Vec<_>>().as_slice() {
        ["waveform"] => {}
        ["waveform", "gear", steps] => {
            gear = Some(steps.parse().ok().filter(|&n| n > 0).ok_or("invalid step count")?);
        }
        ["waveform", "pins", pins @ ..] => {
            let order = pins.iter().map(|v| v.parse::<usize>()).collect::<Result<Vec<_>, _>>().map_err(|_| "invalid pin number")?;
            if order.len() != nodes.len() || !order.iter().copied().collect::<BTreeSet<_>>().into_iter().eq(1..=nodes.len()) {
                return Err("the pin order must include each example pin once".into());
            }
            nodes = order.iter().map(|i| nodes[i - 1]).collect();
        }
        _ => return Err(format!("unknown waveform setup {setup}")),
    }
    let analysis = analysis(&text(profile)?, gear)?;
    let theirs = pspice_data::read(files.member(data)?).ok_or("the waveform file cannot be read")?;
    if theirs.sweep.len() < 2 || theirs.sweep.last() <= theirs.sweep.first() || theirs.sweep.iter().any(|x| !x.is_finite()) || !theirs.sweep.is_sorted() {
        return Err("invalid reference sweep".into());
    }
    let deck = device(entry, files)?.deck(&nodes, &format!("{}{}\n", bench.circuit, analysis.command))?;
    let results = simulate(deck, &files.folder)?;
    let axis = results.get_real_vector(if analysis.logarithmic { "frequency" } else { "time" }, None);
    let end = theirs.sweep[theirs.sweep.len() - 1];
    if axis.last().is_none_or(|last| *last < end * 0.999) {
        return Err(format!("it stopped at {:e} of {end:e}: {}", axis.last().copied().unwrap_or(0.0), complaint(&results.log)));
    }
    if !axis.is_sorted() || axis.iter().any(|x| !x.is_finite()) {
        return Err("invalid simulation sweep".into());
    }
    let scaled = |values: &[f64]| if analysis.logarithmic { values.iter().map(|value| value.max(1e-30).log10()).collect() } else { values.to_vec() };
    let (x, sweep) = (scaled(&axis), scaled(&theirs.sweep));
    let size = |values: &[f64]| values.iter().fold(0.0_f64, |most, value| most.max(value.abs()));
    let largest = theirs.by_name.iter().filter(|(name, _)| name.starts_with("V(")).map(|(_, values)| size(values)).fold(0.0, f64::max);
    let mut rows = Vec::new();
    let (mut worst, mut right) = (0.0_f64, true);
    for (shown, node) in &bench.free {
        let Some(wanted) = theirs.by_name.get(&format!("V({shown})")) else { continue };
        let own = results.get_real_vector(&format!("v({})", node.to_lowercase()), None);
        if own.len() != x.len() {
            return Err(format!("the run has no V({shown}): {}", complaint(&results.log)));
        }
        if wanted.iter().chain(&own).any(|v| !v.is_finite()) {
            return Err(format!("non-finite sample in V({shown})"));
        }
        let range = wanted.iter().copied().fold(f64::MIN, f64::max) - wanted.iter().copied().fold(f64::MAX, f64::min);
        let scale = if range > 0.01 * size(wanted) { range } else { size(wanted) }.max(largest * 1e-3);
        let ours: Vec<f64> = sweep.iter().map(|wanted| at(&x, &own, *wanted)).collect();
        let (out, most) = outside(&sweep, wanted, &ours, scale);
        let good = out <= MOST_OUTSIDE;
        (worst, right) = (worst.max(out), right && good);
        rows.push(format!("V({shown})\trange {range:.4}\toutside {:.2} %\tmost {:.1} %\t{}", out * 100.0, most * 100.0, if good { "yes" } else { "no" }));
    }
    if rows.is_empty() {
        return Err("no node of the example can be compared".into());
    }
    let settings = setup.strip_prefix("waveform ").map(|what| format!("{what}, ")).unwrap_or_default();
    Ok((right, format!("{settings}{} nodes, at most {:.2} % of the sweep outside {:.0} %", rows.len(), worst * 100.0, BAND * 100.0), rows))
}

fn conditions(text: &str) -> (BTreeMap<&str, f64>, f64) {
    let given = text.split(' ').filter_map(|word| word.split_once('=')).map(|(name, value)| (name, value.parse().expect("a number"))).collect();
    (given, if text.ends_with(" p") { -1.0 } else { 1.0 })
}

fn last(results: &SimResults, name: &str) -> Result<f64, String> {
    results.get_real_vector(name, None).last().copied().filter(|value| value.is_finite()).ok_or_else(|| complaint(&results.log))
}

fn susceptance(results: &SimResults, source: &str) -> Result<f64, String> {
    results.get_complex_vector(&format!("i({source})"), None).last().map(|(_, im)| im.abs()).ok_or_else(|| complaint(&results.log))
}

fn crossing(x: &[f64], y: &[f64], level: f64) -> Option<f64> {
    (1..y.len()).find(|&i| y[i - 1] < level && y[i] >= level).map(|i| x[i - 1] + (x[i] - x[i - 1]) * (level - y[i - 1]) / (y[i] - y[i - 1]))
}

fn measure(device: &Device, folder: &Path, roles: &[&str], quantity: &str, text: &str) -> Result<f64, String> {
    let (given, sign) = conditions(text);
    let value = |name: &str| given[name];
    let signed = |name: &str| sign * given[name];
    let run = |map: &[(&str, &str)], circuit: String| {
        let nodes: Vec<&str> = roles.iter().map(|role| map.iter().find(|(name, _)| name == role).map_or("t", |(_, node)| *node)).collect();
        let ambient = if roles.contains(&"T") { "VTEMP t 0 25\n" } else { "" };
        simulate(device.deck(&nodes, &format!(".temp 25\n{ambient}{circuit}\n"))?, folder)
    };
    let mos = [("D", "d"), ("G", "g"), ("S", "0")];
    let diode = [("A", "a"), ("K", "0")];
    let bipolar = [("C", "c"), ("B", "b"), ("E", "0")];
    let omega = TAU * 1e6;
    match quantity {
        "vth" => last(&run(&[("D", "d"), ("G", "d"), ("S", "0")], format!("I1 0 d {}\n.op", signed("id")))?, "v(d)").map(|v| v * sign),
        "rds" => last(&run(&mos, format!("V1 g 0 {}\nI1 0 d {}\n.op", signed("vgs"), signed("id")))?, "v(d)").map(|v| v * sign / value("id")),
        "vsd" => last(&run(&[("D", "0"), ("G", "s"), ("S", "s")], format!("I1 0 s {}\n.op", signed("is")))?, "v(s)").map(|v| v * sign),
        "gfs" => {
            let results = run(&mos, format!("V1 g 0 0\nV2 d 0 {}\n.dc V1 0 {} {}", signed("vds"), 12.0 * sign, 0.002 * sign))?;
            let gate: Vec<f64> = (0..).map(|step| f64::from(step) * 0.002).take(results.get_real_vector("i(v2)", None).len()).collect();
            let drain: Vec<f64> = results.get_real_vector("i(v2)", None).iter().map(|i| -i * sign).collect();
            let low = crossing(&gate, &drain, value("id") * 0.98).ok_or_else(|| complaint(&results.log))?;
            let high = crossing(&gate, &drain, value("id") * 1.02).ok_or_else(|| complaint(&results.log))?;
            Ok(value("id") * 0.04 / (high - low))
        }
        "ciss" => susceptance(&run(&mos, format!("V1 g 0 0 AC 1\nV2 d 0 {}\n.ac lin 1 1meg 1meg", signed("vds")))?, "v1").map(|b| b / omega),
        "coss" => susceptance(&run(&mos, format!("V1 g 0 0\nV2 d 0 {} AC 1\n.ac lin 1 1meg 1meg", signed("vds")))?, "v2").map(|b| b / omega),
        "crss" => susceptance(&run(&mos, format!("V1 g 0 0\nV2 d 0 {} AC 1\n.ac lin 1 1meg 1meg", signed("vds")))?, "v1").map(|b| b / omega),
        "qg" => {
            let clamp = if sign > 0.0 { "D1 d s1 DCL" } else { "D1 s1 d DCL" };
            let circuit = format!("I1 0 g PULSE(0 {} 1u 1n 1n 1 2)\nR1 g 0 1e9\nV1 s1 0 {}\nI2 s1 d {}\n{clamp}\n.model DCL D(IS=1e-12 N=0.05)\n.tran 50n 400u 0 50n", 1e-3 * sign, signed("vds"), signed("id"));
            let results = run(&mos, circuit)?;
            let gate: Vec<f64> = results.get_real_vector("v(g)", None).iter().map(|v| v * sign).collect();
            crossing(&results.get_real_vector("time", None), &gate, value("vgs")).map(|time| (time - 1e-6) * 1e-3).ok_or_else(|| complaint(&results.log))
        }
        "vf" => last(&run(&diode, format!("I1 0 a {}\n.op", value("if")))?, "v(a)"),
        "vz" => last(&run(&[("A", "0"), ("K", "k")], format!("I1 0 k {}\n.op", value("iz")))?, "v(k)"),
        "cj" => susceptance(&run(&diode, format!("V1 a 0 {} AC 1\n.ac lin 1 1meg 1meg", -value("vr")))?, "v1").map(|b| b / omega),
        "hfe" => {
            let results = run(&bipolar, format!("I1 0 c {}\nE1 e1 0 c ref 1e4\nV1 ref 0 {}\nV2 e1 b 0\n.op", value("ic"), value("vce")))?;
            last(&results, "i(v2)").map(|base| value("ic") / base)
        }
        "vcesat" | "vbesat" => {
            let results = run(&bipolar, format!("I1 0 c {}\nI2 0 b {}\n.op", value("ic"), value("ib")))?;
            last(&results, if quantity == "vcesat" { "v(c)" } else { "v(b)" })
        }
        "z" | "c" => {
            let results = run(&diode, format!("I1 0 a 0 AC 1\nR1 a 0 1e9\n.ac lin 1 {0:e} {0:e}", value("f")))?;
            let (re, im) = results.get_complex_vector("v(a)", None).last().copied().ok_or_else(|| complaint(&results.log))?;
            Ok(if quantity == "z" { re.hypot(im) } else { -1.0 / (TAU * value("f") * im) })
        }
        other => Err(format!("no circuit measures {other}")),
    }
}

fn values(entry: &Entry, files: &Files, roles: &[&str]) -> Outcome {
    let device = device(entry, files)?;
    let mut rows = Vec::new();
    let mut good = 0;
    let mut errors = BTreeSet::new();
    for point in points(entry.id) {
        let (shown, inside) = match measure(&device, &files.folder, roles, point.quantity, point.conditions) {
            Ok(value) => (format!("{value:.4e}"), (point.low..=point.high).contains(&value)),
            Err(error) => {
                errors.insert(error);
                ("none".to_owned(), false)
            }
        };
        good += usize::from(inside);
        rows.push(format!("{} {}\t{:.4e} to {:.4e}\t{shown}\t{}", point.quantity, point.conditions, point.low, point.high, if inside { "yes" } else { "no" }));
    }
    if errors.len() == 1 && rows.iter().all(|row| row.contains("\tnone\t")) {
        return Err(errors.into_iter().next().unwrap_or_default());
    }
    let detail = errors.into_iter().fold(format!("{good} of {} values", rows.len()), |detail, error| format!("{detail}; {error}"));
    Ok((good == rows.len(), detail, rows))
}

pub(super) fn run(entry: &Entry, files: &Files) -> (&'static str, String, Vec<String>) {
    let outcome = match &entry.example {
        Example::Locked => {
            return match device(entry, files) {
                Err(told) if told.contains(LOCKED) => ("locked", told, Vec::new()),
                Err(told) => ("unnamed", told, Vec::new()),
                Ok(_) => ("unnamed", "Kelvin loads it and says nothing".into(), Vec::new()),
            };
        }
        Example::Waveform { setup, netlist, profile, data } => waveform(entry, files, setup, [netlist, profile, data]),
        Example::Points(roles) => values(entry, files, roles),
    };
    match outcome {
        Ok((true, detail, rows)) => ("match", detail, rows),
        Ok((false, detail, rows)) => ("differs", detail, rows),
        Err(told) => (if told.contains(LOCKED) { "locked" } else { "fails" }, told, Vec::new()),
    }
}
