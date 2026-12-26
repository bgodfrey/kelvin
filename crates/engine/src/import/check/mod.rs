mod compare;
mod files;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::geom::V2;
use crate::gerber::Circuit;
use crate::jobs::{DrillFormat, DrillOrigin, DrillUnits, ExportPcbDrill, Job, ZerosFormat};

pub use compare::{Comparison, Difference, Kind, LayerCopper};

const SAME_BOARD: f64 = 0.5;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Fine,
    Differences,
    Partly,
    NotChecked,
}

#[derive(Debug, Serialize)]
pub struct FactoryCheck {
    pub verdict: Verdict,
    pub summary: String,
    pub old_files: Option<PathBuf>,
    pub matched_share: f64,
    pub areas_only: bool,
    pub result: Comparison,
}

impl FactoryCheck {
    fn not_checked(summary: String) -> FactoryCheck {
        FactoryCheck { verdict: Verdict::NotChecked, summary, old_files: None, matched_share: 0.0, areas_only: false, result: Comparison::default() }
    }
}

type Zones = Vec<(Vec<String>, Vec<V2>)>;

fn zone_areas(board: &crate::pcb::board::Board) -> Zones {
    let areas = board.zones.iter().filter(|zone| !zone.is_rule_area).filter_map(|zone| {
        let layers = zone.layers.seq().into_iter().map(|layer| layer.name().to_owned()).collect();
        Some((layers, zone.outline.first()?.points.clone()))
    });
    areas.collect()
}

fn export(board_file: &Path, out: &Path) -> Result<(Circuit, Zones), String> {
    let cannot = |error: &dyn std::fmt::Display| format!("Kelvin could not plot the imported board: {error}");
    let text = std::fs::read_to_string(board_file).map_err(|error| cannot(&error))?;
    let mut board = crate::pcb::parse_board(&text).map_err(|error| cannot(&error))?;
    let mut plotted = board_file.to_path_buf();
    if board.zones.iter().any(|zone| !zone.is_rule_area) && !board.zones.iter().any(|zone| zone.is_filled) {
        crate::pcb::zone_fill::fill_board_zones(&mut board, board_file);
        plotted = out.join("filled.kicad_pcb");
        std::fs::write(&plotted, crate::pcb::write_board(&board)).map_err(|error| cannot(&error))?;
    }
    let files = out.join("plots");
    let mut layers = board.enabled_layers.cu_stack();
    layers.push(crate::pcb::layer::EDGE_CUTS);
    let gerbers = crate::fab::house::plain_gerber_job(&plotted, &layers, &files, false);
    let mut drill = ExportPcbDrill::default();
    drill.filename = plotted.to_string_lossy().into_owned();
    drill.base.set_configured_output_path(&format!("{}/", files.display()));
    drill.format = DrillFormat::Excellon;
    drill.drill_units = DrillUnits::Mm;
    drill.zero_format = ZerosFormat::Decimal;
    drill.drill_origin = DrillOrigin::Abs;
    drill.generate_map = false;
    drill.generate_report = false;
    for outcome in [crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(gerbers)), crate::pcb::export::jobs::run(&Job::ExportPcbDrill(drill))] {
        if outcome.is_none_or(|outcome| outcome.code != 0) {
            return Err("Kelvin could not plot the imported board".to_owned());
        }
    }
    let circuit = files::read(&files, "", None).ok_or_else(|| "The imported board has no copper to compare".to_owned())?;
    Ok((circuit, zone_areas(&board)))
}

pub fn old_files_beside(source: &Path) -> Vec<PathBuf> {
    files::beside(source)
}

pub fn old_files_in(folder: &Path) -> Vec<PathBuf> {
    files::candidates(folder, None)
}

pub fn check_import(source: &Path, board_file: &Path, old: Option<&Path>) -> FactoryCheck {
    check_found(source, board_file, &old.map_or_else(|| old_files_beside(source), old_files_in), None)
}

pub fn check_import_within(source: &Path, board_file: &Path, old: &Path, limit: &Path) -> FactoryCheck {
    check_found(source, board_file, &files::candidates(old, Some(limit)), Some(limit))
}

fn check_found(source: &Path, board_file: &Path, old: &[PathBuf], limit: Option<&Path>) -> FactoryCheck {
    if !board_file.is_file() {
        return FactoryCheck::not_checked("Not checked: the import made no board.".to_owned());
    }
    compare_board(board_file, old, &stem_of(source), limit)
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

pub fn check_board(board_file: &Path, old: &[PathBuf]) -> FactoryCheck {
    compare_board(board_file, old, &stem_of(board_file), None)
}

fn compare_board(board_file: &Path, old: &[PathBuf], board: &str, limit: Option<&Path>) -> FactoryCheck {
    let theirs: Vec<(PathBuf, Circuit)> = old.iter().filter_map(|path| Some((path.clone(), files::read(path, board, limit)?))).collect();
    if theirs.is_empty() {
        return FactoryCheck::not_checked("Not checked: no old Gerber and drill files were found.".to_owned());
    }
    let scratch = std::env::temp_dir().join(format!("kelvin-import-check-{}-{}", std::process::id(), crate::kiid::Kiid::random()));
    if let Err(error) = std::fs::create_dir_all(&scratch) {
        return FactoryCheck::not_checked(format!("Not checked: cannot write temporary files: {error}"));
    }
    let ours = export(board_file, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let (ours, zones) = match ours {
        Ok(ours) => ours,
        Err(why) => return FactoryCheck::not_checked(format!("Not checked: {why}.")),
    };
    let best = theirs.into_iter().map(|(path, circuit)| {
        let (offset, share) = compare::align(&circuit, &ours);
        (path, circuit, offset, share)
    }).max_by(|a, b| a.3.total_cmp(&b.3));
    let Some((path, circuit, offset, share)) = best else {
        return FactoryCheck::not_checked("Not checked: no old Gerber and drill files were found.".to_owned());
    };
    if share < SAME_BOARD {
        return FactoryCheck {
            old_files: Some(path),
            matched_share: share,
            ..FactoryCheck::not_checked(format!("Not checked: only {:.0} % of the pads and holes in the old files are on this board. They are probably from another version of it.", share * 100.0))
        };
    }
    let result = compare::compare(&circuit, &ours, offset, &zones);
    let areas = result.shaped_layers();
    let mut skipped = String::new();
    let holes_skipped = result.old_holes == 0 && result.new_holes > 0;
    if holes_skipped {
        skipped.push_str(" The holes were not compared: no old drill file was found.");
    }
    if let Some(why) = result.edge_skipped {
        skipped.push_str(&format!(" The board edge was not compared: {why}"));
    }
    if !result.layers_not_compared.is_empty() {
        skipped.push_str(&format!(" The old files have no {}, so it was not compared.", result.layers_not_compared.join(" or ")));
    }
    let areas_only = result.total() == 0 && !areas.is_empty();
    let same = if holes_skipped { "" } else { "Connections and holes are the same. " };
    let (verdict, summary) = match result.total() {
        0 if areas.is_empty() && skipped.is_empty() => (Verdict::Fine, "Same as the old factory files.".to_owned()),
        0 if areas.is_empty() => (Verdict::Partly, "No difference in what was compared.".to_owned()),
        0 => (Verdict::Differences, format!("{same}The copper areas have another shape on {}.", areas.join(" and "))),
        1 => (Verdict::Differences, "1 difference from the old factory files.".to_owned()),
        count => (Verdict::Differences, format!("{count} differences from the old factory files.")),
    };
    let summary = summary + &skipped;
    FactoryCheck { verdict, summary, old_files: Some(path), matched_share: share, areas_only, result }
}
