use std::fs;
use crate::kicad11::{Output, refusal};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::jobs::Job;
use crate::pcb::zone_fill::{fill_board_zones, is_refused_zone_warning, kept_zone_warning, FillReport};
use crate::pcb::board_cache::{parse_cached, BoardCache};
use crate::pcb::export::jobs::JobOutcome;
use crate::pcb::export::{archive, DateTime, Reporter, Severity};
use crate::pcb::board::Board;
use crate::pcb::net_settings::NetSettings;
use crate::project::project_file::ProjectFile;

use super::assembly::{assembly, parts, Assembly, Part};
use super::fabrication_md::{self, Input, Written};
use super::cliffs::{cliff_checks, price_cliffs, Cliff};
use super::checks::{assembly_checks, board_checks, drc_checks, outline, produced_checks, Check, Level};
use super::house::{safe_name, House};
use super::order_sheet::order_sheet;
use super::preflight::{self, Sheet};
use super::{mm, write, FabError, Staging};

pub struct Options {
    pub house: House,
    pub board: PathBuf,
    pub out: PathBuf,
    pub check_zones: bool,
    pub smd_only: bool,
    pub drc: bool,
}

pub struct Bundle {
    pub zip: PathBuf,
    pub zipped: Vec<String>,
    pub bom: PathBuf,
    pub cpl: PathBuf,
    pub order: PathBuf,
    pub fabrication: PathBuf,
    pub preflight: PathBuf,
    pub sides: [PathBuf; 2],
    pub report: PathBuf,
    pub checks: Vec<Check>,
    pub assembly: Assembly,
}

impl Bundle {
    pub fn failures(&self) -> usize {
        self.checks.iter().filter(|check| check.level == Level::Fail).count()
    }
}

pub fn refuse_unread(board: &Board) -> Result<(), FabError> {
    let unread = &board.unread();
    refusal(unread, Output::Fabrication).or_else(|| refusal(unread, Output::PartsList)).map_or(Ok(()), |message| Err(FabError::Export(message)))
}

pub fn load(path: &Path) -> Result<Board, FabError> {
    let mut reporter = Reporter::default();
    crate::pcb::export::jobs::get_board(&path.to_string_lossy(), &mut reporter).map(|(board, _)| board).ok_or_else(|| FabError::Load(messages(&reporter)))
}

fn messages(reporter: &Reporter) -> String {
    reporter.messages.iter().filter(|(severity, _)| *severity == Severity::Error).map(|(_, message)| message.trim().to_string()).collect::<Vec<_>>().join("; ")
}

fn ran(outcome: Option<JobOutcome>, what: &str) -> Result<(), FabError> {
    let outcome = outcome.ok_or_else(|| FabError::Export(format!("no runner for the {what} job")))?;
    if outcome.code != 0 {
        return Err(FabError::Export(format!("{what} export failed with code {}: {}", outcome.code, messages(&outcome.reporter))));
    }
    Ok(())
}

fn directory(path: &Path) -> Result<(), FabError> {
    fs::create_dir_all(path).map_err(|error| FabError::Io(path.to_path_buf(), error))
}

fn entries(path: &Path) -> Result<Vec<String>, FabError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(path).map_err(|error| FabError::Io(path.to_path_buf(), error))? {
        let entry = entry.map_err(|error| FabError::Io(path.to_path_buf(), error))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

type Exported = (Vec<(String, Vec<u8>)>, Vec<Check>);

struct Refilled {
    board: Board,
    report: FillReport,
}

fn refill(options: &Options, board: &Board) -> Refilled {
    let mut filled = board.clone();
    let report = fill_board_zones(&mut filled, &options.board);
    Refilled { board: filled, report }
}

fn board_for_plot(path: &Path, refilled: &Refilled) -> Option<BoardCache> {
    if refilled.report.rules_error.is_some() {
        return None;
    }
    let cache = BoardCache::default();
    parse_cached(Some(&cache), path, || Ok::<_, FabError>((refilled.board.clone(), true))).ok()?;
    cache.keep_a_copy(false);
    Some(cache)
}

fn export(options: &Options, board: &Board, stem: &str, refilled: Option<&Refilled>) -> Result<Exported, FabError> {
    let staging = Staging::create(options.out.join(format!(".fab-staging-{}", std::process::id())))?;
    let layers = options.house.layers(board.enabled_layers);
    let mut gerbers = options.house.gerber_job(&options.board, &layers, staging.path(), options.check_zones);
    let mut refused = Vec::new();
    if let Some((refilled, cache)) = refilled.and_then(|refilled| Some((refilled, board_for_plot(&options.board, refilled)?))) {
        gerbers.plot.check_zones_before_plot = false;
        gerbers.base.board_cache = Some(cache);
        refused.extend(refilled.report.refused.iter().map(|&zone| kept_zone_warning(&refilled.board, zone)));
    }
    let plotted = crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(gerbers));
    refused.extend(plotted.iter().flat_map(|outcome| &outcome.reporter.messages).map(|(_, message)| message.clone()));
    let refused: Vec<Check> = refused.into_iter().filter(|message| is_refused_zone_warning(message)).map(|message| Check::new(Level::Warn, "Zone not filled", message)).collect();
    ran(plotted, "Gerber")?;
    let drill = options.house.drill_job(&options.board, staging.path());
    ran(crate::pcb::export::jobs::run(&Job::ExportPcbDrill(drill)), "drill")?;
    let produced = entries(staging.path())?;
    let renamed = produced.iter().any(|name| options.house.upload_name(stem, name) != *name);
    let mut files = Vec::new();
    for name in produced {
        if renamed && name.ends_with(".gbrjob") {
            continue;
        }
        let path = staging.path().join(&name);
        let bytes = fs::read(&path).map_err(|error| FabError::Io(path.clone(), error))?;
        files.push((options.house.upload_name(stem, &name), bytes));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((files, refused))
}

fn design_rules(options: &Options, board: &Board, refilled: Option<&Refilled>) -> (Vec<Check>, Vec<Cliff>) {
    let checked = refilled.map_or(board, |refilled| &refilled.board);
    let refusal = refilled.and_then(|refilled| refilled.report.rules_refusal("the zones were not refilled"));
    let ((mut checks, advice), spaced) = rayon::join(
        || rayon::join(|| drc_checks(options.house, &options.board, checked), || super::advice::advice_checks(checked)),
        || super::cliffs::spacing(options.house, &options.board, checked),
    );
    checks.extend(refusal.map(|message| Check::new(Level::Fail, "Zone fill", message)));
    checks.extend(advice);
    (checks, spaced)
}

pub fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn revision(board: &Path) -> Result<Value, FabError> {
    let mut hashes = serde_json::Map::new();
    for ext in ["kicad_pcb", "kicad_pro", "kicad_dru"] {
        let path = board.with_extension(ext);
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if ext != "kicad_pcb" && error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(FabError::Io(path, error)),
        };
        let mut hash = blake3::Hasher::new();
        hash.update_reader(file).map_err(|error| FabError::Io(path, error))?;
        hashes.insert(ext.into(), json!(hash.finalize().to_hex().to_string()));
    }
    Ok(Value::Object(hashes))
}

pub fn verify_zip(board: &Board, path: &Path, expected: &Value, zip_hash: &str) -> Result<(), FabError> {
    use std::io::Read;
    const LIMIT: u64 = 128 * 1024 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path).and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes)).map_err(|error| FabError::Io(path.to_owned(), error))?;
    if bytes.len() as u64 > LIMIT {
        return Err(FabError::Invalid("fabrication ZIP exceeds 128 MiB".into()));
    }
    let entries = crate::gerber::ZipEntry::fabrication(&bytes).map_err(|error| FabError::Invalid(error.to_string()))?;
    if expected.as_object().map(|files| files.len()) != Some(entries.len()) {
        return Err(FabError::Invalid("ZIP file count differs from the export".into()));
    }
    let mut copper = Vec::new();
    for entry in entries {
        if expected.get(&entry.name).and_then(Value::as_str) != Some(digest(&entry.data).as_str()) {
            return Err(FabError::Invalid(format!("{} in the ZIP differs from the export", entry.name)));
        }
        let header = String::from_utf8_lossy(&entry.data[..entry.data.len().min(8192)]);
        let function = preflight::file_function(&header);
        if function.starts_with("Copper,") {
            copper.push(function.to_string());
        }
    }
    let mut wanted: Vec<_> = board.enabled_layers.cu_stack().into_iter().map(|layer| {
        let attribute = crate::pcb::plot::pcbplot::gerber_file_function_attribute(board, layer);
        preflight::file_function(&attribute).to_string()
    }).collect();
    wanted.sort();
    copper.sort();
    if copper != wanted {
        return Err(FabError::Invalid(format!("ZIP copper layers {copper:?} differ from the board {wanted:?}")));
    }
    if digest(&bytes) != zip_hash {
        return Err(FabError::Invalid("ZIP bytes differ from the export".into()));
    }
    Ok(())
}

struct Packaged {
    files: Vec<(String, Vec<u8>)>,
    not_filled: Vec<Check>,
    output_base: String,
    unrelated: Vec<String>,
    zip: PathBuf,
    zip_hash: String,
    hashes: Value,
    assembly: Assembly,
    bom: PathBuf,
    cpl: PathBuf,
    order: PathBuf,
    project: Option<ProjectFile>,
    settings: NetSettings,
    produced: Vec<preflight::Produced>,
    folder_matches: bool,
    side_pictures: [Result<Vec<u8>, String>; 2],
}

fn package(options: &Options, board: &Board, stem: &str, refilled: Option<&Refilled>, parts: &[Part]) -> Result<Packaged, FabError> {
    let house = options.house;
    let (files, not_filled) = export(options, board, stem, refilled)?;

    let gerber_directory = options.out.join("gerbers");
    directory(&gerber_directory)?;
    for (name, bytes) in &files {
        write(&gerber_directory.join(name), bytes)?;
    }
    let unrelated: Vec<String> = entries(&gerber_directory)?.into_iter().filter(|name| !files.iter().any(|(written, _)| written == name)).collect();

    let output_base = format!("{}-{}", safe_name(stem), house.id());
    let output = |suffix: &str| options.out.join(format!("{output_base}{suffix}"));
    let zip = output("-gerbers.zip");
    let archived: Vec<(&str, &[u8])> = files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    let packed = archive::zip(&archived, &DateTime::now()).map_err(|error| FabError::Export(error.to_string()))?;
    let zip_hash = digest(&packed);
    write(&zip, &packed)?;
    drop(packed);
    let hashes: Value = files.iter().map(|(name, bytes)| (name.clone(), json!(digest(bytes)))).collect();
    verify_zip(board, &zip, &hashes, &zip_hash)?;

    let assembly = assembly(house, board, parts, options.smd_only).map_err(FabError::Invalid)?;
    let (bom, cpl) = (output("-bom.csv"), output("-cpl.csv"));
    write(&bom, assembly.bom.as_bytes())?;
    write(&cpl, assembly.cpl.as_bytes())?;
    let order = output("-order.txt");
    let project = std::fs::read_to_string(options.board.with_extension("kicad_pro")).ok().and_then(|text| ProjectFile::load(&text).ok());
    let settings = NetSettings::load(project.as_ref(), &board.legacy);
    let sheet_text: String = order_sheet(house, board, &settings).iter().map(|(label, value)| format!("{label}: {value}\r\n")).collect();
    write(&order, sheet_text.as_bytes())?;

    let produced = preflight::read(&files);
    let folder_matches = files.iter().all(|(name, bytes)| {
        use std::io::Read;
        let mut written = Vec::new();
        fs::File::open(gerber_directory.join(name)).and_then(|file| file.take(bytes.len() as u64 + 1).read_to_end(&mut written)).is_ok() && &written == bytes
    });
    let (top, bottom) = rayon::join(|| preflight::side_picture(&produced, preflight::Side::Top), || preflight::side_picture(&produced, preflight::Side::Bottom));
    Ok(Packaged { files, not_filled, output_base, unrelated, zip, zip_hash, hashes, assembly, bom, cpl, order, project, settings, produced, folder_matches, side_pictures: [top, bottom] })
}

pub fn build(options: &Options) -> Result<Bundle, FabError> {
    let absolute = |path: &Path| std::path::absolute(path).map_err(|error| FabError::Io(path.to_path_buf(), error));
    let options = Options { board: absolute(&options.board)?, out: absolute(&options.out)?, ..*options };
    let house = options.house;
    let source = revision(&options.board)?;
    let board = load(&options.board)?;
    refuse_unread(&board)?;
    let stem = options.board.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    directory(&options.out)?;
    let (refilled, parts) = rayon::join(|| (options.drc && options.check_zones).then(|| refill(&options, &board)), || parts(&board, &options.board));
    let (packaged, design_rules) = rayon::join(
        || package(&options, &board, &stem, refilled.as_ref(), &parts),
        || options.drc.then(|| design_rules(&options, &board, refilled.as_ref())),
    );
    let Packaged { files, not_filled, output_base, unrelated, zip, zip_hash, hashes, assembly, bom, cpl, order, project, settings, produced, folder_matches, side_pictures } = packaged?;
    let output = |suffix: &str| options.out.join(format!("{output_base}{suffix}"));
    let gerber_directory = options.out.join("gerbers");
    let mut checks = board_checks(house, &board);
    checks.push(Check::new(if folder_matches { Level::Pass } else { Level::Fail }, "Gerber folder", if folder_matches { "Exported files match" } else { "Exported files changed on disk" }));
    checks.push(Check::new(Level::Pass, "Fabrication ZIP", "All archived files match the export"));
    for mut check in produced_checks(&board, &produced) {
        if check.level == Level::Warn {
            check.level = Level::Fail;
        }
        checks.push(check);
    }
    checks.extend(not_filled);
    let (design_rules, spaced) = design_rules.unzip();
    checks.extend(design_rules.into_iter().flatten());
    let mut cliffs = price_cliffs(house, &board);
    cliffs.extend(spaced.into_iter().flatten());
    checks.extend(cliff_checks(&cliffs));
    checks.extend(assembly_checks(house, &assembly));
    if !unrelated.is_empty() {
        checks.push(Check::new(Level::Warn, "Other files", format!("gerbers/ also holds files that are not in the zip: {}", unrelated.join(", "))));
    }

    let size = outline(&board);
    let thickness = mm(i64::from(board.design.board_thickness));
    let facts = format!(
        "{:.2} x {:.2} mm, {} copper layers, {thickness:.2} mm thick, {} files in the zip{}",
        mm(i64::from(size.width)),
        mm(i64::from(size.height)),
        board.copper_layer_count,
        files.len(),
        if options.check_zones { ", zones refilled before plotting" } else { "" }
    );
    let title = format!("{stem} for {}", house.name());
    let png = preflight::render(&Sheet { title: &title, facts: &facts, files: &produced, checks: &checks }).map_err(FabError::Export)?;
    let preflight = output("-preflight.png");
    write(&preflight, &png)?;
    let sides = [output("-top.png"), output("-bottom.png")];
    for (path, picture) in sides.iter().zip(side_pictures) {
        write(path, &picture.map_err(FabError::Export)?)?;
    }

    let file_name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let zipped: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    let fabrication = output(fabrication_md::SUFFIX);
    let written = Written {
        zip: file_name(&zip),
        zipped: zipped.len(),
        bom: file_name(&bom),
        cpl: file_name(&cpl),
        order: file_name(&order),
        preflight: file_name(&preflight),
        sides: [file_name(&sides[0]), file_name(&sides[1])],
        report: file_name(&output("-report.json")),
        fabrication: file_name(&fabrication),
    };
    let board_name = file_name(&options.board);
    let guide = fabrication_md::render(&Input { house, board: &board, board_name: &board_name, settings: &settings, project: project.as_ref(), assembly: &assembly, cliffs: &cliffs, written });
    write(&fabrication, guide.as_bytes())?;
    let layers = house.layers(board.enabled_layers);
    let equivalent = [house.gerber_cli_args(&options.board, &layers, &gerber_directory, options.check_zones), house.drill_cli_args(&options.board, &gerber_directory)];
    let report = output("-report.json");
    let listed: Vec<Value> = checks.iter().map(|check| json!({ "level": check.level.word().to_lowercase(), "title": check.title, "detail": check.detail })).collect();
    let tally = |level: Level| checks.iter().filter(|check| check.level == level).count();
    if revision(&options.board)? != source {
        return Err(FabError::Invalid("the board or its settings changed during export".into()));
    }
    let summary = json!({
        "revision_blake3": source,
        "files_blake3": hashes,
        "zip_blake3": zip_hash,
        "board_preflight": if tally(Level::Fail) > 0 { "failed" } else if options.drc { "passed" } else { "unchecked" },
        "drc_run": options.drc,
        "house": house.id(),
        "board": file_name(&options.board),
        "size_mm": [mm(i64::from(size.width)), mm(i64::from(size.height))],
        "copper_layers": board.copper_layer_count,
        "thickness_mm": thickness,
        "zip": file_name(&zip),
        "zip_contents": zipped,
        "bom": file_name(&bom),
        "placements": file_name(&cpl),
        "order": file_name(&order),
        "fabrication": file_name(&fabrication),
        "bom_lines": assembly.bom_lines,
        "placement_count": assembly.placements,
        "preflight": file_name(&preflight),
        "counts": { "pass": tally(Level::Pass), "info": tally(Level::Info), "warn": tally(Level::Warn), "fail": tally(Level::Fail) },
        "checks": listed,
        "requirements": house.sources(),
        "kicad_cli_equivalent": equivalent,
    });
    write(&report, format!("{summary:#}\n").as_bytes())?;
    Ok(Bundle { zip, zipped, bom, cpl, order, fabrication, preflight, sides, report, checks, assembly })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_names_a_zone_the_filler_refused() {
        let zone = "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"99999999-0000-4000-8000-000000000001\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (fill yes (mode hatch) (thermal_gap 0.5) (thermal_bridge_width 0.5) (hatch_thickness 0.3) (hatch_gap -0.3) (hatch_orientation 0)) (polygon (pts (xy 102 102) (xy 110 102) (xy 110 108) (xy 102 108))))";
        let (_, board) = super::super::house_rules::tests::board("refused-zone", None, &[zone]);
        let directory = crate::test_ref::scratch("fab-refused-zone");
        let file = directory.join("r.kicad_pcb");
        std::fs::write(&file, crate::pcb::write_board(&board)).unwrap();
        let built = build(&Options { house: House::Jlcpcb, board: file, out: directory.join("out"), check_zones: true, smd_only: false, drc: false }).unwrap();
        let named: Vec<&str> = built.checks.iter().filter(|check| check.title == "Zone not filled").map(|check| check.detail.as_str()).collect();
        assert_eq!(named.len(), 1, "{named:?}");
        assert!(named[0].contains("99999999-0000-4000-8000-000000000001"), "{named:?}");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn assembly_checks_grade_facts_apart_from_warnings() {
        let part = "(footprint \"R_0402_1005Metric\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-000000000001\") (at 5 5) (attr smd exclude_from_bom) \
                    (property \"Reference\" \"TP1\" (at 0 -1 0) (layer \"F.SilkS\") (uuid \"bbbbbbbb-0000-4000-8000-000000000002\")) \
                    (pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\")))";
        let (file, board) = super::super::house_rules::tests::board("report", None, &[part]);
        let assembled = assembly(House::Jlcpcb, &board, &parts(&board, &file), false).unwrap();
        let checks = assembly_checks(House::Jlcpcb, &assembled);
        let level = |title: &str| checks.iter().find(|check| check.title == title).map(|check| check.level);
        assert!(level("Assembly files") == Some(Level::Info), "{checks:?}");
        assert!(level("Left out of assembly") == Some(Level::Warn), "{checks:?}");
    }
}
