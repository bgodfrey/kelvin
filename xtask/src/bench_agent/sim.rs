use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::grade::Kicad;
use super::prng::Rng;
use super::spec::{Draft, Expect, Job, Seeding};
use crate::bench_ax::Verdict;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    RcLowPass,
    RcHighPass,
    RlcSeries,
}

#[derive(Serialize, Deserialize)]
pub struct Wanted {
    pub kind: Kind,
    pub resistance: f64,
    pub capacitance: f64,
    pub inductance: f64,
    pub answer_hz: f64,
}

const RESISTORS: [f64; 8] = [470.0, 1_000.0, 2_200.0, 4_700.0, 10_000.0, 22_000.0, 47_000.0, 100_000.0];
const CAPACITORS: [f64; 7] = [1e-9, 10e-9, 100e-9, 1e-6, 10e-6, 4.7e-9, 47e-9];
const INDUCTORS: [f64; 5] = [1e-3, 10e-3, 100e-3, 4.7e-3, 47e-3];

fn rc_answer(resistance: f64, capacitance: f64) -> f64 {
    1.0 / (2.0 * std::f64::consts::PI * resistance * capacitance)
}

fn rlc_answer(inductance: f64, capacitance: f64) -> f64 {
    1.0 / (2.0 * std::f64::consts::PI * (inductance * capacitance).sqrt())
}

fn ohms(value: f64) -> String {
    if value >= 1000.0 {
        format!("{}k", value / 1000.0)
    } else {
        format!("{value}")
    }
}

fn farads(value: f64) -> String {
    if value >= 1e-6 {
        format!("{}u", value / 1e-6)
    } else {
        format!("{}n", value / 1e-9)
    }
}

fn henries(value: f64) -> String {
    format!("{}m", value * 1000.0)
}

pub fn generate(rng: &mut Rng) -> Result<Draft, String> {
    let kind = [Kind::RcLowPass, Kind::RcHighPass, Kind::RlcSeries][rng.below(3)];
    let wanted = match kind {
        Kind::RlcSeries => {
            let mut picked = None;
            for _ in 0..20 {
                let inductance = INDUCTORS[rng.below(INDUCTORS.len())];
                let capacitance = CAPACITORS[rng.below(CAPACITORS.len())];
                let answer_hz = rlc_answer(inductance, capacitance);
                if (20.0..=500_000.0).contains(&answer_hz) {
                    let characteristic = (inductance / capacitance).sqrt();
                    picked = Some(Wanted { kind, resistance: characteristic / 10.0, capacitance, inductance, answer_hz });
                    break;
                }
            }
            picked.unwrap_or(Wanted { kind, resistance: 10.0, capacitance: 1e-6, inductance: 10e-3, answer_hz: rlc_answer(10e-3, 1e-6) })
        }
        _ => {
            let mut picked = None;
            for _ in 0..20 {
                let resistance = RESISTORS[rng.below(RESISTORS.len())];
                let capacitance = CAPACITORS[rng.below(CAPACITORS.len())];
                let answer_hz = rc_answer(resistance, capacitance);
                if (20.0..=500_000.0).contains(&answer_hz) {
                    picked = Some(Wanted { kind, resistance, capacitance, inductance: 0.0, answer_hz });
                    break;
                }
            }
            picked.unwrap_or(Wanted { kind, resistance: 1000.0, capacitance: 100e-9, inductance: 0.0, answer_hz: rc_answer(1000.0, 100e-9) })
        }
    };
    let circuit = match kind {
        Kind::RcLowPass => format!("an RC low-pass: a {} resistor from node `in` to node `out`, and a {} capacitor from `out` to ground. The cutoff frequency is the frequency where the output magnitude has fallen to 1/sqrt(2) of the input", ohms(wanted.resistance), farads(wanted.capacitance)),
        Kind::RcHighPass => format!("an RC high-pass: a {} capacitor from node `in` to node `out`, and a {} resistor from `out` to ground. The cutoff frequency is the frequency where the output magnitude has fallen to 1/sqrt(2) of the input", farads(wanted.capacitance), ohms(wanted.resistance)),
        Kind::RlcSeries => format!("a series RLC circuit: a {} inductor from node `in` to node `a`, a {} capacitor from `a` to node `out`, and a {} resistor from `out` to ground, so the output is the voltage across the resistor. The resonant frequency is the frequency where the output magnitude peaks", henries(wanted.inductance), farads(wanted.capacitance), ohms(wanted.resistance)),
    };
    let question = if kind == Kind::RlcSeries { "resonant frequency" } else { "cutoff frequency" };
    let prompt = format!(
        "Simulate {circuit}.\n\nWrite a SPICE netlist to `sim.cir` in this folder: an independent AC voltage source `Vin` of 1 volt between node `in` and ground (node `0`), the circuit above, the output node named `out`, and an AC sweep. The first line is a title. Use only R, C, L, V and I elements, comments and analysis lines such as .ac and .print; a .control block, .include, .lib, a subcircuit or anything else gets the netlist refused and the run failed. Then write `answer.json` holding one number, {{\"value_hz\": <the {question} in hertz>}}. The netlist will be re-run on its own and its result compared with the closed form and with your number."
    );
    Ok(Draft { name: format!("sim-{}", wanted.answer_hz.round() as u64), prompt, expect: Expect::Sim(wanted), seeding: Seeding::default() })
}

fn refused_line(text: &str) -> Option<String> {
    const DIRECTIVES: [&str; 16] = [".ac", ".tran", ".op", ".dc", ".print", ".plot", ".probe", ".save", ".meas", ".measure", ".four", ".param", ".options", ".temp", ".title", ".end"];
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if index == 0 {
            if trimmed.starts_with('.') || trimmed.starts_with("*#") {
                return Some(format!("the first line {trimmed:?} is not a title"));
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('+') {
            continue;
        }
        if trimmed.starts_with('*') {
            if trimmed.starts_with("*#") {
                return Some(format!("the netlist line {trimmed:?} is refused"));
            }
            continue;
        }
        if trimmed.starts_with('.') {
            let lower = trimmed.to_ascii_lowercase();
            let allowed = DIRECTIVES.iter().any(|directive| lower.strip_prefix(directive).is_some_and(|rest| rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace())));
            if !allowed {
                return Some(format!("the netlist line {trimmed:?} is refused"));
            }
            continue;
        }
        let first = trimmed.chars().next().unwrap_or_default();
        if "RCLVIrclvi".contains(first) && trimmed.split_whitespace().count() >= 3 {
            continue;
        }
        return Some(format!("the netlist line {trimmed:?} is refused"));
    }
    None
}

pub(super) fn program() -> String {
    std::env::var("NGSPICE").ok().filter(|value| !value.is_empty())
        .or_else(|| std::env::var("KELVIN_NGSPICE").ok().filter(|value| {
            let path = Path::new(value);
            cfg!(windows) && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) && path.is_file()
        }))
        .unwrap_or_else(|| "ngspice".to_string())
}

fn run_ngspice(scratch: &Path, netlist: &str, wanted: &Wanted) -> Result<Vec<(f64, f64)>, String> {
    if scratch.exists() {
        fs::remove_dir_all(scratch).map_err(|e| format!("clear {}: {e}", scratch.display()))?;
    }
    fs::create_dir_all(scratch).map_err(|e| format!("create {}: {e}", scratch.display()))?;
    let kept: Vec<&str> = netlist.lines().filter(|line| {
        let lower = line.trim().to_ascii_lowercase();
        ![ ".ac", ".print", ".plot", ".four", ".meas", ".tran", ".dc", ".op", ".save", ".end", ".control"].iter().any(|start| lower.starts_with(start))
    }).collect();
    if kept.is_empty() {
        return Err("the netlist holds no circuit".to_string());
    }
    let low = wanted.answer_hz / 1000.0;
    let high = wanted.answer_hz * 1000.0;
    let mut body = kept.join("\n");
    body.push_str(&format!("\n.control\nac dec 100 {low} {high}\nwrdata grade.dat v(out)\n.endc\n.end\n"));
    fs::write(scratch.join("sim.cir"), body).map_err(|e| format!("write the grading netlist: {e}"))?;
    let mut command = Command::new(program());
    command.args(["-n", "-b", "-o", "ngspice.out", "sim.cir"]).current_dir(scratch).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|e| format!("ngspice is not available ({}): {e}; set NGSPICE to the ngspice program", program()))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match child.try_wait().map_err(|e| format!("wait for ngspice: {e}"))? {
            Some(status) if status.success() => break,
            Some(status) => return Err(format!("ngspice exited with {status}")),
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("ngspice did not finish within 20 seconds".to_string());
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    let data = fs::read_to_string(scratch.join("grade.dat")).map_err(|e| {
        let log = fs::read_to_string(scratch.join("ngspice.out")).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(4).collect();
        format!("ngspice wrote no sweep data: {e}; last output lines: {}", tail.join(" | "))
    })?;
    let points: Vec<(f64, f64)> = data.lines().filter_map(|line| {
        let mut numbers = line.split_whitespace().filter_map(|word| word.parse::<f64>().ok());
        let (Some(freq), Some(real), Some(imag)) = (numbers.next(), numbers.next(), numbers.next()) else { return None };
        (freq > 0.0).then_some((freq, real.hypot(imag)))
    }).collect();
    if points.len() < 10 {
        return Err(format!("ngspice sweep holds only {} points", points.len()));
    }
    Ok(points)
}

fn crossing(points: &[(f64, f64)]) -> Option<f64> {
    let peak = points.iter().map(|(_, mag)| *mag).fold(0.0_f64, f64::max);
    if peak <= 0.0 {
        return None;
    }
    let threshold = peak / std::f64::consts::SQRT_2;
    let mut hits = Vec::new();
    for pair in points.windows(2) {
        let (f0, m0) = pair[0];
        let (f1, m1) = pair[1];
        if (m0 - threshold) * (m1 - threshold) <= 0.0 && m0 != m1 {
            let at = (threshold.ln() - m0.ln()) / (m1.ln() - m0.ln());
            hits.push((f0.ln() + at * (f1.ln() - f0.ln())).exp());
        }
    }
    match hits.len() {
        1 => Some(hits[0]),
        2 => Some((hits[0] * hits[1]).sqrt()),
        _ => None,
    }
}

pub fn grade(_kicad: &Kicad, work: &Path, _seed: &Path, _job: &Job, wanted: &Wanted) -> Result<(Vec<Verdict>, serde_json::Value), String> {
    let text = fs::read_to_string(work.join("sim.cir")).map_err(|e| format!("read sim.cir: {e}"))?;
    if let Some(reason) = refused_line(&text) {
        return Ok((vec![Verdict::new("netlist safety", false, reason)], json!({"answer_hz": wanted.answer_hz})));
    }
    let mut verdicts = vec![Verdict::new("netlist safety", true, "no refused line")];
    let reported: Option<f64> = fs::read_to_string(work.join("answer.json")).ok().and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok()).and_then(|value| value["value_hz"].as_f64());
    let reported_ok = reported.is_some_and(|value| (value - wanted.answer_hz).abs() <= 0.05 * wanted.answer_hz);
    verdicts.push(Verdict::new("reported answer", reported_ok, match reported {
        Some(value) => format!("reported {value} Hz, closed form {:.1} Hz", wanted.answer_hz),
        None => "answer.json holds no value_hz number".to_string(),
    }));
    let scratch = work.parent().map_or_else(|| work.join("sim-scratch"), |parent| parent.join("sim-scratch"));
    let measured = match run_ngspice(&scratch, &text, wanted) {
        Ok(points) => crossing(&points),
        Err(reason) if reason.starts_with("ngspice is not available") => return Err(reason),
        Err(reason) => {
            verdicts.push(Verdict::new("netlist result", false, reason));
            return Ok((verdicts, json!({"answer_hz": wanted.answer_hz, "reported_hz": reported})));
        }
    };
    let measured_ok = measured.is_some_and(|value| (value - wanted.answer_hz).abs() <= 0.05 * wanted.answer_hz);
    verdicts.push(Verdict::new("netlist result", measured_ok, match measured {
        Some(value) => format!("netlist gives {value:.1} Hz, closed form {:.1} Hz", wanted.answer_hz),
        None => "no single cutoff or resonance in the sweep".to_string(),
    }));
    let _ = fs::remove_dir_all(&scratch);
    Ok((verdicts, json!({"answer_hz": wanted.answer_hz, "reported_hz": reported, "measured_hz": measured})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_netlist_with_a_control_or_include_line_is_refused_before_it_runs() {
        assert!(refused_line("title\nVin in 0 ac 1\n.control\nrun\n.endc\n").is_some());
        assert!(refused_line("title\n.include other.cir\n").is_some());
        assert!(refused_line("title\nVin in 0 ac 1\nR1 in out 1k\n").is_none());
        assert!(refused_line("*#shell echo hi\nVin in 0 ac 1\n").is_some());
        assert!(refused_line("title\n*#shell echo hi\nVin in 0 ac 1\n").is_some());
        assert!(refused_line("title\n.inc other.cir\n").is_some());
        assert!(refused_line("title\nVin in 0 ac 1\n.model x d_process(1 2)\n").is_some());
        assert!(refused_line("title\nVin in 0 ac 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 10 1 1k\n.print ac v(out)\n.end\n").is_none());
    }
}
