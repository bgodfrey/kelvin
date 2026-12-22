// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_libraries.cpp (handleGetLibraryStatuses, handleReloadLibrary, handleLoadAllLibraries).

use kelvin_engine::core::Engine;
use kelvin_engine::library::tables::LibraryScopeName;
use kelvin_engine::library::{LibraryKind, LibraryRow};

use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;
use ct::library_command_status::Code;
use ct::{LibraryLoadStatus, LibraryTableScope, LibraryType};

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

fn status_entry(library_type: LibraryType, row: &LibraryRow) -> ct::LibraryStatusEntry {
    let missing = !row.path.exists();
    ct::LibraryStatusEntry {
        entry: Some(ct::LibraryTableEntry {
            nickname: row.nickname.clone(),
            uri: row.uri.clone(),
            r#type: library_type as i32,
            scope: scope_of(row) as i32,
            description: row.description.clone(),
            options: row.options.split('|').filter_map(|option| option.split_once('=')).map(|(key, value)| (key.to_string(), value.to_string())).collect(),
            disabled: row.disabled,
            hidden: row.hidden,
            writable: std::fs::metadata(&row.path).is_ok_and(|meta| !meta.permissions().readonly()),
        }),
        status: if missing { LibraryLoadStatus::LlsError } else { LibraryLoadStatus::LlsLoaded } as i32,
        error_message: missing.then(|| format!("{} does not exist", row.path.display())),
    }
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
