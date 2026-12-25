// Port of KiCad 10.0.8 common/remote_provider_models.cpp.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::io_error::IoError;
use super::utils::{default_schema_path, json_string, validate_against_schema, validate_remote_url_security};

const MANIFEST_SCHEMA_FILE: &str = "kicad-remote-symbol-manifest-v1.schema.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Network,
    AuthRequired,
    AccessDenied,
    NotFound,
    Server,
    InvalidResponse,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteProviderError {
    pub kind: ErrorKind,
    pub http_status: u16,
    pub message: String,
}

impl RemoteProviderError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> RemoteProviderError {
        RemoteProviderError { kind, http_status: 0, message: message.into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigninState {
    NotRequired,
    Required,
    Available,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OauthServerMetadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub revocation_endpoint: String,
}

impl OauthServerMetadata {
    pub fn from_json(json: &Value, allow_insecure_localhost: bool) -> Result<OauthServerMetadata, IoError> {
        let metadata = OauthServerMetadata {
            issuer: json_string(json, "issuer"),
            authorization_endpoint: json_string(json, "authorization_endpoint"),
            token_endpoint: json_string(json, "token_endpoint"),
            revocation_endpoint: json_string(json, "revocation_endpoint"),
        };
        if metadata.authorization_endpoint.is_empty() || metadata.token_endpoint.is_empty() {
            return Err(IoError::new("OAuth metadata must include authorization_endpoint and token_endpoint."));
        }
        validate_remote_url_security(&metadata.authorization_endpoint, allow_insecure_localhost, "authorization_endpoint")?;
        validate_remote_url_security(&metadata.token_endpoint, allow_insecure_localhost, "token_endpoint")?;
        validate_remote_url_security(&metadata.revocation_endpoint, allow_insecure_localhost, "revocation_endpoint")?;
        Ok(metadata)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartAsset {
    pub asset_type: String,
    pub name: String,
    pub target_library: String,
    pub target_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub download_url: String,
    pub required: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartManifest {
    pub part_id: String,
    pub display_name: String,
    pub summary: String,
    pub license: String,
    pub assets: Vec<PartAsset>,
}

impl PartManifest {
    pub fn default_schema_path() -> Option<PathBuf> {
        default_schema_path(MANIFEST_SCHEMA_FILE)
    }

    pub fn from_json_default(json: &Value, allow_insecure_localhost: bool) -> Result<PartManifest, IoError> {
        match PartManifest::default_schema_path() {
            Some(schema) => PartManifest::from_json(json, &schema, allow_insecure_localhost),
            None => Err(IoError::new(format!("Remote provider manifest schema '{MANIFEST_SCHEMA_FILE}' is not readable."))),
        }
    }

    pub fn from_json(json: &Value, schema_file: &Path, allow_insecure_localhost: bool) -> Result<PartManifest, IoError> {
        validate_against_schema(json, schema_file, "manifest")?;
        let mut manifest = PartManifest {
            part_id: json_string(json, "part_id"),
            display_name: json_string(json, "display_name"),
            summary: json_string(json, "summary"),
            license: json_string(json, "license"),
            assets: Vec::new(),
        };
        let parse = |error: &str| format!("Unable to parse remote provider manifest: {error}");
        for asset in json.get("assets").and_then(Value::as_array).ok_or_else(|| parse("key 'assets' not found"))? {
            let asset = PartAsset {
                asset_type: json_string(asset, "asset_type"),
                name: json_string(asset, "name"),
                target_library: json_string(asset, "target_library"),
                target_name: json_string(asset, "target_name"),
                content_type: json_string(asset, "content_type"),
                size_bytes: asset.get("size_bytes").and_then(Value::as_i64).ok_or_else(|| parse("key 'size_bytes' not found"))?,
                sha256: json_string(asset, "sha256"),
                download_url: json_string(asset, "download_url"),
                required: asset.get("required").and_then(Value::as_bool).ok_or_else(|| parse("key 'required' not found"))?,
            };
            validate_remote_url_security(&asset.download_url, allow_insecure_localhost, "assets[].download_url")?;
            manifest.assets.push(asset);
        }
        Ok(manifest)
    }
}
