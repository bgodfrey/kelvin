use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kelvin_engine::core::job::Job;
use serde_json::{Value, json};

use crate::jobs::{self, Jobs};

mod catalog;
mod queue;
pub(crate) use catalog::PAGE_KEY;

const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

#[cfg(not(test))]
const PROGRESS_TICK: Duration = Duration::from_secs(2);
#[cfg(test)]
const PROGRESS_TICK: Duration = Duration::from_millis(50);

pub struct Tool<S> {
    pub name: String,
    pub title: &'static str,
    pub description: String,
    pub input_schema: Value,
    pub hints: Hints,
    pub call: fn(&mut S, &str, Value) -> Result<ToolOutput, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Hints {
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

impl Hints {
    pub const fn unspecified() -> Hints {
        Hints { read_only: false, destructive: true, idempotent: false, open_world: true }
    }
}

#[derive(Clone, Default)]
pub struct ToolOutput {
    pub text: String,
    pub png_base64: Vec<String>,
}

impl ToolOutput {
    pub fn json(value: Value) -> ToolOutput {
        ToolOutput { text: value.to_string(), png_base64: Vec::new() }
    }
}

pub trait Recover {
    fn recover(&mut self);
    fn canceller(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        None
    }
    fn begin_call(&mut self) -> Arc<Job> {
        Arc::new(Job::default())
    }
    fn keeps_drafts(&self) -> bool {
        false
    }
    fn revision(&self) -> u64 {
        0
    }
    fn store_late_note(&mut self, _note: String) {}
    fn take_late_note(&mut self) -> Option<String> {
        None
    }
    fn stops_jobs(&self) -> bool {
        true
    }
    fn explain(&self, error: String) -> String {
        error
    }
}

fn called<S: Recover>(session: &mut S, tool: &Tool<S>, arguments: Value) -> Result<ToolOutput, String> {
    let cut = tool.name == "do" && arguments["why"].as_str().is_some_and(|why| why.chars().nth(kelvin_ax::do_tool::WHY_MAX).is_some());
    let reply = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (tool.call)(session, &tool.name, arguments))).unwrap_or_else(|panic| {
        session.recover();
        let cause = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or("no message");
        Err(format!("Kelvin failed inside {}: {cause}. The design that this server held was closed without a save; open it again", tool.name))
    });
    let reply = reply.map_err(|error| session.explain(error));
    crate::jobs::noted(reply, cut.then(|| format!("why was shortened to {} characters for the activity line", kelvin_ax::do_tool::WHY_MAX)))
}

enum Incoming {
    Line(String),
    TooLarge,
    InvalidUtf8,
}

pub fn serve<S: Recover + Send>(session: &mut S, tools: &[Tool<S>], instructions: &str, input: impl BufRead + Send, output: impl Write) -> std::io::Result<()> {
    let (send, lines) = std::sync::mpsc::channel::<std::io::Result<Incoming>>();
    let mut outcome = Ok(());
    std::thread::scope(|scope| {
        let owner = std::thread::current();
        scope.spawn(move || {
            let mut input = input;
            loop {
                let mut buffer: Vec<u8> = Vec::new();
                let mut too_large = false;
                let mut at_eof = false;
                let mut lined = false;
                while !lined {
                    let available = match input.fill_buf() {
                        Ok(available) => available,
                        Err(error) => {
                            let _ = send.send(Err(error));
                            owner.unpark();
                            return;
                        }
                    };
                    if available.is_empty() {
                        at_eof = true;
                        break;
                    }
                    let newline = available.iter().position(|&byte| byte == b'\n');
                    let take = newline.map_or(available.len(), |at| at + 1);
                    if !too_large && buffer.len() + take > kelvin_ax::attach::MAX_LINE_BYTES {
                        too_large = true;
                        buffer.clear();
                    }
                    if !too_large {
                        buffer.extend_from_slice(&available[..take]);
                    }
                    lined = newline.is_some();
                    input.consume(take);
                }
                if at_eof && buffer.is_empty() && !too_large {
                    break;
                }
                let item = if too_large {
                    Incoming::TooLarge
                } else {
                    match std::str::from_utf8(&buffer) {
                        Err(_) => Incoming::InvalidUtf8,
                        Ok(text) => Incoming::Line(text.to_owned()),
                    }
                };
                if send.send(Ok(item)).is_err() {
                    break;
                }
                owner.unpark();
            }
        });
        outcome = run(session, tools, instructions, &lines, output);
    });
    outcome
}

fn progress_note(job: &Job, called: Instant, token: &Value, next_tick: &mut Duration) -> Option<Value> {
    let elapsed = called.elapsed();
    if token.is_null() || elapsed < *next_tick {
        return None;
    }
    *next_tick += PROGRESS_TICK;
    let (done, total) = job.progress();
    let base = if total > 0 { format!("{} {done} of {total}", job.label()) } else { job.label().to_string() };
    let message = format!("{base} ({} s)", elapsed.as_secs());
    let millis = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    Some(json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": token.clone(), "progress": millis, "message": message } }))
}

fn write_line(output: &mut impl Write, value: &Value) -> std::io::Result<()> {
    writeln!(output, "{value}")?;
    output.flush()
}

fn parsed(incoming: Incoming) -> Option<Result<Value, Value>> {
    let line = match incoming {
        Incoming::Line(line) => line,
        Incoming::TooLarge => return Some(Err(error_response(Value::Null, -32600, "request too large"))),
        Incoming::InvalidUtf8 => return Some(Err(error_response(Value::Null, -32700, "the request is not valid UTF-8"))),
    };
    if line.trim().is_empty() {
        return None;
    }
    Some(serde_json::from_str(&line).map_err(|error| error_response(Value::Null, -32700, &error.to_string())))
}

fn items(message: &Value) -> &[Value] {
    message.as_array().map_or(std::slice::from_ref(message), Vec::as_slice)
}

fn each(message: &Value, reply: impl FnMut(&Value) -> Option<Value>) -> Option<Value> {
    let mut replies = items(message).iter().filter_map(reply);
    if !message.is_array() {
        return replies.next();
    }
    let replies: Vec<Value> = replies.collect();
    (!replies.is_empty()).then_some(Value::Array(replies))
}

fn run<S: Recover + Send>(session: &mut S, tools: &[Tool<S>], instructions: &str, lines: &std::sync::mpsc::Receiver<std::io::Result<Incoming>>, mut output: impl Write) -> std::io::Result<()> {
    let mut queue = queue::Queue::default();
    let mut jobs = Jobs::new(session.stops_jobs());
    loop {
        if !queue.is_empty() {
            while let Ok(incoming) = lines.try_recv() {
                let reply = match parsed(incoming?) {
                    Some(Ok(message)) => queue.admit(tools, message),
                    Some(Err(reply)) => Some(reply),
                    None => None,
                };
                if let Some(reply) = reply {
                    write_line(&mut output, &reply)?;
                }
            }
        }
        let request = match queue.pop() {
            Some(request) => request,
            None => {
                let incoming = match lines.try_recv() {
                    Ok(incoming) => incoming,
                    Err(_) => {
                        queue.reopen();
                        match lines.recv() {
                            Ok(incoming) => incoming,
                            Err(_) => return Ok(()),
                        }
                    }
                };
                match parsed(incoming?) {
                    Some(Ok(request)) => request,
                    Some(Err(reply)) => {
                        write_line(&mut output, &reply)?;
                        continue;
                    }
                    None => continue,
                }
            }
        };
        if request["method"].as_str() == Some("tools/call") && request.get("id").is_some() {
            let id = request["id"].clone();
            let name = request["params"]["name"].as_str().unwrap_or_default();
            let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
                if let Some(response) = handle_message(session, tools, instructions, &request) {
                    write_line(&mut output, &response)?;
                }
                continue;
            };
            let arguments = request["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
            if tool.name == "do" && let Some(wanted) = arguments["job"].as_str() && !kelvin_ax::do_keys::kept_id(wanted) {
                write_line(&mut output, &call_response(&id, jobs.completed_reply(wanted, &arguments)))?;
                continue;
            }
            let job = session.begin_call();
            if session.keeps_drafts() && tool.name != "preview" && arguments["preview"] != true {
                job.keep_drafts();
            }
            if tool.name == "do" && (arguments["code"].is_string() || arguments["plan"].is_array()) {
                job.bound(Duration::from_secs(arguments["limit"].as_u64().unwrap_or(kelvin_ax::do_tool::LIMIT_SECONDS).clamp(1, 900)));
            }
            let wait = (tool.name == "do").then(|| jobs::wait_of(&arguments));
            let mut detached: Option<jobs::Running> = None;
            let called_at = Instant::now();
            let revision = session.revision();
            let progress_token = request["params"]["_meta"]["progressToken"].clone();
            let call_label = match &id {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            let canceller = session.canceller();
            let cancelled = Arc::new(AtomicBool::new(false));
            let flag = cancelled.clone();
            let finished = AtomicBool::new(false);
            let (answer, input_error, output_error) = std::thread::scope(|scope| {
                let session = &mut *session;
                let owner = std::thread::current();
                let done = &finished;
                let worker = scope.spawn(move || {
                    let result = called(session, tool, arguments);
                    done.store(true, Ordering::Release);
                    owner.unpark();
                    result
                });
                let complete = || finished.load(Ordering::Acquire) || worker.is_finished();
                let mut next_tick = PROGRESS_TICK;
                let mut input_error: Option<std::io::Error> = None;
                let mut output_error: Option<std::io::Error> = None;
                while !complete() {
                    match lines.try_recv() {
                        Ok(Ok(incoming)) => {
                            let replies: Vec<Value> = match parsed(incoming) {
                                None => Vec::new(),
                                Some(Err(reply)) => vec![reply],
                                Some(Ok(next)) => match &mut detached {
                                    Some(running) if next["method"] != "ping" => each(&next, |item| answer_beside(running, &jobs, tools, item)).into_iter().collect(),
                                    None if next["method"] == "notifications/cancelled" && next["params"]["requestId"] == id => {
                                        if flag.swap(true, Ordering::SeqCst) {
                                            Vec::new()
                                        } else {
                                            job.discard();
                                            if let Some(cancel) = &canceller {
                                                cancel();
                                            }
                                            if tool.hints.read_only { Vec::new() } else { queue.refuse_writes(tools, &call_label) }
                                        }
                                    }
                                    _ => queue.admit(tools, next).into_iter().collect(),
                                },
                            };
                            if let Some(error) = replies.iter().find_map(|reply| write_line(&mut output, reply).err()) {
                                output_error = Some(error);
                                break;
                            }
                        }
                        Ok(Err(error)) => {
                            input_error = Some(error);
                            break;
                        }
                        Err(_) => {
                            std::thread::park_timeout(Duration::from_millis(20));
                            if complete() {
                                break;
                            }
                            if detached.is_none() && let Some(note) = progress_note(&job, called_at, &progress_token, &mut next_tick) && let Err(error) = write_line(&mut output, &note) {
                                output_error = Some(error);
                                break;
                            }
                        }
                    }
                    let mut due: Vec<Value> = Vec::new();
                    match &mut detached {
                        Some(running) => due.extend(running.overdue().into_iter().map(|(request, reply)| call_response(&request, reply))),
                        None if wait.is_some_and(|wait| called_at.elapsed() >= wait) && !flag.load(Ordering::SeqCst) && !complete() => {
                            let mut running = jobs.detach(called_at, job.clone());
                            due.push(call_response(&id, Ok(running.status())));
                            for message in queue.take() {
                                due.extend(each(&message, |item| answer_beside(&mut running, &jobs, tools, item)));
                            }
                            detached = Some(running);
                        }
                        None => {}
                    }
                    if let Some(error) = due.iter().find_map(|reply| write_line(&mut output, reply).err()) {
                        output_error = Some(error);
                        break;
                    }
                }
                let answer = worker.join().unwrap_or_else(|_| Err("the call did not finish".to_string()));
                (answer, input_error, output_error)
            });
            if job.discarded() {
                job.retract_draft();
            }
            if let Some(error) = output_error {
                return Err(error);
            }
            if cancelled.load(Ordering::SeqCst) && detached.is_none() && session.revision() != revision {
                session.store_late_note(format!("call {call_label} was cancelled after it had changed the design; the change is still there. do {{undo: \"undo\"}} takes it back"));
            }
            let cancelled = cancelled.load(Ordering::SeqCst);
            let named = matches!(tool.name.as_str(), "do" | "open");
            let late = (named && !cancelled).then(|| session.take_late_note()).flatten();
            let answer = match late {
                Some(note) => answer.map(|out| ToolOutput { text: format!("{note}\n{}", out.text), ..out }).map_err(|message| format!("{note}\n{message}")),
                None => answer,
            };
            if let Some(running) = detached {
                for (request, reply) in jobs.file(running, answer) {
                    write_line(&mut output, &call_response(&request, reply))?;
                }
            } else {
                let answer = if tool.name == "do" { jobs.notable(called_at, &job, cancelled, answer) } else { answer };
                if !cancelled {
                    write_line(&mut output, &call_response(&id, answer))?;
                }
            }
            if let Some(error) = input_error {
                return Err(error);
            }
            continue;
        }
        if let Some(response) = handle_message(session, tools, instructions, &request) {
            write_line(&mut output, &response)?;
        }
    }
}

fn call_response(id: &Value, reply: Result<ToolOutput, String>) -> Value {
    let result = match reply {
        Ok(out) => tool_result(out),
        Err(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
    };
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn list_response<S>(id: Value, tools: &[Tool<S>], params: &Value) -> Value {
    match catalog::listed(tools, params) {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(message) => error_response(id, -32602, &message),
    }
}

fn unknown_response<S>(id: Value, tools: &[Tool<S>], name: &str) -> Value {
    call_response(&id, Err(catalog::unknown(tools, name)))
}

fn answer_beside<S>(running: &mut jobs::Running, jobs: &Jobs, tools: &[Tool<S>], message: &Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    match message["method"].as_str() {
        Some("tools/list") => Some(list_response(id, tools, &message["params"])),
        Some("tools/call") => {
            let name = message["params"]["name"].as_str().unwrap_or_default();
            if name.is_empty() {
                return Some(error_response(id, -32602, &catalog::unnamed(tools, &message["params"])));
            }
            if !tools.iter().any(|tool| tool.name == name) {
                return Some(unknown_response(id, tools, name));
            }
            running.take_call(jobs, id, name, &message["params"]["arguments"]).map(|(request, reply)| call_response(&request, reply))
        }
        _ => Some(error_response(id, -32601, "only tools/list, tools/call and ping are answered while a job runs")),
    }
}

fn handle_message<S: Recover>(session: &mut S, tools: &[Tool<S>], instructions: &str, message: &Value) -> Option<Value> {
    match message {
        Value::Array(batch) => {
            if batch.is_empty() {
                return Some(error_response(Value::Null, -32600, "empty batch"));
            }
            each(message, |item| handle(session, tools, instructions, item))
        }
        single => handle(session, tools, instructions, single),
    }
}

fn handle<S: Recover>(session: &mut S, tools: &[Tool<S>], instructions: &str, request: &Value) -> Option<Value> {
    let method = request["method"].as_str().unwrap_or_default();
    let params = &request["params"];
    let id = request.get("id").cloned()?;
    let result = match method {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or_default();
            let version = PROTOCOL_VERSIONS.iter().find(|v| **v == requested).unwrap_or(&PROTOCOL_VERSIONS[0]);
            let mut reply = json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "kelvin", "version": env!("CARGO_PKG_VERSION") },
            });
            if !instructions.is_empty() {
                reply["instructions"] = json!(instructions);
            }
            reply
        }
        "ping" => json!({}),
        "tools/list" => return Some(list_response(id, tools, params)),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if name.is_empty() {
                return Some(error_response(id, -32602, &catalog::unnamed(tools, params)));
            }
            let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
                return Some(unknown_response(id, tools, name));
            };
            let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match called(session, tool, arguments) {
                Ok(out) => tool_result(out),
                Err(message) => json!({ "content": [{ "type": "text", "text": message }], "isError": true }),
            }
        }
        _ => return Some(error_response(id, -32601, &format!("method not found: {method:.80}. Use initialize, ping, tools/list or tools/call"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

pub(crate) fn list_entry<S>(tool: &Tool<S>) -> Value {
    let mut entry = json!({ "name": tool.name, "description": tool.description, "inputSchema": tool.input_schema });
    if !tool.title.is_empty() {
        entry["title"] = json!(tool.title);
    }
    let hints = tool.hints;
    let mut annotations = json!({});
    if hints.read_only {
        annotations["readOnlyHint"] = json!(true);
    }
    if !hints.destructive {
        annotations["destructiveHint"] = json!(false);
    }
    if hints.idempotent {
        annotations["idempotentHint"] = json!(true);
    }
    if !hints.open_world {
        annotations["openWorldHint"] = json!(false);
    }
    if !annotations.as_object().is_none_or(|fields| fields.is_empty()) {
        entry["annotations"] = annotations;
    }
    entry
}

fn tool_result(out: ToolOutput) -> Value {
    let mut content: Vec<Value> = Vec::new();
    if !out.text.is_empty() {
        content.push(json!({ "type": "text", "text": out.text }));
    }
    for png in out.png_base64 {
        content.push(json!({ "type": "image", "data": png, "mimeType": "image/png" }));
    }
    json!({ "content": content, "isError": false })
}

fn error_response(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_schema() -> Value {
        json!({ "type": "object", "properties": { "by": { "type": "integer" } }, "required": ["by"] })
    }

    fn add(total: &mut i64, _: &str, arguments: Value) -> Result<ToolOutput, String> {
        let by = arguments["by"].as_i64().ok_or("`by` must be an integer")?;
        *total += by;
        Ok(ToolOutput { text: format!("total: {total}"), png_base64: vec![kelvin_ax::ax::base64(&[1, 2, 3, 4])] })
    }

    impl Recover for i64 {
        fn recover(&mut self) {
            *self = 0;
        }
    }

    fn fails(_: &mut i64, _: &str, _: Value) -> Result<ToolOutput, String> {
        panic!("a broken invariant")
    }

    #[test]
    fn a_tool_that_panics_is_an_error_reply_and_the_server_goes_on() {
        let tool = |name: &str, call| Tool { name: name.to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call };
        let tools = [tool("fails", fails), tool("add", add)];
        let input = [r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"fails"}}"#, r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"add","arguments":{"by":5}}}"#].join("\n");
        let (mut total, mut output) = (7, Vec::new());
        serve(&mut total, &tools, "", input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(replies[0]["result"]["isError"], true);
        assert!(replies[0]["result"]["content"][0]["text"].as_str().unwrap().contains("a broken invariant"));
        assert_eq!(replies[1]["result"]["content"][0]["text"], "total: 5");
    }

    struct Blocker {
        started: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    }

    impl Recover for Blocker {
        fn recover(&mut self) {}
    }

    fn blocks(session: &mut Blocker, _: &str, _: Value) -> Result<ToolOutput, String> {
        let _ = session.started.send(());
        let _ = session.release.recv();
        Ok(ToolOutput { text: "unblocked".to_string(), png_base64: Vec::new() })
    }

    struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Shared {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct CallSession {
        held: Option<Arc<Job>>,
        shared: Arc<std::sync::Mutex<Option<Arc<Job>>>>,
        counter: u64,
        late_note: Option<String>,
        started: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    }

    impl Recover for CallSession {
        fn recover(&mut self) {
            self.counter = 0;
        }

        fn begin_call(&mut self) -> Arc<Job> {
            let job = Arc::new(Job::default());
            *self.shared.lock().unwrap() = Some(job.clone());
            self.held = Some(job.clone());
            job
        }

        fn revision(&self) -> u64 {
            self.counter
        }

        fn store_late_note(&mut self, note: String) {
            self.late_note = Some(note);
        }

        fn take_late_note(&mut self) -> Option<String> {
            self.late_note.take()
        }
    }

    fn waits_until_discarded(session: &mut CallSession, _: &str, _: Value) -> Result<ToolOutput, String> {
        let _ = session.started.send(());
        let job = session.held.clone().unwrap();
        while !job.cancelled() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(ToolOutput { text: "stopped".to_string(), png_base64: Vec::new() })
    }

    fn changes_when_released(session: &mut CallSession, _: &str, _: Value) -> Result<ToolOutput, String> {
        let _ = session.started.send(());
        let _ = session.release.recv();
        session.counter += 1;
        Ok(ToolOutput { text: "changed".to_string(), png_base64: Vec::new() })
    }

    fn waits_when_released(session: &mut CallSession, _: &str, _: Value) -> Result<ToolOutput, String> {
        let job = session.held.clone().unwrap();
        job.begin_phase(kelvin_engine::core::job::Phase::Routing, 10);
        job.step();
        let _ = session.started.send(());
        let _ = session.release.recv();
        Ok(ToolOutput { text: "done".to_string(), png_base64: Vec::new() })
    }

    fn plain_done(_: &mut CallSession, _: &str, _: Value) -> Result<ToolOutput, String> {
        Ok(ToolOutput { text: "done".to_string(), png_base64: Vec::new() })
    }

    fn call_session() -> (CallSession, Arc<std::sync::Mutex<Option<Arc<Job>>>>, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let shared = Arc::new(std::sync::Mutex::new(None));
        let (started_send, started) = std::sync::mpsc::channel();
        let (release_send, release) = std::sync::mpsc::channel();
        (CallSession { held: None, shared: shared.clone(), counter: 0, late_note: None, started: started_send, release }, shared, started, release_send)
    }

    #[test]
    fn a_cancel_for_a_running_call_discards_its_job_and_sends_no_reply() {
        use kelvin_engine::core::job::Stop;

        let (mut session, shared, _started, _release) = call_session();
        let tools = [Tool { name: "waits".to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call: waits_until_discarded }];
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"waits\"}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":1}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";
        let mut output = Vec::new();
        serve(&mut session, &tools, "", input.as_bytes(), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let replies: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(replies.len(), 1, "the cancelled call is not answered: {text}");
        assert_eq!(replies[0]["id"], 2, "{text}");
        let job = shared.lock().unwrap().clone().expect("begin_call handed out a job");
        assert_eq!(job.stop(), Stop::Discard);
    }

    #[test]
    fn a_cancelled_call_that_changed_the_design_is_named_in_the_next_reply() {
        use std::time::Duration;

        let (mut session, _shared, started, release) = call_session();
        let tools = [
            Tool { name: "change".to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call: changes_when_released },
            Tool { name: "do".to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call: plain_done },
        ];
        let output = Shared(std::sync::Arc::new(std::sync::Mutex::new(Vec::new())));
        let written = output.0.clone();
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"change\"}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":1}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"do\"}}\n";
        std::thread::scope(|scope| {
            let server = scope.spawn(move || serve(&mut session, &tools, "", input.as_bytes(), output));
            started.recv_timeout(Duration::from_secs(10)).expect("the changing tool started");
            std::thread::sleep(Duration::from_millis(200));
            let _ = release.send(());
            server.join().unwrap().unwrap();
        });
        let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        let replies: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(replies.len(), 1, "the cancelled call is not answered: {text}");
        assert_eq!(replies[0]["id"], 2, "{text}");
        assert!(replies[0]["result"]["content"][0]["text"].as_str().unwrap().starts_with("call 1 was cancelled"), "{text}");
    }

    #[test]
    fn progress_notifications_increase_and_stop_with_the_reply() {
        use std::time::Duration;

        let (mut session, _shared, started, release) = call_session();
        let tools = [
            Tool { name: "waits".to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call: waits_when_released },
            Tool { name: "quick".to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call: plain_done },
        ];
        let output = Shared(std::sync::Arc::new(std::sync::Mutex::new(Vec::new())));
        let written = output.0.clone();
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"quick\"}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"waits\",\"_meta\":{\"progressToken\":\"tok\"}}}\n";
        std::thread::scope(|scope| {
            let server = scope.spawn(move || serve(&mut session, &tools, "", input.as_bytes(), output));
            started.recv_timeout(Duration::from_secs(10)).expect("the waiting tool started");
            let deadline = Instant::now() + Duration::from_secs(10);
            let seen = |written: &Arc<std::sync::Mutex<Vec<u8>>>| {
                let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
                text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter(|reply| reply["method"] == "notifications/progress").count()
            };
            while Instant::now() < deadline && seen(&written) < 2 {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = release.send(());
            server.join().unwrap().unwrap();
        });
        let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        let lines: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let progress: Vec<&Value> = lines.iter().filter(|reply| reply["method"] == "notifications/progress").collect();
        assert!(progress.len() >= 2, "at least two progress notifications: {text}");
        assert!(progress.iter().all(|reply| reply["params"]["progressToken"] == "tok"), "{text}");
        assert!(progress.iter().all(|reply| reply["params"].get("total").is_none()), "{text}");
        let values: Vec<u64> = progress.iter().map(|reply| reply["params"]["progress"].as_u64().unwrap()).collect();
        assert!(values.windows(2).all(|pair| pair[0] < pair[1]), "progress increases: {values:?}");
        assert!(progress.iter().any(|reply| reply["params"]["message"].as_str().unwrap().starts_with("Routing 1 of 10 (")), "{text}");
        let reply_at = |id: u64| lines.iter().position(|reply| reply["id"] == id).expect("a reply");
        let progress_at: Vec<usize> = lines.iter().enumerate().filter(|(_, reply)| reply["method"] == "notifications/progress").map(|(at, _)| at).collect();
        assert!(progress_at.iter().all(|&at| reply_at(1) < at && at < reply_at(2)), "no progress without a token or after the reply: {text}");
    }

    #[test]
    fn tools_list_marks_only_search_read_only() {
        let list = |tools: &Vec<Tool<crate::session::Session>>| {
            let mut session = crate::session::Session::new(None);
            let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n";
            let mut output = Vec::new();
            serve(&mut session, tools, "", input.as_bytes(), &mut output).unwrap();
            let text = String::from_utf8(output).unwrap();
            let reply: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
            reply["result"]["tools"].clone()
        };
        let tools = crate::surface::tools();
        let listed = list(&tools);
        let by_name = |name: &str| listed.as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap().clone();
        assert_eq!(by_name("open")["annotations"], json!({ "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }));
        assert_eq!(by_name("do")["annotations"], json!({ "destructiveHint": false, "openWorldHint": false }));
        assert_eq!(by_name("render")["annotations"], json!({ "destructiveHint": false, "openWorldHint": false }));
        assert_eq!(by_name("search")["annotations"], json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }));
        for name in ["open", "do", "render", "search"] {
            assert!(!by_name(name)["title"].as_str().unwrap_or_default().is_empty(), "{name} carries a title");
        }
        let read_only: Vec<&str> = listed.as_array().unwrap().iter().filter(|tool| tool["annotations"]["readOnlyHint"] == true).map(|tool| tool["name"].as_str().unwrap()).collect();
        assert_eq!(read_only, ["search"]);
        let legacy = crate::session::agent_tools();
        let legacy = list(&legacy);
        let safe: Vec<_> = legacy.as_array().unwrap().iter().filter(|tool| tool["annotations"]["readOnlyHint"] == true).map(|tool| tool["name"].as_str().unwrap()).collect();
        assert_eq!(safe, ["summary", "check", "search"]);
    }

    #[test]
    fn the_request_after_a_cancel_is_answered_not_refused() {
        use std::time::Duration;

        let tools = [Tool { name: "blocks".to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call: blocks }];
        let (started_send, started) = std::sync::mpsc::channel();
        let (release_send, release) = std::sync::mpsc::channel();
        let mut blocker = Blocker { started: started_send, release };
        let output = Shared(std::sync::Arc::new(std::sync::Mutex::new(Vec::new())));
        let written = output.0.clone();
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"blocks\"}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":1}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
        std::thread::scope(|scope| {
            let server = scope.spawn(move || serve(&mut blocker, &tools, "", input.as_bytes(), output));
            started.recv_timeout(Duration::from_secs(10)).expect("the blocking tool started");
            std::thread::sleep(Duration::from_millis(200));
            let _ = release_send.send(());
            server.join().unwrap().unwrap();
        });
        let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        let replies: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(replies.len(), 1, "the cancelled call is not answered: {text}");
        assert_eq!(replies[0]["id"], 2);
        assert_eq!(replies[0]["result"]["tools"][0]["name"], "blocks", "{text}");
    }

    #[test]
    fn ping_is_answered_while_a_call_waits() {
        use std::time::{Duration, Instant};

        let tools = [Tool { name: "blocks".to_string(), title: "", description: String::new(), input_schema: add_schema(), hints: Hints::unspecified(), call: blocks }];
        let (started_send, started) = std::sync::mpsc::channel();
        let (release_send, release) = std::sync::mpsc::channel();
        let mut blocker = Blocker { started: started_send, release };
        let output = Shared(std::sync::Arc::new(std::sync::Mutex::new(Vec::new())));
        let written = output.0.clone();
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"blocks\"}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";
        std::thread::scope(|scope| {
            let server = scope.spawn(move || serve(&mut blocker, &tools, "", input.as_bytes(), output));
            started.recv_timeout(Duration::from_secs(10)).expect("the blocking tool started");
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut ping_first = false;
            while Instant::now() < deadline {
                let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
                if text.lines().any(|line| serde_json::from_str::<Value>(line).is_ok_and(|reply| reply["id"] == 2)) {
                    ping_first = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = release_send.send(());
            server.join().unwrap().unwrap();
            let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
            let replies: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
            assert!(ping_first, "the ping was not answered while the call waited: {text}");
            assert_eq!(replies[0]["id"], 2);
            assert_eq!(replies[1]["id"], 1);
            assert_eq!(replies[1]["result"]["content"][0]["text"], "unblocked");
        });
    }

    #[test]
    fn a_client_session_lists_and_calls_tools() {
        let tools = [Tool { name: "add".to_string(), title: "", description: "Adds to the total.".to_string(), input_schema: add_schema(), hints: Hints::unspecified(), call: add }];
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add","arguments":{"by":5}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"add","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"missing"}}"#,
            "not json",
        ]
        .join("\n");
        let mut total = 0;
        let mut output = Vec::new();
        serve(&mut total, &tools, "Adds numbers.", input.as_bytes(), &mut output).unwrap();
        let mut replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        replies.sort_by_key(|reply| reply["id"].as_u64().unwrap_or(u64::MAX));

        assert_eq!(replies.len(), 6);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(replies[0]["result"]["instructions"], "Adds numbers.");
        assert_eq!(replies[1]["result"]["tools"][0]["inputSchema"]["required"][0], "by");
        assert_eq!(replies[2]["result"]["content"][0]["text"], "total: 5");
        assert_eq!(replies[2]["result"]["content"][1]["data"], "AQIDBA==");
        assert!(replies[2]["result"].get("structuredContent").is_none());
        assert_eq!(replies[3]["result"]["isError"], true);
        assert_eq!(replies[3]["result"]["content"][0]["text"], "`by` must be an integer");
        assert_eq!(replies[4]["result"]["isError"], true);
        assert_eq!(replies[4]["result"]["content"][0]["text"], "unknown tool: missing. The tools of this session are: add. Call one of those");
        assert_eq!(replies[5]["error"]["code"], -32700);
        assert_eq!(total, 5);
    }

    #[test]
    fn a_line_that_is_not_utf8_gets_a_parse_error_and_the_next_line_is_served() {
        let tools: [Tool<i64>; 0] = [];
        let mut input: Vec<u8> = vec![0xff, b'\n'];
        input.extend_from_slice(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        input.push(b'\n');
        let mut total = 0;
        let mut output = Vec::new();
        serve(&mut total, &tools, "", input.as_slice(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[0]["error"]["message"], "the request is not valid UTF-8");
        assert_eq!(replies[1], json!({ "jsonrpc": "2.0", "id": 1, "result": {} }));
    }

    #[test]
    fn a_batch_is_answered_element_by_element() {
        let tools: [Tool<i64>; 0] = [];
        let input = concat!(
            r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":2,"method":"ping"}]"#,
            "\n",
            "[]\n",
            r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#,
            "\n",
        );
        let mut total = 0;
        let mut output = Vec::new();
        serve(&mut total, &tools, "", input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(replies.len(), 2, "a batch of only notifications gets no reply");
        assert_eq!(replies[0].as_array().unwrap().len(), 2);
        assert_eq!(replies[0][0]["id"], 1);
        assert_eq!(replies[0][1]["id"], 2);
        assert_eq!(replies[1]["error"]["code"], -32600);
        assert_eq!(replies[1]["error"]["message"], "empty batch");
    }
}
