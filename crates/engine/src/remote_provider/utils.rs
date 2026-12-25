// Port of KiCad 10.0.8 common/remote_provider_utils.cpp.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::io_error::IoError;
use crate::json_schema::JsonSchemaValidator;
use crate::project::env_vars::stock_data_dir;

pub fn url_encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn json_string(object: &Value, key: &str) -> String {
    object.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

pub fn is_loopback_host(host: &str) -> bool {
    let host = host.to_lowercase();
    let host = host.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')).unwrap_or(&host);
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

struct Uri {
    scheme: String,
    server: String,
    port: String,
}

fn parse_uri(url: &str) -> Uri {
    let Some((scheme, rest)) = url.split_once(':') else { return Uri { scheme: String::new(), server: String::new(), port: String::new() } };
    let valid_scheme = scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme {
        return Uri { scheme: String::new(), server: String::new(), port: String::new() };
    }
    let Some(rest) = rest.strip_prefix("//") else { return Uri { scheme: scheme.to_owned(), server: String::new(), port: String::new() } };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host_port)| host_port);
    let (server, port) = match host_port.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((host, after)) => (format!("[{host}]"), after.strip_prefix(':').unwrap_or_default().to_owned()),
            None => (host_port.to_owned(), String::new()),
        },
        None => match host_port.rsplit_once(':') {
            Some((host, port)) => (host.to_owned(), port.to_owned()),
            None => (host_port.to_owned(), String::new()),
        },
    };
    Uri { scheme: scheme.to_owned(), server, port }
}

pub fn validate_remote_url_security(url: &str, allow_insecure_localhost: bool, label: &str) -> Result<(), IoError> {
    if url.is_empty() {
        return Ok(());
    }
    let uri = parse_uri(url);
    let scheme = uri.scheme.to_lowercase();
    if scheme == "https" || (scheme == "http" && allow_insecure_localhost && is_loopback_host(&uri.server)) {
        return Ok(());
    }
    Err(IoError::new(format!("{label} must use HTTPS unless allow_insecure_localhost is enabled for a loopback URL.")))
}

pub fn normalized_url_origin(url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    let uri = parse_uri(url);
    if uri.scheme.is_empty() || uri.server.is_empty() {
        return String::new();
    }
    let scheme = uri.scheme.to_lowercase();
    let port = match (uri.port.as_str(), scheme.as_str()) {
        ("", "https") => "443".to_owned(),
        ("", "http") => "80".to_owned(),
        (port, _) => port.to_owned(),
    };
    format!("{scheme}://{}:{port}", uri.server.to_lowercase())
}

pub fn default_schema_path(file_name: &str) -> Option<PathBuf> {
    Some(stock_data_dir()?.join("schemas").join(file_name))
}

pub fn validate_against_schema(json: &Value, schema_file: &Path, what: &str) -> Result<(), IoError> {
    if !schema_file.is_file() {
        return Err(IoError::new(format!("Remote provider {what} schema '{}' is not readable.", schema_file.display())));
    }
    let validator = JsonSchemaValidator::from_file(schema_file)?;
    let errors = validator.validate(json, "#")?;
    match errors.first() {
        Some(first) => Err(IoError::new(format!("Remote provider {what} failed schema validation: {}: {}", first.pointer, first.message))),
        None => Ok(()),
    }
}
