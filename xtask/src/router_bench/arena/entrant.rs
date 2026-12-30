use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kelvin_engine::project::backup::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::freerouting;
use super::input::{Prepared, read};

const GRACE: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Router {
    Kelvin,
    Freerouting,
}

impl Router {
    pub(super) fn named(name: &str) -> Option<Router> {
        [Router::Kelvin, Router::Freerouting].into_iter().find(|router| router.name() == name)
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Router::Kelvin => "kelvin",
            Router::Freerouting => "freerouting",
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub(super) struct Cost {
    pub(super) wall_s: f64,
    pub(super) cpu_s: f64,
    pub(super) peak_mb: f64,
    pub(super) hit_limit: bool,
}

pub(super) struct Routed {
    pub(super) board: Result<PathBuf, String>,
    pub(super) cost: Cost,
    pub(super) said: Value,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Program {
    pub(super) file: PathBuf,
    pub(super) args: Vec<String>,
    pub(super) limit_s: Option<u64>,
}

impl Program {
    pub(super) fn sha256(&self) -> Result<String, String> {
        std::fs::read(&self.file).map(|bytes| sha256_hex(&bytes)).map_err(|e| format!("read {}: {e}", self.file.display()))
    }
}

pub(super) struct Ended {
    pub(super) code: Option<i32>,
    pub(super) cost: Cost,
}

pub(super) fn create(file: &Path) -> Result<File, String> {
    File::create(file).map_err(|e| format!("create {}: {e}", file.display()))
}

pub(super) fn last_line(log: &Path) -> String {
    let log = read(log).unwrap_or_default();
    log.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("no message").to_string()
}

#[cfg(unix)]
pub(super) fn run_measured(command: &mut Command, kill_after: Option<Duration>) -> Result<Ended, String> {
    let started = Instant::now();
    #[expect(clippy::zombie_processes, reason = "wait4 below reaps the child and reads its usage")]
    let child = command.spawn().map_err(|e| format!("start {command:?}: {e}"))?;
    let pid = i32::try_from(child.id()).map_err(|e| e.to_string())?;
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let (mut status, mut killed) = (0, false);
    loop {
        match unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, &mut usage) } {
            0 => std::thread::sleep(Duration::from_millis(20)),
            ended if ended == pid => break,
            _ => return Err(format!("wait for the router: {}", std::io::Error::last_os_error())),
        }
        if !killed && kill_after.is_some_and(|limit| started.elapsed() > limit) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            killed = true;
        }
    }
    let seconds = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1e6;
    let kilobytes = if cfg!(target_os = "macos") { usage.ru_maxrss as f64 / 1024.0 } else { usage.ru_maxrss as f64 };
    let code = libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status));
    Ok(Ended { code, cost: Cost { wall_s: started.elapsed().as_secs_f64(), cpu_s: seconds(usage.ru_utime) + seconds(usage.ru_stime), peak_mb: kilobytes / 1024.0, hit_limit: killed } })
}

#[cfg(windows)]
pub(super) fn run_measured(command: &mut Command, kill_after: Option<Duration>) -> Result<Ended, String> {
    let started = Instant::now();
    let mut child = command.spawn().map_err(|e| format!("start {command:?}: {e}"))?;
    let sampler = crate::proc_stats::Sampler::start(&[child.id()]);
    let mut killed = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Err(error) => break Err(error),
            Ok(None) if kill_after.is_some_and(|limit| started.elapsed() > limit) => {
                killed = true;
                break child.kill().and_then(|()| child.wait());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let wall_s = started.elapsed().as_secs_f64();
    let usage = sampler.finish();
    let code = status.map_err(|e| format!("wait for the router: {e}"))?.code();
    let peak = usage.processes.first().map_or(usage.peak_together, |p| p.peak_working_set.max(usage.peak_together));
    Ok(Ended { code, cost: Cost { wall_s, cpu_s: usage.cpu_seconds(), peak_mb: peak as f64 / 1048576.0, hit_limit: killed } })
}

#[cfg(not(any(unix, windows)))]
pub(super) fn run_measured(_: &mut Command, _: Option<Duration>) -> Result<Ended, String> {
    Err("the arena runs on Linux".to_string())
}

fn nets_asked_about(log: &str) -> Vec<&str> {
    let Some((_, rest)) = log.split_once("possible high-voltage nets: ") else { return Vec::new() };
    let line = rest.lines().next().unwrap_or_default();
    let names = line.split_once("; confirm_hv: ").map_or_else(|| line.trim_end_matches('.'), |(names, _)| names);
    names.split(", ").filter(|name| !name.is_empty()).collect()
}

fn kelvin(program: &Program, prepared: &Prepared, dir: &Path, not_high_voltage: &[&str]) -> Result<Routed, String> {
    let board = prepared.copy_input(dir, "board")?;
    let (result, said, log) = (dir.join("routed.kicad_pcb"), dir.join("said.json"), dir.join("log.txt"));
    let mut command = Command::new(&program.file);
    command.args(["pcb", "autoroute"]).arg(&board).arg("-o").arg(&result).args(["--json", "--force"]);
    if let Some(limit) = program.limit_s {
        command.arg("--max-seconds").arg(limit.to_string());
    }
    for net in not_high_voltage {
        command.args(["--not-hv", net]);
    }
    command.args(&program.args).stdin(Stdio::null()).stdout(create(&said)?).stderr(create(&log)?);
    let mut ended = run_measured(&mut command, program.limit_s.map(|limit| Duration::from_secs(limit + limit / 2) + GRACE))?;
    let said: Value = serde_json::from_str(&read(&said)?).unwrap_or(Value::Null);
    if not_high_voltage.is_empty() && said.is_null() {
        let told = read(&log)?;
        let asked = nets_asked_about(&told);
        if !asked.is_empty() {
            return kelvin(program, prepared, dir, &asked);
        }
    }
    ended.cost.hit_limit |= said["stopped"] == "time_limit";
    let board = if result.is_file() && !said.is_null() {
        Ok(result)
    } else {
        Err(format!("the router gave no board (exit code {:?}): {}", ended.code, last_line(&log)))
    };
    Ok(Routed { board, cost: ended.cost, said })
}

fn saved(router: Router, run: &Path) -> Result<Routed, String> {
    let record: Value = serde_json::from_str(&read(&run.join("record.json"))?).map_err(|e| format!("the saved record: {e}"))?;
    let cost = serde_json::from_value(record["cost"].clone()).map_err(|e| format!("the saved cost: {e}"))?;
    let said = match router {
        Router::Kelvin => read(&run.join("router/said.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null),
        Router::Freerouting => freerouting::said(&run.join("router")),
    };
    let board = run.join("router/routed.kicad_pcb");
    let board = match record["router_error"].as_str() {
        _ if board.is_file() => Ok(board),
        Some(why) => Err(why.to_string()),
        None => return Err(format!("{} holds no routed board: judge the run that routed it", run.display())),
    };
    Ok(Routed { board, cost, said })
}

pub(super) fn route(router: Router, program: &Program, prepared: &Prepared, dir: &Path, cores: usize, from: Option<&Path>) -> Result<Routed, String> {
    if let Some(run) = from {
        return saved(router, run);
    }
    match router {
        Router::Kelvin => kelvin(program, prepared, dir, &[]),
        Router::Freerouting => freerouting::route(program, prepared, dir, cores),
    }
}
