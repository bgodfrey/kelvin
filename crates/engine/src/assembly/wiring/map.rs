use super::{Finding, Kind, Link, Loaded, PartRef, PinRef, Place, Report, Severity, pins, signals};
use std::collections::BTreeSet;

pub fn propose(loaded: &Loaded, left: &PartRef, right: &PartRef, by_name: bool) -> Vec<[PinRef; 2]> {
    let pins = pins::collect(loaded);
    let mut available: Vec<_> = pins.keys().filter(|p| p.part == *right).collect();
    let mut pairs = Vec::new();
    for a in pins.keys().filter(|p| p.part == *left) {
        let key = signals::name(&pins[a].net);
        let matches = |b: &&PinRef| if by_name { !key.is_empty() && key == signals::name(&pins[*b].net) } else { a.pin == b.pin };
        if let Some(i) =
            available.iter().position(|b| b.pin == a.pin && matches(b)).or_else(|| available.iter().position(matches))
        {
            pairs.push([a.clone(), available.remove(i).clone()]);
        }
    }
    pairs.sort_by(|a, b| crate::sch::lib_symbol::str_num_cmp_ignore_case(&a[0].pin, &b[0].pin));
    pairs
}

pub fn compare(link: &Link, csv: &str) -> Result<Report, String> {
    let mut expected = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for (i, row) in crate::csv::parse_csv(csv.as_bytes(), b',').iter().enumerate() {
        let [a, b] = row.as_slice() else {
            return Err(format!("Give row {} two pins separated by a comma.", i + 1));
        };
        if i == 0
            && matches!((a.to_lowercase().as_str(), b.to_lowercase().as_str()), ("from", "to") | ("left", "right") | ("a", "b"))
        {
            continue;
        }
        let mut pair: [PinRef; 2] = [a.parse()?, b.parse()?];
        for p in &pair {
            if !seen.insert(p.clone()) {
                return Err(format!("{p} occurs twice. Give each pin one connection."));
            }
        }
        pair.sort();
        expected.insert(pair);
    }
    if expected.is_empty() {
        return Err("Add a row with two pins, such as main:J1.1,output:J1.1.".into());
    }
    let mut report = Report::default();
    let mut difference = |[a, b]: [PinRef; 2], reason: &str| {
        report.findings.push(Finding {
            kind: Kind::SignalMismatch,
            severity: Severity::Error,
            message: format!("{}: {a} to {b} {reason}.", link.id),
            places: vec![Place::Pin(a), Place::Pin(b), Place::Link(link.id.clone())],
            at: None,
        })
    };
    for mut pair in link.pins.iter().cloned() {
        pair.sort();
        if !expected.remove(&pair) {
            difference(pair, "is not in the cable table");
        }
    }
    for pair in expected {
        difference(pair, "is missing from the link");
    }
    Ok(report)
}
