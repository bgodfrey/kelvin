use serde::Serialize;

use super::{Loaded, PinRef, Report};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trace {
    pub nets: Vec<(String, String)>,
    pub pins: Vec<PinRef>,
    pub links: Vec<String>,
}

mod map;
mod pins;
mod signals;

use super::{Finding, Kind, Link, PartRef, Place, Severity};
pub use map::{compare, propose};
use pins::Pins;
pub(crate) use pins::collect;
use signals::{Rail, agrees, crossed, rail};
use std::collections::{BTreeMap, BTreeSet};

pub fn nominal_voltage(net: &str) -> Option<f64> {
    match rail(&signals::name(net))? {
        Rail::Known(volts) if volts.is_finite() => Some(volts),
        _ => None,
    }
}

pub fn traces(loaded: &Loaded) -> Vec<Trace> {
    pins::components(loaded, &collect(loaded))
}

fn finding(kind: Kind, severity: Severity, message: String, pins: &[&PinRef]) -> Finding {
    Finding { kind, severity, message, places: pins.iter().map(|&p| Place::Pin(p.clone())).collect(), at: None }
}

fn describe(id: &PinRef, pins: &Pins) -> String {
    let p = &pins[id];
    let name = if p.net.is_empty() { &p.function } else { &p.net };
    if name.is_empty() { id.to_string() } else { format!("{id} ({name})") }
}

fn reversed(group: &mut [(&PinRef, &PinRef)], pins: &Pins) -> bool {
    if group.len() < 3 {
        return false;
    }
    group.sort_by(|a, b| crate::sch::lib_symbol::str_num_cmp_ignore_case(&a.0.pin, &b.0.pin));
    let matches = |i: usize, j: usize| agrees(&pins[group[i].0].label(), &pins[group[j].1].label());
    let score = |order: &dyn Fn(usize) -> usize| (0..group.len()).filter(|&i| matches(i, order(i))).count();
    let current = score(&|i| i);
    let mirror = score(&|i| group.len() - 1 - i);
    let rows = score(&|i| if i ^ 1 < group.len() { i ^ 1 } else { i });
    let best = mirror.max(rows);
    best >= current + 2 && best * 3 >= group.len() * 2
}

fn mapping(loaded: &Loaded, pins: &Pins, report: &mut Report) -> BTreeSet<PinRef> {
    let mut claimed = BTreeSet::new();
    let mut parts = BTreeSet::new();
    let mut skip = BTreeSet::new();
    for link in &loaded.assembly.links {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for pin in link.pins.iter().flatten().chain(&link.unused) {
            parts.insert(&pin.part);
            let why = if !claimed.insert(pin) {
                "is listed twice. Give it one connection"
            } else if !pins.contains_key(pin) {
                "is missing. Check the board and pin number"
            } else {
                continue;
            };
            let mut places = vec![pin];
            for pair in &link.pins {
                if pair.contains(pin) {
                    places.extend(pair.iter().filter(|p| *p != pin));
                }
            }
            let others = places[1..].iter().map(ToString::to_string).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ");
            let context = if others.is_empty() { link.id.clone() } else { format!("{} ({others})", link.id) };
            report.findings.push(finding(Kind::PinMissing, Severity::Error, format!("{context}: {pin} {why}."), &places));
        }
        for [a, b] in &link.pins {
            if pins.contains_key(a) && pins.contains_key(b) {
                let (a, b) = if a.part <= b.part { (a, b) } else { (b, a) };
                groups.entry((&a.part, &b.part)).or_default().push((a, b));
            }
        }
        for mut group in groups.into_values() {
            if !reversed(&mut group, pins) {
                continue;
            }
            let mut places = Vec::new();
            let mut pairs = Vec::new();
            for (a, b) in group {
                if agrees(&pins[a].label(), &pins[b].label()) {
                    continue;
                }
                places.extend([a, b]);
                skip.extend([a.clone(), b.clone()]);
                pairs.push(format!("{} meets {}", describe(a, pins), describe(b, pins)));
            }
            report.findings.push(finding(
                Kind::ReversedConnector,
                Severity::Error,
                format!("{}: the header is reversed. {}", link.id, pairs.join(", ")),
                &places,
            ));
        }
    }
    for (id, pin) in pins {
        if parts.contains(&id.part) && !claimed.contains(id) && !pin.net.is_empty() && !pin.net.starts_with("unconnected-") {
            report.findings.push(finding(
                Kind::PinUnmapped,
                Severity::Unchecked,
                format!("{} has no connection. Map it or mark it unused.", describe(id, pins)),
                &[id],
            ));
        }
    }
    skip
}

fn conflict(trace: &Trace, pins: &Pins, mapped: &BTreeMap<&PinRef, &PinRef>) -> Option<Finding> {
    let pair = |a: &PinRef, b: &PinRef, kind, reason: &str| {
        finding(kind, Severity::Error, format!("{} meets {}: {reason}.", describe(a, pins), describe(b, pins)), &[a, b])
    };
    for a in &trace.pins {
        let Some(&b) = mapped.get(a) else { continue };
        if let (Some(Rail::Known(x)), Some(Rail::Known(y))) = (rail(&pins[a].label()), rail(&pins[b].label())) {
            if x != y {
                return Some(pair(a, b, Kind::SupplyConflict, "the supply voltages differ"));
            }
        }
    }
    let mut drivers = BTreeMap::<_, &PinRef>::new();
    let mut known = None;
    let mut unknown = None;
    let mut signals = Vec::new();
    let (linked, onboard): (Vec<_>, Vec<_>) = trace.pins.iter().partition(|id| mapped.contains_key(id));
    for id in linked.into_iter().chain(onboard) {
        let p = &pins[id];
        let kind = p.kind.split('+').next().unwrap_or_default();
        if matches!(kind, "power_out" | "output") {
            if let Some(other) = drivers.insert(kind, id)
                && (other.part.board != id.part.board || p.net.is_empty() || pins[other].net != p.net)
            {
                if kind == "power_out" {
                    return Some(pair(other, id, Kind::SupplyConflict, "two supplies drive this net"));
                }
                return Some(pair(other, id, Kind::DriveConflict, "two outputs drive this net"));
            }
        }
        let label = p.label();
        let supply = rail(&label).or_else(|| if kind.starts_with("power_") { rail(&signals::name(&p.function)).or(Some(Rail::Unknown)) } else { None });
        match supply {
            Some(Rail::Known(v)) => {
                if let Some((other, w)) = known {
                    if v != w {
                        return Some(pair(other, id, Kind::SupplyConflict, "the supply voltages differ"));
                    }
                } else {
                    known = Some((id, v));
                }
            }
            Some(Rail::Unknown) if mapped.contains_key(id) || kind == "power_out" => unknown = Some(id),
            _ => {}
        }
        if mapped.contains_key(id) && !label.is_empty() {
            signals.push((id, label));
        }
    }
    if let Some(id) = unknown {
        let other = trace.pins.iter().find(|p| *p != id && mapped.contains_key(p))?;
        return Some(finding(
            Kind::SupplyConflict,
            Severity::Unchecked,
            format!("{} meets {}. Check the unknown voltage on {id}.", describe(id, pins), describe(other, pins)),
            &[id, other],
        ));
    }
    for (i, (a, x)) in signals.iter().enumerate() {
        for (b, y) in &signals[i + 1..] {
            if a.part.board == b.part.board && pins[*a].net == pins[*b].net {
                continue;
            }
            if agrees(x, y) {
                continue;
            }

            if !pins[*a].net.is_empty() && signals::name(&pins[*a].net).is_empty() || !pins[*b].net.is_empty() && signals::name(&pins[*b].net).is_empty() {
                continue;
            }
            for (source, signal, voltage, other) in [(*a, *b, x, y), (*b, *a, y, x)] {
                if let Some(Rail::Known(volts)) = rail(voltage)
                    && volts != 0.
                    && rail(other).is_none()
                {
                    return Some(finding(
                        Kind::SupplyConflict,
                        Severity::Error,
                        format!("{source} sends a {volts} V supply to signal pin {}. Check the pin map.", describe(signal, pins)),
                        &[source, signal],
                    ));
                }
            }
            if crossed(x, y) {
                return Some(pair(a, b, Kind::SwappedPair, "the pair is crossed"));
            }
            return Some(pair(a, b, Kind::SignalMismatch, "check the signal names"));
        }
    }
    None
}

pub fn check(loaded: &Loaded) -> Report {
    let mut report = Report::default();
    let pins = collect(loaded);
    let skip = mapping(loaded, &pins, &mut report);
    let mapped = loaded
        .assembly
        .links
        .iter()
        .flat_map(|link| &link.pins)
        .filter(|[a, b]| pins.contains_key(a) && pins.contains_key(b))
        .flat_map(|[a, b]| [(a, b), (b, a)])
        .collect();
    let mut swaps = BTreeMap::new();
    for trace in pins::components(loaded, &pins) {
        if trace.pins.iter().any(|p| skip.contains(p)) {
            continue;
        }
        if let Some(issue) = conflict(&trace, &pins, &mapped) {
            if matches!(issue.kind, Kind::SwappedPair | Kind::SignalMismatch | Kind::SupplyConflict)
                && let [Place::Pin(first), Place::Pin(second)] = issue.places.as_slice()
                && first.part != second.part
                && pins[first].label() != pins[second].label()
                && mapped.get(first) == Some(&second)
            {
                let (a, b) = if first.part < second.part { (first, second) } else { (second, first) };
                let key = (a.part.clone(), b.part.clone(), pins[a].label(), pins[b].label());
                let opposite = (a.part.clone(), b.part.clone(), pins[b].label(), pins[a].label());
                if let Some(index) = swaps.remove(&opposite) {
                    let earlier: &mut Finding = &mut report.findings[index];
                    let Some(other) = earlier.places.iter().find_map(|place| match place {
                        Place::Pin(p) if p.part == b.part => Some(p),
                        _ => None,
                    }) else {
                        unreachable!()
                    };
                    let fix = format!("Swap pins {} and {} on {}.", other.pin, b.pin, b.part);
                    if issue.kind == Kind::SupplyConflict || earlier.kind == Kind::SupplyConflict {
                        earlier.kind = Kind::SupplyConflict;
                        earlier.message = format!(
                            "{} {} {fix}",
                            earlier.message.trim_end_matches(" Check the pin map."),
                            issue.message.trim_end_matches(" Check the pin map.")
                        );
                    } else {
                        earlier.message = format!("{} and {} are crossed. {fix}", describe(other, &pins), describe(b, &pins));
                    }
                    earlier.places.extend_from_slice(&issue.places);
                    continue;
                }
                swaps.insert(key, report.findings.len());
            }
            report.findings.push(issue);
        }
    }
    report
}
