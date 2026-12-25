// Port of KiCad 10.0.8 libs/kinng/src/kinng.cpp (KINNG_REQUEST_SERVER), with the parts of NNG 1.x that it uses as
// they appear on the wire: the req0 and rep0 protocols over the ipc transport.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const NNG_PROTO_REQ0: u16 = 0x30;
const NNG_PROTO_REP0: u16 = 0x31;
pub(crate) const MAX_MESSAGE_SIZE: u64 = 256 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 64;
const NNG_MAX_TTL: usize = 8;
const REQUEST_ID_FLAG: u32 = 0x8000_0000;
const MESSAGE_TYPE: u8 = 1;

pub type Callback = dyn Fn(u64, &[u8]) -> Vec<u8> + Send + Sync;
pub type ConnectionClosed = dyn Fn(u64) + Send + Sync;

#[derive(Clone, Copy)]
struct Timeouts {
    negotiate: Duration,
    head: Duration,
    body: Duration,
}

impl Default for Timeouts {
    fn default() -> Timeouts {
        Timeouts { negotiate: Duration::from_secs(5), head: Duration::from_secs(10), body: Duration::from_secs(10) }
    }
}

trait Pipe: Read + Write {
    fn clear_deadline(&mut self) -> io::Result<()>;
    fn read_exact_deadline(&mut self, buf: &mut [u8], deadline: Instant) -> io::Result<()>;
}

pub struct RequestServer {
    listener: platform::Listener,
    path: PathBuf,
    stopped: Arc<AtomicBool>,
    timeouts: Timeouts,
    activity: Arc<Activity>,
    idle_limit: Option<Duration>,
}

struct Activity(Mutex<ActivityState>);

struct ActivityState {
    answering: usize,
    since: Instant,
    closing: bool,
}

impl Activity {
    fn new() -> Activity {
        Activity(Mutex::new(ActivityState { answering: 0, since: Instant::now(), closing: false }))
    }

    fn state(&self) -> MutexGuard<'_, ActivityState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn touch(&self) {
        self.state().since = Instant::now();
    }

    fn begin(&self) -> Option<Answering<'_>> {
        let mut state = self.state();
        if state.closing {
            return None;
        }
        state.answering += 1;
        Some(Answering(self))
    }

    fn close_if_idle(&self, limit: Duration) -> Option<Duration> {
        let mut state = self.state();
        if state.answering > 0 {
            return Some(limit);
        }
        let left = limit.saturating_sub(state.since.elapsed());
        if left.is_zero() {
            state.closing = true;
            return None;
        }
        Some(left)
    }
}

struct Answering<'a>(&'a Activity);

impl Drop for Answering<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.answering -= 1;
        state.since = Instant::now();
    }
}

#[derive(Clone)]
pub struct StopHandle {
    stopped: Arc<AtomicBool>,
    path: PathBuf,
    activity: Arc<Activity>,
}

impl StopHandle {
    pub fn stop_after_answers(&self) {
        let handle = self.clone();
        std::thread::spawn(move || {
            while handle.activity.close_if_idle(Duration::ZERO).is_some() {
                std::thread::sleep(Duration::from_millis(5));
            }
            handle.stop();
        });
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        drop(platform::dial(&self.path));
    }
}

impl RequestServer {
    pub fn bind(path: &Path) -> io::Result<RequestServer> {
        Ok(RequestServer {
            listener: platform::Listener::bind(path)?,
            path: path.to_path_buf(),
            stopped: Arc::new(AtomicBool::new(false)),
            timeouts: Timeouts::default(),
            activity: Arc::new(Activity::new()),
            idle_limit: None,
        })
    }

    pub fn exit_when_idle(&mut self, limit: Duration) {
        self.idle_limit = Some(limit);
    }

    pub fn socket_url(&self) -> String {
        format!("ipc://{}", self.path.display())
    }

    pub fn stop_handle(&self) -> StopHandle {
        StopHandle { stopped: Arc::clone(&self.stopped), path: self.path.clone(), activity: Arc::clone(&self.activity) }
    }

    pub fn run(mut self, callback: Box<Callback>, closed: Box<ConnectionClosed>) -> io::Result<()> {
        let callback: Arc<Callback> = Arc::from(callback);
        let closed: Arc<ConnectionClosed> = Arc::from(closed);
        let live = Arc::new(AtomicUsize::new(0));
        let mut next_connection: u64 = 0;
        if let Some(limit) = self.idle_limit {
            let activity = Arc::clone(&self.activity);
            let stop = self.stop_handle();
            activity.touch();
            std::thread::spawn(move || {
                while let Some(wait) = activity.close_if_idle(limit) {
                    std::thread::sleep(wait);
                }
                stop.stop();
            });
        }
        loop {
            let accepted = self.listener.accept();
            if self.stopped.load(Ordering::Relaxed) {
                drop(accepted);
                drop(std::fs::remove_file(&self.path));
                return Ok(());
            }
            if accepted.as_ref().is_err_and(|error| error.kind() == io::ErrorKind::ConnectionAborted) {
                continue;
            }
            let stream = accepted?;
            self.activity.touch();
            if live.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                drop(stream);
                continue;
            }
            live.fetch_add(1, Ordering::Relaxed);
            next_connection += 1;
            let connection = next_connection;
            let callback = Arc::clone(&callback);
            let closed = Arc::clone(&closed);
            let live = Arc::clone(&live);
            let timeouts = self.timeouts;
            let activity = Arc::clone(&self.activity);
            std::thread::spawn(move || {
                serve_pipe(stream, connection, &*callback, &*closed, &timeouts, &activity);
                live.fetch_sub(1, Ordering::Relaxed);
            });
        }
    }
}

fn serve_pipe<S: Pipe>(stream: S, connection: u64, callback: &Callback, closed: &ConnectionClosed, timeouts: &Timeouts, activity: &Activity) {
    let _ = serve_loop(stream, connection, callback, timeouts, activity);
    closed(connection);
}

fn serve_loop<S: Pipe>(mut stream: S, connection: u64, callback: &Callback, timeouts: &Timeouts, activity: &Activity) -> io::Result<()> {
    negotiate(&mut stream, NNG_PROTO_REP0, NNG_PROTO_REQ0, timeouts.negotiate)?;
    loop {
        let Some(first) = await_message(&mut stream)? else { return Ok(()) };
        let Some(_answering) = activity.begin() else { return Ok(()) };
        match read_message(&mut stream, first, MAX_MESSAGE_SIZE, timeouts) {
            Ok(message) => {
                let Some(split) = backtrace_len(&message) else { continue };
                let (header, body) = message.split_at(split);
                let reply = callback(connection, body);
                write_message(&mut stream, header, &reply)?;
            }
            Err(ReadFailure::TooLarge(len)) => {
                let text = format!("the request is {len} bytes and the limit is {MAX_MESSAGE_SIZE} bytes; split it into several requests");
                reply_rejected(&mut stream, timeouts, &text);
                return Ok(());
            }
            Err(ReadFailure::Malformed) => {
                reply_rejected(&mut stream, timeouts, "the request is malformed");
                return Ok(());
            }
            Err(ReadFailure::Io(_)) => return Ok(()),
        }
    }
}

fn reply_rejected<S: Pipe>(stream: &mut S, timeouts: &Timeouts, text: &str) {
    let deadline = Instant::now() + timeouts.body;
    if let Some(header) = read_backtrace_header(stream, deadline) {
        let reply = crate::server::failure_bytes("", crate::server::bad_request(text.to_string()));
        let _ = write_message(stream, &header, &reply);
    }
}

fn read_backtrace_header<S: Pipe>(stream: &mut S, deadline: Instant) -> Option<Vec<u8>> {
    let mut header = Vec::new();
    for _ in 0..NNG_MAX_TTL {
        let mut word = [0u8; 4];
        stream.read_exact_deadline(&mut word, deadline).ok()?;
        header.extend_from_slice(&word);
        if u32::from_be_bytes(word) & REQUEST_ID_FLAG != 0 {
            return Some(header);
        }
    }
    None
}

fn backtrace_len(message: &[u8]) -> Option<usize> {
    for hop in 0..NNG_MAX_TTL {
        let word = message.get(hop * 4..hop * 4 + 4)?;
        if u32::from_be_bytes(word.try_into().unwrap()) & REQUEST_ID_FLAG != 0 {
            return Some(hop * 4 + 4);
        }
    }
    None
}

fn negotiate<S: Pipe>(stream: &mut S, own: u16, peer: u16, timeout: Duration) -> io::Result<()> {
    let mut header = [0, b'S', b'P', 0, 0, 0, 0, 0];
    header[4..6].copy_from_slice(&own.to_be_bytes());
    stream.write_all(&header)?;
    stream.flush()?;
    let mut received = [0u8; 8];
    stream.read_exact_deadline(&mut received, Instant::now() + timeout)?;
    let valid = received[..4] == [0, b'S', b'P', 0] && received[6..] == [0, 0];
    if !valid || u16::from_be_bytes([received[4], received[5]]) != peer {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the peer does not speak the expected SP protocol"));
    }
    Ok(())
}

enum ReadFailure {
    TooLarge(u64),
    Malformed,
    Io(io::Error),
}

fn await_message<S: Pipe>(stream: &mut S) -> io::Result<Option<u8>> {
    stream.clear_deadline()?;
    let mut first = [0u8; 1];
    match stream.read_exact(&mut first) {
        Ok(()) => Ok(Some(first[0])),
        Err(error) if matches!(error.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe) => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_message<S: Pipe>(stream: &mut S, first: u8, max_size: u64, timeouts: &Timeouts) -> Result<Vec<u8>, ReadFailure> {
    let mut head = [0u8; 9];
    head[0] = first;
    stream.read_exact_deadline(&mut head[1..], Instant::now() + timeouts.head).map_err(ReadFailure::Io)?;
    let len = u64::from_be_bytes(head[1..].try_into().unwrap());
    if head[0] != MESSAGE_TYPE {
        return Err(ReadFailure::Malformed);
    }
    if max_size > 0 && len > max_size {
        return Err(ReadFailure::TooLarge(len));
    }
    let deadline = Instant::now() + timeouts.body;
    let mut message = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let take = chunk.len().min(remaining as usize);
        stream.read_exact_deadline(&mut chunk[..take], deadline).map_err(ReadFailure::Io)?;
        message.extend_from_slice(&chunk[..take]);
        remaining -= take as u64;
    }
    Ok(message)
}

fn write_message<S: Write>(stream: &mut S, header: &[u8], body: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(9 + header.len() + body.len());
    frame.push(MESSAGE_TYPE);
    frame.extend_from_slice(&((header.len() + body.len()) as u64).to_be_bytes());
    frame.extend_from_slice(header);
    frame.extend_from_slice(body);
    stream.write_all(&frame)?;
    stream.flush()
}

pub struct RequestClient {
    stream: platform::Stream,
    next_id: u32,
    pub recv_max_size: u64,
}

impl RequestClient {
    pub fn dial(path: &Path) -> io::Result<RequestClient> {
        let mut stream = platform::dial(path)?;
        negotiate(&mut stream, NNG_PROTO_REQ0, NNG_PROTO_REP0, Timeouts::default().negotiate)?;
        Ok(RequestClient { stream, next_id: 1, recv_max_size: MAX_MESSAGE_SIZE })
    }

    pub fn request(&mut self, body: &[u8]) -> io::Result<Vec<u8>> {
        let id = self.next_id | REQUEST_ID_FLAG;
        self.next_id = (self.next_id + 1) & !REQUEST_ID_FLAG;
        write_message(&mut self.stream, &id.to_be_bytes(), body)?;
        loop {
            let Some(first) = await_message(&mut self.stream)? else { return Err(io::Error::from(io::ErrorKind::UnexpectedEof)) };
            let message = match read_message(&mut self.stream, first, self.recv_max_size, &Timeouts::default()) {
                Ok(message) => message,
                Err(ReadFailure::Io(error)) => return Err(error),
                Err(ReadFailure::TooLarge(_)) | Err(ReadFailure::Malformed) => {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "the reply is malformed or too large"))
                }
            };
            if message.len() >= 4 && message[..4] == id.to_be_bytes() {
                return Ok(message[4..].to_vec());
            }
        }
    }
}

pub fn default_socket_path() -> io::Result<PathBuf> {
    let base = if cfg!(target_os = "macos") { PathBuf::from("/tmp") } else { std::env::temp_dir() };
    let dir = base.join("kicad");
    std::fs::create_dir_all(&dir)?;
    let socket = dir.join("api.sock");
    platform::clean_stale_socket(&dir, &socket);
    if socket.exists() {
        let socket = dir.join(format!("api-{}.sock", std::process::id()));
        if socket.exists() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} already exists", socket.display())));
        }
        return Ok(socket);
    }
    Ok(socket)
}

pub fn clean_orphaned_socket(socket: &Path) {
    if let Some(dir) = socket.parent() {
        platform::clean_stale_socket(dir, socket);
    }
}

#[cfg(unix)]
mod platform {
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::Instant;

    pub type Stream = UnixStream;

    impl super::Pipe for UnixStream {
        fn clear_deadline(&mut self) -> io::Result<()> {
            self.set_read_timeout(None)
        }

        fn read_exact_deadline(&mut self, buf: &mut [u8], deadline: Instant) -> io::Result<()> {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the read deadline passed"));
            }
            self.set_read_timeout(Some(remaining))?;
            match self.read_exact(buf) {
                Ok(()) => Ok(()),
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    Err(io::Error::new(io::ErrorKind::TimedOut, "the read deadline passed"))
                }
                Err(error) => Err(error),
            }
        }
    }

    pub struct Listener(UnixListener);

    impl Listener {
        pub fn bind(path: &Path) -> io::Result<Listener> {
            UnixListener::bind(path).map(Listener)
        }

        pub fn accept(&mut self) -> io::Result<UnixStream> {
            self.0.accept().map(|(stream, _)| stream)
        }
    }

    pub fn dial(path: &Path) -> io::Result<UnixStream> {
        UnixStream::connect(path)
    }

    pub fn clean_stale_socket(dir: &Path, socket: &Path) {
        let Ok(lock) = File::options().read(true).write(true).create(true).truncate(false).open(dir.join("api.lock")) else { return };
        if lock.try_lock().is_ok() && socket.exists() {
            let _ = std::fs::remove_file(socket);
        }
        std::mem::forget(lock);
    }
}

#[cfg(windows)]
mod platform {
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use std::path::Path;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    const PIPE_PREFIX: &str = r"\\.\pipe\";
    const BUFFER_SIZE: u32 = 4096;

    pub type Stream = File;

    impl super::Pipe for File {
        fn clear_deadline(&mut self) -> io::Result<()> {
            Ok(())
        }

        fn read_exact_deadline(&mut self, buf: &mut [u8], deadline: Instant) -> io::Result<()> {
            let handle = self.as_raw_handle() as HANDLE;
            let mut filled = 0;
            while filled < buf.len() {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "the read deadline passed"));
                }
                let mut available: u32 = 0;
                if unsafe { PeekNamedPipe(handle, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut available, std::ptr::null_mut()) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                if available == 0 {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                let end = buf.len().min(filled + available as usize);
                self.read_exact(&mut buf[filled..end])?;
                filled = end;
            }
            Ok(())
        }
    }

    pub struct Listener {
        name: Vec<u16>,
        waiting: File,
    }

    impl Listener {
        pub fn bind(path: &Path) -> io::Result<Listener> {
            let name = pipe_name(path);
            let waiting = create_instance(&name, true)?;
            Ok(Listener { name, waiting })
        }

        pub fn accept(&mut self) -> io::Result<File> {
            let handle = self.waiting.as_raw_handle() as HANDLE;
            if unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) } == 0 {
                match unsafe { GetLastError() } {
                    ERROR_PIPE_CONNECTED => {}
                    ERROR_NO_DATA => {
                        self.waiting = create_instance(&self.name, false)?;
                        return Err(io::ErrorKind::ConnectionAborted.into());
                    }
                    code => return Err(io::Error::from_raw_os_error(code as i32)),
                }
            }
            let next = create_instance(&self.name, false)?;
            Ok(std::mem::replace(&mut self.waiting, next))
        }
    }

    fn pipe_name(path: &Path) -> Vec<u16> {
        let mut name: Vec<u16> = PIPE_PREFIX.encode_utf16().collect();
        name.extend(path.as_os_str().encode_wide());
        name.push(0);
        name
    }

    fn create_instance(name: &[u16], first: bool) -> io::Result<File> {
        let open_mode = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let handle = unsafe {
            CreateNamedPipeW(name.as_ptr(), open_mode, pipe_mode, PIPE_UNLIMITED_INSTANCES, BUFFER_SIZE, BUFFER_SIZE, 0, std::ptr::null())
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_handle(handle as RawHandle) })
    }

    pub fn dial(path: &Path) -> io::Result<File> {
        let mut name = std::ffi::OsString::from(PIPE_PREFIX);
        name.push(path.as_os_str());
        File::options().read(true).write(true).open(name)
    }

    pub fn clean_stale_socket(_dir: &Path, _socket: &Path) {}
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use prost::Message;

    use super::*;
    use crate::kiapi::common::{ApiResponse, ApiStatusCode};

    fn test_path(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        std::env::temp_dir().join(format!("kelvin-{name}-{}-{}.sock", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    fn serve(name: &str, callback: Box<Callback>) -> (StopHandle, PathBuf, Arc<AtomicUsize>) {
        serve_with_timeouts(name, callback, Timeouts::default())
    }

    fn serve_with_timeouts(name: &str, callback: Box<Callback>, timeouts: Timeouts) -> (StopHandle, PathBuf, Arc<AtomicUsize>) {
        let path = test_path(name);
        let mut server = RequestServer::bind(&path).expect("the socket binds");
        server.timeouts = timeouts;
        let stop = server.stop_handle();
        let closed_count = Arc::new(AtomicUsize::new(0));
        let closed_seen = Arc::clone(&closed_count);
        let closed: Box<ConnectionClosed> = Box::new(move |_| {
            closed_seen.fetch_add(1, Ordering::Relaxed);
        });
        std::thread::spawn(move || drop(server.run(callback, closed)));
        (stop, path, closed_count)
    }

    #[test]
    fn an_oversize_request_gets_an_error_response() {
        let (stop, path, _closed) = serve("oversize", Box::new(|_, bytes: &[u8]| bytes.to_vec()));
        let mut stream = platform::dial(&path).expect("the client connects");
        negotiate(&mut stream, NNG_PROTO_REQ0, NNG_PROTO_REP0, Duration::from_secs(5)).expect("the handshake");
        let oversized: u64 = MAX_MESSAGE_SIZE + 1;
        let mut frame = vec![MESSAGE_TYPE];
        frame.extend_from_slice(&oversized.to_be_bytes());
        frame.extend_from_slice(&(REQUEST_ID_FLAG | 1).to_be_bytes());
        frame.extend_from_slice(&vec![0u8; 64]);
        stream.write_all(&frame).expect("the head is written");
        stream.flush().expect("the head flushes");
        let mut head = [0u8; 9];
        stream.read_exact(&mut head).expect("an error response arrives instead of a silent disconnect");
        let len = u64::from_be_bytes(head[1..].try_into().unwrap()) as usize;
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).expect("the error response body arrives");
        let response = ApiResponse::decode(&body[4..]).expect("the response decodes");
        let status = response.status.expect("a status");
        assert_eq!(status.status, ApiStatusCode::AsBadRequest as i32);
        assert!(status.error_message.contains("the limit is"), "{}", status.error_message);
        stop.stop();
        drop(std::fs::remove_file(&path));
    }

    #[test]
    fn a_slow_answer_does_not_block_another_client() {
        let (entered_send, entered) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let released = std::sync::Mutex::new(released);
        let (stop, path, _closed) = serve(
            "slow-answer",
            Box::new(move |_, bytes: &[u8]| {
                if bytes == b"A" {
                    entered_send.send(()).expect("the test waits");
                    if released.lock().expect("the lock is free").recv_timeout(Duration::from_secs(5)).is_err() {
                        return b"never released".to_vec();
                    }
                }
                bytes.to_vec()
            }),
        );
        let slow_path = path.clone();
        let slow = std::thread::spawn(move || {
            let mut client = RequestClient::dial(&slow_path).expect("the slow client connects");
            client.request(b"A").expect("the slow client is answered")
        });
        entered.recv_timeout(Duration::from_secs(5)).expect("the server is answering the slow client");
        let mut fast = RequestClient::dial(&path).expect("the fast client connects");
        assert_eq!(fast.request(b"B").expect("the fast client is answered"), b"B");
        release.send(()).expect("the slow answer still waits");
        assert_eq!(slow.join().expect("the slow client ends"), b"A".to_vec());
        stop.stop();
        drop(std::fs::remove_file(&path));
    }

    #[test]
    fn a_body_larger_than_the_pipe_buffer_sent_in_pieces_arrives_whole() {
        let timeouts = Timeouts { body: Duration::from_secs(5), ..Timeouts::default() };
        let (stop, path, _closed) = serve_with_timeouts("pieces", Box::new(|_, bytes: &[u8]| (bytes.len() as u64).to_le_bytes().to_vec()), timeouts);
        let mut stream = platform::dial(&path).expect("the client connects");
        negotiate(&mut stream, NNG_PROTO_REQ0, NNG_PROTO_REP0, Duration::from_secs(5)).expect("the handshake");
        let body = vec![7u8; 24 * 1024];
        let mut frame = vec![MESSAGE_TYPE];
        frame.extend_from_slice(&(4 + body.len() as u64).to_be_bytes());
        frame.extend_from_slice(&(REQUEST_ID_FLAG | 1).to_be_bytes());
        frame.extend_from_slice(&body);
        for piece in frame.chunks(1000) {
            stream.write_all(piece).expect("the server takes the piece");
            stream.flush().expect("the piece flushes");
        }
        let mut head = [0u8; 9];
        stream.read_exact(&mut head).expect("a reply arrives");
        let mut reply = vec![0u8; u64::from_be_bytes(head[1..].try_into().unwrap()) as usize];
        stream.read_exact(&mut reply).expect("the reply body arrives");
        assert_eq!(reply[4..], (24 * 1024u64).to_le_bytes());
        stop.stop();
        drop(std::fs::remove_file(&path));
    }

    fn serve_until_idle(name: &str, limit: Duration, callback: Box<Callback>) -> (PathBuf, std::sync::mpsc::Receiver<io::Result<()>>) {
        let path = test_path(name);
        let mut server = RequestServer::bind(&path).expect("the socket binds");
        server.exit_when_idle(limit);
        let (ended_send, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || ended_send.send(server.run(callback, Box::new(|_| {}))));
        (path, ended)
    }

    #[test]
    fn an_idle_server_stops_and_removes_its_socket_although_a_client_stays_connected() {
        let (path, ended) = serve_until_idle("idle", Duration::from_millis(600), Box::new(|_, bytes: &[u8]| bytes.to_vec()));
        let mut client = RequestClient::dial(&path).expect("the client connects");
        assert_eq!(client.request(b"ping").expect("the client is served"), b"ping");
        ended.recv_timeout(Duration::from_secs(5)).expect("the server stops").expect("without an error");
        assert!(client.request(b"late").is_err(), "a stopped server must not answer");
        assert!(RequestClient::dial(&path).is_err());
        #[cfg(unix)]
        assert!(!path.exists(), "the socket file stays behind");
    }

    #[test]
    fn requests_closer_together_than_the_idle_limit_keep_the_server_up() {
        let (path, ended) = serve_until_idle("busy-client", Duration::from_millis(600), Box::new(|_, bytes: &[u8]| bytes.to_vec()));
        let mut client = RequestClient::dial(&path).expect("the client connects");
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(1500) {
            assert_eq!(client.request(b"ping").expect("the server is still up"), b"ping");
            std::thread::sleep(Duration::from_millis(50));
        }
        ended.recv_timeout(Duration::from_secs(5)).expect("the server stops once the requests end").expect("without an error");
    }

    #[test]
    fn a_request_longer_than_the_idle_limit_is_answered_before_the_server_stops() {
        let (path, ended) = serve_until_idle(
            "long-request",
            Duration::from_millis(900),
            Box::new(|_, bytes: &[u8]| {
                std::thread::sleep(Duration::from_millis(990));
                bytes.to_vec()
            }),
        );
        let mut client = RequestClient::dial(&path).expect("the client connects");
        let started = Instant::now();
        assert_eq!(client.request(b"slow").expect("the long request is answered"), b"slow");
        assert!(ended.try_recv().is_err(), "the server stopped while it answered");
        ended.recv_timeout(Duration::from_secs(5)).expect("the server stops afterwards").expect("without an error");
        assert!(started.elapsed() >= Duration::from_millis(1890), "the idle time counts from the reply");
    }

    #[test]
    fn a_half_sent_head_ends_the_connection() {
        let timeouts = Timeouts { head: Duration::from_millis(200), ..Timeouts::default() };
        let (stop, path, closed) = serve_with_timeouts("half-sent", Box::new(|_, bytes: &[u8]| bytes.to_vec()), timeouts);
        let mut stream = platform::dial(&path).expect("the client connects");
        negotiate(&mut stream, NNG_PROTO_REQ0, NNG_PROTO_REP0, Duration::from_secs(5)).expect("the handshake");
        stream.write_all(&[MESSAGE_TYPE, 0, 0, 0]).expect("the half head is written");
        stream.flush().expect("the half head flushes");
        let started = Instant::now();
        while closed.load(Ordering::Relaxed) == 0 && started.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(closed.load(Ordering::Relaxed), 1, "the server ended the half-sent connection");
        drop(stream);
        let mut client = RequestClient::dial(&path).expect("a fresh client connects");
        assert_eq!(client.request(b"ping").expect("the fresh client is served"), b"ping");
        stop.stop();
        drop(std::fs::remove_file(&path));
    }
}
