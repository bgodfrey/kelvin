// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleSaveCopyOfDocument, handleRevertDocument, handleRefillZones,
// handleSaveDocumentToString, handleParseAndCreateItemsFromString, handleInjectDrcError) with PCB_EDIT_FRAME::SavePcbCopy of pcbnew/files.cpp,
// SETTINGS_MANAGER::SaveProjectCopy of common/settings/settings_manager.cpp and CLIPBOARD_IO::SaveBoard of pcbnew/kicad_clipboard.cpp.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use kelvin_engine::backplane;
use kelvin_engine::core::{apply_loaded_net_settings, Call, Engine};
use kelvin_engine::richio::write_text;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::{write_board, write_board_for_clipboard};
use kelvin_engine::project::local_settings::LocalSettings;
use kelvin_engine::project::project_file::ProjectFile;

use super::info::{save_board, validate_document};
use super::{board, PcbHandler};
use crate::backplane::unsaved;
use crate::editor::apply_as;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiResponseStatus, ApiStatusCode};
use crate::utils::{kiid_or_random, unpack_vector2};
use crate::server::{bad_request, status, unhandled};

fn base_directory(engine: &Engine) -> PathBuf {
    match &engine.project {
        Some(project) => project.path.parent().map(Path::to_path_buf).unwrap_or_default(),
        None => board(engine).ok().and_then(|(path, _)| path.parent().map(Path::to_path_buf)).unwrap_or_default(),
    }
}

fn directory_is_writable(directory: &Path) -> bool {
    fs::metadata(directory).is_ok_and(|meta| meta.is_dir() && !meta.permissions().readonly())
}

fn file_is_writable(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|meta| !meta.permissions().readonly())
}

pub(super) fn project_texts(engine: &Engine, name: &str, visible_layers: Option<(&str, bool)>, visible_items: Option<&BTreeSet<i32>>, default_project: bool, design_overrides: &serde_json::Value) -> Option<(String, String)> {
    let project = engine.project.as_ref();
    if project.is_none() && !default_project {
        return None;
    }
    let (mut file, source_stem) = match project {
        Some(project) => (project.file.clone(), project.path.file_stem()),
        None => (ProjectFile::parse("{}").ok()?, board(engine).ok()?.0.file_stem()),
    };
    file.set("meta.filename", serde_json::json!(format!("{name}.kicad_pro")));
    if project.is_none() {
        file.set("board.design_settings.defaults.pads", serde_json::json!({ "width": 1.27, "height": 1.27, "drill": 0.8 }));
    }
    if let Some(overrides) = design_overrides.as_object() {
        for (path, value) in overrides {
            file.set(path, value.clone());
        }
    }
    let Some((_, board)) = board(engine).ok() else { return None };
    let legacy = &board.legacy;
    if !legacy.net_classes.is_empty() {
        apply_loaded_net_settings(&mut file, NetSettings::load(None, legacy).loaded(), -1);
    }
    file.complete_for_save(&source_stem.map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default());
    if project.is_none() {
        file.set("meta.version", serde_json::json!(3));
        file.set("schematic.top_level_sheets", serde_json::json!([]));
    }
    let existing_local = project.and_then(|project| project.local_settings.as_ref());
    let mut local = existing_local.cloned().unwrap_or_else(|| LocalSettings::new_default(""));
    if let Some((layers, forced)) = visible_layers
        && !layers.is_empty()
        && (forced || existing_local.is_none_or(|existing| existing.get("board.visible_layers").is_none()))
    {
        local.set("board.visible_layers", serde_json::json!(layers));
    }
    if let Some(items) = visible_items {
        local.set_legacy_view(None, Some(items));
    }
    local.apply_defaults();
    local.set("meta.filename", serde_json::json!(format!("{name}.kicad_prl")));
    Some((file.write(), local.write()))
}

fn write_copy(engine: &Engine, destination: &Path, include_project: bool) -> std::io::Result<()> {
    let (source, board) = board(engine).map_err(|_| std::io::Error::new(std::io::ErrorKind::NotFound, "the board is not open"))?;
    write_text(destination, write_board(board).as_bytes())?;
    let project_file = destination.with_extension("kicad_pro");
    if include_project
        && !project_file.exists()
        && let Some(source_project) = engine.project.as_ref()
        && let Some((project, _)) = project_texts(engine, &source_project.path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default(), None, None, false, &serde_json::Value::Null)
    {
        fs::write(&project_file, project)?;
    }
    let rules = source.with_extension("kicad_dru");
    let copied_rules = destination.with_extension("kicad_dru");
    if include_project && rules.exists() && !copied_rules.exists() {
        fs::copy(&rules, &copied_rules)?;
    }
    Ok(())
}

impl PcbHandler {
    pub(super) fn handle_save_copy_of_document(&self, engine: &mut Engine, request: &cmd::SaveCopyOfDocument) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let given = PathBuf::from(&request.path);
        let destination = if given.is_absolute() { given } else { base_directory(engine).join(given) };
        let shown = destination.display().to_string();
        let writable_directory = destination.parent().is_some_and(directory_is_writable);
        if request.path.is_empty() || !writable_directory {
            return Err(bad_request(format!("save path '{shown}' could not be opened")));
        }
        let overwrite = request.options.as_ref().is_some_and(|options| options.overwrite);
        if destination.is_file() && (!file_is_writable(&destination) || !overwrite) {
            return Err(bad_request(format!("save path '{shown}' exists and cannot be overwritten")));
        }
        if destination.extension().is_none_or(|extension| extension != "kicad_pcb") {
            return Err(bad_request(format!("save path '{shown}' must have a kicad_pcb extension")));
        }
        if board(engine)?.0 == destination {
            return save_board(engine);
        }
        let include_project = request.options.as_ref().is_none_or(|options| options.include_project);
        write_copy(engine, &destination, include_project).map_err(|error| bad_request(error.to_string()))
    }

    // Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_pcb.cpp.
    pub(super) fn handle_get_document_modified_state(&self, engine: &Engine, request: &cmd::GetDocumentModifiedState) -> Result<cmd::GetDocumentModifiedStateResponse, ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let state = if unsaved(engine, false) || engine.settings_modified() { cmd::DocumentModifiedState::DmsModified } else { cmd::DocumentModifiedState::DmsUnmodified };
        Ok(cmd::GetDocumentModifiedStateResponse { state: state as i32 })
    }

    pub(super) fn handle_revert_document(&mut self, engine: &mut Engine, request: &cmd::RevertDocument) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        if engine.view_only() {
            return Err(bad_request(kelvin_engine::core::VIEW_ONLY));
        }
        if backplane::compatible() && unsaved(engine, true) {
            return Err(bad_request("the schematic of this project has unsaved changes; save it before reverting the board"));
        }
        let path = board(engine)?.0.to_path_buf();
        let mut fresh = Engine::open(&path).map_err(|error| bad_request(error.to_string()))?;
        if backplane::compatible() && !self.keep_reverted {
            fresh.finish_headless_load().map_err(|error| bad_request(error.to_string()))?;
        }
        let previous = std::mem::replace(engine, fresh);
        if self.keep_reverted {
            self.reverted = Some(previous);
        }
        Ok(())
    }

    pub(super) fn handle_refill_zones(&self, engine: &mut Engine, client: &str, request: &bc::RefillZones) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        if !request.zones.is_empty() {
            return Err(status(ApiStatusCode::AsUnimplemented, ""));
        }
        apply_as(engine, client, &[Call { command: "zone.fill".to_owned(), args: serde_json::json!({}) }])
            .map(|_| ())
            .map_err(|error| bad_request(error.to_string()))
    }

    pub(super) fn handle_inject_drc_error(&self, engine: &mut Engine, client: &str, request: &bc::InjectDrcError) -> Result<bc::InjectDrcErrorResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        let severity = if request.severity() == bc::DrcSeverity::DrsWarning { "warning" } else { "error" };
        let position = unpack_vector2(request.position.as_ref(), "position")?;
        let items: Vec<String> = request.items.iter().map(|id| kiid_or_random(Some(id)).to_string()).collect();
        let mut args = serde_json::json!({ "severity": severity, "message": request.message, "point": [position.x, position.y] });
        if !items.is_empty() {
            args["items"] = serde_json::json!(items);
        }
        let applied = apply_as(engine, client, &[Call { command: "board.inject_marker".to_owned(), args }]).map_err(|error| bad_request(error.to_string()))?;
        let id = applied.output.first().and_then(|output| output["id"].as_str()).unwrap_or_default().to_owned();
        Ok(bc::InjectDrcErrorResponse { marker: Some(ct::Kiid { value: id }) })
    }

    pub(super) fn handle_fill_zones(&self, engine: &mut Engine, client: &str, request: &bc::KelvinFillZones) -> Result<(), ApiResponseStatus> {
        Self::validate_item_header_document(engine, request.header.as_ref()).map_err(|_| unhandled())?;
        let zones: Vec<String> = request.zones.iter().map(|zone| zone.value.clone()).collect();
        apply_as(engine, client, &[Call { command: "zone.fill_selected".to_owned(), args: serde_json::json!({ "zones": zones }) }])
            .map(|_| ())
            .map_err(|error| bad_request(error.to_string()))
    }

    pub(super) fn handle_save_document_to_string(&self, engine: &Engine, request: &cmd::SaveDocumentToString) -> Result<cmd::SavedDocumentResponse, ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let (_, board) = board(engine)?;
        Ok(cmd::SavedDocumentResponse { document: request.document.clone(), contents: write_board_for_clipboard(board) })
    }

    pub(super) fn handle_parse_and_create_items_from_string(
        &self,
        engine: &Engine,
        request: &cmd::ParseAndCreateItemsFromString,
    ) -> Result<cmd::CreateItemsResponse, ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        Ok(cmd::CreateItemsResponse::default())
    }
}
