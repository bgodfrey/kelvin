// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/cli/command_api_server.cpp, with
// handleGetVersion and handleGetCapabilities of common/api/api_handler_common.cpp.

pub(crate) mod design_rules;
mod libraries;
mod net_class_assignments;
pub(crate) mod page;
mod project;
mod rule_edit;
mod rule_text;
pub(crate) mod rules;

pub(crate) use project::check_project;

use std::path::{Path, PathBuf};

use kelvin_engine::backplane::{BOARD_FILE_VERSION, SCHEMATIC_FILE_VERSION};
use kelvin_engine::core::Engine;
use kelvin_engine::project::lockfile;

use crate::kiapi::backplane as bp;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::pcb::PcbHandler;
use crate::server::{bad_request, run, status, ApiResult, ApiServer};

pub const VERSION: (u32, u32, u32) = (10, 99, 0);
pub const FULL_VERSION: &str = concat!("10.99.0-kelvin.", env!("CARGO_PKG_VERSION"), "-bp.17.3");
const UPSTREAM_COMMIT: &str = "261e1b10f3e24282078273705a289f0c57aa6fd9";
const API_VERSION: i32 = 2;
const CAPABILITIES: &[&str] =
    &["api-server", "headless-pcb", "parent-pid", "capabilities", "idle-exit", "shutdown", "drc-zone-guard", "no-load-migration", "headless-no-lock", "footprint-partial-update", "optimize-tracks", "rules-insert-position"];
const UNSAVED: &str = "unsaved changes; save first or pass force";

pub fn description() -> serde_json::Value {
    serde_json::json!({
        "version": FULL_VERSION,
        "kicadVersion": "10.99.0",
        "manifestVersion": 2,
        "apiVersion": API_VERSION,
        "upstreamCommit": UPSTREAM_COMMIT,
        "capabilities": CAPABILITIES,
        "fileFormats": { "board": BOARD_FILE_VERSION, "schematic": SCHEMATIC_FILE_VERSION },
    })
}

fn get_capabilities() -> bp::GetCapabilitiesResponse {
    bp::GetCapabilitiesResponse {
        fork_version: FULL_VERSION.to_string(),
        upstream_commit: UPSTREAM_COMMIT.to_string(),
        source_commit: String::new(),
        api_version: API_VERSION,
        capabilities: CAPABILITIES.iter().map(|name| (*name).to_string()).collect(),
        commands: Vec::new(),
        board_file_version: BOARD_FILE_VERSION,
        schematic_file_version: SCHEMATIC_FILE_VERSION,
    }
}

fn project_file(path: &str) -> Result<PathBuf, ApiResponseStatus> {
    std::path::absolute(Path::new(path).with_extension("kicad_pro")).map_err(|error| bad_request(error.to_string()))
}

fn foreign_lock(project: &Path) -> Option<cmd::ForeignLock> {
    let found = lockfile::inspect(project)?;
    Some(cmd::ForeignLock { lock_file: found.lock_file.to_string_lossy().into_owned(), user: found.username, host: found.hostname, held: found.held })
}

impl ApiServer {
    pub(crate) fn handle_lifecycle(&mut self, type_name: &str, request: &ApiRequest) -> Option<ApiResult> {
        Some(match type_name {
            "kiapi.backplane.GetCapabilities" => run(request, |_, _: bp::GetCapabilities| Ok(get_capabilities())),
            "kiapi.backplane.Shutdown" => run(request, |_, request: bp::Shutdown| self.shutdown(&request)),
            "kiapi.common.commands.OpenDocument" => run(request, |_, request: cmd::OpenDocument| self.open_document(&request)),
            "kiapi.common.commands.CloseDocument" => run(request, |_, request: cmd::CloseDocument| self.close_document(&request)),
            "kiapi.common.commands.GetNetClassAssignments" => run(request, |_, request: cmd::GetNetClassAssignments| {
                check_project(&self.engine, request.project.as_ref(), false)?;
                Ok(net_class_assignments::get(&self.engine))
            }),
            "kiapi.common.commands.SetNetClassAssignments" => run(request, |client, request: cmd::SetNetClassAssignments| {
                check_project(&self.engine, request.project.as_ref(), false)?;
                net_class_assignments::set(&mut self.engine, client, &request)
            }),
            "kiapi.common.commands.GetLibraryStatuses" => run(request, |_, request| libraries::statuses(&self.engine, &request)),
            "kiapi.common.commands.ReloadLibrary" => run(request, |_, request| libraries::reload(&mut self.engine, &request)),
            "kiapi.common.commands.LoadAllLibraries" => run(request, |_, request| libraries::load_all(&request)),
            _ => return None,
        })
    }

    fn shutdown(&mut self, request: &bp::Shutdown) -> Result<bp::ShutdownResponse, ApiResponseStatus> {
        if !request.force && self.engine.has_unsaved_changes() {
            return Err(bad_request(UNSAVED));
        }
        self.shutdown_requested = true;
        Ok(bp::ShutdownResponse {})
    }

    fn open_document(&mut self, request: &cmd::OpenDocument) -> Result<cmd::OpenDocumentResponse, ApiResponseStatus> {
        if request.r#type() != ct::DocumentType::DoctypePcb {
            return Err(status(ApiStatusCode::AsUnimplemented, "Kelvin's API opens boards only"));
        }
        if request.path.is_empty() {
            return Err(bad_request("OpenDocument requires a non-empty path"));
        }
        let project = project_file(&request.path)?;
        if let Some(open) = self.project.as_ref().filter(|open| **open != project) {
            let name = |path: &Path| path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let message = format!("cannot open a document from project '{}' because project '{}' is already open.", name(&project), name(open));
            return Err(bad_request(message));
        }
        if self.pcb.is_some() {
            return Err(bad_request("a document of this type is already open"));
        }
        let file = if project.is_file() { project.clone() } else { project.with_extension("kicad_pcb") };
        let engine = Engine::open(&file).map_err(|error| bad_request(error.to_string()))?;
        if engine.design().board.is_none() {
            let reason = engine.load_errors().first().map_or_else(|| "the project has no board".to_string(), ToString::to_string);
            return Err(bad_request(reason));
        }
        self.engine = engine;
        let mut pcb = PcbHandler::new();
        pcb.save_gate = self.save_gate;
        let document = pcb.document(&self.engine)?;
        self.pcb = Some(pcb);
        let foreign_lock = foreign_lock(&project);
        self.project = Some(project);
        Ok(cmd::OpenDocumentResponse { document: Some(document), foreign_lock })
    }

    fn close_document(&mut self, request: &cmd::CloseDocument) -> Result<(), ApiResponseStatus> {
        let Some(pcb) = &self.pcb else {
            return Err(bad_request("No document is currently open"));
        };
        if let Some(asked) = &request.document {
            if asked.r#type() != ct::DocumentType::DoctypePcb {
                return Err(bad_request("Requested document type does not match any open document"));
            }
            if let Some(ct::document_specifier::Identifier::BoardFilename(name)) = &asked.identifier
                && !name.is_empty()
                && asked.identifier != pcb.document(&self.engine)?.identifier
            {
                return Err(bad_request("Requested document does not match the open document"));
            }
        }
        self.engine = Engine::empty();
        self.pcb = None;
        self.project = None;
        Ok(())
    }
}
