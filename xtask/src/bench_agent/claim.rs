use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::Value;

use super::stats::{claim_pairs, load_records, pair, seed_of};

const MIN_PAIRS_PER_FAMILY: usize = 12;
const MIN_FAMILIES: usize = 3;
const NONINFERIORITY_MARGIN: f64 = 0.10;

pub(crate) enum Outcome {
    Allowed(String),
    Refused(Vec<String>),
}

fn check_versions(records: &[Value]) -> Result<(), String> {
    let Some(first) = records.first() else { return Ok(()) };
    for field in ["model", "kicad_version", "kelvin_commit", "claude_code", "model_requested"] {
        if !matches!(field, "model" | "kicad_version") && records.iter().all(|r| r.get(field).is_none()) {
            continue;
        }
        if first[field].as_str().is_none_or(|word| word.trim().is_empty()) || records.iter().any(|r| r[field] != first[field]) {
            return Err(format!("missing or mismatched {field} across paired runs"));
        }
    }
    for arm in records.iter().take(2) {
        for field in ["kicad_mcp", "mcp_tools", "mcp_instructions"] {
            if records.iter().any(|r| r["arm"] == arm["arm"] && r.get(field) != arm.get(field)) {
                return Err(format!("mismatched {field} for {}", arm["arm"]));
            }
        }
    }
    Ok(())
}

fn seeds_text(records: &[Value]) -> String {
    let seeds: BTreeSet<u64> = records.iter().map(seed_of).collect();
    let seeds: Vec<u64> = seeds.into_iter().collect();
    if seeds.len() <= 8 {
        seeds.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(", ")
    } else {
        format!("{}..{} ({} seeds)", seeds.first().copied().unwrap_or(0), seeds.last().copied().unwrap_or(0), seeds.len())
    }
}

fn ceil2(value: f64) -> f64 {
    if value.is_finite() { ((value * 100.0) - 1e-9).ceil() / 100.0 } else { value }
}

fn restricted_q(n: usize, i: usize, j: usize, d: f64) -> f64 {
    let log_likelihood = |q: f64| -> f64 {
        let mut value = 0.0;
        if i > 0 {
            if q <= d { return f64::NEG_INFINITY; }
            value += i as f64 * (q - d).ln();
        }
        if j > 0 {
            value += j as f64 * q.ln();
        }
        if n - i - j > 0 {
            let tie = 1.0 - 2.0 * q + d;
            if tie <= 0.0 { return f64::NEG_INFINITY; }
            value += (n - i - j) as f64 * tie.ln();
        }
        value
    };
    let (mut lo, mut hi) = (d, (1.0 + d) / 2.0);
    let step = (5.0f64.sqrt() - 1.0) / 2.0;
    let (mut c, mut e) = (hi - step * (hi - lo), lo + step * (hi - lo));
    let (mut fc, mut fe) = (log_likelihood(c), log_likelihood(e));
    for _ in 0..80 {
        if fc < fe {
            lo = c;
            c = e;
            fc = fe;
            e = lo + step * (hi - lo);
            fe = log_likelihood(e);
        } else {
            hi = e;
            e = c;
            fe = fc;
            c = hi - step * (hi - lo);
            fc = log_likelihood(c);
        }
    }
    (lo + hi) / 2.0
}

fn noninf_p(n: usize, b: usize, c: usize) -> f64 {
    let d = NONINFERIORITY_MARGIN;
    if n == 0 {
        return 1.0;
    }
    let mut log_fact = vec![0.0f64; n + 1];
    for k in 1..=n {
        log_fact[k] = log_fact[k - 1] + (k as f64).ln();
    }
    let score = |i: usize, j: usize| {
        let q = restricted_q(n, i, j, d);
        (i as f64 - j as f64 + n as f64 * d) / (n as f64 * (2.0 * q - d - d * d)).sqrt()
    };
    let pmf = |i: usize, j: usize, q: f64| -> f64 {
        let (p_cand, p_base, p_tie) = (q - d, q, 1.0 - 2.0 * q + d);
        let rest = n - i - j;
        let mut log = log_fact[n] - log_fact[i] - log_fact[j] - log_fact[rest];
        if i > 0 {
            if p_cand <= 0.0 { return 0.0; }
            log += i as f64 * p_cand.ln();
        }
        if j > 0 {
            log += j as f64 * p_base.ln();
        }
        if rest > 0 {
            if p_tie <= 0.0 { return 0.0; }
            log += rest as f64 * p_tie.ln();
        }
        log.exp()
    };
    let mut outcomes: Vec<(usize, usize, f64)> = Vec::new();
    for i in 0..=n {
        for j in 0..=(n - i) {
            outcomes.push((i, j, score(i, j)));
        }
    }
    let observed = outcomes.iter().find(|(i, j, _)| *i == b && *j == c).map_or(0.0, |(_, _, value)| *value);
    let (lo, hi) = (d, (1.0 + d) / 2.0);
    let steps = 2000usize;
    let mut best = 0.0f64;
    for step in 0..=steps {
        let q = lo + (hi - lo) * (step as f64 / steps as f64);
        let mut p = 0.0;
        for (i, j, value) in &outcomes {
            if *value >= observed - 1e-12 {
                p += pmf(*i, *j, q);
            }
        }
        if p > best {
            best = p;
        }
    }
    best.min(1.0)
}

pub(crate) fn evaluate(records: &[Value], baseline: &str, candidate: &str) -> Outcome {
    let (eligible, excluded) = match claim_pairs(records, baseline, candidate) {
        Ok(pairs) => pairs,
        Err(reason) => return Outcome::Refused(vec![reason]),
    };
    if let Err(reason) = check_versions(&eligible) {
        return Outcome::Refused(vec![reason]);
    }
    let all = pair(&eligible, baseline, candidate);
    let qualifying: Vec<String> = all.per_family.iter().filter(|(_, count)| **count >= MIN_PAIRS_PER_FAMILY).map(|(family, _)| family.clone()).collect();
    let mut reasons = Vec::new();
    if qualifying.len() < MIN_FAMILIES {
        reasons.push(format!("only {} families have at least {MIN_PAIRS_PER_FAMILY} paired unseen jobs ({}); the claim needs at least {MIN_FAMILIES} families with at least {MIN_PAIRS_PER_FAMILY} paired jobs each", qualifying.len(), if qualifying.is_empty() { "none".to_string() } else { qualifying.join(", ") }));
    }
    if reasons.is_empty() {
        let kept: Vec<Value> = eligible.iter().filter(|record| qualifying.contains(&record["family"].as_str().unwrap_or_default().to_string())).cloned().collect();
        let stats = pair(&kept, baseline, candidate);
        let p_value = noninf_p(stats.pairs, stats.cand_only, stats.base_only);
        if p_value >= 0.05 {
            reasons.push(format!("{} finished clean on {} of {} and {} on {} of {} (difference {:.1} points, exact unconditional non-inferiority p {:.4} against a {:.0}-point margin); the candidate is not shown non-inferior", candidate, stats.cand_clean, stats.pairs, baseline, stats.base_clean, stats.pairs, stats.diff * 100.0, p_value, NONINFERIORITY_MARGIN * 100.0));
        }
        if reasons.is_empty() {
            let tokens = stats.ratios.iter().find(|ratio| ratio.metric == "cost-weighted tokens").expect("tokens ratio");
            let calls = stats.ratios.iter().find(|ratio| ratio.metric == "calls").expect("calls ratio");
            let cheaper = if tokens.hi < 1.0 { " cheaper" } else { "" };
            let fewer_calls = if calls.hi < 1.0 { " fewer calls" } else { "" };
            let mut sentence = format!(
                "On {} unseen jobs (families {}, {}, seeds {}), {} finished clean on {} of {} and {} on {} of {}; cost-weighted tokens {:.2} times (90% interval {:.2} to {:.2}){}, calls {:.2} times{}; shell calls {} against {}, tool errors {} against {}.",
                stats.pairs,
                qualifying.join(", "),
                kept[0]["model"].as_str().expect("validated model"),
                seeds_text(&kept),
                candidate,
                stats.cand_clean,
                stats.pairs,
                baseline,
                stats.base_clean,
                stats.pairs,
                ceil2(tokens.ratio),
                ceil2(tokens.lo),
                ceil2(tokens.hi),
                cheaper,
                ceil2(calls.ratio),
                fewer_calls,
                stats.cand_shell,
                stats.base_shell,
                stats.cand_errors,
                stats.base_errors,
            );
            if !excluded.is_empty() {
                sentence.push_str(&format!(" Excluded (baseline did not start or has no grade): {}.", excluded.join("; ")));
            }
            return Outcome::Allowed(sentence);
        }
    }
    Outcome::Refused(reasons)
}

pub(crate) fn execute(args: &[&str]) -> Result<ExitCode, String> {
    let mut baseline: Option<String> = None;
    let mut candidate: Option<String> = None;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match *word {
            "--baseline" => baseline = Some(words.next().ok_or("--baseline needs an arm name")?.to_string()),
            "--candidate" => candidate = Some(words.next().ok_or("--candidate needs an arm name")?.to_string()),
            other if other.starts_with("--") => return Err(format!("unknown flag {other}")),
            other => paths.push(PathBuf::from(other)),
        }
    }
    let (baseline, candidate) = (baseline.ok_or("--baseline <arm> is required")?, candidate.ok_or("--candidate <arm> is required")?);
    if paths.is_empty() {
        return Err("claim needs at least one results path".into());
    }
    let records = load_records(&paths)?;
    match evaluate(&records, &baseline, &candidate) {
        Outcome::Allowed(sentence) => {
            println!("{sentence}");
            Ok(ExitCode::SUCCESS)
        }
        Outcome::Refused(reasons) => {
            for reason in &reasons {
                println!("claim refused: {reason}");
            }
            Ok(ExitCode::FAILURE)
        }
    }
}
