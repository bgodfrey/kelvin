// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleAddVariant, handleDeleteVariant, handleRenameVariant,
// handleCopyVariant, handleSetVariantDescription, handleSetCurrentVariant, handleGetCurrentVariant).

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::pcb::footprint_variant::cmp_no_case;
use kelvin_engine::sch::variants::DEFAULT_VARIANT_NAME;

use super::info::validate_document;
use super::{board, PcbHandler};
use crate::editor::apply_as;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn is_default(name: &str) -> bool {
    name.is_empty() || cmp_no_case(name, DEFAULT_VARIANT_NAME).is_eq()
}

fn invalid_name(name: &str) -> ApiResponseStatus {
    bad_request(format!("'{name}' is not a valid variant name"))
}

fn missing(name: &str) -> ApiResponseStatus {
    bad_request(format!("no variant named '{name}' exists"))
}

fn exists(name: &str) -> ApiResponseStatus {
    bad_request(format!("a variant named '{name}' already exists"))
}

fn has_variant(engine: &Engine, name: &str) -> bool {
    board(engine).is_ok_and(|(_, board)| board.variants.iter().any(|variant| cmp_no_case(&variant.name, name).is_eq()))
}

fn apply(engine: &mut Engine, client: &str, command: &str, mut args: serde_json::Value) -> Result<(), ApiResponseStatus> {
    args["editor"] = "board".into();
    apply_as(engine, client, &[Call { command: command.to_owned(), args }]).map(|_| ()).map_err(|error| bad_request(error.to_string()))
}

impl PcbHandler {
    pub(super) fn handle_add_variant(&self, engine: &mut Engine, client: &str, request: &cmd::AddVariant) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        if is_default(&request.name) {
            return Err(invalid_name(&request.name));
        }
        if has_variant(engine, &request.name) {
            return Err(exists(&request.name));
        }
        let mut args = serde_json::json!({ "name": request.name, "verbatim": true });
        if let Some(description) = &request.description {
            args["description"] = description.clone().into();
        }
        apply(engine, client, "variant.add", args)
    }

    pub(super) fn handle_delete_variant(&self, engine: &mut Engine, client: &str, request: &cmd::DeleteVariant) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        if is_default(&request.name) {
            return Err(invalid_name(&request.name));
        }
        if !has_variant(engine, &request.name) {
            return Err(missing(&request.name));
        }
        apply(engine, client, "variant.delete", serde_json::json!({ "name": request.name }))
    }

    pub(super) fn handle_rename_variant(&self, engine: &mut Engine, client: &str, request: &cmd::RenameVariant) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        if is_default(&request.old_name) {
            return Err(invalid_name(&request.old_name));
        }
        if is_default(&request.new_name) {
            return Err(invalid_name(&request.new_name));
        }
        if !has_variant(engine, &request.old_name) {
            return Err(missing(&request.old_name));
        }
        if has_variant(engine, &request.new_name) {
            return Err(exists(&request.new_name));
        }
        apply(engine, client, "variant.rename", serde_json::json!({ "name": request.old_name, "new_name": request.new_name, "verbatim": true }))
    }

    pub(super) fn handle_copy_variant(&self, engine: &mut Engine, client: &str, request: &cmd::CopyVariant) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        if is_default(&request.old_name) {
            return Err(invalid_name(&request.old_name));
        }
        if is_default(&request.new_name) {
            return Err(invalid_name(&request.new_name));
        }
        if !has_variant(engine, &request.old_name) {
            return Err(missing(&request.old_name));
        }
        if has_variant(engine, &request.new_name) {
            return Err(exists(&request.new_name));
        }
        let mut args = serde_json::json!({ "name": request.old_name, "new_name": request.new_name, "verbatim": true });
        if let Some(description) = &request.new_description {
            args["description"] = description.clone().into();
        }
        apply(engine, client, "variant.copy", args)
    }

    pub(super) fn handle_set_variant_description(&self, engine: &mut Engine, client: &str, request: &cmd::SetVariantDescription) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        if is_default(&request.name) || !has_variant(engine, &request.name) {
            return Err(missing(&request.name));
        }
        apply(engine, client, "variant.set_description", serde_json::json!({ "name": request.name, "description": request.description, "verbatim": true }))
    }

    pub(super) fn handle_set_current_variant(&self, engine: &mut Engine, client: &str, request: &cmd::SetCurrentVariant) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let name = request.name.clone().unwrap_or_default();
        if !name.is_empty() && !has_variant(engine, &name) {
            return Err(missing(&name));
        }
        apply(engine, client, "variant.set_current", serde_json::json!({ "name": name }))
    }

    pub(super) fn handle_get_current_variant(&self, engine: &Engine, request: &cmd::GetCurrentVariant) -> Result<cmd::CurrentVariantResponse, ApiResponseStatus> {
        validate_document(engine, request.document.as_ref())?;
        let (_, board) = board(engine)?;
        Ok(cmd::CurrentVariantResponse { name: (!board.current_variant.is_empty()).then(|| board.current_variant.clone()) })
    }
}
