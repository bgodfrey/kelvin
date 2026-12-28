use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kelvin_ax::access::Level;
use kelvin_ax::attach::{DEFAULT_PORT, MAX_LINE_BYTES, TOKEN_VAR, token_file};
use rune::Waker;
use serde_json::{Value, json};

use super::owner::{Answer, End, Owner, Owners, Said};

pub const PORT_VAR: &str = "KELVIN_ATTACH_PORT";
const MAX_CONNECTIONS: usize = 16;
const MAX_UNAUTHENTICATED: usize = 8;
const OUTDATED: &str = "this MCP client is older than the Kelvin app: it sent no attach token. Use the kelvin binary that ships with this app";
const HANDSHAKE_TIME: Duration = Duration::from_secs(5);
const WINDOW_TIME: Duration = Duration::from_secs(10);
const BUSY: &str = "a call is already waiting; cancel it first";
const HELLO_FIELDS: [&str; 4] = ["hello", "token", "run", "level"];
const CALL_FIELDS: [&str; 2] = ["tool", "args"];
const CANCEL_FIELD: &str = "cancel";

pub struct Asked {
    pub session: u64,
    pub tool: String,
    pub args: Value,
    pub reply: Answer,
}

pub enum Event {
    Connected { session: u64, name: String, run: Option<String> },
    Call(Asked),
    Disconnected { session: u64 },
    Window { chat: String, args: Value, reply: Sender<Said> },
}

impl Event {
    pub(crate) fn session(&self) -> u64 {
        match self {
            Event::Connected { session, .. } | Event::Call(Asked { session, .. }) | Event::Disconnected { session } => *session,
            Event::Window { .. } => 0,
        }
    }
}

pub(crate) struct Seat {
    owners: Arc<Owners>,
    owner: Arc<Owner>,
    send: Sender<Event>,
    waker: Waker,
}

impl Seat {
    pub(crate) fn take(owners: &Arc<Owners>, send: &Sender<Event>, waker: &Waker, session: u64, (name, run, level): (String, Option<String>, Option<Level>)) -> Result<Seat, End> {
        let owner = owners.join(session, run.clone(), level)?;
        let seat = Seat { owners: owners.clone(), owner, send: send.clone(), waker: waker.clone() };
        seat.post(Event::Connected { session, name, run });
        Ok(seat)
    }

    fn post(&self, event: Event) {
        if self.send.send(event).is_ok() {
            (self.waker)();
        }
    }

    pub(crate) fn call(&self, tool: &str, args: Value) -> Result<Receiver<Said>, End> {
        let ending = self.owner.begin()?;
        let (to, answer) = channel();
        self.post(Event::Call(Asked { session: self.owner.session, tool: tool.to_owned(), args, reply: Answer::of(to, ending) }));
        Ok(answer)
    }

    fn news(&self) -> Option<String> {
        self.owner.news()
    }

    pub(crate) fn cancel(&self) {
        self.owner.end(End::Cancelled);
        (self.waker)();
    }
}

#[cfg(test)]
impl super::Agents {
    pub(crate) fn door(&mut self) -> impl Fn(u64, Option<Level>) -> Seat + use<> {
        let (send, events) = channel();
        self.events = Some(events);
        let owners = self.owners.clone();
        move |session, level| Seat::take(&owners, &send, &(Arc::new(|| {}) as Waker), session, ("Probe".into(), None, level)).unwrap_or_else(|why| panic!("{why:?}"))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.owners.leave(&self.owner);
        self.post(Event::Disconnected { session: self.owner.session });
    }
}

pub struct Token {
    text: String,
    file: Option<PathBuf>,
    port: u16,
    closed: Arc<AtomicBool>,
}

impl Token {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn lifetime(&self) -> std::sync::Weak<AtomicBool> {
        Arc::downgrade(&self.closed)
    }

    pub fn remove(&self) {
        if let Some(file) = &self.file
            && std::fs::read_to_string(file).is_ok_and(|written| written == self.text)
        {
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        self.remove();
        self.closed.store(true, Ordering::Release);
        let address = ([127, 0, 0, 1], self.port).into();
        let _ = TcpStream::connect_timeout(&address, Duration::from_millis(100));
    }
}

pub struct Listening {
    pub port: u16,
    pub token: Arc<Token>,
    pub(crate) owners: Arc<Owners>,
    pub events: Receiver<Event>,
}

pub fn port() -> u16 {
    std::env::var(PORT_VAR).ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT)
}

fn new_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn save(file: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temp = file.with_extension(format!("token-{}", std::process::id()));
    let _ = std::fs::remove_file(&temp);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&temp)?.write_all(text.as_bytes())?;
    std::fs::rename(&temp, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Option<Slot> {
        (open.load(Ordering::SeqCst) < MAX_CONNECTIONS).then(|| {
            open.fetch_add(1, Ordering::SeqCst);
            Slot(open.clone())
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Default)]
struct Waiting(Arc<Mutex<VecDeque<(u64, TcpStream)>>>);

impl Waiting {
    fn add(&self, session: u64, stream: TcpStream) {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.push_back((session, stream));
        if waiting.len() > MAX_UNAUTHENTICATED
            && let Some((_, oldest)) = waiting.pop_front()
        {
            let _ = oldest.shutdown(Shutdown::Both);
        }
    }

    fn leave(&self, session: u64) -> bool {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found = waiting.iter().position(|(waits, _)| *waits == session);
        found.and_then(|at| waiting.remove(at)).is_some()
    }
}

pub fn listen(port: u16, folder: Option<&Path>, waker: Waker) -> io::Result<Listening> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    let text = match std::env::var(TOKEN_VAR).ok().filter(|token| rune::is_headless() && !token.is_empty()) {
        Some(given) => given,
        None => new_token()?,
    };
    let file = folder.map(|folder| token_file(folder, port)).filter(|file| match save(file, &text) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("kelvin: `kelvin mcp --attach` cannot attach, the token file {} was not written: {error}", file.display());
            false
        }
    });
    let closed = Arc::new(AtomicBool::new(false));
    let stopping = closed.clone();
    let expected: Arc<str> = text.as_str().into();
    let (send, events) = channel();
    let token = Token { text, file, port, closed };
    let owners = Arc::<Owners>::default();
    let doors = owners.clone();
    std::thread::Builder::new().name("kelvin-attach".into()).spawn(move || {
        let open = Arc::new(AtomicUsize::new(0));
        let waiting = Waiting::default();
        let mut connections = Vec::<std::sync::Weak<TcpStream>>::new();
        for (n, incoming) in listener.incoming().enumerate() {
            if stopping.load(Ordering::Acquire) {
                break;
            }
            let Ok(stream) = incoming else { continue };
            let Ok(active) = stream.try_clone().map(Arc::new) else { continue };
            connections.retain(|socket| socket.strong_count() > 0);
            connections.push(Arc::downgrade(&active));
            let session = n as u64 + 1;
            let Ok(held) = stream.try_clone() else { continue };
            waiting.add(session, held);
            let (send, waker, expected, open, waiting, owners) = (send.clone(), waker.clone(), expected.clone(), open.clone(), waiting.clone(), doors.clone());
            if let Err(error) = std::thread::Builder::new().name("kelvin-agent".into()).spawn(move || {
                serve(session, stream, &expected, (&waiting, &open), (&send, &owners), &waker);
                drop(active);
                waiting.leave(session);
            }) {
                eprintln!("kelvin: `kelvin mcp --attach` cannot serve a connection, its thread did not start: {error}");
            }
        }
        for socket in connections.into_iter().filter_map(|weak| weak.upgrade()) {
            let _ = socket.shutdown(Shutdown::Both);
        }
        drop(listener);
        drop(stopping);
        waker();
    })?;
    let token = Arc::new(token);
    Ok(Listening { port, token, owners, events })
}

fn read_line(reader: &mut BufReader<TcpStream>, until: Option<Instant>) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        if let Some(until) = until {
            let left = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())?;
            reader.get_ref().set_read_timeout(Some(left)).ok()?;
        }
        let chunk = match reader.fill_buf() {
            Ok(chunk) if !chunk.is_empty() => chunk,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            _ => return None,
        };
        let end = chunk.iter().position(|&byte| byte == b'\n');
        let taken = end.unwrap_or(chunk.len());
        if line.len() + taken > MAX_LINE_BYTES {
            return None;
        }
        line.extend_from_slice(&chunk[..taken]);
        reader.consume(end.map_or(taken, |at| at + 1));
        if end.is_some() {
            return Some(line);
        }
    }
}

fn same(given: &[u8], expected: &[u8]) -> bool {
    given.len() == expected.len() && given.iter().zip(expected).fold(0, |differences, (a, b)| differences | (a ^ b)) == 0
}

enum Greeting {
    Window(String),
    Joined(String, Option<String>, Option<Level>),
    Outdated,
    Refused,
}

fn greeting(line: &[u8], expected: &str) -> Greeting {
    let Ok(hello) = serde_json::from_slice::<Value>(line) else { return Greeting::Refused };
    let [name, token, run, level] = HELLO_FIELDS.map(|field| hello.get(field));
    let name = name.and_then(Value::as_str);
    let chat = hello.get("chat").and_then(Value::as_str);
    match (token, name) {
        (Some(Value::String(token)), _) if chat.is_some() && same(token.as_bytes(), expected.as_bytes()) => Greeting::Window(chat.unwrap_or_default().to_owned()),
        (Some(Value::String(token)), Some(name)) if same(token.as_bytes(), expected.as_bytes()) => match level.and_then(Value::as_str).map(Level::parse).transpose() {
            Ok(level) => Greeting::Joined(name.to_owned(), run.and_then(Value::as_str).map(str::to_owned), level),
            Err(_) => Greeting::Refused,
        },
        (None, Some(_)) => Greeting::Outdated,
        _ => Greeting::Refused,
    }
}

fn send_line(writer: &mut TcpStream, line: &Value) -> io::Result<()> {
    writer.write_all(format!("{line}\n").as_bytes())
}

fn turn_away(writer: &mut TcpStream, reader: &mut BufReader<TcpStream>) {
    if send_line(writer, &json!({ "error": OUTDATED })).and_then(|()| writer.shutdown(Shutdown::Write)).is_ok() && reader.get_ref().set_read_timeout(None).is_ok() {
        let _ = io::copy(reader, &mut io::sink());
    }
}

fn is_cancel(message: &Value) -> bool {
    message.get(CANCEL_FIELD) == Some(&Value::Bool(true))
}

fn window(chat: String, reader: &mut BufReader<TcpStream>, writer: &mut TcpStream, send: &Sender<Event>, waker: &Waker) {
    let Some(args) = read_line(reader, Some(Instant::now() + HANDSHAKE_TIME)).and_then(|line| serde_json::from_slice(&line).ok()) else { return };
    let (reply, answer) = channel();
    if send.send(Event::Window { chat, args, reply }).is_err() {
        return;
    }
    waker();
    let said = match answer.recv_timeout(WINDOW_TIME) {
        Ok(Ok(value)) => json!({ "ok": value }),
        Ok(Err(why)) => json!({ "error": why }),
        Err(_) => json!({ "error": "the window did not answer; go on without it" }),
    };
    if let Err(error) = send_line(writer, &said) {
        eprintln!("kelvin: a bot did not get the window's answer: {error}");
    }
}

enum Poll {
    Line(Vec<u8>),
    Waiting,
    Closed,
}

fn poll_line(reader: &mut BufReader<TcpStream>, partial: &mut Vec<u8>, timeout: Option<Duration>) -> Poll {
    loop {
        if reader.get_ref().set_read_timeout(timeout).is_err() {
            return Poll::Closed;
        }
        let chunk = match reader.fill_buf() {
            Ok(chunk) => chunk,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) if timeout.is_some() && matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Poll::Waiting,
            Err(_) => return Poll::Closed,
        };
        if chunk.is_empty() {
            return Poll::Closed;
        }
        if let Some(end) = chunk.iter().position(|&byte| byte == b'\n') {
            if partial.len() + end > MAX_LINE_BYTES {
                return Poll::Closed;
            }
            partial.extend_from_slice(&chunk[..end]);
            reader.consume(end + 1);
            return Poll::Line(std::mem::take(partial));
        }
        if partial.len() + chunk.len() > MAX_LINE_BYTES {
            return Poll::Closed;
        }
        let taken = chunk.len();
        partial.extend_from_slice(chunk);
        reader.consume(taken);
        return Poll::Waiting;
    }
}

fn next_line(reader: &mut BufReader<TcpStream>, partial: &mut Vec<u8>) -> Option<Vec<u8>> {
    loop {
        match poll_line(reader, partial, None) {
            Poll::Line(line) => return Some(line),
            Poll::Waiting => continue,
            Poll::Closed => return None,
        }
    }
}

fn serve(session: u64, stream: TcpStream, expected: &str, (waiting, open): (&Waiting, &Arc<AtomicUsize>), (send, owners): (&Sender<Event>, &Arc<Owners>), waker: &Waker) {
    let _ = stream.set_nodelay(true);
    let Ok(mut writer) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    let Some(line) = read_line(&mut reader, Some(Instant::now() + HANDSHAKE_TIME)) else { return };
    let hello = match greeting(&line, expected) {
        Greeting::Window(chat) => {
            if waiting.leave(session) {
                window(chat, &mut reader, &mut writer, send, waker);
            }
            return;
        }
        Greeting::Joined(name, run, level) => (name, run, level),
        Greeting::Outdated => return turn_away(&mut writer, &mut reader),
        Greeting::Refused => return,
    };
    if !waiting.leave(session) {
        return;
    }
    let Some(_slot) = Slot::take(open) else { return };
    if reader.get_ref().set_read_timeout(None).is_err() {
        return;
    }
    let mut say = |line: Value| send_line(&mut writer, &line).is_ok();
    let seat = match Seat::take(owners, send, waker, session, hello) {
        Ok(seat) => seat,
        Err(why) => {
            say(json!({ "error": why.words() }));
            return;
        }
    };
    let mut partial: Vec<u8> = Vec::new();
    while let Some(line) = next_line(&mut reader, &mut partial) {
        let Some(message) = serde_json::from_slice::<Value>(&line).ok() else { return };
        if is_cancel(&message) {
            seat.cancel();
            continue;
        }
        let [tool, args] = CALL_FIELDS.map(|field| &message[field]);
        let mut response = match seat.call(tool.as_str().unwrap_or_default(), args.clone()) {
            Err(why) => json!({ "error": why.words() }),
            Ok(answer) => loop {
                match answer.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(value)) => break json!({ "ok": value }),
                    Ok(Err(message)) => break json!({ "error": message }),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break json!({ "error": "the app closed" }),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => match poll_line(&mut reader, &mut partial, Some(Duration::from_millis(20))) {
                        Poll::Waiting => {}
                        Poll::Closed => return,
                        Poll::Line(line) if serde_json::from_slice::<Value>(&line).is_ok_and(|message| is_cancel(&message)) => seat.cancel(),
                        Poll::Line(_) => {
                            if !say(json!({ "error": BUSY })) {
                                return;
                            }
                        }
                    },
                }
            },
        };
        if let Some(news) = seat.news() {
            response["note"] = json!(news);
        }
        if !say(response) {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
