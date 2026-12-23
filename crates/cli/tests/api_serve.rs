use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)))"#;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
    dir
}

fn serve(dir: &Path, socket: &Path, idle: &str) -> Server {
    let child = Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .current_dir(dir)
        .args(["api", "serve", "t.kicad_pcb", "--exit-after-idle", idle, "--socket"])
        .arg(socket)
        .env("KELVIN_OFFLINE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    Server(child)
}

fn ready_lines(server: &mut Server) -> Vec<String> {
    let stdout = server.0.stdout.take().unwrap();
    BufReader::new(stdout).lines().map(Result::unwrap).take(3).collect()
}

fn finish(server: &mut Server) -> (Option<i32>, String) {
    let started = Instant::now();
    let status = loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            break status;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "the server did not end");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut errors = String::new();
    server.0.stderr.take().unwrap().read_to_string(&mut errors).unwrap();
    (status.code(), errors)
}

fn connect(socket: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    std::os::unix::net::UnixStream::connect(socket)?;
    #[cfg(windows)]
    std::fs::File::options().read(true).write(true).open(format!(r"\\.\pipe\{}", socket.display()))?;
    Ok(())
}

#[test]
fn contract_api_serve_on_a_taken_socket_names_it_and_never_says_ready() {
    let first_dir = project("serve-taken-first");
    let second_dir = project("serve-taken-second");
    let socket = first_dir.join("s.sock");
    let mut first = serve(&first_dir, &socket, "60");
    assert_eq!(ready_lines(&mut first).len(), 3);
    let mut second = serve(&second_dir, &socket, "1");
    assert_eq!(ready_lines(&mut second), Vec::<String>::new());
    let (code, errors) = finish(&mut second);
    assert_eq!(code, Some(2), "{errors}");
    assert!(errors.contains("cannot listen on") && errors.contains("s.sock") && errors.contains("--socket"), "{errors}");
    connect(&socket).expect("the first server still listens");
    drop(first);
    std::fs::remove_dir_all(first_dir).unwrap();
    std::fs::remove_dir_all(second_dir).unwrap();
}

#[test]
fn closing_the_parent_pipe_releases_the_same_board_for_the_next_python_server() {
    let dir = project("serve-reopen");
    for _ in 0..2 {
        let child = Command::new(env!("CARGO_BIN_EXE_kelvin"))
            .current_dir(&dir)
            .args(["api", "serve", "t.kicad_pcb", "--exit-on-eof", "--socket"])
            .arg(dir.join("api.sock"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Server(child);
        assert_eq!(ready_lines(&mut server).last().map(String::as_str), Some("KELVIN_API_READY=1"));
        drop(server.0.stdin.take());
        let (code, errors) = finish(&mut server);
        assert_eq!(code, Some(0), "{errors}");
        assert!(!dir.join("~t.kicad_pcb.lck").exists());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

const LOAD_TWICE: &str = r#"
import gc, os, subprocess, sys
import test_pcbnew_life
import pcbnew
path = sys.argv[1]
lock = os.path.join(os.path.dirname(path), "~t.kicad_pro.lck")
window = subprocess.Popen([os.environ["KELVIN_BINARY"], "api", "serve", path, "--exit-on-eof", "--socket", os.path.join(os.path.dirname(path), "window.sock")], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
window.stdout.readline()
try:
    pcbnew.LoadBoard(path)
    print("window: loaded")
except RuntimeError as refused:
    print("window: " + ("refused" if "is open in Kelvin" in str(refused) else str(refused)))
window.stdin.close()
window.wait()
first = pcbnew.LoadBoard(path)
second = pcbnew.LoadBoard(path)
del first
gc.collect()
print("first closed, lock kept:", os.path.exists(lock))
del second
pcbnew._board._current["board"] = None
gc.collect()
print("both closed, lock kept:", os.path.exists(lock))
"#;

#[test]
fn a_script_loads_one_board_twice_while_a_window_on_it_is_still_refused() {
    let dir = project("serve-twice");
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let ran = Command::new(if cfg!(windows) { "python" } else { "python3" })
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../api/python/tests"))
        .args(["-B", "-c", LOAD_TWICE])
        .arg(dir.join("t.kicad_pcb"))
        .env("KELVIN_BINARY", env!("CARGO_BIN_EXE_kelvin"))
        .env("KELVIN_OFFLINE", "1")
        .output()
        .expect("Python starts");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        "window: refused\nfirst closed, lock kept: True\nboth closed, lock kept: False\n",
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    std::fs::remove_dir_all(dir).unwrap();
}
