use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::ledger::value_of;

const SHOWN: [(&str, &str); 5] = [("completion", "completion"), ("vias", "vias"), ("length_ratio", "length ratio"), ("seconds", "seconds"), ("drc_added", "errors added")];

fn by_row<'a>(runs: &'a [Value], filter: Option<&str>) -> BTreeMap<String, Vec<&'a Value>> {
    let mut rows: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for run in runs {
        let Some(row) = run["identity"]["row"].as_str() else { continue };
        if filter.is_none_or(|filter| row.contains(filter) || run["identity"]["board"].as_str().is_some_and(|board| board.contains(filter))) {
            rows.entry(row.to_string()).or_default().push(run);
        }
    }
    rows
}

fn median(runs: &[&Value], metric: &str) -> Option<f64> {
    let mut values: Vec<f64> = runs.iter().filter_map(|run| value_of(run, metric)).collect();
    values.sort_by(f64::total_cmp);
    (!values.is_empty()).then(|| values[(values.len() - 1) / 2])
}

fn shown(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_string(), |value| format!("{}", (value * 1000.0).round() / 1000.0))
}

pub(super) fn report(a: &[Value], b: &[Value], filter: Option<&str>) -> String {
    let (a, b) = (by_row(a, filter), by_row(b, filter));
    let mut out = String::new();
    let (mut completion, mut ratios) = (Vec::new(), Vec::new());
    for (row, before) in &a {
        let Some(after) = b.get(row) else {
            out.push_str(&format!("{row}: only in the first file\n"));
            continue;
        };
        let mut projects: BTreeSet<_> = before.iter().chain(after)
            .map(|run| run["input"]["project_sha256"].as_str().filter(|hash| !hash.is_empty()))
            .collect();
        let missing = projects.remove(&None);
        if projects.len() > 1 {
            out.push_str(&format!("{row}: different input projects, excluded from comparison\n"));
            continue;
        }
        if missing {
            out.push_str(&format!("{row}: input identity unverified, missing project hash\n"));
        }
        let cells: Vec<String> = SHOWN.iter().map(|(metric, label)| format!("{label} {} to {}", shown(median(before, metric)), shown(median(after, metric)))).collect();
        out.push_str(&format!("{row}: {}\n", cells.join(" | ")));
        if let (Some(x), Some(y)) = (median(before, "completion"), median(after, "completion")) {
            completion.push((x, y));
        }
        if let (Some(x), Some(y)) = (median(before, "seconds"), median(after, "seconds"))
            && x > 0.0
            && y > 0.0
        {
            ratios.push((y / x).ln());
        }
    }
    for row in b.keys().filter(|row| !a.contains_key(*row)) {
        out.push_str(&format!("{row}: only in the second file\n"));
    }
    if !completion.is_empty() {
        let n = completion.len() as f64;
        out.push_str(&format!("mean completion {:.3} to {:.3}\n", completion.iter().map(|c| c.0).sum::<f64>() / n, completion.iter().map(|c| c.1).sum::<f64>() / n));
    }
    if !ratios.is_empty() {
        out.push_str(&format!("geometric mean of seconds ratio {:.3}\n", (ratios.iter().sum::<f64>() / ratios.len() as f64).exp()));
    }
    out
}
