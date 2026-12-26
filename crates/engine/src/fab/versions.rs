use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::core::design::Design;
use crate::core::variant_compare::{changed_fields, compare, version_names};
use crate::jobs::{DrillFormat, DrillOrigin, DrillUnits, ExportPcbDrill, ExportPcbGerbers, ExportPcbPdf, ExportPcbPos, ExportSchBom, Job, PosFormat, PosSide, PosUnits, ZerosFormat};
use crate::pcb::board::Board;
use crate::pcb::export::jobs::JobOutcome;
use crate::pcb::export::{DateTime, Severity, archive};
use crate::pcb::footprint_variant::cmp_no_case;
use crate::pcb::layer::{B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_MASK, F_PASTE, F_SILKS, PcbLayerId};
use crate::sch::screen::SchItem;

use super::house::layer_list;
use super::{FabError, Staging, csv_row};

pub const MAIN: &str = "Main";
const SHARED: &str = "gerbers";
const PART_NUMBER_FIELDS: [&str; 6] = ["MPN", "Manufacturer", "LCSC", "LCSC Part #", "Supplier", "Supplier Part Number"];

pub struct Request {
    pub board: PathBuf,
    pub schematic: Option<PathBuf>,
    pub versions: Vec<String>,
    pub bom_fields: Vec<String>,
    pub check_zones: bool,
    pub zip: bool,
}

#[derive(Debug)]
pub struct Produced {
    pub files: Vec<(String, Vec<u8>)>,
    pub versions: Vec<(String, String)>,
    pub shared_gerbers: bool,
}

impl Request {
    pub fn of(design: &Design, board: PathBuf, schematic: Option<PathBuf>, check_zones: bool, zip: bool) -> Request {
        Request { board, schematic, versions: version_names(design), bom_fields: bom_fields(design), check_zones, zip }
    }
}

impl Produced {
    pub fn write_to(&self, directory: &Path) -> Result<Vec<PathBuf>, FabError> {
        let mut written = Vec::new();
        for (name, bytes) in &self.files {
            let path = directory.join(name);
            let parent = path.parent().unwrap_or(directory);
            std::fs::create_dir_all(parent).map_err(|error| FabError::Io(parent.to_path_buf(), error))?;
            super::write(&path, bytes)?;
            written.push(path);
        }
        Ok(written)
    }
}

pub fn schematic_beside(board: &Path) -> Option<PathBuf> {
    Some(board.with_extension("kicad_sch")).filter(|path| path.is_file())
}

pub fn bom_fields(design: &Design) -> Vec<String> {
    let mut extra = changed_fields(design);
    let symbols = design.schematic.iter().flat_map(|schematic| &schematic.screens).flat_map(|loaded| &loaded.screen.items);
    for item in symbols {
        let SchItem::Symbol(symbol) = item else { continue };
        for field in &symbol.fields {
            let name = field.display_name();
            if PART_NUMBER_FIELDS.contains(&name.as_ref()) && !field.text.text.is_empty() && !extra.iter().any(|known| *known == name) {
                extra.push(name.into_owned());
            }
        }
    }
    extra.retain(|name| !matches!(name.as_str(), "Value" | "Footprint"));
    ["Reference", "Value", "Footprint"].map(str::to_owned).into_iter().chain(extra).chain(["${QUANTITY}".to_owned()]).collect()
}

pub fn warnings(design: &Design) -> Vec<String> {
    let mut found = Vec::new();
    for name in version_names(design) {
        let in_schematic = design.schematic.as_ref().is_none_or(|schematic| schematic.variants.names.iter().any(|known| cmp_no_case(known, &name).is_eq()));
        let in_board = design.board.as_ref().is_none_or(|(_, board)| board.has_variant(&name));
        if !in_board {
            found.push(format!("The board does not have the version {name}, so its position file and drawings are those of the main version. Update the board from the schematic."));
        } else if !in_schematic {
            found.push(format!("The schematic does not have the version {name}, so its parts list is that of the main version."));
        } else if design.schematic.is_some() {
            let apart = compare(design, "", &name).unwrap_or_default().iter().filter(|part| part.changes.iter().any(|change| change.only.is_some())).count();
            if apart > 0 {
                let parts = if apart == 1 { "part" } else { "parts" };
                found.push(format!("In version {name} the board and the schematic differ for {apart} {parts}. Update the board from the schematic."));
            }
        }
    }
    found
}

pub fn default_layers(board: &Board) -> Vec<PcbLayerId> {
    let enabled = board.enabled_layers;
    let mut layers = enabled.cu_stack();
    layers.extend([F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, EDGE_CUTS].into_iter().filter(|&layer| enabled.contains(layer)));
    layers
}

pub fn gerber_job(board: &Path, directory: &Path, layers: &[PcbLayerId], check_zones: bool, variant: &str) -> ExportPcbGerbers {
    let mut gerbers = ExportPcbGerbers::default();
    gerbers.plot.filename = board.to_string_lossy().into_owned();
    gerbers.base.set_configured_output_path(&directory.join("").display().to_string());
    gerbers.plot.arg_layers = Some(layer_list(layers));
    gerbers.plot.arg_common_layers = Some(String::new());
    gerbers.plot.plot_footprint_values = true;
    gerbers.plot.plot_ref_des = true;
    gerbers.plot.plot_drawing_sheet = false;
    gerbers.plot.sketch_pads_on_fab_layers = false;
    gerbers.plot.hide_dnp_fps_on_fab_layers = false;
    gerbers.plot.sketch_dnp_fps_on_fab_layers = false;
    gerbers.plot.crossout_dnp_fps_on_fab_layers = false;
    gerbers.plot.subtract_solder_mask_from_silk = false;
    gerbers.plot.use_drill_origin = false;
    gerbers.plot.check_zones_before_plot = check_zones;
    gerbers.plot.variant = variant.to_owned();
    gerbers.gerber.disable_aperture_macros = false;
    gerbers.gerber.include_netlist_attributes = true;
    gerbers.gerber.use_x2_format = true;
    gerbers.gerber.use_protel_file_extension = true;
    gerbers.gerber.precision = 6;
    gerbers
}

pub fn drill_job(board: &Path, directory: &Path) -> ExportPcbDrill {
    let mut drill = ExportPcbDrill::default();
    drill.filename = board.to_string_lossy().into_owned();
    drill.base.set_configured_output_path(&directory.join("").display().to_string());
    drill.format = DrillFormat::Excellon;
    drill.drill_units = DrillUnits::Mm;
    drill.zero_format = ZerosFormat::Decimal;
    drill.drill_origin = DrillOrigin::Abs;
    drill.excellon_oval_drill_route = false;
    drill.excellon_mirror_y = false;
    drill.excellon_minimal_header = false;
    drill.excellon_combine_pth_npth = false;
    drill.generate_map = false;
    drill.generate_report = false;
    drill.generate_tenting = false;
    drill.gerber_precision = 6;
    drill
}

fn position_job(board: &Path, output: &Path, variant: &str) -> ExportPcbPos {
    let mut position = ExportPcbPos::default();
    position.filename = board.to_string_lossy().into_owned();
    position.base.set_configured_output_path(&output.display().to_string());
    position.format = PosFormat::Csv;
    position.units = PosUnits::Mm;
    position.side = PosSide::Both;
    position.single_file = true;
    position.naked_filename = true;
    position.exclude_dnp = true;
    position.use_drill_place_file_origin = false;
    position.negate_bottom_x = false;
    position.variant = variant.to_owned();
    position
}

fn drawing_job(board: &Path, output: &Path, layer: &str, mirror: bool, variant: &str) -> ExportPcbPdf {
    let mut drawing = ExportPcbPdf::default();
    drawing.plot.filename = board.to_string_lossy().into_owned();
    drawing.base.set_configured_output_path(&output.display().to_string());
    drawing.plot.arg_layers = Some(layer.to_owned());
    drawing.plot.arg_common_layers = Some("Edge.Cuts".to_owned());
    drawing.plot.mirror = mirror;
    drawing.plot.black_and_white = true;
    drawing.plot.crossout_dnp_fps_on_fab_layers = true;
    drawing.plot.variant = variant.to_owned();
    drawing
}

fn bom_job(schematic: &Path, output: &Path, fields: &[String], variant: &str) -> ExportSchBom {
    let mut bom = ExportSchBom::default();
    bom.filename = schematic.to_string_lossy().into_owned();
    bom.base.set_configured_output_path(&output.display().to_string());
    bom.field_delimiter = ",".to_owned();
    bom.string_delimiter = "\"".to_owned();
    bom.ref_delimiter = ",".to_owned();
    bom.ref_range_delimiter = String::new();
    bom.fields_ordered = fields.to_vec();
    bom.fields_labels = Vec::new();
    bom.fields_group_by = fields.iter().filter(|name| !matches!(name.as_str(), "Reference" | "${QUANTITY}")).cloned().collect();
    bom.sort_field = "Reference".to_owned();
    bom.sort_asc = true;
    bom.group_symbols = true;
    bom.exclude_dnp = true;
    if !variant.is_empty() {
        bom.variant_names.push(variant.to_owned());
    }
    bom
}

fn ran(outcome: Option<JobOutcome>, what: &str) -> Result<(), FabError> {
    let outcome = outcome.ok_or_else(|| FabError::Export(format!("no runner for the {what} job")))?;
    if outcome.code == 0 {
        return Ok(());
    }
    let said: Vec<&str> = outcome.reporter.messages.iter().filter(|(severity, _)| *severity == Severity::Error).map(|(_, message)| message.trim()).collect();
    Err(FabError::Export(format!("The {what} could not be written: {}", said.join("; "))))
}

fn board_parts_list(board: &mut Board, path: &Path, variant: &str) -> String {
    board.current_variant = variant.to_owned();
    let mut groups: Vec<(String, String, Vec<String>)> = Vec::new();
    for part in super::assembly::parts(board, path).iter().filter(|part| !part.excluded_from_bom && !part.dnp) {
        match groups.iter_mut().find(|(value, footprint, _)| *value == part.value && *footprint == part.footprint) {
            Some((_, _, references)) => references.push(part.reference.clone()),
            None => groups.push((part.value.clone(), part.footprint.clone(), vec![part.reference.clone()])),
        }
    }
    let mut text = csv_row(&["Reference", "Value", "Footprint", "QUANTITY"]);
    for (value, footprint, references) in &groups {
        text.push_str(&csv_row(&[&references.join(","), value, footprint, &references.len().to_string()]));
    }
    text
}

type Files = Vec<(String, Vec<u8>)>;

fn read_all(directory: &Path) -> Result<Files, FabError> {
    let io = |error| FabError::Io(directory.to_path_buf(), error);
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).map_err(io)? {
        let entry = entry.map_err(io)?;
        let bytes = std::fs::read(entry.path()).map_err(io)?;
        files.push((entry.file_name().to_string_lossy().into_owned(), bytes));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn without_dates(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).lines().filter(|line| !line.contains("CreationDate") && !line.starts_with("G04 Created by") && !line.starts_with("; DRILL file")).collect::<Vec<_>>().join("\n")
}

fn same_gerbers(a: &Files, b: &Files) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0 && without_dates(&a.1) == without_dates(&b.1))
}

pub fn folder_name(version: &str, taken: &[String]) -> String {
    let cleaned: String = version.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let stem = cleaned.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    let base = match cleaned {
        "" => "Version".to_owned(),
        name if reserved => format!("_{name}"),
        name => name.to_owned(),
    };
    let used = |name: &str| cmp_no_case(name, SHARED).is_eq() || taken.iter().any(|other| cmp_no_case(other, name).is_eq());
    let mut name = base.clone();
    let mut number = 2;
    while used(&name) {
        name = format!("{base} {number}");
        number += 1;
    }
    name
}

struct Set {
    name: String,
    documents: Files,
    gerbers: Files,
}

fn one_set(request: &Request, board: &mut Board, stem: &str, variant: &str, staging: &Path) -> Result<Set, FabError> {
    let (gerbers, documents) = (staging.join(SHARED), staging.join("documents"));
    for folder in [&gerbers, &documents] {
        std::fs::create_dir_all(folder).map_err(|error| FabError::Io(folder.clone(), error))?;
    }
    ran(crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(gerber_job(&request.board, &gerbers, &default_layers(board), request.check_zones, variant))), "Gerber files")?;
    ran(crate::pcb::export::jobs::run(&Job::ExportPcbDrill(drill_job(&request.board, &gerbers))), "drill files")?;
    let position = documents.join(format!("{stem}-positions.csv"));
    ran(crate::pcb::export::jobs::run(&Job::ExportPcbPos(position_job(&request.board, &position, variant))), "position file")?;
    let bom = documents.join(format!("{stem}-bom.csv"));
    match &request.schematic {
        Some(schematic) => ran(crate::jobs::sch_bom::run(&Job::ExportSchBom(bom_job(schematic, &bom, &request.bom_fields, variant))), "parts list")?,
        None => std::fs::write(&bom, board_parts_list(board, &request.board, variant)).map_err(|error| FabError::Io(bom.clone(), error))?,
    }
    for (side, layer, mirror) in [("front", "F.Fab", false), ("back", "B.Fab", true)] {
        let output = documents.join(format!("{stem}-assembly-{side}.pdf"));
        ran(crate::pcb::plot::jobs::run(&Job::ExportPcbPdf(drawing_job(&request.board, &output, layer, mirror, variant))), "assembly drawing")?;
    }
    Ok(Set { name: String::new(), documents: read_all(&documents)?, gerbers: read_all(&gerbers)? })
}

fn zipped(name: &str, files: &Files) -> Result<(String, Vec<u8>), FabError> {
    let entries: Vec<(&str, &[u8])> = files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    let bytes = archive::zip(&entries, &DateTime::now()).map_err(|error| FabError::Export(error.to_string()))?;
    Ok((format!("{name}.zip"), bytes))
}

pub fn produce(request: &Request) -> Result<Produced, FabError> {
    static RUN: AtomicU64 = AtomicU64::new(0);
    if request.versions.is_empty() {
        return Err(FabError::Export("The design has only one version. Add a version first, then export all of them.".to_owned()));
    }
    let mut board = super::bundle::load(&request.board)?;
    super::bundle::refuse_unread(&board)?;
    let stem = request.board.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let staging = Staging::create(std::env::temp_dir().join(format!("kelvin-versions-{}-{}", std::process::id(), RUN.fetch_add(1, Ordering::Relaxed))))?;
    let mut folders: Vec<String> = Vec::new();
    let mut versions = Vec::new();
    let mut sets = Vec::new();
    for (index, (name, variant)) in std::iter::once((MAIN, "")).chain(request.versions.iter().map(|name| (name.as_str(), name.as_str()))).enumerate() {
        let folder = folder_name(name, &folders);
        folders.push(folder.clone());
        versions.push((name.to_owned(), folder.clone()));
        let mut set = one_set(request, &mut board, &stem, variant, &staging.path().join(index.to_string()))?;
        set.name = folder;
        sets.push(set);
    }
    let shared_gerbers = sets.iter().all(|set| same_gerbers(&set.gerbers, &sets[0].gerbers));
    let shared = shared_gerbers.then(|| std::mem::take(&mut sets[0].gerbers));
    let mut files = Vec::new();
    let mut listing = String::from("Factory files for each version of the board.\n\n");
    for ((name, folder), set) in versions.iter().zip(sets) {
        let suffix = if request.zip { ".zip" } else { "/" };
        let gerbers = if shared_gerbers { format!("{SHARED}{suffix}") } else { format!("in {folder}{suffix}") };
        listing.push_str(&format!("{name}: {folder}{suffix}, Gerber and drill files {gerbers}\n"));
        let mut own = set.documents;
        if !shared_gerbers {
            own.extend(set.gerbers.into_iter().map(|(file, bytes)| (format!("{SHARED}/{file}"), bytes)));
        }
        if request.zip {
            files.push(zipped(&set.name, &own)?);
        } else {
            files.extend(own.into_iter().map(|(file, bytes)| (format!("{}/{file}", set.name), bytes)));
        }
    }
    if let Some(shared) = shared {
        if request.zip {
            files.push(zipped(SHARED, &shared)?);
        } else {
            files.extend(shared.into_iter().map(|(file, bytes)| (format!("{SHARED}/{file}"), bytes)));
        }
    }
    files.push(("versions.txt".to_owned(), listing.into_bytes()));
    Ok(Produced { files, versions, shared_gerbers })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_versions_never_share_a_folder() {
        let mut taken: Vec<String> = Vec::new();
        for name in [MAIN, "main", "gerbers", "a/b", "a:b", "..", "CON"] {
            taken.push(folder_name(name, &taken));
        }
        assert_eq!(taken, ["Main", "main 2", "gerbers 2", "a_b", "a_b 2", "Version", "_CON"]);
    }
}
