use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use super::app;
use super::arms::ArmSpec;
use super::grade::grade;
use super::spec::{Expect, Family, Job, Request, Seeding, Variant, fill, full_prompt, generate};
use crate::bench_ax::{agent_command, agent_finish, agent_run, write_json};

pub struct Order<'a> {
    pub family: Family,
    pub variant: Variant,
    pub seed: u64,
    pub source: Option<&'a Path>,
    pub arm: ArmSpec,
    pub repeat: u64,
}

pub(crate) fn run_folder(root: &Path, arm: &str, family: Family, variant: Variant, seed: u64, repeat: u64) -> PathBuf {
    let base = format!("{}-{}-{}", family.name(), variant.name(), seed);
    if repeat > 0 {
        root.join(arm).join(format!("{base}-r{repeat}"))
    } else {
        root.join(arm).join(base)
    }
}

pub fn make(order: &Order, folder: &Path) -> Result<Job, String> {
    if order.family == Family::App && order.arm.name != "kelvin" {
        return Err("the app family runs with the kelvin arm and the app launch configuration".into());
    }
    let made = generate(&Request { family: order.family, variant: order.variant, seed: order.seed, source: order.source })?;
    if order.variant == Variant::Sealed && order.family == Family::Review && folder.join("baseline").symlink_metadata().is_ok() {
        return Err("a sealed review must use a fresh folder without an earlier baseline".to_string());
    }
    for name in ["seed", "work", "client", "bin"] {
        let old = folder.join(name);
        if old.exists() {
            fs::remove_dir_all(&old).map_err(|e| format!("clear {}: {e}", old.display()))?;
        }
    }
    fill(&made.seeding, &folder.join("seed"))?;
    fill(&Seeding { copy: Some(folder.join("seed")), write: Vec::new() }, &folder.join("work"))?;
    fs::write(folder.join("prompt.txt"), full_prompt(&made.job, &order.arm)).map_err(|e| e.to_string())?;
    Ok(made.job)
}

pub fn save_job(order: &Order, job: &Job, folder: &Path) -> Result<(), String> {
    if job.variant == Variant::Sealed && job.family == Family::Review
        && let Some(original) = order.source.map(|source| source.join("baseline")).filter(|path| path.is_dir())
    {
        let baseline = folder.join("baseline");
        fs::create_dir(&baseline).map_err(|e| format!("create {}: {e}", baseline.display()))?;
        fill(&Seeding { copy: Some(original), write: Vec::new() }, &baseline)?;
    }
    write_json(&folder.join("job.json"), &serde_json::to_value(job).map_err(|e| e.to_string())?)
}

fn remove_job(folder: &Path) -> Result<(), String> {
    let path = folder.join("job.json");
    match fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("remove {}: {error}", path.display())),
        _ => Ok(()),
    }
}

fn printed(command: &Command, folder: &Path) -> String {
    let words: Vec<String> = std::iter::once(command.get_program()).chain(command.get_args()).map(|word| format!("{:?}", word.to_string_lossy())).collect();
    let environment: Vec<String> = command.get_envs().filter(|(name, value)| *name != "PATH" && *name != kelvin_ax::attach::TOKEN_VAR && value.is_some()).map(|(name, value)| format!("{}={}", name.to_string_lossy(), value.unwrap_or_default().to_string_lossy())).collect();
    format!(
        "would run, in {}:\n  {}\n  environment: {}\n  PATH starts with {}\n  prompt on stdin: {}",
        command.get_current_dir().unwrap_or(folder).display(),
        words.join(" "),
        environment.join(" "),
        folder.join("bin").display(),
        folder.join("prompt.txt").display()
    )
}

fn commit() -> String {
    Command::new("git").args(["log", "-1", "--format=%h"]).output().map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default()
}

fn seal_transcript(root: &Path, arm: &str, folder: &Path) -> Result<(), String> {
    let name = folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let private_dir = root.join("private").join(arm).join(&name);
    fs::create_dir_all(&private_dir).map_err(|e| format!("create {}: {e}", private_dir.display()))?;
    let transcript = folder.join("transcript.jsonl");
    if transcript.is_file() {
        fs::rename(&transcript, private_dir.join("transcript.jsonl")).map_err(|e| format!("move the sealed transcript: {e}"))?;
    }
    let results_dir = root.join("results").join(arm).join(&name);
    fs::create_dir_all(&results_dir).map_err(|e| format!("create {}: {e}", results_dir.display()))?;
    fs::copy(folder.join("run.json"), results_dir.join("run.json")).map_err(|e| format!("copy the sealed run record: {e}"))?;
    Ok(())
}

pub fn run_one(order: &Order, root: &Path, kelvin: Option<&Path>, model: &str, budget_usd: f64, limit: Duration) -> Result<Value, String> {
    if order.arm.needs_kelvin() && kelvin.is_none() {
        return Err(format!("arm {} needs --kelvin BIN", order.arm.name));
    }
    let folder = run_folder(root, order.arm.name, order.family, order.variant, order.seed, order.repeat);
    fs::create_dir_all(&folder).map_err(|e| format!("create {}: {e}", folder.display()))?;
    let job = make(order, &folder)?;
    let withhold_job = order.variant == Variant::Sealed && order.family != Family::App;
    if withhold_job {
        remove_job(&folder)?;
    } else {
        save_job(order, &job, &folder)?;
    }
    let ran = if order.family == Family::App {
        let (host, command) = app::launch(&folder, kelvin, model, budget_usd)?;
        let mut record = agent_finish(&order.arm, &folder, command, model, limit)?;
        record["mcp_tools"] = json!("default");
        match host.finish() {
            Ok(stats) if stats["calls"].as_u64().unwrap_or(0) > 0 => record["attach"] = stats,
            result => {
                record["stop"] = json!("attach_error");
                record["attach_error"] = json!(result.err().unwrap_or_else(|| "the benchmark host received no attached tool calls".into()));
            }
        }
        Ok(record)
    } else {
        agent_run(&order.arm, &folder, kelvin, model, budget_usd, limit)
    };
    if withhold_job {
        save_job(order, &job, &folder)?;
    }
    let mut record = ran?;
    let stop = record["stop"].as_str().unwrap_or("").to_string();
    record["family"] = json!(job.family.name());
    record["variant"] = json!(job.variant.name());
    record["seed"] = json!(job.seed);
    record["repeat"] = json!(order.repeat);
    record["kelvin_commit"] = json!(commit());
    let prepared = match &job.expect {
        Expect::App(wanted) if matches!(wanted.kind, app::Kind::Review(_)) => app::save_review(&folder.join("work"), &record["final"]),
        _ => Ok(()),
    };
    match prepared.and_then(|()| grade(&folder, &job, &stop)) {
        Ok(graded) => record["grade"] = graded,
        Err(error) => {
            record["grade"] = Value::Null;
            record["grade_error"] = json!(error);
        }
    }
    write_json(&folder.join("run.json"), &record)?;
    if order.variant == Variant::Sealed {
        seal_transcript(root, order.arm.name, &folder)?;
    }
    Ok(record)
}

pub fn run(order: &Order, root: &Path, kelvin: Option<&Path>, model: &str, budget_usd: f64, limit: Duration, dry: bool) -> Result<(), String> {
    if order.arm.needs_kelvin() && kelvin.is_none() {
        return Err(format!("arm {} needs --kelvin BIN", order.arm.name));
    }
    let folder = run_folder(root, order.arm.name, order.family, order.variant, order.seed, order.repeat);
    if dry {
        fs::create_dir_all(&folder).map_err(|e| format!("create {}: {e}", folder.display()))?;
        let job = make(order, &folder)?;
        save_job(order, &job, &folder)?;
        if order.family == Family::App {
            let (host, command) = app::launch(&folder, kelvin, model, budget_usd)?;
            println!("{}", printed(&command, &folder));
            host.finish()?;
        } else {
            let command = agent_command(&order.arm, &folder, kelvin, model, budget_usd)?;
            println!("{}", printed(&command, &folder));
        }
        return Ok(());
    }
    let record = run_one(order, root, kelvin, model, budget_usd, limit)?;
    if let Some(error) = record["attach_error"].as_str() {
        return Err(format!("app attachment failed: {error}"));
    }
    let grade_text = match record.get("grade_error") {
        Some(error) => format!("grade error: {error}"),
        None => format!("pass {}", record["grade"]["pass"]),
    };
    println!("{} {} {}: {}, {} tool calls, {:.2} USD", record["family"].as_str().unwrap_or_default(), record["seed"].as_u64().unwrap_or(0), order.arm.name, grade_text, record["tool_calls"]["total"], record["cost_usd"].as_f64().unwrap_or(0.0));
    Ok(())
}

pub fn regrade(folder: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(folder.join("job.json")).map_err(|e| format!("read {}: {e}", folder.join("job.json").display()))?;
    let job: Job = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", folder.join("job.json").display()))?;
    let kept = fs::read_to_string(folder.join("run.json")).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let stop = kept.as_ref().and_then(|record| record["stop"].as_str()).unwrap_or("success");
    let graded = grade(folder, &job, &stop)?;
    if let Some(mut record) = kept {
        record["grade"] = graded.clone();
        if let Some(fields) = record.as_object_mut() {
            fields.remove("grade_error");
        }
        write_json(&folder.join("run.json"), &record)?;
    }
    Ok(graded)
}
