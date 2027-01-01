// Port of KiCad 10.0.8 KICAD_API_SERVER::Start of common/api/api_server.cpp, as `kelvin api serve`: the API server of
// one open project, without the GUI that hosts it in KiCad.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kelvin_api::nng::{clean_orphaned_socket, default_socket_path, Callback, ConnectionClosed, RequestServer};
use kelvin_api::server::ApiServer;
use kelvin_engine::backplane;
use kelvin_engine::core::Engine;

use super::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_UNKNOWN, EXIT_OK};

pub const USAGE: &str = "usage: kelvin api serve <file.kicad_pro|.kicad_pcb|.kicad_sch> [--socket <path>] [--keep-nets] [--exit-after-idle <seconds> | --exit-on-eof]
                 [--lock-held-by-parent]

Serves the KiCad IPC API for one project. It runs until stopped. Save changes before stopping the server.
Once it listens, stdout gets three lines: KICAD_API_SOCKET=, KICAD_API_TOKEN= and KELVIN_API_READY=1.
  --exit-on-eof                stop and release the project lock when the parent closes stdin
  --lock-held-by-parent        take no project lock: the parent holds it through another server of the same project
  --exit-after-idle <seconds>  stop after 1 to 86400 seconds with no request and no new connection, also when a
                               client is still connected; changes that no client saved are lost";

const MAX_IDLE_SECONDS: u64 = 86_400;

fn usage_error(reason: &str) -> i32 {
    eprintln!("kelvin api serve: {reason}\n{USAGE}");
    ERR_ARGS
}

fn bind_hint(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied => {
            "; another server may hold this socket, or a killed one left its file: pass a different --socket, or delete the file when no server uses it"
        }
        io::ErrorKind::NotFound => "; the folder of the socket does not exist",
        _ => "",
    }
}

pub fn run(args: &[String]) -> i32 {
    let mut file: Option<PathBuf> = None;
    let mut socket: Option<PathBuf> = None;
    let mut keep_nets = false;
    let mut exit_on_eof = false;
    let mut lock_held_by_parent = false;
    let mut idle: Option<u64> = None;
    let mut rest = args.iter();
    match rest.next().map(String::as_str) {
        Some("serve") => {}
        Some("describe") if backplane::compatible() => {
            println!("{}", kelvin_api::backplane::description());
            return EXIT_OK;
        }
        _ => return usage_error("the only subcommand is serve"),
    }
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--socket" => match rest.next() {
                Some(path) => socket = Some(PathBuf::from(path)),
                None => return usage_error("--socket needs a path"),
            },
            "--keep-nets" => keep_nets = true,
            "--exit-on-eof" => exit_on_eof = true,
            "--lock-held-by-parent" => lock_held_by_parent = true,
            "--exit-after-idle" => match rest.next().and_then(|seconds| seconds.parse::<u64>().ok()) {
                Some(seconds @ 1..=MAX_IDLE_SECONDS) => idle = Some(seconds),
                _ => return usage_error("--exit-after-idle needs a whole number of seconds from 1 to 86400"),
            },
            path if file.is_none() && !path.starts_with("--") => file = Some(PathBuf::from(path)),
            other => return usage_error(&format!("unexpected argument {other}")),
        }
    }
    if exit_on_eof && idle.is_some() {
        return usage_error("choose either --exit-on-eof or --exit-after-idle");
    }
    let Some(file) = file else {
        return usage_error("no project, board or schematic file was given");
    };
    let for_backplane = backplane::compatible();
    let waits_for_open_document = for_backplane && !keep_nets;
    let _claim = match (!lock_held_by_parent && !waits_for_open_document).then(|| crate::claim::take(&file)).transpose() {
        Ok(claim) => claim,
        Err(error) => {
            eprintln!("{error}");
            return ERR_INVALID_INPUT_FILE;
        }
    };
    let opened = match for_backplane {
        true if waits_for_open_document => Ok(Engine::empty()),
        true => kelvin_api::backplane::open_project(&file).map_err(|status| status.error_message),
        false => Engine::open(&file).map_err(|error| error.to_string()),
    };
    let mut engine = match opened {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!("kelvin api serve: cannot open {}: {error}", file.display());
            return ERR_INVALID_INPUT_FILE;
        }
    };
    if engine.design().board.is_none() && engine.design().schematic.is_some() {
        eprintln!("kelvin api serve: no board is open. For schematic reads and edits use kelvin mcp. The board API needs a .kicad_pcb or its project.");
    }
    engine.set_keep_nets_on_commit(keep_nets);
    for error in engine.load_errors().into_iter().chain(engine.unread_notices()) {
        eprintln!("{error}");
    }
    let socket = match socket.map_or_else(default_socket_path, Ok) {
        Ok(socket) => socket,
        Err(error) => {
            eprintln!("kelvin api serve: cannot choose a socket path: {error}");
            return ERR_UNKNOWN;
        }
    };
    if for_backplane {
        clean_orphaned_socket(&socket);
    }
    let mut server = match RequestServer::bind(&socket) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("kelvin api serve: cannot listen on {}: {error}{}", socket.display(), bind_hint(&error));
            return ERR_UNKNOWN;
        }
    };
    if let Some(seconds) = idle {
        server.exit_when_idle(Duration::from_secs(seconds));
    }
    if exit_on_eof {
        let stop = server.stop_handle();
        std::thread::spawn(move || {
            if let Err(error) = io::copy(&mut io::stdin().lock(), &mut io::sink()) {
                eprintln!("kelvin api serve: cannot read stdin: {error}");
            }
            stop.stop();
        });
    }
    let mut server_api = ApiServer::new(engine);
    server_api.set_save_gate(super::gate::ipc);
    let api = Arc::new(Mutex::new(server_api));
    let ready = format!(
        "KICAD_API_SOCKET={}\nKICAD_API_TOKEN={}\nKELVIN_API_READY=1\n",
        server.socket_url(),
        api.lock().unwrap_or_else(PoisonError::into_inner).token()
    );
    let mut stdout = io::stdout().lock();
    if let Err(error) = stdout.write_all(ready.as_bytes()).and_then(|()| stdout.flush()) {
        eprintln!("kelvin api serve: cannot print the socket and token: {error}");
        return ERR_UNKNOWN;
    }
    drop(stdout);
    let stopped_api = Arc::clone(&api);
    let callback_api = Arc::clone(&api);
    let stop = server.stop_handle();
    let callback: Box<Callback> = Box::new(move |connection, bytes| {
        let mut api = callback_api.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let reply = api.handle(connection, bytes);
        if api.shutdown_requested() {
            stop.stop_after_answers();
        }
        reply
    });
    let closed_api = Arc::clone(&api);
    let closed: Box<ConnectionClosed> = Box::new(move |connection| {
        closed_api.lock().unwrap_or_else(std::sync::PoisonError::into_inner).connection_closed(connection);
    });
    match server.run(callback, closed) {
        Ok(()) => {
            if let Some(seconds) = idle {
                eprintln!("kelvin api serve: stopped after {seconds} s with no request");
            }
            let api = stopped_api.lock().unwrap_or_else(PoisonError::into_inner);
            if !api.engine.modified().is_empty() || api.engine.settings_modified() {
                eprintln!("kelvin api serve: discarded changes that no client saved");
            }
            EXIT_OK
        }
        Err(error) => {
            eprintln!("kelvin api serve: the server failed: {error}");
            ERR_UNKNOWN
        }
    }
}
