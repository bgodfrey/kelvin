use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::project::backup::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::copper::{self, Amount, Amounts, Variant};
use super::entrant::{self, Cost, Program, Router};
use super::input::{self, Prepared, read, write};
use super::joins::Joins;
use super::liberties;
use super::looks;
use super::pairs;
use super::picture::{Frame, Painter};
use super::referee::{self, Finding, Report, count};
use super::return_path::References;
use crate::router_bench::{child, score};

const SHAPE_MM: f64 = 100.0;
const SHAPE_TIMES: f64 = 10.0;

#[derive(Serialize, Deserialize)]
pub(super) struct Trial {
    pub(super) board: String,
    pub(super) source: PathBuf,
    pub(super) set: String,
    pub(super) variant: Variant,
    pub(super) router: Router,
    pub(super) program: Program,
    pub(super) dir: PathBuf,
    pub(super) cache: PathBuf,
    pub(super) kicad: String,
    pub(super) pictures: bool,
    pub(super) from: Option<PathBuf>,
}

#[derive(Serialize)]
struct Side {
    open: usize,
    errors: BTreeMap<String, usize>,
    warnings: BTreeMap<String, usize>,
    vias: usize,
    length_mm: f64,
    signal_vias: usize,
    signal_length_mm: f64,
    layer_mm: BTreeMap<String, f64>,
}

impl Side {
    fn of(report: &Report, amounts: &Amounts) -> Side {
        Side {
            open: report.open.len(),
            errors: count(&report.violations, "error"),
            warnings: count(&report.violations, "warning"),
            vias: amounts.total.vias,
            length_mm: amounts.total.mm,
            signal_vias: amounts.signals.vias,
            signal_length_mm: amounts.signals.mm,
            layer_mm: amounts.layers.clone(),
        }
    }
}

pub(super) fn completion(before: usize, after: usize) -> f64 {
    match (before, after) {
        (0, 0) => 1.0,
        (0, _) => 0.0,
        _ => 1.0 - after as f64 / before as f64,
    }
}

fn shapes_lost(board: &Board, drawn: &Amounts, laid: &Amounts) -> BTreeMap<String, (f64, f64)> {
    let mut boxes: BTreeMap<&str, Box2I> = BTreeMap::new();
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net > 0) {
        boxes.entry(&board.nets[pad.net as usize]).and_modify(|area| _ = area.merge_point(pad.pos)).or_insert_with(|| Box2I::from_size(pad.pos, V2::new(0, 0)));
    }
    let reach = |area: &Box2I| (area.width() + area.height()) as f64 / 1e6;
    boxes.iter().filter_map(|(net, area)| {
        let (before, after) = (*drawn.lengths.get(*net)?, laid.lengths.get(*net).copied().unwrap_or(0.0));
        (before > SHAPE_MM && before > SHAPE_TIMES * reach(area) && after < before / 2.0).then(|| (net.to_string(), (before, after)))
    }).collect()
}

struct Matched {
    nets: BTreeSet<String>,
    amounts: Value,
}

fn matched(original: &Amounts, result: &Amounts, unfinished: &BTreeSet<String>) -> Matched {
    let (mut theirs, mut ours, mut nets) = (Amount::default(), Amount::default(), BTreeSet::new());
    let mut per_net = BTreeMap::new();
    let mut detours: Vec<(f64, &str)> = Vec::new();
    for (net, drawn) in &original.nets {
        let name = net.trim_matches('"');
        if let Some(routed) = result.nets.get(net).filter(|_| !unfinished.contains(name)) {
            theirs += *drawn;
            ours += *routed;
            nets.insert(name.to_string());
            per_net.insert(name, (routed.vias, routed.mm));
            if drawn.mm > 0.0 {
                detours.push((routed.mm / drawn.mm, name));
            }
        }
    }
    detours.sort_by(|a, b| a.0.total_cmp(&b.0));
    let share = |of: usize| detours.get((detours.len() * of / 100).min(detours.len().saturating_sub(1))).map(|detour| detour.0);
    let amounts = json!({
        "nets": nets.len(), "original_vias": theirs.vias, "vias": ours.vias, "original_mm": theirs.mm, "mm": ours.mm,
        "detour_median": share(50), "detour_p95": share(95), "detour_worst": detours.last(), "per_net": per_net,
    });
    Matched { nets, amounts }
}

fn quality(prepared: &Prepared, original: &Board, result: &Board, nets: &BTreeSet<String>, unfinished: &BTreeSet<String>) -> Result<Value, String> {
    let input = open_board(&prepared.input())?;
    let settings = BoardDesignSettings::load(input.project.as_ref().map(|project| &project.file), input.design().pcb());
    let references = References::of(input.design().pcb());
    let of = |board: &Board| {
        let nets = score::codes(board, nets);
        json!({ "looks": looks::of(board, &nets), "return_path": references.under(board, &nets) })
    };
    Ok(json!({ "original": of(original), "result": of(result), "liberties": liberties::of(original, result), "pairs": pairs::compared(&pairs::wanted(original), &settings, original, result, unfinished) }))
}

fn cause(kind: &str, reason: &str) -> &'static str {
    match kind {
        "plane_split" | "starved_thermal" | "no_plane_site" | "zone_keeps_pad_out" => "pour",
        "blocked_channel" | "via_too_large" => "too narrow",
        "length_unsatisfiable" | "rule_forbids" => "rule check",
        "no_pad_layer" => "no path",
        "time_budget" => "time",
        _ if reason.contains("design rule") => "rule check",
        _ if reason.contains("ends in a copper zone") => "pour",
        _ if reason.contains("no path") => "no path",
        _ => "other",
    }
}

fn causes(said: &Value) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    for row in ["failed", "skipped"].iter().flat_map(|list| said[*list].as_array().into_iter().flatten()) {
        let cause = cause(row["kind"].as_str().unwrap_or_default(), row["reason"].as_str().unwrap_or_default());
        *found.entry(cause.to_string()).or_default() += 1;
    }
    let untried = said["not_tried"].as_array().map_or(0, Vec::len);
    if untried > 0 {
        *found.entry("time".to_string()).or_default() += untried;
    }
    found
}

fn open_nets(engine: &Engine, open: &[Finding]) -> BTreeSet<String> {
    let items: Vec<Value> = open.iter().map(|finding| json!({ "items": finding.items.iter().map(|item| json!({ "uuid": item.id })).collect::<Vec<_>>() })).collect();
    child::open_nets(engine.design().pcb(), &json!({ "unconnected_items": items }))
}

fn open_board(file: &Path) -> Result<Engine, String> {
    Engine::open(file).map_err(|e| format!("open {}: {e}", file.display()))
}

fn pictures(prepared: &Prepared, judged: &Path, report: &Report, new: &[&Finding], dir: &Path) -> Result<Vec<String>, String> {
    let original = Engine::open(&prepared.original()).map_err(|e| e.to_string())?;
    let frame = Frame::of(original.design().pcb()).ok_or("the board draws nothing")?;
    drop(original);
    input::make_dir(dir)?;
    let mut painter = Painter::new()?;
    let mut written = painter.layers(&prepared.original(), &frame, dir, "original", None)?;
    written.extend(painter.layers(judged, &frame, dir, "result", Some((&report.open, new)))?);
    Ok(written)
}

pub(super) fn cores() -> usize {
    let available = std::thread::available_parallelism().map_or(1, usize::from);
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut c_void;
            fn GetProcessAffinityMask(process: *mut c_void, mask: *mut usize, system: *mut usize) -> i32;
        }
        let (mut mask, mut system) = (0, 0);
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) } != 0 && mask != 0 {
            return available.min(mask.count_ones() as usize);
        }
    }
    available
}

impl Trial {
    fn identity(&self) -> Result<Value, String> {
        if let Some(from) = &self.from {
            let record: Value = serde_json::from_str(&read(&from.join("record.json"))?).map_err(|e| format!("the saved record: {e}"))?;
            return Ok(record["identity"].clone());
        }
        Ok(json!({
            "board": self.board, "set": self.set, "variant": self.variant.name(), "router": self.router.name(),
            "router_sha256": self.program.sha256()?, "router_args": self.program.args, "limit_s": self.program.limit_s,
            "cores": cores(), "kicad": self.kicad,
        }))
    }

    fn judge(&self) -> Result<Value, String> {
        let prepared = input::prepare(&self.source, self.variant, &self.kicad, &self.cache)?;
        let about = &prepared.about;
        let routed = entrant::route(self.router, &self.program, &prepared, &self.dir.join("router"), cores(), self.from.as_deref())?;
        let input_text = read(&prepared.input())?;
        let handed = match &routed.board {
            Ok(board) => read(board).and_then(|text| copper::transplanted(&input_text, &text)),
            Err(e) => Err(e.clone()),
        };
        let judged = prepared.copy_input(&self.dir.join("judged"), "judged")?;
        write(&judged, handed.as_deref().unwrap_or(&input_text))?;
        let report = referee::fill_and_check(&judged)?;
        let text = read(&judged)?;
        let new = report.new_since(&about.input);
        let (before, after) = (Joins::of(&prepared.input())?, Joins::of(&judged)?);
        let (original, result) = (open_board(&prepared.original())?, open_board(&judged)?);
        let mut unfinished = open_nets(&result, &report.open);
        unfinished.extend(open_nets(&original, &about.original.open));
        let (drawn, laid) = (copper::amounts(&read(&prepared.original())?), copper::amounts(&text));
        let matched = matched(&drawn, &laid, &unfinished);
        let quality = quality(&prepared, original.design().pcb(), result.design().pcb(), &matched.nets, &unfinished)?;
        let kept = copper::amounts(&input_text).total;
        let Cost { wall_s, cpu_s, peak_mb, hit_limit } = routed.cost;
        let mut record = json!({
            "input": {
                "source_sha256": about.source_sha256, "input_sha256": about.input_sha256, "layers": about.layers, "pads": about.pads, "nets": about.nets,
                "open": about.input.open.len(), "open_is_a_floor": about.input.open_is_a_floor,
                "kept_vias": kept.vias, "kept_mm": kept.mm,
            },
            "original": Side::of(&about.original, &drawn),
            "result": Side::of(&report, &laid),
            "completion": completion(about.input.open.len(), report.open.len()),
            "finished": report.open.is_empty() && handed.is_ok(),
            "open_is_a_floor": report.open_is_a_floor,
            "open_by_second_count": { "input": before.open, "result": after.open },
            "joins_broken": before.broken_in(&after),
            "shapes_lost": shapes_lost(original.design().pcb(), &drawn, &laid),
            "matched": matched.amounts,
            "quality": quality,
            "new_errors": count(new.iter().copied(), "error"),
            "new_warnings": count(new.iter().copied(), "warning"),
            "count_cut_short": report.cut_short(),
            "locked_copper_lost": handed.as_ref().map_or(0, |board| copper::locked_and_missing(&input_text, board)),
            "copper_sha256": copper::digest(&text),
            "judged_sha256": sha256_hex(text.as_bytes()),
            "cost": { "wall_s": wall_s, "cpu_s": cpu_s, "peak_mb": peak_mb, "hit_limit": hit_limit },
            "causes": causes(&routed.said),
            "rules_unread": routed.said["rules_unread"],
            "last_gain_s": routed.said["last_gain_s"],
            "router_error": handed.err(),
            "open": report.open,
            "new_findings": new,
        });
        if self.pictures {
            match pictures(&prepared, &judged, &report, &new, &self.dir.join("pictures")) {
                Ok(names) => record["pictures"] = json!(names),
                Err(e) => record["pictures_error"] = json!(e),
            }
        }
        Ok(record)
    }

    pub(super) fn run(&self) -> Result<(), String> {
        input::make_dir(&self.dir)?;
        let identity = self.identity()?;
        let mut record = self.judge().unwrap_or_else(|e| json!({ "judge_error": e }));
        record["identity"] = identity;
        write(&self.dir.join("record.json"), &record.to_string())
    }
}
