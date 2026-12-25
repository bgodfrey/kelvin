use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use kelvin_engine::sexpr;
use serde_json::Value;

use super::board::text_of;
use super::Verdict;

use crate::fs_util::copy_tree;

const LIMIT: Duration = Duration::from_secs(1800);

pub struct Report {
    pub counts: BTreeMap<String, usize>,
    pub unconnected: usize,
    pub violations: Vec<Value>,
}

impl Report {
    pub fn count(&self, kind: &str) -> usize {
        self.counts.get(kind).copied().unwrap_or(0)
    }
}

fn copy_project(work: &Path, scratch: &Path, name: &str) -> Result<PathBuf, String> {
    let target = scratch.join(name);
    if target.exists() {
        fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
    }
    copy_tree(work, &target).map_err(|error| error.to_string())?;
    Ok(target)
}

fn is_rule_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "kicad_pro" || ext == "kicad_dru")
}

fn rules_from(copy: &Path, rules: &Path) -> Result<(), String> {
    for entry in fs::read_dir(copy).map_err(|e| e.to_string())?.flatten().filter(|entry| is_rule_file(&entry.path())) {
        fs::remove_file(entry.path()).map_err(|e| e.to_string())?;
    }
    for entry in fs::read_dir(rules).map_err(|e| e.to_string())?.flatten().filter(|entry| is_rule_file(&entry.path())) {
        fs::copy(entry.path(), copy.join(entry.file_name())).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub struct Run<'a> {
    pub project: &'a Path,
    pub rules: Option<&'a Path>,
    pub scratch: &'a Path,
    pub label: &'a str,
    pub kept: Option<&'a Path>,
    pub config: Option<&'a Path>,
}

pub fn run(args: &[&str], design_file: &str, at: &Run) -> Result<String, String> {
    let Run { project, rules, scratch, label, kept, config } = *at;
    if let Some(text) = kept.and_then(|kept| fs::read_to_string(kept).ok()) {
        return Ok(text);
    }
    let copy = copy_project(project, scratch, label)?;
    if let Some(rules) = rules {
        rules_from(&copy, rules)?;
    }
    let out = scratch.join(format!("{label}.out"));
    let mut command = crate::kicad_cli::command();
    command.args(args).arg("--output").arg(&out).arg(copy.join(design_file)).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(config) = config {
        command.env("KICAD_CONFIG_HOME", config);
    }
    let code = crate::oracle_run::run_child(&mut command, LIMIT)?;
    let text = fs::read_to_string(&out).map_err(|e| format!("kicad-cli {} ended with {code} and wrote no report: {e}", args.join(" ")))?;
    if let Some(kept) = kept {
        fs::create_dir_all(kept.parent().expect("a kept report has a folder")).map_err(|e| e.to_string())?;
        fs::write(kept, &text).map_err(|e| e.to_string())?;
    }
    Ok(text)
}

fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("the report is not JSON: {e}"))
}

pub fn report(json: Value, unconnected_key: &str) -> Report {
    let mut counts = BTreeMap::new();
    let mut violations = Vec::new();
    for sheet_or_board in json["sheets"].as_array().cloned().unwrap_or_else(|| vec![json.clone()]) {
        for violation in sheet_or_board["violations"].as_array().into_iter().flatten() {
            *counts.entry(violation["type"].as_str().unwrap_or("?").to_string()).or_insert(0) += 1;
            violations.push(violation.clone());
        }
    }
    let unconnected = json[unconnected_key].as_array().map_or(0, Vec::len);
    Report { counts, unconnected, violations }
}

pub fn drc(board_file: &str, at: &Run) -> Result<Report, String> {
    let text = run(&["pcb", "drc", "--format", "json", "--severity-all", "--refill-zones"], board_file, at)?;
    Ok(report(json(&text)?, "unconnected_items"))
}

pub fn erc(schematic_file: &str, at: &Run) -> Result<Report, String> {
    let text = run(&["sch", "erc", "--format", "json", "--severity-all"], schematic_file, at)?;
    Ok(report(json(&text)?, "unconnected_items"))
}

pub type Nets = BTreeMap<String, BTreeSet<(String, String)>>;

pub fn netlist(schematic_file: &str, at: &Run) -> Result<Nets, String> {
    let text = run(&["sch", "export", "netlist", "--format", "kicadsexpr"], schematic_file, at)?;
    let root = sexpr::parse(&text).map_err(|e| e.to_string())?;
    let mut nets = Nets::new();
    for net in root.child("nets").into_iter().flat_map(kelvin_engine::sexpr::List::children).filter(|net| net.name() == "net") {
        let name = net.child("name").map(|n| text_of(n, 0)).unwrap_or_default();
        let nodes = net
            .children()
            .filter(|node| node.name() == "node")
            .map(|node| (node.child("ref").map(|r| text_of(r, 0)).unwrap_or_default(), node.child("pin").map(|p| text_of(p, 0)).unwrap_or_default()))
            .collect();
        nets.insert(name, nodes);
    }
    Ok(nets)
}

pub fn render(board_file: &str, side: &str, at: &Run) -> Result<PathBuf, String> {
    let Run { project, scratch, label, kept, .. } = *at;
    let out = kept.map_or_else(|| scratch.join(format!("{label}.png")), Path::to_path_buf);
    if out.exists() {
        return Ok(out);
    }
    let copy = copy_project(project, scratch, label)?;
    if let Some(folder) = out.parent() {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let mut command = crate::kicad_cli::command();
    command.args(["pcb", "render", "--side", side, "-w", "1600", "-h", "1200", "--output"]).arg(&out).arg(copy.join(board_file)).stdout(Stdio::null()).stderr(Stdio::null());
    let code = crate::oracle_run::run_child(&mut command, LIMIT)?;
    if out.exists() { Ok(out) } else { Err(format!("kicad-cli pcb render ended with {code} and wrote no picture")) }
}

pub fn upgraded_sheets(sheets: &[&str], at: &Run) -> Result<PathBuf, String> {
    let copy = copy_project(at.project, at.scratch, at.label)?;
    for sheet in sheets {
        let mut command = crate::kicad_cli::command();
        command.args(["sch", "upgrade", "--force"]).arg(copy.join(sheet)).stdout(Stdio::null()).stderr(Stdio::null());
        let code = crate::oracle_run::run_child(&mut command, LIMIT)?;
        if code != 0 {
            return Err(format!("kicad-cli sch upgrade of {sheet} ended with {code}"));
        }
    }
    Ok(copy)
}

pub fn pin_nets(nets: &Nets) -> BTreeMap<(String, String), String> {
    nets.iter().flat_map(|(name, nodes)| nodes.iter().map(move |node| (node.clone(), name.clone()))).collect()
}

pub fn no_new_violations(name: &str, base: &Report, now: &Report, ignored: &[&str]) -> Verdict {
    let kinds: BTreeSet<&String> = base.counts.keys().chain(now.counts.keys()).collect();
    let grown: Vec<String> = kinds
        .into_iter()
        .filter(|kind| !ignored.contains(&kind.as_str()) && now.count(kind) > base.count(kind))
        .map(|kind| format!("{kind} {}->{}", base.count(kind), now.count(kind)))
        .collect();
    let unconnected_grew = now.unconnected > base.unconnected;
    let mut detail = if grown.is_empty() { "no rule has more violations than the original".to_string() } else { format!("more violations: {}", grown.join(", ")) };
    detail.push_str(&format!("; unconnected {}->{}", base.unconnected, now.unconnected));
    Verdict::new(name, grown.is_empty() && !unconnected_grew, detail)
}

pub fn describe(report: &Report) -> String {
    let rules: Vec<String> = report.counts.iter().map(|(kind, n)| format!("{kind} {n}")).collect();
    format!("{} violations [{}], unconnected {}", report.violations.len(), rules.join(", "), report.unconnected)
}
