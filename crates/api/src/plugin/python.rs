// Port of KiCad 10.0.8 scripting/python_manager.cpp (the environment paths, GetVenvInterpreter, IsVenvUsable, IsVenvStale, Execute).

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::is_file_executable;

pub const MAX_OUTPUT_LEN: u64 = 1024 * 1024;

pub struct ProcessResult {
    pub code: i32,
    pub error: String,
    pub stopped: bool,
    pub timed_out: bool,
}

pub fn python_environment(environments: &Path, namespace: &str) -> Option<PathBuf> {
    let path = environments.join(namespace);
    fs::create_dir_all(&path).ok()?;
    Some(path)
}

pub fn venv_python_path(environment: &Path) -> PathBuf {
    if cfg!(windows) {
        environment.join("Scripts").join("pythonw.exe")
    } else {
        environment.join("bin").join("python")
    }
}

pub fn virtual_python(environments: &Path, namespace: &str) -> Option<PathBuf> {
    let python = venv_python_path(&python_environment(environments, namespace)?);
    is_file_executable(&python).then_some(python)
}

fn config_value(environment: &Path, key: &str) -> Option<String> {
    let text = fs::read(environment.join("pyvenv.cfg")).ok()?;
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    let examined = lines.len().saturating_sub(1);
    lines[..examined].iter().map(|line| line.trim()).find(|line| line.starts_with(key)).map(|line| line.split_once('=').map_or("", |(_, value)| value).trim().to_owned())
}

pub fn venv_interpreter(environment: &Path) -> Option<String> {
    config_value(environment, "executable").filter(|executable| !executable.is_empty())
}

pub fn is_venv_usable(environment: &Path) -> bool {
    if !is_file_executable(&venv_python_path(environment)) {
        return false;
    }
    venv_interpreter(environment).map_or(true, |interpreter| is_file_executable(Path::new(&interpreter)))
}

fn canonicalize_path(path: &str) -> PathBuf {
    #[cfg(unix)]
    if let Ok(resolved) = fs::canonicalize(path) {
        return resolved;
    }
    super::normalize_dots(&std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path)))
}

pub fn is_venv_stale(environment: &Path, configured_interpreter: &str) -> bool {
    if let Some(executable) = venv_interpreter(environment) {
        return canonicalize_path(&executable) != canonicalize_path(configured_interpreter);
    }
    if !environment.join("pyvenv.cfg").is_file() {
        return false;
    }
    let Some(home) = config_value(environment, "home").filter(|home| !home.is_empty()) else { return false };
    canonicalize_path(&home) != canonicalize_path(configured_interpreter).parent().map(Path::to_path_buf).unwrap_or_default()
}

pub fn drain(mut stream: impl Read, cap: u64) -> String {
    let mut kept: Vec<u8> = Vec::new();
    let mut discarded: u64 = 0;
    let mut buffer = [0u8; 8192];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let chunk = &buffer[..count];
                let room = (cap as usize).saturating_sub(kept.len());
                let taken = room.min(count);
                kept.extend_from_slice(&chunk[..taken]);
                discarded += (count - taken) as u64;
            }
        }
    }
    let mut text = String::from_utf8_lossy(&kept).into_owned();
    if discarded > 0 {
        text.push_str(&format!("\n... {discarded} bytes not shown"));
    }
    text
}

pub const PROCESS_NOT_CREATED: &str = "Process could not be created";

#[derive(Clone)]
pub struct Killer {
    pid: u32,
    stopped: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
}

impl Killer {
    pub fn kill(&self) {
        if self.exited() {
            return;
        }
        self.stopped.store(true, Ordering::SeqCst);
        kill_tree(self.pid);
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }
}

pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = kelvin_engine::command_line::without_a_window(&mut Command::new("taskkill")).args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    #[cfg(unix)]
    {
        let group = format!("-{pid}");
        let _ = Command::new("kill").args(["-TERM", &group]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = Command::new("kill").args(["-KILL", &group]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

pub struct Spawned {
    child: Child,
    killer: Killer,
}

impl Spawned {
    pub fn from_child(child: Child) -> Spawned {
        Spawned { killer: Killer { pid: child.id(), stopped: Arc::new(AtomicBool::new(false)), exited: Arc::new(AtomicBool::new(false)) }, child }
    }

    pub fn killer(&self) -> Killer {
        self.killer.clone()
    }

    pub fn id(&self) -> u32 {
        self.killer.pid
    }

    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    pub fn wait_code(&mut self) -> i32 {
        let code = self.child.wait().ok().and_then(|status| status.code()).unwrap_or(-1);
        self.killer.exited.store(true, Ordering::SeqCst);
        code
    }

    pub fn finish(self) -> ProcessResult {
        self.finish_inner(None).0
    }

    pub fn finish_timeout(self, limit: Duration) -> ProcessResult {
        self.finish_inner(Some(limit)).0
    }

    pub fn output_timeout(self, limit: Duration) -> (ProcessResult, String) {
        self.finish_inner(Some(limit))
    }

    fn finish_inner(mut self, limit: Option<Duration>) -> (ProcessResult, String) {
        let stdout = self.child.stdout.take();
        let stderr = self.child.stderr.take();
        let error_reader = std::thread::spawn(move || stderr.map(|stream| drain(stream, MAX_OUTPUT_LEN)).unwrap_or_default());
        let output_reader = std::thread::spawn(move || stdout.map(|stream| drain(stream, MAX_OUTPUT_LEN)).unwrap_or_default());
        let mut timed_out = false;
        let mut reaped = false;
        let code = match limit {
            None => match self.child.wait() {
                Ok(status) => {
                    reaped = true;
                    status.code().unwrap_or(-1)
                }
                Err(_) => -1,
            },
            Some(limit) => {
                let deadline = Instant::now() + limit;
                loop {
                    match self.child.try_wait() {
                        Ok(Some(status)) => {
                            reaped = true;
                            break status.code().unwrap_or(-1);
                        }
                        Ok(None) => {
                            if Instant::now() >= deadline {
                                timed_out = true;
                                self.killer.stopped.store(true, Ordering::SeqCst);
                                kill_tree(self.killer.pid);
                                match self.child.wait() {
                                    Ok(status) => {
                                        reaped = true;
                                        break status.code().unwrap_or(-1);
                                    }
                                    Err(_) => break -1,
                                }
                            }
                            std::thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => break -1,
                    }
                }
            }
        };
        if reaped {
            self.killer.exited.store(true, Ordering::SeqCst);
        }
        let output = output_reader.join().unwrap_or_default();
        let error = error_reader.join().unwrap_or_default();
        (ProcessResult { code, error, stopped: self.killer.stopped(), timed_out }, output)
    }
}

pub fn spawn_initialized(command: &mut Command) -> std::io::Result<Spawned> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    Ok(Spawned::from_child(kelvin_engine::command_line::without_a_window(command).spawn()?))
}

pub fn spawn(interpreter: &Path, args: &[String], environment: &[(String, String)], directory: Option<&Path>) -> std::io::Result<Spawned> {
    let mut command = Command::new(interpreter);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if !environment.is_empty() {
        command.env_clear().envs(environment.iter().cloned());
    }
    kelvin_engine::offline::tell_child(&mut command);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    spawn_initialized(&mut command)
}
