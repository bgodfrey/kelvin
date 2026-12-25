use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kelvin_engine::core::{Call, Engine};
use serde_json::{Value, json};

pub(crate) fn apply(engine: &mut Engine, command: &str, args: Value) -> Result<Value, String> {
    let applied = engine.apply_batch(&[Call { command: command.into(), args }]).map_err(|e| format!("{command}: {}", e.error))?;
    Ok(applied.output.into_iter().next().unwrap_or(Value::Null))
}

pub(crate) fn strip_copper(engine: &mut Engine, nets: Option<&BTreeSet<i32>>) -> Result<(), String> {
    let ids: Vec<String> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter(|track| nets.is_none_or(|nets| nets.contains(&crate::route_bench::track_net(track))))
        .map(|track| track.uuid().to_string())
        .collect();
    if !ids.is_empty() {
        apply(engine, "item.delete", json!({ "ids": ids }))?;
    }
    Ok(())
}

pub(super) fn nudge(engine: &mut Engine, reference: &str, dx_nm: i64, rotate: bool) -> Result<(), String> {
    let board = engine.design().pcb();
    let found = board.footprints.iter().find(|footprint| footprint.reference() == reference).ok_or_else(|| format!("the board has no footprint {reference}"))?;
    let id = found.uuid.to_string();
    if dx_nm != 0 {
        apply(engine, "item.move", json!({ "ids": [id], "dx": dx_nm }))?;
    }
    if rotate {
        apply(engine, "board_item.rotate", json!({ "ids": [id], "angle": 90 }))?;
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Counts {
    pub errors: BTreeMap<String, u64>,
    pub warnings: BTreeMap<String, u64>,
    pub unconnected: u64,
}

impl Counts {
    pub(crate) fn total(map: &BTreeMap<String, u64>) -> u64 {
        map.values().sum()
    }

    pub(crate) fn all(&self) -> BTreeMap<String, u64> {
        let mut all = self.errors.clone();
        for (kind, n) in &self.warnings {
            *all.entry(kind.clone()).or_default() += n;
        }
        all
    }
}

pub(crate) fn counts(report: &Value) -> Counts {
    let mut counts = Counts { unconnected: report["unconnected_items"].as_array().map_or(0, Vec::len) as u64, ..Counts::default() };
    for violation in report["violations"].as_array().into_iter().flatten() {
        let list = match violation["severity"].as_str() {
            Some("error") => &mut counts.errors,
            Some("warning") => &mut counts.warnings,
            _ => continue,
        };
        *list.entry(violation["type"].as_str().unwrap_or("unknown").to_string()).or_default() += 1;
    }
    counts
}

pub(crate) fn added(before: &BTreeMap<String, u64>, after: &BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    after.iter().filter_map(|(kind, n)| n.checked_sub(before.get(kind).copied().unwrap_or(0)).filter(|more| *more > 0).map(|more| (kind.clone(), more))).collect()
}

pub(crate) fn drc(board: &Path, report: &Path, limit: std::time::Duration) -> Result<Value, String> {
    crate::route_bench::kicad_drc_report(board, report, limit)
}

pub(super) fn designer_drc(source: &Path, cache: &Path, scratch: &Path, limit: std::time::Duration) -> Result<Value, String> {
    if let Ok(text) = std::fs::read_to_string(cache)
        && let Ok(report) = serde_json::from_str(&text)
    {
        return Ok(report);
    }
    let board = crate::router::copy_project(source, scratch);
    drc(&board, cache, limit)
}

pub(crate) fn snapshot(board: &Path, dir: &Path) -> PathBuf {
    crate::router::copy_project(board, dir)
}
