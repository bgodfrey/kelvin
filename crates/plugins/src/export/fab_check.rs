use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use kelvin_engine::fab::bundle;
use kelvin_engine::fab::house::House;

use kelvin_engine::core::Engine;
use kelvin_engine::gerber::{Bounds, ExcellonDefaults, FileFunction, GerberImage, Hole, HoleShape, JobFile, Shape, IU_PER_MM, OUTDATED_JOB_FILE, is_excellon, is_rs274, read_excellon, read_gerber, read_job_entries};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{B_PASTE, EDGE_CUTS, F_PASTE, Lset, PcbLayerId};
use kelvin_engine::pcb::plot::pcbplot::{build_plot_file_name, gerber_protel_extension};
use kelvin_engine::pcb::track::BoardTrack;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};
use anomalies::{Flags, SHOWN_NAMES, TECHNICAL_LAYERS, compact, flag, has_end_of_file, identity_mismatches, name_files, technical_layer_of, unverified_rows};
use pictures::{file_png, picture_folder, render_gray, stacked_pictures};

mod anomalies;
mod assembly;
mod drills;
mod pictures;
mod profile;
pub(super) mod receipt;

const OP: &str = "kelvin.fab.check";
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const SHOWN_PICTURES: usize = 4;
const OUTLINE_TOLERANCE_MM: f64 = 0.01;
const GERBER_EXTENSIONS: [&str; 11] = ["gbr", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gm1", "gko"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FabCheckArgs {
    #[serde(default)]
    folder: String,
    #[serde(default)]
    pub(crate) picture: bool,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    compact: Option<bool>,
    #[serde(default)]
    all_files: bool,
    #[serde(default)]
    bare_board: bool,
}

struct ReadFile {
    name: String,
    kind: &'static str,
    bytes: u64,
    skipped: bool,
    ended: bool,
    image: Option<GerberImage>,
    messages: Vec<String>,
    job_files: Option<Vec<anomalies::JobEntry>>,
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or_else(String::new, |(_, ext)| ext.to_ascii_lowercase())
}

fn classify_by_extension(name: &str) -> &'static str {
    let ext = extension(name);
    if ext == "gbrjob" {
        "job"
    } else if ["drl", "exc", "xln"].contains(&ext.as_str()) {
        "excellon"
    } else if GERBER_EXTENSIONS.contains(&ext.as_str()) {
        "gerber"
    } else {
        "other"
    }
}

fn classify(name: &str, bytes: &[u8]) -> &'static str {
    let by_extension = classify_by_extension(name);
    if by_extension != "other" {
        return by_extension;
    }
    if is_excellon(bytes) {
        "excellon"
    } else if bytes[..bytes.len().min(8192)].windows(3).any(|window| window == b"%FS") || is_rs274(bytes) {
        "gerber"
    } else {
        "other"
    }
}

fn round5(value: f64) -> f64 {
    (value * 100_000.0).round() / 100_000.0
}

fn drawn_extent(image: &GerberImage) -> Bounds {
    let mut bounds = Bounds::empty();
    for geo in image.items.iter().filter_map(|item| image.prepare(item)) {
        bounds.include(&geo.extent());
    }
    bounds
}

fn bbox_mm(image: &GerberImage) -> Option<[f64; 4]> {
    let bounds = drawn_extent(image);
    (!bounds.is_empty()).then(|| [round5(bounds.min_x / IU_PER_MM), round5(bounds.min_y / IU_PER_MM), round5(bounds.max_x / IU_PER_MM), round5(bounds.max_y / IU_PER_MM)])
}

fn file_function<'a>(image: &'a GerberImage, kind: &str) -> Option<&'a FileFunction> {
    if kind == "excellon" {
        image.drill_comment_function.as_ref().or(image.file_function.as_ref())
    } else {
        image.file_function.as_ref()
    }
}

fn hole_diameter(hole: &Hole) -> i32 {
    match hole.shape {
        HoleShape::Round { diameter, .. } => diameter,
        HoleShape::Slot { width, .. } | HoleShape::Arc { width, .. } => width,
    }
}

fn file_entry(read: &ReadFile) -> Value {
    let mut entry = json!({
        "file": read.name, "kind": read.kind, "bytes": read.bytes,
        "function": null, "units": null, "bbox_mm": null,
        "flashes": 0, "draws": 0, "regions": 0, "apertures": 0,
        "problems": read.messages.iter().take(3).collect::<Vec<_>>(),
    });
    if read.skipped {
        entry["skipped"] = json!(true);
        return entry;
    }
    if let Some(image) = &read.image {
        let (mut flashes, mut draws, mut regions) = (0, 0, 0);
        for item in &image.items {
            match item.shape {
                Shape::Flash { .. } => flashes += 1,
                Shape::Line { .. } | Shape::Arc { .. } => draws += 1,
                Shape::Region { .. } => regions += 1,
            }
        }
        entry["function"] = file_function(image, read.kind).map_or(Value::Null, |function| json!(function.identity()));
        entry["units"] = json!(if image.metric { "mm" } else { "inch" });
        entry["bbox_mm"] = json!(bbox_mm(image));
        entry["flashes"] = json!(flashes);
        entry["draws"] = json!(draws);
        entry["regions"] = json!(regions);
        entry["apertures"] = json!(image.apertures.values().filter(|aperture| aperture.defined || aperture.in_use).count());
        if read.kind == "excellon" {
            let holes = image.holes();
            let mut grouped: BTreeMap<(i32, Option<bool>), usize> = BTreeMap::new();
            for hole in &holes {
                *grouped.entry((hole_diameter(hole), hole.plated)).or_default() += 1;
            }
            entry["holes"] = json!(grouped
                .iter()
                .map(|(&(diameter, plated), count)| json!({ "diameter_mm": round5(diameter as f64 / IU_PER_MM), "count": count, "plated": plated }))
                .collect::<Vec<_>>());
            entry["total"] = json!(holes.len());
        }
    }
    if let Some(paths) = &read.job_files {
        entry["job_files"] = json!(paths.len());
    }
    entry
}

fn problem(check: &str, detail: String, fix: String) -> Value {
    json!({ "check": check, "detail": detail, "fix": fix })
}

fn copper_stack(board: &Board) -> Vec<PcbLayerId> {
    board.enabled_layers.and(Lset::all_cu()).cu_stack()
}

fn copper_layer_of(board: &Board, function: &FileFunction) -> Option<PcbLayerId> {
    if !function.is_copper() {
        return None;
    }
    copper_stack(board).into_iter().enumerate().find_map(|(index, layer)| {
        let wanted = format!("L{}", index + 1);
        (function.layer_id().eq_ignore_ascii_case(&wanted) || function.layer_id() == layer.standard_name() || function.layer_id().eq_ignore_ascii_case(&layer.name())).then_some(layer)
    })
}

fn board_has_items(board: &Board, layer: PcbLayerId) -> bool {
    board.tracks.iter().any(|track| match track {
        BoardTrack::Track(segment) => segment.layer == layer,
        BoardTrack::Via(via) => via.is_on_layer(layer, board),
    }) || board.zones.iter().any(|zone| zone.layers.contains(layer)) || board.footprints.iter().any(|footprint| {
        footprint.pads.iter().any(|pad| pad.is_on_layer(layer))
            || footprint.drawings.iter().any(|drawing| drawing.layer() == layer)
            || footprint.fields.iter().any(|field| field.text.base.visible && field.text.layer == layer)
    }) || (!layer.is_copper() && board.drawings.iter().any(|drawing| drawing.layer() == layer))
}

fn is_npth(read: &ReadFile) -> bool {
    if read.name.to_ascii_uppercase().contains("NPTH") {
        return true;
    }
    read.image.as_ref().and_then(|image| image.drill_plating()) == Some(false)
}

fn gerber_layer(board: &Board, read: &ReadFile) -> Option<PcbLayerId> {
    let Some(function) = read.image.as_ref()?.file_function.as_ref() else {
        return read.name.contains("Edge_Cuts").then_some(EDGE_CUTS);
    };
    if function.file_type().eq_ignore_ascii_case("Profile") {
        return Some(EDGE_CUTS);
    }
    copper_layer_of(board, function).or_else(|| technical_layer_of(function))
}

fn copper_side_conflict(layer: PcbLayerId, read: &ReadFile) -> Option<String> {
    let function = read.image.as_ref()?.file_function.as_ref()?;
    if !function.is_copper() {
        return None;
    }
    let side = function.brd_layer_side();
    let matches = match side.to_ascii_lowercase().as_str() {
        "top" => layer.is_front(),
        "bot" | "bottom" => layer.is_back(),
        "inr" | "inner" => !layer.is_front() && !layer.is_back(),
        _ => return None,
    };
    (!matches).then(|| format!("{} declares {side} for {}, which is {}", read.name, function.layer_id(), layer.standard_name()))
}

fn outline_differs(file_box: [f64; 4], board_box: [f64; 4]) -> bool {
    file_box.iter().zip(&board_box).any(|(file, board)| (file - board).abs() > OUTLINE_TOLERANCE_MM)
}

pub fn check_fab_package(engine: &Engine, folder: &str, bare_board: bool) -> Result<Value, Failure> {
    let args = FabCheckArgs { folder: folder.to_owned(), bare_board, compact: None, all_files: false, picture: false, files: Vec::new() };
    fab_check(engine, &Reach { external: false, dry: false, reads: Vec::new() }, &mut Outputs::default(), args)
}

pub(crate) fn fab_check(engine: &Engine, reach: &Reach, written: &mut Outputs, args: FabCheckArgs) -> Result<Value, Failure> {
    if args.all_files && args.compact == Some(true) {
        return Err(Failure::new("bad arguments", OP, "compact: true and all_files: true ask for opposite replies", "pass only one of them; all_files lists every file with bounds and counts, compact lists only flagged files"));
    }
    let brief = !args.all_files && args.compact != Some(false);
    let folder_arg = if args.folder.is_empty() { "fab".to_string() } else { args.folder.clone() };
    let refuse = |cause: String| Failure::new("the fab package cannot be read", OP, cause, "pass a folder inside the project, such as \"fab\"");
    let (folder_arg, folder) = super::delivery::resolve_package(engine, OP, folder_arg)?;
    let Some((board_path, shared)) = engine.design().board.as_ref() else {
        return Err(Failure::new("no board", OP, "the open design has no board to compare the package with", "open a .kicad_pcb"));
    };
    let board: &Board = shared;
    let listed = |dir: &Path, prefix: &str| -> Result<Vec<String>, Failure> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|error| refuse(format!("{}: {error}", dir.display())))? {
            let entry = entry.map_err(|error| refuse(error.to_string()))?;
            if !entry.path().is_dir() {
                names.push(format!("{prefix}{}", entry.file_name().to_string_lossy()));
            }
        }
        Ok(names)
    };
    let mut names = listed(&folder, "")?;
    let house = folder.join("gerbers");
    let archives: Vec<_> = names.iter().filter(|name| extension(name) == "zip").cloned().collect();
    let reports: Vec<_> = names.iter().filter(|name| name.ends_with("-report.json")).cloned().collect();
    let packaged = house.is_dir() || !archives.is_empty() || !reports.is_empty();
    if house.is_dir() {
        outputs::confined(engine, OP, &house)?;
        names.extend(listed(&house, "gerbers/")?);
    }
    names.sort();
    let mut hashes = serde_json::Map::new();
    let mut report = Value::Null;
    let mut reads: Vec<ReadFile> = Vec::new();
    let mut assembly = Vec::new();
    let mut problems: Vec<Value> = Vec::new();
    for name in &names {
        let path = folder.join(name);
        outputs::confined(engine, OP, &path)?;
        if extension(name) == "zip" {
            continue;
        }
        if reports.contains(name) {
            if reports.len() == 1 {
                let mut bytes = Vec::new();
                if std::fs::File::open(&path).and_then(|file| file.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)).is_ok() && bytes.len() <= 4 * 1024 * 1024 {
                    report = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                }
            }
            continue;
        }
        let bytes_len = std::fs::metadata(&path).map_or(0, |data| data.len());
        if bytes_len > MAX_FILE_BYTES {
            reads.push(ReadFile { name: name.clone(), kind: classify_by_extension(name), bytes: bytes_len, skipped: true, ended: true, image: None, messages: Vec::new(), job_files: None });
            continue;
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path).and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)).map_err(|error| refuse(format!("{}: {error}", path.display())))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(refuse(format!("{name} grew beyond the file limit")));
        }
        if let Some(member) = name.strip_prefix("gerbers/") {
            hashes.insert(member.to_string(), json!(bundle::digest(&bytes)));
        }
        if let Some(row) = assembly::coverage(name, &bytes, board, brief, &mut problems) {
            assembly.push(row);
        }
        let kind = classify(name, &bytes);
        let (image, messages, job_files) = match kind {
            "gerber" => {
                let image = read_gerber(&bytes);
                let messages = image.messages.clone();
                (Some(image), messages, None)
            }
            "excellon" => {
                let image = read_excellon(&bytes, ExcellonDefaults::default());
                let messages = image.messages.clone();
                (Some(image), messages, None)
            }
            "job" => match read_job_entries(&String::from_utf8_lossy(&bytes), anomalies::JobEntry::new) {
                JobFile::Files(paths) => (None, Vec::new(), Some(paths)),
                JobFile::Outdated => (None, vec![OUTDATED_JOB_FILE.to_string()], None),
                JobFile::Unreadable => (None, vec!["the job file cannot be read".to_string()], None),
            },
            _ => (None, Vec::new(), None),
        };
        let ended = has_end_of_file(kind, &bytes);
        reads.push(ReadFile { name: name.clone(), kind, bytes: bytes_len, skipped: false, ended, image, messages, job_files });
    }
    let fix_fab = if !packaged {
        "export the Gerbers and drills to a new folder and check it".to_owned()
    } else if let Some(preset) = report["house"].as_str().and_then(House::from_id) {
        format!("export to a new folder with the original options and house: {:?}, then check the new bundle", preset.id())
    } else {
        "confirm the board house and export options, then rebuild the bundle in a new folder and check it".to_owned()
    };
    let any_gerber = reads.iter().any(|read| read.kind == "gerber");
    if !any_gerber {
        problems.push(problem("no_fab_files", format!("{folder_arg} holds no Gerber file"), fix_fab.clone()));
    }
    let sources = [board_path.clone(), board_path.with_extension("kicad_pro"), board_path.with_extension("kicad_dru")];
    let unsaved = receipt::unsaved_problem(engine, board_path, &sources);
    let saved_design = unsaved.is_none();
    problems.extend(unsaved);
    let mut flags = Flags::new();
    let mut drawn_layers = Vec::new();
    if any_gerber {
        let mut layers = BTreeMap::<PcbLayerId, Vec<&ReadFile>>::new();
        for read in reads.iter().filter(|read| read.kind == "gerber") {
            if let Some(layer) = gerber_layer(board, read) {
                layers.entry(layer).or_default().push(read);
            } else if let Some(function) = read.image.as_ref().and_then(|image| image.file_function.as_ref()).filter(|f| f.is_copper()) {
                let id: String = function.layer_id().chars().take(60).collect();
                problems.push(problem("copper_layer_unexpected", format!("{} declares copper layer {id:?} outside the board's {}-layer stack", read.name, board.copper_layer_count), fix_fab.clone()));
                flag(&mut flags, "copper_layer_unexpected", [read.name.as_str()]);
            }
        }
        for (&layer, files) in &layers {
            if files.iter().any(|read| read.image.as_ref().is_some_and(|image| !image.items.is_empty())) {
                drawn_layers.push(layer.standard_name());
            }
            if files.len() > 1 {
                let check = if layer.is_copper() { "copper_layer_duplicate" } else { "layer_duplicate" };
                problems.push(problem(check, format!("{} Gerbers claim layer {}", files.len(), layer.standard_name()), fix_fab.clone()));
                flag(&mut flags, check, files.iter().map(|read| read.name.as_str()));
            }
        }
        let stem = board_path.file_stem().unwrap_or_default().to_string_lossy();
        let filename = |layer, protel| {
            let ext = if protel { gerber_protel_extension(layer) } else { "gbr".to_string() };
            build_plot_file_name(&stem, Path::new(""), &board.layer_name(layer), &ext)
        };
        let style = [true, false].map(|protel| layers.iter().any(|(&layer, files)| {
            gerber_protel_extension(layer) != "gbr" && files.iter().any(|f| Path::new(&f.name).file_name() == filename(layer, protel).file_name())
        }));
        let missing = |layer| match style {
            [true, false] | [false, true] => format!(" (expected {} by sibling naming)", filename(layer, style[0]).display()),
            _ => String::new(),
        };
        for layer in copper_stack(board) {
            if !layers.contains_key(&layer) {
                problems.push(problem("copper_layer_missing", format!("no Gerber holds copper layer {}{}", layer.standard_name(), missing(layer)), fix_fab.clone()));
            }
        }
        let outlines = layers.get(&EDGE_CUTS).map_or(&[][..], Vec::as_slice);
        for read in outlines {
            if let Some(detail) = read.image.as_ref().and_then(profile::open_ends) {
                problems.push(problem("outline_open", format!("{} has {detail}", read.name), fix_fab.clone()));
                flag(&mut flags, "outline_open", [read.name.as_str()]);
            }
        }
        if let Some(outline) = engine.ax().outline()
            && let [read] = outlines
            && let Some(file_box) = read.image.as_ref().and_then(bbox_mm)
        {
            let board_box = [
                kelvin_engine::ax::mm(i64::from(outline.left())),
                kelvin_engine::ax::mm(i64::from(outline.top())),
                kelvin_engine::ax::mm(i64::from(outline.right())),
                kelvin_engine::ax::mm(i64::from(outline.bottom())),
            ];
            if outline_differs(file_box, board_box) {
                problems.push(problem("outline_differs", format!("{} spans {file_box:?} mm, the board outline is {board_box:?} mm (more than {OUTLINE_TOLERANCE_MM} mm apart)", read.name), fix_fab.clone()));
                flag(&mut flags, "outline_differs", [read.name.as_str()]);
            }
        }
        if outlines.iter().all(|read| read.image.as_ref().is_none_or(|image| image.items.is_empty())) {
            problems.push(problem("outline_missing", "no Gerber draws the board outline".to_string(), format!("check that Edge.Cuts holds the outline, then {fix_fab}")));
            flag(&mut flags, "outline_missing", outlines.iter().map(|read| read.name.as_str()));
        }
        let no_paste = !layers.contains_key(&F_PASTE) && !layers.contains_key(&B_PASTE);
        for layer in TECHNICAL_LAYERS {
            if layers.contains_key(&layer) {
                continue;
            }
            if !board.enabled_layers.contains(layer) {
                let mut drawings = board.drawings.iter().chain(board.footprints.iter().flat_map(|fp| &fp.drawings));
                if drawings.any(|drawing| drawing.layer() == layer)
                    || board.footprints.iter().any(|fp| fp.pads.iter().any(|pad| pad.is_on_layer(layer))) {
                    let id = layer.name();
                    problems.push(problem("layer_disabled", format!("pads or drawings use {id} but it is disabled and has no Gerber"), format!("enable {id} with kelvin.setup({{board_layers:{{enable:[{id:?}]}}}}), save, then {fix_fab}")));
                }
            } else if board_has_items(board, layer) {
                let stencil = no_paste && matches!(layer, F_PASTE | B_PASTE);
                if stencil && args.bare_board {
                    continue;
                }
                let fix = if stencil {
                    format!("{fix_fab}. For a bare board order that deliberately excludes all paste layers, use bare_board:true or --bare-board")
                } else {
                    fix_fab.clone()
                };
                problems.push(problem("layer_missing", format!("no Gerber holds layer {}, but the board has items on it{}", layer.standard_name(), missing(layer)), fix));
            }
        }
        drills::check(board, &reads, &fix_fab, &mut problems, &mut flags);
        for (&layer, files) in &layers {
            for read in files {
                if let Some(detail) = copper_side_conflict(layer, read) {
                    problems.push(problem("copper_side_differs", detail, fix_fab.clone()));
                    flag(&mut flags, "copper_side_differs", [read.name.as_str()]);
                }
                if layer != EDGE_CUTS && read.image.as_ref().is_some_and(|image| image.items.is_empty()) && board_has_items(board, layer) {
                    problems.push(problem("layer_empty", format!("{} holds nothing, but the board has items on {}", read.name, layer.standard_name()), fix_fab.clone()));
                    flag(&mut flags, "layer_empty", [read.name.as_str()]);
                }
            }
        }
        for found in identity_mismatches(&reads, &flags, copper_stack(board).len()) {
            problems.push(problem(found.check, found.detail, fix_fab.clone()));
            flag(&mut flags, found.check, found.files.iter().map(String::as_str));
        }
    }
    for read in &reads {
        let items = read.image.as_ref().map_or(0, |image| image.items.len());
        let (check, detail) = if read.skipped && read.kind != "other" {
            ("file_skipped", format!("{} is over the size limit and was not checked", read.name))
        } else if !read.messages.is_empty() && items == 0 && (read.image.is_some() || read.kind == "job") {
            ("file_unreadable", format!("{} cannot be read: {}", read.name, read.messages[0]))
        } else if !read.ended {
            ("file_truncated", format!("{} has no end-of-file command", read.name))
        } else if let Some(message) = read.messages.first() {
            ("file_errors", format!("{} has reader errors: {message}", read.name))
        } else {
            continue;
        };
        problems.push(problem(check, detail, format!("check {} in a text editor, then run the fab export again", read.name)));
        flag(&mut flags, check, [read.name.as_str()]);
    }
    for read in &reads {
        if let Some(paths) = &read.job_files
            && let Some(detail) = anomalies::job_problem(&read.name, paths, &reads)
        {
            problems.push(problem("job_files_differ", detail, fix_fab.clone()));
            flag(&mut flags, "job_files_differ", [read.name.as_str()]);
        }
    }
    let mut folder_status = if problems.is_empty() { "passed" } else { "failed" };
    let mut zip_status = "unchecked";
    let mut board_status = "unchecked";
    let mut export_drc_run = None;
    if packaged {
        for source in &sources {
            outputs::confined(engine, OP, source)?;
        }
        let current = saved_design
            && report["board"].as_str() == board_path.file_name().and_then(|name| name.to_str())
            && bundle::revision(board_path).is_ok_and(|revision| revision == report["revision_blake3"]);
        if !current || !report["files_blake3"].is_object() {
            problems.push(problem("revision_unchecked", "The export report is missing or does not match the saved board and settings".into(), fix_fab.clone()));
            if folder_status == "passed" {
                folder_status = "unchecked";
            }
        } else {
            board_status = if report["board_preflight"] == "failed" { "failed" } else { "unchecked" };
            export_drc_run = report["drc_run"].as_bool();
            let failed = report["checks"].as_array().into_iter().flatten().filter(|row| row["level"] == "fail");
            let titles: Vec<&str> = failed.filter_map(|row| row["title"].as_str()).take(4).collect();
            if board_status == "failed" || !titles.is_empty() || report["counts"]["fail"].as_u64().unwrap_or(0) > 0 {
                let reason = if titles.is_empty() { "export checks failed".to_owned() } else { titles.join(", ") };
                problems.push(problem("export_preflight", format!("{} reports failed checks: {reason}", reports[0]), "resolve the failed checks in the export report, then export again".into()));
                flag(&mut flags, "export_preflight", [reports[0].as_str()]);
            }
            let exported = &report["files_blake3"];
            let mut differing: Vec<String> = hashes.iter().filter(|(member, hash)| exported[member.as_str()] != **hash).map(|(member, _)| format!("gerbers/{member}")).collect();
            differing.extend(exported.as_object().into_iter().flatten().filter(|(member, _)| !hashes.contains_key(member.as_str())).map(|(member, _)| format!("gerbers/{member}")));
            differing.extend(reads.iter().filter(|read| read.skipped && read.name.starts_with("gerbers/")).map(|read| read.name.clone()));
            if !differing.is_empty() {
                flag(&mut flags, "folder_differs", differing.iter().map(String::as_str));
                folder_status = "failed";
                problems.push(problem("folder_differs", format!("{} file(s) in the Gerber folder differ from the export report: changed, missing or extra", differing.len()), fix_fab.clone()));
            }
            match (archives.as_slice(), report["zip_blake3"].as_str()) {
                ([name], Some(hash)) if report["zip"].as_str() == Some(name.as_str()) => {
                    match bundle::verify_zip(board, &folder.join(name), &report["files_blake3"], hash) {
                        Ok(()) => zip_status = "passed",
                        Err(error) => {
                            zip_status = "failed";
                            problems.push(problem("zip_differs", error.to_string(), fix_fab.clone()));
                            flag(&mut flags, "zip_differs", [name.as_str()]);
                        }
                    }
                }
                _ => {
                    problems.push(problem("zip_unchecked", "Expected one ZIP matching the export report".into(), fix_fab.clone()));
                    flag(&mut flags, "zip_unchecked", archives.iter().map(String::as_str));
                }
            }
        }
    }
    if saved_design && let Some(proof) = receipt::prove(engine, &folder) {
        if board_status != "failed" {
            board_status = proof.status;
        }
        if !proof.differing.is_empty() {
            folder_status = "failed";
            flag(&mut flags, "delivery_differs", proof.differing.iter().map(String::as_str));
        }
        if !packaged && proof.status == "passed" {
            zip_status = "not_applicable";
        }
        problems.extend(proof.problem());
        export_drc_run = proof.drc_run().or(export_drc_run);
    }
    let unverified = unverified_rows(&problems, packaged, board_status, export_drc_run);
    name_files(&mut problems, &flags, brief.then_some(SHOWN_NAMES));
    let mut reply = json!({
        "board_preflight": board_status,
        "drawn_layers": drawn_layers,
        "folder_check": folder_status,
        "zip_check": zip_status,
        "folder": folder_arg,
        "ok": problems.is_empty(),
        "problems": problems,
    });
    if args.bare_board {
        reply["bare_board"] = Value::Bool(true);
    }
    if !assembly.is_empty() {
        reply["assembly_files"] = Value::Array(assembly);
    }
    if let Some(ran) = export_drc_run {
        reply["export_drc_run"] = json!(ran);
    }
    if !unverified.is_empty() {
        reply["unverified"] = Value::Array(unverified);
    }
    if brief {
        let (files, others, unparsed) = compact(&reads, &flags);
        reply["files"] = files;
        reply["other_files"] = others;
        let shown = unparsed.len().min(SHOWN_NAMES);
        if shown > 0 {
            reply["not_checked_files"] = json!(&unparsed[..shown]);
        }
        if shown < unparsed.len() {
            reply["not_checked_more"] = json!(unparsed.len() - shown);
        }
    } else {
        reply["files"] = reads.iter().map(file_entry).collect();
    }
    if args.picture {
        let mut paths: Vec<String> = Vec::new();
        let mut bands: Vec<(String, u32, u32, Vec<u8>)> = Vec::new();
        let into = picture_folder(&folder_arg);
        for read in &reads {
            let file_name = read.name.rsplit('/').next().unwrap_or(&read.name);
            if !matches!(read.kind, "gerber" | "excellon") || !args.files.is_empty() && !args.files.iter().any(|wanted| *wanted == read.name || wanted == file_name) {
                continue;
            }
            let Some(image) = &read.image else { continue };
            let Some((width, height, gray)) = render_gray(image) else { continue };
            let rel = format!("{into}/{file_name}.png");
            if reach.dry {
                paths.push(rel);
                continue;
            }
            let Some(png) = file_png(width, height, &gray) else { continue };
            let target = outputs::target(engine, OP, &rel, "png")?;
            written.write(OP, &target, &png)?;
            paths.push(rel);
            if bands.len() < SHOWN_PICTURES {
                bands.push((read.name.clone(), width, height, gray));
            }
        }
        reply["picture_folder"] = json!(into);
        if reach.dry {
            reply["would_write"] = json!(paths);
        } else {
            reply["pictures"] = json!(paths);
            reply["pictures_shown"] = json!(bands.len());
            if let Some(stacked) = stacked_pictures(&bands) {
                written.picture = Some(stacked);
                written.asked_to_show = true;
            }
        }
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    mod agent_reply;
    mod identity;
    mod review;

    use kelvin_engine::core::{Call, Engine};
    use serde_json::json;

    use crate::Mode;
    use crate::tests::{error, go, value};

    use super::*;

    const DRILLED: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(net 1 "A")
	(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
	(segment (start 107.46 110) (end 120 115) (width 0.25) (layer "F.Cu") (net 1) (uuid "22222222-2222-2222-2222-222222222222"))
	(via (at 120 115) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "33333333-3333-3333-3333-333333333333"))
	(footprint "R" (layer "F.Cu") (uuid "44444444-4444-4444-4444-444444444444") (at 110 110)
		(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "55555555-5555-5555-5555-555555555555") (effects (font (size 1.2 1.2) (thickness 0.2))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "66666666-6666-6666-6666-666666666666") (effects (font (size 1 1))))
		(pad "1" thru_hole circle (at -2.54 0) (size 1.8 1.8) (drill 0.8) (layers "F.Cu" "B.Cu") (net 1 "A") (uuid "77777777-7777-7777-7777-777777777777"))
		(pad "2" thru_hole circle (at 2.54 0) (size 1.8 1.8) (drill 0.8) (layers "F.Cu" "B.Cu") (net 1 "A") (uuid "88888888-8888-8888-8888-888888888888"))
	)
)
"#;

    fn seeded(name: &str) -> Engine {
        let file = crate::testing::scratch(name).join("t.kicad_pcb");
        std::fs::write(&file, DRILLED).unwrap();
        Engine::open(&file).unwrap()
    }

    fn packaged(name: &str) -> (Engine, std::path::PathBuf) {
        let mut engine = seeded(name);
        let dir = engine.design().dir.clone();
        value(go(&mut engine, "return kelvin.fab({folder: 'fab', drc: false, refill: false})", Mode::Apply));
        (engine, dir)
    }

    fn tree(dir: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut found = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir(dir).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                found.extend(tree(&path));
            } else {
                let bytes = std::fs::read(&path).expect("a file");
                found.insert(path, bytes);
            }
        }
        found
    }

    fn checks(reply: &Value) -> Vec<String> {
        reply["problems"].as_array().expect("problems").iter().map(|one| one["check"].as_str().expect("a check name").to_string()).collect()
    }

    #[test]
    fn a_disabled_mask_with_pad_openings_cannot_pass_as_a_complete_package() {
        let file = crate::testing::scratch("fab-disabled-mask").join("t.kicad_pcb");
        std::fs::write(&file, DRILLED.replace("(segment", r#"(gr_line (start 103 106) (end 106 106) (stroke (width 0.15) (type solid)) (layer "B.SilkS") (uuid "99999999-9999-9999-9999-999999999999")) (segment"#).replace("(layers \"F.Cu\" \"B.Cu\") (net 1 \"A\")", "(layers \"F.Cu\" \"B.Cu\" \"F.Mask\") (net 1 \"A\")")).unwrap();
        let mut engine = Engine::open(&file).unwrap();
        value(go(&mut engine, "return kelvin.fab({folder:'fab',drc:false,refill:false})", Mode::Apply));
        let reply = value(go(&mut engine, "return kelvin.fab.check({folder:'fab',compact:true})", Mode::Apply));
        assert_eq!(reply["ok"], false);
        assert!(reply["problems"].as_array().unwrap().iter().any(|p| p["check"] == "layer_disabled" && p.to_string().contains("F.Mask")), "{reply}");
        assert!(reply["problems"].as_array().unwrap().iter().any(|p| p["check"] == "layer_disabled" && p.to_string().contains("B.SilkS")), "{reply}");
    }

    #[test]
    fn a_package_that_matches_its_board_checks_clean_with_the_counts_of_the_files() {
        let (mut engine, _dir) = packaged("fab-check-clean");
        let reply = value(go(&mut engine, "return kelvin.fab.check({folder: 'fab', all_files: true})", Mode::Apply));
        assert_eq!(reply["ok"], json!(true), "{reply:#}");
        assert_eq!(reply["problems"], json!([]), "{reply:#}");
        let files = reply["files"].as_array().expect("files");
        let mut copper: Vec<&str> = files.iter().filter_map(|one| one["function"].as_str()).filter(|name| name.starts_with("Copper")).collect();
        copper.sort();
        assert_eq!(copper, ["Copper,L1,Top", "Copper,L2,Bot"], "{reply:#}");
        let holes: usize = files.iter().filter(|one| one["kind"] == "excellon").map(|one| one["total"].as_u64().unwrap_or(0) as usize).sum();
        assert_eq!(holes, 3, "{reply:#}");
        let short = value(go(&mut engine, "return kelvin.fab.check({folder: 'fab',compact:true})", Mode::Apply));
        for layer in ["F.Cu", "B.Cu", "Edge.Cuts"] {
            assert!(short["drawn_layers"].as_array().unwrap().contains(&json!(layer)), "{short}");
        }
        let outline = files.iter().find(|one| one["function"].as_str().is_some_and(|name| name.starts_with("Profile"))).expect("the outline file");
        let bbox = outline["bbox_mm"].as_array().expect("a bbox");
        let span = [bbox[2].as_f64().unwrap() - bbox[0].as_f64().unwrap(), bbox[3].as_f64().unwrap() - bbox[1].as_f64().unwrap()];
        assert!((span[0] - 40.0).abs() < 0.11 && (span[1] - 30.0).abs() < 0.11, "{outline:#}");
        let package = tree(&engine.design().dir.join("fab"));
        let pictured = value(go(&mut engine, "return kelvin.fab.check({folder: 'fab', picture: true})", Mode::Apply));
        assert_eq!(tree(&engine.design().dir.join("fab")), package, "the check must not write into the package");
        assert_eq!(pictured["picture_folder"], json!("fab-check"), "{pictured:#}");
        let picture = &pictured["pictures"];
        let shown = picture.as_array().expect("picture paths");
        assert!(!shown.is_empty() && shown.iter().all(|path| path.as_str().is_some_and(|name| name.ends_with(".png"))), "{picture:#}");
        for path in shown {
            let file = engine.design().dir.join(path.as_str().expect("a path"));
            assert!(file.is_file(), "{}", file.display());
        }
    }

    fn shifted(text: &str, by: i64) -> String {
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            if line.starts_with('%') || line.starts_with("G04") {
                out.push_str(line);
                out.push('\n');
                continue;
            }
            let chars: Vec<char> = line.chars().collect();
            let mut index = 0;
            while index < chars.len() {
                let ch = chars[index];
                out.push(ch);
                index += 1;
                if (ch == 'X' || ch == 'Y') && index < chars.len() && (chars[index] == '-' || chars[index].is_ascii_digit()) {
                    let start = index;
                    if chars[index] == '-' {
                        index += 1;
                    }
                    while index < chars.len() && chars[index].is_ascii_digit() {
                        index += 1;
                    }
                    let number: i64 = chars[start..index].iter().collect::<String>().parse().unwrap();
                    out.push_str(&(number + by).to_string());
                }
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn a_deleted_copper_layer_and_a_moved_outline_are_each_one_named_problem() {
        let (mut engine, dir) = packaged("fab-check-moved");
        let fab = dir.join("fab");
        let names: Vec<String> = std::fs::read_dir(&fab).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        let back = names.iter().find(|name| name.contains("B_Cu")).unwrap_or_else(|| panic!("no B.Cu gerber in {names:?}")).clone();
        std::fs::remove_file(fab.join(&back)).unwrap();
        let edge = names.iter().find(|name| name.contains("Edge")).expect("the outline gerber").clone();
        let text = std::fs::read_to_string(fab.join(&edge)).unwrap();
        std::fs::write(fab.join(&edge), shifted(&text, 50_000)).unwrap();
        let reply = value(go(&mut engine, "return kelvin.fab.check({folder: 'fab'})", Mode::Apply));
        assert_eq!(reply["ok"], json!(false), "{reply:#}");
        assert_eq!(checks(&reply), ["copper_layer_missing", "outline_differs", "job_files_differ"], "{reply:#}");
    }

    #[test]
    fn a_fab_house_package_is_read_from_its_gerbers_folder() {
        let mut engine = seeded("fab-check-house");
        value(go(&mut engine, "return kelvin.fab({folder: 'fab', house: 'jlcpcb', drc: false, refill: false})", Mode::Apply));
        let reply = value(go(&mut engine, "return kelvin.fab.check({folder: 'fab', all_files: true})", Mode::Apply));
        assert_eq!(reply["problems"], json!([]), "{reply:#}");
        let drilled: u64 = reply["files"].as_array().expect("files").iter().filter_map(|one| one["total"].as_u64()).sum();
        assert_eq!(drilled, 3, "{reply:#}");
    }

    #[test]
    fn fab_check_rejects_replaced_archives_and_stale_revisions_even_when_the_folder_matches() {
        use kelvin_engine::pcb::export::{archive, DateTime};
        use std::fs;

        let mut engine = seeded("fab-check-archive");
        value(go(&mut engine, "return kelvin.fab({folder:'fab',house:'jlcpcb',drc:false,refill:false})", Mode::Apply));
        let dir = engine.design().dir.clone();
        let zip = dir.join("fab/t-jlcpcb-gerbers.zip");
        let report = dir.join("fab/t-jlcpcb-report.json");
        let original = fs::read(&zip).unwrap();
        let manifest = fs::read(&report).unwrap();
        let check = |engine: &mut Engine| value(go(engine, "return kelvin.fab.check({folder:'fab'})", Mode::Apply));
        let good = check(&mut engine);
        assert_eq!(good["ok"], true, "{good:#}");
        assert_eq!(good["folder_check"], "passed");
        assert_eq!(good["zip_check"], "passed");

        let files = archive::unzip(&original).unwrap();
        let copper = files.iter().position(|(_, data)| String::from_utf8_lossy(data).contains("Copper,L1,Top")).unwrap();
        let drill = files.iter().position(|(_, data)| data.starts_with(b"M48") && data.windows(2).any(|w| w == b"X1")).unwrap();
        fs::write(&zip, archive::zip(&[("README", b"hello")], &DateTime::now()).unwrap()).unwrap();
        assert_eq!(check(&mut engine)["ok"], false);
        let mut missing = files.clone();
        missing.remove(copper);
        let mut duplicate = files.clone();
        duplicate.push(files[copper].clone());
        let mut changed = files.clone();
        let hole = changed[drill].1.windows(2).position(|w| w == b"X1").unwrap();
        changed[drill].1[hole + 1] = b'2';
        let mut swapped = files.clone();
        let back = files.iter().position(|(_, data)| String::from_utf8_lossy(data).contains("Copper,L2,Bot")).unwrap();
        swapped[back].1.clone_from(&files[copper].1);
        for case in [missing, duplicate, changed, swapped] {
            let rows: Vec<_> = case.iter().map(|(name, data)| (name.as_str(), data.as_slice())).collect();
            let bytes = archive::zip(&rows, &DateTime::now()).unwrap();
            fs::write(&zip, &bytes).unwrap();
            let mut updated: Value = serde_json::from_slice(&manifest).unwrap();
            updated["zip_blake3"] = json!(bundle::digest(&bytes));
            fs::write(&report, updated.to_string()).unwrap();
            let reply = check(&mut engine);
            assert_eq!(reply["ok"], false, "{reply:#}");
            assert_eq!(reply["folder_check"], "passed", "{reply:#}");
            assert_eq!(checks(&reply), ["zip_differs"], "{reply:#}");
        }
        fs::write(&zip, original).unwrap();
        let repacked = check(&mut engine);
        assert_eq!(checks(&repacked), ["zip_differs"]);
        fs::remove_file(&report).unwrap();
        let unknown = check(&mut engine);
        assert_eq!(unknown["ok"], false);
        assert_eq!(unknown["zip_check"], "unchecked");
        fs::write(&report, manifest).unwrap();
        let loose = dir.join("fab/gerbers").join(&files[drill].0);
        fs::write(&loose, b"M48\nM30\n").unwrap();
        let reply = check(&mut engine);
        assert_eq!(reply["zip_check"], "passed", "{reply:#}");
        assert_eq!(reply["folder_check"], "failed", "{reply:#}");
        assert_eq!(reply["ok"], false);
        fs::write(loose, &files[drill].1).unwrap();
        let board = dir.join("t.kicad_pcb");
        fs::write(&board, DRILLED.replace("107.46 110", "107.47 110")).unwrap();
        let stale = check(&mut Engine::open(&board).unwrap());
        assert_eq!(stale["zip_check"], "unchecked", "{stale:#}");
        assert_eq!(checks(&stale), ["revision_unchecked"]);
        assert_eq!(stale["ok"], false);
    }

    fn contents(dir: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file())
            .map(|path| (path.clone(), std::fs::read(path).unwrap()))
            .collect()
    }

    fn checked(engine: &mut Engine) -> Value {
        let dir = engine.design().dir.clone();
        let before = contents(&dir);
        let modified = engine.modified().clone();
        let settings = engine.settings_modified();
        let reply = value(go(engine, "return kelvin.fab.check({folder: 'fab'})", Mode::Apply));
        assert_eq!(contents(&dir), before, "a check wrote the user's files");
        assert_eq!((engine.modified(), engine.settings_modified()), (&modified, settings), "a check changed the unsaved state");
        reply
    }

    fn edit(engine: &mut Engine, command: &str, args: Value) {
        engine.apply_batch(&[Call { command: command.to_string(), args }]).expect("the edit applies");
    }

    #[test]
    fn an_edit_is_unsaved_and_its_undo_matches_the_saved_board_again() {
        let mut engine = seeded("fab-check-undo");
        value(go(&mut engine, "return kelvin.fab({folder:'fab',house:'jlcpcb',drc:false,refill:false})", Mode::Apply));
        edit(&mut engine, "board.set_page_settings", json!({ "title": "edited" }));
        let edited = checked(&mut engine);
        assert_eq!(checks(&edited), ["unsaved_design", "revision_unchecked"], "{edited:#}");
        engine.undo().expect("the edit to undo");
        assert!(engine.modified().contains(&kelvin_engine::core::DocId::Board), "undo keeps the modification bit, which the check must not trust alone");
        let restored = checked(&mut engine);
        assert_eq!(restored["problems"], json!([]), "{restored:#}");
        assert_eq!(restored["zip_check"], "passed", "{restored:#}");
    }

    #[test]
    fn unsaved_project_settings_fail_the_check_until_undone() {
        let file = crate::testing::scratch("fab-check-settings").join("t.kicad_pcb");
        std::fs::write(&file, DRILLED).unwrap();
        std::fs::write(file.with_extension("kicad_pro"), "{}\n").unwrap();
        let mut engine = Engine::open(&file).unwrap();
        value(go(&mut engine, "return kelvin.fab({folder:'fab',drc:false,refill:false})", Mode::Apply));
        edit(&mut engine, "net_classes.set", json!({ "classes": [{ "name": "Default" }, { "name": "Power" }], "patterns": [] }));
        let edited = checked(&mut engine);
        assert!(checks(&edited).contains(&"unsaved_design".to_string()), "{edited:#}");
        engine.undo().expect("the edit to undo");
        let restored = checked(&mut engine);
        assert!(!checks(&restored).contains(&"unsaved_design".to_string()), "{restored:#}");
    }

    #[test]
    fn a_clean_design_fails_the_check_when_its_files_change_on_disk() {
        for (name, extension, text) in [
            ("removed_id", "kicad_pcb", DRILLED.replace(r#"(uuid "55555555-5555-5555-5555-555555555555")"#, "")),
            ("identity", "kicad_pcb", DRILLED.replace("55555555-", "55555556-")),
            ("board", "kicad_pcb", DRILLED.replace("107.46 110", "107.465 110")),
            ("rules", "kicad_dru", "(version 1)\n".to_string()),
            ("project", "kicad_pro", "{\"board\": {\"design_settings\": {\"rules\": {\"min_clearance\": 0.5}}}}\n".to_string()),
        ] {
            let file = crate::testing::scratch(&format!("fab-check-external-{name}")).join("t.kicad_pcb");
            std::fs::write(&file, DRILLED).unwrap();
            std::fs::write(file.with_extension("kicad_pro"), "{}\n").unwrap();
            let mut engine = Engine::open(&file).unwrap();
            value(go(&mut engine, "return kelvin.fab({folder:'fab',drc:false,refill:false})", Mode::Apply));
            assert!(engine.modified().is_empty() && !engine.settings_modified());
            std::fs::write(file.with_extension(extension), text).unwrap();
            let reply = checked(&mut engine);
            assert!(checks(&reply).contains(&"changed_on_disk".to_string()), "{name}: {reply:#}");
            assert_eq!(reply["ok"], json!(false), "{name}: {reply:#}");
        }
    }

    #[test]
    fn an_empty_folder_is_not_ok() {
        let mut engine = seeded("fab-check-empty");
        std::fs::create_dir_all(engine.design().dir.join("empty")).unwrap();
        let reply = value(go(&mut engine, "return kelvin.fab.check({folder: 'empty'})", Mode::Apply));
        assert_eq!(reply["ok"], json!(false), "{reply:#}");
        assert_eq!(checks(&reply), ["no_fab_files"], "{reply:#}");
        let refused = error(go(&mut engine, "return kelvin.fab.check({folder: '../outside'})", Mode::Apply));
        assert!(refused.contains("inside the project"), "{refused}");
    }

    #[test]
    fn a_negative_polarity_layer_is_drawn_inverted() {
        let text = "%FSLAX24Y24*%\n%MOMM*%\n%ADD10C,2*%\n%ADD11C,1*%\n%LPD*%\nD10*\nX50000Y50000D03*\n%LPC*%\nD11*\nX50000Y50000D03*\nM02*\n";
        let image = read_gerber(text.as_bytes());
        let (width, height, gray) = render_gray(&image).expect("the hand gerber draws");
        let at = |x: u32, y: u32| gray[(y * width + x) as usize];
        assert_eq!(at(width / 2, height / 2), 0, "the clear flash erases the centre to white");
        assert_eq!(at(width / 2 + 400, height / 2), 255, "the dark flash still draws around it");
    }
}
