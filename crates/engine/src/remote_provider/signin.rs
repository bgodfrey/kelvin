// Port of KiCad 10.0.8 eeschema/widgets/panel_remote_symbol.cpp (loadAccessToken, startInteractiveLogin, onOAuthLoopback and the token steps of signOutProvider, without the panel).
// Forced by wxEvtHandler: KiCad's loopback server posts its result to the panel as an event; `PendingSignIn::wait_for_tokens` blocks on the loopback server and the caller runs it on a worker thread.

use std::time::Duration;

use crate::io_error::IoError;
use super::client::RemoteProviderClient;
use super::metadata::{AuthType, RemoteProviderMetadata};
use super::models::OauthServerMetadata;
use crate::oauth::loopback::LoopbackServer;
use crate::oauth::pkce::{generate_code_verifier, generate_state};
use crate::oauth::session::OauthSession;
use crate::oauth::token_store::{OauthTokenSet, SecureTokenStore};

pub const ACCOUNT: &str = "default";
const CALLBACK_PATH: &str = "/oauth/callback";
const EXPIRY_MARGIN_SECONDS: i64 = 60;

pub struct PendingSignIn {
    oauth: OauthServerMetadata,
    session: OauthSession,
    server: LoopbackServer,
}

pub fn fresh_access_token(client: &RemoteProviderClient, stored: Option<OauthTokenSet>, provider: &RemoteProviderMetadata, now: i64) -> (String, Option<OauthTokenSet>) {
    let Some(stored) = stored else { return (String::new(), None) };
    if stored.expires_at == 0 || stored.expires_at > now + EXPIRY_MARGIN_SECONDS {
        return (stored.access_token, None);
    }
    if stored.refresh_token.is_empty() {
        return (String::new(), None);
    }
    let Ok(oauth) = client.fetch_oauth_server_metadata(provider) else { return (String::new(), None) };
    let Ok(mut refreshed) = client.refresh_access_token(&oauth, &provider.auth.client_id, &stored.refresh_token) else { return (String::new(), None) };
    if refreshed.refresh_token.is_empty() {
        refreshed.refresh_token = stored.refresh_token;
    }
    (refreshed.access_token.clone(), Some(refreshed))
}

pub fn load_access_token(client: &RemoteProviderClient, tokens: &mut SecureTokenStore, provider_id: &str, provider: &RemoteProviderMetadata, now: i64) -> String {
    let (access_token, refreshed) = fresh_access_token(client, tokens.load_tokens(provider_id, ACCOUNT), provider, now);
    match refreshed {
        Some(refreshed) if !tokens.store_tokens(provider_id, ACCOUNT, &refreshed) => String::new(),
        _ => access_token,
    }
}

pub fn start_interactive_login(client: &RemoteProviderClient, provider: &RemoteProviderMetadata) -> Result<Option<PendingSignIn>, IoError> {
    if provider.auth.kind != AuthType::Oauth2 {
        return Ok(None);
    }
    let oauth = client.fetch_oauth_server_metadata(provider).map_err(|error| error.message)?;
    let state = generate_state();
    let server = LoopbackServer::start(CALLBACK_PATH, &state).map_err(|_| IoError::new("Unable to start the local OAuth callback listener."))?;
    let session = OauthSession {
        authorization_endpoint: oauth.authorization_endpoint.clone(),
        client_id: provider.auth.client_id.clone(),
        redirect_uri: server.redirect_uri(),
        scope: provider.auth.scopes.join(" "),
        state,
        code_verifier: generate_code_verifier(),
    };
    Ok(Some(PendingSignIn { oauth, session, server }))
}

impl PendingSignIn {
    pub fn authorization_url(&self) -> String {
        self.session.build_authorization_url()
    }

    pub fn wait_for_tokens(self, client: &RemoteProviderClient, timeout: Duration) -> Result<OauthTokenSet, IoError> {
        let response = self.server.wait(timeout).map_err(|_| IoError::new("Remote provider sign-in was cancelled or failed."))?;
        client.exchange_authorization_code(&self.oauth, &self.session, &response.code).map_err(|error| if error.message.is_empty() { IoError::new("Remote provider sign-in failed.") } else { error.message.into() })
    }
}

pub fn store_signed_in(tokens: &mut SecureTokenStore, provider_id: &str, mut signed_in: OauthTokenSet) -> Result<(), IoError> {
    if signed_in.refresh_token.is_empty() && let Some(existing) = tokens.load_tokens(provider_id, ACCOUNT) {
        signed_in.refresh_token = existing.refresh_token;
    }
    if tokens.store_tokens(provider_id, ACCOUNT, &signed_in) { Ok(()) } else { Err(IoError::new("Failed to store remote provider tokens securely.")) }
}

pub fn revoke_stored_tokens(client: &RemoteProviderClient, provider: &RemoteProviderMetadata, stored: &OauthTokenSet) {
    let Ok(oauth) = client.fetch_oauth_server_metadata(provider) else { return };
    let token = if stored.refresh_token.is_empty() { &stored.access_token } else { &stored.refresh_token };
    let _ = client.revoke_token(&oauth, &provider.auth.client_id, token);
}
