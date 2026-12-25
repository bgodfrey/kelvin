use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use super::loopback::{LoopbackServer, parse_authorization_response};
use super::pkce::{create_code_challenge, generate_code_verifier, generate_state};
use super::session::OauthSession;
#[cfg(windows)]
use super::token_store::PlatformSecretBackend;
use super::token_store::{MemorySecretBackend, OauthTokenSet, SecretBackend, SecureTokenStore};

#[test]
fn the_code_challenge_of_rfc_7636_matches() {
    assert_eq!(create_code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
}

#[test]
fn a_generated_verifier_and_state_use_the_unreserved_characters_and_differ_each_time() {
    let verifier = generate_code_verifier();
    let state = generate_state();
    assert!((43..=128).contains(&verifier.len()));
    assert!(verifier.chars().all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c)));
    assert!(state.len() >= 32 && state.chars().all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c)));
    assert!(!create_code_challenge(&verifier).is_empty());
    assert_ne!(verifier, generate_code_verifier());
    assert_ne!(state, generate_state());
    let spread: std::collections::HashSet<char> = (0..40).flat_map(|_| generate_code_verifier().chars().collect::<Vec<_>>()).collect();
    assert!(spread.len() > 55, "{} distinct characters in 40 verifiers", spread.len());
}

#[test]
fn the_authorization_url_carries_the_pkce_challenge_and_encodes_each_value() {
    let session = OauthSession {
        authorization_endpoint: "https://provider.example.test/oauth/authorize".into(),
        client_id: "kicad desktop".into(),
        redirect_uri: "http://127.0.0.1:9000/oauth/callback".into(),
        scope: "openid parts.read".into(),
        state: "st~ate".into(),
        code_verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
    };
    assert_eq!(
        session.build_authorization_url(),
        "https://provider.example.test/oauth/authorize?response_type=code&client_id=kicad%20desktop&redirect_uri=http%3A%2F%2F127.0.0.1%3A9000%2Foauth%2Fcallback&scope=openid%20parts.read&state=st~ate&code_challenge_method=S256&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    let with_query = OauthSession { authorization_endpoint: "https://p.test/a?tenant=1".into(), ..session };
    assert!(with_query.build_authorization_url().starts_with("https://p.test/a?tenant=1&response_type=code"));
}

#[test]
fn a_callback_with_the_wrong_state_path_or_code_is_refused_with_the_reason() {
    let parse = |line: &str| parse_authorization_response(line, "/oauth/callback", "expected-state");
    assert!(parse("GET /oauth/callback?code=abc&state=wrong HTTP/1.1").unwrap_err().contains("state"));
    assert!(parse("GET /wrong/path?code=abc&state=expected-state HTTP/1.1").unwrap_err().contains("callback path"));
    assert!(parse("GET /oauth/callback?state=expected-state HTTP/1.1").unwrap_err().contains("authorization code"));
    assert!(parse("GET /oauth/callback?error=access_denied&state=expected-state HTTP/1.1").unwrap_err().contains("OAuth error"));
    assert!(parse("").unwrap_err().contains("HTTP method"));
    assert!(parse("GET").unwrap_err().contains("callback URL"));
    let response = parse("GET  /oauth/callback?x=1&&code=a%20b%2Bc&state=expected-state  HTTP/1.1").unwrap();
    assert_eq!((response.code.as_str(), response.state.as_str()), ("a b+c", "expected-state"));
}

fn call(port: u16, target: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the loopback server listens");
    stream.write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn the_loopback_server_takes_the_code_from_one_browser_call_and_answers_it() {
    let server = LoopbackServer::start("/oauth/callback", "expected-state").unwrap();
    assert!(server.redirect_uri().starts_with("http://127.0.0.1:"));
    assert!(server.redirect_uri().ends_with("/oauth/callback"));
    let port = server.port();
    let waiting = std::thread::spawn(move || server.wait(Duration::from_secs(20)));
    let reply = call(port, "/oauth/callback?code=the-code&state=expected-state");
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n") && reply.contains("Cache-Control: no-store") && reply.contains("Authentication complete."), "{reply}");
    assert_eq!(waiting.join().unwrap().unwrap().code, "the-code");
}

#[test]
fn the_loopback_server_answers_a_wrong_state_with_a_failure_page_and_ends() {
    let server = LoopbackServer::start("/oauth/callback", "expected-state").unwrap();
    let port = server.port();
    let waiting = std::thread::spawn(move || server.wait(Duration::from_secs(20)));
    let reply = call(port, "/oauth/callback?code=the-code&state=other");
    assert!(reply.contains("Authentication failed."), "{reply}");
    assert!(waiting.join().unwrap().unwrap_err().contains("state"));
}

#[test]
fn the_loopback_server_gives_up_after_the_timeout() {
    let server = LoopbackServer::start("/oauth/callback", "s").unwrap();
    assert!(server.wait(Duration::from_millis(100)).unwrap_err().contains("Timed out"));
}

fn tokens() -> OauthTokenSet {
    OauthTokenSet { access_token: "access-token".into(), refresh_token: "refresh-token".into(), id_token: "id-token".into(), token_type: "Bearer".into(), scope: "openid profile parts.read".into(), expires_at: 1777777777 }
}

#[test]
fn tokens_are_stored_loaded_and_deleted_under_the_service_of_the_provider() {
    let mut store = SecureTokenStore::new(Box::new(MemorySecretBackend::default()));
    assert!(store.store_tokens("provider-acme", "user@example.test", &tokens()));
    assert_eq!(store.load_tokens("provider-acme", "user@example.test"), Some(tokens()));
    assert_eq!(store.load_tokens("provider-acme", "other@example.test"), None);
    assert_eq!(store.load_tokens("provider-other", "user@example.test"), None);
    assert!(store.delete_tokens("provider-acme", "user@example.test"));
    assert_eq!(store.load_tokens("provider-acme", "user@example.test"), None);
    assert_eq!(SecureTokenStore::make_service_name("provider-acme"), "org.kicad.remote_provider.provider-acme");
}

#[test]
fn the_stored_secret_is_the_sorted_compact_json_and_a_damaged_secret_loads_as_nothing() {
    assert_eq!(
        tokens().to_json().to_string(),
        r#"{"access_token":"access-token","expires_at":1777777777,"id_token":"id-token","refresh_token":"refresh-token","scope":"openid profile parts.read","token_type":"Bearer"}"#
    );
    let mut backend = MemorySecretBackend::default();
    backend.store_secret(&SecureTokenStore::make_service_name("p"), "a", "{\"access_token\":\"x\"}");
    backend.store_secret(&SecureTokenStore::make_service_name("p"), "b", "not json");
    let store = SecureTokenStore::new(Box::new(backend));
    assert_eq!(store.load_tokens("p", "a"), None, "a token set without its other fields does not load");
    assert_eq!(store.load_tokens("p", "b"), None);
}

#[cfg(windows)]
#[test]
#[ignore = "writes to the Credential Manager of the user who runs the tests"]
fn tokens_go_to_the_credential_manager_and_back() {
    let provider = format!("kelvin-test-{}", std::process::id());
    let mut store = SecureTokenStore::new(Box::new(PlatformSecretBackend));
    assert!(store.store_tokens(&provider, "user@example.test", &tokens()));
    assert_eq!(store.load_tokens(&provider, "user@example.test"), Some(tokens()));
    assert!(store.delete_tokens(&provider, "user@example.test"));
    assert_eq!(store.load_tokens(&provider, "user@example.test"), None);
}

#[test]
fn the_token_store_does_not_serialize_into_the_provider_settings() {
    let mut settings = crate::remote_provider::settings::RemoteProviderSettings::default();
    let entry = settings.upsert_provider("https://provider.example.test/.well-known/kicad-remote-provider");
    entry.last_account_label = "Acme User".to_owned();
    entry.last_auth_status = "signed_in".to_owned();
    let mut store = SecureTokenStore::new(Box::new(MemorySecretBackend::default()));
    assert!(store.store_tokens("provider-acme", "user@example.test", &tokens()));
    let dumped = settings.to_json().to_string();
    assert!(!dumped.contains("access-token") && !dumped.contains("refresh-token") && !dumped.contains("id-token"));
}
