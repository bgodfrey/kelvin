// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_editor.cpp (handleGetChanges,
// handleGetNotices, handleSetAgentActivity, handleUndoAgentChange) and common/api/api_server.cpp (the actor of a request).

mod desk;
mod live;
mod reads;

use kelvin_engine::core::{Activity, Change, Engine, actor_for_client};

pub use desk::{Beside, Desk, Holds};

use crate::kiapi::backplane::coedit as co;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::pcb::info::validate_document as validate_board;
use crate::sch::backplane::validate_document as validate_schematic;
use crate::server::{ApiResult, ApiServer, run, status, unhandled};

fn change(from: Change) -> co::Change {
    let Change { seq, doc, actor, description, created, modified, deleted, rebased, undo, .. } = from;
    co::Change { seq, doc: doc.to_owned(), actor, description, created, modified, deleted, rebased, undo }
}

fn or_client(actor: String, client: &str) -> String {
    match (actor.as_str(), client) {
        ("", "") => actor_for_client(client).to_owned(),
        ("", _) => client.to_owned(),
        _ => actor,
    }
}

fn validate(engine: &Engine, document: Option<&ct::DocumentSpecifier>) -> Result<(), ApiResponseStatus> {
    if engine.design().schematic.is_some() && document.is_some_and(|document| document.r#type() == ct::DocumentType::DoctypeSchematic) {
        return validate_schematic(engine, engine.design(), document).map(|_| ());
    }
    validate_board(engine, document)
}

impl ApiServer {
    pub(crate) fn handle_coedit(&mut self, type_name: &str, request: &ApiRequest) -> Option<ApiResult> {
        let name = type_name.strip_prefix("kiapi.backplane.coedit.")?;
        if name == "GetHolds" {
            return Some(run(request, |_, request: co::GetHolds| {
                validate(&self.engine, request.document.as_ref())?;
                self.holds_response(request.document.as_ref()).ok_or_else(unhandled)
            }));
        }
        if name == "ResolveCollision" {
            return Some(run(request, |client, request: co::ResolveCollision| {
                validate(&self.engine, request.document.as_ref())?;
                self.resolve_for(client, request.document.as_ref(), request.choice())
            }));
        }
        let engine = &mut self.engine;
        Some(match name {
            "GetChanges" => run(request, |_, request: co::GetChanges| {
                let log = engine.coedit().log();
                let (changes, lost) = log.since(request.since, &request.doc);
                Ok(co::GetChangesResponse { changes: changes.into_iter().map(change).collect(), last: log.last(), lost })
            }),
            "GetNotices" => run(request, |client, request: co::GetNotices| {
                let notices = engine.coedit().log().notices_for(&or_client(request.actor, client), request.clear);
                let notices = notices.into_iter().map(|notice| co::Notice { kind: notice.kind.to_owned(), actor: notice.actor, doc: notice.doc.to_owned(), json: notice.details.to_string() });
                Ok(co::GetNoticesResponse { notices: notices.collect() })
            }),
            "SetAgentActivity" => run(request, |client, request: co::SetAgentActivity| {
                let state = if request.state.is_empty() { "working".to_owned() } else { request.state };
                engine.coedit().log().set_activity(or_client(request.actor, client), Activity { task: request.task, state, updated: 0 });
                Ok(co::SetAgentActivityResponse {})
            }),
            "UndoAgentChange" => run(request, |_, request: co::UndoAgentChange| {
                validate(engine, request.document.as_ref())?;
                if engine.drafting() {
                    return Err(status(ApiStatusCode::AsBusy, "an edit is in progress"));
                }
                let error = engine.undo_change(request.seq).err().unwrap_or_default().to_owned();
                Ok(co::UndoAgentChangeResponse { undone: error.is_empty(), error })
            }),
            _ => return None,
        })
    }
}
