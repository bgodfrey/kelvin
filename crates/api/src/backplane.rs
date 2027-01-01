// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/cli/command_api_server.cpp, with
// handleGetVersion and handleGetCapabilities of common/api/api_handler_common.cpp.

pub(crate) mod design_rules;
mod libraries;
mod net_class_assignments;
pub(crate) mod page;
mod project;
mod rule_text;
pub(crate) mod rules;
pub(crate) mod set_design_rules;

pub(crate) use project::check_project;

use std::path::{Path, PathBuf};

use kelvin_engine::backplane::{BOARD_FILE_VERSION, SCHEMATIC_FILE_VERSION};
use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::project::lockfile;

use crate::kiapi::backplane as bp;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::pcb::PcbHandler;
use crate::sch::SchHandler;
use crate::server::{bad_request, run, status, ApiResult, ApiServer};

pub const VERSION: (u32, u32, u32) = (10, 99, 0);
pub const FULL_VERSION: &str = concat!("10.99.0-kelvin.", env!("CARGO_PKG_VERSION"), "-bp.17.3");
const UPSTREAM_COMMIT: &str = "261e1b10f3e24282078273705a289f0c57aa6fd9";
const API_VERSION: i32 = 2;
const CAPABILITIES: &[&str] =
    &["api-server", "sim-frame", "headless-pcb", "parent-pid", "capabilities", "idle-exit", "shutdown", "drc-zone-guard", "no-load-migration", "headless-no-lock", "footprint-partial-update", "footprint-library", "optimize-tracks", "rules-insert-position", "headless-sch", "symbol-from-libid", "api-field-fixes", "sketch-route", "sketch-route-width", "sketch-route-2", "routing-plan", "sim-run", "sim-run-points-cap", "sim-thin-minmax", "openems", "kelvin-apply-routing", "kelvin-match-lengths", "kelvin-multiboard"];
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

pub(crate) fn get_capabilities() -> bp::GetCapabilitiesResponse {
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
            "kiapi.common.commands.GetLibraryTable" => run(request, |_, request| libraries::table(&mut self.engine, &request)),
            "kiapi.common.commands.AddLibraryTableEntry" => run(request, |_, request| libraries::add_entry(&mut self.engine, &request)),
            "kiapi.common.commands.GetLibraryItems" => run(request, |_, request| libraries::items(&self.engine, &request)),
            "kiapi.common.commands.GetItemsFromLibrary" => run(request, |_, request| libraries::get_items(&self.engine, &request)),
            "kiapi.common.commands.LoadAllLibraries" => run(request, |_, request| libraries::load_all(&request)),
            _ => return None,
        })
    }

    fn shutdown(&mut self, request: &bp::Shutdown) -> Result<bp::ShutdownResponse, ApiResponseStatus> {
        self.headless_only("Shutdown")?;
        if !request.force && self.engine.has_unsaved_changes() {
            return Err(bad_request(UNSAVED));
        }
        self.shutdown_requested = true;
        Ok(bp::ShutdownResponse {})
    }

    fn open_document(&mut self, request: &cmd::OpenDocument) -> Result<cmd::OpenDocumentResponse, ApiResponseStatus> {
        self.headless_only("OpenDocument")?;
        let schematic = request.r#type() == ct::DocumentType::DoctypeSchematic;
        if !schematic && request.r#type() != ct::DocumentType::DoctypePcb {
            return Err(status(ApiStatusCode::AsUnimplemented, "Kelvin's API opens boards and schematics only"));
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
        if if schematic { self.sch.is_some() } else { self.pcb.is_some() } {
            return Err(bad_request("a document of this type is already open"));
        }
        self.load_project(&project, schematic)?;
        let document = if schematic {
            let document = crate::sch::backplane::open_document(&self.engine)?;
            self.sch = Some(SchHandler::new());
            document
        } else {
            let mut pcb = PcbHandler::new();
            pcb.save_gate = self.save_gate;
            let document = pcb.document(&self.engine)?;
            self.pcb = Some(pcb);
            document
        };
        let foreign_lock = foreign_lock(&project);
        self.project = Some(project);
        Ok(cmd::OpenDocumentResponse { document: Some(document), foreign_lock })
    }

    fn load_project(&mut self, project: &Path, schematic: bool) -> Result<(), ApiResponseStatus> {
        if self.project.is_some() {
            let changed = self.engine.disk_changes();
            if changed.is_empty() {
                return has_document(&self.engine, schematic);
            }
            if self.engine.has_unsaved_changes() || self.staged_calls() > 0 {
                let files: Vec<String> = changed.iter().map(|file| file.display().to_string()).collect();
                return Err(bad_request(format!("{} changed on disk while this project has unsaved changes; save or close the open document first", files.join(", "))));
            }
        }
        let engine = open_project(project)?;
        has_document(&engine, schematic)?;
        if self.pcb.is_some() {
            has_document(&engine, false)?;
        }
        if self.sch.is_some() {
            has_document(&engine, true)?;
        }
        self.engine = engine;
        Ok(())
    }

    fn close_document(&mut self, request: &cmd::CloseDocument) -> Result<(), ApiResponseStatus> {
        self.headless_only("CloseDocument")?;
        if self.pcb.is_none() && self.sch.is_none() {
            return Err(bad_request("No document is currently open"));
        }
        let schematic = match &request.document {
            None => self.pcb.is_none(),
            Some(asked) => {
                let schematic = asked.r#type() == ct::DocumentType::DoctypeSchematic;
                let open = if schematic { self.sch.is_some() } else { asked.r#type() == ct::DocumentType::DoctypePcb && self.pcb.is_some() };
                if !open {
                    return Err(bad_request("Requested document type does not match any open document"));
                }
                if let (Some(pcb), false, Some(ct::document_specifier::Identifier::BoardFilename(name))) = (&self.pcb, schematic, &asked.identifier)
                    && !name.is_empty()
                    && asked.identifier != pcb.document(&self.engine)?.identifier
                {
                    return Err(bad_request("Requested document does not match the open document"));
                }
                let name = self.engine.project.as_ref().map(|project| project.name.as_str());
                if schematic && asked.project.as_ref().is_some_and(|project| name.is_some_and(|name| name != project.name)) {
                    return Err(bad_request("Requested document does not match the open project"));
                }
                schematic
            }
        };
        if self.pcb.is_some() && self.sch.is_some() {
            if unsaved(&self.engine, schematic) {
                if unsaved(&self.engine, !schematic) || self.engine.settings_modified() {
                    return Err(bad_request("the board and the schematic both have unsaved changes; save one of them before closing the other"));
                }
                let project = self.project.clone().unwrap_or_default();
                let engine = open_project(&project)?;
                has_document(&engine, !schematic)?;
                self.engine = engine;
            }
        } else {
            self.engine = Engine::empty();
            self.project = None;
        }
        if schematic {
            self.sch = None;
        } else {
            self.pcb = None;
        }
        Ok(())
    }
}

pub(crate) fn unsaved(engine: &Engine, schematic: bool) -> bool {
    engine.modified().iter().any(|doc| matches!(doc, DocId::Screen(_)) == schematic)
}

pub(crate) fn open_project(project: &Path) -> Result<Engine, ApiResponseStatus> {
    let file = [project.to_path_buf(), project.with_extension("kicad_pcb"), project.with_extension("kicad_sch")].into_iter().find(|file| file.is_file());
    let mut engine = Engine::open(file.as_deref().unwrap_or(project)).map_err(|error| bad_request(error.to_string()))?;
    engine.finish_headless_load().map_err(|error| bad_request(error.to_string()))?;
    Ok(engine)
}

fn has_document(engine: &Engine, schematic: bool) -> Result<(), ApiResponseStatus> {
    let (found, kind) = if schematic { (engine.design().schematic.is_some(), "schematic") } else { (engine.design().board.is_some(), "board") };
    if found {
        return Ok(());
    }
    Err(bad_request(engine.load_errors().first().cloned().unwrap_or_else(|| format!("the project has no {kind}"))))
}
