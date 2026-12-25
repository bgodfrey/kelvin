use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::copper;

const LIMIT: Duration = Duration::from_secs(1800);
const KICAD_STOPS_AT: usize = 199;
const KICAD_STOPS_EARLY_AT: usize = 499;
const PADS_IN_A_PART: usize = 450;

const COPPER_FAULTS: [&str; 24] = [
    "annular_width", "clearance", "connection_width", "copper_edge_clearance", "copper_sliver", "creepage", "diff_pair_gap_out_of_range",
    "diff_pair_uncoupled_length_too_long", "drill_out_of_range", "hole_clearance", "hole_to_hole", "holes_co_located", "isolated_copper",
    "items_not_allowed", "microvia_drill_out_of_range", "shorting_items", "solder_mask_bridge", "starved_thermal", "track_dangling", "track_width",
    "tracks_crossing", "unconnected_items", "via_dangling", "via_diameter",
];
const ONLY_WARNED: [&str; 7] = ["connection_width", "copper_sliver", "hole_to_hole", "holes_co_located", "isolated_copper", "track_dangling", "via_dangling"];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Finding {
    pub(super) kind: String,
    pub(super) severity: String,
    pub(super) items: Vec<Item>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Item {
    pub(super) id: String,
    pub(super) what: String,
    pub(super) x_mm: f64,
    pub(super) y_mm: f64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub(super) struct Report {
    pub(super) violations: Vec<Finding>,
    pub(super) open: Vec<Finding>,
    pub(super) open_is_a_floor: bool,
}

pub(super) fn judged_rules(project: &str) -> Result<String, String> {
    let mut project: Value = serde_json::from_str(project).map_err(|e| format!("the project file: {e}"))?;
    let severities = &mut project["board"]["design_settings"]["rule_severities"];
    for kind in COPPER_FAULTS {
        if severities[kind] == "ignore" {
            severities[kind] = json!(if ONLY_WARNED.contains(&kind) { "warning" } else { "error" });
        }
    }
    serde_json::to_string_pretty(&project).map_err(|e| e.to_string())
}

fn only_connections(project: &str) -> Result<String, String> {
    let mut project: Value = serde_json::from_str(project).map_err(|e| format!("the project file: {e}"))?;
    if let Some(severities) = project["board"]["design_settings"]["rule_severities"].as_object_mut() {
        for (kind, severity) in severities.iter_mut() {
            *severity = json!(if kind == "unconnected_items" { "error" } else { "ignore" });
        }
    }
    serde_json::to_string(&project).map_err(|e| e.to_string())
}

fn findings(report: &Value, list: &str) -> Result<Vec<Finding>, String> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let item = |item: &Value| Item { id: text(&item["uuid"]), what: text(&item["description"]), x_mm: item["pos"]["x"].as_f64().unwrap_or(0.0), y_mm: item["pos"]["y"].as_f64().unwrap_or(0.0) };
    let list = report[list].as_array().ok_or_else(|| format!("KiCad's report has no list {list}"))?;
    Ok(list.iter().map(|found| Finding { kind: text(&found["type"]), severity: text(&found["severity"]), items: found["items"].as_array().into_iter().flatten().map(item).collect() }).collect())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pours {
    FillAndSave,
    AsTheyAre,
}

fn kicad_check(board: &Path, pours: Pours) -> Result<Report, String> {
    let file = board.with_extension("drc.json");
    let mut command = crate::kicad_cli::command();
    command.args(["pcb", "drc", "--format", "json", "--severity-all", "--all-track-errors"]);
    if pours == Pours::FillAndSave {
        command.args(["--refill-zones", "--save-board"]);
    }
    if let Err(e) = fs::remove_file(&file) && e.kind() != std::io::ErrorKind::NotFound {
        return Err(format!("remove {}: {e}", file.display()));
    }
    command.arg("--output").arg(&file).arg(board).stdout(Stdio::null()).stderr(Stdio::null());
    crate::oracle_run::run_oracle(&mut command, LIMIT, &[0]).map_err(|e| format!("KiCad's check of {}: {e}", board.display()))?;
    read_report(&fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?, board)
}

pub(super) fn read_report(text: &str, board: &Path) -> Result<Report, String> {
    let report: Value = serde_json::from_str(text).map_err(|e| format!("KiCad's report: {e}"))?;
    if report["source"].as_str() != board.file_name().and_then(|name| name.to_str()) || report["coordinate_units"] != "mm" {
        return Err(format!("KiCad's report is not about {}", board.display()));
    }
    Ok(Report { violations: findings(&report, "violations")?, open: findings(&report, "unconnected_items")?, open_is_a_floor: false })
}

fn parts(pads: &BTreeMap<&str, usize>) -> Vec<BTreeSet<String>> {
    let mut nets: Vec<(&str, usize)> = pads.iter().filter(|(_, pads)| **pads > 1).map(|(net, pads)| (*net, *pads)).collect();
    nets.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let mut parts: Vec<(usize, BTreeSet<String>)> = Vec::new();
    for (net, pads) in nets {
        match parts.iter_mut().find(|(sum, _)| sum + pads <= PADS_IN_A_PART) {
            Some((sum, part)) => {
                *sum += pads;
                part.insert(net.to_string());
            }
            None => parts.push((pads, BTreeSet::from([net.to_string()]))),
        }
    }
    parts.into_iter().map(|(_, part)| part).collect()
}

fn open_by_parts(board: &Path) -> Result<(Vec<Finding>, bool), String> {
    let text = fs::read_to_string(board).map_err(|e| format!("read {}: {e}", board.display()))?;
    let dir = board.with_extension("parts");
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let rules = only_connections(&fs::read_to_string(board.with_extension("kicad_pro")).map_err(|e| format!("read the project: {e}"))?)?;
    let (mut open, mut floor) = (Vec::new(), false);
    for (at, part) in parts(&copper::pads_by_net(&text)).iter().enumerate() {
        let file = dir.join(format!("part{at}.kicad_pcb"));
        let nets = part.iter().map(String::as_str).collect();
        fs::write(&file, copper::only_nets(&text, &nets)).and_then(|()| fs::write(file.with_extension("kicad_pro"), &rules)).map_err(|e| format!("write {}: {e}", file.display()))?;
        let found = kicad_check(&file, Pours::AsTheyAre)?.open;
        floor |= found.len() >= KICAD_STOPS_EARLY_AT;
        open.extend(found);
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("remove {}: {e}", dir.display()))?;
    Ok((open, floor))
}

pub(super) fn fill_and_check(board: &Path) -> Result<Report, String> {
    let project = board.with_extension("kicad_pro");
    let rules = fs::read(&project).map_err(|e| format!("read {}: {e}", project.display()))?;
    let mut report = kicad_check(board, Pours::FillAndSave)?;
    fs::write(&project, rules).map_err(|e| format!("write {}: {e}", project.display()))?;
    report.one_bridge_per_opening();
    if report.open.len() >= KICAD_STOPS_EARLY_AT {
        (report.open, report.open_is_a_floor) = open_by_parts(board)?;
    }
    Ok(report)
}

type Key<'a> = (&'a str, &'a str, Vec<&'a str>);

fn key(finding: &Finding) -> Key<'_> {
    let mut ids: Vec<&str> = finding.items.iter().map(|item| item.id.as_str()).collect();
    ids.sort_unstable();
    (&finding.kind, &finding.severity, ids)
}

fn is_routing(item: &Item) -> bool {
    ["Track", "Arc", "Via", "Zone"].iter().any(|word| item.what.starts_with(word))
}

fn is_pad(item: &Item) -> bool {
    item.what.contains("Pad ") || item.what.contains("pad ")
}

impl Report {
    pub(super) fn one_bridge_per_opening(&mut self) {
        let mut seen = BTreeSet::new();
        self.violations.retain_mut(|finding| {
            if finding.kind != "solder_mask_bridge" {
                return true;
            }
            for passes_by in [is_routing, is_pad] {
                if !finding.items.iter().all(passes_by) {
                    finding.items.retain(|item| !passes_by(item));
                }
            }
            let mut ids: Vec<String> = finding.items.iter().map(|item| item.id.clone()).collect();
            ids.sort_unstable();
            seen.insert((finding.severity.clone(), ids))
        });
    }

    pub(super) fn new_since<'a>(&'a self, before: &'a Report) -> Vec<&'a Finding> {
        let mut known: BTreeMap<Key, usize> = BTreeMap::new();
        for finding in &before.violations {
            *known.entry(key(finding)).or_default() += 1;
        }
        self.violations.iter().filter(|finding| match known.get_mut(&key(finding)) {
            Some(left) if *left > 0 => {
                *left -= 1;
                false
            }
            _ => true,
        }).collect()
    }

    pub(super) fn cut_short(&self) -> Vec<String> {
        let limit = |kind: &str| if kind == "clearance" { KICAD_STOPS_EARLY_AT } else { KICAD_STOPS_AT };
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for finding in &self.violations {
            *counts.entry(&finding.kind).or_default() += 1;
        }
        counts.into_iter().filter(|(kind, count)| COPPER_FAULTS.contains(kind) && *count >= limit(kind)).map(|(kind, _)| kind.to_string()).collect()
    }
}

pub(super) fn count<'a>(findings: impl IntoIterator<Item = &'a Finding>, severity: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for finding in findings.into_iter().filter(|finding| finding.severity == severity) {
        *counts.entry(finding.kind.clone()).or_default() += 1;
    }
    counts
}
