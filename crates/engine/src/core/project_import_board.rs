// Port of the importFile of the board editor (pcbnew/files.cpp) and FOOTPRINT_IMPORT_RECONCILER
// (pcbnew/footprint_import_reconciler.cpp), for the Eagle and the Altium board of an imported project.

use crate::io_error::IoError;
use crate::core::FileArg;
use crate::core::ReadScope;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::import::altium::{circuit_maker, circuit_studio, designer, solidworks};
use crate::import::{cadstar, easyeda, easyedapro, geda_pcb, pads};
use crate::import::common::board::set_layer_name;
use crate::import::common::layer_mapping::LayerMapping;
use crate::import::common::pcbnew_jobs_handler::{LoadError, PLUGINS, saved_footprint};
use crate::import::common::render_cache::fill_footprint_render_caches;
use crate::import::common::string_utils::replace_illegal_file_name_chars;
use crate::import::common::wx_log::WxLog;
use crate::import::eagle::pcb_io_eagle;
use crate::jobs::ImportFormat;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::layer::{PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::{write_board, write_footprint};
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};

use super::project_import::{IMPORT_CACHE_OPTION, kicad_row, project_table, write_text, UnmappedLayers};
use super::project_import_settings::store_loaded_settings;
use super::project_import_sch::SchematicFormat;
use super::args::{ArgDef, ArgKind};
use super::queries::QueryDef;
use super::CommandError;

pub(super) struct BoardResult {
    pub file: PathBuf,
    pub library_dir: Option<PathBuf>,
    pub saved_to_cache: usize,
    pub linked_to_cache: usize,
    pub linked_to_source: usize,
    pub unresolved: usize,
    pub reports: Vec<Value>,
    pub log: Vec<String>,
}

fn report(reports: &mut Vec<Value>, severity: &str, message: String) {
    reports.push(json!({ "severity": severity, "message": message }));
}

fn write_and_register_cache(dir: &Path, cache: &str, definitions: &BTreeMap<String, Footprint>, reports: &mut Vec<Value>) -> Result<Option<PathBuf>, CommandError> {
    let final_dir = dir.join(format!("{cache}.pretty"));
    let temporary = dir.join(format!("{cache}.pretty.tmp"));
    let (table_file, mut table) = project_table(dir, LibraryTableType::Footprint)?;
    let _ = fs::remove_dir_all(&temporary);
    let written = fs::create_dir(&temporary).is_ok()
        && definitions.values().all(|definition| {
            let mut copy = definition.clone();
            copy.fpid = LibId { library: cache.to_string(), item: definition.fpid.item.clone() };
            if let Some(reference) = copy.fields.iter_mut().find(|field| field.id == crate::pcb::text::FieldId::Reference) {
                reference.text.base.text = "REF**".to_string();
            }
            let mut copy = saved_footprint(copy);
            fill_footprint_render_caches(&Board::default(), &mut copy);
            let file = format!("{}.kicad_mod", replace_illegal_file_name_chars(&copy.fpid.item, '_'));
            crate::atomic_file::write_text(&temporary.join(file), &write_footprint(&copy)).is_ok()
        });
    if !written {
        report(reports, "error", format!("Error writing imported footprint cache '{cache}'."));
        let _ = fs::remove_dir_all(&temporary);
        return Ok(None);
    }
    if final_dir.is_dir() {
        if table.row(cache).is_some_and(|row| row.options_map().contains_key("kicad_import_cache")) {
            let _ = fs::remove_dir_all(&final_dir);
        } else {
            report(reports, "error", format!("A library already exists at '{}'; leaving imported footprints unresolved.", final_dir.display()));
            let _ = fs::remove_dir_all(&temporary);
            return Ok(None);
        }
    }
    if fs::rename(&temporary, &final_dir).is_err() {
        report(reports, "error", format!("Could not publish imported footprint cache to '{}'.", final_dir.display()));
        let _ = fs::remove_dir_all(&temporary);
        return Ok(None);
    }
    let row = kicad_row(cache, &format!("{cache}.pretty"), IMPORT_CACHE_OPTION);
    match table.rows.iter_mut().find(|known| known.nickname == cache) {
        Some(known) => *known = row,
        None => table.rows.push(row),
    }
    write_text(&table_file, &table.write())?;
    Ok(Some(final_dir))
}

fn placed_signature(board: &Board, footprint: &Footprint) -> (usize, usize, i64, i64) {
    let bbox = footprint_bbox(board, footprint, false).unwrap_or_default();
    (footprint.pads.len(), footprint.drawings.len(), bbox.width(), bbox.height())
}

fn library_file(dir: &Path, row: &LibraryTableRow) -> PathBuf {
    let uri = row.uri.replace("${KIPRJMOD}", &dir.to_string_lossy());
    PathBuf::from(uri)
}

pub(super) struct SourceLibraries<'a> {
    dir: &'a Path,
    table: LibraryTable,
    enumerated: BTreeMap<String, BTreeSet<String>>,
}

impl<'a> SourceLibraries<'a> {
    pub(super) fn new(dir: &'a Path, table: LibraryTable) -> SourceLibraries<'a> {
        SourceLibraries { dir, table, enumerated: BTreeMap::new() }
    }

    fn footprint_exists(&mut self, nickname: &str, name: &str) -> bool {
        let Some(row) = self.table.row(nickname) else { return false };
        let file = library_file(self.dir, row);
        if row.library_type == "Altium Designer" {
            let names = self.enumerated.entry(nickname.to_string()).or_insert_with(|| designer::footprint_enumerate(&file).unwrap_or_default().into_iter().collect());
            return names.contains(name);
        }
        file.join(format!("{}.kicad_mod", replace_illegal_file_name_chars(name, '_'))).is_file()
    }

    pub(super) fn resolve_source(&mut self, own: &str, source_libs: &[String], name: &str) -> Option<String> {
        let mut candidates: Vec<&str> = Vec::new();
        if !own.is_empty() {
            candidates.push(own);
        }
        candidates.extend(source_libs.iter().map(String::as_str).filter(|nickname| *nickname != own));
        let matches: Vec<&str> = candidates.into_iter().filter(|nickname| self.footprint_exists(nickname, name)).collect();
        (matches.len() == 1).then(|| matches[0].to_string())
    }
}

fn load_board(format: SchematicFormat, input: &Path, project_dir: &Path, project_name: &str, schematics: &[PathBuf], pcb_id: Option<&str>, unmapped: UnmappedLayers, log: &mut WxLog) -> Result<(Board, Vec<Footprint>), IoError> {
    if format == SchematicFormat::Altium {
        let extension = input.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default();
        let board = match extension.as_str() {
            "cspcbdoc" => circuit_studio::load_board_in_project(input, schematics, log, &mut LayerMapping::default()),
            "cmpcbdoc" => circuit_maker::load_board_in_project(input, schematics, log, &mut LayerMapping::default()),
            "swpcbdoc" => solidworks::load_board_in_project(input, schematics, log, &mut LayerMapping::default()),
            _ => designer::load_board_in_project(input, schematics, log, &mut LayerMapping::default()),
        };
        return board.map(|board| (board, Vec::new()));
    }
    match format {
        SchematicFormat::Cadstar => return cadstar::pcb_io::load_board(input, log).map(|board| (board, Vec::new())),
        SchematicFormat::Pads => return pads::pcb_io_pads::load_board(input, log).map(|board| (board, Vec::new())),
        SchematicFormat::Easyeda => return easyeda::pcb::load_board_for_job(input, log).map(|board| (board, Vec::new())),
        SchematicFormat::Easyedapro => return easyedapro::pcb::load_board_with_pcb_id(input, pcb_id, log).map(|board| (board, Vec::new())).map_err(load_error_words),
        SchematicFormat::Geda => return geda_pcb::load_board_file(input, log).map(|board| (board, Vec::new())),
        _ => {}
    }
    let source = project_dir.join(format!("{project_name}.brd"));
    let copied = !source.exists() && fs::copy(input, &source).is_ok();
    let loaded = match unmapped {
        UnmappedLayers::Skip => pcb_io_eagle::load_board_with_templates(if copied { &source } else { input }, log, true),
        UnmappedLayers::Keep => pcb_io_eagle::load_board_keeping_layers(if copied { &source } else { input }, log),
    };
    if copied {
        let _ = fs::remove_file(&source);
    }
    loaded
}

pub(super) fn import_board(format: SchematicFormat, input: &Path, project_file: &Path, project_name: &str, cache: &str, source_libs: &[String], schematics: &[PathBuf], pcb_id: Option<&str>, unmapped: UnmappedLayers) -> Result<BoardResult, CommandError> {
    let dir = project_file.parent().unwrap_or(Path::new(""));
    let mut log = WxLog::default();
    let (mut board, templates) = load_board(format, input, dir, project_name, schematics, pcb_id, unmapped, &mut log).map_err(|error| CommandError::Refused(format!("Error loading PCB '{}'.\n{error}", input.display())))?;

    if format == SchematicFormat::Pads {
        store_loaded_settings(project_file, &mut board)?;
        let file = dir.join(format!("{project_name}.kicad_pcb"));
        write_text(&file, &write_board(&board))?;
        return Ok(BoardResult { file, library_dir: None, saved_to_cache: 0, linked_to_cache: 0, linked_to_source: 0, unresolved: 0, reports: Vec::new(), log: log.lines });
    }

    let by_name: BTreeMap<String, &Footprint> = templates.iter().rev().map(|template| (template.fpid.item.clone(), template)).collect();
    let (_, table) = project_table(dir, LibraryTableType::Footprint)?;
    let mut sources = SourceLibraries::new(dir, table);
    let mut target_by_key: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    let mut cache_names: BTreeSet<String> = BTreeSet::new();
    let mut instances_by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        let name = footprint.fpid.item.clone();
        if name.is_empty() {
            continue;
        }
        instances_by_name.entry(name.clone()).or_default().push(index);
        let key = (footprint.fpid.library.clone(), name.clone());
        if target_by_key.contains_key(&key) {
            continue;
        }
        let source = sources.resolve_source(&footprint.fpid.library, source_libs, &name);
        if source.is_none() {
            cache_names.insert(name);
        }
        target_by_key.insert(key, source);
    }

    let mut reports = Vec::new();
    let mut definitions: BTreeMap<String, Footprint> = BTreeMap::new();
    for name in &cache_names {
        if let Some(template) = by_name.get(name) {
            definitions.insert(name.clone(), (*template).clone());
            continue;
        }
        let instances = &instances_by_name[name];
        let first = placed_signature(&board, &board.footprints[instances[0]]);
        if instances[1..].iter().any(|&index| placed_signature(&board, &board.footprints[index]) != first) {
            report(&mut reports, "warning", format!("Imported footprint '{name}' has conflicting placed definitions; keeping the first."));
        }
        definitions.insert(name.clone(), Footprint::clone(&board.footprints[instances[0]]));
    }
    let library_dir = if definitions.is_empty() { None } else { write_and_register_cache(dir, cache, &definitions, &mut reports)? };

    let (mut linked_to_cache, mut linked_to_source, mut unresolved) = (0, 0, 0);
    for footprint in &mut board.footprints {
        if footprint.fpid.item.is_empty() {
            continue;
        }
        let key = (footprint.fpid.library.clone(), footprint.fpid.item.clone());
        match target_by_key.get(&key).cloned().flatten() {
            Some(source) => {
                footprint.fpid.library = source;
                linked_to_source += 1;
            }
            None if library_dir.is_some() => {
                footprint.fpid.library = cache.to_string();
                linked_to_cache += 1;
            }
            None => unresolved += 1,
        }
    }
    let saved_to_cache = if library_dir.is_some() { definitions.len() } else { 0 };
    store_loaded_settings(project_file, &mut board)?;
    let file = dir.join(format!("{project_name}.kicad_pcb"));
    write_text(&file, &write_board(&board))?;
    Ok(BoardResult { file, library_dir, saved_to_cache, linked_to_cache, linked_to_source, unresolved, reports, log: log.lines })
}

fn load_error_words(error: LoadError) -> IoError {
    match error {
        LoadError::Io(message) => message,
        LoadError::NoBoard => IoError::new("Failed to load board"),
        LoadError::Unhandled(exception) => IoError::new(format!("Unhandled exception class: {}  what: {}", exception.class, exception.what)),
    }
}

fn loading_error(input: &Path, error: LoadError) -> CommandError {
    CommandError::Refused(format!("Error loading PCB '{}'.\n{}", input.display(), load_error_words(error)))
}

pub(super) const IMPORT_LAYERS: QueryDef = QueryDef {
    name: "board.import_layers",
    effects: &[],
    scope: ReadScope::Board,
    title: "Edit Mapping of Imported Layers",
    description: "Lists the layers that the importer of a board file hands to the layer dialog (DIALOG_MAP_LAYERS): for each the name, the KiCad layer that the importer guesses (empty when none), the KiCad layers that the layer may take and whether the layer must be matched. The list is empty for a format that has no layer dialog. Returns the format name and the layers.",
    args: &[ArgDef::new("input", ArgKind::Text, "The board file to import (an absolute path).").file(FileArg::Reads).required()],
    run: |_, args| describe_board_layers(Path::new(args.text("input"))),
};

pub(super) fn describe_board_layers(input: &Path) -> Result<Value, CommandError> {
    let no_loader = || CommandError::Refused(format!("No loader can read the specified file: '{}'.", input.display()));
    if !input.is_file() {
        return Err(no_loader());
    }
    let plugin = PLUGINS.iter().find(|plugin| (plugin.can_read_board)(input)).ok_or_else(no_loader)?;
    let mut mapping = LayerMapping::default();
    if let Some(load) = plugin.load_board_mapped {
        load(input, &mut WxLog::default(), &mut mapping).map_err(|error| loading_error(input, error))?;
    }
    let layer_name = |layer: PcbLayerId| if layer == UNDEFINED_LAYER { String::new() } else { layer.name() };
    let layers: Vec<Value> = mapping
        .described
        .iter()
        .map(|desc| {
            let permitted: Vec<String> = desc.permitted_layers.ui_order().into_iter().map(PcbLayerId::name).collect();
            json!({ "name": desc.name, "auto": layer_name(desc.auto_map_layer), "permitted": permitted, "required": desc.required })
        })
        .collect();
    Ok(json!({ "format": plugin.name, "layers": layers }))
}

pub(super) fn import_into_project(input: &Path, project_file: &Path, chosen: Option<BTreeMap<String, PcbLayerId>>, keep_kicad_layer_names: bool) -> Result<Value, CommandError> {
    let no_loader = || CommandError::Refused(format!("No loader can read the specified file: '{}'.", input.display()));
    if !input.is_file() {
        return Err(no_loader());
    }
    if !project_file.is_file() {
        return Err(CommandError::Refused(format!("The project '{}' does not exist.", project_file.display())));
    }
    let plugin = PLUGINS.iter().find(|plugin| (plugin.can_read_board)(input)).ok_or_else(no_loader)?;
    let mut log = WxLog::default();
    let mut mapping = LayerMapping { chosen, described: Vec::new() };
    let loaded = match plugin.load_board_mapped {
        Some(load) => load(input, &mut log, &mut mapping),
        None if plugin.format == ImportFormat::Eagle => pcb_io_eagle::load_board_with_templates(input, &mut log, true).map(|(board, _)| board).map_err(LoadError::Io),
        None => (plugin.load_board)(input, &mut log),
    };
    let mut board = loaded.map_err(|error| loading_error(input, error))?;
    if keep_kicad_layer_names {
        for layer in board.enabled_layers.seq() {
            set_layer_name(&mut board, layer, "");
        }
    }
    store_loaded_settings(project_file, &mut board)?;
    let file = project_file.with_extension("kicad_pcb");
    write_text(&file, &write_board(&board))?;
    Ok(json!({ "project": project_file, "board": file, "format": plugin.name, "log": log.lines, "log_text": log.lines.join("
") }))
}
