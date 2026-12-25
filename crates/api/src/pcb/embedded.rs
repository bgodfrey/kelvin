// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleGetEmbeddedFiles, handleAddEmbeddedFiles, handleSetEmbeddedFiles).

use kelvin_engine::core::{Call, Engine};

use super::info::validate_document;
use super::{board, PcbHandler};
use crate::board::pack_embedded_files;
use crate::editor::apply_as;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn entry(file: &ct::EmbeddedFile) -> Result<serde_json::Value, ApiResponseStatus> {
    let kind = match file.r#type() {
        ct::EmbeddedFileType::EftDatasheet => "datasheet",
        ct::EmbeddedFileType::EftFont => "font",
        ct::EmbeddedFileType::EftModel => "model",
        ct::EmbeddedFileType::EftWorksheet => "worksheet",
        _ => "other",
    };
    let data = String::from_utf8(file.data.clone()).map_err(|_| bad_request("embedded file validation failed"))?;
    Ok(serde_json::json!({ "name": file.name, "type": kind, "data": data, "data_hash": file.data_hash }))
}

fn set(engine: &mut Engine, client: &str, files: Option<&ct::EmbeddedFiles>, replace: bool) -> Result<(), ApiResponseStatus> {
    let entries = files.map(|files| files.files.iter().map(entry).collect::<Result<Vec<_>, _>>()).transpose()?.unwrap_or_default();
    let call = Call { command: "board.set_embedded_files".to_owned(), args: serde_json::json!({ "files": entries, "replace": replace }) };
    apply_as(engine, client, &[call]).map(|_| ()).map_err(|_| bad_request("embedded file validation failed"))
}

impl PcbHandler {
    pub(super) fn handle_get_embedded_files(&self, engine: &Engine, request: &bc::GetEmbeddedFiles) -> Result<ct::EmbeddedFiles, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        Ok(pack_embedded_files(&board(engine)?.1.embedded_files))
    }

    pub(super) fn handle_add_embedded_files(&self, engine: &mut Engine, client: &str, request: &bc::AddEmbeddedFiles) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        set(engine, client, request.files.as_ref(), false)
    }

    pub(super) fn handle_set_embedded_files(&self, engine: &mut Engine, client: &str, request: &bc::SetEmbeddedFiles) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        set(engine, client, request.files.as_ref(), true)
    }
}
