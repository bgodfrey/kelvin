// Port of KiCad 10.0.8 common/remote_provider_metadata.cpp.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::io_error::IoError;
use super::utils::{default_schema_path, json_string, normalized_url_origin, validate_against_schema, validate_remote_url_security};

const SCHEMA_FILE: &str = "kicad-remote-provider-metadata-v1.schema.json";
const SUPPORTED_CAPABILITIES: [&str; 4] = ["web_ui_v1", "parts_v1", "direct_downloads_v1", "inline_payloads_v1"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthType {
    #[default]
    None,
    Oauth2,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthMetadata {
    pub kind: AuthType,
    pub metadata_url: String,
    pub client_id: String,
    pub scopes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteProviderMetadata {
    pub provider_name: String,
    pub provider_version: String,
    pub api_base_url: String,
    pub panel_url: String,
    pub session_bootstrap_url: String,
    pub auth: AuthMetadata,
    pub web_ui_v1: bool,
    pub parts_v1: bool,
    pub direct_downloads_v1: bool,
    pub inline_payloads_v1: bool,
    pub max_download_bytes: i64,
    pub supported_asset_types: Vec<String>,
    pub parts_endpoint_template: String,
    pub documentation_url: String,
    pub terms_url: String,
    pub privacy_url: String,
    pub allow_insecure_localhost: bool,
}

fn required_string(json: &Value, key: &str) -> Result<String, IoError> {
    json.get(key).and_then(Value::as_str).map(str::to_owned).ok_or_else(|| IoError::new(format!("key '{key}' not found")))
}

fn string_list(json: &Value, key: &str) -> Result<Vec<String>, IoError> {
    let items = json.get(key).and_then(Value::as_array).ok_or_else(|| IoError::new(format!("key '{key}' not found")))?;
    items.iter().map(|item| item.as_str().map(str::to_owned).ok_or_else(|| IoError::new(format!("type must be string, but is {item}")))).collect()
}

impl RemoteProviderMetadata {
    pub fn default_schema_path() -> Option<PathBuf> {
        default_schema_path(SCHEMA_FILE)
    }

    pub fn from_json_default(json: &Value) -> Result<RemoteProviderMetadata, IoError> {
        match RemoteProviderMetadata::default_schema_path() {
            Some(schema) => RemoteProviderMetadata::from_json(json, &schema),
            None => Err(IoError::new(format!("Remote provider metadata schema '{SCHEMA_FILE}' is not readable."))),
        }
    }

    pub fn from_json(json: &Value, schema_file: &Path) -> Result<RemoteProviderMetadata, IoError> {
        validate_against_schema(json, schema_file, "metadata")?;
        let mut metadata = RemoteProviderMetadata::default();
        metadata.read_fields(json).map_err(|error| IoError::new(format!("Unable to parse remote provider metadata: {error}")))?;
        metadata.read_capabilities(json)?;
        metadata.check()?;
        Ok(metadata)
    }

    fn read_fields(&mut self, json: &Value) -> Result<(), IoError> {
        self.provider_name = required_string(json, "provider_name")?;
        self.provider_version = required_string(json, "provider_version")?;
        self.api_base_url = required_string(json, "api_base_url")?;
        self.panel_url = json_string(json, "panel_url");
        self.session_bootstrap_url = json_string(json, "session_bootstrap_url");
        self.max_download_bytes = json.get("max_download_bytes").and_then(Value::as_i64).ok_or("key 'max_download_bytes' not found")?;
        self.allow_insecure_localhost = json.get("allow_insecure_localhost").and_then(Value::as_bool).unwrap_or(false);
        self.documentation_url = json_string(json, "documentation_url");
        self.terms_url = json_string(json, "terms_url");
        self.privacy_url = json_string(json, "privacy_url");
        self.supported_asset_types = string_list(json, "supported_asset_types")?;
        let auth = json.get("auth").ok_or("key 'auth' not found")?;
        if json_string(auth, "type").eq_ignore_ascii_case("oauth2") {
            self.auth.kind = AuthType::Oauth2;
            self.auth.metadata_url = json_string(auth, "metadata_url");
            self.auth.client_id = json_string(auth, "client_id");
            if auth.get("scopes").is_some() {
                self.auth.scopes = string_list(auth, "scopes")?;
            }
        }
        Ok(())
    }

    fn read_capabilities(&mut self, json: &Value) -> Result<(), IoError> {
        let capabilities = json.get("capabilities").and_then(Value::as_object).ok_or("Unable to parse remote provider metadata: key 'capabilities' not found")?;
        for (name, value) in capabilities {
            if !SUPPORTED_CAPABILITIES.contains(&name.as_str()) {
                return Err(IoError::new(format!("Unsupported provider capability '{name}'.")));
            }
            let enabled = value.as_bool().ok_or_else(|| IoError::new(format!("Unable to parse remote provider metadata: type must be boolean, but is {value}")))?;
            match name.as_str() {
                "web_ui_v1" => self.web_ui_v1 = enabled,
                "parts_v1" => self.parts_v1 = enabled,
                "direct_downloads_v1" => self.direct_downloads_v1 = enabled,
                _ => self.inline_payloads_v1 = enabled,
            }
        }
        if let Some(parts) = json.get("parts") {
            self.parts_endpoint_template = json_string(parts, "endpoint_template");
        }
        Ok(())
    }

    fn check(&self) -> Result<(), IoError> {
        if !self.web_ui_v1 {
            return Err(IoError::new("Remote provider metadata must enable web_ui_v1."));
        }
        if !self.direct_downloads_v1 && !self.inline_payloads_v1 {
            return Err(IoError::new("Remote provider metadata must enable direct_downloads_v1, inline_payloads_v1, or both."));
        }
        let oauth = self.auth.kind == AuthType::Oauth2;
        if oauth && self.session_bootstrap_url.is_empty() {
            return Err(IoError::new("Remote provider metadata must define session_bootstrap_url for oauth2."));
        }
        let insecure = self.allow_insecure_localhost;
        validate_remote_url_security(&self.api_base_url, insecure, "api_base_url")?;
        validate_remote_url_security(&self.panel_url, insecure, "panel_url")?;
        validate_remote_url_security(&self.session_bootstrap_url, insecure, "session_bootstrap_url")?;
        if oauth && normalized_url_origin(&self.panel_url) != normalized_url_origin(&self.session_bootstrap_url) {
            return Err(IoError::new("session_bootstrap_url must share the same origin as panel_url."));
        }
        if oauth {
            validate_remote_url_security(&self.auth.metadata_url, insecure, "auth.metadata_url")?;
        }
        Ok(())
    }
}
