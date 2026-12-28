use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use super::draft::issue_number_url;
use kelvin_ax::programs::agents::find_program;

pub const LOGIN_WAIT: Duration = Duration::from_secs(20);
pub const CREATE_WAIT: Duration = Duration::from_secs(60);
const HOST: &str = "github.com";
const REFUSED_BEFORE_SENDING: [&str; 5] = ["http 4", "validation failed", "unknown flag", "gh auth login", "could not resolve to"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waits {
    pub login: Duration,
    pub create: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits { login: LOGIN_WAIT, create: CREATE_WAIT }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Filed(String),
    Rejected(String),
    Unknown(String),
    Running(String),
    AccountChanged(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Login {
    Account(String),
    Failed(String),
    Running,
}

enum Stop {
    NotStarted(String),
    TimedOut(Duration),
    Cancelled,
}

struct Ran {
    ok: bool,
    out: String,
    err: String,
}

enum Event {
    Exit(std::io::Result<ExitStatus>),
    Output(usize, String),
}

pub fn find(dirs: &[PathBuf], windows: bool) -> Option<PathBuf> {
    if windows { dirs.iter().map(|dir| dir.join("gh.exe")).find(|path| path.is_file()) } else { find_program("gh", dirs) }
}

fn run(program: &Path, args: &[&OsStr], stdin: Option<&str>, cancel: &AtomicBool, wait: Duration) -> Result<Ran, Stop> {
    let started = Instant::now();
    let mut command = Command::new(program);
    command.args(args).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command.spawn().map_err(|error| Stop::NotStarted(format!("gh did not start: {error}")))?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let text = text.to_owned();
        std::thread::spawn(move || {
            if pipe.write_all(text.as_bytes()).is_err() {
                eprintln!("kelvin: gh closed its input before the report was written");
            }
        });
    }
    let (send, receive) = channel();
    for (index, stream) in [child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>), child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>)].into_iter().enumerate() {
        let send = send.clone();
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut stream) = stream {
                if let Err(error) = stream.read_to_string(&mut text) {
                    text = format!("unreadable: {error}");
                }
            }
            if send.send(Event::Output(index, text)).is_err() {
                eprintln!("kelvin: gh output arrived after Kelvin stopped waiting for it");
            }
        });
    }
    std::thread::spawn(move || {
        let status = child.wait();
        if send.send(Event::Exit(status)).is_err() {
            eprintln!("kelvin: gh finished after Kelvin stopped waiting for it");
        }
    });
    let mut status = None;
    let mut got: [Option<String>; 2] = [None, None];
    while status.is_none() || got.iter().any(Option::is_none) {
        if cancel.load(Ordering::SeqCst) {
            return Err(Stop::Cancelled);
        }
        let left = wait.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(Stop::TimedOut(wait));
        }
        match receive.recv_timeout(left.min(Duration::from_millis(20))) {
            Ok(Event::Exit(done)) => status = Some(done.map_err(|error| Stop::NotStarted(format!("gh could not be waited for: {error}")))?),
            Ok(Event::Output(index, text)) => got[index] = Some(text),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Stop::NotStarted("gh stopped without a result".to_owned())),
        }
    }
    let [out, err] = got.map(Option::unwrap_or_default);
    Ok(Ran { ok: status.is_some_and(|status| status.success()), out, err })
}

fn said(ran: &Ran) -> String {
    let words = if ran.err.trim().is_empty() { ran.out.trim() } else { ran.err.trim() };
    if words.is_empty() { "gh did not say why".to_owned() } else { words.lines().take(4).collect::<Vec<_>>().join(" ") }
}

fn active_account(text: &str) -> Result<String, String> {
    let mut found: Vec<(String, bool)> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.split("Logged in to github.com").nth(1) {
            let login = rest.trim_start().strip_prefix("account ").or_else(|| rest.trim_start().strip_prefix("as ")).and_then(|rest| rest.split_whitespace().next());
            match login {
                Some(login) if !login.is_empty() && login.len() <= 39 && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => found.push((login.to_owned(), false)),
                _ => return Err("gh did not name the account that is signed in to github.com".to_owned()),
            }
        } else if line.trim_start_matches(['-', ' ']).starts_with("Active account: true")
            && let Some(last) = found.last_mut()
        {
            last.1 = true;
        }
    }
    match found.as_slice() {
        [(login, true)] => Ok(login.clone()),
        [] => Err("gh did not show a signed-in account for github.com".to_owned()),
        [_] => Err("gh did not say that this account is the active one".to_owned()),
        _ => Err("gh listed more than one account".to_owned()),
    }
}

pub fn account(program: &Path, cancel: &AtomicBool, wait: Duration) -> Login {
    let args = ["auth", "status", "--hostname", HOST, "--active"].map(OsStr::new);
    match run(program, &args, None, cancel, wait) {
        Ok(ran) if ran.ok => match active_account(&format!("{}\n{}", ran.out, ran.err)) {
            Ok(login) => Login::Account(login),
            Err(why) => Login::Failed(why),
        },
        Ok(ran) => Login::Failed(said(&ran)),
        Err(Stop::NotStarted(why)) => Login::Failed(why),
        Err(Stop::TimedOut(_) | Stop::Cancelled) => Login::Running,
    }
}

fn refused_before_sending(ran: &Ran) -> bool {
    let lower = format!("{} {}", ran.err, ran.out).to_lowercase();
    REFUSED_BEFORE_SENDING.iter().any(|sign| lower.contains(sign))
}

pub fn create_issue(program: &Path, repo: &str, title: &str, body: &str, cancel: &AtomicBool, wait: Duration) -> Outcome {
    let args = [OsStr::new("issue"), OsStr::new("create"), OsStr::new("--repo"), OsStr::new(repo), OsStr::new("--title"), OsStr::new(title), OsStr::new("--body-file"), OsStr::new("-")];
    match run(program, &args, Some(body), cancel, wait) {
        Err(Stop::NotStarted(why)) => Outcome::Rejected(why),
        Err(Stop::TimedOut(wait)) => Outcome::Running(format!("gh did not answer within {wait:?}. It is still running and may still file the issue; Kelvin stopped waiting")),
        Err(Stop::Cancelled) => Outcome::Running("you stopped waiting. gh is still running and may still file the issue".to_owned()),
        Ok(ran) if !ran.ok && refused_before_sending(&ran) => Outcome::Rejected(said(&ran)),
        Ok(ran) if !ran.ok => Outcome::Unknown(format!("gh stopped with an error after it was given the report, so the issue may exist: {}", said(&ran))),
        Ok(ran) => match ran.out.lines().rev().map(str::trim).find(|line| issue_number_url(line, repo)) {
            Some(url) => Outcome::Filed(url.to_owned()),
            None => Outcome::Unknown("gh finished without an issue address for this repository".to_owned()),
        },
    }
}

pub fn file(program: &Path, repo: &str, expected: &str, title: &str, body: &str, cancel: &AtomicBool, waits: Waits) -> Outcome {
    match account(program, cancel, waits.login) {
        Login::Account(now) if now == expected => create_issue(program, repo, title, body, cancel, waits.create),
        Login::Account(now) => Outcome::AccountChanged(now),
        Login::Failed(why) => Outcome::Rejected(format!("gh could not confirm the account before filing ({why})")),
        Login::Running => Outcome::Rejected("gh did not answer when Kelvin asked which account is signed in, and it is still running".to_owned()),
    }
}
