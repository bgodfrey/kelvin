use super::agents::{Like, find_program, search_dirs};
use kelvin_engine::command_line::without_a_window;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
use std::time::{Duration, Instant};

pub fn site(like: Like) -> &'static str {
    match like {
        Like::Claude => "claude.ai",
        Like::Codex => "chatgpt.com",
        Like::Droid => "app.factory.ai",
        Like::OpenCode if cfg!(windows) => "WinGet",
        Like::OpenCode => "opencode.ai",
        Like::Acp => "agentclientprotocol.com",
    }
}

fn background(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    without_a_window(&mut command).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    command
}

fn run(mut command: Command, stop: &AtomicBool, seconds: u64) -> Result<Vec<u8>, String> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if stop.load(Ordering::Relaxed) { return Err("Installation stopped.".into()); }
    let mut child = command.spawn().map_err(|e| format!("Could not start the command. {e}"))?;
    #[cfg(windows)]
    let _job = super::run::Job::holding(&child).ok_or_else(|| {
        let _ = child.kill();
        let _ = child.wait();
        "Windows could not start the installer safely.".to_owned()
    })?;
    let mut pipe = child.stdout.take().unwrap();
    let (send, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut bytes = Vec::new();
        let _ = (&mut pipe).take(1024 * 1024).read_to_end(&mut bytes);
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        let _ = send.send(bytes);
    });
    let start = Instant::now();
    loop {
        let stopped = stop.load(Ordering::Relaxed);
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return read.recv_timeout(Duration::from_millis(500)).map_err(|_| "Could not read the result.".into());
            }
            Ok(Some(status)) if status.code() == Some(71) => return Err("Kelvin needs curl to download the installer. Install curl, then try again.".into()),
            Ok(Some(status)) if status.code() == Some(72) => return Err("Could not download the installer. Check your connection.".into()),
            Ok(Some(status)) => return Err(format!("The installer stopped before it finished ({status}).")),
            Ok(None) if !stopped && start.elapsed().as_secs() < seconds => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                #[cfg(unix)]
                unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
                let _ = child.kill();
                let _ = child.wait();
                return Err(if stopped { "Installation stopped." } else { "The command took too long." }.into());
            }
        }
    }
}

#[cfg(unix)]
pub fn login_path(stop: &AtomicBool) -> Option<String> {
    let shell = std::env::var_os("SHELL")?;
    if !std::path::Path::new(&shell).is_absolute() { return None; }
    let mut command = background(shell);
    command.current_dir(std::env::home_dir()?);
    command.args(["-lic", r#"printf '\000kelvin-path\000%s\000' "$PATH""#]);
    let bytes = run(command, stop, 4).ok()?;
    let marker = b"\0kelvin-path\0";
    let index = bytes.windows(marker.len()).position(|part| part == marker)? + marker.len();
    let end = bytes[index..].iter().position(|byte| *byte == 0)?;
    let value = std::str::from_utf8(&bytes[index..index + end]).ok()?;
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(windows)]
pub fn login_path(stop: &AtomicBool) -> Option<String> {
    let mut command = background("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; [Console]::Write([Environment]::GetEnvironmentVariable('Path','User'))"]);
    let user = String::from_utf8(run(command, stop, 8).ok()?).ok()?;
    Some(format!("{};{user}", std::env::var("PATH").ok()?))
}

pub fn dirs(path: Option<&str>) -> Vec<PathBuf> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let mut listed: Vec<PathBuf> = path.map(|path| std::env::split_paths(path).collect()).unwrap_or_default();
    for dir in std::env::split_paths(&inherited) {
        if !listed.contains(&dir) { listed.push(dir); }
    }
    let path = std::env::join_paths(listed).unwrap_or(inherited);
    let mut dirs = search_dirs(Some(&path), std::env::home_dir().as_deref());
    dirs.retain(|dir| dir.is_absolute());
    dirs
}

#[cfg(unix)]
fn installer(like: Like) -> Command {
    let (script, shell) = match like {
        Like::Claude => ("install.sh", "bash"),
        Like::Codex => ("codex/install.sh", "sh"),
        Like::Droid => ("cli", "sh"),
        Like::OpenCode => ("v2/install", "bash"),
        Like::Acp => unreachable!(),
    };
    let mut command = background("/bin/sh");
    command.args(["-c", r#"command -v curl >/dev/null || exit 71; script=$(curl --proto '=https' --proto-redir '=https' -fsSL --max-time 60 "$1") || exit 72; exec "$2" -c "$script""#, "kelvin", &format!("https://{}/{script}", site(like)), shell]);
    command
}

#[cfg(windows)]
fn installer(like: Like) -> Command {
    if like == Like::OpenCode {
        let mut command = background("winget.exe");
        command.args(["install", "--id", "Anomaly.OpenCode", "--exact", "--source", "winget", "--scope", "user", "--silent", "--disable-interactivity", "--accept-source-agreements", "--accept-package-agreements"]);
        return command;
    }
    let script = match like {
        Like::Claude => "install.ps1",
        Like::Codex => "codex/install.ps1",
        Like::Droid => "cli/windows",
        _ => unreachable!(),
    };
    let mut command = background("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &format!("$ErrorActionPreference='Stop'; $env:Path = [Environment]::SystemDirectory + ';' + $env:Path; $script = curl.exe --proto '=https' --proto-redir '=https' -fsSL --max-time 60 https://{}/{script}; if ($LASTEXITCODE) {{ exit 72 }}; & ([ScriptBlock]::Create(($script -join [Environment]::NewLine)))", site(like))]);
    command
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("kelvin-install-{}", kelvin_engine::kiid::Kiid::random()));
        std::fs::create_dir(&dir).map_err(|e| format!("Could not make a temporary folder. {e}"))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() { return; }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

pub fn install(like: Like, path: Option<&str>, stop: &AtomicBool) -> Result<Vec<PathBuf>, String> {
    if kelvin_engine::offline::network_is_forbidden() { return Err("Kelvin is offline. Connect to install an agent.".into()); }
    if like == Like::Acp { return Err("Choose a supported agent.".into()); }
    let mut command = installer(like);
    if let Some(path) = path { command.env("PATH", path); }
    let scratch = Scratch::new()?;
    for key in ["TMPDIR", "TMP", "TEMP"] { command.env(key, &scratch.0); }
    command.env("CI", "1").current_dir(std::env::home_dir().ok_or("Could not find your home folder.")?);
    run(command, stop, 300)?;
    #[cfg(windows)]
    let refreshed = login_path(stop);
    #[cfg(windows)]
    let path = refreshed.as_deref().or(path);
    let dirs = dirs(path);
    let program = find_program(like.program(), &dirs).ok_or_else(|| format!("The installer finished but Kelvin could not find {}.", like.shown()))?;
    let mut version = background(program);
    version.arg("--version").env("PATH", std::env::join_paths(&dirs).map_err(|e| e.to_string())?);
    run(version, stop, 20).map_err(|e| format!("Could not check {}. {e}", like.shown()))?;
    Ok(dirs)
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<(Option<String>, Vec<PathBuf>), String>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(like: Option<Like>, path: Option<String>, wake: Option<super::run::Waker>) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let (send, result) = mpsc::channel();
        let thread = std::thread::Builder::new().name("kelvin-agent-setup".into()).spawn(move || {
            let path = if like.is_none() { login_path(&cancel) } else { path };
            let dirs = match like {
                Some(agent) => install(agent, path.as_deref(), &cancel),
                None => Ok(dirs(path.as_deref())),
            };
            if send.send(dirs.map(|dirs| (path, dirs))).is_ok() && let Some(wake) = wake { wake(); }
        })?;
        Ok(Self { stop, result, thread: Some(thread) })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn poll(&mut self) -> Option<Result<(Option<String>, Vec<PathBuf>), String>> {
        let result = match self.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("The installer closed unexpectedly.".into()),
        };
        self.thread = None;
        Some(result)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}
