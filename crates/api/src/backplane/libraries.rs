// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_libraries.cpp (handleGetLibraryStatuses, handleReloadLibrary, handleLoadAllLibraries,
// handleGetLibraryTable, handleAddLibraryTableEntry, handleGetLibraryItems, handleGetItemsFromLibrary), with packLibraryItem of
// eeschema/api/api_handler_sch_libraries.cpp and pcbnew/api/api_handler_fp_libraries.cpp.

use std::fs;
use std::path::Path;

use kelvin_engine::core::{Engine, VIEW_ONLY};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::library::tables::LibraryScopeName;
use kelvin_engine::library::{LibraryKind, LibraryRow};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::project::library_table::{format_options, parse_options, LibraryTable, LibraryTableRow, LibraryTableType};
use kelvin_engine::sch::write_symbol_lib;
use kelvin_engine::sch::lib_symbol::SymbolLib;
use kelvin_engine::{atomic_file, same_file_on_disk};
use prost_types::Any;

use crate::board::{pack_definition, BoardCtx};

use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::sch::library_symbol;
use crate::server::{bad_request, unhandled};
use crate::utils::pack_any;
use ct::library_command_status::Code;
use ct::{LibraryLoadStatus, LibraryTableScope, LibraryType};

const NATIVE: &str = "KiCad";

fn answer(code: Code, message: Option<String>) -> ct::LibraryCommandStatus {
    ct::LibraryCommandStatus { code: code as i32, error_message: message }
}

fn kind_of(library_type: LibraryType) -> Option<LibraryKind> {
    match library_type {
        LibraryType::LtSymbol => Some(LibraryKind::Symbol),
        LibraryType::LtFootprint => Some(LibraryKind::Footprint),
        _ => None,
    }
}

fn scope_of(row: &LibraryRow) -> LibraryTableScope {
    match row.scope {
        LibraryScopeName::Global => LibraryTableScope::LtsGlobal,
        LibraryScopeName::Project => LibraryTableScope::LtsProject,
    }
}

fn table_entry(library_type: LibraryType, row: &LibraryRow) -> ct::LibraryTableEntry {
    ct::LibraryTableEntry {
        nickname: row.nickname.clone(),
        uri: row.uri.clone(),
        r#type: library_type as i32,
        scope: scope_of(row) as i32,
        description: row.description.clone(),
        options: parse_options(&row.options).into_iter().collect(),
        disabled: row.disabled,
        hidden: row.hidden,
        writable: !row.disabled && atomic_file::is_writable(&row.path),
        plugin_type: row.library_type.clone(),
    }
}

fn status_entry(library_type: LibraryType, row: &LibraryRow) -> ct::LibraryStatusEntry {
    let missing = !row.path.exists();
    ct::LibraryStatusEntry {
        entry: Some(table_entry(library_type, row)),
        status: if missing { LibraryLoadStatus::LlsError } else { LibraryLoadStatus::LlsLoaded } as i32,
        error_message: missing.then(|| format!("{} does not exist", row.path.display())),
    }
}

fn table_kind(library_type: LibraryType) -> Result<LibraryKind, ApiResponseStatus> {
    match library_type {
        LibraryType::LtUnknown => Err(bad_request("a valid library type is required")),
        known => kind_of(known).ok_or_else(unhandled),
    }
}

fn table_type(kind: LibraryKind) -> LibraryTableType {
    match kind {
        LibraryKind::Symbol => LibraryTableType::Symbol,
        LibraryKind::Footprint => LibraryTableType::Footprint,
    }
}

fn read_table(path: &Path, kind: LibraryKind) -> Result<LibraryTable, String> {
    if !path.exists() {
        return Ok(LibraryTable { table_type: table_type(kind), version: None, rows: Vec::new() });
    }
    LibraryTable::read(path, table_type(kind)).map_err(|error| error.to_string())
}

pub(super) fn table(engine: &mut Engine, request: &cmd::GetLibraryTable) -> Result<cmd::LibraryTableResponse, ApiResponseStatus> {
    let kind = table_kind(request.r#type())?;
    let scope = request.scope();
    if scope == LibraryTableScope::LtsUnknown {
        return Err(bad_request("unknown library table scope"));
    }
    engine.reload_library_tables();
    let libraries = engine.libraries();
    let one = |name: LibraryScopeName, missing: &str| match libraries.table_path(kind, name) {
        Some(path) => {
            let error = read_table(&path, kind).err();
            ct::LibraryTable { path: path.to_string_lossy().into_owned(), scope: scope as i32, valid: error.is_none(), error_message: error }
        }
        None => ct::LibraryTable { path: String::new(), scope: scope as i32, valid: false, error_message: Some(missing.to_string()) },
    };
    let table = match scope {
        LibraryTableScope::LtsProject => one(LibraryScopeName::Project, "no project is currently loaded"),
        LibraryTableScope::LtsGlobal => one(LibraryScopeName::Global, "global library table is not available"),
        _ => ct::LibraryTable { path: String::new(), scope: scope as i32, valid: true, error_message: None },
    };
    let rows = libraries.rows(kind).iter().filter(|row| scope == LibraryTableScope::LtsBoth || scope == scope_of(row)).map(|row| {
        let mut entry = table_entry(request.r#type(), row);
        if request.substituted {
            entry.uri = row.path.to_string_lossy().into_owned();
        }
        entry
    });
    Ok(cmd::LibraryTableResponse { table: Some(table), rows: rows.collect() })
}

fn project_uri(uri: &str) -> String {
    if uri.contains("${") || Path::new(uri).is_absolute() {
        return uri.to_string();
    }
    format!("${{KIPRJMOD}}/{}", uri.trim_start_matches("./"))
}

fn create_library(kind: LibraryKind, path: &Path, disabled: bool) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    match kind {
        LibraryKind::Footprint if path.extension().is_none_or(|extension| extension.eq_ignore_ascii_case("pretty")) => {
            fs::create_dir_all(path).map_err(|_| format!("Failed to create footprint library directory '{}'", path.display()))
        }
        LibraryKind::Footprint => Ok(()),
        LibraryKind::Symbol => {
            let folder = path.parent().unwrap_or(Path::new(""));
            fs::create_dir_all(folder).map_err(|_| format!("Failed to create directory '{}'", folder.display()))?;
            if disabled {
                return Ok(());
            }
            atomic_file::write(path, write_symbol_lib(&SymbolLib::default()).as_bytes()).map_err(|error| error.to_string())
        }
    }
}

pub(super) fn add_entry(engine: &mut Engine, request: &cmd::AddLibraryTableEntry) -> Result<ct::LibraryCommandStatus, ApiResponseStatus> {
    let entry = request.entry.as_ref().ok_or_else(|| bad_request("entry is required for AddLibraryTableEntry"))?;
    if entry.nickname.is_empty() {
        return Err(bad_request("library nickname is required"));
    }
    if entry.uri.is_empty() {
        return Err(bad_request("library URI is required"));
    }
    let kind = table_kind(entry.r#type())?;
    let scope = if request.scope() == LibraryTableScope::LtsUnknown { entry.scope() } else { request.scope() };
    let (scope, missing) = match scope {
        LibraryTableScope::LtsGlobal => (LibraryScopeName::Global, "Global library table is not available"),
        LibraryTableScope::LtsProject => (LibraryScopeName::Project, "No project is currently loaded"),
        _ => return Err(bad_request("LTS_BOTH is invalid for AddLibraryTableEntry; choose one table")),
    };
    let Some(path) = engine.libraries().table_path(kind, scope) else {
        return Ok(answer(Code::LcsNotFound, Some(missing.to_string())));
    };
    if scope == LibraryScopeName::Project && engine.view_only() {
        return Ok(answer(Code::LcsReadOnly, Some(VIEW_ONLY.to_string())));
    }
    if path.exists() && !atomic_file::is_writable(&path) {
        return Ok(answer(Code::LcsReadOnly, Some(format!("Library table '{}' is read-only", path.display()))));
    }
    let mut table = match read_table(&path, kind) {
        Ok(table) => table,
        Err(error) => return Ok(answer(Code::LcsError, Some(error))),
    };
    if table.row(&entry.nickname).is_some() {
        return Ok(answer(Code::LcsAlreadyExists, Some(format!("Library '{}' already exists in table", entry.nickname))));
    }
    let row = LibraryTableRow {
        nickname: entry.nickname.clone(),
        library_type: if entry.plugin_type.is_empty() { NATIVE.to_string() } else { entry.plugin_type.clone() },
        uri: if scope == LibraryScopeName::Project { project_uri(&entry.uri) } else { entry.uri.clone() },
        options: format_options(&entry.options.clone().into_iter().collect()),
        description: entry.description.clone(),
        disabled: entry.disabled,
        hidden: entry.hidden,
    };
    let native = row.library_type == NATIVE;
    let library = row.resolved_uri(&engine.libraries().environment, path.parent().unwrap_or(Path::new("")));
    table.rows.push(row);
    let made = if native { create_library(kind, &library, entry.disabled) } else { Ok(()) };
    let written = made.and_then(|()| atomic_file::write(&path, table.write().as_bytes()).map_err(|error| error.to_string()));
    if let Err(error) = written {
        return Ok(answer(Code::LcsError, Some(error)));
    }
    engine.reload_library_tables();
    Ok(answer(Code::LcsOk, None))
}

pub(super) fn items(engine: &Engine, request: &cmd::GetLibraryItems) -> Result<cmd::LibraryItemsResponse, ApiResponseStatus> {
    let kind = kind_of(request.r#type()).ok_or_else(unhandled)?;
    let libraries = engine.libraries();
    let nicknames: Vec<&String> = if request.nickname.is_empty() { libraries.rows(kind).iter().map(|row| &row.nickname).collect() } else { request.nickname.iter().collect() };
    let mut items = Vec::new();
    for nickname in nicknames {
        let mut names: Vec<String> = match kind {
            LibraryKind::Symbol => libraries.symbol_library(nickname).map(|library| library.infos.iter().map(|info| info.name.clone()).collect()),
            LibraryKind::Footprint => libraries.footprint_library(nickname).map(|library| library.infos.iter().map(|info| info.name.clone()).collect()),
        }
        .unwrap_or_default();
        names.sort();
        items.extend(names.into_iter().map(|entry_name| ct::LibraryIdentifier { library_nickname: nickname.clone(), entry_name }));
    }
    Ok(cmd::LibraryItemsResponse { items })
}

fn pack_item(engine: &Engine, kind: LibraryKind, id: &ct::LibraryIdentifier) -> Option<Any> {
    let libraries = engine.libraries();
    match kind {
        LibraryKind::Symbol => {
            let library = libraries.symbol_library(&id.library_nickname).ok()?;
            let parent = &library.symbol(&id.entry_name).ok()?.parent_name;
            Some(library_symbol(&library.flattened(&id.entry_name).ok()?, parent))
        }
        LibraryKind::Footprint => {
            let footprint = libraries.footprint_library(&id.library_nickname).ok()?.footprint(&id.entry_name).ok()?;
            Some(pack_any(&pack_definition(&BoardCtx::new(&Board::default(), Kiid::NIL), &footprint)))
        }
    }
}

pub(super) fn get_items(engine: &Engine, request: &cmd::GetItemsFromLibrary) -> Result<cmd::GetItemsResponse, ApiResponseStatus> {
    let kind = kind_of(request.r#type()).ok_or_else(unhandled)?;
    let path = request.document.as_ref().and_then(|document| document.project.as_ref()).map_or("", |project| project.path.as_str());
    let folder = engine.project.as_ref().and_then(|project| project.path.parent());
    if !path.is_empty() && !folder.is_some_and(|folder| same_file_on_disk(folder, Path::new(path))) {
        return Err(bad_request("the requested project is not open"));
    }
    if request.item_ids.is_empty() {
        return Err(bad_request("specify at least one lib_id to retrieve"));
    }
    let mut ids: Vec<&ct::LibraryIdentifier> = request.item_ids.iter().collect();
    ids.sort_by(|a, b| a.library_nickname.cmp(&b.library_nickname));
    let items: Vec<Any> = ids.into_iter().filter_map(|id| pack_item(engine, kind, id)).collect();
    if items.is_empty() {
        return Err(bad_request("none of the requested items were found"));
    }
    Ok(cmd::GetItemsResponse { header: Some(ct::ItemHeader { document: request.document.clone(), ..Default::default() }), items, status: ct::ItemRequestStatus::IrsOk as i32 })
}

pub(super) fn statuses(engine: &Engine, request: &cmd::GetLibraryStatuses) -> Result<cmd::LibraryStatusResponse, ApiResponseStatus> {
    if request.scope() == LibraryTableScope::LtsUnknown {
        return Err(bad_request("unknown library table scope"));
    }
    if let Some(unknown) = request.types.iter().find(|value| matches!(LibraryType::try_from(**value), Err(_) | Ok(LibraryType::LtUnknown))) {
        return Err(bad_request(format!("invalid library table type {unknown}")));
    }
    let types: Vec<LibraryType> = if request.types.is_empty() { vec![LibraryType::LtSymbol, LibraryType::LtFootprint] } else { request.types().collect() };
    let mut libraries = Vec::new();
    for library_type in types {
        let Some(kind) = kind_of(library_type) else { continue };
        let rows = engine.libraries().rows(kind).iter().filter(|row| !row.disabled && (request.scope() == LibraryTableScope::LtsBoth || request.scope() == scope_of(row)));
        libraries.extend(rows.map(|row| status_entry(library_type, row)));
    }
    Ok(cmd::LibraryStatusResponse { libraries })
}

pub(super) fn reload(engine: &mut Engine, request: &cmd::ReloadLibrary) -> Result<ct::LibraryCommandStatus, ApiResponseStatus> {
    if request.r#type() == LibraryType::LtUnknown {
        return Err(bad_request("a valid library type is required"));
    }
    let scope = request.scope();
    if matches!(scope, LibraryTableScope::LtsBoth | LibraryTableScope::LtsUnknown) {
        return Err(bad_request("LTS_BOTH is invalid for ReloadLibrary; choose one table"));
    }
    engine.reload_library_tables();
    let rows: Vec<&LibraryRow> = kind_of(request.r#type()).map(|kind| engine.libraries().rows(kind).iter().filter(|row| scope_of(row) == scope).collect()).unwrap_or_default();
    for nickname in &request.nickname {
        match rows.iter().find(|row| row.nickname == *nickname) {
            None => return Ok(answer(Code::LcsNotFound, Some(format!("Library '{nickname}' not found")))),
            Some(row) if row.disabled => return Ok(answer(Code::LcsNotFound, Some(format!("Library '{nickname}' not enabled")))),
            Some(_) => {}
        }
    }
    let nicknames: Vec<String> = if request.nickname.is_empty() { rows.iter().filter(|row| !row.disabled).map(|row| row.nickname.clone()).collect() } else { request.nickname.clone() };
    if nicknames.is_empty() {
        return Ok(answer(Code::LcsNotFound, Some("No libraries found to reload".to_string())));
    }
    engine.forget_libraries(&nicknames);
    Ok(answer(Code::LcsOk, None))
}

pub(super) fn load_all(request: &cmd::LoadAllLibraries) -> Result<ct::LibraryCommandStatus, ApiResponseStatus> {
    match request.r#type.iter().find(|value| matches!(LibraryType::try_from(**value), Err(_) | Ok(LibraryType::LtUnknown))) {
        Some(unknown) => Err(bad_request(format!("invalid library type {unknown}"))),
        None => Ok(answer(Code::LcsOk, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::pic_programmer_copy;

    fn entry(library_type: LibraryType, nickname: &str, uri: &str) -> cmd::AddLibraryTableEntry {
        let entry = ct::LibraryTableEntry { nickname: nickname.to_string(), uri: uri.to_string(), r#type: library_type as i32, ..Default::default() };
        cmd::AddLibraryTableEntry { entry: Some(entry), scope: LibraryTableScope::LtsProject as i32 }
    }

    #[test]
    fn an_added_library_is_made_listed_and_not_added_twice() {
        let directory = pic_programmer_copy("library-add");
        let mut engine = Engine::open(&directory.join("pic_programmer.kicad_pcb")).unwrap();
        for (library_type, uri, made) in [(LibraryType::LtFootprint, "./sub/new.pretty", "sub/new.pretty"), (LibraryType::LtSymbol, "sym/new.kicad_sym", "sym/new.kicad_sym")] {
            let request = entry(library_type, "new", uri);
            assert_eq!(add_entry(&mut engine, &request).unwrap().code(), Code::LcsOk);
            assert!(directory.join(made).exists());
            assert_eq!(add_entry(&mut engine, &request).unwrap().code(), Code::LcsAlreadyExists);
            let listed = table(&mut engine, &cmd::GetLibraryTable { r#type: library_type as i32, scope: LibraryTableScope::LtsProject as i32, substituted: false }).unwrap();
            let row = listed.rows.iter().find(|row| row.nickname == "new").expect("the new row");
            assert_eq!((row.uri.as_str(), row.writable), (format!("${{KIPRJMOD}}/{made}").as_str(), true));
            assert!(items(&engine, &cmd::GetLibraryItems { r#type: library_type as i32, nickname: vec!["new".to_string()] }).unwrap().items.is_empty());
        }
    }

    #[test]
    fn a_library_of_another_format_keeps_its_type_and_no_file_is_made_for_it() {
        let directory = pic_programmer_copy("library-other");
        let mut engine = Engine::open(&directory.join("pic_programmer.kicad_pcb")).unwrap();
        let mut request = entry(LibraryType::LtFootprint, "vendor", "vendor/parts");
        request.entry.as_mut().unwrap().plugin_type = "Altium Designer".to_string();
        assert_eq!(add_entry(&mut engine, &request).unwrap().code(), Code::LcsOk);
        assert!(!directory.join("vendor").exists());
        assert!(fs::read_to_string(directory.join("fp-lib-table")).unwrap().contains("(type \"Altium Designer\")"));
    }

    #[test]
    fn a_table_that_cannot_be_read_is_reported_and_not_written_over() {
        let directory = pic_programmer_copy("library-broken");
        let file = directory.join("fp-lib-table");
        fs::write(&file, "(fp_lib_table (lib (name \"a\"").unwrap();
        let mut engine = Engine::open(&directory.join("pic_programmer.kicad_pcb")).unwrap();
        assert_eq!(add_entry(&mut engine, &entry(LibraryType::LtFootprint, "new", "new.pretty")).unwrap().code(), Code::LcsError);
        assert_eq!(fs::read_to_string(&file).unwrap(), "(fp_lib_table (lib (name \"a\"");
        assert!(!directory.join("new.pretty").exists());
        let listed = table(&mut engine, &cmd::GetLibraryTable { r#type: LibraryType::LtFootprint as i32, scope: LibraryTableScope::LtsProject as i32, substituted: false }).unwrap();
        assert!(!listed.table.unwrap().valid);
    }
}
