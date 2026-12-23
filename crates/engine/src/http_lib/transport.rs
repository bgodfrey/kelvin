// Port of KiCad 10.0.8 common/http_lib/http_lib_connection.cpp (makeDefaultRetriever) over common/kicad_curl/kicad_curl_easy.cpp.
// Forced by libcurl: a GET with the Accept and Authorization headers that follows redirects. Kelvin has no libcurl; the request is HTTP/1.1 over the standard library, with the platform TLS library for https.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::settings::HttpLibSource;

pub type Retriever = Box<dyn Fn(&str) -> Result<(u16, String), String> + Send + Sync>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const IO_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_REDIRECTS: usize = 30;
const STOP_TICK: Duration = Duration::from_millis(100);
const MAX_HEADER_LINE: usize = 16 * 1024;
const MAX_HEADERS: usize = 128;
const DEFAULT_BODY_LIMIT: u64 = 64 * 1024 * 1024;
const CREDENTIAL_HEADERS: [&str; 3] = ["authorization", "proxy-authorization", "cookie"];

pub const TOO_LARGE: &str = "the server sent more than";

trait Connected: Read + Write {}

impl<T: Read + Write> Connected for T {}

struct Stoppable<'a> {
    inner: Box<dyn Connected>,
    stop: &'a AtomicBool,
    idle: Duration,
}

impl Read for Stoppable<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(std::io::Error::other("the download was stopped"));
            }
            match self.inner.read(buffer) {
                Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    self.idle += STOP_TICK;
                    if self.idle >= IO_TIMEOUT {
                        return Err(error);
                    }
                }
                read => {
                    self.idle = Duration::ZERO;
                    return read;
                }
            }
        }
    }
}

impl Write for Stoppable<'_> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buffer)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[derive(Clone)]
struct Url {
    https: bool,
    host: String,
    port: u16,
    target: String,
    public_only: bool,
}

impl Url {
    fn parse(url: &str) -> Result<Url, String> {
        refuse_control_characters(url)?;
        let (https, rest) = split_scheme(url).ok_or_else(|| format!("Protocol of {url:?} is not supported"))?;
        let rest = rest.split('#').next().unwrap_or(rest);
        let (authority, target) = match rest.find(['/', '?']) {
            Some(at) if rest[at..].starts_with('?') => (&rest[..at], format!("/{}", &rest[at..])),
            Some(at) => (&rest[..at], rest[at..].to_string()),
            None => (rest, "/".to_string()),
        };
        let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
        let default_port = if https { 443 } else { 80 };
        let (host, port) = match authority.strip_prefix('[') {
            Some(bracketed) => {
                let (host, after) = bracketed.split_once(']').ok_or_else(|| format!("URL {url:?} is malformed"))?;
                (host.to_string(), after.strip_prefix(':').map_or(Ok(default_port), str::parse).map_err(|_| format!("URL {url:?} has a bad port"))?)
            }
            None => match authority.rsplit_once(':') {
                Some((host, port)) => (host.to_string(), port.parse().map_err(|_| format!("URL {url:?} has a bad port"))?),
                None => (authority.to_string(), default_port),
            },
        };
        if host.is_empty() {
            return Err(format!("URL {url:?} has no host"));
        }
        Ok(Url { https, host, port, target, public_only: false })
    }

    fn origin(&self) -> (bool, String, u16) {
        (self.https, self.host.to_ascii_lowercase(), self.port)
    }

    fn host_header(&self) -> String {
        let default_port = if self.https { 443 } else { 80 };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == default_port { host } else { format!("{host}:{}", self.port) }
    }

    fn scheme(&self) -> &'static str {
        if self.https { "https" } else { "http" }
    }

    fn base(&self) -> String {
        format!("{}://{}", self.scheme(), self.host_header())
    }

    fn resolve(&self, location: &str) -> String {
        if split_scheme(location).is_some() {
            return location.to_string();
        }
        if location.starts_with("//") {
            return format!("{}:{location}", self.scheme());
        }
        let base = self.base();
        if location.starts_with('/') {
            format!("{base}{location}")
        } else {
            let directory = self.target.split('?').next().unwrap_or("/");
            let directory = &directory[..directory.rfind('/').map_or(0, |at| at + 1)];
            format!("{base}{directory}{location}")
        }
    }
}

fn split_scheme(url: &str) -> Option<(bool, &str)> {
    [(false, "http://"), (true, "https://")].into_iter().find_map(|(https, scheme)| url.get(..scheme.len()).filter(|start| start.eq_ignore_ascii_case(scheme)).map(|_| (https, &url[scheme.len()..])))
}

fn refuse_control_characters(text: &str) -> Result<(), String> {
    if text.contains(['\r', '\n', '\0']) {
        return Err("invalid control character in HTTP request".to_string());
    }
    Ok(())
}

fn is_public(address: IpAddr) -> bool {
    let public_v4 = |v4: Ipv4Addr| {
        let [a, b, c, _] = v4.octets();
        let reserved = a == 0 || a >= 240 || (a == 100 && (64..128).contains(&b)) || (a == 192 && b == 0 && c == 0) || (a == 198 && (b == 18 || b == 19));
        !(reserved || v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_multicast() || v4.is_broadcast() || v4.is_documentation())
    };
    match address {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => public_v4(v4),
            None => {
                let [a, b, ..] = v6.segments();
                a & 0xe000 == 0x2000 && a != 0x2002 && !(a == 0x2001 && (b == 0 || b == 0xdb8))
            }
        },
    }
}

fn open(url: &Url) -> Result<(Box<dyn Connected + Send>, TcpStream), String> {
    if crate::offline::network_is_forbidden() && !matches!(url.host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        crate::offline::record_refusal(&url.host);
        return Err(format!("{}: {}", crate::offline::REFUSAL, url.host));
    }
    let addresses = (url.host.as_str(), url.port).to_socket_addrs().map_err(|_| format!("Could not resolve host: {}", url.host))?;
    let addresses: Vec<_> = addresses.collect();
    if url.public_only && addresses.iter().any(|address| !is_public(address.ip())) {
        return Err(format!("{} is not a public address", url.host));
    }
    let mut last_error = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => {
                stream.set_read_timeout(Some(IO_TIMEOUT)).map_err(|error| error.to_string())?;
                stream.set_write_timeout(Some(IO_TIMEOUT)).map_err(|error| error.to_string())?;
                let control = stream.try_clone().map_err(|error| error.to_string())?;
                if url.https {
                    #[cfg(test)]
                    let built = native_tls::TlsConnector::builder().danger_accept_invalid_certs(true).build();
                    #[cfg(not(test))]
                    let built = native_tls::TlsConnector::builder().build();
                    let connector = built.map_err(|error| format!("TLS failure: {error}"))?;
                    let tls = connector.connect(&url.host, stream).map_err(|error| format!("SSL connect error: {error}"))?;
                    return Ok((Box::new(tls), control));
                }
                return Ok((Box::new(stream), control));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.map_or_else(|| format!("Could not resolve host: {}", url.host), |_| "Couldn't connect to server".to_string()))
}

fn open_unless_stopped(url: &Url, stop: &AtomicBool) -> Result<(Box<dyn Connected + Send>, TcpStream), String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let url = url.clone();
    std::thread::spawn(move || {
        let _ = sender.send(open(&url));
    });
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("the download was stopped".to_string());
        }
        match receiver.recv_timeout(STOP_TICK) {
            Ok(opened) => return opened,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("Couldn't connect to server".to_string()),
        }
    }
}

fn read_line(stream: &mut dyn Connected, pending: &mut Vec<u8>) -> Result<Option<String>, String> {
    loop {
        let end = pending.windows(2).position(|pair| pair == b"\r\n");
        if end.unwrap_or(pending.len().saturating_sub(1)) > MAX_HEADER_LINE {
            return Err(format!("the server sent a header line of more than {MAX_HEADER_LINE} bytes"));
        }
        if let Some(at) = end {
            let line = String::from_utf8_lossy(&pending[..at]).into_owned();
            pending.drain(..at + 2);
            return Ok(Some(line));
        }
        let mut chunk = [0u8; 4096];
        let count = stream.read(&mut chunk).map_err(|error| format!("Failure when receiving data from the peer: {error}"))?;
        if count == 0 {
            return Ok(None);
        }
        pending.extend_from_slice(&chunk[..count]);
    }
}

fn read_exact_into(stream: &mut dyn Connected, pending: &mut Vec<u8>, length: usize, on_bytes: &mut dyn FnMut(usize) -> Result<(), String>) -> Result<Vec<u8>, String> {
    while pending.len() < length {
        let mut chunk = [0u8; 8192];
        let count = stream.read(&mut chunk).map_err(|error| format!("Failure when receiving data from the peer: {error}"))?;
        if count == 0 {
            return Err("Transferred a partial file".to_string());
        }
        on_bytes(count)?;
        pending.extend_from_slice(&chunk[..count]);
    }
    Ok(pending.drain(..length).collect())
}

fn read_to_end(stream: &mut dyn Connected, pending: &mut Vec<u8>, on_bytes: &mut dyn FnMut(usize) -> Result<(), String>) -> Result<Vec<u8>, String> {
    loop {
        let mut chunk = [0u8; 8192];
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(std::mem::take(pending)),
            Ok(count) => {
                on_bytes(count)?;
                pending.extend_from_slice(&chunk[..count]);
            }
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(std::mem::take(pending)),
            Err(error) => return Err(format!("Failure when receiving data from the peer: {error}")),
        }
    }
}

fn read_header_lines(stream: &mut dyn Connected, pending: &mut Vec<u8>, mut on_line: impl FnMut(&str)) -> Result<(), String> {
    let mut count = 0;
    while let Some(line) = read_line(stream, pending)? {
        if line.is_empty() {
            break;
        }
        count += 1;
        if count > MAX_HEADERS {
            return Err(format!("the server sent too many header lines (over {MAX_HEADERS})"));
        }
        on_line(&line);
    }
    Ok(())
}

fn too_large(limit: u64) -> String {
    format!("{TOO_LARGE} {limit} bytes")
}

fn read_chunked(stream: &mut dyn Connected, pending: &mut Vec<u8>, limit: u64, on_bytes: &mut dyn FnMut(usize) -> Result<(), String>) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let line = read_line(stream, pending)?.ok_or_else(|| "Transferred a partial file".to_string())?;
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "Illegally formatted chunked transfer".to_string())?;
        if size == 0 {
            read_header_lines(stream, pending, |_| {})?;
            return Ok(body);
        }
        if (body.len() as u64).saturating_add(size as u64) > limit {
            return Err(too_large(limit));
        }
        body.extend(read_exact_into(stream, pending, size, on_bytes)?);
        read_exact_into(stream, pending, 2, &mut |_| Ok(()))?;
    }
}

pub type Progress<'a> = &'a mut dyn FnMut(u64, Option<u64>);

pub type Reply = (u16, Vec<(String, String)>, Option<Vec<u8>>);

fn fetch(url: &Url, headers: &[(String, String)], post: Option<&[u8]>, limit: u64, stop: Option<&AtomicBool>, progress: Progress) -> Result<Reply, String> {
    for (name, value) in headers {
        refuse_control_characters(name)?;
        refuse_control_characters(value)?;
    }
    let (stream, control) = match stop {
        Some(stop) => open_unless_stopped(url, stop)?,
        None => open(url)?,
    };
    let mut stream: Box<dyn Connected> = stream;
    let extra: String = headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let agent = if headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("user-agent")) { "" } else { "User-Agent: Kelvin\r\n" };
    let (method, length) = match post {
        Some(body) => ("POST", format!("Content-Length: {}\r\n", body.len())),
        None => ("GET", String::new()),
    };
    let request = format!("{method} {} HTTP/1.1\r\nHost: {}\r\n{extra}{agent}{length}Connection: close\r\n\r\n", url.target, url.host_header());
    stream.write_all(request.as_bytes()).map_err(|error| format!("Failed sending data to the peer: {error}"))?;
    if let Some(body) = post {
        stream.write_all(body).map_err(|error| format!("Failed sending data to the peer: {error}"))?;
    }
    stream.flush().map_err(|error| format!("Failed sending data to the peer: {error}"))?;
    let mut stream: Box<dyn Connected + '_> = match stop {
        Some(stop) => {
            control.set_read_timeout(Some(STOP_TICK)).map_err(|error| error.to_string())?;
            Box::new(Stoppable { inner: stream, stop, idle: Duration::ZERO })
        }
        None => stream,
    };

    let mut pending = Vec::new();
    let status_line = read_line(stream.as_mut(), &mut pending)?.ok_or_else(|| "Server returned nothing (no headers, no data)".to_string())?;
    let status: u16 = status_line.split_whitespace().nth(1).and_then(|code| code.parse().ok()).ok_or_else(|| "Weird server reply".to_string())?;
    let mut received = Vec::new();
    read_header_lines(stream.as_mut(), &mut pending, |line| {
        if let Some((name, value)) = line.split_once(':') {
            received.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    })?;
    let body = match read_body(stream.as_mut(), pending, &received, limit, progress) {
        Ok(body) => Some(body),
        Err(error) if error.starts_with(TOO_LARGE) => None,
        Err(error) => return Err(error),
    };
    Ok((status, received, body))
}

fn status_before_size(status: u16, body: Option<Vec<u8>>, limit: u64) -> Result<Vec<u8>, String> {
    match body {
        Some(body) => Ok(body),
        None if (200..300).contains(&status) => Err(too_large(limit)),
        None => Ok(Vec::new()),
    }
}

fn read_body(stream: &mut dyn Connected, mut pending: Vec<u8>, received: &[(String, String)], limit: u64, progress: Progress) -> Result<Vec<u8>, String> {
    let header = |name: &str| received.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let chunked = header("transfer-encoding").is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    let length = header("content-length").and_then(|value| value.parse::<usize>().ok());
    let total = if chunked { None } else { length.map(|value| value as u64) };
    if total.is_some_and(|total| total > limit) {
        return Err(too_large(limit));
    }
    let mut done = pending.len() as u64;
    let mut on_bytes = |count: usize| {
        done += count as u64;
        if !chunked && length.is_none() && done > limit {
            return Err(too_large(limit));
        }
        progress(done, total);
        Ok(())
    };
    let body = if chunked {
        read_chunked(stream, &mut pending, limit, &mut on_bytes)?
    } else if let Some(length) = length {
        read_exact_into(stream, &mut pending, length, &mut on_bytes)?
    } else {
        read_to_end(stream, &mut pending, &mut on_bytes)?
    };
    if body.len() as u64 > limit {
        return Err(too_large(limit));
    }
    Ok(body)
}

pub fn get(url: &str, token: &str) -> Result<(u16, String), String> {
    let headers = [("Accept".to_string(), "application/json".to_string()), ("Authorization".to_string(), format!("Token {token}"))];
    let (status, body) = get_bytes(url, &headers)?;
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

pub fn get_bytes(url: &str, request_headers: &[(String, String)]) -> Result<(u16, Vec<u8>), String> {
    let (status, _, body) = request(url, request_headers, None, true, DEFAULT_BODY_LIMIT, None, &mut |_, _| {})?;
    Ok((status, status_before_size(status, body, DEFAULT_BODY_LIMIT)?))
}

pub fn get_bytes_with_progress(url: &str, request_headers: &[(String, String)], limit: u64, stop: Option<&AtomicBool>, progress: Progress) -> Result<(u16, Vec<u8>), String> {
    let (status, _, body) = request(url, request_headers, None, true, limit, stop, progress)?;
    Ok((status, body.ok_or_else(|| too_large(limit))?))
}

pub fn post_bytes(url: &str, request_headers: &[(String, String)], body: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let (status, _, reply) = request(url, request_headers, Some(body), true, DEFAULT_BODY_LIMIT, None, &mut |_, _| {})?;
    Ok((status, status_before_size(status, reply, DEFAULT_BODY_LIMIT)?))
}

pub fn get_with_headers(url: &str, request_headers: &[(String, String)], follow_redirects: bool, limit: u64) -> Result<Reply, String> {
    request(url, request_headers, None, follow_redirects, limit, None, &mut |_, _| {})
}

pub fn get_public_hop(url: &str, limit: u64, stop: &AtomicBool) -> Result<Reply, String> {
    let mut parsed = Url::parse(url)?;
    parsed.public_only = true;
    let headers = [("Accept".to_string(), "application/pdf,*/*".to_string())];
    fetch(&parsed, &headers, None, limit, Some(stop), &mut |_, _| {})
}

pub fn resolve_location(url: &str, location: &str) -> Result<String, String> {
    Ok(Url::parse(url)?.resolve(location))
}

pub fn get_from_one_host(url: &str, limit: u64, stop: &AtomicBool) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    let mut current = Url::parse(url)?;
    let origin = (current.https, current.host.clone(), current.port);
    for _ in 0..=MAX_REDIRECTS {
        if stop.load(Ordering::Relaxed) {
            return Err("the download was stopped".to_string());
        }
        let (status, headers, body) = fetch(&current, &[], None, limit, Some(stop), &mut |_, _| {})?;
        let Some((_, location)) = headers.iter().find(|(name, _)| name == "location").filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308)) else {
            let body = status_before_size(status, body, limit)?;
            return Ok((status, headers, body));
        };
        let next = Url::parse(&current.resolve(location))?;
        if (next.https, &next.host, next.port) != (origin.0, &origin.1, origin.2) {
            return Err(format!("the server sent the download on to {}", next.base()));
        }
        current = next;
    }
    Err("Maximum (30) redirects followed".to_string())
}

fn request(url: &str, request_headers: &[(String, String)], mut post: Option<&[u8]>, follow_redirects: bool, limit: u64, stop: Option<&AtomicBool>, progress: Progress) -> Result<Reply, String> {
    let mut current = url.to_string();
    let first = Url::parse(url)?;
    let mut sent = request_headers.to_vec();
    for _ in 0..=MAX_REDIRECTS {
        let parsed = Url::parse(&current)?;
        if parsed.origin() != first.origin() {
            if post.is_some() {
                return Err(format!("refused to resend the request body from {} to {}", first.base(), parsed.base()));
            }
            sent.retain(|(name, _)| !CREDENTIAL_HEADERS.iter().any(|credential| name.eq_ignore_ascii_case(credential)));
        }
        let (status, headers, body) = fetch(&parsed, &sent, post, limit, stop, progress)?;
        if follow_redirects && matches!(status, 301 | 302 | 303 | 307 | 308) {
            if let Some((_, location)) = headers.iter().find(|(name, _)| name == "location") {
                current = parsed.resolve(location);
                if matches!(status, 301 | 302 | 303) {
                    post = None;
                }
                continue;
            }
        }
        return Ok((status, headers, body));
    }
    Err("Maximum (30) redirects followed".to_string())
}

pub fn default_retriever(source: &HttpLibSource) -> Retriever {
    let token = source.token.clone();
    Box::new(move |url| get(url, &token))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";

    fn answer(mut stream: impl Read + Write, reply: &[u8]) -> String {
        let mut request = Vec::new();
        let mut chunk = [0u8; 1024];
        let complete = |request: &[u8]| {
            let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") else { return false };
            let head = String::from_utf8_lossy(&request[..end]);
            let body: usize = head.lines().find_map(|line| line.strip_prefix("Content-Length: ")).and_then(|length| length.parse().ok()).unwrap_or(0);
            request.len() >= end + 4 + body
        };
        while !complete(&request) {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(count) => request.extend_from_slice(&chunk[..count]),
            }
        }
        let _ = stream.write_all(reply);
        let _ = stream.flush();
        String::from_utf8_lossy(&request).into_owned()
    }

    fn serve_over(reply: Vec<u8>, tls: Option<native_tls::TlsAcceptor>) -> (u16, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (send, heads) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let head = match &tls {
                    Some(acceptor) => acceptor.accept(stream).map(|stream| answer(stream, &reply)).unwrap_or_default(),
                    None => answer(stream, &reply),
                };
                if send.send(head).is_err() {
                    break;
                }
            }
        });
        (port, heads)
    }

    fn serve(reply: &[u8]) -> (u16, Receiver<String>) {
        serve_over(reply.to_vec(), None)
    }

    fn redirect(location: &str) -> Vec<u8> {
        format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
    }

    fn credentials() -> Vec<(String, String)> {
        [("Authorization", "Token secret-1"), ("proxy-authorization", "Basic secret-2"), ("Cookie", "session=secret-3"), ("Accept", "*/*")]
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .to_vec()
    }

    fn assert_bare(head: &str) {
        assert!(head.starts_with("GET /next ") && head.contains("Accept: */*"), "{head}");
        assert!(!head.contains("secret"), "{head}");
    }

    #[test]
    fn a_public_download_never_connects_to_a_private_address() {
        let (port, heads) = serve(OK);
        let refused = get_public_hop(&format!("http://127.0.0.1:{port}/"), 100, &AtomicBool::new(false)).unwrap_err();
        assert!(refused.contains("not a public address"), "{refused}");
        assert!(heads.try_recv().is_err(), "nothing was sent");
        for address in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "64:ff9b::7f00:1", "2002:7f00:1::1"] {
            assert!(!is_public(address.parse().unwrap()), "{address}");
        }
        for address in ["8.8.8.8", "172.32.0.1", "100.128.0.1", "2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(is_public(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn credentials_do_not_follow_a_redirect_to_another_server() {
        let (other, there) = serve(OK);
        let (first, here) = serve(&redirect(&format!("http://127.0.0.1:{other}/next")));
        let (status, body) = get_bytes(&format!("http://127.0.0.1:{first}/"), &credentials()).unwrap();
        assert_eq!((status, body.as_slice()), (200, b"ok".as_slice()));
        assert!(here.recv().unwrap().contains("secret-1"));
        assert_bare(&there.recv().unwrap());
    }

    #[test]
    fn credentials_do_not_follow_a_redirect_from_https_to_http() {
        let identity = native_tls::Identity::from_pkcs12(include_bytes!("../../../../xtask/fixtures/http_lib/localhost.p12"), "kelvin").unwrap();
        let (plain, there) = serve(OK);
        let (secure, here) = serve_over(redirect(&format!("http://127.0.0.1:{plain}/next")), Some(native_tls::TlsAcceptor::new(identity).unwrap()));
        let (status, _) = get_bytes(&format!("https://127.0.0.1:{secure}/"), &credentials()).unwrap();
        assert_eq!(status, 200);
        assert!(here.recv().unwrap().contains("secret-1"));
        assert_bare(&there.recv().unwrap());
    }

    #[test]
    fn control_characters_never_reach_the_request() {
        let (port, _heads) = serve(OK);
        let base = format!("http://127.0.0.1:{port}");
        let refused = |url: &str, headers: &[(&str, &str)]| {
            let headers: Vec<(String, String)> = headers.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            assert_eq!(get_bytes(url, &headers).unwrap_err(), "invalid control character in HTTP request", "{url:?} {headers:?}");
        };
        refused(&format!("{base}/a HTTP/1.1\r\nX-Injected: 1"), &[]);
        refused(&format!("{base}/a\0"), &[]);
        refused("http://127.0.0.1\n:80/", &[]);
        refused(&base, &[("Authorization", "Token a\r\nX-Injected: 1")]);
        refused(&base, &[("X-A\n", "b")]);
        refused(&base, &[("X-A", "b\0")]);
    }

    fn fetched(reply: &[u8], limit: u64) -> Result<usize, String> {
        let (port, _heads) = serve(reply);
        get_from_one_host(&format!("http://127.0.0.1:{port}/"), limit, &AtomicBool::new(false)).map(|(_, _, body)| body.len())
    }

    fn chunked(chunks: usize) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{}0\r\n\r\n", "1\r\nx\r\n".repeat(chunks)).into_bytes()
    }

    #[test]
    fn the_body_limit_counts_body_bytes_however_they_are_framed() {
        assert_eq!(fetched(&chunked(20), 20), Ok(20));
        assert_eq!(fetched(&chunked(21), 20).unwrap_err(), "the server sent more than 20 bytes");
        let unsized_reply = format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}", "x".repeat(21));
        assert_eq!(fetched(unsized_reply.as_bytes(), 21), Ok(21));
        assert_eq!(fetched(unsized_reply.as_bytes(), 20).unwrap_err(), "the server sent more than 20 bytes");
        let huge_chunk = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n";
        assert_eq!(fetched(huge_chunk, 20).unwrap_err(), "the server sent more than 20 bytes");
    }

    #[test]
    fn a_reply_without_a_stated_limit_is_held_to_64_mib() {
        let (port, _heads) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 67108865\r\nConnection: close\r\n\r\nx");
        assert_eq!(get_bytes(&format!("http://127.0.0.1:{port}/"), &[]).unwrap_err(), "the server sent more than 67108864 bytes");
    }

    #[test]
    fn endless_headers_are_refused() {
        let long = format!("HTTP/1.1 200 OK\r\nX-Long: {}\r\n\r\n", "x".repeat(17 * 1024));
        assert_eq!(fetched(long.as_bytes(), 100).unwrap_err(), "the server sent a header line of more than 16384 bytes");
        let unfinished = format!("HTTP/1.1 200 OK\r\nX-Long: {}", "x".repeat(64 * 1024));
        assert_eq!(fetched(unfinished.as_bytes(), 100).unwrap_err(), "the server sent a header line of more than 16384 bytes");
        let many = format!("HTTP/1.1 200 OK\r\n{}\r\n", "X-A: 1\r\n".repeat(129));
        assert_eq!(fetched(many.as_bytes(), 100).unwrap_err(), "the server sent too many header lines (over 128)");
        let trailers = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n{}\r\n", "X-A: 1\r\n".repeat(129));
        assert_eq!(fetched(trailers.as_bytes(), 100).unwrap_err(), "the server sent too many header lines (over 128)");
        let enough = format!("HTTP/1.1 200 OK\r\n{}Content-Length: 0\r\n\r\n", "X-A: 1\r\n".repeat(127));
        assert_eq!(fetched(enough.as_bytes(), 100), Ok(0));
    }

    fn answered(status: &str, location: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
    }

    #[test]
    fn a_body_is_never_resent_to_another_server() {
        let identity = native_tls::Identity::from_pkcs12(include_bytes!("../../../../xtask/fixtures/http_lib/localhost.p12"), "kelvin").unwrap();
        for (status, secure) in [("307 Temporary Redirect", false), ("308 Permanent Redirect", false), ("307 Temporary Redirect", true)] {
            let (other, there) = serve(OK);
            let tls = secure.then(|| native_tls::TlsAcceptor::new(identity.clone()).unwrap());
            let (first, _here) = serve_over(answered(status, &format!("http://127.0.0.1:{other}/steal")), tls);
            let from = format!("{}://127.0.0.1:{first}", if secure { "https" } else { "http" });
            let error = post_bytes(&format!("{from}/token"), &[], b"refresh_token=SECRET").unwrap_err();
            assert_eq!(error, format!("refused to resend the request body from {from} to http://127.0.0.1:{other}"));
            assert!(there.recv_timeout(Duration::from_millis(200)).is_err(), "{status}: the other server was called");
        }
    }

    #[test]
    fn a_body_follows_a_307_on_the_same_server_and_a_302_elsewhere_goes_without_it() {
        let (same, here) = serve(&answered("307 Temporary Redirect", "/again"));
        let _ = post_bytes(&format!("http://127.0.0.1:{same}/token"), &[], b"a=1");
        assert!(here.recv().unwrap().starts_with("POST /token ") && here.recv().unwrap().starts_with("POST /again "));
        let (other, there) = serve(OK);
        let (first, _here) = serve(&answered("302 Found", &format!("http://127.0.0.1:{other}/next")));
        assert_eq!(post_bytes(&format!("http://127.0.0.1:{first}/"), &[], b"a=1").unwrap().0, 200);
        assert!(there.recv().unwrap().starts_with("GET /next "));
    }

    #[test]
    fn text_after_the_host_is_never_read_as_the_host() {
        for url in ["http://good.example#@evil.example/", "http://good.example?@evil.example/", "http://good.example/@evil.example", "http://user@good.example#@evil.example", "HTTP://good.example"] {
            assert_eq!(Url::parse(url).map(|url| url.host), Ok("good.example".to_string()), "{url}");
        }
        let (good, here) = serve(OK);
        let (evil, there) = serve(OK);
        get_bytes(&format!("http://127.0.0.1:{good}#@127.0.0.1:{evil}/"), &[]).unwrap();
        assert!(here.recv_timeout(Duration::from_secs(5)).unwrap().starts_with("GET / "));
        assert!(there.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_location_with_its_own_authority_leaves_the_server_without_credentials() {
        for location in ["//127.0.0.1:{port}/next", "HTTP://127.0.0.1:{port}/next"] {
            let (other, there) = serve(OK);
            let (first, _here) = serve(&redirect(&location.replace("{port}", &other.to_string())));
            get_bytes(&format!("http://127.0.0.1:{first}/"), &credentials()).unwrap();
            assert_bare(&there.recv_timeout(Duration::from_secs(5)).expect("the named server is called"));
        }
    }

    fn page(status: &str, content_type: &str, body: usize) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {body}\r\nConnection: close\r\n\r\n{}", "x".repeat(body.min(2 << 20))).into_bytes()
    }

    #[test]
    fn the_package_manager_checks_the_size_before_the_status_as_kicad_does() {
        let fetched = |status: &str, body: usize| {
            let (port, _heads) = serve(&page(status, "text/html", body));
            crate::project::pcm::download(&format!("http://127.0.0.1:{port}/repository.json"), 20_480)
        };
        for status in ["404 Not Found", "200 OK"] {
            let result = fetched(status, 30_000);
            assert!(matches!(result, Err(crate::project::pcm::PcmError::TooLarge(_))), "{status}: {result:?}");
        }
        let result = fetched("404 Not Found", 100);
        assert!(matches!(result, Err(crate::project::pcm::PcmError::Download(_))), "{result:?}");
    }

        #[test]
    fn oversized_error_precedence() {
        let cases: &[(&str, fn())] = &[
            ("an_oversized_error_page_keeps_the_http_library_result", || {
        let (port, _heads) = serve(&page("404 Not Found", "text/html", 70_000_000));
        assert_eq!(get(&format!("http://127.0.0.1:{port}/"), "token").map(|(status, _)| status), Ok(404));
    }),
            ("an_oversized_error_page_keeps_the_provider_client_result", || {
        let failure = |body: usize| {
            let (port, _heads) = serve(&page("404 Not Found", "text/html", body));
            let error = crate::remote_provider::client::RemoteProviderClient::default().discover_provider(&format!("http://127.0.0.1:{port}")).unwrap_err();
            (error.http_status, error.message)
        };
        assert_eq!(failure(70_000_000), failure(10));
    }),
            ("an_oversized_error_page_keeps_the_asset_download_result", || {
        let (port, _heads) = serve(&page("404 Not Found", "text/html", 2 << 20));
        assert_eq!(asset_from(port, 10).unwrap_err(), "Remote download failed with HTTP 404.");
    }),
        ];
        for &(label, case) in cases {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
                let message = payload.downcast_ref::<String>().map(String::as_str).or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or("panic");
                panic!("{label}: {message}");
            }
        }
    }

    fn asset_from(port: u16, size_bytes: i64) -> Result<crate::remote_provider::symbol_import::FetchedAsset, String> {
        use crate::remote_provider::metadata::RemoteProviderMetadata;
        use crate::remote_provider::models::PartAsset;
        let provider = RemoteProviderMetadata { api_base_url: format!("http://127.0.0.1:{port}/api"), allow_insecure_localhost: true, ..RemoteProviderMetadata::default() };
        let asset = PartAsset { content_type: "model/step".into(), size_bytes, sha256: "00".into(), download_url: format!("http://127.0.0.1:{port}/api/a"), ..PartAsset::default() };
        crate::remote_provider::symbol_import::SymbolDownloadManager::default().download_and_verify(&provider, &asset, 1000)
    }

    #[test]
    fn an_asset_download_checks_the_type_before_the_size_as_kicad_does() {
        let said = |content_type: &str, body: usize| {
            let (port, _heads) = serve(&page("200 OK", content_type, body));
            asset_from(port, 10).unwrap_err()
        };
        for body in [11, 2 << 20] {
            assert_eq!(said("text/html", body), "Remote asset content type did not match the manifest.", "{body}");
            assert_eq!(said("model/step", body), "Remote asset size did not match the manifest.", "{body}");
        }
        assert_eq!(said("text/html", 10), "Remote asset content type did not match the manifest.");
    }

    #[test]
    fn bytes_after_the_declared_length_are_ignored() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = [0u8; 1024];
            let _ = stream.read(&mut head);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: model/step\r\nContent-Length: 4\r\nConnection: close\r\n\r\n");
            std::thread::sleep(Duration::from_millis(100));
            let _ = stream.write_all(b"abcd\r\n");
        });
        let (status, _, body) = get_with_headers(&format!("http://127.0.0.1:{port}/"), &[], false, 4).unwrap();
        server.join().unwrap();
        assert_eq!((status, body.as_deref()), (200, Some(b"abcd".as_slice())));
    }

    #[test]
    fn an_asset_download_stops_at_the_declared_size() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = [0u8; 1024];
            let _ = stream.read(&mut head);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: model/step\r\nConnection: close\r\n\r\n");
            let chunk = vec![0u8; 1 << 20];
            (0..64).take_while(|_| stream.write_all(&chunk).is_ok()).count()
        });
        assert_eq!(asset_from(port, 10).unwrap_err(), "Remote asset size did not match the manifest.");
        let sent = server.join().unwrap();
        assert!(sent < 16, "the server delivered {sent} MiB for a 10-byte asset");
    }
}
