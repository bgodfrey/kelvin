use kelvin_engine::sim::simulator::magnitude_to_db;
use kelvin_plugins::sim_summary::{Crossing, band_edges, crossings, pick};
use serde_json::{Map, Value, json};

use super::sim_netlist::{Source, degrees, level_crossings, outside_range, reading_at};
use crate::cli::Outcome;
use crate::cli::common::{EXIT_OK, ERR_UNKNOWN};

const KEEP: usize = 8;

pub(super) struct Request<'a> {
    pub axis: &'a [f64],
    pub axis_unit: &'a str,
    pub at: &'a [f64],
    pub levels: &'a [f64],
}

fn number(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

pub(super) fn object(pairs: impl IntoIterator<Item = (String, f64)>) -> Value {
    Value::Object(pairs.into_iter().map(|(name, value)| (name, number(value))).collect::<Map<_, _>>())
}

fn sample(request: &Request, values: &[f64], index: usize) -> Value {
    json!({ "value": number(values[index]), "at": number(request.axis[index]) })
}

fn side(index: usize, last: usize) -> Value {
    match index {
        _ if last == 0 => Value::Null,
        0 => json!("first"),
        index if index == last => json!("last"),
        _ => Value::Null,
    }
}

fn marked(mut point: Value, edge: Value) -> Value {
    point["supported"] = json!(edge.is_null());
    point["edge"] = edge;
    point
}

fn lists(found: &[Crossing], mut entry: Value) -> Value {
    let mut omitted = 0;
    for (key, rising) in [("rising", true), ("falling", false)] {
        let at: Vec<f64> = found.iter().filter(|crossing| crossing.rising == rising).map(|crossing| crossing.at).collect();
        omitted += at.len().saturating_sub(KEEP);
        entry[key] = at.into_iter().take(KEEP).map(number).collect();
    }
    entry["omitted"] = json!(omitted);
    entry
}

fn extremes(request: &Request, samples: &[f64], entry: &mut Value, warnings: &mut Vec<String>) {
    let last = samples.len() - 1;
    let (low, high) = (pick(samples, std::cmp::Ordering::Less), pick(samples, std::cmp::Ordering::Greater));
    let flat = samples[low] == samples[high];
    for (key, index) in [("min", low), ("max", high)] {
        let edge = if flat { Value::Null } else { side(index, last) };
        if let Some(name) = edge.as_str() {
            warnings.push(format!("{key} is at the {name} sample of the sweep, so the true {key} may lie beyond it. Extend the sweep to verify"));
        }
        entry[key] = marked(sample(request, samples, index), edge);
    }
    entry["first"] = sample(request, samples, 0);
    entry["final"] = sample(request, samples, last);
}

fn db_unit(unit: &str) -> String {
    if unit == "V/V" { "dB".to_owned() } else { format!("dB{unit}") }
}

fn passband(request: &Request, unit: &str, values: &[(f64, f64)], magnitude: &[f64], entry: &mut Value, warnings: &mut Vec<String>) {
    let last = magnitude.len() - 1;
    let peak = pick(magnitude, std::cmp::Ordering::Greater);
    entry["first"] = sample(request, magnitude, 0);
    entry["final"] = sample(request, magnitude, last);
    if magnitude[peak] == 0.0 {
        entry["peak"] = marked(sample(request, magnitude, peak), Value::Null);
        entry["zero_at_every_frequency"] = json!(true);
        return;
    }
    let edge = side(peak, last);
    if let Some(name) = edge.as_str() {
        warnings.push(format!("the peak is at the {name} frequency of the sweep and crossings use the measured peak only. Extend the sweep to verify the passband"));
    }
    let mut point = sample(request, magnitude, peak);
    point["db"] = number(magnitude_to_db(magnitude[peak]));
    point["db_unit"] = json!(db_unit(unit));
    point["phase_deg"] = number(degrees(values[peak]));
    entry["peak"] = marked(point, edge);
    let level = magnitude[peak] / std::f64::consts::SQRT_2;
    let found = crossings(request.axis, magnitude, level);
    let (lower, upper) = band_edges(&found, peak);
    let mut band = lists(&found, json!({ "level": number(level) }));
    band["width"] = lower.zip(upper).map_or(Value::Null, |(low, high)| number(high - low));
    for (key, edge) in [("lower_edge", lower), ("upper_edge", upper)] {
        band[key] = json!(if edge.is_some() { "resolved" } else { "unresolved" });
    }
    if lower.is_none() || upper.is_none() {
        warnings.push("the half-power band is not resolved on both sides inside the sweep, so it gives no bandwidth".to_owned());
    }
    entry["half_power"] = band;
}

fn reading(request: &Request, label: &str, unit: &str, values: &[(f64, f64)], x: f64) -> (Value, Option<String>) {
    let Some(((re, im), source)) = reading_at(request.axis, values, x) else {
        let (first, last) = (request.axis[0], request.axis[request.axis.len() - 1]);
        let entry = json!({ "x": number(x), "status": "outside_sampled_range", "sampled_range": [number(first), number(last)] });
        return (entry, Some(format!("{label}: {}", outside_range(x, request.axis, request.axis_unit))));
    };
    let ac = request.axis_unit == "Hz";
    let value = if ac { re.hypot(im) } else { re };
    if !value.is_finite() {
        let entry = json!({ "x": number(x), "status": "exceeded_numeric_range" });
        return (entry, Some(format!("{label} exceeded the numeric range at {x} {}", request.axis_unit)));
    }
    let mut entry = json!({ "x": number(x), "status": "ok", "value": number(value) });
    match source {
        Source::Sample => entry["source"] = json!("sample"),
        Source::Interpolated { from, to } => {
            entry["source"] = json!("interpolated");
            entry["from"] = number(from);
            entry["to"] = number(to);
        }
    }
    if ac && value > 0.0 {
        entry["db"] = number(magnitude_to_db(value));
        entry["db_unit"] = json!(db_unit(unit));
        entry["phase_deg"] = number(degrees((re, im)));
    }
    (entry, None)
}

pub(super) fn swept(label: &str, unit: &str, values: &[(f64, f64)], request: &Request) -> Value {
    let ac = request.axis_unit == "Hz";
    let samples: Vec<f64> = values.iter().map(|&(re, im)| if ac { re.hypot(im) } else { re }).collect();
    let mut entry = json!({
        "signal": label,
        "unit": unit,
        "sweep": { "x_unit": request.axis_unit, "points": request.axis.len(), "first": number(request.axis[0]), "last": number(request.axis[request.axis.len() - 1]) },
    });
    let (mut warnings, mut problems) = (Vec::new(), Vec::new());
    if ac {
        passband(request, unit, values, &samples, &mut entry, &mut warnings);
    } else {
        extremes(request, &samples, &mut entry, &mut warnings);
    }
    if !request.at.is_empty() {
        let mut readings = Vec::new();
        for &x in request.at {
            let (found, problem) = reading(request, label, unit, values, x);
            readings.push(found);
            problems.extend(problem);
        }
        entry["at"] = Value::Array(readings);
    }
    if !request.levels.is_empty() {
        entry["crossings"] = request
            .levels
            .iter()
            .map(|&level| lists(&level_crossings(request.axis, request.axis_unit, values, level), json!({ "level": number(level), "unit": unit })))
            .collect();
    }
    entry["status"] = json!(if problems.is_empty() { "ok" } else { "partial" });
    entry["warnings"] = json!(warnings);
    entry["problems"] = json!(problems);
    entry
}

pub(super) fn operating_point(label: &str, unit: &str, value: f64) -> Value {
    json!({ "signal": label, "unit": unit, "status": "ok", "value": number(value), "warnings": [], "problems": [] })
}

pub(super) fn failed_signal(label: &str, unit: &str, message: &str) -> Value {
    json!({ "signal": label, "unit": unit, "status": "failed", "warnings": [], "problems": [message] })
}

pub(super) fn analysis(kind: &str, command: &str, x_unit: &str) -> Value {
    json!({ "type": kind, "command": command, "x_unit": x_unit })
}

pub(super) fn reply(tool: &str, analysis: Value, signals: Vec<Value>, notes: Vec<String>) -> (String, bool) {
    let ok = signals.iter().all(|entry| entry["status"] == "ok");
    let problems: Vec<Value> = signals.iter().flat_map(|entry| entry["problems"].as_array().into_iter().flatten().cloned()).collect();
    let reply = json!({
        "ok": ok,
        "exit_code": if ok { EXIT_OK } else { ERR_UNKNOWN },
        "tool": tool,
        "basis": "sampled",
        "analysis": analysis,
        "signals": signals,
        "problems": problems,
        "notes": notes,
    });
    (reply.to_string(), ok)
}

pub(super) fn refuse(out: &mut Outcome, as_json: bool, code: i32, message: &str) {
    if as_json {
        out.out(&json!({ "ok": false, "exit_code": code, "signals": [], "problems": [message] }).to_string());
    } else {
        out.err(message);
    }
    out.code = code;
}
