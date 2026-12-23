// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_embed.cpp and
// kicad/kicad.cpp (--embedded, --parent-window, --toplevel-window, --api-socket, --parent-pid, --theme).

mod agents;
mod checks;
mod coedit;
mod holds;
mod commands;
mod comment;
mod keys;
mod library;
mod markers;
mod plan;
mod reload;
mod selection;
mod x11;

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use kelvin_api::embed::{Command, Embed, Routed};
use kelvin_api::kiapi::backplane::embed::{FrameKind, ThemeMode};
use kelvin_api::nng::{Callback, RequestServer, clean_orphaned_socket};
use kelvin_api::server::busy_response;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use rune::Waker;

pub use agents::{marks as agents_marks, panel as agents_panel};
pub use commands::{dress, drawn, poll, reload};
pub use comment::{COMMENT, ask_the_host, key as comment_key, with_comment};
pub use holds::{both_versions, collision_bar, holds};
pub use markers::{clicked, rings};
use keys::{Chord, DEFAULT_RESERVED};
use x11::Windows;

use crate::shell::{State, View};

const PARENT_POLL: Duration = Duration::from_millis(500);
const COMMAND_WAIT: Duration = Duration::from_secs(30);
const GERBERS_WAIT: Duration = Duration::from_secs(58);

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    parent: u32,
    toplevel: u32,
    socket: PathBuf,
    parent_pid: Option<u32>,
    theme: ThemeMode,
}

struct Asked {
    command: Command,
    reply: Sender<Vec<u8>>,
}

struct Session {
    link: Embed,
    token: String,
    socket: PathBuf,
    windows: Arc<Windows>,
    asked: Mutex<VecDeque<Asked>>,
    shown: Mutex<VecDeque<FrameKind>>,
    waker: OnceLock<Waker>,
    markers: Mutex<markers::Sets>,
    agents: Mutex<agents::Agents>,
    main: Mutex<commands::Main>,
}

static SESSION: OnceLock<Session> = OnceLock::new();
static ARGUMENTS: OnceLock<Vec<String>> = OnceLock::new();

impl Session {
    fn wake(&self) {
        if let Some(waker) = self.waker.get() {
            waker();
        }
    }
}

fn dialog_open(s: &State) -> bool {
    let form = s.palette.form.as_ref().is_some_and(|form| form.dialog.is_none_or(|dialog| !dialog.modeless));
    form || crate::shell::dialog_open(s) || s.confirm.is_open()
}

fn flipped(s: &State, view: View) -> bool {
    view == View::Board && s.appearance.flipped
}

fn on_side(s: &State, view: View, at: V2) -> V2 {
    if flipped(s, view) { V2::new(-at.x, at.y) } else { at }
}

fn window_id(text: &str) -> Option<u32> {
    text.strip_prefix("0x").map_or_else(|| text.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())
}

fn split(arguments: Vec<String>) -> Result<(Option<Options>, Vec<String>), String> {
    if !arguments.iter().any(|argument| argument == "--embedded") {
        return Ok((None, arguments));
    }
    let (mut options, mut rest) = (Options::default(), Vec::new());
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{argument} needs a value"));
        let bad = |value: &str| format!("{argument}: '{value}' is not a number");
        match argument.as_str() {
            "--embedded" => {}
            "--parent-window" => options.parent = value().and_then(|id| window_id(&id).ok_or_else(|| bad(&id)))?,
            "--toplevel-window" => options.toplevel = value().and_then(|id| window_id(&id).ok_or_else(|| bad(&id)))?,
            "--api-socket" => options.socket = value()?.into(),
            "--parent-pid" => options.parent_pid = Some(value().and_then(|pid| pid.parse().map_err(|_| bad(&pid)))?),
            "--theme" => {
                options.theme = match value()?.as_str() {
                    "light" => ThemeMode::TmLight,
                    "dark" => ThemeMode::TmDark,
                    other => return Err(format!("--theme: '{other}' is not light or dark")),
                }
            }
            _ => rest.push(argument),
        }
    }
    if options.socket.as_os_str().is_empty() {
        return Err("--embedded needs --api-socket".to_owned());
    }
    if options.toplevel == 0 {
        options.toplevel = options.parent;
    }
    Ok((Some(options), rest))
}

fn fail(message: &str) -> ! {
    eprintln!("kicad: {message}");
    std::process::exit(1)
}

pub fn arguments() -> Vec<String> {
    ARGUMENTS.get().cloned().unwrap_or_else(|| std::env::args().collect())
}

pub fn on() -> bool {
    SESSION.get().is_some()
}

pub fn token() -> String {
    SESSION.get().map_or_else(|| Kiid::random().to_string(), |session| session.token.clone())
}

pub fn socket() -> Option<PathBuf> {
    SESSION.get().map(|session| session.socket.clone())
}

pub fn start() {
    let (options, rest) = split(std::env::args().collect()).unwrap_or_else(|error| fail(&error));
    let Some(options) = options else { return };
    rune::tooling::Args::parse_from(rest.iter().skip(1).cloned().collect());
    let _ = ARGUMENTS.set(rest);
    if let Some(pid) = options.parent_pid {
        std::thread::spawn(move || {
            while Path::new(&format!("/proc/{pid}")).exists() {
                std::thread::sleep(PARENT_POLL);
            }
            std::process::exit(0);
        });
    }
    let chords: Vec<Chord> = DEFAULT_RESERVED.iter().filter_map(|chord| Chord::parse(chord)).collect();
    let names = chords.iter().map(|chord| chord.name.clone()).collect();
    let windows = Windows::create(options.parent, options.toplevel, chords).unwrap_or_else(|error| fail(&format!("cannot embed: {error}")));
    let mut events = options.socket.clone().into_os_string();
    events.push(".events");
    let events = PathBuf::from(events);
    clean_orphaned_socket(&options.socket);
    clean_orphaned_socket(&events);
    let server = RequestServer::bind(&events).unwrap_or_else(|error| fail(&format!("cannot serve the API at {}: {error}", events.display())));
    let token = Kiid::random().to_string();
    let link = Embed::new(token.clone(), server.socket_url());
    link.set_host(windows.host());
    link.set_reserved_keys(names);
    rune::set_parent_window(windows.first_home());
    let session = Session {
        link,
        token,
        socket: options.socket,
        windows: Arc::new(windows),
        asked: Mutex::default(),
        shown: Mutex::default(),
        waker: OnceLock::new(),
        markers: Mutex::default(),
        agents: Mutex::default(),
        main: Mutex::new(commands::Main::starting_in(options.theme)),
    };
    if SESSION.set(session).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let answer = |_, bytes: &[u8]| match SESSION.get().map(|session| session.link.route(bytes, true)) {
            Some(Routed::Answer(reply)) => reply,
            _ => Vec::new(),
        };
        drop(server.run(Box::new(answer), Box::new(|_| {})));
    });
    std::thread::spawn(|| {
        let Some(session) = SESSION.get() else { return };
        let error = Arc::clone(&session.windows).run(&session.link, &|kind| {
            session.shown.lock().unwrap_or_else(PoisonError::into_inner).push_back(kind);
            session.wake();
        });
        fail(&error.to_string());
    });
}

pub fn serving(url: &str) {
    if let Some(session) = SESSION.get() {
        let mut out = std::io::stdout().lock();
        let lines = format!("KiCad embed events at {}\nKiCad API server listening at {url}\n", session.link.events_url());
        if let Err(error) = out.write_all(lines.as_bytes()).and_then(|()| out.flush()) {
            eprintln!("kelvin embed: cannot print the sockets: {error}");
        }
    }
}

pub fn not_serving(error: &std::io::Error) {
    if let Some(session) = SESSION.get() {
        fail(&format!("cannot serve the API at {}: {error}", session.socket.display()));
    }
}

pub fn wakes(waker: Option<&Waker>) -> bool {
    let Some(session) = SESSION.get() else { return false };
    if let Some(waker) = waker {
        let _ = session.waker.set(Arc::clone(waker));
    }
    true
}

pub fn answer_first(api: Box<Callback>) -> Box<Callback> {
    let Some(session) = SESSION.get() else { return api };
    Box::new(move |connection, bytes| match session.link.route(bytes, false) {
        Routed::Answer(reply) => reply,
        Routed::Api => api(connection, bytes),
        Routed::Command(command) => {
            let wait = if matches!(*command, Command::OpenGerbers(_)) { GERBERS_WAIT } else { COMMAND_WAIT };
            let (reply, answer) = channel();
            session.asked.lock().unwrap_or_else(PoisonError::into_inner).push_back(Asked { command: *command, reply });
            session.wake();
            answer.recv_timeout(wait).unwrap_or_else(|_| busy_response(&session.token, wait))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hub_s_command_line_leaves_only_the_project_to_the_app() {
        let line = "kicad --embedded --parent-window 0x1c0000a --toplevel-window 77 --api-socket /run/k.sock --parent-pid 12 --theme dark /p/b.kicad_pro";
        let (options, rest) = split(line.split(' ').map(str::to_owned).collect()).unwrap();
        assert_eq!(options, Some(Options { parent: 0x1c0_000a, toplevel: 77, socket: "/run/k.sock".into(), parent_pid: Some(12), theme: ThemeMode::TmDark }));
        assert_eq!(rest, ["kicad", "/p/b.kicad_pro"]);
        assert!(split(vec!["kicad".into(), "--embedded".into(), "--parent-window".into(), "x".into()]).is_err());
    }
}
