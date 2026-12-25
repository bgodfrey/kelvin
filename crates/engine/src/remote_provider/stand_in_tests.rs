use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::client::RemoteProviderClient;
use super::models::ErrorKind;
use super::signin::{ACCOUNT, load_access_token, revoke_stored_tokens, start_interactive_login, store_signed_in};
use super::symbol_import::SymbolDownloadManager;
use super::tests::{manifest_json, provider_json, token_store};
use crate::http_lib::transport::get_with_headers;
use crate::oauth::pkce::create_code_challenge;
use crate::project::backup::sha256_hex;

const SYMBOL: &str = "(kicad_symbol_lib (version 20220914) (generator kicad_symbol_editor))\n";

#[derive(Default)]
struct Provider {
    log: Vec<(String, String, String)>,
    codes: BTreeMap<String, (String, String, String)>,
    refresh_tokens: Vec<String>,
    access_tokens: Vec<String>,
    issued: usize,
}

fn unescape(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() && u8::from_str_radix(&value[index + 1..index + 3], 16).is_ok() => {
                out.push(u8::from_str_radix(&value[index + 1..index + 3], 16).unwrap());
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn pairs(text: &str) -> BTreeMap<String, String> {
    text.split('&').filter_map(|pair| pair.split_once('=')).map(|(name, value)| (name.to_owned(), unescape(value))).collect()
}

fn reply(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

fn json_reply(status: &str, value: serde_json::Value) -> Vec<u8> {
    reply(status, "application/json", value.to_string().as_bytes())
}

fn answer(state: &Mutex<Provider>, base: &str, head: &str, body: &str) -> Vec<u8> {
    let first = head.lines().next().unwrap_or_default();
    let mut words = first.split_whitespace();
    let (method, target) = (words.next().unwrap_or_default(), words.next().unwrap_or("/"));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut state = state.lock().unwrap();
    state.log.push((first.to_owned(), head.to_owned(), body.to_owned()));
    let bearer = head.lines().find_map(|line| line.strip_prefix("Authorization: Bearer ")).map(str::to_owned).unwrap_or_default();
    match (method, path) {
        ("GET", "/.well-known/kicad-remote-provider") => {
            let mut json = provider_json("oauth2");
            json["allow_insecure_localhost"] = true.into();
            json["api_base_url"] = format!("{base}/api").into();
            json["panel_url"] = format!("{base}/app").into();
            json["session_bootstrap_url"] = format!("{base}/session/bootstrap").into();
            json["auth"]["metadata_url"] = format!("{base}/oauth-metadata").into();
            json_reply("200 OK", json)
        }
        ("GET", "/oauth-metadata") => json_reply(
            "200 OK",
            json!({ "issuer": base, "authorization_endpoint": format!("{base}/oauth/authorize"), "token_endpoint": format!("{base}/oauth/token"), "revocation_endpoint": format!("{base}/oauth/revoke") }),
        ),
        ("GET", "/oauth/authorize") => {
            let query = pairs(query);
            let wanted = |name: &str| query.get(name).cloned().unwrap_or_default();
            if wanted("response_type") != "code" || wanted("code_challenge_method") != "S256" || wanted("code_challenge").is_empty() || wanted("state").is_empty() || !wanted("redirect_uri").starts_with("http://127.0.0.1:") {
                return reply("400 Bad Request", "text/plain", b"bad authorization request");
            }
            state.issued += 1;
            let code = format!("code-{}", state.issued);
            state.codes.insert(code.clone(), (wanted("code_challenge"), wanted("redirect_uri"), wanted("client_id")));
            let approve = format!("{}?code={code}&state={}", wanted("redirect_uri"), crate::remote_provider::utils::url_encode(&wanted("state")));
            let page = format!("<!DOCTYPE html><html><body><h1>Authorize Acme Parts</h1><p>kicad-desktop asks for {}</p><a id=\"approve\" href=\"{approve}\">Approve</a></body></html>", wanted("scope"));
            reply("200 OK", "text/html; charset=utf-8", page.as_bytes())
        }
        ("POST", "/oauth/token") => {
            let form = pairs(body);
            let wanted = |name: &str| form.get(name).cloned().unwrap_or_default();
            match wanted("grant_type").as_str() {
                "authorization_code" => {
                    let Some((challenge, redirect, client)) = state.codes.remove(&wanted("code")) else { return json_reply("400 Bad Request", json!({ "error": "invalid_grant" })) };
                    if create_code_challenge(&wanted("code_verifier")) != challenge || redirect != wanted("redirect_uri") || client != wanted("client_id") {
                        return json_reply("400 Bad Request", json!({ "error": "invalid_grant" }));
                    }
                    state.refresh_tokens.push("refresh-1".to_owned());
                    state.access_tokens = vec!["access-1".to_owned()];
                    json_reply("200 OK", json!({ "access_token": "access-1", "refresh_token": "refresh-1", "token_type": "Bearer", "scope": "openid parts.read", "expires_in": 3600 }))
                }
                "refresh_token" => {
                    if !state.refresh_tokens.contains(&wanted("refresh_token")) {
                        return json_reply("400 Bad Request", json!({ "error": "invalid_grant" }));
                    }
                    state.access_tokens = vec!["access-2".to_owned()];
                    json_reply("200 OK", json!({ "access_token": "access-2", "token_type": "Bearer", "scope": "openid parts.read", "expires_in": 3600 }))
                }
                _ => json_reply("400 Bad Request", json!({ "error": "unsupported_grant_type" })),
            }
        }
        ("POST", "/oauth/revoke") => {
            let token = pairs(body).get("token").cloned().unwrap_or_default();
            state.refresh_tokens.retain(|kept| *kept != token);
            state.access_tokens.retain(|kept| *kept != token);
            reply("200 OK", "text/plain", b"")
        }
        ("GET", "/api/v1/parts/acme-res-10k") => {
            if !state.access_tokens.contains(&bearer) {
                return reply("401 Unauthorized", "text/plain", b"");
            }
            let mut manifest = manifest_json();
            manifest["assets"] = json!([{
                "asset_type": "symbol", "name": "acme-res-10k.kicad_sym", "content_type": "application/x-kicad-symbol", "size_bytes": SYMBOL.len(),
                "sha256": sha256_hex(SYMBOL.as_bytes()), "download_url": format!("{base}/api/download/acme-res-10k.kicad_sym"), "required": true
            }]);
            json_reply("200 OK", manifest)
        }
        ("GET", "/api/download/acme-res-10k.kicad_sym") => reply("200 OK", "application/x-kicad-symbol", SYMBOL.as_bytes()),
        _ => reply("404 Not Found", "text/plain", b""),
    }
}

fn start() -> (String, Arc<Mutex<Provider>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let state = Arc::new(Mutex::new(Provider::default()));
    let (shared, origin) = (state.clone(), base.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (shared, origin) = (shared.clone(), origin.clone());
            std::thread::spawn(move || {
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                let end = loop {
                    let count = stream.read(&mut buffer).unwrap_or(0);
                    if count == 0 {
                        return;
                    }
                    request.extend_from_slice(&buffer[..count]);
                    if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                        break end;
                    }
                };
                let head = String::from_utf8_lossy(&request[..end]).into_owned();
                let length: usize = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().parse().unwrap_or(0))).unwrap_or(0);
                while request.len() < end + 4 + length {
                    let count = stream.read(&mut buffer).unwrap_or(0);
                    if count == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..count]);
                }
                let body = String::from_utf8_lossy(&request[end + 4..]).into_owned();
                let _ = stream.write_all(&answer(&shared, &origin, &head, &body));
            });
        }
    });
    (base, state)
}

fn browser_approves(authorization_url: String, state_override: Option<&'static str>) {
    std::thread::spawn(move || {
        let (status, _, page) = get_with_headers(&authorization_url, &[], false, 1 << 20).expect("the stand-in authorization page loads");
        let page = page.expect("the page is under the limit");
        assert_eq!(status, 200);
        let page = String::from_utf8_lossy(&page).into_owned();
        assert!(page.contains("Authorize Acme Parts") && page.contains("openid parts.read"), "{page}");
        let mut approve = page.split("href=\"").nth(1).unwrap().split('"').next().unwrap().to_owned();
        if let Some(wrong) = state_override {
            approve = approve.split("&state=").next().unwrap().to_owned() + "&state=" + wrong;
        }
        get_with_headers(&approve, &[], false, 1 << 20).expect("the loopback server answers the redirect");
    });
}

#[test]
fn a_local_stand_in_provider_runs_discovery_sign_in_with_pkce_refresh_download_and_sign_out() {
    let (base, provider_state) = start();
    let client = RemoteProviderClient::default();
    let provider = client.discover_provider(&base).expect("the stand-in publishes its metadata");
    assert_eq!((provider.provider_name.as_str(), provider.api_base_url.as_str()), ("Acme Parts", format!("{base}/api").as_str()));

    let denied = client.fetch_manifest(&provider, "acme-res-10k", "").unwrap_err();
    assert_eq!(denied.kind, ErrorKind::AuthRequired);

    let pending = start_interactive_login(&client, &provider).unwrap().expect("the provider asks for a sign-in");
    let url = pending.authorization_url();
    assert!(url.starts_with(&format!("{base}/oauth/authorize?response_type=code&client_id=kicad-desktop&redirect_uri=http%3A%2F%2F127.0.0.1%3A")), "{url}");
    browser_approves(url, Some("not-the-state"));
    assert_eq!(pending.wait_for_tokens(&client, Duration::from_secs(20)).unwrap_err().message(), "Remote provider sign-in was cancelled or failed.", "a redirect with another state is refused");

    let pending = start_interactive_login(&client, &provider).unwrap().unwrap();
    browser_approves(pending.authorization_url(), None);
    let signed_in = pending.wait_for_tokens(&client, Duration::from_secs(20)).expect("the code and the PKCE verifier are accepted by the token endpoint");
    assert_eq!((signed_in.access_token.as_str(), signed_in.refresh_token.as_str(), signed_in.scope.as_str()), ("access-1", "refresh-1", "openid parts.read"));

    let mut tokens = token_store();
    store_signed_in(&mut tokens, "stand-in", signed_in.clone()).unwrap();
    let now = signed_in.expires_at - 3600;
    assert_eq!(load_access_token(&client, &mut tokens, "stand-in", &provider, now), "access-1", "a token that is still good needs no request");
    let manifest = client.fetch_manifest(&provider, "acme-res-10k", "access-1").expect("the bearer token opens the manifest");
    assert_eq!(manifest.assets.len(), 1);

    let later = signed_in.expires_at - 30;
    assert_eq!(load_access_token(&client, &mut tokens, "stand-in", &provider, later), "access-2", "a token that ends within a minute is refreshed");
    let stored = tokens.load_tokens("stand-in", ACCOUNT).unwrap();
    assert_eq!((stored.access_token.as_str(), stored.refresh_token.as_str()), ("access-2", "refresh-1"));
    assert_eq!(client.fetch_manifest(&provider, "acme-res-10k", "access-1").unwrap_err().kind, ErrorKind::AuthRequired, "the refreshed token replaces the old one at the provider");
    let manifest = client.fetch_manifest(&provider, "acme-res-10k", "access-2").unwrap();

    let fetched = SymbolDownloadManager::default().download_and_verify(&provider, &manifest.assets[0], -1).expect("the download matches size, type and digest of the manifest");
    assert_eq!(fetched.payload, SYMBOL.as_bytes());

    revoke_stored_tokens(&client, &provider, &stored);
    assert!(provider_state.lock().unwrap().refresh_tokens.is_empty(), "the stand-in dropped the refresh token");
    assert_eq!(load_access_token(&client, &mut tokens, "stand-in", &provider, later + 3600), "", "a refresh with a revoked token fails and gives no token");

    let state = provider_state.lock().unwrap();
    assert!(state.log.iter().filter(|(line, _, _)| !line.starts_with("GET /oauth/authorize")).all(|(_, head, _)| head.contains("User-Agent: KiCad-RemoteProvider/1.0") && !head.contains("Cookie:")), "every request of the client (the browser page excepted) carries the client name of KiCad and no cookie");
    let token_calls: Vec<_> = state.log.iter().filter(|(line, _, _)| line.starts_with("POST /oauth/token")).collect();
    assert_eq!(token_calls.len(), 3, "the wrong state stops the first sign-in before the token call: one exchange, one refresh, one refresh after the revoke");
    assert!(token_calls.iter().all(|(_, head, _)| head.contains("Cache-Control: no-store")));
}
