use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::gerber::FileFunction;
use kelvin_engine::pcb::layer::{B_MASK, B_PASTE, B_SILKS, F_MASK, F_PASTE, F_SILKS, PcbLayerId};
use serde_json::{Value, json};

use super::ReadFile;

mod identity;

pub(super) use identity::identity_mismatches;

pub(super) const TECHNICAL_LAYERS: [PcbLayerId; 6] = [F_MASK, B_MASK, F_SILKS, B_SILKS, F_PASTE, B_PASTE];

pub(super) const SHOWN_NAMES: usize = 8;

const PREFLIGHT_EXPLAINED_BY: [&str; 8] = ["revision_unchecked", "receipt_unreadable", "preflight_incomplete", "delivery_differs", "changed_on_disk", "unsaved_design", "no_fab_files", "export_preflight"];
const DRC_EXPLAINED_BY: [&str; 4] = ["preflight_incomplete", "board_preflight", "export_preflight", "revision_unchecked"];
const DELIVER_FIX: &str = "deliver the saved design to a new folder: do {save: true, deliver: {folder: \"<new>\"}}";

pub(super) type Flags = BTreeMap<String, BTreeSet<&'static str>>;

pub(super) fn flag<'a>(flags: &mut Flags, check: &'static str, names: impl IntoIterator<Item = &'a str>) {
    for name in names {
        flags.entry(name.to_owned()).or_default().insert(check);
    }
}

pub(super) fn technical_layer_of(function: &FileFunction) -> Option<PcbLayerId> {
    let (front, back) = match function.file_type().to_ascii_lowercase().as_str() {
        "legend" => (F_SILKS, B_SILKS),
        "soldermask" => (F_MASK, B_MASK),
        "paste" => (F_PASTE, B_PASTE),
        _ => return None,
    };
    let side = function.brd_layer_side();
    if side.eq_ignore_ascii_case("Top") || side.starts_with("F.") {
        Some(front)
    } else if side.eq_ignore_ascii_case("Bot") || side.eq_ignore_ascii_case("Bottom") || side.starts_with("B.") {
        Some(back)
    } else {
        None
    }
}

pub(super) fn has_end_of_file(kind: &str, bytes: &[u8]) -> bool {
    let mut lines = bytes.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii);
    match kind {
        "gerber" => lines.any(|line| line.ends_with(b"M02*") || line.ends_with(b"M00*")),
        "excellon" => lines.any(|line| line == b"M30" || line == b"M00" || line == b"M0"),
        _ => true,
    }
}

pub(super) fn name_files(problems: &mut [Value], flags: &Flags, limit: Option<usize>) {
    for problem in problems {
        let Some(check) = problem["check"].as_str() else { continue };
        let named: Vec<&str> = flags.iter().filter(|(_, checks)| checks.contains(check)).map(|(name, _)| name.as_str()).collect();
        if named.is_empty() {
            continue;
        }
        let shown = limit.map_or(named.len(), |limit| named.len().min(limit));
        problem["files"] = json!(&named[..shown]);
        if shown < named.len() {
            problem["files_more"] = json!(named.len() - shown);
        }
    }
}

pub(super) fn unverified_rows(problems: &[Value], packaged: bool, board_preflight: &str, export_drc_run: Option<bool>) -> Vec<Value> {
    let explained = |checks: &[&str]| problems.iter().any(|one| one["check"].as_str().is_some_and(|check| checks.contains(&check)));
    let mut rows = Vec::new();
    if board_preflight == "unchecked" && !explained(&PREFLIGHT_EXPLAINED_BY) {
        let why = if packaged {
            "the export report is not re-proven; only a delivery.json receipt is"
        } else {
            "loose files have no delivery.json receipt or export report"
        };
        rows.push(json!({ "what": "board_preflight", "why": why, "fix": DELIVER_FIX }));
    }
    if export_drc_run == Some(false) && !explained(&DRC_EXPLAINED_BY) {
        rows.push(json!({ "what": "export_drc", "why": "the export ran with DRC off", "fix": "export with drc enabled, or deliver to a new folder" }));
    }
    rows
}

pub(super) fn compact(reads: &[ReadFile], flags: &Flags) -> (Value, Value, Vec<String>) {
    let files: Vec<Value> = flags
        .iter()
        .map(|(name, checks)| {
            let mut entry = json!({ "file": name, "checks": checks });
            if let Some(read) = reads.iter().find(|read| read.name == *name) {
                entry["kind"] = json!(read.kind);
                if !read.messages.is_empty() {
                    entry["problems"] = json!(read.messages.iter().take(3).collect::<Vec<_>>());
                }
            }
            entry
        })
        .collect();
    let mut others: BTreeMap<&str, usize> = BTreeMap::from([("holes", 0)]);
    let mut unparsed = Vec::new();
    for read in reads.iter().filter(|read| !flags.contains_key(&read.name)) {
        if read.kind == "other" {
            unparsed.push(read.name.clone());
        }
        *others.entry(if read.kind == "other" { "not_checked" } else { read.kind }).or_default() += 1;
        if read.kind == "excellon" {
            *others.entry("holes").or_default() += read.image.as_ref().map_or(0, |image| image.holes().len());
        }
    }
    (json!(files), json!(others), unparsed)
}

pub(super) struct JobEntry {
    path: String,
    function: Option<String>,
}

impl JobEntry {
    pub(super) fn new(path: &str, function: Option<&str>) -> Self {
        Self { path: path.to_owned(), function: function.map(str::to_owned) }
    }
}

fn function_matches(declared: &str, actual: &FileFunction) -> bool {
    if declared.eq_ignore_ascii_case("Other,User") {
        return matches!(actual.identity().to_ascii_lowercase().as_str(), "other,user" | "otherdrawing,comment" | "other,comment" | "other,eco1" | "other,eco2");
    }
    let mut fields = declared.split(',').map(str::trim);
    let kind = fields.next().unwrap_or_default();
    let paste = kind.eq_ignore_ascii_case("SolderPaste") && actual.file_type().eq_ignore_ascii_case("Paste");
    (paste || kind.eq_ignore_ascii_case(actual.file_type()))
        && fields.enumerate().all(|(i, field)| actual.params.get(i + 2).is_some_and(|value| value.eq_ignore_ascii_case(field)))
}

pub(super) fn job_problem(name: &str, paths: &[JobEntry], reads: &[ReadFile]) -> Option<String> {
    if paths.is_empty() {
        return Some(format!("{name} lists no files"));
    }
    let prefix = name.rfind('/').map_or("", |slash| &name[..=slash]);
    let available: BTreeMap<_, _> = reads.iter()
        .filter(|read| matches!(read.kind, "gerber" | "excellon") && !read.skipped)
        .filter_map(|read| read.name.strip_prefix(prefix).map(|path| (path, read)))
        .collect();
    let mut seen = BTreeSet::new();
    let mut issues = Vec::new();
    let mut count = 0;
    for JobEntry { path, function } in paths {
        let normalized = path.replace('\\', "/");
        let relative = normalized.trim_start_matches("./");
        let issue = match available.get_key_value(relative) {
            None => "missing or unchecked file".to_owned(),
            Some((key, _)) if !seen.insert(*key) => "repeated file".to_owned(),
            Some((_, read)) => {
                let Some(declared) = function else { continue };
                let Some(actual) = read.image.as_ref().and_then(|image| super::file_function(image, read.kind)) else { continue };
                if function_matches(declared, actual) {
                    continue;
                }
                let expected: String = declared.chars().take(120).collect();
                let found: String = actual.identity().chars().take(120).collect();
                format!("job declares {expected:?}, file declares {found:?}")
            }
        };
        count += 1;
        if issues.len() < 4 {
            let shown: String = path.chars().take(160).collect();
            issues.push(format!("{shown:?} ({issue})"));
        }
    }
    if count > issues.len() {
        issues.push(format!("and {} more", count - issues.len()));
    }
    (count > 0).then(|| format!("{name}: {}", issues.join(", ")))
}
