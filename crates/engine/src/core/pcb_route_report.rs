use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::track::BoardTrack;
use crate::project::project_file::ProjectFile;
use crate::router::pns_kicad_iface::BoardChange;

use super::job::Job;
use super::pcb_route_auto::{Connection, Entry};
use super::pcb_route_check::ReadBack;
use super::pcb_route_plan::{Skipped, end_name};
use super::pcb_route_verify::{Warning, guaranteed_codes};

#[derive(Clone, Serialize)]
pub(super) struct FailureDiagnostic {
    pub(super) at_mm: [f64; 2],
    pub(super) layer: Option<String>,
    pub(super) kind: super::pcb_route_fix::FailureKind,
    pub(super) blocker: Option<String>,
    pub(super) blocker_reason: Option<&'static str>,
    pub(super) gap_um: Option<i64>,
    pub(super) need_um: Option<i64>,
    pub(super) fix: Option<String>,
    pub(super) fix_reason: Option<&'static str>,
}

#[derive(Serialize)]
pub(super) struct AutorouteReport {
    pub(super) routed: usize,
    pub(super) connections: usize,
    pub(super) vias: usize,
    pub(super) failed: Vec<Value>,
    pub(super) passes: Vec<Value>,
    pub(super) field: Value,
    pub(super) floor: Value,
    pub(super) cancelled: bool,
    pub(super) spec: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) pairs: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) timing: Option<Value>,
    pub(super) elapsed_ms: u64,
    pub(super) stopped: Option<&'static str>,
    pub(super) length_nm: i64,
    pub(super) skipped: Vec<Skipped>,
    pub(super) narrowed: Vec<Value>,
    pub(super) read_back: ReadBack,
    pub(super) not_tried: Vec<NotTried>,
    pub(super) not_tried_count: usize,
    pub(super) verified: Verified,
    pub(super) warnings: Vec<Warning>,
}

#[derive(Serialize)]
pub(super) struct NotTried {
    #[serde(skip)]
    pub(super) index: usize,
    #[serde(flatten)]
    diagnostic: FailureDiagnostic,
    reason: &'static str,
    net: String,
    from_name: String,
    to_name: String,
}

#[derive(Serialize)]
pub(super) struct Verified {
    checked: Vec<&'static str>,
    not_checked_in_search: Vec<&'static str>,
    zones_refilled: bool,
    connectivity_read_back: bool,
    checked_prefix: bool,
    full_check: bool,
}

impl Verified {
    pub(super) fn of(board: &Board, project: Option<&ProjectFile>, zones_refilled: bool, full_check: bool, checked_prefix: bool) -> Verified {
        let guaranteed = guaranteed_codes();
        let rules = BoardDesignSettings::load(project, board);
        Verified {
            checked: guaranteed.iter().map(|code| code.settings_key()).collect(),
            not_checked_in_search: DrcCode::all().iter().copied().filter(|&code| !guaranteed.contains(&code) && !rules.ignore(code)).map(DrcCode::settings_key).collect(),
            zones_refilled,
            connectivity_read_back: true,
            checked_prefix,
            full_check,
        }
    }
}

pub(super) fn not_tried(board: &Board, net_names: &[String], connections: &[Connection], log: &[Entry], failed: &BTreeMap<usize, String>, stopped: Option<&'static str>) -> Vec<NotTried> {
    let done: BTreeSet<usize> = log.iter().flat_map(|entry| entry.of.iter().copied()).chain(failed.keys().copied()).collect();
    connections
        .iter()
        .enumerate()
        .filter(|(index, _)| !done.contains(index))
        .map(|(index, connection)| {
            let net = net_names[connection.net as usize].clone();
            let reason = stopped.unwrap_or("not tried");
            let layer = super::pcb_route_auto::layers_of(board, connection.source).first().map(|&id| board.layer_name(id));
            let mut diagnostic = FailureDiagnostic::new(reason, &Value::Null, connection.from, layer);
            diagnostic.blocker_reason = Some("the run ended before this connection was searched");
            if reason == "time_limit" {
                diagnostic.suggest("Not tried. Use the continuation if offered, or route a smaller selection.".to_owned());
            }
            NotTried { index, diagnostic, reason, net, from_name: end_name(board, connection.source), to_name: end_name(board, connection.target) }
        })
        .collect()
}

pub(super) fn vias_in(log: &[Entry]) -> usize {
    log.iter().flat_map(|entry| &entry.changes).filter(|change| matches!(change, BoardChange::Add { item: BoardTrack::Via(_), .. })).count()
}

pub(super) fn added_length(changes: &[BoardChange]) -> i64 {
    changes
        .iter()
        .filter_map(|change| match change {
            BoardChange::Add { item: BoardTrack::Track(track), .. } => Some(crate::pcb::drc::describe::track_length(track).round() as i64),
            _ => None,
        })
        .sum()
}

pub fn board_copper(board: &Board) -> Value {
    let mut layers = BTreeMap::new();
    let mut vias = 0usize;
    for item in &board.tracks {
        match item {
            BoardTrack::Via(_) => vias += 1,
            BoardTrack::Track(track) => {
                let (length, min, max) = layers.entry(track.layer.name()).or_insert((0.0, track.width, track.width));
                *length += crate::pcb::drc::describe::track_length(track);
                *min = (*min).min(track.width);
                *max = (*max).max(track.width);
            }
        }
    }
    let tracks: Vec<_> = layers.into_iter().map(|(layer, (length, min, max))| {
        let mm = |nm: i32| f64::from(nm) / 1e6;
        let mut row = json!({"layer":layer, "length_mm":length.round() / 1e6});
        if min == max {
            row["width_mm"] = json!(mm(min));
        } else {
            row["width_range_mm"] = json!([mm(min), mm(max)]);
        }
        row
    }).collect();
    json!({"vias":vias,"tracks":tracks})
}

fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn in_mm(nm: i64) -> f64 {
    tenth(nm as f64 / 1e6)
}

fn neck_why(neck: &Value) -> Option<String> {
    let short = neck["short_nm"].as_i64()?;
    let um = (short.max(0) + 999) / 1000;
    let place = match neck["layer"].as_str() {
        Some(layer) => format!("on {layer}"),
        None => "for a via".to_string(),
    };
    let by = neck["blocker_net"].as_str().filter(|net| !net.is_empty()).map_or_else(String::new, |net| format!(" by {net}"));
    Some(format!("no room {place}{by} ({um} µm)"))
}

fn diagnostic_row(entry: &Value, mut row: Value) -> Value {
    for key in ["kind", "blocker", "blocker_reason", "fix", "fix_reason", "gap_um", "need_um", "at_mm", "layer"] {
        if let Some(value) = entry.get(key) {
            row[key] = value.clone();
        }
    }
    row
}

fn named_row(entry: &Value, why: &str) -> Value {
    json!({
        "net": entry["net"].as_str().unwrap_or_default(),
        "from": entry["from_name"].as_str().unwrap_or_default(),
        "to": entry["to_name"].as_str().unwrap_or_default(),
        "why": why,
    })
}

pub(super) fn rows_of<'a>(output: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    output[key].as_array().into_iter().flatten()
}

fn copy_present(from: &Value, to: &mut Value, keys: &[&str]) {
    for &key in keys {
        if !from[key].is_null() {
            to[key] = from[key].clone();
        }
    }
}

fn failed_row(entry: &Value) -> Value {
    let neck = entry.get("neck");
    let reason = entry["reason"].as_str().unwrap_or_default();
    let why = match (entry["need_um"].as_i64(), entry["gap_um"].as_i64()) {
        (Some(need), Some(gap)) => format!("{gap} µm available, {need} µm required"),
        _ => neck.and_then(neck_why).unwrap_or_else(|| reason.strip_prefix("the route would break a design rule: ").or_else(|| reason.strip_prefix("PlaneSplit: ")).unwrap_or(reason).to_owned()),
    };
    let mut row = named_row(entry, &why);
    if let Some(blocker) = neck.and_then(|neck| neck["blocker_net"].as_str()).filter(|net| !net.is_empty()) {
        row["blocker"] = json!(blocker);
    }
    diagnostic_row(entry, row)
}

fn skipped_row(entry: &Value) -> Value {
    diagnostic_row(entry, named_row(entry, entry["reason"].as_str().unwrap_or_default()))
}

pub(super) fn open_rows(output: &Value) -> Vec<Value> {
    ["failed", "not_tried", "skipped"]
        .into_iter()
        .flat_map(|key| rows_of(output, key))
        .map(|entry| {
            let mut row = failed_row(entry);
            let object = row.as_object_mut().unwrap();
            object.retain(|_, v| !v.is_null());
            for key in ["fix_reason", "blocker_reason", "blocker", "layer", "why", "fix", "from", "to", "net"] {
                if row.to_string().len() <= 420 {
                    break;
                }
                if let Some(text) = row[key].as_str() {
                    let short: String = text.chars().take(24).collect();
                    if short != text {
                        row[key] = json!(format!("{short}…"));
                    }
                }
            }
            if row.to_string().len() > 420 {
                for key in ["fix_reason", "blocker_reason", "blocker", "at_mm", "layer", "why", "fix", "from", "to"] {
                    row.as_object_mut().unwrap().remove(key);
                    if row.to_string().len() <= 420 {
                        break;
                    }
                }
            }
            row
        })
        .collect()
}

pub fn digest(output: &Value, max_rows: usize) -> Value {
    if output["plan_only"] == true {
        let skipped = output["skipped"].as_array().map_or(&[][..], Vec::as_slice);
        let mut plan = json!({
            "plan_only": true,
            "connections": output["connections"],
            "nets": output["nets"].as_array().map_or(0, Vec::len),
            "skipped_count": skipped.len(),
        });
        if !skipped.is_empty() {
            plan["skipped"] = skipped.iter().take(max_rows).map(skipped_row).collect();
        }
        return plan;
    }
    let mut open: Vec<Value> = Vec::new();
    let mut more = 0usize;
    let push = |row: Value, open: &mut Vec<Value>, more: &mut usize| {
        if open.len() < max_rows {
            open.push(row);
        } else {
            *more += 1;
        }
    };
    for entry in rows_of(output, "failed") {
        push(failed_row(entry), &mut open, &mut more);
    }
    let failed_count = output["failed"].as_array().map_or(0, Vec::len);
    let not_tried: Vec<&Value> = rows_of(output, "not_tried").collect();
    for entry in &not_tried {
        push(diagnostic_row(entry, named_row(entry, "not tried")), &mut open, &mut more);
    }
    let mut skipped: Vec<Value> = Vec::new();
    for entry in rows_of(output, "skipped") {
        push(skipped_row(entry), &mut skipped, &mut more);
    }
    let narrowed: Vec<Value> = rows_of(output, "narrowed")
        .filter_map(|entry| {
            Some(json!({
                "net": entry["net"].as_str()?,
                "mm": in_mm(entry["width_nm"].as_i64()?),
                "because": entry["because"].as_str().unwrap_or_default(),
            }))
        })
        .collect();
    let warnings: Vec<Value> = rows_of(output, "warnings")
        .filter_map(|entry| {
            let mut row = json!({ "code": entry["code"].as_str()?, "count": entry["count"].as_u64().unwrap_or(0) });
            if let Some(at) = entry["at"].as_array() {
                let point: Option<Vec<f64>> = at.iter().map(|value| value.as_i64().map(in_mm)).collect();
                if let Some(point) = point {
                    row["at"] = json!(point);
                }
            }
            Some(row)
        })
        .collect();
    let mut out = json!({
        "routed": output["routed"].as_u64().unwrap_or(0),
        "of": output["connections"].as_u64().unwrap_or(0),
        "open": open,
        "open_count": output["open_by"]["remaining"].as_u64().unwrap_or((failed_count + not_tried.len()) as u64),
        "not_tried_count": output["not_tried_count"].as_u64().unwrap_or(not_tried.len() as u64),
        "vias": output["vias"].as_u64().unwrap_or(0),
        "length_mm": in_mm(output["length_nm"].as_i64().unwrap_or(0)),
        "seconds": tenth(output["elapsed_ms"].as_u64().unwrap_or(0) as f64 / 1e3),
    });
    if output["held"] == true {
        out["run_id"] = output["run_id"].clone();
        out["held"] = json!(true);
    }
    if !skipped.is_empty() {
        out["skipped"] = json!(skipped);
    }
    if !narrowed.is_empty() {
        out["narrowed"] = json!(narrowed);
    }
    if let Some(stopped) = output["stopped"].as_str() {
        out["stopped"] = json!(stopped);
    }
    let over = rows_of(output, "pairs").filter_map(|row| {
        let skew = row["skew_nm"].as_i64()?;
        let limit = row["skew_limit_nm"].as_i64()?;
        (skew > limit).then_some((skew - limit, row))
    });
    let mut count = 0;
    if let Some((_, worst)) = over.inspect(|_| count += 1).max_by_key(|(excess, _)| *excess) {
        out["pair_skew"] = json!({
            "over_limit": count, "worst_excess_pair": worst["pair"],
            "skew_nm": worst["skew_nm"], "limit_nm": worst["skew_limit_nm"],
        });
    }
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    if let Some(not_applied) = output["not_applied"].as_array().filter(|items| !items.is_empty()) {
        out["not_applied"] = json!(not_applied);
    }
    if more > 0 {
        out["more"] = json!(more);
    }
    copy_present(output, &mut out, &["continue_id", "continue_max_seconds", "retry", "open_by", "board_opens", "net_opens", "board_copper"]);
    let repair = &output["repair"];
    if repair.is_object() {
        let mut summary = json!({"status":repair["status"]});
        copy_present(repair, &mut summary, &["outside", "hint", "connections_closed", "added_within_nm"]);
        out["repair"] = summary;
    }
    if let Some(id) = output["run_id"].as_str() {
        out["run_id"] = json!(id);
        let rows = open_rows(output);
        let status = match output["stopped"].as_str() {
            Some("time_limit") => "time_budget",
            Some(_) => "cancelled",
            None if !rows.is_empty() || !output["open_by"]["remaining"].is_null() || repair["status"] == "no local route" || !repair["outside"].is_null() => "partial",
            None => "complete",
        };
        out["status"] = json!(status);
        out["failed_total"] = json!(rows.len());
        out["preset"] = output["preset"].clone();
        out["intent"] = output["intent"].clone();
        out["dfm"] = output["dfm"]["applied"].clone();
        out["summary"] = json!({"routed":out["routed"],"total":out["of"],"vias":out["vias"],"length_mm":out["length_mm"],
            "plane_splits":rows.iter().filter(|row|row["kind"]=="plane_split").count(),
            "drc_errors":output["drc_errors"]});
        if max_rows <= 60 {
            let cap: usize = if status == "cancelled" { 3000 } else { 14500 };
            if let Some(object) = out.as_object_mut() {
                for key in ["open", "skipped"] {
                    if let Some(rows) = object.get_mut(key).and_then(Value::as_array_mut) {
                        rows.truncate(1);
                    }
                    if object.get(key).is_some_and(|v| v.to_string().len() > 500) {
                        object.remove(key);
                    }
                }
                for key in ["narrowed", "warnings", "not_applied", "intent", "dfm"] {
                    if object.get(key).is_some_and(|v| v.to_string().len() > cap / 8) {
                        object.remove(key);
                        object.insert(format!("{key}_omitted"), json!(true));
                    }
                }
            }
            let available = cap.saturating_sub(out.to_string().len() + 256).max(560);
            let limit = if output["continue_id"].is_string() { max_rows.min(2) } else { max_rows };
            let mut page = super::pcb_route_contract::page(id, &rows, 0, limit, available);
            let shown = page["failed"].as_array().unwrap().len();
            out["failed"] = page["failed"].take();
            out["failed_omitted"] = json!(rows.len() - shown);
            out["failed_cursor"] = page["next_cursor"].take();
            let mut next = Vec::new();
            if !out["failed_cursor"].is_null() {
                next.push(json!({"query":"board.autoroute_failed","args":{"run_id":id,"cursor":out["failed_cursor"]}}));
            }
            if !output["continue_id"].is_null() {
                let mut call = json!({"continue_id": output["continue_id"]});
                if !output["continue_max_seconds"].is_null() {
                    call["max_seconds"] = output["continue_max_seconds"].clone();
                }
                next.push(json!({"command":"board.autoroute","args":call}));
            }
            if output["held"] == true {
                next.push(json!({"command":"board.autoroute_accept","args":{"run_id":id,"mode":"all"}}));
            }
            out["next"] = json!(next);
        }
    }
    out
}

pub(super) fn phase_times(job: &Job) -> Value {
    let history = job.history();
    let end = job.elapsed();
    history
        .iter()
        .enumerate()
        .map(|(index, &(phase, since))| {
            let until = history.get(index + 1).map_or(end, |&(_, next)| next);
            json!({ "phase": phase.name(), "ms": (until - since).as_secs_f64() * 1e3 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_counts_the_rows_it_cuts() {
        let failed: Vec<Value> = (0..30)
            .map(|n| json!({ "net": format!("N{n}"), "from_name": "U1.1", "to_name": "U2.2", "at": [0, 0], "to": [1, 1], "reason": "blocked" }))
            .collect();
        let output = json!({
            "routed": 5, "connections": 36, "vias": 2, "failed": failed,
            "not_tried": [{ "net": "X", "from_name": "A.1", "to_name": "B.2" }], "not_tried_count": 1,
            "skipped": [{ "net": "GND", "from": [0, 0], "to": [9, 9], "from_name": "J1.1", "to_name": "zone F.Cu", "reason": "ends in a zone" }],
            "narrowed": [{ "net": "A", "width_nm": 1_234_000, "class_width_nm": 2_000_000, "because": "pad" }],
            "warnings": [{ "code": "clearance", "count": 2, "at": [1_500_000, 2_500_000], "items": [] }],
            "length_nm": 1_234_567_890, "elapsed_ms": 16_949, "stopped": "time_limit",
            "not_applied": ["aaaaaaaa-0000-4000-8000-000000000001"],
        });
        let shown = digest(&output, 20);
        assert_eq!(shown["routed"], json!(5), "{shown}");
        assert_eq!(shown["of"], json!(36), "{shown}");
        assert_eq!(shown["open"].as_array().unwrap().len(), 20, "{shown}");
        assert_eq!(shown["more"], json!(11), "{shown}");
        assert_eq!(shown["open_count"], json!(31), "{shown}");
        assert_eq!(shown["not_tried_count"], json!(1), "{shown}");
        assert_eq!(shown["open"][19]["net"], json!("N19"), "{shown}");
        assert_eq!(shown["vias"], json!(2), "{shown}");
        assert_eq!(shown["length_mm"], json!(1234.6), "{shown}");
        assert_eq!(shown["seconds"], json!(16.9), "{shown}");
        assert_eq!(shown["stopped"], json!("time_limit"), "{shown}");
        assert_eq!(shown["skipped"][0]["why"], json!("ends in a zone"), "{shown}");
        assert_eq!(shown["narrowed"][0], json!({ "net": "A", "mm": 1.2, "because": "pad" }), "{shown}");
        assert_eq!(shown["warnings"][0], json!({ "code": "clearance", "count": 2, "at": [1.5, 2.5] }), "{shown}");
        assert_eq!(shown["not_applied"], json!(["aaaaaaaa-0000-4000-8000-000000000001"]), "{shown}");
        let necked = json!({
            "routed": 0, "connections": 1, "vias": 0, "length_nm": 0, "elapsed_ms": 0,
            "failed": [{ "net": "A", "from_name": "U1.1", "to_name": "U2.2", "at": [0, 0], "to": [1, 1], "reason": "no path", "neck": { "at": [0, 0], "layer": "F.Cu", "short_nm": 47_001, "blocker_net": "GND" } }],
            "not_tried": [], "not_tried_count": 0, "skipped": [], "narrowed": [], "warnings": [],
        });
        let shown = digest(&necked, 20);
        assert_eq!(shown["open"][0]["why"], json!("no room on F.Cu by GND (48 µm)"), "{shown}");
        assert_eq!(shown["open"][0]["blocker"], json!("GND"), "{shown}");
        assert!(shown.get("more").is_none() && shown.get("stopped").is_none() && shown.get("not_applied").is_none(), "{shown}");
    }
}
