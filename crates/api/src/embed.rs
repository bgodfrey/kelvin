// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/api_handler_embed.cpp and the event queue
// of common/backplane_embed.cpp.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use prost::Message;

use crate::kiapi::backplane as bp;
use crate::kiapi::backplane::embed::{self as pb, EventType, FrameKind};
use crate::kiapi::common::{ApiRequest, ApiResponse, ApiResponseHeader, ApiResponseStatus, ApiStatusCode};
use crate::server::{bad_request, failure_bytes, status};

const CAPABILITIES: [&str; 3] = ["embed", "embed-frame-drawn", "embed-editor-requested"];
const MAX_EVENTS: usize = 1024;
const DEFAULT_BATCH: usize = 256;
const MAX_WAIT: Duration = Duration::from_secs(60);
const PACKAGE: &str = "kiapi.backplane.embed.";

pub enum Command {
    Attach(pb::AttachToParent),
    Show(pb::ShowFrame),
    Hide(pb::HideFrame),
    ReservedKeys(pb::SetReservedKeys),
    Close(pb::Close),
    Theme(pb::SetTheme),
    Select(pb::SelectItems),
    Reload(pb::ReloadDocument),
    Resolve(pb::ResolveConflict),
}

pub enum Routed {
    Answer(Vec<u8>),
    Command(Box<Command>),
    Api,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub parent: u64,
    pub toplevel: u64,
    pub holder: u64,
}

struct State {
    host: Host,
    scale: f64,
    frames: Vec<pb::FrameInfo>,
    reserved_keys: Vec<String>,
    chrome: pb::SetChromeResponse,
    theme: i32,
    ready: bool,
    next: u64,
    events: VecDeque<pb::Event>,
}

pub struct Embed {
    token: String,
    events_url: String,
    state: Mutex<State>,
    changed: Condvar,
}

impl Embed {
    pub fn new(token: String, events_url: String) -> Embed {
        let chrome = pb::SetChromeResponse { menubar: true, top_toolbar: true, side_toolbars: true, status_bar: true };
        Embed {
            token,
            events_url,
            state: Mutex::new(State {
                host: Host::default(),
                scale: 1.0,
                frames: Vec::new(),
                reserved_keys: Vec::new(),
                chrome,
                theme: pb::ThemeMode::TmKicad as i32,
                ready: false,
                next: 0,
                events: VecDeque::new(),
            }),
            changed: Condvar::new(),
        }
    }

    pub fn events_url(&self) -> &str {
        &self.events_url
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_ready(&self) {
        self.state().ready = true;
    }

    pub fn host(&self) -> Host {
        self.state().host
    }

    pub fn set_host(&self, host: Host) {
        self.state().host = host;
    }

    pub fn set_scale(&self, scale: f64) {
        self.state().scale = scale;
    }

    pub fn set_reserved_keys(&self, chords: Vec<String>) {
        self.state().reserved_keys = chords;
    }

    pub fn set_theme(&self, mode: i32) {
        self.state().theme = mode;
    }

    pub fn frames(&self) -> Vec<pb::FrameInfo> {
        self.state().frames.clone()
    }

    pub fn frame(&self, kind: FrameKind) -> Option<pb::FrameInfo> {
        self.state().frames.iter().find(|frame| frame.kind == kind as i32).cloned()
    }

    pub fn open(&self, frame: pb::FrameInfo) {
        self.state().frames.push(frame.clone());
        self.post(EventType::EtFrameOpened, Some(frame), String::new());
    }

    pub fn close(&self, kind: FrameKind) {
        let mut state = self.state();
        let Some(at) = state.frames.iter().position(|frame| frame.kind == kind as i32) else { return };
        let frame = state.frames.remove(at);
        drop(state);
        self.post(EventType::EtFrameClosed, Some(frame), String::new());
    }

    pub fn update(&self, kind: FrameKind, change: impl FnOnce(&mut pb::FrameInfo)) {
        let mut state = self.state();
        let Some(frame) = state.frames.iter_mut().find(|frame| frame.kind == kind as i32) else { return };
        let before = frame.clone();
        change(frame);
        let now = frame.clone();
        drop(state);
        let either = |on: bool, yes, no| if on { yes } else { no };
        let changes = [
            (before.title != now.title, EventType::EtTitleChanged),
            (before.document != now.document, EventType::EtDocumentChanged),
            (before.modified != now.modified, EventType::EtModifiedChanged),
            (before.shown != now.shown, either(now.shown, EventType::EtFrameShown, EventType::EtFrameHidden)),
            (before.focused != now.focused, either(now.focused, EventType::EtFocusIn, EventType::EtFocusOut)),
        ];
        for (_, event) in changes.into_iter().filter(|(changed, _)| *changed) {
            self.post(event, Some(now.clone()), String::new());
        }
    }

    pub fn post(&self, kind: EventType, frame: Option<pb::FrameInfo>, detail: String) {
        self.push(pb::Event { r#type: kind as i32, frame, detail, ..pb::Event::default() });
    }

    pub fn post_selection(&self, frame: pb::FrameInfo, selection: pb::ItemNames) {
        self.push(pb::Event { r#type: EventType::EtSelectionChanged as i32, frame: Some(frame), selection: Some(selection), ..pb::Event::default() });
    }

    fn push(&self, mut event: pb::Event) {
        let mut state = self.state();
        state.next += 1;
        event.seq = state.next;
        if state.events.len() == MAX_EVENTS {
            state.events.pop_front();
        }
        state.events.push_back(event);
        drop(state);
        self.changed.notify_all();
    }

    fn next_events(&self, request: &pb::NextEvents, may_wait: bool) -> pb::NextEventsResponse {
        let wait = if may_wait { Duration::from_millis(u64::try_from(request.wait_ms).unwrap_or(0)).min(MAX_WAIT) } else { Duration::ZERO };
        let until = Instant::now() + wait;
        let mut state = self.state();
        while state.next <= request.since {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        let max = usize::try_from(request.max).ok().filter(|max| *max > 0).unwrap_or(DEFAULT_BATCH);
        let events: Vec<_> = state.events.iter().filter(|event| event.seq > request.since).take(max).cloned().collect();
        let next = events.last().map_or(state.next.min(request.since), |event| event.seq);
        let lost = state.events.front().is_some_and(|first| first.seq > request.since + 1);
        pb::NextEventsResponse { events, next, lost }
    }

    fn get_frames(&self) -> pb::GetFramesResponse {
        let state = self.state();
        pb::GetFramesResponse {
            frames: state.frames.clone(),
            parent: state.host.parent,
            toplevel: state.host.toplevel,
            holder: state.host.holder,
            scale: state.scale,
            reserved_keys: state.reserved_keys.clone(),
            events_socket: self.events_url.clone(),
            theme: state.theme,
            ..pb::GetFramesResponse::default()
        }
    }

    fn set_chrome(&self, request: &pb::SetChrome) -> pb::SetChromeResponse {
        let chrome = &mut self.state().chrome;
        chrome.menubar = request.menubar.unwrap_or(chrome.menubar);
        chrome.top_toolbar = request.top_toolbar.unwrap_or(chrome.top_toolbar);
        chrome.side_toolbars = request.side_toolbars.unwrap_or(chrome.side_toolbars);
        chrome.status_bar = request.status_bar.unwrap_or(chrome.status_bar);
        *chrome
    }

    pub fn answer<M: prost::Name>(&self, result: Result<M, ApiResponseStatus>) -> Vec<u8> {
        match result {
            Ok(message) => ApiResponse {
                header: Some(ApiResponseHeader { kicad_token: self.token.clone() }),
                status: Some(status(ApiStatusCode::AsOk, "")),
                message: prost_types::Any::from_msg(&message).ok(),
            }
            .encode_to_vec(),
            Err(error) => failure_bytes(&self.token, error),
        }
    }

    pub fn route(&self, bytes: &[u8], events_socket: bool) -> Routed {
        let Ok(request) = ApiRequest::decode(bytes) else { return Routed::Api };
        let name = request.message.as_ref().and_then(|message| message.type_url.rsplit_once('/')).map_or("", |(_, name)| name).to_owned();
        let own = name.strip_prefix(PACKAGE);
        if own.is_none() && events_socket {
            return Routed::Answer(self.unhandled(&name));
        }
        if own != Some("NextEvents") && !self.state().ready {
            return Routed::Answer(failure_bytes(&self.token, status(ApiStatusCode::AsNotReady, "KiCad is not ready to reply")));
        }
        let command = match own {
            None if name == "kiapi.backplane.GetCapabilities" => {
                let mut answer = crate::backplane::get_capabilities();
                answer.capabilities.extend(CAPABILITIES.map(str::to_owned));
                return Routed::Answer(self.answer(Ok(answer)));
            }
            None if name == "kiapi.backplane.Shutdown" => {
                return Routed::Answer(self.answer::<bp::ShutdownResponse>(Err(bad_request("an embedded editor is closed with Close"))));
            }
            None => return Routed::Api,
            Some("GetFrames") => return Routed::Answer(self.answer(Ok(self.get_frames()))),
            Some("NextEvents") => return self.immediate(&request, |request: pb::NextEvents| self.next_events(&request, events_socket)),
            Some("SetChrome") => return self.immediate(&request, |request: pb::SetChrome| self.set_chrome(&request)),
            Some("SetHostGeometry") => return self.immediate(&request, |_: pb::SetHostGeometry| pb::SetHostGeometryResponse {}),
            Some("AttachToParent") => parse(&request).map(Command::Attach),
            Some("ShowFrame") => parse(&request).map(Command::Show),
            Some("HideFrame") => parse(&request).map(Command::Hide),
            Some("SetReservedKeys") => parse(&request).map(Command::ReservedKeys),
            Some("Close") => parse(&request).map(Command::Close),
            Some("SetTheme") => parse(&request).map(Command::Theme),
            Some("SelectItems") => parse(&request).map(Command::Select),
            Some("ReloadDocument") => parse(&request).map(Command::Reload),
            Some("ResolveConflict") => parse(&request).map(Command::Resolve),
            Some(_) => return Routed::Answer(self.unhandled(&name)),
        };
        match command {
            Some(command) => Routed::Command(Box::new(command)),
            None => Routed::Answer(failure_bytes(&self.token, bad_request("request could not be parsed"))),
        }
    }

    fn unhandled(&self, name: &str) -> Vec<u8> {
        failure_bytes(&self.token, status(ApiStatusCode::AsUnhandled, format!("no handler available for request of type {name}")))
    }

    fn immediate<Req, Resp>(&self, request: &ApiRequest, answer: impl FnOnce(Req) -> Resp) -> Routed
    where
        Req: prost::Name + Default,
        Resp: prost::Name,
    {
        let result = parse(request).map(answer).ok_or_else(|| bad_request("request could not be parsed"));
        Routed::Answer(self.answer(result))
    }
}

fn parse<M: prost::Name + Default>(request: &ApiRequest) -> Option<M> {
    request.message.as_ref()?.to_msg().ok()
}
