// Port of KiCad 10.0.8 common/oauth/oauth_loopback_server.cpp.
// Forced by wxSocketServer: wx delivers the result as an event on the owner's event loop. Kelvin's server blocks in `wait`, which the caller runs on a worker thread, and returns the result.

use crate::io_error::IoError;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

pub const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthorizationResponse {
    pub code: String,
    pub state: String,
    pub error: String,
    pub error_description: String,
}

pub struct LoopbackServer {
    listener: TcpListener,
    callback_path: String,
    expected_state: String,
    port: u16,
}

fn unescape(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |index: usize| bytes.get(index).and_then(|byte| (*byte as char).to_digit(16));
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_value(query: &str, key: &str) -> String {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| *name == key)
        .map(|(_, value)| unescape(value))
        .unwrap_or_default()
}

pub fn parse_authorization_response(request_line: &str, expected_path: &str, expected_state: &str) -> Result<AuthorizationResponse, IoError> {
    let mut tokens = request_line.split(' ').filter(|token| !token.is_empty());
    tokens.next().ok_or("Missing HTTP method in callback request.")?;
    let target = tokens.next().ok_or("Missing callback URL in request.")?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != expected_path {
        return Err(IoError::new("Unexpected callback path."));
    }
    let state = query_value(query, "state");
    if state != expected_state {
        return Err(IoError::new("OAuth callback state did not match."));
    }
    let mut response = AuthorizationResponse { state, error: query_value(query, "error"), error_description: query_value(query, "error_description"), ..AuthorizationResponse::default() };
    if !response.error.is_empty() {
        return Err(IoError::new("Authorization server returned an OAuth error."));
    }
    response.code = query_value(query, "code");
    if response.code.is_empty() {
        return Err(IoError::new("Missing authorization code in callback."));
    }
    Ok(response)
}

fn send_http_response(client: &mut TcpStream, success: bool) {
    let body = if success { "<!DOCTYPE html><html><body><p>Authentication complete.</p></body></html>" } else { "<!DOCTYPE html><html><body><p>Authentication failed.</p></body></html>" };
    let header = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len());
    let _ = client.write_all(header.as_bytes());
    let _ = client.write_all(body.as_bytes());
    let _ = client.flush();
}

impl LoopbackServer {
    pub fn start(callback_path: &str, expected_state: &str) -> Result<LoopbackServer, IoError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        if port == 0 {
            return Err(IoError::new("The loopback server has no port."));
        }
        Ok(LoopbackServer { listener, callback_path: callback_path.to_owned(), expected_state: expected_state.to_owned(), port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{}", self.port, self.callback_path)
    }

    fn handle_client(&self, client: &mut TcpStream) -> Result<AuthorizationResponse, IoError> {
        let _ = client.set_nonblocking(false);
        let _ = client.set_read_timeout(Some(Duration::from_secs(5)));
        let mut request = Vec::with_capacity(512);
        let mut buffer = [0u8; 512];
        while let Ok(count) = client.read(&mut buffer) {
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") || request.len() > 4096 {
                break;
            }
        }
        let text = String::from_utf8_lossy(&request);
        let request_line = text.split("\r\n").next().unwrap_or_default();
        let result = parse_authorization_response(request_line, &self.callback_path, &self.expected_state);
        send_http_response(client, result.is_ok());
        result
    }

    pub fn wait(self, timeout: Duration) -> Result<AuthorizationResponse, IoError> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.listener.accept() {
                Ok((mut client, _)) => return self.handle_client(&mut client),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(IoError::new("Timed out waiting for the authorization callback."));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
}
