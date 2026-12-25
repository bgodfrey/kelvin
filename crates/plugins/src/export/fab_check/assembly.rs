use std::collections::BTreeSet;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::FP_SMD;
use serde_json::{Value, json};

use super::problem;

pub(super) fn coverage(name: &str, bytes: &[u8], board: &Board, compact: bool, problems: &mut Vec<Value>) -> Option<Value> {
    let is_cpl = name == "cpl.csv" || name.ends_with("-cpl.csv");
    if !is_cpl && name != "bom.csv" && !name.ends_with("-bom.csv") {
        return None;
    }
    let unchecked = |why: &str| Some(json!({"file":name,"unchecked":why}));
    if bytes.len() > 4 * 1024 * 1024 {
        return unchecked("CSV over 4 MiB");
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return unchecked("expected UTF-8 CSV");
    };
    let rows = kelvin_engine::csv::parse_csv(text.trim_start_matches('\u{feff}').as_bytes(), b',');
    let Some((header, data)) = rows.split_first() else {
        problems.push(problem("empty_assembly_file", &format!("{name} has no header"), "regenerate the assembly files"));
        return unchecked("empty CSV");
    };
    let mut row = json!({"file": name, "rows":data.len()});
    if !is_cpl {
        return Some(row);
    }
    let Some(column) = header.iter().position(|key| key == "Ref" || key == "Designator") else {
        return unchecked("no Ref or Designator column");
    };
    let present: BTreeSet<_> = data.iter().filter_map(|cells| cells.get(column)).map(String::as_str).collect();
    let mut seen = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    for part in &board.footprints {
        if !seen.insert(part.reference()) {
            repeated.insert(part.reference());
        }
    }
    let mut missing: Vec<_> = board.footprints.iter().filter(|part| {
        part.attributes & FP_SMD != 0 && !part.pads.is_empty()
            && !part.excluded_from_pos_files_for_variant(&board.current_variant)
            && !part.excluded_from_bom_for_variant(&board.current_variant)
            && !part.dnp_for_variant(&board.current_variant)
    }).map(|part| part.reference()).filter(|reference| !present.contains(reference) && !repeated.contains(reference)).collect();
    if !repeated.is_empty() {
        row["unchecked"] = json!("ambiguous board references");
    }
    if !missing.is_empty() {
        missing.sort_unstable();
        let shown = &missing[..missing.len().min(8)];
        problems.push(problem("missing_placements", &format!("{name} lacks {} fitted SMD placements including {}", missing.len(), shown.join(", ")), "check the assembly variant and re-export positions"));
        if compact && shown.len() < missing.len() {
            row["more"] = json!(missing.len() - shown.len());
            missing.truncate(8);
        }
        row["missing_smd"] = json!(missing);
    }
    Some(row)
}
