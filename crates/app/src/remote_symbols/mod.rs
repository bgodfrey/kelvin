// Port of KiCad 10.0.8 eeschema/dialogs/dialog_remote_symbol_config.cpp (the provider list, Add / Update, Remove, Refresh Metadata, Sign Out, destination, prefix, library table choice, Reset to Defaults, OK) and the sign-in and Sign Out of eeschema/widgets/panel_remote_symbol.cpp.
// Forced by Rune: the Configure button of the panel in `remote_panel` opens this form.

use crate::shell::feedback::Kind;

mod view;

pub mod scenes;
#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use kelvin_engine::io_error::IoError;
use kelvin_engine::oauth::loopback::TIMEOUT;
use kelvin_engine::oauth::token_store::{MemorySecretBackend, OauthTokenSet, SecureTokenStore};
use kelvin_engine::remote_provider::client::RemoteProviderClient;
use kelvin_engine::remote_provider::settings::{RemoteProviderEntry, RemoteProviderSettings};
use kelvin_engine::remote_provider::signin::{revoke_stored_tokens, start_interactive_login, store_signed_in};
use kelvin_engine::settings::eeschema_settings::{EeschemaSettings, new_eeschema_settings};
use rune::{FileDialogOptions, TextEdit, Tx};
use rune_kit::Kit;

use crate::dialogs::{save_app_settings, session_only};
use crate::project_manager::files::open_in_system;
use crate::shell::State;
use crate::theme::kit;

pub use view::view;

pub const TITLE: &str = "Remote symbols";
pub use kelvin_engine::remote_provider::signin::ACCOUNT;

pub enum Work {
    Refreshed(Result<String, String>),
    SignedIn(Result<OauthTokenSet, IoError>),
}

pub struct Finished {
    pub provider_id: String,
    pub work: Work,
}

pub struct RemoteSymbols {
    pub settings: RemoteProviderSettings,
    pub selected: Option<usize>,
    hovered: Option<usize>,
    pub address: TextEdit,
    pub name: TextEdit,
    pub destination: TextEdit,
    pub prefix: TextEdit,
    pub global: bool,
    pub address_error: Option<String>,
    pub row_notice: Option<(String, bool)>,
    pub destination_error: Option<String>,
    pub prefix_error: Option<String>,
    pub refreshing: bool,
    pub signing_in: bool,
    pub busy_since: Option<Instant>,
    pub project_dir: Option<PathBuf>,
    pub inbox: Option<Receiver<Finished>>,
    pub tokens: SecureTokenStore,
    pub client: fn() -> RemoteProviderClient,
    pub browser: fn(&str) -> bool,
    pub kit: Kit,
}

pub fn settings_of(values: &EeschemaSettings) -> RemoteProviderSettings {
    RemoteProviderSettings {
        providers: values.remote_symbols_providers.iter().filter_map(|json| RemoteProviderEntry::from_json(json).ok()).collect(),
        last_used_provider_id: values.remote_symbols_last_used_provider_id.clone(),
        destination_dir: values.remote_symbols_destination_dir.clone(),
        library_prefix: values.remote_symbols_library_prefix.clone(),
        add_to_global_table: values.remote_symbols_add_to_global_table,
    }
}

pub(crate) fn store(values: &mut EeschemaSettings, settings: &RemoteProviderSettings) {
    values.remote_symbols_providers = settings.providers.iter().map(|entry| entry.to_json()).collect();
    values.remote_symbols_last_used_provider_id = settings.last_used_provider_id.clone();
    values.remote_symbols_destination_dir = settings.destination_dir.clone();
    values.remote_symbols_library_prefix = settings.library_prefix.clone();
    values.remote_symbols_add_to_global_table = settings.add_to_global_table;
}

fn panel(s: &mut State) -> &mut RemoteSymbols {
    s.remote_symbols.as_mut().expect("the remote symbol settings are open")
}

pub(crate) fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest).to_owned()
}

pub fn title_of(entry: &RemoteProviderEntry) -> String {
    if entry.display_name_override.is_empty() { host_of(&entry.metadata_url) } else { entry.display_name_override.clone() }
}

pub fn signed_in(entry: &RemoteProviderEntry) -> bool {
    entry.last_auth_status == "signed_in"
}

pub fn status_of(entry: &RemoteProviderEntry) -> String {
    match entry.last_auth_status.as_str() {
        "signed_in" if entry.last_account_label.is_empty() || entry.last_account_label == ACCOUNT => "Signed in".to_owned(),
        "signed_in" => format!("Signed in as {}", entry.last_account_label),
        "signed_out" | "" => "Not signed in".to_owned(),
        "expired" => "Session expired".to_owned(),
        other => {
            let mut words = other.replace('_', " ");
            if let Some(first) = words.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            words
        }
    }
}

pub(crate) fn open_in_browser(url: &str) -> bool {
    !rune::is_headless() && open_in_system(url.as_ref())
}

pub(crate) fn work(run: impl FnOnce() + Send + 'static) {
    if session_only() {
        run();
    } else {
        kelvin_engine::threads::run_on_thread_or_here("kelvin-remote-provider", run);
    }
}

impl RemoteSymbols {
    pub fn busy(&self) -> bool {
        self.refreshing || self.signing_in
    }

    pub fn prefix_hint(&self) -> String {
        let prefix = &self.prefix.text;
        if prefix.is_empty() {
            "Libraries are named with the endings _symbols, _fp and _3d.".to_owned()
        } else {
            format!("Creates {prefix}_symbols, {prefix}_fp, {prefix}_3d and so on.")
        }
    }

    fn selected_entry(&self) -> Option<&RemoteProviderEntry> {
        self.selected.and_then(|at| self.settings.providers.get(at))
    }

    fn apply(&mut self, settings: RemoteProviderSettings) {
        self.destination.replace_text(&settings.destination_dir);
        self.prefix.replace_text(&settings.library_prefix);
        self.global = settings.add_to_global_table;
        self.settings = settings;
        self.selected = (!self.settings.last_used_provider_id.is_empty()).then(|| self.settings.providers.iter().position(|entry| entry.provider_id == self.settings.last_used_provider_id)).flatten();
        if self.selected.is_none() && !self.settings.providers.is_empty() {
            self.selected = Some(0);
        }
        self.edit_selected();
    }

    fn edit_selected(&mut self) {
        let name = self.selected_entry().map(|entry| entry.display_name_override.clone()).unwrap_or_default();
        self.name.replace_text(&name);
    }
}

impl State {
    pub fn open_remote_symbols(&mut self) {
        let tokens = if session_only() { SecureTokenStore::new(Box::new(MemorySecretBackend::default())) } else { SecureTokenStore::platform() };
        self.open_remote_symbols_with(tokens);
    }

    pub fn open_remote_symbols_with(&mut self, tokens: SecureTokenStore) {
        let project_dir = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent()).map(Path::to_path_buf);
        let mut dialog = RemoteSymbols {
            settings: RemoteProviderSettings::default(),
            selected: None,
            hovered: None,
            address: TextEdit::new(""),
            name: TextEdit::new(""),
            destination: TextEdit::new(""),
            prefix: TextEdit::new(""),
            global: false,
            address_error: None,
            row_notice: None,
            destination_error: None,
            prefix_error: None,
            refreshing: false,
            signing_in: false,
            busy_since: None,
            project_dir,
            inbox: None,
            tokens,
            client: RemoteProviderClient::default,
            browser: open_in_browser,
            kit: kit(&self.theme.c),
        };
        dialog.apply(settings_of(&self.ui.eeschema));
        self.remote_symbols = Some(Box::new(dialog));
        self.ui.palette_open = false;
    }

    pub fn close_remote_symbols(&mut self) {
        self.remote_symbols = None;
    }

    pub fn remote_symbols_select(&mut self, at: usize) {
        let dialog = panel(self);
        if dialog.busy() || dialog.selected == Some(at) || at >= dialog.settings.providers.len() {
            return;
        }
        dialog.selected = Some(at);
        dialog.row_notice = None;
        dialog.edit_selected();
    }

    pub fn remote_symbols_name_edited(&mut self) {
        let dialog = panel(self);
        let name = dialog.name.text.trim().to_owned();
        if let Some(entry) = dialog.selected.and_then(|at| dialog.settings.providers.get_mut(at)) {
            entry.display_name_override = name;
        }
    }

    pub fn remote_symbols_add(&mut self) {
        let dialog = panel(self);
        if dialog.busy() {
            return;
        }
        let address = dialog.address.text.trim().to_owned();
        if address.is_empty() {
            dialog.address_error = Some("Enter the address of the provider.".to_owned());
            return;
        }
        dialog.address_error = None;
        dialog.row_notice = None;
        let known = dialog.settings.find_provider_by_metadata_url(&address).map(|entry| entry.provider_id.clone());
        let id = match known {
            Some(id) => id,
            None => {
                let provider = dialog.settings.upsert_provider(&address);
                provider.metadata_url = address;
                provider.provider_id.clone()
            }
        };
        dialog.settings.last_used_provider_id = id.clone();
        dialog.selected = dialog.settings.providers.iter().position(|entry| entry.provider_id == id);
        dialog.edit_selected();
        dialog.address.replace_text("");
        self.remote_symbols_refresh();
    }

    pub fn remote_symbols_remove(&mut self) {
        let dialog = panel(self);
        if dialog.busy() {
            return;
        }
        let Some(at) = dialog.selected.filter(|at| *at < dialog.settings.providers.len()) else { return };
        let removed = dialog.settings.providers.remove(at).provider_id;
        if dialog.settings.last_used_provider_id == removed {
            dialog.settings.last_used_provider_id.clear();
        }
        dialog.selected = dialog.settings.providers.len().checked_sub(1).map(|last| at.min(last));
        dialog.row_notice = None;
        dialog.edit_selected();
    }

    pub fn remote_symbols_refresh(&mut self) {
        let dialog = panel(self);
        let Some(provider) = dialog.selected_entry().cloned() else { return };
        if dialog.busy() {
            return;
        }
        dialog.refreshing = true;
        dialog.busy_since = Some(Instant::now());
        dialog.row_notice = None;
        let (tx, rx) = channel();
        dialog.inbox = Some(rx);
        let client = dialog.client;
        work(move || {
            let result = client().discover_provider(&provider.metadata_url).map(|metadata| metadata.provider_name).map_err(|error| error.message);
            let _ = tx.send(Finished { provider_id: provider.provider_id, work: Work::Refreshed(result) });
        });
        self.remote_symbols_drain();
    }

    pub fn remote_symbols_sign_in(&mut self) {
        let dialog = panel(self);
        let Some(provider) = dialog.selected_entry().cloned() else { return };
        if dialog.busy() {
            return;
        }
        dialog.signing_in = true;
        dialog.busy_since = Some(Instant::now());
        dialog.row_notice = Some(("Finish signing in in your browser. The sign-in stops after 2 minutes.".to_owned(), false));
        let (tx, rx) = channel();
        dialog.inbox = Some(rx);
        let (client, browser) = (dialog.client, dialog.browser);
        work(move || {
            let client = client();
            let signed_in = (|| {
                let metadata = client.discover_provider(&provider.metadata_url).map_err(|error| error.message)?;
                let pending = start_interactive_login(&client, &metadata)?.ok_or("This provider does not need a sign-in.")?;
                if !browser(&pending.authorization_url()) {
                    return Err("Unable to open the system browser for sign-in.".into());
                }
                pending.wait_for_tokens(&client, TIMEOUT)
            })();
            let _ = tx.send(Finished { provider_id: provider.provider_id, work: Work::SignedIn(signed_in) });
        });
        self.remote_symbols_drain();
    }

    pub fn remote_symbols_cancel(&mut self) {
        let dialog = panel(self);
        if dialog.busy() {
            dialog.inbox = None;
            dialog.refreshing = false;
            dialog.signing_in = false;
            dialog.busy_since = None;
            dialog.row_notice = Some(("Canceled.".to_owned(), false));
        }
    }

    pub fn remote_symbols_sign_out(&mut self) {
        let dialog = panel(self);
        if dialog.busy() {
            return;
        }
        let Some(at) = dialog.selected.filter(|at| *at < dialog.settings.providers.len()) else { return };
        let id = dialog.settings.providers[at].provider_id.clone();
        let stored = dialog.tokens.load_tokens(&id, ACCOUNT);
        if !dialog.tokens.delete_tokens(&id, ACCOUNT) {
            dialog.row_notice = Some(("Failed to delete stored remote provider tokens.".to_owned(), true));
            return;
        }
        let provider = &mut dialog.settings.providers[at];
        provider.last_account_label.clear();
        provider.last_auth_status = "signed_out".to_owned();
        let address = provider.metadata_url.clone();
        dialog.row_notice = None;
        if let Some(stored) = stored {
            let client = dialog.client;
            work(move || {
                let client = client();
                if let Ok(metadata) = client.discover_provider(&address) {
                    revoke_stored_tokens(&client, &metadata, &stored);
                }
            });
        }
    }

    pub fn remote_symbols_reset(&mut self) {
        let dialog = panel(self);
        let defaults = RemoteProviderSettings::default();
        dialog.destination.replace_text(&defaults.destination_dir);
        dialog.prefix.replace_text(&defaults.library_prefix);
        dialog.global = defaults.add_to_global_table;
        dialog.destination_error = None;
        dialog.prefix_error = None;
    }

    pub fn remote_symbols_browse(&mut self, tx: &mut Tx) {
        let dialog = panel(self);
        let typed = dialog.destination.text.clone();
        let project = dialog.project_dir.clone();
        let expanded = project.as_ref().map_or_else(|| typed.clone(), |dir| typed.replace("${KIPRJMOD}", &dir.to_string_lossy()));
        let start = Some(PathBuf::from(expanded)).filter(|path| !typed.is_empty() && path.is_dir()).or(project);
        let options = FileDialogOptions { title: "Select destination directory".into(), directory: start, ..FileDialogOptions::default() };
        tx.open_folder(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.remote_symbols_choose_destination(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub fn remote_symbols_choose_destination(&mut self, path: &Path) {
        let dialog = panel(self);
        let chosen = match dialog.project_dir.as_ref().and_then(|root| path.strip_prefix(root).ok()) {
            Some(relative) if relative.as_os_str().is_empty() => "${KIPRJMOD}".to_owned(),
            Some(relative) => format!("${{KIPRJMOD}}/{}", relative.to_string_lossy()),
            None => path.to_string_lossy().into_owned(),
        };
        dialog.destination.replace_text(chosen.replace('\\', "/"));
        dialog.destination_error = None;
    }

    pub fn remote_symbols_global(&mut self, global: bool) {
        panel(self).global = global;
    }

    pub fn remote_symbols_ok(&mut self) {
        let dialog = panel(self);
        let destination = dialog.destination.text.trim().to_owned();
        let prefix = dialog.prefix.text.trim().to_owned();
        dialog.destination_error = destination.is_empty().then(|| "Choose a folder for the downloaded libraries.".to_owned());
        dialog.prefix_error = prefix.is_empty().then(|| "Enter a library prefix.".to_owned());
        if dialog.destination_error.is_some() || dialog.prefix_error.is_some() {
            return;
        }
        dialog.settings.destination_dir = destination;
        dialog.settings.library_prefix = prefix;
        dialog.settings.add_to_global_table = dialog.global;
        let settings = dialog.settings.clone();
        store(&mut self.ui.eeschema, &settings);
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
        self.remote_symbols = None;
        self.remote_panel_providers_changed();
    }

    pub fn remote_symbols_drain(&mut self) -> bool {
        let Some(dialog) = self.remote_symbols.as_mut() else { return false };
        let Some(inbox) = dialog.inbox.as_ref() else { return false };
        let finished = match inbox.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
            Ok(finished) => Some(finished),
        };
        dialog.inbox = None;
        dialog.refreshing = false;
        dialog.signing_in = false;
        dialog.busy_since = None;
        let Some(Finished { provider_id, work }) = finished else { return true };
        let Some(at) = dialog.settings.providers.iter().position(|entry| entry.provider_id == provider_id) else { return true };
        let notice = match work {
            Work::Refreshed(Ok(name)) => {
                let entry = &mut dialog.settings.providers[at];
                if entry.display_name_override.is_empty() {
                    entry.display_name_override = name;
                }
                if dialog.selected == Some(at) {
                    dialog.edit_selected();
                }
                ("Details refreshed from the provider.".to_owned(), false)
            }
            Work::SignedIn(Ok(tokens)) => match store_signed_in(&mut dialog.tokens, &provider_id, tokens) {
                Ok(()) => {
                    let entry = &mut dialog.settings.providers[at];
                    entry.last_account_label = ACCOUNT.to_owned();
                    entry.last_auth_status = "signed_in".to_owned();
                    ("Signed in.".to_owned(), false)
                }
                Err(error) => (error.into(), true),
            },
            Work::SignedIn(Err(error)) => (error.into(), true),
            Work::Refreshed(Err(message)) => (message, true),
        };
        dialog.row_notice = Some(notice);
        true
    }
}

pub fn poll(s: &mut State) -> bool {
    s.remote_symbols_drain()
}
