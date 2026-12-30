// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleRunAction, handleInteractiveMoveItems).

use kelvin_engine::core::{AppRequest, Call, Engine};
use kelvin_engine::kiid::Kiid;

use super::info::validate_document;
use super::items::ItemResolver;
use super::{board, PcbHandler};
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::{ApiResponseStatus, ApiStatusCode};
use crate::server::{bad_request, status};

fn without_app(what: &str) -> ApiResponseStatus {
    status(ApiStatusCode::AsUnimplemented, format!("{what} needs the editor of Kelvin: `kelvin api serve` has no tool manager"))
}

impl PcbHandler {
    pub fn stage_call(&mut self, connection: u64, client: &str, call: Call) {
        self.commits.current(connection, client).calls.push(call);
    }

    pub fn connection_closed(&mut self, connection: u64) {
        self.commits.drop_connection(connection);
    }

    pub fn staged_calls(&self) -> usize {
        self.commits.staged_calls()
    }

    pub(super) fn handle_run_action(&mut self, engine: &mut Engine, request: &cmd::RunAction) -> Result<cmd::RunActionResponse, ApiResponseStatus> {
        if !engine.app_hosted() {
            return Err(without_app("RunAction"));
        }
        let known = engine.app_knows_action(&request.action);
        if known {
            engine.post_app_request(AppRequest::RunAction(request.action.clone()));
        }
        let status = if known { cmd::RunActionStatus::RasOk } else { cmd::RunActionStatus::RasInvalid };
        Ok(cmd::RunActionResponse { status: status as i32 })
    }

    pub(super) fn handle_interactive_move_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bc::InteractiveMoveItems) -> Result<(), ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        if !engine.app_hosted() {
            return Err(without_app("InteractiveMoveItems"));
        }
        let (_, board) = board(engine)?;
        let resolver = ItemResolver::new(board, self.board_uuid, request.items.len());
        let ids: Vec<Kiid> = request.items.iter().filter_map(|id| Kiid::parse(&id.value)).filter(|&id| resolver.resolve(id).is_some()).collect();
        if ids.is_empty() {
            return Err(bad_request("None of the given items exist on the board"));
        }
        self.commits.current(connection, client);
        engine.post_app_request(AppRequest::MoveItems { ids, client: client.to_owned(), connection });
        Ok(())
    }
}
