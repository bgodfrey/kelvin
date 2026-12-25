use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::prng::Rng;

pub(crate) const USD_PER_INPUT_TOKEN: f64 = 2.0e-6;
const BOOTSTRAP_SEED: u64 = 0x2026_1209;
const BOOTSTRAP_DRAWS: usize = 2_000;

pub(crate) const METRICS: [(&str, &str); 4] = [("cost-weighted tokens", "tokens"), ("calls", "calls"), ("shell calls", "shell"), ("wall s", "wall")];

pub(crate) fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 { sorted[middle] } else { (sorted[middle - 1] + sorted[middle]) / 2.0 }
}

pub(crate) fn finished_clean(record: &Value) -> bool {
    record["grade"]["clean_strict"].as_bool().unwrap_or_else(|| record["grade"]["pass"].as_bool().unwrap_or(false))
}

pub(crate) fn setup_error(record: &Value) -> bool {
    record["setup_error"] == true
}

pub(crate) fn arm_of(record: &Value) -> Option<String> {
    record["arm"].as_str().map(str::to_owned)
}

pub(crate) fn seed_of(record: &Value) -> u64 {
    record["seed"].as_u64().or_else(|| record["task"].as_u64()).unwrap_or(0)
}

pub(crate) fn repeat_of(record: &Value) -> u64 {
    record["repeat"].as_u64().unwrap_or(0)
}

pub(crate) fn metric_value(record: &Value, metric: &str) -> f64 {
    let number = |path: &str| record.pointer(path).and_then(Value::as_f64).unwrap_or(0.0);
    match metric {
        "tokens" => number("/cost_usd") / USD_PER_INPUT_TOKEN,
        "calls" => number("/tool_calls/total"),
        "shell" => number("/shell_calls"),
        "wall" => number("/wall_s"),
        "errors" => number("/errors"),
        _ => 0.0,
    }
}

fn collect_run_files(root: &Path, depth: usize, found: &mut Vec<PathBuf>) -> Result<(), String> {
    if root.is_file() {
        if root.file_name().is_some_and(|name| name == "run.json") {
            found.push(root.to_path_buf());
        }
        return Ok(());
    }
    if depth == 0 {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(root).map_err(|e| format!("read {}: {e}", root.display()))?.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for entry in entries {
        collect_run_files(&entry, depth - 1, found)?;
    }
    Ok(())
}

pub(crate) fn load_records(paths: &[PathBuf]) -> Result<Vec<Value>, String> {
    let mut files = Vec::new();
    for path in paths {
        collect_run_files(path, 6, &mut files)?;
    }
    files.sort();
    let mut records = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
        let record: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        records.push(record);
    }
    Ok(records)
}

fn binom_le(n: usize, k: usize) -> f64 {
    if k >= n {
        return 1.0;
    }
    let mut term = 0.5f64.powi(n as i32);
    let mut sum = term;
    for i in 0..k {
        term *= (n - i) as f64 / (i + 1) as f64;
        sum += term;
    }
    sum.min(1.0)
}

pub(crate) fn sign_p_two_sided(cand_only: usize, base_only: usize) -> f64 {
    let n = cand_only + base_only;
    if n == 0 {
        return 1.0;
    }
    (2.0 * binom_le(n, cand_only.min(base_only))).min(1.0)
}

pub(crate) struct MetricRatio {
    pub(crate) metric: &'static str,
    pub(crate) ratio: f64,
    pub(crate) lo: f64,
    pub(crate) hi: f64,
}

pub(crate) struct PairStats {
    pub(crate) pairs: usize,
    pub(crate) base_clean: usize,
    pub(crate) cand_clean: usize,
    pub(crate) diff: f64,
    pub(crate) sign_p: f64,
    pub(crate) cand_only: usize,
    pub(crate) base_only: usize,
    pub(crate) ratios: Vec<MetricRatio>,
    pub(crate) biased_ratios: Vec<MetricRatio>,
    pub(crate) excluded: Vec<String>,
    pub(crate) per_family: BTreeMap<String, usize>,
    pub(crate) base_shell: u64,
    pub(crate) cand_shell: u64,
    pub(crate) base_errors: u64,
    pub(crate) cand_errors: u64,
}

type JobKey = (String, String, u64, u64);

fn job_key(record: &Value) -> JobKey {
    (
        record["variant"].as_str().unwrap_or_default().to_string(),
        record["family"].as_str().unwrap_or_default().to_string(),
        seed_of(record),
        repeat_of(record),
    )
}

pub(super) fn claim_pairs(records: &[Value], baseline: &str, candidate: &str) -> Result<(Vec<Value>, Vec<String>), String> {
    if baseline == candidate || baseline.trim().is_empty() || candidate.trim().is_empty() {
        return Err("choose two distinct arms".into());
    }
    let mut jobs = BTreeMap::new();
    for record in records {
        if !matches!(record["variant"].as_str(), Some("generated" | "sealed")) {
            continue;
        }
        let arm = record["arm"].as_str().ok_or("missing arm")?;
        if arm != baseline && arm != candidate {
            continue;
        }
        if record["family"].as_str().is_none_or(|family| family.trim().is_empty()) || !record["seed"].is_u64()
            || record.get("repeat").is_some_and(|repeat| !repeat.is_u64()) {
            return Err(format!("invalid family, seed or repeat for {arm}"));
        }
        if arm == candidate && (setup_error(record) || !record["grade"].is_object()) {
            return Err(format!("candidate {candidate} has no grade for {:?}; re-run these first", job_key(record)));
        }
        let key = job_key(record);
        let runs = jobs.entry(key.clone()).or_insert([None, None]);
        if runs[usize::from(arm == candidate)].replace(record).is_some() {
            return Err(format!("duplicate run for {arm} {key:?}"));
        }
    }
    let mut matched = Vec::new();
    let mut excluded = Vec::new();
    let mut designs = BTreeSet::new();
    for ((variant, family, seed, repeat), runs) in jobs {
        let job = format!("{variant}/{family} seed {seed} repeat {repeat}");
        let [Some(base), Some(cand)] = runs else {
            return Err(format!("incomplete pair for {job}"));
        };
        if !designs.insert((variant, family, seed)) {
            return Err(format!("repeated design for {job}"));
        }
        if setup_error(base) || !base["grade"].is_object() {
            excluded.push(job);
            continue;
        }
        for run in [base, cand] {
            if !run["grade"]["clean_strict"].is_boolean() && !run["grade"]["pass"].is_boolean() {
                return Err(format!("missing clean result for {job}"));
            }
            if run["cost_usd"].as_f64().is_none_or(|cost| !cost.is_finite() || cost <= 0.0) {
                return Err(format!("missing or invalid cost_usd for {job}"));
            }
            if !run["tool_calls"]["total"].is_u64() || !run["shell_calls"].is_u64() || !run["errors"].is_u64() {
                return Err(format!("missing call or error counts for {job}"));
            }
            matched.push(run.clone());
        }
    }
    Ok((matched, excluded))
}

fn ratio_of_medians(base: &[f64], cand: &[f64]) -> f64 {
    let base_median = median(base);
    let cand_median = median(cand);
    if base_median > 0.0 {
        cand_median / base_median
    } else if cand_median == 0.0 {
        1.0
    } else {
        f64::INFINITY
    }
}

fn metric_ratios(pairs: &[(f64, f64)], metric: &'static str) -> MetricRatio {
    let base: Vec<f64> = pairs.iter().map(|pair| pair.0).collect();
    let cand: Vec<f64> = pairs.iter().map(|pair| pair.1).collect();
    let ratio = ratio_of_medians(&base, &cand);
    let (lo, hi) = if pairs.is_empty() {
        (0.0, 0.0)
    } else {
        let mut rng = Rng::new(BOOTSTRAP_SEED);
        let mut samples = Vec::with_capacity(BOOTSTRAP_DRAWS);
        for _ in 0..BOOTSTRAP_DRAWS {
            let (mut sampled_base, mut sampled_cand) = (Vec::with_capacity(pairs.len()), Vec::with_capacity(pairs.len()));
            for _ in 0..pairs.len() {
                let picked = pairs[rng.below(pairs.len())];
                sampled_base.push(picked.0);
                sampled_cand.push(picked.1);
            }
            samples.push(ratio_of_medians(&sampled_base, &sampled_cand));
        }
        samples.sort_by(f64::total_cmp);
        (samples[samples.len() * 5 / 100], samples[samples.len() * 95 / 100 - 1])
    };
    MetricRatio { metric, ratio, lo, hi }
}

fn metric_pairs<'a>(paired: &[(JobKey, &'a Value, &'a Value)], metric: &str) -> Vec<(f64, f64)> {
    paired.iter().map(|(_, base, cand)| (metric_value(base, metric), metric_value(cand, metric))).collect()
}

pub(crate) fn pair(records: &[Value], baseline: &str, candidate: &str) -> PairStats {
    let mut base_map: BTreeMap<JobKey, &Value> = BTreeMap::new();
    let mut cand_map: BTreeMap<JobKey, &Value> = BTreeMap::new();
    for record in records {
        match arm_of(record).as_deref() {
            Some(arm) if arm == baseline => {
                base_map.insert(job_key(record), record);
            }
            Some(arm) if arm == candidate => {
                cand_map.insert(job_key(record), record);
            }
            _ => {}
        }
    }
    let mut excluded_keys: BTreeSet<JobKey> = BTreeSet::new();
    let mut excluded_reasons: BTreeMap<JobKey, &'static str> = BTreeMap::new();
    for (key, record) in base_map.iter().chain(cand_map.iter()) {
        if setup_error(record) {
            excluded_keys.insert(key.clone());
            excluded_reasons.entry(key.clone()).or_insert("setup error");
        } else if !record["grade"].is_object() {
            excluded_keys.insert(key.clone());
            excluded_reasons.entry(key.clone()).or_insert("no grade");
        }
    }
    let excluded: Vec<String> = excluded_keys
        .iter()
        .map(|key| {
            let (variant, family, seed, repeat) = key;
            let reason = excluded_reasons.get(key).copied().unwrap_or("setup error");
            if *repeat > 0 {
                format!("{variant}/{family} seed {seed} repeat {repeat} ({reason})")
            } else {
                format!("{variant}/{family} seed {seed} ({reason})")
            }
        })
        .collect();
    let mut paired: Vec<(JobKey, &Value, &Value)> = Vec::new();
    for (key, base) in &base_map {
        if excluded_keys.contains(key) {
            continue;
        }
        if let Some(cand) = cand_map.get(key) {
            if !setup_error(cand) {
                paired.push((key.clone(), base, cand));
            }
        }
    }
    let (mut base_clean, mut cand_clean, mut cand_only, mut base_only) = (0usize, 0usize, 0usize, 0usize);
    let mut per_family: BTreeMap<String, usize> = BTreeMap::new();
    let (mut base_shell, mut cand_shell, mut base_errors, mut cand_errors) = (0u64, 0u64, 0u64, 0u64);
    for (key, base, cand) in &paired {
        *per_family.entry(key.1.clone()).or_default() += 1;
        let (base_ok, cand_ok) = (finished_clean(base), finished_clean(cand));
        base_clean += usize::from(base_ok);
        cand_clean += usize::from(cand_ok);
        cand_only += usize::from(cand_ok && !base_ok);
        base_only += usize::from(base_ok && !cand_ok);
        base_shell += metric_value(base, "shell") as u64;
        cand_shell += metric_value(cand, "shell") as u64;
        base_errors += metric_value(base, "errors") as u64;
        cand_errors += metric_value(cand, "errors") as u64;
    }
    let pairs = paired.len();
    let diff = if pairs > 0 { (cand_clean as f64 - base_clean as f64) / pairs as f64 } else { 0.0 };
    let ratios: Vec<MetricRatio> = METRICS.iter().map(|(label, metric)| metric_ratios(&metric_pairs(&paired, metric), label)).collect();
    let biased: Vec<(JobKey, &Value, &Value)> = paired.iter().filter(|(_, base, cand)| finished_clean(base) && finished_clean(cand)).map(|(key, base, cand)| (key.clone(), *base, *cand)).collect();
    let biased_ratios: Vec<MetricRatio> = METRICS.iter().map(|(label, metric)| metric_ratios(&metric_pairs(&biased, metric), label)).collect();
    PairStats {
        pairs,
        base_clean,
        cand_clean,
        diff,
        sign_p: sign_p_two_sided(cand_only, base_only),
        cand_only,
        base_only,
        ratios,
        biased_ratios,
        excluded,
        per_family,
        base_shell,
        cand_shell,
        base_errors,
        cand_errors,
    }
}

#[cfg(test)]
mod tests {
    use super::pair;
    use serde_json::{Value, json};

    fn record(arm: &str, seed: u64, clean: bool, cost_usd: f64) -> Value {
        json!({
            "arm": arm, "family": "route", "variant": "generated", "seed": seed,
            "cost_usd": cost_usd,
            "grade": {"pass": clean, "clean_strict": clean, "finished": clean},
            "tokens": {"total": 100}, "tool_calls": {"total": 4}, "shell_calls": 2, "errors": 0, "wall_s": 10.0,
        })
    }

    #[test]
    fn a_failed_run_counts_at_its_full_spend_in_the_ratio() {
        let mut records = Vec::new();
        for seed in 1..=6 {
            records.push(record("kicad-skill", seed, true, 1.0));
        }
        for seed in 1..=3 {
            records.push(record("kelvin", seed, true, 1.0));
        }
        for seed in 4..=6 {
            records.push(record("kelvin", seed, false, 4.0));
        }
        let stats = pair(&records, "kicad-skill", "kelvin");
        assert_eq!(stats.pairs, 6);
        assert_eq!((stats.cand_clean, stats.base_clean), (3, 6));
        let tokens = stats.ratios.iter().find(|ratio| ratio.metric == "cost-weighted tokens").expect("tokens ratio");
        assert!((tokens.ratio - 2.5).abs() < 1e-9, "candidate median cost is 2.5 USD against a baseline median of 1 USD, got {}", tokens.ratio);
        let biased = stats.biased_ratios.iter().find(|ratio| ratio.metric == "cost-weighted tokens").expect("biased tokens ratio");
        assert!((biased.ratio - 1.0).abs() < 1e-9, "both-clean jobs cost the same on both arms, got {}", biased.ratio);
    }
}
