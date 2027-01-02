// Port of KICAD_MANAGER_FRAME::ImportNonKiCadProject (kicad/import_project.cpp) and IMPORT_PROJ_HELPER::ImportFiles,
// AltiumProjectHandler and ImportIndividualFile (kicad/import_proj.cpp) for an Eagle project and an Altium project, with
// the importFile of the schematic editor (eeschema/files-io.cpp) and SCH_FOOTPRINT_FIELD_RECONCILER
// (eeschema/sch_footprint_field_reconciler.cpp).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::import::altium::project_files::altium_project_documents;
use crate::import::common::string_utils::fix_illegal_library_name_chars;
use crate::import::common::wx_log::WxLog;
use crate::import::{easyeda, easyedapro};
use crate::import::pads::common::find_related_pads_files;
use crate::project::create::{create_new_project, new_project_file};
use crate::project::env_vars::Environment;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};

use super::project_import_board::import_board;
use super::project_import_geda::geda_project_handler;
use super::project_import_libs::{add_local_libraries, source_library_nicknames};
use super::project_import_sch::{SchematicFormat, import_schematic, is_altium_project};
use super::{CommandError, refused};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnmappedLayers {
    Skip,
    Keep,
}

pub(super) const IMPORT_CACHE_OPTION: &str = "kicad_import_cache=1";

pub(super) fn write_text(path: &Path, text: &str) -> Result<(), CommandError> {
    crate::atomic_file::write_text(path, text).map_err(|_| CommandError::Refused(format!("Cannot write file '{}'.", path.display())))
}

pub(super) fn write(path: &Path, text: &str) -> Result<(), CommandError> {
    fs::write(path, text).map_err(|_| CommandError::Refused(format!("Cannot write file '{}'.", path.display())))
}

pub(super) fn cache_nickname(project_name: &str) -> String {
    fix_illegal_library_name_chars(&format!("{project_name}-import-fps"))
}

pub(super) fn project_table(dir: &Path, kind: LibraryTableType) -> Result<(PathBuf, LibraryTable), CommandError> {
    let file = dir.join(if kind == LibraryTableType::Symbol { "sym-lib-table" } else { "fp-lib-table" });
    let table = if file.is_file() {
        LibraryTable::read(&file, kind).map_err(|error| CommandError::Refused(format!("Cannot read {}: {error}", file.file_name().unwrap_or_default().to_string_lossy())))?
    } else {
        LibraryTable { table_type: kind, version: None, rows: Vec::new() }
    };
    Ok((file, table))
}

pub(super) fn kicad_row(nickname: &str, file_name: &str, options: &str) -> LibraryTableRow {
    LibraryTableRow {
        nickname: nickname.to_string(),
        library_type: "KiCad".to_string(),
        uri: format!("${{KIPRJMOD}}/{file_name}"),
        options: options.to_string(),
        ..LibraryTableRow::default()
    }
}

fn source_files(format: SchematicFormat, input: &Path) -> Result<(Option<PathBuf>, Option<PathBuf>, BTreeMap<String, String>), CommandError> {
    let existing = |path: PathBuf| path.is_file().then_some(path);
    let mut properties = BTreeMap::new();
    let (schematic, board, kind) = match format {
        SchematicFormat::Eagle => (existing(input.with_extension("sch")), existing(input.with_extension("brd")), ".sch or .brd"),
        SchematicFormat::Cadstar => (existing(input.with_extension("csa")), existing(input.with_extension("cpa")), ".csa or .cpa"),
        SchematicFormat::Pads => {
            let related = find_related_pads_files(input);
            (related.schematic_file, related.pcb_file, "PADS Logic schematic or PADS PCB")
        }
        SchematicFormat::Easyeda => (
            existing(input.to_path_buf()).filter(|file| easyeda::sch::can_read_schematic_file(file)),
            existing(input.to_path_buf()).filter(|file| easyeda::pcb::can_read_board(file)),
            "EasyEDA schematic or board",
        ),
        SchematicFormat::Altium if is_altium_project(input) => {
            let documents = altium_project_documents(input);
            let has_sheet = documents.schematics.iter().any(|sheet| Path::new(sheet).is_file());
            let mut board = documents.board.and_then(existing);
            if !has_sheet && board.is_none() {
                board = super::import_any::with_any_case(input, "pcbdoc").and_then(existing);
            }
            (has_sheet.then(|| input.to_path_buf()), board, ".PrjPcb")
        }
        SchematicFormat::Altium => (existing(input.to_path_buf()), None, ".SchDoc"),
        SchematicFormat::Easyedapro => {
            let readable = easyedapro::pcb::can_read_board(input);
            (existing(input.to_path_buf()).filter(|_| readable), existing(input.to_path_buf()).filter(|_| readable), "EasyEDA Pro schematic or board")
        }
        SchematicFormat::Geda if input.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("prj")) => {
            let project = geda_project_handler(input)?;
            properties = project.properties;
            (project.schematic, project.board, "gEDA project (.prj) with a schematic or board")
        }
        SchematicFormat::Geda => {
            let board_only = input.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pcb"));
            let board = if board_only { input.to_path_buf() } else { input.with_extension("pcb") };
            (existing(input.to_path_buf()).filter(|_| !board_only), existing(board), "gEDA schematic or board")
        }
        SchematicFormat::Ltspice => (existing(input.to_path_buf()), None, "LTspice schematic"),
    };
    if schematic.is_none() && board.is_none() {
        return Err(CommandError::Refused(format!("'{}' has no {kind} file of its name.", input.display())));
    }
    Ok((schematic, board, properties))
}

fn zip_archive_input(input: &Path) -> bool {
    input.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

fn extract_zip_project(input: &Path) -> Result<(PathBuf, PathBuf), CommandError> {
    let bytes = fs::read(input).map_err(|_| CommandError::Refused(format!("Cannot read file '{}'.", input.display())))?;
    let entries = crate::project::zip::entries(&bytes)
        .map_err(|error| CommandError::Refused(format!("Cannot read ZIP archive '{}': {error}.", input.display())))?;
    const MAX_ENTRIES: usize = 4096;
    const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
    const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
    let total = entries.iter().map(|entry| entry.size).sum::<u64>();
    if entries.len() > MAX_ENTRIES || total > MAX_TOTAL_BYTES || entries.iter().any(|entry| entry.size > MAX_ENTRY_BYTES) {
        return Err(CommandError::Refused(format!(
            "Refusing to extract '{}': {} entries and {total} bytes is past what a project archive may hold.",
            input.display(),
            entries.len()
        )));
    }
    let destination = std::env::temp_dir().join(format!("kelvin-lceda-{}", crate::kiid::Kiid::random()));
    let mut project = None;
    for entry in &entries {
        let Some(parts) = crate::project::pcm::split_archive_entry_name(&entry.name) else {
            let _ = fs::remove_dir_all(&destination);
            return Err(CommandError::Refused(format!(
                "Refusing to extract file '{}': the archive entry points outside of the destination directory.",
                entry.name
            )));
        };
        let mut target = destination.clone();
        target.extend(&parts);
        if entry.is_dir() {
            let _ = fs::create_dir_all(&target);
            continue;
        }
        let folder = target.parent().unwrap_or(&destination).to_path_buf();
        let _ = fs::create_dir_all(&folder);
        let data = match crate::project::zip::read(&bytes, entry) {
            Ok(data) => data,
            Err(error) => {
                let _ = fs::remove_dir_all(&destination);
                return Err(CommandError::Refused(format!("Cannot read ZIP entry '{}': {error}.", entry.name)));
            }
        };
        if fs::write(&target, data).is_err() {
            let _ = fs::remove_dir_all(&destination);
            return Err(CommandError::Refused(format!("Cannot extract file '{}'.", entry.name)));
        }
        if project.is_none() && target.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("prjpcb")) {
            project = Some(target);
        }
    }
    match project {
        Some(project) => Ok((destination, project)),
        None => {
            let _ = fs::remove_dir_all(&destination);
            Err(CommandError::Refused(format!("The archive '{}' has no Altium project file (.PrjPcb).", input.display())))
        }
    }
}

pub(super) fn import_project(format: SchematicFormat, input: &Path, path: &Path, create_folder: bool, sch_id: Option<&str>, unmapped: UnmappedLayers) -> Result<Value, CommandError> {
    if format == SchematicFormat::Altium && zip_archive_input(input) {
        let (root, project) = extract_zip_project(input)?;
        let result = import_project_files(format, &project, path, create_folder, sch_id, unmapped, Some(&root));
        let _ = fs::remove_dir_all(&root);
        result
    } else {
        import_project_files(format, input, path, create_folder, sch_id, unmapped, None)
    }
}

fn import_project_files(format: SchematicFormat, input: &Path, path: &Path, create_folder: bool, sch_id: Option<&str>, unmapped: UnmappedLayers, archive: Option<&Path>) -> Result<Value, CommandError> {
    let (schematic_input, board_input, properties) = source_files(format, input)?;
    let project_file = new_project_file(path, create_folder);
    let project_dir = project_file.parent().unwrap_or(Path::new(""));
    let project_name = project_file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    create_new_project(&project_file, false, &Environment::from_process()).map_err(refused)?;
    let cache = cache_nickname(&project_name);

    let mut log = WxLog::default();
    let mut source_libs: Vec<String> = Vec::new();
    let mut schematics: Vec<PathBuf> = Vec::new();
    let altium_project = format == SchematicFormat::Altium && is_altium_project(input);
    if altium_project {
        let documents = altium_project_documents(input);
        let source_dir = input.parent().unwrap_or(Path::new(""));
        add_local_libraries(LibraryTableType::Symbol, &documents.schematic_libraries, source_dir, project_dir, archive, &mut log)?;
        let renamed = add_local_libraries(LibraryTableType::Footprint, &documents.footprint_libraries, source_dir, project_dir, archive, &mut log)?;
        source_libs = source_library_nicknames(&documents.footprint_libraries);
        source_libs.extend(renamed);
        source_libs.dedup();
        schematics = documents.schematics.iter().map(PathBuf::from).filter(|file| file.is_file()).collect();
    }
    let relink_cache = if format == SchematicFormat::Eagle || altium_project { cache.as_str() } else { "" };

    let library_notes = if schematic_input.is_none() { std::mem::take(&mut log.lines) } else { Vec::new() };
    let schematic = schematic_input.map(|file| import_schematic(format, &file, &project_file, &project_name, relink_cache, &source_libs, sch_id, &properties, log)).transpose()?;
    let pcb_id = if format == SchematicFormat::Easyedapro { Some(easyedapro::pcb::pcb_of_schematic(input, sch_id).map_err(|error| CommandError::Refused(error.into()))?) } else { None };
    let mut board_failure = None;
    let board = match board_input.map(|file| import_board(format, &file, &project_file, &project_name, &cache, &source_libs, &schematics, pcb_id.as_deref(), unmapped)).transpose() {
        Ok(board) => board,
        Err(error) if schematic.is_some() => {
            board_failure = Some(error.to_string());
            None
        }
        Err(error) => return Err(error),
    };

    let mut log = library_notes;
    log.extend(schematic.iter().flat_map(|result| result.log.clone()));
    log.extend(board.iter().flat_map(|result| result.log.clone()));
    log.extend(board_failure);
    Ok(json!({
        "project": project_file,
        "footprint_cache": cache,
        "source_footprint_libraries": source_libs,
        "schematics": schematic.as_ref().map(|result| result.files.clone()),
        "symbol_library": schematic.as_ref().and_then(|result| result.library_file.clone()),
        "footprint_assignments_relinked": schematic.as_ref().map(|result| result.relinked),
        "footprint_assignments_kept_on_source": schematic.as_ref().map(|result| result.kept_source),
        "board": board.as_ref().map(|result| result.file.clone()),
        "footprint_library": board.as_ref().and_then(|result| result.library_dir.clone()),
        "footprints_saved_to_cache": board.as_ref().map(|result| result.saved_to_cache),
        "footprints_linked_to_cache": board.as_ref().map(|result| result.linked_to_cache),
        "footprints_linked_to_source": board.as_ref().map(|result| result.linked_to_source),
        "footprints_unresolved": board.as_ref().map(|result| result.unresolved),
        "reports": board.as_ref().map(|result| result.reports.clone()).unwrap_or_default(),
        "log_text": log.join("
"),
        "log": log,
    }))
}
