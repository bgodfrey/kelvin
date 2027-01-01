// Port of KiCad 10.0.8 common/api/api_server.cpp (KICAD_API_SERVER::handleApiEvent) and common/api/api_handler.cpp
// (API_HANDLER::Handle, with registerHandler and tryUnpack of include/api/api_handler.h).

use std::path::PathBuf;

use kelvin_engine::backplane;
use kelvin_engine::core::{Call, CoEdit, Engine, actor_for_client};
use kelvin_engine::kiid::Kiid;
use prost::Message;

use crate::common::CommonHandler;
use crate::kiapi::common::{ApiRequest, ApiResponse, ApiResponseHeader, ApiResponseStatus, ApiStatusCode};
use crate::pcb::{EditorView, PcbHandler};
use crate::sch::SchHandler;
use crate::utils::{pack_any, unpack_any};

pub type ApiResult = Result<ApiResponse, ApiResponseStatus>;
pub type SaveGate = fn(&mut Engine, Option<serde_json::Value>) -> Result<(), String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discards {
    Document,
    TextVariables,
}

pub fn request_bytes<M: prost::Name>(token: &str, client_name: &str, message: &M) -> Vec<u8> {
    let header = Some(crate::kiapi::common::ApiRequestHeader { kicad_token: token.to_owned(), client_name: client_name.to_owned() });
    ApiRequest { header, message: Some(pack_any(message)) }.encode_to_vec()
}

pub fn response_status_code(bytes: &[u8]) -> Option<i32> {
    ApiResponse::decode(bytes).ok()?.status.map(|status| status.status)
}

pub fn response_message<M: prost::Name + Default>(bytes: &[u8]) -> Option<M> {
    unpack_any(&ApiResponse::decode(bytes).ok()?.message?)
}

pub fn status(code: ApiStatusCode, message: impl Into<String>) -> ApiResponseStatus {
    ApiResponseStatus { status: code as i32, error_message: message.into() }
}

pub fn unhandled() -> ApiResponseStatus {
    status(ApiStatusCode::AsUnhandled, "")
}

pub fn bad_request(message: impl Into<String>) -> ApiResponseStatus {
    status(ApiStatusCode::AsBadRequest, message)
}

pub fn failure_bytes(token: &str, error: ApiResponseStatus) -> Vec<u8> {
    ApiResponse { header: Some(ApiResponseHeader { kicad_token: token.to_owned() }), status: Some(error), message: None }.encode_to_vec()
}

pub fn busy_response(token: &str, waited: std::time::Duration) -> Vec<u8> {
    failure_bytes(token, status(ApiStatusCode::AsBusy, format!("Kelvin is busy and did not answer in {} s; try again", waited.as_secs())))
}

pub fn run<Req, Resp>(request: &ApiRequest, handler: impl FnOnce(&str, Req) -> Result<Resp, ApiResponseStatus>) -> ApiResult
where
    Req: prost::Name + Default,
    Resp: prost::Name,
{
    let Some(unpacked) = request.message.as_ref().and_then(unpack_any::<Req>) else {
        let message = format!("could not unpack message of type {} from request", Req::full_name());
        return Ok(ApiResponse { status: Some(bad_request(message)), ..Default::default() });
    };
    let client = request.header.as_ref().map_or("", |header| header.client_name.as_str());
    let response = handler(client, unpacked)?;
    Ok(ApiResponse { status: Some(status(ApiStatusCode::AsOk, "")), message: Some(pack_any(&response)), ..Default::default() })
}

pub struct ApiServer {
    token: String,
    pub engine: Engine,
    common: CommonHandler,
    pub(crate) pcb: Option<PcbHandler>,
    pub(crate) sch: Option<SchHandler>,
    pub(crate) project: Option<PathBuf>,
    pub(crate) save_gate: Option<SaveGate>,
    pub(crate) shutdown_requested: bool,
    own_log: Option<CoEdit>,
    pub(crate) desk: crate::coedit::Desk,
}

impl ApiServer {
    pub fn new(engine: Engine) -> ApiServer {
        let pcb = engine.design().board.is_some().then(PcbHandler::new);
        let sch = engine.design().schematic.is_some().then(SchHandler::new);
        ApiServer { token: Kiid::random().to_string(), engine, common: CommonHandler::new(), pcb, sch, project: None, save_gate: None, shutdown_requested: false, own_log: Some(CoEdit::default()), desk: Default::default() }
    }

    pub fn for_session(engine: &Engine, token: &str) -> ApiServer {
        let mut pcb = engine.design().board.is_some().then(PcbHandler::new);
        if let Some(pcb) = &mut pcb {
            pcb.keep_reverted = true;
        }
        let sch = engine.design().schematic.is_some().then(SchHandler::new);
        ApiServer { token: token.to_owned(), engine: Engine::empty(), common: CommonHandler::new(), pcb, sch, project: None, save_gate: None, shutdown_requested: false, own_log: None, desk: Default::default() }
    }

    pub fn set_save_gate(&mut self, gate: SaveGate) {
        self.save_gate = Some(gate);
        if let Some(pcb) = &mut self.pcb {
            pcb.save_gate = Some(gate);
        }
    }

    pub(crate) fn headless_only(&self, what: &str) -> Result<(), ApiResponseStatus> {
        if self.own_log.is_some() { Ok(()) } else { Err(status(ApiStatusCode::AsUnimplemented, format!("{what} is not available in this KiCad mode"))) }
    }

    pub fn shutdown_requested(&self) -> bool {
        self.shutdown_requested
    }

    pub fn stage_call(&mut self, connection: u64, client: &str, call: Call) -> bool {
        let Some(pcb) = self.pcb.as_mut() else { return false };
        pcb.stage_call(connection, client, call);
        true
    }

    pub fn connection_closed(&mut self, connection: u64) {
        if let Some(pcb) = &mut self.pcb {
            pcb.connection_closed(connection);
        }
        if let Some(sch) = &mut self.sch {
            sch.connection_closed(connection);
        }
        self.desk.connection_closed(connection);
    }

    pub fn set_selection(&mut self, ids: Vec<Kiid>) {
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.set_selection(ids);
        }
    }

    pub fn selection(&self) -> Vec<Kiid> {
        self.pcb.as_ref().map(PcbHandler::selection).unwrap_or_default()
    }

    pub fn set_view(&mut self, view: EditorView) {
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.set_view(view);
        }
    }

    pub fn set_multi_boards(&mut self, unsaved: Vec<crate::multiboard::UnsavedMultiBoard>) {
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.set_multi_boards(unsaved);
        }
    }

    pub fn set_plan_view(&mut self, shown: bool, busy: bool) {
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.set_plan_view(shown, busy);
        }
    }

    pub fn view(&self) -> Option<EditorView> {
        self.pcb.as_ref().and_then(PcbHandler::view)
    }

    pub fn take_reverted(&mut self) -> Option<Engine> {
        self.pcb.as_mut().and_then(|pcb| pcb.reverted.take())
    }

    pub fn discards(&self, bytes: &[u8]) -> Option<Discards> {
        let request = ApiRequest::decode(bytes).ok()?;
        let token = request.header.as_ref().map_or("", |header| header.kicad_token.as_str());
        if !token.is_empty() && token != self.token {
            return None;
        }
        let message = request.message.as_ref()?;
        match message.type_url.rsplit_once('/')?.1 {
            "kiapi.common.commands.RevertDocument" => Some(Discards::Document),
            "kiapi.common.commands.SetTextVariables" => {
                let request = unpack_any::<crate::kiapi::common::commands::SetTextVariables>(message)?;
                (request.merge_mode() == crate::kiapi::common::types::MapMergeMode::MmmReplace).then_some(Discards::TextVariables)
            }
            _ => None,
        }
    }

    pub fn saves(&self, bytes: &[u8]) -> bool {
        ApiRequest::decode(bytes).ok().and_then(|request| request.message).is_some_and(|message| {
            matches!(
                message.type_url.rsplit('/').next(),
                Some("kiapi.common.commands.SaveDocument" | "kiapi.common.commands.SaveCopyOfDocument" | "kiapi.board.commands.KelvinCheckedSave")
            )
        })
    }

    pub fn staged_calls(&self) -> usize {
        self.pcb.as_ref().map_or(0, PcbHandler::staged_calls) + self.sch.as_ref().map_or(0, SchHandler::staged_calls)
    }

    pub fn handle_with(&mut self, engine: &mut Engine, connection: u64, bytes: &[u8]) -> Vec<u8> {
        self.answer_with(engine, |server| server.handle(connection, bytes))
    }

    pub(crate) fn answer_with(&mut self, engine: &mut Engine, answer: impl FnOnce(&mut ApiServer) -> Vec<u8>) -> Vec<u8> {
        let actor = engine.actor().to_owned();
        std::mem::swap(&mut self.engine, engine);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(self)));
        std::mem::swap(&mut self.engine, engine);
        match result {
            Ok(reply) => reply,
            Err(payload) => {
                engine.act_as(&actor);
                engine.set_rebasing(false);
                let text = payload
                    .downcast_ref::<&str>()
                    .map_or_else(|| payload.downcast_ref::<String>().cloned().unwrap_or_else(|| "unknown".to_owned()), std::string::ToString::to_string);
                eprintln!("kelvin: the API handler panicked: {text}");
                failure_bytes(&self.token, bad_request(format!("internal error in the API server: {text}; the request had no effect")))
            }
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn board_uuid(&self) -> Option<Kiid> {
        self.pcb.as_ref().map(|pcb| pcb.board_uuid)
    }

    pub fn handle(&mut self, connection: u64, bytes: &[u8]) -> Vec<u8> {
        let header = Some(ApiResponseHeader { kicad_token: self.token.clone() });
        let Ok(request) = ApiRequest::decode(bytes) else {
            let response = ApiResponse { header, status: Some(bad_request("request could not be parsed")), message: None };
            return response.encode_to_vec();
        };
        let token = request.header.as_ref().map_or("", |header| header.kicad_token.as_str());
        if !token.is_empty() && token != self.token {
            let message = "the provided kicad_token did not match this KiCad instance's token";
            let response = ApiResponse { header, status: Some(status(ApiStatusCode::AsTokenMismatch, message)), message: None };
            return response.encode_to_vec();
        }
        let result = if backplane::compatible() { self.dispatch_as_actor(connection, &request) } else { self.dispatch(connection, &request) };
        let response = match result {
            Ok(mut response) => {
                response.header = header;
                response
            }
            Err(mut error) => {
                if error.status == ApiStatusCode::AsUnhandled as i32 {
                    let url = request.message.as_ref().map_or("", |message| message.type_url.as_str());
                    let type_name = url.rsplit_once('/').map_or("<unparseable Any>", |(_, name)| name);
                    error.error_message = format!("no handler available for request of type {type_name}");
                }
                ApiResponse { header, status: Some(error), message: None }
            }
        };
        response.encode_to_vec()
    }

    fn dispatch_as_actor(&mut self, connection: u64, request: &ApiRequest) -> ApiResult {
        let client = request.header.as_ref().map_or("", |header| header.client_name.as_str());
        if let Some(log) = &self.own_log {
            self.engine.join_coedit(log);
        }
        let before = self.engine.act_as(actor_for_client(client));
        let result = self.dispatch_beside_the_person(connection, request);
        self.note_merged(connection, client);
        self.engine.act_as(&before);
        if let Ok(response) = &result {
            self.note_read(connection, client, response);
        }
        result
    }

    pub(crate) fn dispatch(&mut self, connection: u64, request: &ApiRequest) -> ApiResult {
        let Some(message) = &request.message else {
            return Err(bad_request("request has no inner message"));
        };
        let Some((_, type_name)) = message.type_url.rsplit_once('/') else {
            return Err(bad_request("could not parse inner message type"));
        };
        if backplane::compatible()
            && let Some(result) = self.handle_lifecycle(type_name, request).or_else(|| self.handle_coedit(type_name, request))
        {
            return result;
        }
        let mut result = self.common.handle(&type_name, request, &mut self.engine);
        if is_unhandled(&result)
            && let Some(pcb) = &mut self.pcb
        {
            if backplane::compatible() {
                pcb.commits.follow_nets(&self.engine);
            }
            result = pcb.handle(&type_name, request, &mut self.engine, connection);
            if backplane::compatible() {
                pcb.commits.note_bases(&self.engine);
            }
        }
        if is_unhandled(&result)
            && let Some(sch) = &mut self.sch
        {
            result = sch.handle(&type_name, request, &mut self.engine, connection);
        }
        result.unwrap_or_else(|| Err(unhandled()))
    }
}

fn is_unhandled(result: &Option<ApiResult>) -> bool {
    match result {
        None => true,
        Some(Err(error)) => error.status == ApiStatusCode::AsUnhandled as i32,
        Some(Ok(_)) => false,
    }
}
