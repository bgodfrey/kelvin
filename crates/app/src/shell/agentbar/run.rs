use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use rune::Waker;
use serde_json::Value;

use super::agents::{Launch, session_id_ok};

const KEPT_ERRORS: usize = 6;
pub const WARM_FOR: Duration = Duration::from_secs(300);
const WATCH_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Session(String),
    Reply(String),
    Note(String),
    Failed(String),
    Done,
}

pub fn read_line(line: &str) -> Vec<Said> {
    let line = line.trim();
    if line.is_empty() {
        return Vec::new();
    }
    let Some(event) = serde_json::from_str::<Value>(line).ok().filter(Value::is_object) else { return vec![Said::Note(line.to_owned())] };
    let mut said = Vec::new();
    for key in ["session_id", "sessionId", "sessionID", "thread_id"] {
        if let Some(id) = event.get(key).and_then(Value::as_str).filter(|id| session_id_ok(id)) {
            said.push(Said::Session(id.to_owned()));
            break;
        }
    }
    let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
    let item = event.get("item").unwrap_or(&Value::Null);
    match kind {
        "result" => {
            if let Some(text) = event.get("result").and_then(Value::as_str) {
                said.push(Said::Reply(text.to_owned()));
            }
            said.push(Said::Done);
        }
        "assistant" => {
            let blocks = event.pointer("/message/content").and_then(Value::as_array).into_iter().flatten();
            said.extend(blocks.filter(|block| block["type"] == "text").filter_map(|block| block["text"].as_str()).map(|text| Said::Note(text.to_owned())));
        }
        "item.completed" if item["type"] == "agent_message" => {
            if let Some(text) = item["text"].as_str() {
                said.push(Said::Reply(text.to_owned()));
            }
        }
        "text" => {
            if let Some(text) = event.pointer("/part/text").and_then(Value::as_str) {
                said.push(Said::Reply(text.to_owned()));
            }
        }
        "error" if event["error"]["name"].is_string() => {
            let name = event["error"]["name"].as_str().unwrap_or_default();
            let message = event.pointer("/error/data/message").and_then(Value::as_str).unwrap_or(name);
            said.push(Said::Failed(opencode_error(name, message)));
        }
        "error" | "turn.failed" => {
            let message = event.get("message").or_else(|| event.pointer("/error/message")).and_then(Value::as_str).unwrap_or("the agent reported an error");
            said.push(Said::Note(message.to_owned()));
        }
        _ => {
            if let Some(text) = event.get("finalText").and_then(Value::as_str) {
                said.push(Said::Reply(text.to_owned()));
            }
        }
    }
    said
}

pub fn logged_cause(said: String, last_error: Option<&str>) -> String {
    let logged = last_error.filter(|_| said.starts_with("Unexpected server error")).and_then(|line| line.split_once("error=\"")?.1.split('"').next()?.split_once(": "));
    match logged {
        Some((name, message)) => opencode_error(name, message),
        None => said,
    }
}

fn opencode_error(name: &str, message: &str) -> String {
    let message = message.trim();
    let known = |words: &[&str]| words.iter().any(|word| message.contains(word));
    let advice = if name == "ProviderAuthError" || known(&["401", "Unauthorized", "API key", "api key"]) {
        "Sign in with `opencode auth login`, or name the key in agents.json."
    } else if known(&["ECONNREFUSED", "Unable to connect", "Cannot connect"]) {
        "Start your model server, then try again."
    } else if known(&["does not support tools"]) {
        "Choose a model that can use tools."
    } else if name == "ProviderModelNotFoundError" || known(&["Model not found"]) {
        "Choose another model in the model menu, or sign in with `opencode auth login`."
    } else {
        return message.to_owned();
    };
    format!("{}. {advice}", message.trim_end_matches('.'))
}

pub fn output(launch: &Launch, work: &Path) -> Result<String, String> {
    std::fs::create_dir_all(work).map_err(|error| error.to_string())?;
    let output = Command::new(&launch.program)
        .args(&launch.args)
        .current_dir(work)
        .env_clear()
        .envs(launch.env.iter().cloned())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    Err(errors.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("The model list was not read.").to_owned())
}

pub struct Process {
    child: Child,
    #[cfg(windows)]
    job: Option<Job>,
    pub said: Receiver<Said>,
    errors: Arc<Mutex<VecDeque<String>>>,
    turns: Option<Arc<Turns>>,
}

struct Turns {
    stdin: Mutex<Option<ChildStdin>>,
    busy: AtomicBool,
    since: Mutex<Instant>,
}

#[cfg(test)]
thread_local! {
    static AT_GAP: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn at_gap() {
    if let Some(act) = AT_GAP.take() {
        act();
    }
}

impl Turns {
    fn write(self: &Arc<Self>, line: String) -> std::io::Result<()> {
        {
            let stdin = self.stdin.lock().unwrap_or_else(PoisonError::into_inner);
            if stdin.is_none() {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            self.busy.store(true, Ordering::SeqCst);
            *self.since.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        }
        #[cfg(test)]
        at_gap();
        let turns = self.clone();
        std::thread::Builder::new().name("kelvin-agent-prompt".into()).spawn(move || {
            if let Some(stdin) = turns.stdin.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
                let _ = stdin.write_all(line.as_bytes()).and_then(|()| stdin.flush());
            }
        })?;
        Ok(())
    }

    fn close_when_idle(this: &Weak<Self>, after: Duration) -> bool {
        let Some(turns) = this.upgrade() else { return false };
        let mut stdin = turns.stdin.lock().unwrap_or_else(PoisonError::into_inner);
        if turns.busy.load(Ordering::SeqCst) || turns.since.lock().unwrap_or_else(PoisonError::into_inner).elapsed() < after {
            return true;
        }
        stdin.take();
        false
    }
}

pub enum Ended {
    Running,
    Finished { ok: bool, last_error: Option<String> },
}

fn spawn_reader(stream: impl std::io::Read + Send + 'static, send: Option<Sender<Said>>, errors: Arc<Mutex<VecDeque<String>>>, waker: Option<Waker>, turns: Option<Arc<Turns>>) -> std::io::Result<()> {
    std::thread::Builder::new().name("kelvin-agent-output".into()).spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            match &send {
                Some(send) => {
                    let heard = read_line(&line);
                    if heard.contains(&Said::Done)
                        && let Some(turns) = &turns
                    {
                        *turns.since.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
                        turns.busy.store(false, Ordering::SeqCst);
                    }
                    for said in heard {
                        if send.send(said).is_err() {
                            return;
                        }
                    }
                }
                None => {
                    let mut kept = errors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !line.trim().is_empty() {
                        kept.push_back(line.trim().to_owned());
                    }
                    while kept.len() > KEPT_ERRORS {
                        kept.pop_front();
                    }
                }
            }
            if let Some(wake) = &waker {
                wake();
            }
        }
        drop(send);
        if let Some(wake) = &waker {
            wake();
        }
    })?;
    Ok(())
}

impl Process {
    pub fn start(launch: &Launch, work: &Path, waker: Option<Waker>) -> std::io::Result<Process> {
        std::fs::create_dir_all(work)?;
        for (file, text) in &launch.files {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(file, text)?;
        }
        let mut command = Command::new(&launch.program);
        command.args(&launch.args).current_dir(work).env_clear().envs(launch.env.iter().cloned()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn()?;
        #[cfg(windows)]
        let job = Job::holding(&child);
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let turns = launch.keep.map(|idle| (idle, Arc::new(Turns { stdin: Mutex::new(None), busy: AtomicBool::new(false), since: Mutex::new(Instant::now()) })));
        let sent = match &turns {
            Some((idle, turns)) => {
                *turns.stdin.lock().unwrap_or_else(PoisonError::into_inner) = Some(stdin);
                let watched = Arc::downgrade(turns);
                turns.write(launch.stdin.clone()).and_then(|()| {
                    let idle = *idle;
                    std::thread::Builder::new().name("kelvin-agent-idle".into()).spawn(move || {
                        while Turns::close_when_idle(&watched, idle) {
                            std::thread::sleep(WATCH_EVERY.min(idle / 2));
                        }
                    })?;
                    Ok(())
                })
            }
            None => {
                let prompt = launch.stdin.clone();
                std::thread::Builder::new().name("kelvin-agent-prompt".into()).spawn(move || {
                    let _ = stdin.write_all(prompt.as_bytes());
                }).map(|_| ())
            }
        };
        if let Err(error) = sent {
            let _ = child.kill();
            return Err(error);
        }
        let (send, said) = channel();
        let errors = Arc::new(Mutex::new(VecDeque::new()));
        if let Err(error) = spawn_reader(child.stdout.take().expect("stdout is piped"), Some(send), errors.clone(), waker.clone(), turns.as_ref().map(|(_, turns)| turns.clone())) {
            let _ = child.kill();
            return Err(error);
        }
        if let Err(error) = spawn_reader(child.stderr.take().expect("stderr is piped"), None, errors.clone(), waker, None) {
            let _ = child.kill();
            return Err(error);
        }
        Ok(Process {
            child,
            #[cfg(windows)]
            job,
            said,
            errors,
            turns: turns.map(|(_, turns)| turns),
        })
    }

    pub fn warm(&self) -> bool {
        self.turns.is_some()
    }

    pub fn send(&self, line: String) -> std::io::Result<()> {
        let turns = self.turns.as_ref().ok_or(std::io::ErrorKind::Unsupported)?;
        while self.said.try_recv().is_ok() {}
        turns.write(line)
    }

    pub fn ended(&mut self) -> Ended {
        match self.child.try_wait() {
            Ok(None) => Ended::Running,
            Ok(Some(status)) => Ended::Finished { ok: status.success(), last_error: self.last_error() },
            Err(error) => Ended::Finished { ok: false, last_error: Some(error.to_string()) },
        }
    }

    fn last_error(&self) -> Option<String> {
        self.errors.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back().cloned()
    }

    pub fn stop(&mut self) {
        #[cfg(unix)]
        if let Ok(group) = libc::pid_t::try_from(self.child.id()) {
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.terminate();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
struct Job(usize);

#[cfg(windows)]
impl Job {
    fn holding(child: &Child) -> Option<Job> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject};
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return None;
        }
        let job = Job(handle as usize);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = unsafe { SetInformationJobObject(job.handle(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), std::mem::size_of_val(&limits) as u32) };
        let held = unsafe { AssignProcessToJobObject(job.handle(), child.as_raw_handle()) };
        (set != 0 && held != 0).then_some(job)
    }

    fn handle(&self) -> windows_sys::Win32::Foundation::HANDLE {
        self.0 as windows_sys::Win32::Foundation::HANDLE
    }

    fn terminate(&self) {
        unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.handle(), 1) };
    }
}

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.handle()) };
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufRead;

    use super::*;

    #[test]
    fn a_prompt_written_as_the_idle_watcher_closes_the_input_is_delivered_or_refused() {
        let dir = crate::test_ref::scratch("idle-race");
        let script = dir.join("agent.py");
        std::fs::write(&script, "import sys\nfor line in sys.stdin:\n    print('got:' + line.strip(), flush=True)\n").unwrap();
        let mut child = Command::new(super::super::tests::python()).arg(&script).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let turns = Arc::new(Turns { stdin: Mutex::new(child.stdin.take()), busy: AtomicBool::new(false), since: Mutex::new(Instant::now()) });
        let watcher = Arc::downgrade(&turns);
        AT_GAP.set(Some(Box::new(move || {
            Turns::close_when_idle(&watcher, Duration::ZERO);
        })));
        let wrote = turns.write("hello\n".into());
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let (send, heard) = channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = out.read_line(&mut line);
            let _ = send.send(line);
        });
        let line = heard.recv_timeout(Duration::from_secs(20)).expect("the agent neither answered nor closed");
        child.kill().unwrap();
        child.wait().unwrap();
        kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
        assert!(wrote.is_err() || line.trim() == "got:hello", "write reported success but the prompt never reached the agent (it heard {line:?})");
    }
}
