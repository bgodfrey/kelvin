use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_ax::do_keys::kept_id;
use kelvin_ax::do_tool::renamed_flag;
use kelvin_engine::core::job::Job;
use serde_json::{Value, json};

use crate::mcp::ToolOutput;

const KEPT: usize = 8;
const KEPT_AFTER: Duration = Duration::from_secs(3);
const REPLY_BYTES: usize = 16 * 1024;
const STOP_PATIENCE: Duration = Duration::from_secs(10);
pub(crate) const WAIT_SECONDS: u64 = 45;
const STOP_IN_APP: &str = "this server is attached to the Kelvin app and cannot stop a call that runs there; to end the agent's session, use \"Stop the agent\" in the app (Ctrl+period, Cmd+period on a Mac)";

pub(crate) fn wait_of(arguments: &Value) -> Duration {
    Duration::from_secs(arguments["wait"].as_u64().unwrap_or_else(|| arguments["limit"].as_u64().unwrap_or(0).max(WAIT_SECONDS)).clamp(1, 300))
}

struct Finished {
    id: String,
    state: &'static str,
    left: String,
    reply: Result<ToolOutput, String>,
}

#[derive(Default)]
pub(crate) struct Jobs {
    last: u64,
    finished: VecDeque<Finished>,
    in_app: bool,
}

pub(crate) struct Running {
    id: String,
    started: Instant,
    job: Arc<Job>,
    waiters: Vec<(Value, Instant, Option<String>)>,
    in_app: bool,
}

fn ended(job: &Job, cancelled: bool) -> &'static str {
    if cancelled {
        "cancelled"
    } else if job.stopped_because().is_some() {
        "stopped"
    } else {
        "done"
    }
}

fn left_by(job: &Job, in_app: bool) -> String {
    if in_app && job.stopped_because().is_some() {
        return "by: client cancel; the app was asked to withdraw the call, and what it kept is not known here\n".to_owned();
    }
    let draft = job.draft_note().map_or_else(String::new, |note| format!("draft: {note}\n"));
    match job.stopped_because() {
        Some("discarded") => "by: discarded\ndraft: none; a discarded route leaves no recovery draft\n".to_owned(),
        Some(why) => format!("by: {why}\n{draft}"),
        None => String::new(),
    }
}

fn kept_reply(reply: Result<ToolOutput, String>) -> Result<ToolOutput, String> {
    let cut = |mut text: String| {
        if text.len() > REPLY_BYTES {
            text.truncate(text.floor_char_boundary(REPLY_BYTES));
            text.push_str("\n(cut; ask again with a narrower call)");
        }
        text
    };
    reply.map(|out| ToolOutput { text: cut(out.text), png_base64: out.png_base64 }).map_err(cut)
}

pub(crate) fn noted(reply: Result<ToolOutput, String>, note: Option<String>) -> Result<ToolOutput, String> {
    let Some(note) = note else { return reply };
    reply.map(|out| ToolOutput { text: format!("{}\n{note}", out.text), png_base64: out.png_base64 }).map_err(|text| format!("{text}\n{note}"))
}

fn stop_flags(arguments: &Value) -> Result<(bool, Option<String>), String> {
    if let Some(key) = arguments.as_object().into_iter().flat_map(|map| map.keys()).find(|key| !matches!(key.as_str(), "job" | "stop" | "drop_copper" | "discard" | "wait" | "why" | "replace_missing")) {
        return Err(format!("do: {key} cannot accompany a running job. Use job, wait, stop or drop_copper. The job was not touched."));
    }
    if let Some(wait) = arguments.get("wait") && !wait.as_u64().is_some_and(|seconds| seconds > 0) {
        return Err("do: wait takes whole positive seconds. The job was not touched.".to_owned());
    }
    let (drop_copper, deprecated) = renamed_flag(arguments, "drop_copper", "discard")?;
    if !matches!(arguments["stop"], Value::Null | Value::Bool(_)) {
        return Err(format!("do: stop takes true or false, not {}; the job was not touched", arguments["stop"]));
    }
    if drop_copper && arguments["stop"] != json!(true) {
        return Err("do: drop_copper goes with stop: true; the job was not touched".to_owned());
    }
    if !matches!(arguments["replace_missing"], Value::Null | Value::Bool(false)) {
        return Err("do: replace_missing goes with create: true; the job was not touched".to_owned());
    }
    Ok((drop_copper, deprecated))
}

impl Jobs {
    pub(crate) fn new(stops_jobs: bool) -> Jobs {
        Jobs { in_app: !stops_jobs, ..Jobs::default() }
    }

    fn next_id(&mut self) -> String {
        self.last += 1;
        format!("j{}", self.last)
    }

    fn keep(&mut self, finished: Finished) {
        if self.finished.len() == KEPT {
            self.finished.pop_front();
        }
        self.finished.push_back(finished);
    }

    pub(crate) fn detach(&mut self, started: Instant, job: Arc<Job>) -> Running {
        Running { id: self.next_id(), started, job, waiters: Vec::new(), in_app: self.in_app }
    }

    pub(crate) fn file(&mut self, running: Running, reply: Result<ToolOutput, String>) -> Vec<(Value, Result<ToolOutput, String>)> {
        let (state, left) = (ended(&running.job, false), left_by(&running.job, running.in_app));
        self.keep(Finished { id: running.id.clone(), state, left, reply: kept_reply(reply) });
        running.waiters.into_iter().map(|(request, _, note)| (request, noted(self.answer(&running.id), note))).collect()
    }

    pub(crate) fn notable(&mut self, started: Instant, job: &Job, cancelled: bool, reply: Result<ToolOutput, String>) -> Result<ToolOutput, String> {
        let state = ended(job, cancelled);
        if state == "done" && started.elapsed() < KEPT_AFTER {
            return reply;
        }
        let id = self.next_id();
        let line = format!("job: {id}\n");
        self.keep(Finished { id, state, left: left_by(job, self.in_app), reply: kept_reply(reply.clone()) });
        reply.map(|out| ToolOutput { text: format!("{line}{}", out.text), png_base64: out.png_base64 }).map_err(|text| format!("{line}{text}"))
    }

    pub(crate) fn completed_reply(&self, id: &str, arguments: &Value) -> Result<ToolOutput, String> {
        let (drop_copper, note) = stop_flags(arguments)?;
        if drop_copper || arguments["stop"] == true {
            return Err(format!("Job {id} is not running. Nothing was stopped or dropped. Request the result with job alone."));
        }
        noted(self.answer(id), note)
    }

    pub(crate) fn answer(&self, id: &str) -> Result<ToolOutput, String> {
        let Some(finished) = self.finished.iter().find(|finished| finished.id == id) else {
            let held: Vec<&str> = self.finished.iter().map(|finished| finished.id.as_str()).collect();
            return Err(format!("no job {id}; {}", if held.is_empty() { "no job is held".to_owned() } else { format!("the jobs held are {}", held.join(", ")) }));
        };
        let head = format!("job: {id}\nstate: {}\n{}", finished.state, finished.left);
        match &finished.reply {
            Ok(out) => Ok(ToolOutput { text: format!("{head}{}", out.text), png_base64: out.png_base64.clone() }),
            Err(text) => Err(format!("{head}{text}")),
        }
    }
}

impl Running {
    fn phase(&self) -> String {
        let (done, total) = self.job.progress();
        if total > 0 { format!("{} {done} of {total}", self.job.label()) } else { "working".to_owned() }
    }

    pub(crate) fn status(&self) -> ToolOutput {
        let id = &self.id;
        let none = if self.job.history().is_empty() { "" } else { "checkpoint: none yet; a stop now keeps the board as it was before this route\n" };
        let draft = self.job.draft_note().map_or_else(String::new, |note| format!("draft: {note}\n"));
        let checkpoint = self.job.latest().map_or_else(|| none.to_owned(), |snapshot| {
            let state = if snapshot.unfilled { "preview, zones not filled" } else { "checked" };
            format!(
                "checkpoint: {} routed, {} vias, {} ms, {state}\n",
                snapshot.routed, snapshot.vias, snapshot.elapsed_ms
            )
        });
        let stop = if self.in_app { STOP_IN_APP.to_owned() } else { format!("do {{job: \"{id}\", stop: true}} stops it and keeps what is checked") };
        ToolOutput {
            text: format!(
                "job: {id}\nstate: running\nphase: {}\nelapsed: {} s\n{checkpoint}{draft}busy: waits return after at most 300 s. The job keeps running.\nnext: do {{job: \"{id}\", wait: 120}} waits; {stop}",
                self.phase(),
                self.started.elapsed().as_secs()
            ),
            png_base64: Vec::new(),
        }
    }

    fn busy(&self) -> String {
        let id = &self.id;
        let stop = if self.in_app { format!("; {STOP_IN_APP}") } else { format!(", or {{job: \"{id}\", stop: true}}") };
        format!("the design is busy with job {id} ({}); do {{job: \"{id}\", wait: 60}} to wait{stop}", self.phase())
    }

    pub(crate) fn take_call(&mut self, jobs: &Jobs, request: Value, name: &str, arguments: &Value) -> Option<(Value, Result<ToolOutput, String>)> {
        let wanted = (name == "do").then(|| arguments["job"].as_str()).flatten();
        let Some(wanted) = wanted else { return Some((request, Err(self.busy()))) };
        let (drop_copper, deprecated) = match stop_flags(arguments) {
            Ok(flags) => flags,
            Err(error) => return Some((request, Err(error))),
        };
        if wanted != self.id {
            if drop_copper {
                return Some((request, Err(format!("job {wanted} is not the running job, so nothing was stopped or dropped; job {} runs", self.id))));
            }
            if kept_id(wanted) {
                let id = &self.id;
                return Some((request, Err(format!("the design is busy with job {id} ({}); do {{job: \"{id}\"}} waits for it, then do {{job: \"{wanted}\", from: n}} reads the kept result", self.phase()))));
            }
            return Some((request, jobs.answer(wanted)));
        }
        if self.in_app && arguments["stop"] == json!(true) {
            let id = &self.id;
            return Some((request, Err(format!("job {id} was not stopped and nothing was dropped: {STOP_IN_APP}. do {{job: \"{id}\", wait: 120}} waits for the reply"))));
        }
        let patience = if arguments["stop"] == json!(true) {
            if drop_copper {
                self.job.discard();
            } else {
                self.job.cancel();
            }
            STOP_PATIENCE
        } else {
            wait_of(arguments)
        };
        self.waiters.push((request, Instant::now() + patience, deprecated));
        None
    }

    pub(crate) fn overdue(&mut self) -> Vec<(Value, Result<ToolOutput, String>)> {
        let now = Instant::now();
        let (overdue, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiters).into_iter().partition(|(_, deadline, _)| *deadline <= now);
        self.waiters = waiting;
        overdue.into_iter().map(|(request, _, note)| (request, noted(Ok(self.status()), note))).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, PipeWriter, Write};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use crate::mcp::{Hints, Recover, Tool, ToolOutput, serve};

    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct Client {
        input: PipeWriter,
        output: Written,
        last: u64,
    }

    impl Client {
        fn send(&mut self, method: &str, params: Value) -> u64 {
            self.last += 1;
            writeln!(self.input, "{}", json!({ "jsonrpc": "2.0", "id": self.last, "method": method, "params": params })).unwrap();
            self.last
        }

        fn reply(&self, id: u64) -> Value {
            let deadline = Instant::now() + Duration::from_secs(120);
            loop {
                let text = String::from_utf8(self.output.0.lock().unwrap().clone()).unwrap();
                if let Some(reply) = text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).find(|reply| reply["id"] == id) {
                    return reply;
                }
                assert!(Instant::now() < deadline, "no reply to {id}: {text}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn call(&mut self, name: &str, arguments: Value) -> (String, bool) {
            let id = self.send("tools/call", json!({ "name": name, "arguments": arguments }));
            let reply = self.reply(id);
            (reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_owned(), reply["result"]["isError"] == true)
        }
    }

    fn against<S: Recover + Send>(session: &mut S, tools: &[Tool<S>], script: impl FnOnce(&mut Client)) {
        let (reader, input) = std::io::pipe().unwrap();
        let output = Written::default();
        let written = output.clone();
        std::thread::scope(|scope| {
            scope.spawn(move || serve(session, tools, "", BufReader::new(reader), written).unwrap());
            let mut client = Client { input, output, last: 0 };
            script(&mut client);
        });
    }

    struct Held {
        release: std::sync::mpsc::Receiver<()>,
    }

    impl Recover for Held {
        fn recover(&mut self) {}
    }

    fn held(session: &mut Held, _: &str, arguments: Value) -> Result<ToolOutput, String> {
        if arguments["block"] == true {
            session.release.recv_timeout(Duration::from_secs(60)).map_err(|error| error.to_string())?;
        }
        Ok(ToolOutput { text: "answer: 42".to_owned(), png_base64: Vec::new() })
    }

    fn held_tools() -> [Tool<Held>; 2] {
        ["do", "search"].map(|name| Tool { name: name.to_owned(), title: "", description: String::new(), input_schema: json!({ "type": "object" }), hints: Hints::unspecified(), call: held })
    }

    #[test]
    fn a_call_that_outlasts_wait_returns_a_job_and_the_next_poll_gets_the_reply() {
        let (release, released) = std::sync::mpsc::channel();
        against(&mut Held { release: released }, &held_tools(), |client| {
            let (early, failed) = client.call("do", json!({ "block": true, "wait": 1 }));
            assert!(!failed && early.starts_with("job: j1\nstate: running\n"), "{early}");
            let (busy, failed) = client.call("search", json!({}));
            assert!(failed && busy.starts_with("the design is busy with job j1"), "{busy}");
            let ping = client.send("ping", json!({}));
            assert_eq!(client.reply(ping)["result"], json!({}));
            let listed = client.send("tools/list", json!({}));
            assert_eq!(client.reply(listed)["result"]["tools"].as_array().map(Vec::len), Some(2));
            let (still, _) = client.call("do", json!({ "job": "j1", "wait": 1 }));
            assert!(still.contains("state: running"), "{still}");
            release.send(()).unwrap();
            let (done, failed) = client.call("do", json!({ "job": "j1", "wait": 30 }));
            assert!(!failed && done == "job: j1\nstate: done\nanswer: 42", "{done}");
            assert_eq!(client.call("do", json!({ "job": "j1" })).0, done, "the reply is kept");
        });
    }

    fn crossed_board(name: &str, nets: usize) -> PathBuf {
        let dir = crate::replay::scratch(name);
        let pad = |x: f64, y: f64, net: usize, side: usize| {
            format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"cccccccc-{side:04}-4000-8000-{net:012}\") (at {x} {y}) (property \"Reference\" \"P{net}_{side}\" (at 0 -1 0) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15)))) (pad \"1\" smd circle (at 0 0) (size 0.8 0.8) (layers \"F.Cu\") (net \"N{net}\") (uuid \"dddddddd-{side:04}-4000-8000-{net:012}\")))\n")
        };
        let pads: String = (0..nets).map(|net| pad(100.0 + net as f64 * 1.5, 100.0, net, 1) + &pad(100.0 + (nets - 1 - net) as f64 * 1.5, 130.0, net, 2)).collect();
        let board = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n(gr_rect (start 90 90) (end {} 140) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\"))\n{pads})\n", 110.0 + nets as f64 * 1.5);
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
        dir.join("t.kicad_pro")
    }

    fn opened(client: &mut Client, project: &Path) {
        let (reply, failed) = client.call("open", json!({ "path": project }));
        assert!(!failed, "{reply}");
    }

    #[test]
    fn an_attached_stop_is_refused_and_never_reported_as_done() {
        for args in [json!({ "job": "j1", "stop": true }), json!({ "job": "j1", "stop": true, "drop_copper": true }), json!({ "job": "j1", "stop": true, "discard": true })] {
            let job = Arc::new(kelvin_engine::core::job::Job::default());
            let mut jobs = super::Jobs::new(false);
            let mut running = jobs.detach(Instant::now(), job.clone());
            let refused = match running.take_call(&jobs, json!(1), "do", &args) {
                Some((_, Err(refused))) => refused,
                _ => panic!("an attached stop was taken: {args}"),
            };
            assert!(refused.contains("was not stopped and nothing was dropped") && refused.contains("Stop the agent"), "{refused}");
            assert_eq!(job.stopped_because(), None, "{args}");
            for said in [running.status().text, running.busy()] {
                assert!(said.contains("Stop the agent") && !said.contains("stop: true"), "{said}");
            }
            jobs.file(running, Ok(ToolOutput { text: "routed".to_owned(), png_base64: Vec::new() }));
            let kept = jobs.answer("j1").map(|out| out.text).unwrap_or_default();
            assert_eq!(kept, "job: j1\nstate: done\nrouted", "{args}");
        }
    }

    #[test]
    fn a_cancelled_attached_call_is_never_reported_as_discarded() {
        let job = kelvin_engine::core::job::Job::default();
        job.discard();
        let mut jobs = super::Jobs::new(false);
        let reply = Ok(ToolOutput { text: "cancelled by the client".to_owned(), png_base64: Vec::new() });
        assert!(jobs.notable(Instant::now(), &job, true, reply).is_ok());
        let kept = jobs.answer("j1").map(|out| out.text).unwrap_or_default();
        assert!(kept.contains("state: cancelled\nby: client cancel") && kept.contains("is not known here") && !kept.contains("discarded"), "{kept}");
    }

    #[test]
    fn stop_on_a_job_ends_the_router_and_keeps_the_routed_part() {
        let project = crossed_board("jobs-stop", 60);
        against(&mut crate::session::Session::new(None), &crate::surface::tools(), |client| {
            opened(client, &project);
            let (mut running, _) = client.call("do", json!({ "code": "kelvin.apply('board.autoroute', {}); return kelvin.find({kind: 'track'}).matches", "wait": 1, "limit": 900, "verify": "none" }));
            let reached = |reply: &str| reply.lines().find_map(|line| line.strip_prefix("phase: Routing ")?.split(' ').next()?.parse::<u32>().ok());
            loop {
                assert!(running.starts_with("job: j1\nstate: running\n"), "{running}");
                assert!(running.len() <= 2048, "{running}");
                if reached(&running).is_some_and(|connection| connection > 2) && running.contains("checkpoint: ") {
                    assert!(running.contains("ms, checked"), "{running}");
                    break;
                }
                running = client.call("do", json!({ "job": "j1", "wait": 1 })).0;
            }
            let (mut stopped, mut failed) = client.call("do", json!({ "job": "j1", "stop": true }));
            while stopped.starts_with("job: j1\nstate: running\n") {
                (stopped, failed) = client.call("do", json!({ "job": "j1", "wait": 30 }));
            }
            assert!(!failed && stopped.starts_with("job: j1\nstate: stopped\n"), "{stopped}");
            assert!(stopped.contains("stopped: stopped") && stopped.contains("connections not tried"), "{stopped}");
            assert!(stopped.contains("kelvin.apply('board.autoroute', {continue_id: 'c_") && !stopped.contains("{nets: ["), "{stopped}");
            let (kept, _) = client.call("do", json!({ "code": "return kelvin.find({kind: 'track'}).matches", "verify": "none" }));
            assert!(!kept.contains("result: 0"), "{kept}");
        });
    }

}
