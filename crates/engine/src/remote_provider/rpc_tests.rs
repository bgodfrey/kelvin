use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use super::metadata::{AuthMetadata, AuthType, RemoteProviderMetadata};
use super::rpc::{Handled, Session, Source, post_message_script};
use super::settings::RemoteProviderSettings;
use super::symbol_import::{ImportJob, SymbolDownloadManager};
use crate::project::library_table::LibraryTableType;
use crate::sch::items::base64_encode;
use crate::sch::field::FieldId;
use crate::sch::parse_symbol_lib;

fn symbol_payload(name: &str) -> String {
    format!(
        "(kicad_symbol_lib (version 20220914) (generator kicad_symbol_editor)\n  (symbol \"{name}\" (in_bom yes) (on_board yes)\n    (property \"Reference\" \"R\" (at 0 0 0) (effects (font (size 1.27 1.27))))\n    (property \"Value\" \"{name}\" (at 0 0 0) (effects (font (size 1.27 1.27))))\n    (property \"Footprint\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Datasheet\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))\n  )\n)\n"
    )
}

fn job(directory: &Path) -> ImportJob {
    let settings = RemoteProviderSettings { destination_dir: directory.to_string_lossy().into_owned(), library_prefix: "testremote".into(), add_to_global_table: true, ..RemoteProviderSettings::default() };
    ImportJob { downloader: SymbolDownloadManager::with_handler(Box::new(|_| Err("no network in a test".into()))), settings, variables: BTreeMap::new(), registrar: None }
}

fn provider(oauth: bool) -> RemoteProviderMetadata {
    RemoteProviderMetadata {
        provider_name: "Acme".into(),
        panel_url: "https://provider.example.test/panel".into(),
        max_download_bytes: 4096,
        inline_payloads_v1: true,
        auth: AuthMetadata { kind: if oauth { AuthType::Oauth2 } else { AuthType::None }, ..AuthMetadata::default() },
        ..RemoteProviderMetadata::default()
    }
}

fn source(oauth: bool) -> Source {
    Source { provider_id: "acme".into(), provider: Some(provider(oauth)) }
}

fn message(session: &Session, command: &str, message_id: i64, parameters: Value, data: &str) -> String {
    json!({ "version": 1, "session_id": session.id, "message_id": message_id, "command": command, "parameters": parameters, "data": data }).to_string()
}

fn send(session: &mut Session, source: &Source, job: &mut ImportJob, raw: &str, signed_in: bool) -> Handled {
    session.handle(raw, source, &mut || signed_in, job)
}

fn only_reply(handled: &Handled) -> &Value {
    assert_eq!(handled.replies.len(), 1, "one envelope goes back");
    &handled.replies[0]
}

fn zstd(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; zstd_safe::compress_bound(data.len())];
    let size = zstd_safe::compress(&mut out[..], data, 3).unwrap();
    out.truncate(size);
    out
}

#[test]
fn a_new_session_starts_a_numbered_conversation_and_the_page_receives_it_as_a_script_call() {
    let mut session = Session::default();
    let first = session.begin();
    assert_eq!((first["command"].as_str(), first["status"].as_str(), first["message_id"].as_i64()), (Some("NEW_SESSION"), Some("OK"), Some(1)));
    assert_eq!((first["parameters"]["client_name"].as_str(), first["parameters"]["supported_versions"].clone()), (Some("KiCad"), json!([1])));
    let id = session.id.clone();
    let reply = session.reply("GET_KICAD_VERSION", 7, json!({ "kicad_version": "10.0.8" }));
    assert_eq!((reply["message_id"].as_i64(), reply["response_to"].as_i64(), reply["session_id"].as_str()), (Some(2), Some(7), Some(id.as_str())));
    assert!(session.reply("X", 1, Value::Null).get("parameters").is_none(), "empty parameters are left out");
    session.begin();
    assert_ne!(session.id, id, "a new handshake makes a new session");

    let script = post_message_script(&json!({ "text": "it's a \\ path" }));
    assert_eq!(script, "window.kiclient.postMessage('{\"text\":\"it\\'s a \\\\\\\\ path\"}');");
}

#[test]
fn a_message_is_checked_for_version_and_session_before_any_command_runs() {
    let directory = crate::test_ref::scratch("checks");
    let mut session = Session::default();
    session.begin();
    let mut job = job(&directory);
    let source = source(false);
    let code = |raw: &str, session: &mut Session, job: &mut ImportJob| send(session, &source, job, raw, false).replies.first().map(|reply| reply["error_code"].as_str().unwrap_or("").to_owned());

    assert_eq!(code("not json", &mut session, &mut job), None);
    assert_eq!(code("[1]", &mut session, &mut job), None);
    assert_eq!(code(&json!({ "version": 1, "session_id": session.id, "message_id": 1 }).to_string(), &mut session, &mut job), None, "a message without a command is dropped");
    assert_eq!(code(&json!({ "version": 1, "session_id": session.id, "message_id": "1", "command": "CAPABILITIES" }).to_string(), &mut session, &mut job), None, "a message id that is no integer is dropped");
    assert_eq!(code(&json!({ "version": 2, "session_id": session.id, "message_id": 1, "command": "CAPABILITIES" }).to_string(), &mut session, &mut job).as_deref(), Some("UNSUPPORTED_VERSION"));
    assert_eq!(code(&json!({ "version": 1, "message_id": 1, "command": "CAPABILITIES" }).to_string(), &mut session, &mut job).as_deref(), Some("INVALID_PARAMETERS"));
    assert_eq!(code(&json!({ "version": 1, "session_id": "other", "message_id": 1, "command": "CAPABILITIES" }).to_string(), &mut session, &mut job).as_deref(), Some("SESSION_MISMATCH"));
    let raw = message(&session, "FROBNICATE", 9, json!({}), "");
    let handled = send(&mut session, &source, &mut job, &raw, false);
    assert_eq!(only_reply(&handled)["error_code"], "UNKNOWN_COMMAND");
    assert_eq!(only_reply(&handled)["response_to"], 9);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_login_request_is_answered_from_the_stored_tokens_or_handed_to_the_panel() {
    let directory = crate::test_ref::scratch("login");
    let mut session = Session::default();
    session.begin();
    let mut job = job(&directory);
    let oauth = source(true);
    let login = |session: &mut Session, job: &mut ImportJob, source: &Source, parameters: Value, signed_in: bool| {
        let raw = message(session, "REMOTE_LOGIN", 11, parameters, "");
        send(session, source, job, &raw, signed_in)
    };

    let signed_in = login(&mut session, &mut job, &oauth, json!({}), true);
    assert_eq!(only_reply(&signed_in)["parameters"], json!({ "authenticated": true, "provider_id": "acme" }));
    let quiet = login(&mut session, &mut job, &oauth, json!({ "interactive": false }), false);
    assert_eq!(only_reply(&quiet)["parameters"], json!({ "authenticated": false, "started": false }));
    let open = login(&mut session, &mut job, &source(false), json!({}), false);
    assert_eq!(only_reply(&open)["parameters"], json!({ "authenticated": false, "auth_type": "none" }));

    let start = login(&mut session, &mut job, &oauth, json!({}), false);
    assert!(start.replies.is_empty());
    let request = start.login.expect("the panel starts the sign-in");
    assert_eq!((request.command.as_str(), request.message_id, request.sign_out), ("REMOTE_LOGIN", 11, false));
    let sign_out = login(&mut session, &mut job, &oauth, json!({ "sign_out": true }), true);
    assert!(sign_out.login.expect("the panel signs out").sign_out);

    let nobody = Source { provider_id: String::new(), provider: None };
    let refused = login(&mut session, &mut job, &nobody, json!({}), false);
    assert_eq!(only_reply(&refused)["error_code"], "NO_PROVIDER");
    let started = session.reply("REMOTE_LOGIN", 11, json!({ "authenticated": false, "started": true }));
    assert_eq!(started["parameters"]["started"], true);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_symbol_payload_is_decoded_unpacked_and_saved_into_the_library_of_the_provider() {
    let directory = crate::test_ref::scratch("symbol");
    let mut session = Session::default();
    session.begin();
    let mut job = job(&directory);
    let source = source(false);
    let parameters = json!({ "content_type": "KICAD_SYMBOL_V1", "name": "R", "library": "Device", "mode": "SAVE", "compression": "ZSTD" });
    let raw = message(&session, "DL_SYMBOL", 21, parameters, &base64_encode(&zstd(symbol_payload("R").as_bytes())));
    let handled = send(&mut session, &source, &mut job, &raw, false);
    assert_eq!(only_reply(&handled)["status"], "OK");
    assert_eq!(only_reply(&handled)["response_to"], 21);
    let library = parse_symbol_lib(&std::fs::read_to_string(directory.join("symbols/testremote_device.kicad_sym")).unwrap()).unwrap();
    assert_eq!(library.symbol("R").unwrap().name, "R");

    let placing = json!({ "content_type": "KICAD_SYMBOL_V1", "name": "R", "library": "Device", "mode": "place" });
    let raw = message(&session, "DL_SYMBOL", 22, placing, &base64_encode(symbol_payload("R").as_bytes()));
    let handled = send(&mut session, &source, &mut job, &raw, false);
    assert!(handled.replies.is_empty(), "a placement waits for the schematic");
    let place = handled.place.expect("the symbol is handed over for placement");
    assert_eq!((place.symbol.nickname.as_str(), place.symbol.symbol_name.as_str(), place.message_id), ("testremote_device", "R", 22));

    let bad_mode = json!({ "content_type": "KICAD_SYMBOL_V1", "name": "R", "mode": "COPY" });
    let raw = message(&session, "DL_SYMBOL", 23, bad_mode, &base64_encode(symbol_payload("R").as_bytes()));
    let refused = send(&mut session, &source, &mut job, &raw, false);
    assert_eq!((only_reply(&refused)["error_code"].as_str(), only_reply(&refused)["error_message"].as_str()), (Some("IMPORT_FAILED"), Some("Unsupported transfer mode 'COPY'.")));
    let wrong_type = json!({ "content_type": "KICAD_FOOTPRINT_V1", "name": "R" });
    let raw = message(&session, "DL_SYMBOL", 24, wrong_type, &base64_encode(symbol_payload("R").as_bytes()));
    assert_eq!(only_reply(&send(&mut session, &source, &mut job, &raw, false))["error_message"], "Unsupported symbol payload type.");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_payload_that_cannot_be_decoded_is_refused_before_anything_is_written() {
    let directory = crate::test_ref::scratch("payload");
    let mut session = Session::default();
    session.begin();
    let mut job = job(&directory);
    let source = source(false);
    let refuse = |session: &mut Session, job: &mut ImportJob, parameters: Value, data: &str| {
        let raw = message(session, "DL_FOOTPRINT", 31, parameters, data);
        let handled = send(session, &source, job, &raw, false);
        let reply = only_reply(&handled).clone();
        (reply["error_code"].as_str().unwrap_or("").to_owned(), reply["error_message"].as_str().unwrap_or("").to_owned())
    };
    assert_eq!(refuse(&mut session, &mut job, json!({}), ""), ("INVALID_PAYLOAD".into(), "Missing payload data.".into()));
    assert_eq!(refuse(&mut session, &mut job, json!({}), "@@@@"), ("INVALID_PAYLOAD".into(), "Failed to decode base64 payload.".into()));
    assert_eq!(refuse(&mut session, &mut job, json!({ "compression": "GZIP" }), "AAAA"), ("INVALID_PAYLOAD".into(), "Unsupported compression 'GZIP'.".into()));
    let (code, message) = refuse(&mut session, &mut job, json!({ "compression": "ZSTD" }), "AAAA");
    assert_eq!(code, "INVALID_PAYLOAD");
    assert!(message.starts_with("ZSTD decompression failed"), "{message}");
    let big = zstd(&vec![b'x'; 8192]);
    let (code, message) = refuse(&mut session, &mut job, json!({ "compression": "ZSTD" }), &base64_encode(&big));
    assert_eq!((code.as_str(), message.as_str()), ("INVALID_PAYLOAD", "Decompressed size 8192 exceeds limit 4096."), "the limit of the provider caps the unpacked size");
    assert!(!directory.join("footprints").exists());
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_component_list_saves_footprints_first_and_links_them_to_the_symbol() {
    let directory = crate::test_ref::scratch("component");
    let mut session = Session::default();
    session.begin();
    let mut job = job(&directory);
    let registered = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = registered.clone();
    job.registrar = Some(Box::new(move |table: LibraryTableType, _path: &Path, nickname: &str| {
        log.borrow_mut().push((table, nickname.to_owned()));
        Ok(())
    }));
    let source = source(false);
    let footprint = b"(module \"R_0603\" (layer \"F.Cu\"))\n";
    let list = json!([
        { "type": "Symbol", "name": "R", "content": base64_encode(symbol_payload("R").as_bytes()) },
        { "type": "footprint", "name": "R_0603", "content": base64_encode(&zstd(footprint)), "compression": "ZSTD" },
        { "type": "3dmodel", "name": "r.step", "content": base64_encode(b"STEP") },
        { "type": "spice", "name": "r", "content": base64_encode(b".subckt r 1 2") },
    ]);
    let raw = message(&session, "DL_COMPONENT", 41, json!({ "library": "Device" }), &base64_encode(list.to_string().as_bytes()));
    let handled = send(&mut session, &source, &mut job, &raw, false);
    assert_eq!(only_reply(&handled)["status"], "OK", "{handled_error:?}", handled_error = handled.replies);
    assert_eq!(std::fs::read(directory.join("footprints/testremote_device.pretty/R_0603.kicad_mod")).unwrap(), footprint);
    assert_eq!(std::fs::read(directory.join("testremote_3d/r.step")).unwrap(), b"STEP");
    assert_eq!(std::fs::read(directory.join("testremote_spice/r.cir")).unwrap(), b".subckt r 1 2", "a spice model gets the extension .cir");
    let library = parse_symbol_lib(&std::fs::read_to_string(directory.join("symbols/testremote_device.kicad_sym")).unwrap()).unwrap();
    assert_eq!(library.symbol("R").unwrap().field(FieldId::Footprint).unwrap().text.text, "testremote_device:R_0603");
    assert_eq!(*registered.borrow(), [(LibraryTableType::Footprint, "testremote_device".to_owned()), (LibraryTableType::Symbol, "testremote_device".to_owned())]);

    let empty = message(&session, "DL_COMPONENT", 42, json!({}), &base64_encode(b"[]"));
    assert_eq!(only_reply(&send(&mut session, &source, &mut job, &empty, false))["error_message"], "Component list must be a non-empty array.");
    let unknown = message(&session, "DL_COMPONENT", 43, json!({}), &base64_encode(json!([{ "type": "gerber", "content": base64_encode(b"x") }]).to_string().as_bytes()));
    assert_eq!(only_reply(&send(&mut session, &source, &mut job, &unknown, false))["error_message"], "Unsupported component type 'gerber'.");
    let placing = message(&session, "PLACE_COMPONENT", 44, json!({ "library": "Device" }), &base64_encode(json!([{ "type": "symbol", "name": "R", "content": base64_encode(symbol_payload("R").as_bytes()) }]).to_string().as_bytes()));
    let handled = send(&mut session, &source, &mut job, &placing, false);
    assert_eq!(handled.place.expect("the placed component hands over its symbol").symbol.symbol_name, "R");
    let _ = std::fs::remove_dir_all(directory);
}
