// Port of KiCad 10.0.8 common/api/api_server.cpp (KICAD_API_SERVER: Start, Running, SocketPath) and
// common/dialogs/panel_plugin_settings.cpp (updateApiStatusText).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use kelvin_api::nng::{Callback, ConnectionClosed, RequestServer, StopHandle, default_socket_path};
use kelvin_api::pcb::{Appearance, EditorView};
use kelvin_api::server::{ApiServer, Discards, bad_request, busy_response, failure_bytes};
use kelvin_engine::core::{AppRequest, Call, DocId, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_render::pcb::HighContrastMode;

use rune::Waker;

use super::api_actions::knows_action;
use super::keymap::Action;
use super::layers_panel::appearance::mode_index;
use super::model::LayerId;
use super::ratsnest::{Mode, NetColorMode};
use super::{BoardChange, State, View, plan, tools};
use crate::autosave::RecoveryCopy;
use crate::shell::feedback::Kind;

pub(crate) enum Discarded {
    Design(Box<Engine>),
    TextVariables(BTreeMap<String, String>),
}

const DISCARDED_KEPT: usize = 4;
const RESTORE: (&str, Action) = ("Restore", Action::RestoreDiscarded);
const NO_RECOVERY_COPY: &str = "Kelvin could not store a recovery copy, so it changed nothing";

fn worth_keeping(engine: &Engine) -> bool {
    super::plot::unsaved(engine) || engine.undo_depth() > 0
}

fn marker_ids(engine: &Engine) -> HashSet<Kiid> {
    engine.design().board.as_ref().map(|(_, board)| board.markers.iter().map(|marker| marker.uuid).collect()).unwrap_or_default()
}

struct Request {
    connection: u64,
    bytes: Vec<u8>,
    reply: Sender<Vec<u8>>,
    abandoned: Arc<AtomicBool>,
}

enum HostMessage {
    Request(Request),
    Closed(u64),
}

pub(crate) fn project_key(engine: &Engine) -> PathBuf {
    let design = engine.design();
    let key = if design.dir.as_os_str().is_empty() {
        design.board.as_ref().map(|(path, _)| path.clone()).unwrap_or_default()
    } else {
        design.dir.clone()
    };
    key.canonicalize().unwrap_or(key)
}

fn project_name(key: &Path) -> String {
    key.file_name().map_or_else(|| key.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub struct ApiHost {
    requests: Receiver<HostMessage>,
    enabled: Arc<AtomicBool>,
    stop: StopHandle,
    socket: String,
    token: String,
    pub(crate) servers: HashMap<PathBuf, ApiServer>,
    connections: HashMap<u64, PathBuf>,
    waiting: VecDeque<HostMessage>,
    copy: RecoveryCopy,
    practice: Arc<AtomicBool>,
}

const PRACTICE_REFUSED: &str = "Kelvin is showing its practice board. Try again when the tour is over";

const SOCKET_TAKEN: &str = "Another Kelvin or KiCad holds its socket. Quit it, then switch the server off and on in Preferences.";

fn why_off(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    let taken = matches!(error.kind(), ErrorKind::AddrInUse | ErrorKind::AlreadyExists) || (cfg!(windows) && error.kind() == ErrorKind::PermissionDenied);
    if taken { SOCKET_TAKEN.to_owned() } else { format!("It did not start: {error}") }
}

fn socket_path() -> std::io::Result<PathBuf> {
    let path = crate::embed::socket().map_or_else(default_socket_path, Ok)?;
    #[cfg(test)]
    let path = {
        static HOSTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        path.with_file_name(format!("api-test-{}-{}.sock", std::process::id(), HOSTS.fetch_add(1, Ordering::Relaxed)))
    };
    Ok(path)
}

impl ApiHost {
    fn start(waker: Waker, path: &Path) -> std::io::Result<ApiHost> {
        let listener = RequestServer::bind(path)?;
        let socket = listener.socket_url();
        let stop = listener.stop_handle();
        let (send, requests) = channel::<HostMessage>();
        let enabled = Arc::new(AtomicBool::new(true));
        let on = enabled.clone();
        let practice = Arc::new(AtomicBool::new(false));
        let in_practice = practice.clone();
        let token = crate::embed::token();
        let answer_token = token.clone();
        let closed_send = send.clone();
        let callback: Box<Callback> = Box::new(move |connection, bytes| {
            if !on.load(Ordering::Relaxed) {
                return Vec::new();
            }
            if in_practice.load(Ordering::Relaxed) {
                return failure_bytes(&answer_token, bad_request(PRACTICE_REFUSED));
            }
            let (reply, answer) = channel();
            let abandoned = Arc::new(AtomicBool::new(false));
            let request = Request { connection, bytes: bytes.to_vec(), reply, abandoned: Arc::clone(&abandoned) };
            if send.send(HostMessage::Request(request)).is_err() {
                return Vec::new();
            }
            waker();
            match answer.recv_timeout(Duration::from_secs(30)) {
                Ok(answer) => answer,
                Err(_) => {
                    abandoned.store(true, Ordering::Relaxed);
                    busy_response(&answer_token, Duration::from_secs(30))
                }
            }
        });
        let closed: Box<ConnectionClosed> = Box::new(move |connection| {
            let _ = closed_send.send(HostMessage::Closed(connection));
        });
        std::thread::Builder::new().name("kelvin-api".into()).spawn(move || drop(listener.run(crate::embed::answer_first(callback), closed)))?;
        Ok(ApiHost { requests, enabled, stop, socket, token, servers: HashMap::new(), connections: HashMap::new(), waiting: VecDeque::new(), copy: RecoveryCopy::default(), practice })
    }

    pub fn running(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn socket(&self) -> &str {
        &self.socket
    }
}

impl Drop for ApiHost {
    fn drop(&mut self) {
        self.enabled.store(false, Ordering::Relaxed);
        self.stop.stop();
    }
}

impl State {
    pub(super) fn run_app_request(&mut self, request: AppRequest) {
        if self.tour_closed() {
            return;
        }
        match request {
            AppRequest::RunAction(name) => self.run_pcb_action(&name),
            AppRequest::MoveItems { ids, client, connection } => {
                self.set_view(View::Board);
                self.set_selection(ids.into_iter().collect());
                if self.ui.pointer.is_none()
                    && let Some((low, high)) = self.selection_bounds()
                {
                    self.ui.pointer = Some(super::tools::screen(self, kelvin_engine::geom::V2::new((low.x + high.x) / 2, (low.y + high.y) / 2)));
                }
                self.run(Action::Move);
                super::tools::edit::set_api_client(self, client, connection);
            }
        }
    }

    pub(super) fn stage_api_call(&mut self, connection: u64, client: &str, call: kelvin_engine::core::Call) {
        if self.tour_closed() {
            return;
        }
        let mut staged = false;
        if let (Some(host), Some(engine)) = (&mut self.api, self.engine.as_ref()) {
            let key = project_key(engine);
            if let Some(server) = host.servers.get_mut(&key) {
                staged = server.stage_call(connection, client, call.clone());
            }
        }
        if staged {
            self.api_staged_shown = true;
        } else {
            self.engine_call(call);
        }
    }

    pub fn sync_api_server(&mut self) {
        let want = self.ui.common.api_enable_server || crate::embed::wakes(self.waker.as_ref());
        match (&self.api, want, self.waker.clone()) {
            (Some(_), false, _) => self.api = None,
            (None, true, Some(waker)) => self.start_api(waker, socket_path()),
            _ => {}
        }
    }

    pub fn start_api_for_plugin(&mut self) {
        if let (None, Some(waker)) = (&self.api, self.waker.clone()) {
            self.start_api(waker, socket_path());
        }
    }

    fn start_api(&mut self, waker: Waker, path: std::io::Result<PathBuf>) {
        match path.and_then(|path| ApiHost::start(waker, &path)).inspect(|host| crate::embed::serving(host.socket())).inspect_err(crate::embed::not_serving) {
            Ok(host) => {
                host.practice.store(self.tour.is_some(), Ordering::Relaxed);
                self.api = Some(Box::new(host));
            }
            Err(error) => {
                eprintln!("kelvin: the API server did not start: {error}");
                self.say(Kind::Refusal { near: None }, "API server is off", why_off(&error));
            }
        }
    }

    pub(super) fn api_practice(&self, on: bool) {
        if let Some(host) = &self.api {
            host.practice.store(on, Ordering::Relaxed);
        }
    }

    pub fn api_socket(&self) -> Option<String> {
        self.api.as_ref().filter(|host| host.running()).map(|host| host.socket().to_owned())
    }

    pub fn api_token(&self) -> Option<String> {
        self.api.as_ref().map(|host| host.token.clone())
    }

    fn take_selection_of_api(&mut self, before: &[Kiid], after: Vec<Kiid>) {
        let kept: HashSet<Kiid> = after.into_iter().collect();
        if kept == before.iter().copied().collect() {
            return;
        }
        let removed: HashSet<Kiid> = before.iter().filter(|id| !kept.contains(id)).copied().collect();
        let mut ids = kept;
        for component in &self.doc.components {
            if component.footprint_id.is_some_and(|footprint| removed.contains(&footprint)) || component.symbols.iter().any(|symbol| removed.contains(&symbol.id)) {
                for linked in component.footprint_id.into_iter().chain(component.symbols.iter().map(|symbol| symbol.id)) {
                    ids.remove(&linked);
                }
            }
        }
        self.set_selection(ids);
    }

    fn editor_view(&self) -> Option<EditorView> {
        self.engine.as_ref()?.design().board.as_ref()?;
        let a = &self.appearance;
        Some(EditorView {
            visible: super::pcb::visible_layers(&self.doc.layers),
            active: PcbLayerId(i32::from(self.doc.active_layer.0)),
            appearance: Appearance {
                contrast: mode_index(a.high_contrast),
                net_color: a.net_color_mode.index(),
                flipped: a.flipped,
                ratsnest: i64::from(a.ratsnest_mode == Mode::Visible),
            },
        })
    }

    fn take_view_of_api(&mut self, before: Option<EditorView>, after: Option<EditorView>) {
        let (Some(before), Some(after)) = (before, after) else { return };
        let (was, now) = (before.appearance, after.appearance);
        if now.flipped != was.flipped {
            self.flip_board();
        }
        if now != was {
            self.appearance.high_contrast = match now.contrast {
                1 => HighContrastMode::Dimmed,
                2 => HighContrastMode::Hidden,
                _ => HighContrastMode::Normal,
            };
            self.appearance.net_color_mode = NetColorMode::from_index(now.net_color);
            self.appearance.ratsnest_mode = if now.ratsnest == 1 { Mode::Visible } else { Mode::All };
            self.show_appearance();
            if now.net_color != was.net_color && !self.rebuilding_board() {
                self.refresh_net_colors();
            }
        }
        if after.visible != before.visible {
            for row in &mut self.doc.layers {
                row.visible = after.visible.contains(PcbLayerId(i32::from(row.id.0)));
            }
        }
        if after.active != before.active
            && let Some(row) = self.doc.layers.iter().find(|row| i32::from(row.id.0) == after.active.0)
        {
            let id: LayerId = row.id;
            self.doc.active_layer = id;
            self.layer_changed();
        } else if after.visible != before.visible {
            self.show_layers();
        }
    }

    fn project_variables(&self) -> Option<BTreeMap<String, String>> {
        self.engine.as_ref()?.project.as_ref().map(|project| project.text_variables())
    }

    fn copy_when_settled(&mut self, copy: &mut RecoveryCopy, project_file: bool) -> Poll<bool> {
        if self.away.is_some() || self.saving.is_some() {
            return Poll::Pending;
        }
        self.recovery_copy(copy, project_file)
    }

    fn keep_before_discard(&mut self, discards: Discards, copy: &mut RecoveryCopy) -> Poll<Result<Option<BTreeMap<String, String>>, ()>> {
        if self.away.is_some() {
            return Poll::Pending;
        }
        let old = match discards {
            Discards::Document => None,
            Discards::TextVariables => match self.project_variables().filter(|old| !old.is_empty()) {
                Some(old) => Some(old),
                None => return Poll::Ready(Ok(None)),
            },
        };
        self.copy_when_settled(copy, old.is_some()).map(|kept| {
            if !kept {
                return Err(());
            }
            if discards == Discards::Document && tools::any_active(self) {
                tools::cancel(self);
            }
            Ok(old)
        })
    }

    fn hold_discarded(&mut self, discarded: Discarded) {
        if self.api_discarded.len() == DISCARDED_KEPT {
            self.api_discarded.remove(0);
        }
        self.api_discarded.push(discarded);
    }

    fn engine_swapped(&mut self) {
        self.agents_forget_project();
        self.finish_board_rebuild();
        self.forget_work_beside_the_frame();
        self.autosave.engine_replaced();
        self.connecting = None;
        self.engine_nonce = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), std::time::SystemTime::now());
        self.refresh(BoardChange::Whole);
    }

    pub(crate) fn after_revert(&mut self, previous: Engine, title: &str) {
        if let Some(engine) = self.engine.as_mut() {
            engine.join_coedit(previous.coedit());
            engine.host_app(knows_action);
            engine.set_footprint_editor_defaults(&self.ui.footprint_editor);
            engine.set_global_field_templates(&self.ui.eeschema.drawing_field_names);
            engine.set_ratsnest_later(true);
        }
        self.engine_swapped();
        if worth_keeping(&previous) {
            self.hold_discarded(Discarded::Design(Box::new(previous)));
            self.say_kept(title, "Your design and its undo history were kept.", RESTORE);
        }
    }

    fn after_api_variables(&mut self, old: BTreeMap<String, String>) {
        let lost = self.project_variables().is_some_and(|now| old.iter().any(|(name, value)| now.get(name) != Some(value)));
        if lost {
            self.hold_discarded(Discarded::TextVariables(old));
            self.say_kept("A plugin replaced the text variables", "The previous variables were kept.", RESTORE);
        }
    }

    pub(super) fn restore_discarded(&mut self) {
        if self.autosave.restoring.is_some() {
            return;
        }
        if self.api_discarded.is_empty() {
            self.say(Kind::Info, "Nothing to restore", "No plugin has discarded work in this project.");
            return;
        }
        if self.engine.as_ref().is_none_or(Engine::drafting) {
            self.say_kept("Not restored", "A job is using the design. Restore when it ends.", RESTORE);
            return;
        }
        match self.api_discarded.pop() {
            Some(Discarded::TextVariables(variables)) => self.restore_text_variables(variables),
            Some(design) => {
                self.api_discarded.push(design);
                self.autosave.restoring = Some(RecoveryCopy::default());
                self.continue_restore();
            }
            None => {}
        }
    }

    fn continue_restore(&mut self) -> bool {
        let Some(mut copy) = self.autosave.restoring.take() else { return false };
        if self.engine.as_ref().is_some_and(Engine::drafting) {
            self.say_kept("Not restored", "A job is using the design. Restore when it ends.", RESTORE);
            return true;
        }
        match self.copy_when_settled(&mut copy, false) {
            Poll::Pending => {
                self.autosave.restoring = Some(copy);
                false
            }
            Poll::Ready(false) => {
                self.say_kept("Not restored", "Kelvin could not store a recovery copy of the current design. Save it, then restore.", RESTORE);
                true
            }
            Poll::Ready(true) => {
                self.restore_design();
                true
            }
        }
    }

    fn restore_design(&mut self) {
        let mut previous = match self.api_discarded.pop() {
            Some(Discarded::Design(previous)) => previous,
            other => return self.api_discarded.extend(other),
        };
        if tools::any_active(self) {
            tools::cancel(self);
        }
        let changed = previous.disk_changes();
        let stale: Vec<DocId> = previous.design().documents().into_iter().filter(|&doc| changed.iter().any(|file| file == previous.design().file(doc))).collect();
        for doc in stale {
            previous.mark_unsaved(doc);
        }
        let current = self.engine.replace(*previous);
        self.engine_swapped();
        match current.filter(worth_keeping) {
            Some(current) => {
                self.hold_discarded(Discarded::Design(Box::new(current)));
                self.say_kept("Restored", "Restore again to return to the reverted version.", RESTORE);
            }
            None => self.say(Kind::Info, "Restored", "Your design from before the plugin's revert is back."),
        }
    }

    fn restore_text_variables(&mut self, variables: BTreeMap<String, String>) {
        let call = Call { command: "text_variables.set".to_owned(), args: serde_json::json!({ "variables": variables, "validate": false }) };
        let kept = variables.clone();
        self.engine_send_checked(vec![call], move |s| s.save_restored_variables(variables), move |s, error| s.keep_for_restore(kept, error));
    }

    fn save_restored_variables(&mut self, variables: BTreeMap<String, String>) {
        let Some(engine) = self.engine.as_mut() else { return self.keep_for_restore(variables, "The project is not open.".to_owned()) };
        let saved = engine.save_project().map(drop).map_err(|error| error.to_string());
        self.refresh(BoardChange::Whole);
        match saved {
            Ok(()) => self.say(Kind::Info, "Restored", "The previous text variables are back."),
            Err(error) => self.keep_for_restore(variables, error),
        }
    }

    fn keep_for_restore(&mut self, variables: BTreeMap<String, String>, error: String) {
        self.api_discarded.push(Discarded::TextVariables(variables));
        self.say_kept("Text variables not restored", error, RESTORE);
    }

    pub fn take_api(&mut self) -> bool {
        if self.autosave.restoring.is_some() {
            let ended = self.continue_restore();
            if ended && let Some(waker) = &self.waker {
                waker();
            }
            return ended;
        }
        let selected: Vec<_> = self.selection_order.iter().filter(|id| self.selected.contains(id)).copied().collect();
        let Some(mut host) = self.api.take() else { return false };
        let held = !host.waiting.is_empty();
        host.waiting.extend(host.requests.try_iter());
        if self.tour.is_some() {
            let handled = !host.waiting.is_empty();
            while let Some(message) = host.waiting.pop_front() {
                match message {
                    HostMessage::Closed(connection) => {
                        for server in host.servers.values_mut() {
                            server.connection_closed(connection);
                        }
                        host.connections.remove(&connection);
                    }
                    HostMessage::Request(request) => {
                        let _ = request.reply.send(failure_bytes(&host.token, bad_request(PRACTICE_REFUSED)));
                    }
                }
            }
            self.api = Some(host);
            return handled;
        }
        if host.waiting.is_empty() || (held && self.away.is_some()) {
            self.api = Some(host);
            return false;
        }
        let mut idle = Engine::empty();
        let engine = self.engine.as_mut().unwrap_or(&mut idle);
        engine.host_app(knows_action);
        let front_key = project_key(engine);
        let mut live: HashSet<PathBuf> = HashSet::from([front_key.clone()]);
        for parked in self.workspace.parked() {
            if let Some(parked_engine) = parked.engine.as_ref() {
                live.insert(project_key(parked_engine));
            }
        }
        host.servers.retain(|key, _| live.contains(key));
        let (before, mut known_markers) = (engine.revision(), marker_ids(engine));
        let (shown, holds) = (self.editor_view(), crate::embed::holds(self));
        let mut view = shown;
        let (mut handled, plan_view) = (false, plan::view(self).map_or((false, false), |view| (true, view.busy())));
        while let Some(message) = host.waiting.pop_front() {
            match message {
                HostMessage::Closed(connection) => {
                    for server in host.servers.values_mut() {
                        server.connection_closed(connection);
                    }
                    host.connections.remove(&connection);
                    handled = true;
                }
                HostMessage::Request(request) => {
                    if request.abandoned.load(Ordering::Relaxed) {
                        host.copy = RecoveryCopy::default();
                        continue;
                    }
                    if let Some(bound) = host.connections.get(&request.connection).cloned()
                        && bound != front_key
                    {
                        let text = if host.servers.contains_key(&bound) {
                            format!("this session belongs to {}, which is not in front; switch back to it", project_name(&bound))
                        } else {
                            "the project of this session was closed".to_string()
                        };
                        let _ = request.reply.send(failure_bytes(&host.token, bad_request(text)));
                        host.copy = RecoveryCopy::default();
                        handled = true;
                        continue;
                    }
                    host.connections.entry(request.connection).or_insert_with(|| front_key.clone());
                    let token = host.token.clone();
                    let engine = self.engine.as_mut().unwrap_or(&mut idle);
                    let server = host.servers.entry(front_key.clone()).or_insert_with(|| {
                        let mut server = ApiServer::for_session(engine, &token);
                        server.set_save_gate(kelvin_ax::cli::gate::ipc);
                        server
                    });
                    let kept = match server.discards(&request.bytes) {
                        Some(discards) => self.keep_before_discard(discards, &mut host.copy),
                        None => Poll::Ready(Ok(None)),
                    };
                    let old_variables = match kept {
                        Poll::Pending => {
                            host.waiting.push_front(HostMessage::Request(request));
                            break;
                        }
                        Poll::Ready(Err(())) => {
                            self.say(Kind::Refusal { near: None }, "Plugin request refused", NO_RECOVERY_COPY);
                            let _ = request.reply.send(failure_bytes(&host.token, bad_request(NO_RECOVERY_COPY)));
                            handled = true;
                            continue;
                        }
                        Poll::Ready(Ok(old)) => old,
                    };
                    handled = true;
                    server.set_selection(selected.clone());
                    server.set_holds(holds.clone());
                    server.set_plan_view(plan_view.0, plan_view.1);
                    if let Some(view) = view {
                        server.set_view(view);
                    }
                    let engine = self.engine.as_mut().unwrap_or(&mut idle);
                    let reply = server.handle_with(engine, request.connection, &request.bytes);
                    view = server.view().or(view);
                    if let Some(previous) = server.take_reverted() {
                        self.after_revert(previous, "A plugin reverted the project");
                        known_markers = self.engine.as_ref().map(marker_ids).unwrap_or_default();
                    }
                    if let Some(old) = old_variables {
                        self.after_api_variables(old);
                    }
                    let _ = request.reply.send(reply);
                }
            }
        }
        if !handled {
            self.api = Some(host);
            return false;
        }
        let (staged_left, selection_after) =
            host.servers.get(&front_key).map_or((0, selected.clone()), |server| (server.staged_calls(), server.selection()));
        self.api = Some(host);
        let engine = self.engine.as_mut().unwrap_or(&mut idle);
        let changed = engine.revision() != before;
        let injected: Vec<_> = engine.design().board.as_ref().map(|(_, board)| board.markers.iter().filter(|marker| !known_markers.contains(&marker.uuid)).cloned().collect()).unwrap_or_default();
        let requests = engine.take_app_requests();
        let discarded = self.api_staged_shown && staged_left == 0;
        if discarded {
            self.api_staged_shown = false;
        }
        self.take_selection_of_api(&selected, selection_after);
        if changed || discarded {
            self.show_layers();
            self.rebuild_sheet();
        }
        self.take_view_of_api(shown, view);
        if !injected.is_empty() {
            self.list_injected_markers(injected);
        }
        for request in requests {
            self.run_app_request(request);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use kelvin_engine::core::AppRequest;

    use crate::shell::plot_board_tests::board_copy;

    #[test]
    fn run_action_runs_the_action_of_the_name_and_interactive_move_starts_the_move_tool_on_the_items() {
        let (directory, mut s) = board_copy("api-actions");
        let grid = crate::shell::tools::grid_shown(&s);
        s.run_app_request(AppRequest::RunAction("common.Control.toggleGrid".to_owned()));
        assert_eq!(crate::shell::tools::grid_shown(&s), !grid, "the action of the name ran");
        let footprint = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].uuid;
        assert!(s.tools.active.is_none());
        s.run_app_request(AppRequest::MoveItems { ids: vec![footprint], client: "test".to_owned(), connection: 1 });
        assert!(s.selected.contains(&footprint), "the item is selected, with the symbol that belongs to it");
        assert!(s.tools.active.is_some(), "the move tool runs on the selection");
        let _ = std::fs::remove_dir_all(&directory);
    }
    #[test]
    fn kux_a_client_that_runs_the_save_action_writes_the_board_through_the_save_queue() {
        let (directory, mut s) = board_copy("kux-api-save");
        assert!(crate::shell::api_actions::knows_action("common.Control.save"), "RunAction refuses the save action");
        let engine = s.engine.as_mut().unwrap();
        let file = engine.design().board.as_ref().unwrap().0.clone();
        engine.mark_unsaved(kelvin_engine::core::DocId::Board);
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        s.run_app_request(AppRequest::RunAction("common.Control.save".to_owned()));
        assert!(!s.engine.as_ref().unwrap().modified().contains(&kelvin_engine::core::DocId::Board), "the board is still unsaved");
        assert_ne!(std::fs::metadata(&file).unwrap().modified().unwrap(), before, "the board file was not written");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_client_on_the_socket_runs_an_action_and_starts_the_move_tool_in_the_app() {
        use kelvin_api::kiapi::board::commands as bc;
        use kelvin_api::kiapi::common::ApiStatusCode;
        use kelvin_api::kiapi::common::commands as cmd;
        use kelvin_api::kiapi::common::types as ct;
        use kelvin_api::nng::RequestClient;
        use kelvin_api::server::{request_bytes, response_status_code};
        let (directory, mut s) = board_copy("api-socket-actions");
        s.waker = Some(std::sync::Arc::new(|| {}));
        s.ui.common.api_enable_server = true;
        s.sync_api_server();
        let socket = s.api_socket().expect("the API server of the app starts");
        let token = s.api_token().expect("the session has a token");
        let path = std::path::PathBuf::from(socket.strip_prefix("ipc://").expect("an ipc url"));
        let ask = |s: &mut crate::shell::State, bytes: Vec<u8>| {
            let path = path.clone();
            let client = std::thread::spawn(move || RequestClient::dial(&path).expect("the client connects").request(&bytes).expect("the server answers"));
            while !client.is_finished() {
                s.take_api();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            client.join().expect("the client ends")
        };
        let grid = crate::shell::tools::grid_shown(&s);
        let reply = ask(&mut s, request_bytes(&token, "test", &cmd::RunAction { action: "common.Control.toggleGrid".to_owned() }));
        assert_eq!(response_status_code(&reply), Some(ApiStatusCode::AsOk as i32));
        assert_eq!(crate::shell::tools::grid_shown(&s), !grid, "the action of the request ran in the app");
        let footprint = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].uuid;
        let board = ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypePcb as i32, project: None, identifier: Some(ct::document_specifier::Identifier::BoardFilename("pic_programmer.kicad_pcb".to_owned())) };
        let reply = ask(&mut s, request_bytes(&token, "test", &bc::InteractiveMoveItems { board: Some(board), items: vec![ct::Kiid { value: footprint.to_string() }] }));
        assert_eq!(response_status_code(&reply), Some(ApiStatusCode::AsOk as i32));
        assert!(s.selected.contains(&footprint), "the item of the request is selected");
        assert!(s.tools.active.is_some(), "the move tool runs on it");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_move_that_a_client_starts_is_staged_in_its_commit_and_becomes_one_undo_entry_when_the_commit_ends() {
        use kelvin_api::kiapi::board::commands as bc;
        use kelvin_api::kiapi::common::ApiStatusCode;
        use kelvin_api::kiapi::common::commands as cmd;
        use kelvin_api::kiapi::common::types as ct;
        use kelvin_api::server::{request_bytes, response_status_code};
        let (directory, mut s) = board_copy("api-staged-move");
        let (token, path) = started_api(&mut s);
        let client = persistent_client(&path);
        let ask = |s: &mut crate::shell::State, bytes: Vec<u8>| client.request(s, bytes);
        let board = ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypePcb as i32, project: None, identifier: Some(ct::document_specifier::Identifier::BoardFilename("pic_programmer.kicad_pcb".to_owned())) };
        let header = || Some(ct::ItemHeader { document: Some(board.clone()), container: None, field_mask: None });
        let footprint = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].uuid;
        let state = |s: &crate::shell::State| {
            let engine = s.engine.as_ref().unwrap();
            (engine.undo_depth(), engine.design().board.as_ref().unwrap().1.footprints[0].pos)
        };
        let (depth, start) = state(&s);
        let reply = ask(&mut s, request_bytes(&token, "script", &cmd::BeginCommit { header: header() }));
        assert_eq!(response_status_code(&reply), Some(ApiStatusCode::AsOk as i32));
        let id = kelvin_api::server::response_message::<cmd::BeginCommitResponse>(&reply).expect("the response unpacks").id.expect("a commit id");
        let reply = ask(&mut s, request_bytes(&token, "script", &bc::InteractiveMoveItems { board: Some(board.clone()), items: vec![ct::Kiid { value: footprint.to_string() }] }));
        assert_eq!(response_status_code(&reply), Some(ApiStatusCode::AsOk as i32));
        assert!(s.tools.active.is_some(), "the move tool runs on the item");
        let at = s.ui.pointer.expect("the tool has a pointer");
        crate::shell::tools::edit::moved(&mut s, [at[0] + 80.0, at[1] + 40.0], rune::Mods::default());
        crate::shell::tools::edit::commit(&mut s);
        assert!(s.tools.active.is_none(), "the click ends the tool");
        assert_eq!(state(&s), (depth, start), "the move waits in the commit of the client, and the history has no entry for it");
        let reply = ask(&mut s, request_bytes(&token, "script", &cmd::EndCommit { header: header(), id: Some(id), action: cmd::CommitAction::CmaCommit as i32, message: "Moved by script".to_owned() }));
        assert_eq!(response_status_code(&reply), Some(ApiStatusCode::AsOk as i32));
        let (after, moved) = state(&s);
        assert_eq!(after, depth + 1, "the end of the commit writes one entry");
        assert_ne!(moved, start, "the footprint is where the user dropped it");
        assert_eq!(s.engine.as_mut().unwrap().step_in_order(false).expect("the entry").description, "Undo Moved by script");
        let _ = std::fs::remove_dir_all(&directory);
    }

    pub(super) struct PersistentClient {
        pub(super) send: std::sync::mpsc::Sender<(Vec<u8>, std::sync::mpsc::Sender<Vec<u8>>)>,
    }

    pub(super) fn persistent_client(path: &std::path::Path) -> PersistentClient {
        use kelvin_api::nng::RequestClient;
        let (send, recv) = std::sync::mpsc::channel::<(Vec<u8>, std::sync::mpsc::Sender<Vec<u8>>)>();
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            let mut client = RequestClient::dial(&path).expect("the persistent client connects");
            while let Ok((bytes, reply)) = recv.recv() {
                let answer = client.request(&bytes).unwrap_or_default();
                let _ = reply.send(answer);
            }
        });
        PersistentClient { send }
    }

    impl PersistentClient {
        pub(super) fn request(&self, s: &mut crate::shell::State, bytes: Vec<u8>) -> Vec<u8> {
            let (reply_send, reply_recv) = std::sync::mpsc::channel();
            self.send.send((bytes, reply_send)).expect("the client thread runs");
            loop {
                match reply_recv.try_recv() {
                    Ok(answer) => return answer,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        s.take_api();
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return Vec::new(),
                }
            }
        }
    }

    pub(super) fn board_document() -> kelvin_api::kiapi::common::types::DocumentSpecifier {
        use kelvin_api::kiapi::common::types as ct;
        ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypePcb as i32, project: None, identifier: Some(ct::document_specifier::Identifier::BoardFilename("pic_programmer.kicad_pcb".to_owned())) }
    }

    #[test]
    fn a_client_s_view_requests_drive_the_layer_panel_and_read_it_back() {
        use kelvin_api::kiapi::board::commands as bc;
        use kelvin_api::kiapi::board::types::BoardLayer;
        use kelvin_api::server::{request_bytes, response_message};
        use crate::shell::model::LayerId;
        let (directory, mut s) = board_copy("api-view");
        let (token, path) = started_api(&mut s);
        let client = persistent_client(&path);
        let visible = |s: &mut crate::shell::State| {
            let reply = client.request(s, request_bytes(&token, "script", &bc::GetVisibleLayers { board: Some(board_document()) }));
            response_message::<bc::BoardLayers>(&reply).expect("the layers").layers
        };
        let shown = |s: &crate::shell::State, id: LayerId| s.doc.layers.iter().find(|row| row.id == id).expect("the layer has a row").visible;
        let mut layers = visible(&mut s);
        layers.retain(|&layer| layer != BoardLayer::BlFCu as i32);
        client.request(&mut s, request_bytes(&token, "script", &bc::SetVisibleLayers { board: Some(board_document()), layers }));
        client.request(&mut s, request_bytes(&token, "script", &bc::SetActiveLayer { board: Some(board_document()), layer: BoardLayer::BlBCu as i32 }));
        assert!(!shown(&s, LayerId::F_CU), "the layer panel hides the layer");
        assert!(shown(&s, LayerId::B_CU), "the other layers stay");
        assert_eq!(s.doc.active_layer, LayerId::B_CU, "the active layer of the app changes");
        s.doc.layers.iter_mut().find(|row| row.id == LayerId::F_CU).expect("the row").visible = true;
        s.doc.active_layer = LayerId::F_CU;
        assert!(visible(&mut s).contains(&(BoardLayer::BlFCu as i32)), "the client reads what the person switched on");
        let reply = client.request(&mut s, request_bytes(&token, "script", &bc::GetActiveLayer { board: Some(board_document()) }));
        assert_eq!(response_message::<bc::BoardLayerResponse>(&reply).expect("the layer").layer, BoardLayer::BlFCu as i32);
        drop(client);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn restore_brings_back_what_a_client_s_revert_discarded_and_the_reply_is_unchanged() {
        use kelvin_api::kiapi::common::commands as cmd;
        use kelvin_api::server::{ApiServer, request_bytes};
        use kelvin_engine::core::{Call, Engine};
        let (directory, mut s) = board_copy("api-revert");
        let file = directory.join("pic_programmer.kicad_pcb");
        let disk = std::fs::read(&file).unwrap();
        let (token, path) = started_api(&mut s);
        let client = persistent_client(&path);
        let footprint = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
        let at = |s: &crate::shell::State| s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|found| found.uuid == footprint).unwrap().pos;
        let start = at(&s);
        s.engine_call(Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint.to_string()], "dx": 1_000_000, "dy": 0 }) });
        let (moved, depth) = (at(&s), s.engine.as_ref().unwrap().undo_depth());
        assert_ne!(moved, start, "the edit");
        let request = request_bytes(&token, "script", &cmd::RevertDocument { document: Some(board_document()) });
        let reply = client.request(&mut s, request.clone());
        let mut headless = Engine::open(&file).unwrap();
        assert_eq!(reply, ApiServer::for_session(&headless, &token).handle_with(&mut headless, 1, &request), "the reply is the one without the recovery point");
        assert_eq!(at(&s), start, "the revert happened");
        assert_eq!(s.ui.toasts.last().and_then(|toast| toast.action), Some(super::RESTORE));
        s.run(super::Action::RestoreDiscarded);
        assert_eq!((at(&s), s.engine.as_ref().unwrap().undo_depth()), (moved, depth), "the edit and its history are back");
        assert!(crate::shell::plot::unsaved(s.engine.as_ref().unwrap()), "the restored edit is still unsaved");
        assert_eq!(std::fs::read(&file).unwrap(), disk, "neither step wrote the board");
        drop(client);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn restore_brings_back_the_text_variables_that_a_client_replaced() {
        use kelvin_api::kiapi::common::commands as cmd;
        use kelvin_api::kiapi::common::project as cp;
        use kelvin_api::kiapi::common::types as ct;
        use kelvin_api::server::{request_bytes, response_status_code};
        use kelvin_engine::core::Call;
        let (directory, mut s) = board_copy("api-variables");
        let engine = s.engine.as_mut().unwrap();
        engine.apply_batch(&[Call { command: "text_variables.set".into(), args: serde_json::json!({ "variables": { "MINE": "kept" }, "validate": false }) }]).unwrap();
        engine.save_project().unwrap();
        let project = directory.join("pic_programmer.kicad_pro");
        let (token, path) = started_api(&mut s);
        let client = persistent_client(&path);
        let document = ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypeProject as i32, project: None, identifier: None };
        let variables = cp::TextVariables { variables: [("THEIRS".to_owned(), "new".to_owned())].into_iter().collect() };
        let reply = client.request(&mut s, request_bytes(&token, "script", &cmd::SetTextVariables { document: Some(document), variables: Some(variables), merge_mode: ct::MapMergeMode::MmmReplace as i32 }));
        assert_eq!(response_status_code(&reply), Some(kelvin_api::kiapi::common::ApiStatusCode::AsOk as i32));
        assert!(!std::fs::read_to_string(&project).unwrap().contains("MINE"), "the replace wrote the project file");
        s.run(super::Action::RestoreDiscarded);
        assert!(std::fs::read_to_string(&project).unwrap().contains("MINE"), "the project file holds the variable again");
        drop(client);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn contract_a_recovery_copy_of_a_design_edited_while_it_was_written_does_not_count() {
        use std::task::Poll;
        use kelvin_engine::core::Call;
        let (directory, mut s) = board_copy("api-stale-copy");
        let footprint = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid.to_string();
        let nudge = |s: &mut crate::shell::State| s.engine_call(Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint.clone()], "dx": 1_000_000, "dy": 0 }) });
        nudge(&mut s);
        let mut copy = crate::autosave::RecoveryCopy::default();
        assert_eq!(s.recovery_copy(&mut copy, false), Poll::Pending, "the copy is written off the frame thread");
        nudge(&mut s);
        s.finish_autosave_for_test();
        assert_eq!(s.recovery_copy(&mut copy, false), Poll::Pending, "the later edit needs its own copy");
        s.finish_autosave_for_test();
        assert_eq!(s.recovery_copy(&mut copy, false), Poll::Ready(true));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_taken_socket_leaves_the_api_off_and_says_why() {
        let path = super::socket_path().expect("a socket path");
        let _first = kelvin_api::nng::RequestServer::bind(&path).expect("the first instance binds");
        let mut s = crate::shell::State::blank();
        s.start_api(std::sync::Arc::new(|| {}), Ok(path.clone()));
        assert!(s.api_socket().is_none());
        let notice = s.ui.toasts.last().expect("a notice");
        assert_eq!((notice.title.as_str(), notice.detail.as_str()), ("API server is off", super::SOCKET_TAKEN));
        let _ = std::fs::remove_file(path);
    }

    pub(super) fn started_api(s: &mut crate::shell::State) -> (String, std::path::PathBuf) {
        s.waker = Some(std::sync::Arc::new(|| {}));
        s.ui.common.api_enable_server = true;
        s.sync_api_server();
        let socket = s.api_socket().expect("the API server of the app starts");
        let token = s.api_token().expect("the session has a token");
        (token, std::path::PathBuf::from(socket.strip_prefix("ipc://").expect("an ipc url")))
    }

    #[test]
    fn the_token_survives_a_document_switch() {
        let (directory, mut s) = board_copy("api-token-switch");
        let (token, _) = started_api(&mut s);
        let (other_directory, mut other) = board_copy("api-token-other");
        s.engine = other.engine.take();
        let switched = s.api_token().expect("the session has a token");
        assert_eq!(switched, token, "one token for the life of the server");
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&other_directory);
    }

    #[test]
    fn a_session_cannot_edit_the_project_in_front_if_it_is_another() {
        use kelvin_api::kiapi::board::commands as bc;
        use kelvin_api::kiapi::common::ApiStatusCode;
        use kelvin_api::kiapi::common::commands as cmd;
        use kelvin_api::kiapi::common::types as ct;
        use kelvin_api::server::{bad_request, failure_bytes, request_bytes, response_status_code};
        let (directory, mut s) = board_copy("api-session-front-a");
        let (token, path) = started_api(&mut s);
        let footprint = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].uuid;
        let bound = super::project_name(&super::project_key(s.engine.as_ref().unwrap()));
        let client = persistent_client(&path);
        let reply = client.request(&mut s, request_bytes(&token, "test", &cmd::Ping {}));
        assert_eq!(response_status_code(&reply), Some(ApiStatusCode::AsOk as i32), "the first request binds the session");
        let (other_directory, mut other) = board_copy("api-session-front-b");
        super::super::workspace::park_and_add(&mut s);
        s.engine = other.engine.take();
        let start = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].pos;
        let board = ct::DocumentSpecifier {
            r#type: ct::DocumentType::DoctypePcb as i32,
            project: None,
            identifier: Some(ct::document_specifier::Identifier::BoardFilename("pic_programmer.kicad_pcb".to_owned())),
        };
        let header = Some(ct::ItemHeader { document: Some(board), container: None, field_mask: None });
        let reply = client.request(
            &mut s,
            request_bytes(
                &token,
                "test",
                &bc::KelvinMoveItems {
                    header,
                    items: vec![ct::Kiid { value: footprint.to_string() }],
                    delta: Some(ct::Vector2 { x_nm: 1_000_000, y_nm: 0 }),
                },
            ),
        );
        let refusal = format!("this session belongs to {bound}, which is not in front; switch back to it");
        assert_eq!(reply, failure_bytes(&token, bad_request(refusal)));
        assert_eq!(
            s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.footprints[0].pos,
            start,
            "the project in front is unchanged"
        );
        drop(client);
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&other_directory);
    }

    #[test]
    fn a_commit_begun_before_a_document_switch_answers_that_its_project_was_closed() {
        use kelvin_api::kiapi::common::ApiStatusCode;
        use kelvin_api::kiapi::common::commands as cmd;
        use kelvin_api::kiapi::common::types as ct;
        use kelvin_api::server::{bad_request, failure_bytes, request_bytes, response_message, response_status_code};
        let (directory, mut s) = board_copy("api-commit-switch-a");
        let (token, path) = started_api(&mut s);
        let client = persistent_client(&path);
        let board = ct::DocumentSpecifier {
            r#type: ct::DocumentType::DoctypePcb as i32,
            project: None,
            identifier: Some(ct::document_specifier::Identifier::BoardFilename("pic_programmer.kicad_pcb".to_owned())),
        };
        let header = || Some(ct::ItemHeader { document: Some(board.clone()), container: None, field_mask: None });
        let reply = client.request(&mut s, request_bytes(&token, "script", &cmd::BeginCommit { header: header() }));
        assert_eq!(response_status_code(&reply), Some(ApiStatusCode::AsOk as i32));
        let id = response_message::<cmd::BeginCommitResponse>(&reply).expect("the response unpacks").id.expect("a commit id");
        let (other_directory, mut other) = board_copy("api-commit-switch-b");
        s.engine = other.engine.take();
        let reply = client.request(
            &mut s,
            request_bytes(
                &token,
                "script",
                &cmd::EndCommit { header: header(), id: Some(id), action: cmd::CommitAction::CmaCommit as i32, message: "late".to_owned() },
            ),
        );
        assert_eq!(reply, failure_bytes(&token, bad_request("the project of this session was closed")));
        drop(client);
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&other_directory);
    }
}

#[cfg(test)]
#[path = "api_host_practice_tests.rs"]
mod practice_tests;
