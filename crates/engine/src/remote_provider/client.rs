// Port of KiCad 10.0.8 common/remote_provider_client.cpp.
// Forced by libcurl: the default handler is the engine's own HTTP/1.1 transport (`http_lib/transport.rs`), which follows redirects and sets the agent `KiCad-RemoteProvider/1.0`; its connect timeout is 30 s, not 10 s.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::io_error::IoError;
use super::metadata::{AuthType, RemoteProviderMetadata};
use super::models::{ErrorKind, OauthServerMetadata, PartManifest, RemoteProviderError, SigninState};
use super::utils::url_encode;
use crate::http_lib::transport::{get_bytes, post_bytes};
use crate::oauth::session::OauthSession;
use crate::oauth::token_store::OauthTokenSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
}

#[derive(Clone, Debug)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub body: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct HttpResponse {
    pub status_code: u16,
    pub body: String,
}

pub type HttpHandler = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, IoError>>;

pub struct RemoteProviderClient {
    handler: HttpHandler,
}

fn join_url(base_url: &str, path: &str) -> String {
    if path.starts_with("https://") || path.starts_with("http://") {
        return path.to_owned();
    }
    let base = base_url.trim_end_matches('/');
    if path.starts_with('/') { format!("{base}{path}") } else { format!("{base}/{path}") }
}

fn build_parts_url(provider: &RemoteProviderMetadata, part_id: &str) -> String {
    join_url(&provider.api_base_url, &provider.parts_endpoint_template.replace("{part_id}", &url_encode(part_id)))
}

fn default_http_handler(request: &HttpRequest) -> Result<HttpResponse, IoError> {
    let mut headers = request.headers.clone();
    headers.push(("User-Agent".to_owned(), "KiCad-RemoteProvider/1.0".to_owned()));
    let (status_code, body) = match request.method {
        HttpMethod::Get => get_bytes(&request.url, &headers)?,
        HttpMethod::Post => post_bytes(&request.url, &headers, request.body.as_bytes())?,
    };
    Ok(HttpResponse { status_code, body: String::from_utf8_lossy(&body).into_owned() })
}

fn invalid(error: IoError) -> RemoteProviderError {
    RemoteProviderError::new(ErrorKind::InvalidResponse, error)
}

fn accept_json() -> (String, String) {
    ("Accept".to_owned(), "application/json".to_owned())
}

fn form_headers(no_store: bool) -> Vec<(String, String)> {
    let mut headers = vec![accept_json(), ("Content-Type".to_owned(), "application/x-www-form-urlencoded".to_owned())];
    if no_store {
        headers.push(("Cache-Control".to_owned(), "no-store".to_owned()));
    }
    headers
}

impl Default for RemoteProviderClient {
    fn default() -> RemoteProviderClient {
        RemoteProviderClient { handler: Box::new(default_http_handler) }
    }
}

impl RemoteProviderClient {
    pub fn with_handler(handler: HttpHandler) -> RemoteProviderClient {
        RemoteProviderClient { handler }
    }

    pub fn metadata_discovery_url(provider_url: &str) -> String {
        const SUFFIX: &str = "/.well-known/kicad-remote-provider";
        if provider_url.ends_with(SUFFIX) {
            return provider_url.to_owned();
        }
        format!("{}{SUFFIX}", provider_url.trim_end_matches('/'))
    }

    pub fn discover_provider(&self, provider_url: &str) -> Result<RemoteProviderMetadata, RemoteProviderError> {
        let request = HttpRequest { method: HttpMethod::Get, url: RemoteProviderClient::metadata_discovery_url(provider_url), body: String::new(), headers: vec![accept_json()] };
        let json = self.fetch_json(&request)?;
        RemoteProviderMetadata::from_json_default(&json).map_err(invalid)
    }

    pub fn fetch_oauth_server_metadata(&self, provider: &RemoteProviderMetadata) -> Result<OauthServerMetadata, RemoteProviderError> {
        if provider.auth.kind != AuthType::Oauth2 {
            return Ok(OauthServerMetadata::default());
        }
        let request = HttpRequest { method: HttpMethod::Get, url: provider.auth.metadata_url.clone(), body: String::new(), headers: vec![accept_json()] };
        let json = self.fetch_json(&request)?;
        OauthServerMetadata::from_json(&json, provider.allow_insecure_localhost).map_err(invalid)
    }

    pub fn exchange_authorization_code(&self, metadata: &OauthServerMetadata, session: &OauthSession, code: &str) -> Result<OauthTokenSet, RemoteProviderError> {
        let body = format!(
            "grant_type=authorization_code&code={}&client_id={}&redirect_uri={}&code_verifier={}",
            url_encode(code),
            url_encode(&session.client_id),
            url_encode(&session.redirect_uri),
            url_encode(&session.code_verifier)
        );
        let request = HttpRequest { method: HttpMethod::Post, url: metadata.token_endpoint.clone(), body, headers: form_headers(true) };
        let response = self.send_request(&request)?;
        RemoteProviderClient::parse_token_response(&response)
    }

    pub fn refresh_access_token(&self, metadata: &OauthServerMetadata, client_id: &str, refresh_token: &str) -> Result<OauthTokenSet, RemoteProviderError> {
        let body = format!("grant_type=refresh_token&refresh_token={}&client_id={}", url_encode(refresh_token), url_encode(client_id));
        let request = HttpRequest { method: HttpMethod::Post, url: metadata.token_endpoint.clone(), body, headers: form_headers(true) };
        let response = self.send_request(&request)?;
        RemoteProviderClient::parse_token_response(&response)
    }

    pub fn revoke_token(&self, metadata: &OauthServerMetadata, client_id: &str, token: &str) -> Result<(), RemoteProviderError> {
        if metadata.revocation_endpoint.is_empty() {
            return Ok(());
        }
        let body = format!("token={}&client_id={}", url_encode(token), url_encode(client_id));
        let request = HttpRequest { method: HttpMethod::Post, url: metadata.revocation_endpoint.clone(), body, headers: form_headers(false) };
        self.send_request(&request).map(|_| ())
    }

    pub fn get_sign_in_state(provider: &RemoteProviderMetadata, access_token: &str) -> SigninState {
        if provider.auth.kind != AuthType::Oauth2 {
            SigninState::NotRequired
        } else if access_token.is_empty() {
            SigninState::Required
        } else {
            SigninState::Available
        }
    }

    pub fn fetch_manifest(&self, provider: &RemoteProviderMetadata, part_id: &str, access_token: &str) -> Result<PartManifest, RemoteProviderError> {
        if RemoteProviderClient::get_sign_in_state(provider, access_token) == SigninState::Required {
            return Err(RemoteProviderError::new(ErrorKind::AuthRequired, "Sign in required for this provider."));
        }
        let mut headers = vec![accept_json()];
        if !access_token.is_empty() {
            headers.push(("Authorization".to_owned(), format!("Bearer {access_token}")));
        }
        let request = HttpRequest { method: HttpMethod::Get, url: build_parts_url(provider, part_id), body: String::new(), headers };
        let json = self.fetch_json(&request)?;
        PartManifest::from_json_default(&json, provider.allow_insecure_localhost).map_err(invalid)
    }

    pub fn exchange_bootstrap_nonce(&self, metadata: &RemoteProviderMetadata, access_token: &str) -> Result<String, RemoteProviderError> {
        use super::utils::{normalized_url_origin, validate_remote_url_security};
        if metadata.session_bootstrap_url.is_empty() {
            return Err(invalid("Provider metadata does not include a session bootstrap URL.".into()));
        }
        let body = json!({ "access_token": access_token, "next_url": metadata.panel_url }).to_string();
        let headers = vec![accept_json(), ("Content-Type".to_owned(), "application/json".to_owned())];
        let request = HttpRequest { method: HttpMethod::Post, url: metadata.session_bootstrap_url.clone(), body, headers };
        let json = self.fetch_json(&request)?;
        let nonce_url = json.get("nonce_url").and_then(Value::as_str).ok_or_else(|| invalid("Bootstrap response did not include a nonce URL.".into()))?.to_owned();
        validate_remote_url_security(&nonce_url, metadata.allow_insecure_localhost, "Bootstrap nonce URL").map_err(invalid)?;
        if normalized_url_origin(&nonce_url) != normalized_url_origin(&metadata.session_bootstrap_url) {
            return Err(invalid("Bootstrap nonce URL origin does not match the bootstrap endpoint.".into()));
        }
        Ok(nonce_url)
    }

    fn send_request(&self, request: &HttpRequest) -> Result<HttpResponse, RemoteProviderError> {
        let response = (self.handler)(request).map_err(|message| RemoteProviderError::new(ErrorKind::Network, message))?;
        if (200..300).contains(&response.status_code) {
            return Ok(response);
        }
        let kind = match response.status_code {
            401 => ErrorKind::AuthRequired,
            403 => ErrorKind::AccessDenied,
            404 => ErrorKind::NotFound,
            500.. => ErrorKind::Server,
            _ => ErrorKind::InvalidResponse,
        };
        Err(RemoteProviderError { kind, http_status: response.status_code, message: format!("Remote provider request failed with HTTP {}.", response.status_code) })
    }

    fn fetch_json(&self, request: &HttpRequest) -> Result<Value, RemoteProviderError> {
        let response = self.send_request(request)?;
        serde_json::from_str(&response.body).map_err(|error| RemoteProviderError { kind: ErrorKind::InvalidResponse, http_status: response.status_code, message: format!("Remote provider returned invalid JSON: {error}") })
    }

    fn parse_token_response(response: &HttpResponse) -> Result<OauthTokenSet, RemoteProviderError> {
        let json: Value = serde_json::from_str(&response.body).map_err(|error| RemoteProviderError { kind: ErrorKind::InvalidResponse, http_status: response.status_code, message: format!("Remote provider returned invalid token JSON: {error}") })?;
        let incomplete = |error: String| RemoteProviderError { kind: ErrorKind::InvalidResponse, http_status: response.status_code, message: format!("Remote provider token response was incomplete: {error}") };
        let optional = |key: &str, default: &str| -> Result<String, RemoteProviderError> {
            match json.get(key) {
                None => Ok(default.to_owned()),
                Some(Value::String(value)) => Ok(value.clone()),
                Some(other) => Err(incomplete(format!("type must be string, but is {other}"))),
            }
        };
        let access_token = match json.get("access_token") {
            Some(Value::String(value)) => value.clone(),
            Some(other) => return Err(incomplete(format!("type must be string, but is {other}"))),
            None => return Err(incomplete("key 'access_token' not found".to_owned())),
        };
        let expires_in = match json.get("expires_in") {
            None => 0,
            Some(value) => value.as_i64().ok_or_else(|| incomplete(format!("type must be number, but is {value}")))?,
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64);
        Ok(OauthTokenSet {
            access_token,
            refresh_token: optional("refresh_token", "")?,
            id_token: optional("id_token", "")?,
            token_type: optional("token_type", "Bearer")?,
            scope: optional("scope", "")?,
            expires_at: now + expires_in,
        })
    }
}
