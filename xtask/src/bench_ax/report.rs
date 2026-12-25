use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

const BEGIN: &str = "<!-- bench-ax tables -->";
const END: &str = "<!-- end of bench-ax tables -->";

struct Row {
    task: u64,
    title: String,
    arm: String,
    pass: Option<bool>,
    tokens: u64,
    fresh: u64,
    cache_read: u64,
    output: u64,
    calls: u64,
    mcp: u64,
    wall: f64,
    cost: f64,
    host: String,
    model: String,
    claude: String,
    failed: Vec<String>,
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn rows(root: &Path) -> Vec<Row> {
    let mut rows = Vec::new();
    for arm in ["kelvin", "kicad"] {
        let Ok(entries) = fs::read_dir(root.join(arm)) else { continue };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join("run.json").exists()).collect();
        dirs.sort();
        for dir in dirs {
            let Some(run) = read(&dir.join("run.json")) else { continue };
            let check = read(&dir.join("check.json"));
            rows.push(Row {
                task: run["task"].as_u64().unwrap_or(0),
                title: run["title"].as_str().unwrap_or_default().to_string(),
                arm: arm.to_string(),
                pass: check.as_ref().and_then(|c| c["pass"].as_bool()),
                tokens: run["tokens"]["total"].as_u64().unwrap_or(0),
                fresh: run["tokens"]["input"].as_u64().unwrap_or(0) + run["tokens"]["cache_write"].as_u64().unwrap_or(0),
                cache_read: run["tokens"]["cache_read"].as_u64().unwrap_or(0),
                output: run["tokens"]["output"].as_u64().unwrap_or(0),
                calls: run["tool_calls"]["total"].as_u64().unwrap_or(0),
                mcp: run["tool_calls"]["mcp"].as_u64().unwrap_or(0),
                wall: run["wall_s"].as_f64().unwrap_or(0.0),
                cost: run["cost_usd"].as_f64().unwrap_or(0.0),
                host: run["host"].as_str().unwrap_or_default().to_string(),
                model: run["model"].as_str().unwrap_or_default().to_string(),
                claude: run["claude_code"].as_str().unwrap_or_default().to_string(),
                failed: check
                    .as_ref()
                    .and_then(|c| c["checks"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .filter(|v| v["ok"] == false)
                    .map(|v| v["name"].as_str().unwrap_or_default().to_string())
                    .collect(),
            });
        }
    }
    rows.sort_by(|a, b| a.task.cmp(&b.task).then(a.arm.cmp(&b.arm)));
    rows
}

const SONNET_INPUT_USD_PER_TOKEN: f64 = 2.0e-6;

impl Row {
    fn weighted(&self) -> f64 {
        self.cost / SONNET_INPUT_USD_PER_TOKEN
    }
}

fn median(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    if values.len() % 2 == 1 { values[mid] } else { (values[mid - 1] + values[mid]) / 2.0 }
}

fn summary(out: &mut String, rows: &[Row]) {
    out.push_str("| Arm | Pass, all | Pass, dev 1-8 | Pass, held-out 9-12 | Tokens, median | Tokens, total | Fresh input | Cache read | Output | Cost-weighted | Tool calls, total | Wall s, total | Cost USD |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    for arm in ["kelvin", "kicad"] {
        let mine: Vec<&Row> = rows.iter().filter(|r| r.arm == arm).collect();
        if mine.is_empty() {
            continue;
        }
        let passed = |range: std::ops::RangeInclusive<u64>| {
            let set: Vec<&&Row> = mine.iter().filter(|r| range.contains(&r.task)).collect();
            format!("{}/{}", set.iter().filter(|r| r.pass == Some(true)).count(), set.len())
        };
        let _ = writeln!(
            out,
            "| {arm} | {} | {} | {} | {:.0} | {} | {} | {} | {} | {:.0} | {} | {:.0} | {:.2} |",
            passed(1..=12),
            passed(1..=8),
            passed(9..=12),
            median(mine.iter().map(|r| r.tokens as f64).collect()),
            mine.iter().map(|r| r.tokens).sum::<u64>(),
            mine.iter().map(|r| r.fresh).sum::<u64>(),
            mine.iter().map(|r| r.cache_read).sum::<u64>(),
            mine.iter().map(|r| r.output).sum::<u64>(),
            mine.iter().map(|r| r.weighted()).sum::<f64>(),
            mine.iter().map(|r| r.calls).sum::<u64>(),
            mine.iter().map(|r| r.wall).sum::<f64>(),
            mine.iter().map(|r| r.cost).sum::<f64>()
        );
    }
}

pub fn write(args: &[&str]) -> Result<(), String> {
    let mut out_file = None;
    let mut labelled = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match *word {
            "--out" => out_file = words.next().map(PathBuf::from),
            pair => {
                let (label, root) = pair.split_once('=').ok_or_else(|| format!("{pair:?} is not label=root"))?;
                labelled.push((label.to_string(), PathBuf::from(root)));
            }
        }
    }
    let out_file = out_file.ok_or("--out FILE is required")?;
    let mut out = String::new();
    for (label, root) in &labelled {
        let rows = rows(root);
        let model: Vec<&str> = rows.iter().map(|r| r.model.as_str()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let claude: Vec<&str> = rows.iter().map(|r| r.claude.as_str()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let _ = writeln!(out, "## {label}\n\nModel {}, Claude Code {}.\n", model.join(", "), claude.join(", "));
        summary(&mut out, &rows);
        out.push_str("\n| # | Task | Arm | Pass | Tokens | Fresh input | Cache read | Output | Cost-weighted | Tool calls (MCP) | Wall s | Cost USD | Host | Failed checks |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
        for row in &rows {
            let pass = match row.pass {
                Some(true) => "pass",
                Some(false) => "fail",
                None => "not checked",
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {pass} | {} | {} | {} | {} | {:.0} | {} ({}) | {:.0} | {:.2} | {} | {} |",
                row.task,
                row.title,
                row.arm,
                row.tokens,
                row.fresh,
                row.cache_read,
                row.output,
                row.weighted(),
                row.calls,
                row.mcp,
                row.wall,
                row.cost,
                row.host,
                row.failed.join(", ")
            );
        }
        out.push('\n');
    }
    let page = match fs::read_to_string(&out_file).ok().and_then(|page| {
        let start = page.find(BEGIN)? + BEGIN.len();
        let end = page[start..].find(END)? + start;
        Some(format!("{}\n{out}{}", &page[..start], &page[end..]))
    }) {
        Some(page) => page,
        None => format!("{BEGIN}\n{out}{END}\n"),
    };
    fs::write(&out_file, page).map_err(|e| format!("write {}: {e}", out_file.display()))?;
    println!("wrote {}", out_file.display());
    Ok(())
}
