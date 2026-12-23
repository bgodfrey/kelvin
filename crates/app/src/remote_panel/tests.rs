use std::path::PathBuf;

use kelvin_engine::oauth::token_store::{MemorySecretBackend, SecureTokenStore};
use kelvin_engine::project::library_table::{LibraryTable, LibraryTableType};
use kelvin_engine::remote_provider::client::RemoteProviderClient;
use kelvin_engine::remote_provider::settings::RemoteProviderSettings;
use kelvin_engine::remote_provider::symbol_import::SymbolDownloadManager;
use kelvin_engine::sch::items::base64_encode;
use serde_json::{Value, json};

use super::{Command, Phase, RemotePanel};
use crate::remote_symbols::scenes::entry;
use crate::remote_symbols::tests::{PROVIDER, missing_browser, signed_in_provider};
use crate::shell::State;

fn panel(s: &State) -> &RemotePanel {
    s.remote_panel.as_ref().expect("open")
}

fn offline_downloads() -> SymbolDownloadManager {
    SymbolDownloadManager::with_handler(Box::new(|_| Err("no network in a test".to_owned())))
}

pub(super) fn opened(name: &str, client: fn() -> RemoteProviderClient, global: bool) -> (State, PathBuf, String) {
    let directory = crate::test_ref::scratch(name);
    let mut s = State::blank();
    let mut settings = RemoteProviderSettings::default();
    settings.providers.push(entry(PROVIDER, "", "", "signed_out"));
    settings.last_used_provider_id = settings.providers[0].provider_id.clone();
    settings.destination_dir = directory.join("libs").to_string_lossy().into_owned();
    settings.library_prefix = "acme".to_owned();
    settings.add_to_global_table = global;
    let id = settings.providers[0].provider_id.clone();
    crate::remote_symbols::store(&mut s.ui.eeschema, &settings);
    s.open_remote_panel_with(SecureTokenStore::new(Box::new(MemorySecretBackend::default())));
    let open = s.remote_panel.as_mut().unwrap();
    open.client = client;
    open.downloader = offline_downloads;
    open.browser = missing_browser;
    open.project_dir = Some(directory.join("project"));
    open.settings_dir = Some(directory.join("settings"));
    std::fs::create_dir_all(directory.join("project")).unwrap();
    std::fs::create_dir_all(directory.join("settings")).unwrap();
    (s, directory, id)
}

fn shown(name: &str, client: fn() -> RemoteProviderClient, global: bool) -> (State, PathBuf, String) {
    let (mut s, directory, id) = opened(name, client, global);
    s.remote_panel_show();
    s.remote_panel_loaded();
    s.remote_panel.as_mut().unwrap().commands.clear();
    (s, directory, id)
}

fn ask(s: &mut State, command: &str, parameters: Value, data: &str) -> Vec<Value> {
    let open = s.remote_panel.as_ref().unwrap();
    let raw = json!({ "version": 1, "session_id": open.session.id, "message_id": 5, "command": command, "parameters": parameters, "data": data }).to_string();
    s.remote_panel_page_message(&raw);
    std::mem::take(&mut s.remote_panel.as_mut().unwrap().commands)
        .into_iter()
        .map(|command| match command {
            Command::Post(envelope) => envelope,
            other => json!({ "command": format!("{other:?}") }),
        })
        .collect()
}

fn symbol_payload(name: &str) -> String {
    format!(
        "(kicad_symbol_lib (version 20220914) (generator kicad_symbol_editor)\n  (symbol \"{name}\" (in_bom yes) (on_board yes)\n    (property \"Reference\" \"R\" (at 0 0 0) (effects (font (size 1.27 1.27))))\n    (property \"Value\" \"{name}\" (at 0 0 0) (effects (font (size 1.27 1.27))))\n    (property \"Footprint\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Datasheet\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))\n  )\n)\n"
    )
}

fn download_symbol(s: &mut State, mode: &str) -> Vec<Value> {
    let parameters = json!({ "content_type": "KICAD_SYMBOL_V1", "name": "R", "library": "Device", "mode": mode });
    ask(s, "DL_SYMBOL", parameters, &base64_encode(symbol_payload("R").as_bytes()))
}

#[test]
fn the_panel_opens_without_a_web_view_and_sends_nothing_before_the_user_asks() {
    let (mut s, _directory, _) = opened("idle", || panic!("no request before the user asks"), false);
    let open = panel(&s);
    assert_eq!((open.phase, open.web, open.commands.len(), open.selected), (Phase::Idle, false, 0, Some(0)));
    assert!(!s.remote_panel_poll());
    s.toggle_remote_panel();
    assert!(s.remote_panel.is_none());
}

#[test]
fn a_symbol_from_the_page_lands_in_the_project_libraries_or_in_the_global_ones_as_the_settings_say() {
    let (mut s, directory, _) = shown("project-table", signed_in_provider, false);
    let replies = download_symbol(&mut s, "SAVE");
    assert_eq!((replies[0]["status"].as_str(), replies[0]["response_to"].as_i64()), (Some("OK"), Some(5)), "{replies:?}");
    let library = directory.join("libs/symbols/acme_device.kicad_sym");
    assert!(library.is_file());
    let table = LibraryTable::read(&directory.join("project/sym-lib-table"), LibraryTableType::Symbol).unwrap();
    assert_eq!((table.rows.len(), table.rows[0].nickname.as_str(), table.rows[0].uri.as_str()), (1, "acme_device", library.to_string_lossy().replace('\\', "/").as_str()));
    assert!(!directory.join("settings/sym-lib-table").exists());

    let (mut global, directory, _) = shown("global-table", signed_in_provider, true);
    assert_eq!(download_symbol(&mut global, "SAVE")[0]["status"], "OK");
    assert!(directory.join("settings/sym-lib-table").is_file() && !directory.join("project/sym-lib-table").exists());
}
