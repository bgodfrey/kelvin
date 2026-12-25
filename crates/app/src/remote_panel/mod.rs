// Port of KiCad 10.0.8 eeschema/widgets/panel_remote_symbol.cpp: the provider choice, the reload and configure buttons, the session with the provider page, the sign-in and the sign-out, and the placement of a downloaded symbol.
// Forced by wry: the page is a child window of the Windows window; `host` creates it only when the user asks for a provider page and never in tests or scenes. Other systems show the placeholder.

mod view;

#[cfg(windows)]
pub mod host;
pub mod scenes;
#[cfg(all(test, windows))]
mod interactive;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
#[cfg(not(test))]
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kelvin_engine::oauth::token_store::{MemorySecretBackend, OauthTokenSet, SecureTokenStore};
use kelvin_engine::project::library_table::LibraryTableType;
use kelvin_engine::project::start_wizard::table_file_name;
use kelvin_engine::remote_provider::client::RemoteProviderClient;
use kelvin_engine::remote_provider::metadata::RemoteProviderMetadata;
use kelvin_engine::remote_provider::rpc::{Handled, LoginRequest, Session, Source};
use kelvin_engine::remote_provider::settings::RemoteProviderSettings;
use kelvin_engine::remote_provider::signin::{ACCOUNT, fresh_access_token, load_access_token, revoke_stored_tokens, start_interactive_login, store_signed_in};
use kelvin_engine::remote_provider::symbol_import::{ImportJob, ImportedSymbol, LibraryRegistrar, SymbolDownloadManager, ensure_remote_library_entry, sanitize_remote_file_component};
use rune_kit::Kit;
use serde_json::{Value, json};

use crate::dialogs::{save_app_settings, session_only};
use kelvin_engine::project::user_settings_dir;
use crate::remote_symbols::{open_in_browser, settings_of, store, work};
use crate::shell::{State, View, tools};
use crate::theme::kit;
use kelvin_engine::oauth::loopback::TIMEOUT;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;

pub use view::view;

pub const TITLE: &str = "Remote symbols";
pub const REGION: &str = "remote-web";
const PROFILE_FOLDER: &str = "remote-provider-webview";

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Url(String),
    #[cfg(all(test, windows))]
    Html(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Show { profile: PathBuf, content: Content },
    Post(Value),
    ClearData,
    Hide,
}

#[cfg(not(test))]
static INBOX: Mutex<VecDeque<Option<String>>> = Mutex::new(VecDeque::new());

#[cfg(test)]
thread_local! {
    static INBOX: std::cell::RefCell<VecDeque<Option<String>>> = const { std::cell::RefCell::new(VecDeque::new()) };
}

#[cfg(all(windows, not(test)))]
fn push_inbound(message: Option<String>) {
    INBOX.lock().expect("the inbox lock is not poisoned").push_back(message);
}

#[cfg(all(windows, test))]
fn push_inbound(message: Option<String>) {
    INBOX.with_borrow_mut(|inbox| inbox.push_back(message));
}

#[cfg(not(test))]
fn take_inbound() -> Vec<Option<String>> {
    INBOX.lock().expect("the inbox lock is not poisoned").drain(..).collect()
}

#[cfg(test)]
fn take_inbound() -> Vec<Option<String>> {
    INBOX.with_borrow_mut(|inbox| inbox.drain(..).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Preparing,
    Showing,
}

pub struct Prepared {
    pub provider: RemoteProviderMetadata,
    pub page: String,
    pub refreshed: Option<OauthTokenSet>,
}

pub enum Work {
    Prepared(Result<Prepared, String>),
    LoginStarted(LoginRequest, Result<(), String>),
    SignedIn(Result<OauthTokenSet, String>),
}

pub struct Finished {
    pub provider_id: String,
    pub work: Work,
}

pub struct RemotePanel {
    pub settings: RemoteProviderSettings,
    pub selected: Option<usize>,
    pub phase: Phase,
    pub provider: Option<RemoteProviderMetadata>,
    pub session: Session,
    pub tokens: SecureTokenStore,
    pub client: fn() -> RemoteProviderClient,
    pub downloader: fn() -> SymbolDownloadManager,
    pub browser: fn(&str) -> bool,
    pub finished: Sender<Finished>,
    pub inbox: Receiver<Finished>,
    pub commands: Vec<Command>,
    pub notice: Option<(String, bool)>,
    pub project_dir: Option<PathBuf>,
    pub settings_dir: Option<PathBuf>,
    pub web: bool,
    pub menu: bool,
    pub preparing_since: Option<Instant>,
    pub kit: Kit,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn table_path(settings: &RemoteProviderSettings, project_dir: Option<&PathBuf>, settings_dir: Option<&PathBuf>, table_type: LibraryTableType) -> Option<PathBuf> {
    let directory = if settings.add_to_global_table { settings_dir } else { project_dir }?;
    Some(directory.join(table_file_name(table_type)))
}

impl RemotePanel {
    pub fn selected_entry(&self) -> Option<&kelvin_engine::remote_provider::settings::RemoteProviderEntry> {
        self.selected.and_then(|at| self.settings.providers.get(at))
    }

    fn profile(&self, provider_id: &str) -> Option<PathBuf> {
        self.settings_dir.as_ref().map(|directory| directory.join(PROFILE_FOLDER).join(sanitize_remote_file_component(provider_id, "provider", true)))
    }

    fn registrar(&self) -> LibraryRegistrar {
        let (settings, project_dir, settings_dir) = (self.settings.clone(), self.project_dir.clone(), self.settings_dir.clone());
        Box::new(move |table_type, path, nickname| {
            let table = table_path(&settings, project_dir.as_ref(), settings_dir.as_ref(), table_type).ok_or_else(|| "Unable to access the library table.".to_owned())?;
            ensure_remote_library_entry(&table, table_type, nickname, &path.to_string_lossy())
        })
    }

    pub fn handle_message(&mut self, raw: &str) -> Handled {
        let variables: BTreeMap<String, String> = self.project_dir.iter().map(|dir| ("KIPRJMOD".to_owned(), dir.to_string_lossy().into_owned())).collect();
        let mut job = ImportJob { downloader: (self.downloader)(), settings: self.settings.clone(), variables, registrar: Some(self.registrar()) };
        let provider_id = self.selected_entry().map(|entry| entry.provider_id.clone()).unwrap_or_default();
        let source = Source { provider_id, provider: self.provider.clone() };
        let (client, tokens) = (self.client, &mut self.tokens);
        let mut authenticated = || source.provider.as_ref().is_some_and(|provider| !load_access_token(&client(), tokens, &source.provider_id, provider, now()).is_empty());
        self.session.handle(raw, &source, &mut authenticated, &mut job)
    }

    fn post(&mut self, envelope: Value) {
        self.commands.push(Command::Post(envelope));
    }
}

impl State {
    pub fn toggle_remote_panel(&mut self) {
        if self.remote_panel.is_some() {
            self.close_remote_panel();
        } else {
            self.open_remote_panel();
        }
        self.ui.eeschema.aui_remote_symbol_show = self.remote_panel.is_some();
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
    }

    pub fn restore_remote_panel(&mut self) {
        if self.ui.eeschema.aui_remote_symbol_show && self.remote_panel.is_none() {
            self.open_remote_panel();
        }
    }

    pub fn open_remote_panel(&mut self) {
        let tokens = if session_only() { SecureTokenStore::new(Box::new(MemorySecretBackend::default())) } else { SecureTokenStore::platform() };
        self.open_remote_panel_with(tokens);
    }

    pub fn open_remote_panel_with(&mut self, tokens: SecureTokenStore) {
        let project_dir = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent()).map(std::path::Path::to_path_buf);
        let (finished, inbox) = channel();
        let mut panel = RemotePanel {
            settings: RemoteProviderSettings::default(),
            selected: None,
            phase: Phase::Idle,
            provider: None,
            session: Session::default(),
            tokens,
            client: RemoteProviderClient::default,
            downloader: SymbolDownloadManager::default,
            browser: open_in_browser,
            finished,
            inbox,
            commands: Vec::new(),
            notice: None,
            project_dir,
            settings_dir: if session_only() { None } else { user_settings_dir() },
            web: cfg!(windows) && !session_only(),
            menu: false,
            preparing_since: None,
            kit: kit(&self.theme.c),
        };
        panel.settings = settings_of(&self.ui.eeschema);
        panel.selected = panel.settings.providers.iter().position(|entry| entry.provider_id == panel.settings.last_used_provider_id).or((!panel.settings.providers.is_empty()).then_some(0));
        self.remote_panel = Some(Box::new(panel));
    }

    pub fn close_remote_panel(&mut self) {
        self.remote_panel = None;
    }

    fn panel(&mut self) -> &mut RemotePanel {
        self.remote_panel.as_mut().expect("the remote symbol panel is open")
    }

    pub fn remote_panel_providers_changed(&mut self) {
        let settings = settings_of(&self.ui.eeschema);
        let Some(panel) = self.remote_panel.as_mut() else { return };
        let keep = panel.selected_entry().map(|entry| entry.provider_id.clone());
        panel.settings = settings;
        panel.selected = keep.and_then(|id| panel.settings.providers.iter().position(|entry| entry.provider_id == id)).or((!panel.settings.providers.is_empty()).then_some(0));
        if panel.selected.is_none() {
            panel.phase = Phase::Idle;
            panel.preparing_since = None;
            panel.provider = None;
            panel.commands.push(Command::Hide);
        }
    }

    pub fn remote_panel_choose(&mut self, at: usize) {
        let showing = {
            let panel = self.panel();
            if at >= panel.settings.providers.len() {
                return;
            }
            panel.selected = Some(at);
            panel.menu = false;
            panel.notice = None;
            panel.settings.last_used_provider_id = panel.settings.providers[at].provider_id.clone();
            panel.phase == Phase::Showing
        };
        let settings = self.panel().settings.clone();
        store(&mut self.ui.eeschema, &settings);
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
        if showing {
            self.remote_panel_show();
        }
    }

    pub fn remote_panel_show(&mut self) {
        let panel = self.panel();
        let Some(entry) = panel.selected_entry().cloned() else { return };
        if panel.phase == Phase::Preparing {
            return;
        }
        panel.phase = Phase::Preparing;
        panel.preparing_since = Some(Instant::now());
        panel.notice = None;
        let stored = panel.tokens.load_tokens(&entry.provider_id, ACCOUNT);
        let (client, finished) = (panel.client, panel.finished.clone());
        work(move || {
            let client = client();
            let prepared = (|| {
                let provider = client.discover_provider(&entry.metadata_url).map_err(|error| if error.message.is_empty() { "Unable to load remote provider metadata.".to_owned() } else { error.message })?;
                let (token, refreshed) = fresh_access_token(&client, stored, &provider, now());
                let nonce = (!token.is_empty() && !provider.session_bootstrap_url.is_empty()).then(|| client.exchange_bootstrap_nonce(&provider, &token).ok()).flatten();
                Ok(Prepared { page: nonce.unwrap_or_else(|| provider.panel_url.clone()), provider, refreshed })
            })();
            let _ = finished.send(Finished { provider_id: entry.provider_id, work: Work::Prepared(prepared) });
        });
        self.remote_panel_poll();
    }

    pub fn remote_panel_cancel(&mut self) {
        if let Some(panel) = self.remote_panel.as_mut().filter(|panel| panel.phase == Phase::Preparing) {
            panel.phase = Phase::Idle;
            panel.preparing_since = None;
            panel.notice = None;
        }
    }

    pub fn remote_panel_configure(&mut self) {
        self.open_remote_symbols();
    }

    pub fn remote_panel_menu(&mut self, open: bool) {
        self.panel().menu = open;
    }

    pub fn remote_panel_poll(&mut self) -> bool {
        let Some(panel) = self.remote_panel.as_mut() else { return false };
        let mut changed = false;
        let mut finished = Vec::new();
        while let Ok(work) = panel.inbox.try_recv() {
            finished.push(work);
        }
        for Finished { provider_id, work } in finished {
            changed = true;
            self.remote_panel_finished(provider_id, work);
        }
        if self.remote_panel.is_some() {
            for inbound in take_inbound() {
                changed = true;
                match inbound {
                    Some(raw) => self.remote_panel_page_message(&raw),
                    None => self.remote_panel_loaded(),
                }
            }
        }
        changed
    }

    fn remote_panel_finished(&mut self, provider_id: String, work: Work) {
        let panel = self.panel();
        let current = panel.selected_entry().is_some_and(|entry| entry.provider_id == provider_id);
        match work {
            Work::Prepared(result) => {
                if !current || panel.phase != Phase::Preparing {
                    return;
                }
                panel.preparing_since = None;
                match result {
                    Ok(prepared) => {
                        if let Some(refreshed) = prepared.refreshed {
                            panel.tokens.store_tokens(&provider_id, ACCOUNT, &refreshed);
                        }
                        panel.provider = Some(prepared.provider);
                        panel.phase = Phase::Showing;
                        if let Some(profile) = panel.profile(&provider_id).filter(|_| panel.web) {
                            panel.commands.push(Command::Show { profile, content: Content::Url(prepared.page) });
                        }
                    }
                    Err(message) => {
                        panel.phase = Phase::Idle;
                        panel.notice = Some((message, true));
                    }
                }
            }
            Work::LoginStarted(request, Ok(())) => {
                let reply = panel.session.reply(&request.command, request.message_id, json!({ "authenticated": false, "started": true }));
                panel.post(reply);
            }
            Work::LoginStarted(request, Err(message)) => {
                let reply = panel.session.error(&request.command, request.message_id, "LOGIN_FAILED", &message);
                panel.post(reply);
                panel.notice = Some((message, true));
            }
            Work::SignedIn(result) => {
                let stored = match result {
                    Ok(tokens) => store_signed_in(&mut panel.tokens, &provider_id, tokens),
                    Err(message) => Err(message),
                };
                match stored {
                    Ok(()) => {
                        if let Some(entry) = panel.settings.providers.iter_mut().find(|entry| entry.provider_id == provider_id) {
                            entry.last_account_label = ACCOUNT.to_owned();
                            entry.last_auth_status = "signed_in".to_owned();
                        }
                        let settings = panel.settings.clone();
                        store(&mut self.ui.eeschema, &settings);
                        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
                        if current {
                            panel_reload(self);
                        }
                    }
                    Err(message) => panel.notice = Some((message, true)),
                }
            }
        }
    }

    pub fn remote_panel_loaded(&mut self) {
        let Some(panel) = self.remote_panel.as_mut() else { return };
        let begin = panel.session.begin();
        panel.post(begin);
    }

    pub fn remote_panel_page_message(&mut self, raw: &str) {
        let Some(panel) = self.remote_panel.as_mut() else { return };
        let handled = panel.handle_message(raw);
        for reply in handled.replies {
            self.panel().post(reply);
        }
        if let Some(request) = handled.login {
            if request.sign_out { self.remote_panel_sign_out(request) } else { self.remote_panel_sign_in(request) }
        }
        if let Some(place) = handled.place {
            let placed = self.place_downloaded_symbol(&place.symbol);
            let panel = self.panel();
            let reply = match placed {
                Ok(()) => panel.session.reply(&place.command, place.message_id, Value::Null),
                Err(message) => panel.session.error(&place.command, place.message_id, "IMPORT_FAILED", &message),
            };
            panel.post(reply);
        }
    }

    fn place_downloaded_symbol(&mut self, symbol: &ImportedSymbol) -> Result<(), String> {
        if self.ui.view != View::Schematic || self.sheets.is_none() || self.engine.is_none() {
            return Err("No schematic editor is available for placement.".to_owned());
        }
        tools::start_symbol_place(self, format!("{}:{}", symbol.nickname, symbol.symbol_name), false);
        if self.tools.active.is_none() {
            return Err("Unable to access the schematic placement tools.".to_owned());
        }
        Ok(())
    }

    fn remote_panel_sign_in(&mut self, request: LoginRequest) {
        let panel = self.panel();
        let (Some(entry), Some(provider)) = (panel.selected_entry().cloned(), panel.provider.clone()) else { return };
        let (client, browser, finished) = (panel.client, panel.browser, panel.finished.clone());
        work(move || {
            let client = client();
            let started = start_interactive_login(&client, &provider).and_then(|pending| {
                let pending = pending.ok_or_else(|| "This provider does not need a sign-in.".to_owned())?;
                if browser(&pending.authorization_url()) { Ok(pending) } else { Err("Unable to open the system browser for sign-in.".to_owned()) }
            });
            match started {
                Err(message) => {
                    let _ = finished.send(Finished { provider_id: entry.provider_id, work: Work::LoginStarted(request, Err(message)) });
                }
                Ok(pending) => {
                    let _ = finished.send(Finished { provider_id: entry.provider_id.clone(), work: Work::LoginStarted(request, Ok(())) });
                    let _ = finished.send(Finished { provider_id: entry.provider_id, work: Work::SignedIn(pending.wait_for_tokens(&client, TIMEOUT)) });
                }
            }
        });
        self.remote_panel_poll();
    }

    fn remote_panel_sign_out(&mut self, request: LoginRequest) {
        let panel = self.panel();
        let Some(at) = panel.selected.filter(|at| *at < panel.settings.providers.len()) else { return };
        let id = panel.settings.providers[at].provider_id.clone();
        let stored = panel.tokens.load_tokens(&id, ACCOUNT);
        if !panel.tokens.delete_tokens(&id, ACCOUNT) {
            let reply = panel.session.error(&request.command, request.message_id, "SIGN_OUT_FAILED", "Failed to delete stored remote provider tokens.");
            panel.post(reply);
            return;
        }
        if let (Some(stored), Some(provider)) = (stored, panel.provider.clone()) {
            let client = panel.client;
            work(move || revoke_stored_tokens(&client(), &provider, &stored));
        }
        panel.commands.push(Command::ClearData);
        let entry = &mut panel.settings.providers[at];
        entry.last_account_label.clear();
        entry.last_auth_status = "signed_out".to_owned();
        let settings = panel.settings.clone();
        store(&mut self.ui.eeschema, &settings);
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
        panel_reload(self);
        let panel = self.panel();
        let reply = panel.session.reply(&request.command, request.message_id, json!({ "authenticated": false, "signed_out": true }));
        panel.post(reply);
    }
}

fn panel_reload(s: &mut State) {
    s.panel().phase = Phase::Idle;
    s.remote_panel_show();
}

pub fn poll(s: &mut State) -> bool {
    s.remote_panel_poll()
}
