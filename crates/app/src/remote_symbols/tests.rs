use std::io::{Read, Write};
use std::sync::Mutex;

use kelvin_engine::io_error::IoError;
use kelvin_engine::oauth::token_store::{MemorySecretBackend, SecureTokenStore};
use kelvin_engine::remote_provider::client::{HttpRequest, HttpResponse, RemoteProviderClient};
use kelvin_engine::remote_provider::settings::RemoteProviderSettings;
use serde_json::json;

use super::scenes::entry;
use super::{ACCOUNT, status_of};
use crate::shell::State;

fn dialog(s: &State) -> &super::RemoteSymbols {
    s.remote_symbols.as_ref().expect("open")
}

pub(crate) const PROVIDER: &str = "https://provider.example.test";

pub(crate) static REVOKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn provider_document(auth: serde_json::Value) -> String {
    json!({
        "provider_name": "Acme Parts",
        "provider_version": "1.0.0",
        "api_base_url": format!("{PROVIDER}/api"),
        "panel_url": format!("{PROVIDER}/app"),
        "session_bootstrap_url": format!("{PROVIDER}/session/bootstrap"),
        "auth": auth,
        "capabilities": { "web_ui_v1": true, "parts_v1": true, "direct_downloads_v1": true },
        "max_download_bytes": 1048576,
        "supported_asset_types": ["symbol", "footprint"],
        "parts": { "endpoint_template": "/v1/parts/{part_id}" },
    })
    .to_string()
}

pub(crate) fn answer(request: &HttpRequest, auth: serde_json::Value) -> Result<HttpResponse, IoError> {
    let ok = |body: String| Ok(HttpResponse { status_code: 200, body });
    let url = request.url.as_str();
    if url.ends_with("/.well-known/kicad-remote-provider") {
        ok(provider_document(auth))
    } else if url.ends_with("/.well-known/oauth-authorization-server") {
        ok(json!({ "issuer": PROVIDER, "authorization_endpoint": format!("{PROVIDER}/oauth/authorize"), "token_endpoint": format!("{PROVIDER}/oauth/token"), "revocation_endpoint": format!("{PROVIDER}/oauth/revoke") }).to_string())
    } else if url.ends_with("/oauth/token") {
        ok(json!({ "access_token": "access-1", "refresh_token": "refresh-1", "token_type": "Bearer", "scope": "openid parts.read", "expires_in": 3600 }).to_string())
    } else if url.ends_with("/oauth/revoke") {
        REVOKED.lock().unwrap().push(request.body.clone());
        ok(String::new())
    } else {
        Err(format!("Couldn't connect to {url}").into())
    }
}

pub(crate) fn signed_in_provider() -> RemoteProviderClient {
    RemoteProviderClient::with_handler(Box::new(|request: &HttpRequest| {
        answer(request, json!({ "type": "oauth2", "metadata_url": format!("{PROVIDER}/.well-known/oauth-authorization-server"), "client_id": "kicad-desktop", "scopes": ["openid", "parts.read"] }))
    }))
}

#[cfg(windows)]
pub(crate) fn open_provider() -> RemoteProviderClient {
    RemoteProviderClient::with_handler(Box::new(|request: &HttpRequest| answer(request, json!({ "type": "none" }))))
}

pub(crate) fn call_back(authorization_url: &str, query: &str) {
    let port: u16 = authorization_url.split("127.0.0.1%3A").nth(1).unwrap().split("%2F").next().unwrap().parse().unwrap();
    let state = authorization_url.split("&state=").nth(1).unwrap().split('&').next().unwrap().to_owned();
    let request = format!("GET /oauth/callback?{query}&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    std::thread::spawn(move || {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
    });
}

pub(crate) fn approving_browser(url: &str) -> bool {
    call_back(url, "code=code-1");
    true
}

pub(crate) fn missing_browser(_: &str) -> bool {
    false
}

fn with_provider(s: &mut State, client: fn() -> RemoteProviderClient, browser: fn(&str) -> bool) -> String {
    let mut settings = RemoteProviderSettings::default();
    settings.providers.push(entry(PROVIDER, "", "", "signed_out"));
    settings.last_used_provider_id = settings.providers[0].provider_id.clone();
    let id = settings.providers[0].provider_id.clone();
    super::store(&mut s.ui.eeschema, &settings);
    s.open_remote_symbols_with(SecureTokenStore::new(Box::new(MemorySecretBackend::default())));
    let open = s.remote_symbols.as_mut().unwrap();
    (open.client, open.browser) = (client, browser);
    id
}

#[test]
fn signing_in_opens_the_browser_waits_for_the_callback_and_stores_the_tokens_and_signing_out_revokes_them() {
    let mut s = State::blank();
    let id = with_provider(&mut s, signed_in_provider, approving_browser);
    s.remote_symbols_sign_in();
    let open = dialog(&s);
    assert_eq!((open.signing_in, open.row_notice.clone()), (false, Some(("Signed in.".to_owned(), false))));
    assert_eq!(status_of(&open.settings.providers[0]), "Signed in");
    assert_eq!((open.settings.providers[0].last_account_label.as_str(), open.settings.providers[0].last_auth_status.as_str()), (ACCOUNT, "signed_in"));
    let stored = open.tokens.load_tokens(&id, ACCOUNT).expect("the tokens are stored");
    assert_eq!((stored.access_token.as_str(), stored.refresh_token.as_str()), ("access-1", "refresh-1"));
    s.remote_symbols_sign_out();
    let open = dialog(&s);
    assert!(open.tokens.load_tokens(&id, ACCOUNT).is_none());
    assert_eq!(status_of(&open.settings.providers[0]), "Not signed in");
    assert!(REVOKED.lock().unwrap().iter().any(|body| body == "token=refresh-1&client_id=kicad-desktop"), "the provider is told to revoke the refresh token");
}
