use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::io_error::IoError;
use super::client::{HttpMethod, HttpResponse, RemoteProviderClient};
use super::metadata::RemoteProviderMetadata;
use super::models::{ErrorKind, OauthServerMetadata, PartManifest, SigninState};
use super::utils::{is_loopback_host, normalized_url_origin, url_encode, validate_remote_url_security};
use crate::oauth::token_store::{MemorySecretBackend, SecureTokenStore};

fn schema(name: &str) -> PathBuf {
    crate::project::env_vars::stock_data_dir().expect("KICAD_CLI is set").join("schemas").join(name)
}

fn metadata_schema() -> PathBuf {
    schema("kicad-remote-provider-metadata-v1.schema.json")
}

pub(super) fn provider_json(auth_type: &str) -> Value {
    let mut auth = json!({ "type": auth_type });
    if auth_type == "oauth2" {
        auth["metadata_url"] = "https://provider.example.test/.well-known/oauth-authorization-server".into();
        auth["client_id"] = "kicad-desktop".into();
        auth["scopes"] = json!(["openid", "parts.read"]);
    }
    json!({
        "provider_name": "Acme Parts",
        "provider_version": "1.0.0",
        "api_base_url": "https://provider.example.test/api",
        "panel_url": "https://provider.example.test/app",
        "session_bootstrap_url": "https://provider.example.test/session/bootstrap",
        "auth": auth,
        "capabilities": { "web_ui_v1": true, "parts_v1": true, "direct_downloads_v1": true, "inline_payloads_v1": true },
        "max_download_bytes": 10485760,
        "supported_asset_types": ["symbol", "footprint", "3dmodel"],
        "parts": { "endpoint_template": "/v1/parts/{part_id}" },
        "documentation_url": "https://provider.example.test/docs",
        "terms_url": "https://provider.example.test/terms",
        "privacy_url": "https://provider.example.test/privacy",
    })
}

fn parse(json: &Value) -> Result<RemoteProviderMetadata, IoError> {
    RemoteProviderMetadata::from_json(json, &metadata_schema())
}

fn provider(auth_type: &str) -> RemoteProviderMetadata {
    parse(&provider_json(auth_type)).expect("the example metadata parses")
}

pub(super) fn manifest_json() -> Value {
    json!({
        "part_id": "acme-res-10k",
        "display_name": "10k Resistor",
        "summary": "10k 0603 thick film resistor",
        "license": "CC-BY-4.0",
        "assets": [
            {
                "asset_type": "symbol", "name": "acme-res-10k.kicad_sym", "content_type": "application/x-kicad-symbol", "size_bytes": 2048,
                "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "download_url": "https://provider.example.test/downloads/acme-res-10k.kicad_sym", "required": true
            },
            {
                "asset_type": "footprint", "name": "R_0603.pretty", "content_type": "application/x-kicad-footprint", "size_bytes": 4096,
                "sha256": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
                "download_url": "https://provider.example.test/downloads/R_0603.pretty", "required": false
            }
        ]
    })
}

#[test]
fn metadata_that_breaks_the_schema_or_the_rules_is_refused_with_the_reason() {
    let mut json = provider_json("oauth2");
    json["auth"].as_object_mut().unwrap().remove("metadata_url");
    let error = parse(&json).unwrap_err();
    assert!(error.message().contains("schema validation") && error.message().contains("metadata_url"), "{error}");

    let mut json = provider_json("oauth2");
    json["api_base_url"] = "http://provider.example.test/api".into();
    assert!(parse(&json).unwrap_err().message().contains("api_base_url"));
    json["allow_insecure_localhost"] = true.into();
    json["api_base_url"] = "http://127.0.0.1:8080/api".into();
    json["auth"]["metadata_url"] = "http://127.0.0.1:8080/.well-known/oauth-authorization-server".into();
    parse(&json).expect("loopback over http is allowed when the provider asks for it");

    let mut json = provider_json("oauth2");
    json["capabilities"]["future_magic_v9"] = true.into();
    let error = parse(&json).unwrap_err();
    assert!(error.message().contains("Unsupported provider capability") || error.message().contains("schema validation"), "{error}");

    let mut json = provider_json("oauth2");
    json.as_object_mut().unwrap().remove("panel_url");
    assert!(parse(&json).unwrap_err().message().contains("panel_url"));

    let mut json = provider_json("oauth2");
    json.as_object_mut().unwrap().remove("session_bootstrap_url");
    assert!(parse(&json).unwrap_err().message().contains("session_bootstrap_url"));

    let mut json = provider_json("oauth2");
    json["session_bootstrap_url"] = "https://tokens.example.test/session/bootstrap".into();
    assert!(parse(&json).unwrap_err().message().contains("session_bootstrap_url"));

    let mut json = provider_json("oauth2");
    json["capabilities"] = json!({ "web_ui_v1": true });
    assert!(parse(&json).unwrap_err().message().contains("direct_downloads_v1"));
    let mut json = provider_json("oauth2");
    json["capabilities"]["web_ui_v1"] = false.into();
    assert!(parse(&json).unwrap_err().message().contains("web_ui_v1"));
}

#[test]
fn urls_are_checked_for_https_loopback_and_origin() {
    assert!(validate_remote_url_security("", false, "x").is_ok());
    assert!(validate_remote_url_security("https://a.test/x", false, "x").is_ok());
    assert!(validate_remote_url_security("HTTPS://a.test/x", false, "x").is_ok());
    assert_eq!(validate_remote_url_security("http://a.test/x", true, "label"), Err("label must use HTTPS unless allow_insecure_localhost is enabled for a loopback URL.".into()));
    assert!(validate_remote_url_security("http://localhost:8080/x", false, "x").is_err());
    assert!(validate_remote_url_security("http://localhost:8080/x", true, "x").is_ok());
    assert!(validate_remote_url_security("http://[::1]:8080/x", true, "x").is_ok());
    assert!(validate_remote_url_security("ftp://127.0.0.1/x", true, "x").is_err());
    assert!(is_loopback_host("LocalHost") && is_loopback_host("[::1]") && !is_loopback_host("127.0.0.2"));
    assert_eq!(normalized_url_origin("HTTPS://Provider.Example.test/app?x=1"), "https://provider.example.test:443");
    assert_eq!(normalized_url_origin("http://user@127.0.0.1:8080/x"), "http://127.0.0.1:8080");
    assert_eq!(normalized_url_origin("http://a.test"), "http://a.test:80");
    assert_eq!(normalized_url_origin("not a url"), "");
    assert_eq!(normalized_url_origin(""), "");
    assert_eq!(url_encode("a b/é~-._"), "a%20b%2F%C3%A9~-._");
}

type Seen = Rc<RefCell<Vec<(HttpMethod, String, String)>>>;

fn scripted(reply: impl Fn(&str) -> (u16, String) + 'static) -> (RemoteProviderClient, Seen) {
    let seen: Seen = Rc::default();
    let log = seen.clone();
    let client = RemoteProviderClient::with_handler(Box::new(move |request| {
        log.borrow_mut().push((request.method, request.url.clone(), request.body.clone()));
        let (status_code, body) = reply(&request.url);
        Ok(HttpResponse { status_code, body })
    }));
    (client, seen)
}

#[test]
fn discovery_reads_the_well_known_document_and_the_oauth_server_metadata() {
    let (client, seen) = scripted(|_| (200, provider_json("oauth2").to_string()));
    let metadata = client.discover_provider("https://provider.example.test/").unwrap();
    assert_eq!(seen.borrow()[0].1, "https://provider.example.test/.well-known/kicad-remote-provider");
    assert_eq!(metadata.provider_name, "Acme Parts");
    assert_eq!(RemoteProviderClient::metadata_discovery_url("https://p.test/.well-known/kicad-remote-provider"), "https://p.test/.well-known/kicad-remote-provider");

    let server = json!({ "issuer": "https://provider.example.test", "authorization_endpoint": "https://provider.example.test/oauth/authorize", "token_endpoint": "https://provider.example.test/oauth/token", "revocation_endpoint": "https://provider.example.test/oauth/revoke" });
    let (client, seen) = scripted(move |_| (200, server.to_string()));
    let oauth = client.fetch_oauth_server_metadata(&metadata).unwrap();
    assert_eq!(seen.borrow()[0].1, "https://provider.example.test/.well-known/oauth-authorization-server");
    assert_eq!((oauth.authorization_endpoint.as_str(), oauth.token_endpoint.as_str()), ("https://provider.example.test/oauth/authorize", "https://provider.example.test/oauth/token"));
    let none = provider("none");
    assert_eq!(client.fetch_oauth_server_metadata(&none).unwrap(), OauthServerMetadata::default());
    assert_eq!(seen.borrow().len(), 1, "a provider without oauth asks no server");

    let bad = OauthServerMetadata::from_json(&json!({ "authorization_endpoint": "http://a.test/a", "token_endpoint": "https://a.test/t" }), false);
    assert!(bad.unwrap_err().message().contains("authorization_endpoint"));
    assert!(OauthServerMetadata::from_json(&json!({ "token_endpoint": "https://a.test/t" }), false).unwrap_err().message().contains("must include"));
}

#[test]
fn a_manifest_comes_from_the_parts_endpoint_with_the_bearer_token_and_keeps_digests_and_sizes() {
    let (client, seen) = scripted(|_| (200, manifest_json().to_string()));
    let metadata = provider("none");
    let manifest = client.fetch_manifest(&metadata, "acme-res-10k", "").unwrap();
    assert_eq!(seen.borrow()[0].1, "https://provider.example.test/api/v1/parts/acme-res-10k");
    assert_eq!(manifest.assets.len(), 2);
    assert_eq!(manifest.assets[0].size_bytes, 2048);
    assert_eq!(manifest.assets[0].sha256, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
    assert!(manifest.assets[0].required && !manifest.assets[1].required);
    let (client, seen) = scripted(|_| (200, manifest_json().to_string()));
    client.fetch_manifest(&metadata, "a/b c", "").unwrap();
    assert_eq!(seen.borrow()[0].1, "https://provider.example.test/api/v1/parts/a%2Fb%20c");

    let oauth = provider("oauth2");
    assert_eq!(RemoteProviderClient::get_sign_in_state(&oauth, ""), SigninState::Required);
    assert_eq!(RemoteProviderClient::get_sign_in_state(&oauth, "t"), SigninState::Available);
    assert_eq!(RemoteProviderClient::get_sign_in_state(&metadata, ""), SigninState::NotRequired);
    let error = client.fetch_manifest(&oauth, "x", "").unwrap_err();
    assert_eq!((error.kind, error.message.as_str()), (ErrorKind::AuthRequired, "Sign in required for this provider."));
    assert_eq!(seen.borrow().len(), 1, "a missing sign in sends no request");

    let mut insecure = manifest_json();
    insecure["assets"][0]["download_url"] = "http://provider.example.test/a".into();
    assert!(PartManifest::from_json(&insecure, &schema("kicad-remote-symbol-manifest-v1.schema.json"), false).unwrap_err().message().contains("download_url"));
    let mut broken = manifest_json();
    broken["assets"][0].as_object_mut().unwrap().remove("sha256");
    assert!(PartManifest::from_json_default(&broken, false).unwrap_err().message().contains("schema validation"));
}

fn client_with(body: &'static str) -> (RemoteProviderClient, Seen) {
    scripted(move |_| (200, body.to_owned()))
}

#[test]
fn the_bootstrap_nonce_must_stay_on_the_origin_of_the_bootstrap_endpoint() {
    let metadata = provider("oauth2");
    let (client, seen) = scripted(|_| (200, r#"{"nonce_url":"https://provider.example.test/session/nonce/abc"}"#.to_owned()));
    assert_eq!(client.exchange_bootstrap_nonce(&metadata, "access-123").unwrap(), "https://provider.example.test/session/nonce/abc");
    assert_eq!(seen.borrow()[0].2, r#"{"access_token":"access-123","next_url":"https://provider.example.test/app"}"#);
    let (client, _) = client_with(r#"{"nonce_url":"https://evil.example.test/n"}"#);
    assert!(client.exchange_bootstrap_nonce(&metadata, "t").unwrap_err().message.contains("origin"));
    let (client, _) = client_with(r#"{"nonce_url":"http://provider.example.test/n"}"#);
    assert!(client.exchange_bootstrap_nonce(&metadata, "t").unwrap_err().message.contains("HTTPS"));
    let (client, _) = client_with("{}");
    assert!(client.exchange_bootstrap_nonce(&metadata, "t").unwrap_err().message.contains("nonce URL"));
    let mut bare = metadata;
    bare.session_bootstrap_url.clear();
    assert!(client.exchange_bootstrap_nonce(&bare, "t").unwrap_err().message.contains("session bootstrap URL"));
}

pub(super) fn token_store() -> SecureTokenStore {
    SecureTokenStore::new(Box::new(MemorySecretBackend::default()))
}
