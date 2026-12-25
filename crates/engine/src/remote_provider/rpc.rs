// Port of KiCad 10.0.8 eeschema/widgets/panel_remote_symbol.cpp: the session, the message handling and the receive functions, without the panel and the web view.

use serde_json::{Map, Value, json};

use crate::io_error::IoError;
use super::metadata::{AuthType, RemoteProviderMetadata};
use super::models::{PartAsset, PartManifest};
use super::symbol_import::{
    ImportContext, ImportJob, ImportedSymbol, apply_footprint_links, build_remote_lib_id, ensure_remote_destination_root, load_remote_symbol_from_payload, remote_library_prefix,
    sanitize_remote_file_component, save_remote_symbol_to_library, write_remote_binary_file,
};
use super::utils::json_string;
use crate::kiid::Kiid;
use crate::pcb::export::MAJOR_MINOR_PATCH_VERSION;
use crate::project::library_table::LibraryTableType;
use crate::sch::common::LibId;
use crate::sch::items::base64_decode;

pub const SESSION_VERSION: i64 = 1;
const FALLBACK_MAX_BYTES: u64 = 64 * 1024 * 1024;
const COMMANDS: [&str; 12] = [
    "NEW_SESSION",
    "GET_KICAD_VERSION",
    "LIST_SUPPORTED_VERSIONS",
    "CAPABILITIES",
    "GET_SOURCE_INFO",
    "REMOTE_LOGIN",
    "DL_SYMBOL",
    "DL_COMPONENT",
    "DL_FOOTPRINT",
    "DL_SPICE",
    "DL_3DMODEL",
    "PLACE_COMPONENT",
];

pub struct Source {
    pub provider_id: String,
    pub provider: Option<RemoteProviderMetadata>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginRequest {
    pub command: String,
    pub message_id: i64,
    pub sign_out: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceRequest {
    pub command: String,
    pub message_id: i64,
    pub symbol: ImportedSymbol,
}

#[derive(Default)]
pub struct Handled {
    pub replies: Vec<Value>,
    pub login: Option<LoginRequest>,
    pub place: Option<PlaceRequest>,
}

pub struct Session {
    pub id: String,
    counter: i64,
}

impl Default for Session {
    fn default() -> Session {
        Session { id: Kiid::random().to_string(), counter: 0 }
    }
}

pub fn post_message_script(envelope: &Value) -> String {
    let escaped = envelope.to_string().replace('\\', "\\\\").replace('\'', "\\'");
    format!("window.kiclient.postMessage('{escaped}');")
}

fn non_empty(parameters: Value) -> Option<Value> {
    parameters.as_object().is_some_and(|object| !object.is_empty()).then_some(parameters)
}

fn decode_base64_payload(encoded: &str) -> Result<Vec<u8>, IoError> {
    if encoded.is_empty() {
        return Err(IoError::new("Missing payload data."));
    }
    base64_decode(encoded).filter(|buffer| !buffer.is_empty()).ok_or(IoError::new("Failed to decode base64 payload."))
}

fn decompress_if_needed(compression: &str, input: &[u8], max_bytes: u64) -> Result<Vec<u8>, IoError> {
    if compression.is_empty() || compression == "NONE" {
        return Ok(input.to_vec());
    }
    if compression != "ZSTD" {
        return Err(IoError::new(format!("Unsupported compression '{compression}'.")));
    }
    if input.is_empty() {
        return Err(IoError::new("Compressed payload was empty."));
    }
    let expected = zstd_safe::get_frame_content_size(input).ok().flatten().unwrap_or(input.len() as u64 * 4);
    if expected > max_bytes {
        return Err(IoError::new(format!("Decompressed size {expected} exceeds limit {max_bytes}.")));
    }
    let mut output = vec![0u8; expected as usize];
    let written = zstd_safe::decompress(&mut output[..], input).map_err(|code| IoError::new(format!("ZSTD decompression failed: {}", zstd_safe::get_error_name(code))))?;
    output.truncate(written);
    Ok(output)
}

fn mode_is(params: &Value, wanted: &str) -> bool {
    json_string(params, "mode").eq_ignore_ascii_case(wanted)
}

pub fn receive_symbol(job: &mut ImportJob, params: &Value, payload: &[u8], footprint_links: &[LibId]) -> Result<Option<ImportedSymbol>, IoError> {
    let mode = json_string(params, "mode");
    let place = mode.eq_ignore_ascii_case("PLACE");
    if !mode.is_empty() && !mode.eq_ignore_ascii_case("SAVE") && !place {
        return Err(IoError::new(format!("Unsupported transfer mode '{mode}'.")));
    }
    if !json_string(params, "content_type").eq_ignore_ascii_case("KICAD_SYMBOL_V1") {
        return Err(IoError::new("Unsupported symbol payload type."));
    }
    let base_dir = ensure_remote_destination_root(&job.settings, &job.variables)?;
    let symbol_dir = base_dir.join("symbols");
    let _ = std::fs::create_dir_all(&symbol_dir);
    let name = Some(json_string(params, "name")).filter(|name| !name.is_empty()).unwrap_or_else(|| "symbol".to_owned());
    let library = Some(json_string(params, "library")).filter(|library| !library.is_empty()).unwrap_or_else(|| "symbols".to_owned());
    let nickname = format!("{}_{}", remote_library_prefix(&job.settings), sanitize_remote_file_component(&library, "symbols", true));
    let out_file = symbol_dir.join(format!("{nickname}.kicad_sym"));
    let mut symbol = load_remote_symbol_from_payload(payload, &name)?;
    symbol.name = name.clone();
    symbol.lib_id = LibId { lib_nickname: nickname.clone(), item_name: name.clone() };
    apply_footprint_links(&mut symbol, footprint_links);
    if let Some(registrar) = job.registrar.as_mut() {
        registrar(LibraryTableType::Symbol, &out_file, &nickname)?;
    }
    save_remote_symbol_to_library(&out_file, symbol)?;
    Ok(place.then_some(ImportedSymbol { nickname, symbol_name: name }))
}

pub fn receive_footprint(job: &mut ImportJob, params: &Value, payload: &[u8]) -> Result<LibId, IoError> {
    if !json_string(params, "content_type").eq_ignore_ascii_case("KICAD_FOOTPRINT_V1") {
        return Err(IoError::new("Unsupported footprint payload type."));
    }
    let base_dir = ensure_remote_destination_root(&job.settings, &job.variables)?;
    let library = Some(json_string(params, "library")).filter(|library| !library.is_empty()).unwrap_or_else(|| "footprints".to_owned());
    let resolved = build_remote_lib_id(&remote_library_prefix(&job.settings), &library, &json_string(params, "name"));
    let library_dir = base_dir.join("footprints").join(format!("{}.pretty", resolved.lib_nickname));
    let mut file_name = resolved.item_name.clone();
    if !file_name.to_lowercase().ends_with(".kicad_mod") {
        file_name.push_str(".kicad_mod");
    }
    write_remote_binary_file(&library_dir.join(file_name), payload)?;
    if let Some(registrar) = job.registrar.as_mut() {
        registrar(LibraryTableType::Footprint, &library_dir, &resolved.lib_nickname)?;
    }
    Ok(resolved)
}

fn receive_model(job: &ImportJob, params: &Value, payload: &[u8], folder_suffix: &str, default_extension: &str, force_extension: bool) -> Result<(), IoError> {
    let base_dir = ensure_remote_destination_root(&job.settings, &job.variables)?;
    let prefix = remote_library_prefix(&job.settings);
    let default_name = format!("{prefix}_model{default_extension}");
    let requested = json_string(params, "name");
    let mut file_name = sanitize_remote_file_component(if requested.is_empty() { &default_name } else { &requested }, &default_name, false);
    if force_extension && !file_name.to_lowercase().ends_with(default_extension) {
        file_name.push_str(default_extension);
    }
    write_remote_binary_file(&base_dir.join(format!("{prefix}_{folder_suffix}")).join(file_name), payload)
}

pub fn receive_3d_model(job: &ImportJob, params: &Value, payload: &[u8]) -> Result<(), IoError> {
    receive_model(job, params, payload, "3d", ".step", false)
}

pub fn receive_spice_model(job: &ImportJob, params: &Value, payload: &[u8]) -> Result<(), IoError> {
    receive_model(job, params, payload, "spice", ".cir", true)
}

struct Prepared {
    kind: String,
    params: Value,
    content: Vec<u8>,
}

pub fn receive_component(job: &mut ImportJob, params: &Value, payload: &[u8], place: bool, max_bytes: u64) -> Result<Option<ImportedSymbol>, IoError> {
    let components: Value = serde_json::from_slice(payload).map_err(|error| IoError::new(format!("Failed to parse component list: {error}")))?;
    let entries = components.as_array().filter(|entries| !entries.is_empty()).ok_or(IoError::new("Component list must be a non-empty array."))?;
    let library = json_string(params, "library");
    let (mut footprints, mut others, mut symbols) = (Vec::new(), Vec::new(), Vec::new());
    for entry in entries {
        if !entry.is_object() {
            return Err(IoError::new("Component entries must be objects."));
        }
        let kind = json_string(entry, "type").to_lowercase();
        if kind.is_empty() {
            return Err(IoError::new("Component entry was missing a type."));
        }
        let mut content = decode_base64_payload(&json_string(entry, "content"))?;
        let compression = json_string(entry, "compression");
        if !compression.is_empty() && compression != "NONE" {
            content = decompress_if_needed(&compression, &content, max_bytes)?;
        }
        let mut entry_params = Map::new();
        if !library.is_empty() {
            entry_params.insert("library".to_owned(), json!(library));
        }
        let name = json_string(entry, "name");
        if !name.is_empty() {
            entry_params.insert("name".to_owned(), json!(name));
        }
        let (content_type, mode) = match kind.as_str() {
            "symbol" => ("KICAD_SYMBOL_V1", if place { "PLACE" } else { "SAVE" }),
            "footprint" => ("KICAD_FOOTPRINT_V1", "SAVE"),
            "3dmodel" => ("KICAD_3D_MODEL_STEP", "SAVE"),
            "spice" => ("KICAD_SPICE_MODEL_V1", "SAVE"),
            _ => return Err(IoError::new(format!("Unsupported component type '{kind}'."))),
        };
        entry_params.insert("content_type".to_owned(), json!(content_type));
        entry_params.insert("mode".to_owned(), json!(mode));
        let prepared = Prepared { kind: kind.clone(), params: Value::Object(entry_params), content };
        match kind.as_str() {
            "symbol" => symbols.push(prepared),
            "footprint" => footprints.push(prepared),
            _ => others.push(prepared),
        }
    }
    let mut links = Vec::new();
    for entry in &footprints {
        links.push(receive_footprint(job, &entry.params, &entry.content)?);
    }
    for entry in &others {
        if entry.kind == "3dmodel" {
            receive_3d_model(job, &entry.params, &entry.content)?;
        } else {
            receive_spice_model(job, &entry.params, &entry.content)?;
        }
    }
    let mut placed = None;
    for entry in &symbols {
        placed = receive_symbol(job, &entry.params, &entry.content, &links)?.or(placed);
    }
    Ok(placed)
}

pub fn receive_component_manifest(job: &mut ImportJob, provider: Option<&RemoteProviderMetadata>, params: &Value, place: bool) -> Result<Option<ImportedSymbol>, IoError> {
    let provider = provider.ok_or(IoError::new("Remote provider metadata is not loaded."))?;
    let mut manifest = PartManifest {
        part_id: json_string(params, "part_id"),
        display_name: json_string(params, "display_name"),
        summary: json_string(params, "summary"),
        license: json_string(params, "license"),
        assets: Vec::new(),
    };
    for asset in params.get("assets").and_then(Value::as_array).into_iter().flatten() {
        let asset = PartAsset {
            asset_type: json_string(asset, "asset_type"),
            name: json_string(asset, "name"),
            target_library: json_string(asset, "target_library"),
            target_name: json_string(asset, "target_name"),
            content_type: json_string(asset, "content_type"),
            size_bytes: asset.get("size_bytes").and_then(Value::as_i64).unwrap_or(0),
            sha256: json_string(asset, "sha256"),
            download_url: json_string(asset, "download_url"),
            required: asset.get("required").and_then(Value::as_bool).unwrap_or(false),
        };
        if asset.asset_type.is_empty() || asset.content_type.is_empty() || asset.download_url.is_empty() || asset.size_bytes <= 0 {
            return Err(IoError::new("Manifest assets require asset_type, content_type, size_bytes, and download_url."));
        }
        manifest.assets.push(asset);
    }
    let mut context = ImportContext { symbol_name: json_string(params, "symbol_name"), library_name: json_string(params, "library_name") };
    if context.symbol_name.is_empty()
        && let Some(symbol) = manifest.assets.iter().find(|asset| asset.asset_type == "symbol")
    {
        context.symbol_name = symbol.target_name.clone();
        context.library_name = symbol.target_library.clone();
    }
    job.import(provider, &context, &manifest, place)
}

impl Session {
    fn envelope(&mut self, command: &str, status: &str) -> Map<String, Value> {
        self.counter += 1;
        let mut envelope = Map::new();
        envelope.insert("version".to_owned(), json!(SESSION_VERSION));
        envelope.insert("session_id".to_owned(), json!(self.id));
        envelope.insert("message_id".to_owned(), json!(self.counter));
        envelope.insert("command".to_owned(), json!(command));
        envelope.insert("status".to_owned(), json!(status));
        envelope
    }

    pub fn begin(&mut self) -> Value {
        self.id = Kiid::random().to_string();
        self.counter = 0;
        self.notification("NEW_SESSION", json!({ "client_name": "KiCad", "client_version": MAJOR_MINOR_PATCH_VERSION, "supported_versions": [SESSION_VERSION] }))
    }

    pub fn notification(&mut self, command: &str, parameters: Value) -> Value {
        let mut envelope = self.envelope(command, "OK");
        if let Some(parameters) = non_empty(parameters) {
            envelope.insert("parameters".to_owned(), parameters);
        }
        Value::Object(envelope)
    }

    pub fn reply(&mut self, command: &str, response_to: i64, parameters: Value) -> Value {
        let mut envelope = self.envelope(command, "OK");
        envelope.insert("response_to".to_owned(), json!(response_to));
        if let Some(parameters) = non_empty(parameters) {
            envelope.insert("parameters".to_owned(), parameters);
        }
        Value::Object(envelope)
    }

    pub fn error(&mut self, command: &str, response_to: i64, code: &str, message: &str) -> Value {
        let mut envelope = self.envelope(command, "ERROR");
        envelope.insert("response_to".to_owned(), json!(response_to));
        envelope.insert("error_code".to_owned(), json!(code));
        envelope.insert("error_message".to_owned(), json!(message));
        Value::Object(envelope)
    }

    pub fn handle(&mut self, raw: &str, source: &Source, authenticated: &mut dyn FnMut() -> bool, job: &mut ImportJob) -> Handled {
        let mut handled = Handled::default();
        let Ok(message) = serde_json::from_str::<Value>(raw) else { return handled };
        let Some(object) = message.as_object() else { return handled };
        let command = json_string(&message, "command");
        if command.is_empty() {
            return handled;
        }
        let Some(message_id) = object.get("message_id").and_then(Value::as_i64) else { return handled };
        let version = match object.get("version") {
            None => 0,
            Some(value) => match value.as_i64() {
                Some(version) => version,
                None => return handled,
            },
        };
        if version != SESSION_VERSION {
            handled.replies.push(self.error(&command, message_id, "UNSUPPORTED_VERSION", &format!("Unsupported RPC version {version}.")));
            return handled;
        }
        let session_id = json_string(&message, "session_id");
        if session_id.is_empty() {
            handled.replies.push(self.error(&command, message_id, "INVALID_PARAMETERS", "Missing session identifier."));
            return handled;
        }
        if session_id != self.id {
            handled.replies.push(self.error(&command, message_id, "SESSION_MISMATCH", "Session identifier did not match the active provider session."));
            return handled;
        }
        let params = object.get("parameters").filter(|value| value.is_object()).cloned().unwrap_or_else(|| json!({}));
        let data = match object.get("data") {
            None => String::new(),
            Some(Value::String(data)) => data.clone(),
            Some(_) => return handled,
        };
        let provider = source.provider.as_ref();
        let reply = match command.as_str() {
            "NEW_SESSION" => json!({ "client_name": "KiCad", "client_version": MAJOR_MINOR_PATCH_VERSION, "supported_versions": [SESSION_VERSION] }),
            "GET_KICAD_VERSION" => json!({ "kicad_version": MAJOR_MINOR_PATCH_VERSION }),
            "LIST_SUPPORTED_VERSIONS" => json!({ "supported_versions": [SESSION_VERSION] }),
            "CAPABILITIES" => json!({ "commands": COMMANDS, "compression": ["NONE", "ZSTD"], "max_message_size": 0 }),
            "GET_SOURCE_INFO" => {
                let signed_in = !source.provider_id.is_empty() && authenticated();
                json!({
                    "provider_id": source.provider_id,
                    "provider_name": provider.map(|provider| provider.provider_name.clone()).unwrap_or_default(),
                    "panel_url": provider.map(|provider| provider.panel_url.clone()).unwrap_or_default(),
                    "authenticated": signed_in,
                    "auth_type": if provider.is_some_and(|provider| provider.auth.kind == AuthType::Oauth2) { "oauth2" } else { "none" },
                    "supports_direct_downloads": provider.is_some_and(|provider| provider.direct_downloads_v1),
                    "supports_inline_payloads": provider.is_some_and(|provider| provider.inline_payloads_v1),
                })
            }
            "REMOTE_LOGIN" => return self.remote_login(&command, message_id, &params, source, authenticated),
            "PLACE_COMPONENT" | "DL_COMPONENT" | "DL_SYMBOL" | "DL_FOOTPRINT" | "DL_3DMODEL" | "DL_SPICE" => {
                return self.download(&command, message_id, &params, &data, source, job);
            }
            _ => {
                handled.replies.push(self.error(&command, message_id, "UNKNOWN_COMMAND", &format!("Command '{command}' is not supported.")));
                return handled;
            }
        };
        handled.replies.push(self.reply(&command, message_id, reply));
        handled
    }

    fn remote_login(&mut self, command: &str, message_id: i64, params: &Value, source: &Source, authenticated: &mut dyn FnMut() -> bool) -> Handled {
        let mut handled = Handled::default();
        let Some(provider) = source.provider.as_ref().filter(|_| !source.provider_id.is_empty()) else {
            handled.replies.push(self.error(command, message_id, "NO_PROVIDER", "No remote provider is currently selected."));
            return handled;
        };
        let sign_out = params.get("sign_out").and_then(Value::as_bool).unwrap_or(false);
        let interactive = params.get("interactive").and_then(Value::as_bool).unwrap_or(true);
        if sign_out {
            handled.login = Some(LoginRequest { command: command.to_owned(), message_id, sign_out: true });
            return handled;
        }
        let reply = if authenticated() {
            json!({ "authenticated": true, "provider_id": source.provider_id })
        } else if provider.auth.kind != AuthType::Oauth2 {
            json!({ "authenticated": false, "auth_type": "none" })
        } else if !interactive {
            json!({ "authenticated": false, "started": false })
        } else {
            handled.login = Some(LoginRequest { command: command.to_owned(), message_id, sign_out: false });
            return handled;
        };
        handled.replies.push(self.reply(command, message_id, reply));
        handled
    }

    fn download(&mut self, command: &str, message_id: i64, params: &Value, data: &str, source: &Source, job: &mut ImportJob) -> Handled {
        let mut handled = Handled::default();
        let place = command == "PLACE_COMPONENT" || mode_is(params, "PLACE");
        let is_component = command == "DL_COMPONENT" || command == "PLACE_COMPONENT";
        let max_bytes = source.provider.as_ref().map(|provider| provider.max_download_bytes).filter(|bytes| *bytes > 0).map_or(FALLBACK_MAX_BYTES, |bytes| bytes as u64);
        let result = if is_component && params.get("assets").is_some_and(Value::is_array) {
            receive_component_manifest(job, source.provider.as_ref(), params, place)
        } else {
            let payload = decode_base64_payload(data).and_then(|decoded| decompress_if_needed(&json_string(params, "compression"), &decoded, max_bytes));
            let payload = match payload {
                Ok(payload) => payload,
                Err(error) => {
                    handled.replies.push(self.error(command, message_id, "INVALID_PAYLOAD", error.message()));
                    return handled;
                }
            };
            match command {
                "DL_COMPONENT" | "PLACE_COMPONENT" => receive_component(job, params, &payload, place, max_bytes),
                "DL_SYMBOL" => receive_symbol(job, params, &payload, &[]),
                "DL_FOOTPRINT" => receive_footprint(job, params, &payload).map(|_| None),
                "DL_3DMODEL" => receive_3d_model(job, params, &payload).map(|()| None),
                _ => receive_spice_model(job, params, &payload).map(|()| None),
            }
        };
        match result {
            Ok(Some(symbol)) if place => handled.place = Some(PlaceRequest { command: command.to_owned(), message_id, symbol }),
            Ok(_) => handled.replies.push(self.reply(command, message_id, Value::Null)),
            Err(error) => {
                let message = if error.message().is_empty() { "Unable to process provider payload." } else { error.message() };
                handled.replies.push(self.error(command, message_id, "IMPORT_FAILED", message));
            }
        }
        handled
    }
}
