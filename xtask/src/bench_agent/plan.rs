use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::arms;
use super::run::{self, Order};
use super::spec::Family;
use super::stats;
use super::suite::{Expansion, Plan, Runner};
use crate::bench_ax::{DEFAULT_BUDGET_USD, MODEL, write_json};

const NIGHTLY_BUDGET_USD: f64 = 20.0;
const NIGHTLY_ARM: &str = "kelvin";
const NIGHTLY_FAMILIES: [Family; 4] = [Family::Design, Family::Route, Family::Review, Family::Change];
const SEEDS_POLICY: &str = "fresh each night: seeds are drawn from the operating system when the night starts, written into plan.lock.json in the suite root and into this file; a resumed night reuses the seeds in its lock file, and a new night in a new root draws new seeds";

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct RunRow {
    pub seed: u64,
    pub pass: bool,
    pub calls: u64,
    pub shell_calls: u64,
    pub errors: u64,
    pub cost_usd: f64,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct FamilyNight {
    pub family: String,
    #[serde(default)]
    pub seeds: Vec<u64>,
    #[serde(default)]
    pub runs: Vec<RunRow>,
}

impl FamilyNight {
    pub fn pass_rate(&self) -> f64 {
        if self.runs.is_empty() {
            0.0
        } else {
            self.runs.iter().filter(|run| run.pass).count() as f64 / self.runs.len() as f64
        }
    }

    pub fn cost_usd(&self) -> f64 {
        self.runs.iter().map(|run| run.cost_usd).sum()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct NightResult {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub kelvin_commit: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub arm: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub budget_usd: f64,
    #[serde(default)]
    pub spent_usd: f64,
    #[serde(default)]
    pub exit_code: i32,
    #[serde(default)]
    pub seeds_policy: String,
    #[serde(default)]
    pub families: Vec<FamilyNight>,
}

fn normalize_setup_error(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_ascii_digit()).collect()
}

pub(crate) fn failure_signature(record: &Value) -> Option<String> {
    if record["setup_error"] == true {
        return Some(format!("setup error: {}", normalize_setup_error(record["error"].as_str().unwrap_or_default())));
    }
    if record["grade_error"].as_str().is_some() {
        return Some("grade error".to_string());
    }
    if let Some(servers) = record["mcp_servers"].as_array() {
        for server in servers {
            if server["status"] == "failed" {
                return Some(format!("mcp server failed to connect: {}", normalize_setup_error(server["name"].as_str().unwrap_or_default())));
            }
        }
    }
    let stop = record["stop"].as_str().unwrap_or("unknown");
    if stop != "success" {
        return Some(format!("did not finish (stop {stop})"));
    }
    None
}

pub(crate) fn streak_after(previous: Option<String>, count: usize, signature: Option<String>) -> (Option<String>, usize) {
    match signature {
        None => (None, 0),
        Some(signature) if previous.as_deref() == Some(signature.as_str()) => (Some(signature), count + 1),
        Some(signature) => (Some(signature), 1),
    }
}

pub(crate) fn nightly_plan(kelvin: Option<PathBuf>, model: Option<String>, budget_usd: f64, root: &Path) -> Plan {
    Plan {
        arms: vec![NIGHTLY_ARM.to_string()],
        families: NIGHTLY_FAMILIES.iter().map(|family| family.name().to_string()).collect(),
        jobs_per_family: 3,
        repeats: 1,
        model,
        max_run_usd: DEFAULT_BUDGET_USD,
        max_total_usd: Some(budget_usd),
        timeout_s: 1800,
        concurrency: 1,
        baseline: None,
        kelvin,
        variant: Some("generated".to_string()),
        sealed: None,
        change_from: Some(root.to_path_buf()),
        stop_after_equal_failures: Some(3),
    }
}

fn commit_of() -> String {
    Command::new("git").args(["log", "-1", "--format=%h"]).output().map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default()
}

pub(crate) fn load_runs(dir: &Path) -> Result<Vec<NightResult>, String> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
    files.sort();
    let mut runs = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
        let mut run: NightResult = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if run.date.is_empty() {
            run.date = file.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        }
        runs.push(run);
    }
    runs.sort_by(|a, b| a.date.cmp(&b.date));
    Ok(runs)
}

fn build_result(date: &str, model: &str, budget_usd: f64, exit_code: i32, expansions: &[Expansion], records: &[Value]) -> NightResult {
    let mut families = Vec::new();
    for family in NIGHTLY_FAMILIES {
        let name = family.name();
        let seeds: Vec<u64> = expansions.iter().filter(|run| run.family == name).map(|run| run.seed).collect();
        let runs = records
            .iter()
            .filter(|record| record["family"].as_str() == Some(name))
            .map(|record| RunRow {
                seed: stats::seed_of(record),
                pass: record["grade"]["pass"] == true,
                calls: stats::metric_value(record, "calls") as u64,
                shell_calls: stats::metric_value(record, "shell") as u64,
                errors: stats::metric_value(record, "errors") as u64,
                cost_usd: record["cost_usd"].as_f64().unwrap_or(0.0),
            })
            .collect();
        families.push(FamilyNight { family: name.to_string(), seeds, runs });
    }
    NightResult {
        date: date.to_string(),
        kelvin_commit: commit_of(),
        model: model.to_string(),
        arm: NIGHTLY_ARM.to_string(),
        variant: "generated".to_string(),
        budget_usd,
        spent_usd: records.iter().map(|record| record["cost_usd"].as_f64().unwrap_or(0.0)).sum(),
        exit_code,
        seeds_policy: SEEDS_POLICY.to_string(),
        families,
    }
}

fn regression_lines(previous: &[NightResult], today: &NightResult) -> Vec<String> {
    let mut past: Vec<&NightResult> = previous.iter().filter(|run| run.date < today.date).collect();
    past.sort_by(|a, b| a.date.cmp(&b.date));
    let past: Vec<&NightResult> = past.into_iter().rev().take(5).collect::<Vec<_>>().into_iter().rev().collect();
    let mut out = Vec::new();
    for family in &today.families {
        if family.runs.is_empty() {
            continue;
        }
        let rates: Vec<f64> = past.iter().filter_map(|run| run.families.iter().find(|item| item.family == family.family && !item.runs.is_empty())).map(|item| item.pass_rate()).collect();
        let costs: Vec<f64> = past.iter().filter_map(|run| run.families.iter().find(|item| item.family == family.family && !item.runs.is_empty())).map(|item| item.cost_usd()).collect();
        if rates.is_empty() {
            continue;
        }
        let median_rate = stats::median(&rates);
        let median_cost = stats::median(&costs);
        let rate = family.pass_rate();
        let cost = family.cost_usd();
        let mut reasons = Vec::new();
        if median_rate - rate >= 0.20 {
            reasons.push(format!("pass rate {:.1}% against a median of {:.1}% over the previous {} nights (a drop of {:.1} points)", rate * 100.0, median_rate * 100.0, rates.len(), (median_rate - rate) * 100.0));
        }
        if median_cost > 0.0 && cost > median_cost * 1.50 {
            reasons.push(format!("cost {cost:.2} USD against a median of {median_cost:.2} USD over the previous {} nights (more than 50% more)", costs.len()));
        }
        if !reasons.is_empty() {
            out.push(format!("## {} {}\n\n{}\n", today.date, family.family, reasons.iter().map(|reason| format!("- {reason}")).collect::<Vec<_>>().join("\n")));
        }
    }
    out
}

fn append_regression(path: &Path, entries: &[String]) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let mut text = fs::read_to_string(path).unwrap_or_else(|_| "# Agent regression\n\n".to_string());
    for entry in entries {
        let heading = entry.lines().next().unwrap_or_default();
        if !text.contains(heading) {
            if !text.ends_with("\n\n") {
                text.push('\n');
            }
            text.push_str(entry);
            text.push('\n');
        }
    }
    fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

fn run_with_runner(plan: &Plan, root: &Path, runs_dir: &Path, regression_path: &Path, date: &str, runner: &Runner) -> Result<i32, String> {
    fs::create_dir_all(root).map_err(|e| format!("create {}: {e}", root.display()))?;
    let expansions = super::suite::expand(plan, root)?;
    let code = super::suite::execute_plan(plan, root, runner)?;
    let records = stats::load_records(&[root.to_path_buf()])?;
    let model = plan.model.clone().unwrap_or_else(|| MODEL.to_string());
    let result = build_result(date, &model, plan.max_total_usd.unwrap_or(0.0), code, &expansions, &records);
    fs::create_dir_all(runs_dir).map_err(|e| format!("create {}: {e}", runs_dir.display()))?;
    let result_path = runs_dir.join(format!("{date}.json"));
    write_json(&result_path, &serde_json::to_value(&result).map_err(|e| e.to_string())?)?;
    let mut previous = load_runs(runs_dir)?;
    previous.retain(|run| run.date != date);
    let entries = regression_lines(&previous, &result);
    append_regression(regression_path, &entries)?;
    let spent: f64 = records.iter().map(|record| record["cost_usd"].as_f64().unwrap_or(0.0)).sum();
    println!("nightly {date}: {} runs recorded, {spent:.2} USD spent of {:.2} USD, result {}", result.families.iter().map(|family| family.runs.len()).sum::<usize>(), plan.max_total_usd.unwrap_or(0.0), result_path.display());
    if !entries.is_empty() {
        println!("nightly {date}: {} regression notes appended to {}", entries.len(), regression_path.display());
    }
    Ok(code)
}

fn dry(plan: &Plan, root: &Path) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| format!("create {}: {e}", root.display()))?;
    let expansions = super::suite::expand(plan, root)?;
    println!("nightly --dry: {} runs in {}", expansions.len(), root.display());
    println!("seeds policy: {SEEDS_POLICY}");
    for expansion in &expansions {
        println!("  {} {} {} seed {} repeat {}", expansion.arm, expansion.family, expansion.variant, expansion.seed, expansion.repeat);
    }
    let Some(first) = expansions.first() else { return Ok(()) };
    let spec = arms::by_name(&first.arm)?;
    let family = Family::parse(&first.family)?;
    let variant = super::suite::parse_variant(&first.variant)?;
    let source: Option<PathBuf> = match (family, variant) {
        (Family::Change, _) => Some(super::suite::design_source(plan.change_from.as_deref().ok_or("a change run in a suite needs change_from in the plan")?, &first.arm, variant, first.seed)?),
        _ => None,
    };
    let order = Order { family, variant, seed: first.seed, source: source.as_deref(), arm: spec, repeat: first.repeat };
    let model = plan.model.clone().unwrap_or_else(|| MODEL.to_string());
    println!("first run:");
    run::run(&order, root, plan.kelvin.as_deref(), &model, plan.max_run_usd, Duration::from_secs(plan.timeout_s), true)
}

fn execute_at(args: &[&str], repo: &Path, runner: &Runner) -> Result<ExitCode, String> {
    let mut kelvin: Option<PathBuf> = None;
    let mut model: Option<String> = None;
    let mut root: Option<PathBuf> = None;
    let mut runs_dir: Option<PathBuf> = None;
    let mut date: Option<String> = None;
    let mut budget = NIGHTLY_BUDGET_USD;
    let mut is_dry = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().copied().ok_or_else(|| format!("{word} needs a value"));
        match *word {
            "--kelvin" => kelvin = Some(PathBuf::from(value()?)),
            "--model" => model = Some(value()?.to_string()),
            "--root" => root = Some(PathBuf::from(value()?)),
            "--runs" => runs_dir = Some(PathBuf::from(value()?)),
            "--date" => date = Some(value()?.to_string()),
            "--budget" => budget = value()?.parse().map_err(|_| "--budget takes USD as a number".to_string())?,
            "--dry" => is_dry = true,
            other if other.starts_with("--") => return Err(format!("unknown flag {other}")),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if budget == 0.0 && !is_dry {
        println!("nightly: budget is 0 USD, nothing run");
        return Ok(ExitCode::SUCCESS);
    }
    if budget <= 0.0 {
        return Err("--budget must be positive (or 0 to run nothing)".into());
    }
    let root = root.unwrap_or_else(|| super::suite::default_root().join("nightly"));
    let plan = nightly_plan(kelvin, model, budget, &root);
    if is_dry {
        dry(&plan, &root)?;
        return Ok(ExitCode::SUCCESS);
    }
    let date = date.unwrap_or_else(super::suite::date_string);
    let runs_dir = runs_dir.unwrap_or_else(|| repo.join("docs/ax/runs"));
    let regression_path = repo.join("docs/progress/agent-regression.md");
    let code = run_with_runner(&plan, &root, &runs_dir, &regression_path, &date, runner)?;
    Ok(ExitCode::from(code as u8))
}

pub(crate) fn execute(args: &[&str]) -> Result<ExitCode, String> {
    let repo = super::repo_top()?;
    execute_at(args, &repo, &super::suite::real_runner)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn the_nightly_stops_after_three_equal_failures() {
        let base = std::env::temp_dir().join(format!("kelvin-nightly-a9c-{}", std::process::id()));
        let root = base.join("root");
        let runs = base.join("runs");
        let regression = base.join("agent-regression.md");
        if base.exists() {
            fs::remove_dir_all(&base).unwrap();
        }
        let plan = nightly_plan(None, None, 20.0, &root);
        let calls = Arc::new(AtomicUsize::new(0));
        let runner = {
            let calls = Arc::clone(&calls);
            move |expansion: &Expansion, _root: &Path, _ctx: &super::super::suite::Ctx| -> Result<Value, String> {
                calls.fetch_add(1, Ordering::Relaxed);
                Err(format!("broken build in root/kelvin/design-generated-{} (pid {}): the kelvin server did not start", expansion.seed, expansion.seed))
            }
        };
        let code = run_with_runner(&plan, &root, &runs, &regression, "2026-12-10", &runner).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        assert_eq!(code, 2);
        let log = fs::read_to_string(root.join("suite.log")).unwrap();
        assert!(log.contains("stop: 3 runs in a row failed the same way"), "{log}");
        assert!(log.contains("stopped after equal failures"), "{log}");
        let result: NightResult = serde_json::from_str(&fs::read_to_string(runs.join("2026-12-10.json")).unwrap()).unwrap();
        assert_eq!(result.arm, "kelvin");
        assert_eq!(result.model, MODEL);
        assert!(result.seeds_policy.contains("fresh each night"));
        assert_eq!(result.families.len(), 4);
        assert!(result.families.iter().all(|family| family.seeds.len() == 3), "{:?}", result.families.iter().map(|family| &family.seeds).collect::<Vec<_>>());
        assert_eq!(result.families.iter().map(|family| family.runs.len()).sum::<usize>(), 3);
        fs::remove_dir_all(&base).unwrap();
    }

    pub(crate) fn night(date: &str, passed: usize, total: usize, cost: f64) -> NightResult {
        NightResult {
            date: date.to_string(),
            kelvin_commit: "abc".to_string(),
            model: "m".to_string(),
            arm: "kelvin".to_string(),
            variant: "generated".to_string(),
            budget_usd: 20.0,
            spent_usd: cost,
            exit_code: 0,
            seeds_policy: String::new(),
            families: vec![FamilyNight {
                family: "design".to_string(),
                seeds: Vec::new(),
                runs: (0..total).map(|index| RunRow { seed: index as u64, pass: index < passed, calls: 1, shell_calls: 0, errors: 0, cost_usd: cost / total as f64 }).collect(),
            }],
        }
    }

    #[test]
    fn a_twenty_point_drop_writes_a_regression_note_and_a_nineteen_point_one_does_not() {
        let previous: Vec<NightResult> = (1..=5).map(|day| night(&format!("2026-12-{day:02}"), 90, 100, 5.0)).collect();
        let entries = regression_lines(&previous, &night("2026-12-10", 70, 100, 5.0));
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert!(entries[0].contains("## 2026-12-10 design"), "{}", entries[0]);
        assert!(entries[0].contains("pass rate 70.0% against a median of 90.0%"), "{}", entries[0]);
        let base = std::env::temp_dir().join(format!("kelvin-regression-a9c-{}", std::process::id()));
        if base.exists() {
            fs::remove_dir_all(&base).unwrap();
        }
        let path = base.join("agent-regression.md");
        append_regression(&path, &entries).unwrap();
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.contains("## 2026-12-10 design"), "{written}");
        fs::remove_dir_all(&base).unwrap();
        assert!(regression_lines(&previous, &night("2026-12-10", 71, 100, 5.0)).is_empty());
    }
}
