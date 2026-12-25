use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::io_error::IoError;
use crate::sim::simulator::ngspice::Ngspice;

use super::spawn::{self, Child, Pipes};
use super::{Gate, REPLY_LIMIT, Request, Tag, receive, send, shape};

const WATCH: Duration = Duration::from_millis(20);
const LONGEST_CALL: u64 = 300;
const START_AND_REPLY: u64 = 120;
const MEMORY: u64 = 2 << 30;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    started: Instant,
    whole_call: Duration,
    memory: u64,
}

pub fn longest_wait(asked: u64) -> u64 {
    asked.clamp(1, LONGEST_CALL)
}

impl Limits {
    pub fn since(started: Instant, whole_call: Duration, memory: u64) -> Limits {
        Limits { started, whole_call, memory }
    }

    pub fn of(timeout: u64) -> Limits {
        Limits::since(Instant::now(), Duration::from_secs((longest_wait(timeout) + START_AND_REPLY).min(LONGEST_CALL)), MEMORY)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    Cancelled,
    Failed(Value),
    Broken(String),
}

#[derive(Debug, Clone)]
pub struct Worker {
    pub program: PathBuf,
}

fn beside(program: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "kelvin.exe" } else { "kelvin" };
    program.ancestors().skip(1).take(2).map(|folder| folder.join(name)).find(|path| path.is_file())
}

fn broken(what: impl std::fmt::Display) -> Stop {
    Stop::Broken(format!("The simulation worker stopped: {what}"))
}

struct Running {
    begun: Receiver<Child>,
    child: Option<Child>,
}

impl Running {
    fn child(&mut self) -> Option<&Child> {
        if self.child.is_none() {
            self.child = self.begun.try_recv().ok();
        }
        self.child.as_ref()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = self.child() {
            child.stop();
        }
        if let Some(child) = self.child.take()
            && let Err(error) = std::thread::Builder::new().name("kelvin-sim-end".into()).spawn(move || drop(child))
        {
            eprintln!("kelvin: the simulation worker was ended without its own thread: {error}");
        }
    }
}

type Answered = (Result<Value, Stop>, String);

fn awaited(answer: &Receiver<Answered>, limits: Limits, cancelled: &dyn Fn() -> bool, mut over_memory: impl FnMut() -> bool) -> Result<Answered, Stop> {
    loop {
        let found = answer.recv_timeout(WATCH);
        if cancelled() {
            return Err(Stop::Cancelled);
        }
        if limits.started.elapsed() > limits.whole_call {
            return Err(broken(format!("it did not finish within {} s", limits.whole_call.as_secs())));
        }
        match found {
            Ok(answered) => return Ok(answered),
            Err(RecvTimeoutError::Disconnected) => return Err(broken("its answer could not be read")),
            Err(RecvTimeoutError::Timeout) if over_memory() => return Err(broken(format!("it used more than {} MB of memory", limits.memory >> 20))),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn text(body: &[u8]) -> String {
    String::from_utf8_lossy(body).into_owned()
}

fn exchange(pipes: Pipes, name: &str, request: &[u8], gate: &mut Gate) -> Result<Value, Stop> {
    let Pipes { mut to, mut from } = pipes;
    let ended = |error: io::Error| match error.kind() {
        io::ErrorKind::InvalidData => broken("it sent an answer that Kelvin does not accept"),
        _ => broken("it ended without an answer"),
    };
    match receive(&mut from, REPLY_LIMIT).map_err(ended)? {
        (Tag::Ready, version) if version == env!("CARGO_PKG_VERSION").as_bytes() => {}
        (Tag::Ready, version) => return Err(broken(format!("it is of version {}; restart Kelvin", text(&version)))),
        (Tag::Broken, why) => return Err(Stop::Broken(text(&why))),
        _ => return Err(broken("it did not lock itself")),
    }
    send(&mut to, Tag::Request, request).map_err(ended)?;
    loop {
        let (tag, body) = receive(&mut from, REPLY_LIMIT).map_err(ended)?;
        match tag {
            Tag::Ask => match gate.answer(&body) {
                Some(bytes) => send(&mut to, Tag::Bytes, &bytes).map_err(ended)?,
                None => send(&mut to, Tag::Nothing, &[]).map_err(ended)?,
            },
            Tag::Done => {
                let reply = serde_json::from_slice(&body).map_err(broken)?;
                return if shape::sound(name, &reply) { Ok(reply) } else { Err(broken("its result is not complete")) };
            }
            Tag::Failed => return Err(Stop::Failed(serde_json::from_slice(&body).map_err(broken)?)),
            Tag::Broken => return Err(Stop::Broken(text(&body))),
            _ => return Err(broken("it sent an answer that Kelvin does not accept")),
        }
    }
}

impl Worker {
    pub fn installed() -> Result<Worker, IoError> {
        let here = std::env::current_exe()?;
        beside(&here).map(|program| Worker { program }).ok_or_else(|| IoError::new(format!("The program kelvin is not beside {}, so an agent cannot run a simulation. Install Kelvin again.", here.display())))
    }

    pub fn run(&self, request: &Request, project: &Path, limits: Limits, cancelled: &dyn Fn() -> bool) -> Result<Value, Stop> {
        let (gate, variables) = Gate::of_project(project);
        self.run_with(request, gate, &variables, limits, cancelled)
    }

    pub fn run_with(&self, request: &Request, mut gate: Gate, variables: &[(String, String)], limits: Limits, cancelled: &dyn Fn() -> bool) -> Result<Value, Stop> {
        let body = serde_json::to_vec(request).map_err(broken)?;
        let library = Ngspice::locate_with(None).map_err(|error| Stop::Broken(error.into()))?;
        if cancelled() {
            return Err(Stop::Cancelled);
        }
        let (done, answer) = channel();
        let (born, begun) = channel::<Child>();
        let (program, variables, name) = (self.program.clone(), variables.to_vec(), request.name.clone());
        std::thread::Builder::new()
            .name("kelvin-sim-worker".into())
            .spawn(move || {
                let result = spawn::start(&program, library.library(), &variables, limits.memory).map_err(broken).and_then(|(child, pipes)| match born.send(child) {
                    Ok(()) => exchange(pipes, &name, &body, &mut gate),
                    Err(_) => Err(Stop::Cancelled),
                });
                drop(done.send((result, gate.note())));
            })
            .map_err(broken)?;
        let mut running = Running { begun, child: None };
        let (result, note) = awaited(&answer, limits, cancelled, || running.child().is_some_and(|child| child.over(limits.memory)))?;
        let result = match (result, running.child()) {
            (Err(Stop::Broken(why)), Some(child)) => {
                child.kill();
                Err(if child.hit_memory(limits.memory) { broken(format!("it used more than {} MB of memory", limits.memory >> 20)) } else { Stop::Broken(why) })
            }
            (other, _) => other,
        };
        match result {
            Err(Stop::Failed(Value::Object(mut fields))) => {
                for key in ["refused", "cause"] {
                    if let Some(Value::String(said)) = fields.get_mut(key) {
                        said.push_str(&note);
                    }
                }
                Err(Stop::Failed(Value::Object(fields)))
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::{Read, Write};

    use serde_json::json;

    #[cfg(unix)]
    type Owned = std::os::fd::OwnedFd;
    #[cfg(windows)]
    type Owned = std::os::windows::io::OwnedHandle;

    fn frames(of: &[(Tag, &[u8])]) -> Vec<u8> {
        let mut bytes = Vec::new();
        of.iter().for_each(|(tag, body)| send(&mut bytes, *tag, body).unwrap());
        bytes
    }

    fn told(name: &str, worker_says: Vec<u8>, gate: &mut Gate) -> (Result<Value, Stop>, Vec<Tag>) {
        let ((from, mut worker_to), (mut worker_from, to)) = (io::pipe().unwrap(), io::pipe().unwrap());
        let saying = std::thread::spawn(move || drop(worker_to.write_all(&worker_says)));
        let heard = std::thread::spawn(move || {
            let mut all = Vec::new();
            worker_from.read_to_end(&mut all).unwrap();
            let mut left = all.as_slice();
            std::iter::from_fn(|| receive(&mut left, REPLY_LIMIT).ok()).map(|(tag, _)| tag).collect()
        });
        let pipes = Pipes { to: File::from(Owned::from(to)), from: File::from(Owned::from(from)) };
        let result = exchange(pipes, name, b"the request", gate);
        saying.join().unwrap();
        (result, heard.join().unwrap())
    }

    #[test]
    fn contract_a_worker_that_breaks_the_protocol_gets_no_file_and_gives_no_answer() {
        let folder = std::env::temp_dir().join(format!("kelvin-hostile-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("own.lib"), "own").unwrap();
        let own = folder.join("own.lib").display().to_string();
        let ready = || frames(&[(Tag::Ready, env!("CARGO_PKG_VERSION").as_bytes())]);
        let after = |more: &[u8]| [ready().as_slice(), more].concat();
        let too_long = |length: u32| [&[Tag::Done as u8][..], &length.to_le_bytes(), b"{}"].concat();
        let deep = "[".repeat(100_000);
        for (what, says, asked_for) in [
            ("nothing", Vec::new(), vec![]),
            ("an unknown tag", vec![99, 0, 0, 0, 0], vec![]),
            ("a question before the lock", frames(&[(Tag::Ask, own.as_bytes())]), vec![]),
            ("an answer before the lock", frames(&[(Tag::Done, b"{}")]), vec![]),
            ("another version", frames(&[(Tag::Ready, b"0.0.0"), (Tag::Done, b"{}")]), vec![]),
            ("the longest length", after(&too_long(u32::MAX)), vec![Tag::Request]),
            ("a length over the limit", after(&too_long(REPLY_LIMIT as u32 + 1)), vec![Tag::Request]),
            ("half a frame", after(&too_long(1000)), vec![Tag::Request]),
            ("half a head", after(&[Tag::Done as u8, 1]), vec![Tag::Request]),
            ("two locks", after(&ready()), vec![Tag::Request]),
            ("a frame of the editor", after(&frames(&[(Tag::Bytes, b"x"), (Tag::Done, b"{}")])), vec![Tag::Request]),
            ("an answer that is not JSON", after(&frames(&[(Tag::Done, b"\xff{")])), vec![Tag::Request]),
            ("a deep answer", after(&frames(&[(Tag::Done, deep.as_bytes())])), vec![Tag::Request]),
            ("a deep failure", after(&frames(&[(Tag::Failed, deep.as_bytes())])), vec![Tag::Request]),
        ] {
            let (said, heard) = told("sim.signals", says, &mut Gate::new(std::slice::from_ref(&folder), &[]));
            assert!(matches!(said, Err(Stop::Broken(_))), "{what}: {said:?}");
            assert_eq!(heard, asked_for, "{what}");
        }

        let long = "x".repeat(5000);
        let system = if cfg!(windows) { "C:\\Windows\\win.ini" } else { "/etc/hosts" };
        let asked = [system.as_bytes(), b"\xff\xfe", b"own.lib\0", long.as_bytes(), b"", own.as_bytes()].map(|name| (Tag::Ask, name));
        let signals = json!({ "command": ".op", "type": "OP", "signals": ["V(/out)"] });
        let (said, heard) = told("sim.signals", after(&[frames(&asked), frames(&[(Tag::Done, signals.to_string().as_bytes())])].concat()), &mut Gate::new(std::slice::from_ref(&folder), &[]));
        assert_eq!(said, Ok(signals));
        assert_eq!(heard, [Tag::Request, Tag::Nothing, Tag::Nothing, Tag::Nothing, Tag::Nothing, Tag::Nothing, Tag::Bytes]);
    }

    #[test]
    fn contract_an_incomplete_result_does_not_count_as_a_simulation() {
        let trace = json!({ "command": ".tran 1u 1m", "type": "TRAN", "signal": "V(/out)", "vector": "/out", "x_axis": "time", "y_unit": "V", "x": [0.0, 0.1], "y": [0.0, null] });
        let run = json!({
            "command": ".tran 1u 1m", "type": "TRAN", "analysis": "Transient", "plot": "tran1", "x_axis": "time", "netlist": "", "log": "",
            "vectors": ["time"], "signals": ["V(/out)"], "problems": [], "tuner_messages": [], "traces": [trace],
            "operating_points": [{ "signal": "V(/out)", "value": 3.0 }], "measurements": [{ "expr": "MAX V(/out)", "value": null }], "integrated_noise": [{ "vector": "onoise_total", "value": 1e-9 }],
        });
        let script = json!({ "command": ".op", "type": "OP", "ok": true, "problems": [], "operating_points": [{ "name": "V(/out)", "value": 3.0 }], "measurements": [], "traces": [{ "signal": "V(/out)", "points": [[0.0, 3.0]] }] });
        let answers = |name: &str, reply: &Value| {
            let says = frames(&[(Tag::Ready, env!("CARGO_PKG_VERSION").as_bytes()), (Tag::Done, reply.to_string().as_bytes())]);
            told(name, says, &mut Gate::new(&[], &[])).0
        };
        for (name, whole) in [("sim.trace", &trace), ("sim.run", &run), ("kelvin.sim.run", &script)] {
            assert_eq!(answers(name, whole).as_ref(), Ok(whole), "{name}");
            let fields = whole.as_object().unwrap();
            for key in fields.keys() {
                let mut short = whole.clone();
                short.as_object_mut().unwrap().remove(key);
                assert!(matches!(answers(name, &short), Err(Stop::Broken(_))), "{name} without {key}");
            }
        }
        for (name, whole, at, wrong) in [
            ("sim.trace", &trace, "/y", json!([0.0])),
            ("sim.trace", &trace, "/y", json!([0.0, "NaN"])),
            ("sim.run", &run, "/traces/0/y", json!([0.0])),
            ("sim.run", &run, "/operating_points/0", json!({ "signal": "V(/out)" })),
            ("kelvin.sim.run", &script, "/traces/0/points/0", json!([0.0, null])),
            ("kelvin.sim.run", &script, "", json!(7)),
        ] {
            let mut reply = whole.clone();
            *reply.pointer_mut(at).unwrap() = wrong;
            assert!(matches!(answers(name, &reply), Err(Stop::Broken(_))), "{name} {at}: {reply}");
        }
    }

    #[test]
    fn contract_an_answer_that_waits_after_the_deadline_or_a_cancel_is_not_taken() {
        let asked = |ago: u64, cancelled: bool| {
            let (say, answer) = channel();
            say.send((Ok(json!(1)), String::new())).unwrap();
            awaited(&answer, Limits::since(Instant::now() - Duration::from_secs(ago), Duration::from_secs(12), MEMORY), &|| cancelled, || false).map(|(result, _)| result)
        };
        assert_eq!(asked(1, false), Ok(Ok(json!(1))));
        assert!(matches!(asked(13, false), Err(Stop::Broken(why)) if why.contains("did not finish within 12 s")));
        assert_eq!(asked(1, true), Err(Stop::Cancelled));
    }
}
