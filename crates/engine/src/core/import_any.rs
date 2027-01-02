use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::gerber::{board_text, is_fabrication_set, read_circuit};
use crate::import::altium::project_files::altium_project_documents;
use crate::import::common::pcbnew_jobs_handler::PLUGINS;
use crate::import::{easyeda, easyedapro, eagle, geda, ltspice, odb, pads};
use crate::project::create::{create_new_project, new_project_file};
use crate::project::env_vars::Environment;

use super::import_altium_finish::finish;
use super::project_import::{UnmappedLayers, import_project};
use super::project_import_sch::SchematicFormat;
use super::{CommandError, refused};

const TABLES: [&str; 2] = ["sym-lib-table", "fp-lib-table"];
const ALTIUM_BOARDS: [&str; 4] = ["pcbdoc", "cspcbdoc", "cmpcbdoc", "swpcbdoc"];
const STAGE: &str = ".kelvin-import";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Project(SchematicFormat),
    Board,
    Ltspice,
    Gerbers,
}

fn extension(path: &Path) -> String {
    path.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub(super) fn with_any_case(path: &Path, extension: &str) -> Option<PathBuf> {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let wanted = path.with_extension(extension).file_name()?.to_string_lossy().to_lowercase();
    fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).find(|found| found.file_name().is_some_and(|name| name.to_string_lossy().to_lowercase() == wanted))
}

fn board_source(input: &Path) -> Option<Source> {
    let plugin = PLUGINS.iter().filter(|plugin| plugin.name != "KiCad").find(|plugin| (plugin.can_read_board)(input))?;
    Some(match plugin.name {
        "Eagle" => Source::Project(SchematicFormat::Eagle),
        "PADS" => Source::Project(SchematicFormat::Pads),
        "EasyEDA / JLCEDA Std" => Source::Project(SchematicFormat::Easyeda),
        "EasyEDA / JLCEDA Pro" => Source::Project(SchematicFormat::Easyedapro),
        "gEDA / Lepton EDA" => Source::Project(SchematicFormat::Geda),
        name if name == crate::import::cadstar::pcb_io::FORMAT_NAME => Source::Project(SchematicFormat::Cadstar),
        _ => Source::Board,
    })
}

fn schematic_source(input: &Path) -> Option<Source> {
    let format = match extension(input).as_str() {
        "csa" => SchematicFormat::Cadstar,
        "schdoc" | "prjpcb" => SchematicFormat::Altium,
        "prj" => SchematicFormat::Geda,
        _ if eagle::sch_io_eagle::can_read_schematic_file(input) => SchematicFormat::Eagle,
        _ if pads::sch_io::can_read_schematic_file(input) => SchematicFormat::Pads,
        _ if geda::sch::can_read_schematic_file(input) => SchematicFormat::Geda,
        _ if easyedapro::sch::can_read_schematic_file(input) => SchematicFormat::Easyedapro,
        _ if easyeda::sch::can_read_schematic_file(input) => SchematicFormat::Easyeda,
        "asc" if ltspice::can_read_schematic_file(input) => return Some(Source::Ltspice),
        _ => return None,
    };
    Some(Source::Project(format))
}

fn source_of(input: &Path) -> Option<Source> {
    let gerbers = || is_fabrication_set(input).then_some(Source::Gerbers);
    if input.is_dir() {
        return gerbers();
    }
    board_source(input).or_else(|| schematic_source(input)).or_else(gerbers)
}

pub(super) fn importable(input: &Path) -> bool {
    !input.is_dir() && !matches!(source_of(input), None | Some(Source::Gerbers))
}

fn follows_references(source: Source, input: &Path) -> bool {
    matches!(source, Source::Ltspice | Source::Project(SchematicFormat::Geda | SchematicFormat::Altium)) || extension(input) == "prjpcb"
}

fn leaving_link(file: &Path, boundary: &Path) -> Option<PathBuf> {
    let folder = file.parent()?;
    let stem = file.file_stem()?.to_string_lossy().to_lowercase();
    let root = boundary.canonicalize().ok()?;
    let entries = fs::read_dir(if folder.as_os_str().is_empty() { Path::new(".") } else { folder }).ok()?;
    let read = |path: &PathBuf| path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_lowercase();
        name.starts_with(&stem) || TABLES.contains(&name.as_str())
    });
    entries.flatten().map(|entry| entry.path()).find(|path| read(path) && path.is_symlink() && !path.canonicalize().is_ok_and(|to| to.starts_with(&root)))
}

fn resolves_inside(path: &Path, boundary: &Path) -> bool {
    let Ok(root) = boundary.canonicalize() else { return false };
    let mut existing = path;
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return !rest.iter().any(|part| *part == "..") && real.starts_with(&root);
        }
        let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else { return false };
        if existing.is_symlink() {
            return false;
        }
        rest.push(name);
        existing = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
    }
}

pub fn import_stays_inside(input: &Path, project: &Path, boundary: &Path) -> Result<(), String> {
    for path in [input, project] {
        if !resolves_inside(path, boundary) {
            return Err(format!("{} is outside the project folder {}", path.display(), boundary.display()));
        }
    }
    if let Some(left) = fs::read_dir(input).ok().into_iter().flatten().flatten().map(|entry| entry.path()).find(|path| !resolves_inside(path, boundary)) {
        return Err(format!("{} is a link that leaves the project folder", left.display()));
    }
    if let Some(source) = source_of(input)
        && follows_references(source, input)
    {
        return Err("gEDA, LTspice and Altium schematic files name other files that can lie anywhere".to_owned());
    }
    for file in [input, project] {
        if let Some(link) = leaving_link(file, boundary) {
            return Err(format!("{} is a link that leaves the project folder", link.display()));
        }
    }
    Ok(())
}

fn replace_prefix(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(text) if text.contains(from) => *text = text.replace(from, to),
        Value::Array(items) => items.iter_mut().for_each(|item| replace_prefix(item, from, to)),
        Value::Object(fields) => fields.values_mut().for_each(|item| replace_prefix(item, from, to)),
        _ => {}
    }
}

fn timeless(line: &str) -> &str {
    let line = line.trim();
    let stamped = line.len() > 10 && [(2, b':'), (5, b':'), (8, b':'), (9, b' ')].iter().all(|(at, byte)| line.as_bytes()[*at] == *byte);
    if stamped { &line[10..] } else { line }
}

pub(super) fn plain_note(line: &str) -> String {
    match line.strip_prefix("Error: Unknown mapping of the Altium layer kind ").and_then(|rest| rest.strip_suffix('.')) {
        Some(kind) => format!("Altium layer kind {kind} has no KiCad layer. Its drawings are on a user layer that has the Altium layer's name."),
        None => line.to_owned(),
    }
}

fn counted(lines: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for line in lines {
        let line = timeless(&line).to_owned();
        if line.is_empty() {
            continue;
        }
        let count = counts.entry(line.clone()).or_default();
        *count += 1;
        if *count == 1 {
            seen.push(line);
        }
    }
    seen.into_iter().map(|line| match counts[&line] {
        1 => line,
        count => format!("{line} (x{count})"),
    }).collect()
}

fn strings<'a>(value: &'a Value) -> impl Iterator<Item = String> + 'a {
    value.as_array().into_iter().flatten().filter_map(|item| item.as_str().or_else(|| item["message"].as_str()).map(str::to_owned))
}

fn altium_schematic(board: &Path) -> Option<PathBuf> {
    with_any_case(board, "prjpcb").or_else(|| with_any_case(board, "schdoc"))
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn altium_design(opened: &Path) -> Option<PathBuf> {
    if !opened.is_file() {
        return None;
    }
    if extension(opened) == "schdoc" && let Ok(listed) = opened.canonicalize() {
        let folder = fs::read_dir(opened.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."))).ok();
        let mut projects: Vec<_> = folder.into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| extension(path) == "prjpcb").collect();
        projects.sort();
        if let Some(project) = projects.into_iter().find(|project| altium_project_documents(project).schematics.iter().any(|sheet| Path::new(sheet).canonicalize().is_ok_and(|path| path == listed))) {
            return Some(project);
        }
    }
    Some(opened.to_path_buf())
}

fn with_board(mut imported: Value, board: &Path, schematic: &Path, project: &Path) -> Result<Value, CommandError> {
    let own = altium_project_documents(schematic).board.filter(|named| named.is_file())
        .or_else(|| with_any_case(schematic, "pcbdoc"))
        .is_some_and(|named| named.canonicalize().is_ok_and(|path| board.canonicalize().is_ok_and(|opened| path == opened)));
    if !own || imported["board"].is_null() {
        let placed = super::project_import_board::import_into_project(board, project, None, false)?;
        imported["board"] = placed["board"].clone();
        imported["log"] = json!(strings(&imported["log"]).chain(strings(&placed["log"])).collect::<Vec<_>>());
    }
    Ok(imported)
}

fn finished(mut imported: Value, project: &Path, source: &Path) -> Result<Value, CommandError> {
    let written: Vec<PathBuf> = strings(&imported["schematics"]).map(PathBuf::from).collect();
    let notes = finish(project, source, &written)?;
    imported["log"] = json!(strings(&imported["log"]).filter(|line| !timeless(line).starts_with("Re-linked ")).chain(notes).collect::<Vec<_>>());
    Ok(imported)
}

fn altium_pair(board: &Path, schematic: &Path, project: &Path, sch_id: Option<&str>, confined: bool) -> Result<Value, CommandError> {
    let shown = file_name(schematic);
    let mut left_out = format!("The schematic {shown} was left out: an Altium schematic names other files that can lie anywhere. Level all imports it");
    if !confined {
        match import_project(SchematicFormat::Altium, schematic, project, false, sch_id, UnmappedLayers::Keep) {
            Ok(imported) => return finished(with_board(imported, board, schematic, project)?, project, schematic),
            Err(error) => left_out = format!("The schematic {shown} was left out: {error}"),
        }
    }
    if !project.is_file() {
        create_new_project(project, false, &Environment::from_process()).map_err(refused)?;
    }
    let mut imported = super::project_import_board::import_into_project(board, project, None, false)?;
    imported["log"] = json!(strings(&imported["log"]).chain([left_out]).collect::<Vec<_>>());
    Ok(imported)
}

fn into_stage(source: Source, input: &Path, project: &Path, sch_id: Option<&str>, confined: bool) -> Result<Value, CommandError> {
    let empty = |project: &Path| create_new_project(project, false, &Environment::from_process()).map_err(refused);
    match source {
        Source::Ltspice => {
            empty(project)?;
            super::project_import_sch::import_into_project(SchematicFormat::Ltspice, input, project, sch_id)
        }
        Source::Gerbers => {
            empty(project)?;
            gerbers_into_project(input, project)
        }
        Source::Board => match Some(input).filter(|input| ALTIUM_BOARDS.contains(&extension(input).as_str())).and_then(altium_schematic) {
            Some(schematic) => altium_pair(input, &schematic, project, sch_id, confined),
            None => {
                empty(project)?;
                super::project_import_board::import_into_project(input, project, None, false)
            }
        },
        Source::Project(format) => {
            let sheet = Some(input).filter(|input| !confined && extension(input) == "schdoc");
            let board = sheet.and_then(|sheet| ALTIUM_BOARDS.iter().find_map(|board| with_any_case(sheet, board)));
            let imported = import_project(format, input, project, false, sch_id, UnmappedLayers::Keep)?;
            let imported = match board {
                Some(board) => with_board(imported.clone(), &board, input, project).unwrap_or_else(|error| {
                    let mut kept = imported;
                    let left_out = format!("The board {} was left out: {error}", file_name(&board));
                    kept["log"] = json!(strings(&kept["log"]).chain([left_out]).collect::<Vec<_>>());
                    kept
                }),
                None => imported,
            };
            match format {
                SchematicFormat::Altium => finished(imported, project, input),
                _ => Ok(imported),
            }
        }
    }
}

fn gerbers_into_project(input: &Path, project: &Path) -> Result<Value, CommandError> {
    let circuit = read_circuit(input).map_err(refused)?;
    let board = crate::pcb::parse_board(&board_text(&circuit)).map_err(refused)?;
    let file = project.with_extension("kicad_pcb");
    super::project_import::write_text(&file, &crate::pcb::write_board(&board))?;
    let mut log = vec![format!("Read {} copper layers, {} pads, {} holes and {} nets. A board only: Gerbers carry no schematic", circuit.copper.len(), circuit.pads.len(), circuit.holes.len(), circuit.nets.len())];
    log.extend(circuit.warnings.iter().map(|warning| format!("Warning: {warning}")));
    if !circuit.unknown.is_empty() {
        log.push(format!("Not understood, so left out: {}", circuit.unknown.join(", ")));
    }
    Ok(json!({ "project": project, "board": file, "format": "Gerber and drill files", "log": log }))
}

fn publish(stage: &Path, folder: &Path, overwrite: bool) -> Result<Vec<String>, CommandError> {
    let listed = |error: std::io::Error| CommandError::Refused(format!("Cannot read {}: {error}", stage.display()));
    let entries: Vec<_> = fs::read_dir(stage).map_err(listed)?.flatten().map(|entry| entry.file_name()).collect();
    let taken: Vec<String> = entries
        .iter()
        .filter(|name| {
            let destination = folder.join(name);
            let table = TABLES.iter().any(|table| *name == *table);
            destination.is_symlink() || destination.exists() && !table && !(destination.is_file() && fs::read(&destination).ok() == fs::read(stage.join(name)).ok())
        })
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    if !taken.is_empty() && (!overwrite || taken.iter().any(|name| folder.join(name).is_symlink())) {
        return Err(CommandError::Refused(format!("The import would replace {}. Nothing was written. Pick another name in `to`, or pass overwrite: true", taken.join(", "))));
    }
    let mut written = Vec::new();
    for name in entries {
        merge(&stage.join(&name), &folder.join(&name))?;
        written.push(name.to_string_lossy().into_owned());
    }
    written.sort();
    Ok(written)
}

fn merge(from: &Path, destination: &Path) -> Result<(), CommandError> {
    let cannot = |error: std::io::Error| CommandError::Refused(format!("Cannot write {}: {error}", destination.display()));
    if !from.is_dir() || !destination.exists() && !destination.is_symlink() {
        return fs::rename(from, destination).map_err(cannot);
    }
    if destination.is_symlink() || !destination.is_dir() {
        return Err(CommandError::Refused(format!("{} is in the way of an imported folder", destination.display())));
    }
    for entry in fs::read_dir(from).map_err(cannot)?.flatten() {
        merge(&entry.path(), &destination.join(entry.file_name()))?;
    }
    Ok(())
}

pub fn import_any(input: &Path, to: &Path, sch_id: Option<&str>, overwrite: bool, confined: bool) -> Result<Value, CommandError> {
    if !input.is_file() && !input.is_dir() {
        return Err(CommandError::Refused(format!("{} is not a file or folder", input.display())));
    }
    let absolute;
    let input = if input.is_relative() && matches!(extension(input).as_str(), "schdoc" | "pcbdoc" | "prjpcb") {
        absolute = std::path::absolute(input).map_err(refused)?;
        absolute.as_path()
    } else {
        input
    };
    let matrix = odb::matrix_file(input);
    let input = matrix.as_deref().unwrap_or(input);
    let listing = Some(input).filter(|input| !confined && extension(input) == "schdoc").and_then(altium_design).filter(|found| found != input);
    let mut belongs = listing.as_deref().map(|project| format!("{} belongs to {}, so the whole project was imported", file_name(input), file_name(project)));
    let first = listing.as_deref().unwrap_or(input);
    let source = source_of(first).ok_or_else(|| CommandError::Refused(format!("No importer reads {}. Kelvin imports Eagle, Altium, CADSTAR, PADS, EasyEDA, gEDA, LTspice, Allegro, Fabmaster, P-Cad, SolidWorks PCB, ODB++ and legacy KiCad files, and a folder or zip of Gerbers and drills", first.display())))?;
    let stem = if ["kicad_pro", "kicad_pcb", "kicad_sch"].contains(&extension(to).as_str()) { to.with_extension("") } else { to.to_path_buf() };
    let project = new_project_file(&stem, false);
    let folder = project.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
    let name = project.file_name().ok_or_else(|| CommandError::Refused(format!("{} names no project", to.display())))?.to_owned();
    let cannot = |error: std::io::Error| CommandError::Refused(format!("Cannot write in {}: {error}", folder.display()));
    let made = !folder.exists();
    fs::create_dir_all(&folder).map_err(cannot)?;
    let stage = folder.join(format!("{STAGE}-{}", std::process::id()));
    fs::create_dir(&stage).map_err(cannot)?;
    let done = (|| {
        let staged = |from: &Path| {
            for table in TABLES {
                if folder.join(table).is_file() {
                    fs::copy(folder.join(table), stage.join(table)).map_err(cannot)?;
                }
            }
            into_stage(source, from, &stage.join(&name), sch_id, confined)
        };
        let mut imported = match (staged(first), &listing) {
            (Err(error), Some(project)) => {
                fs::remove_dir_all(&stage).and_then(|()| fs::create_dir(&stage)).map_err(cannot)?;
                belongs = Some(format!("{} belongs to {}, but the project could not be imported: {error}", file_name(input), file_name(project)));
                staged(input)?
            }
            (imported, _) => imported?,
        };
        let files = publish(&stage, &folder, overwrite)?;
        replace_prefix(&mut imported, &stage.to_string_lossy(), &folder.to_string_lossy());
        let mut notes = counted(strings(&imported["log"]).chain(strings(&imported["reports"])).map(|line| plain_note(timeless(&line))));
        notes.extend(belongs);
        if imported["board"].is_null() && !notes.iter().any(|note| note.starts_with("The board ") || note.starts_with("Error loading PCB ")) {
            notes.push("No board was found beside the input; the project has a schematic only".to_owned());
        }
        if imported["schematics"].is_null() && imported["symbol_library"].is_null() && matches!(source, Source::Project(_) | Source::Board) && !folder.join(&name).with_extension("kicad_sch").is_file() && !notes.iter().any(|note| note.starts_with("The schematic ")) {
            notes.push("No schematic was found beside the input; the project has a board only".to_owned());
        }
        Ok(json!({ "project": folder.join(&name), "files": files, "notes": notes }))
    })();
    let _ = fs::remove_dir_all(&stage);
    if made && done.is_err() {
        let _ = fs::remove_dir(&folder);
    }
    done
}
