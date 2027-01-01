use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kelvin_ax::attach::MAX_LINE_BYTES;
use kelvin_engine::core::job::Job;
use serde_json::{Value, json};

use super::attach_token;
use crate::mcp::{self, ToolOutput};

struct Line {
    socket: TcpStream,
    cancelled: bool,
    client_gone: bool,
}

impl Line {
    fn withheld(&self) -> bool {
        self.cancelled || self.client_gone
    }
}

fn locked(line: &Mutex<Line>) -> MutexGuard<'_, Line> {
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct Remote {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    line: Arc<Mutex<Line>>,
    port: u16,
    hello: Value,
    pub(crate) keys: kelvin_ax::do_keys::Keys,
    observed: Observations,
    news: Vec<String>,
    pub(crate) source: String,
}

fn latest(news: &[String]) -> String {
    let lines: Vec<&str> = news.iter().flat_map(|note| note.lines()).collect();
    let here = lines.iter().rposition(|line| line.starts_with("here:"));
    lines.iter().enumerate().filter(|(at, line)| !line.starts_with("here:") || Some(*at) == here).map(|(_, line)| *line).collect::<Vec<_>>().join("\n")
}

const OBSERVE: &str = "observe";
const UNOBSERVABLE: &str = "unknown tool: observe";

#[derive(Default)]
struct Observations {
    erc_asked: bool,
    gated: bool,
    erc_when_dirty: bool,
    asked_revision: Option<u64>,
    schematic: bool,
    unsaved: Vec<String>,
    held: Vec<(Value, Result<ToolOutput, String>)>,
}

impl Observations {
    fn erc_follows(&self) -> bool {
        self.erc_asked || self.schematic && (self.gated || self.erc_when_dirty && !kelvin_ax::do_tool::only_the_board_is_unsaved(&self.unsaved))
    }

    fn checks(&self, first: &Value) -> Vec<Value> {
        let mut live = first.clone();
        if let Some(map) = live.as_object_mut() {
            map.remove("saved");
        }
        let mut saved = live.clone();
        saved["saved"] = json!(true);
        let mut asked = vec![saved, live];
        if first["erc"] != true && self.erc_follows() {
            for mut args in asked.clone() {
                args["erc"] = json!(true);
                asked.push(args);
            }
        }
        asked.into_iter().map(|args| call("check", &args)).collect()
    }
}

fn call(tool: &str, args: &Value) -> Value {
    json!({ "tool": tool, "args": args })
}

impl Remote {
    pub(crate) fn join(stream: TcpStream, port: u16, hello: Value) -> std::io::Result<Remote> {
        let mut writer = stream.try_clone()?;
        let line = Arc::new(Mutex::new(Line { socket: stream.try_clone()?, cancelled: false, client_gone: false }));
        stream.set_nodelay(true)?;
        writer.write_all(format!("{hello}\n").as_bytes())?;
        Ok(Remote { reader: BufReader::new(stream), writer, line, port, hello, keys: Default::default(), observed: Default::default(), news: Vec::new(), source: String::new() })
    }

    pub(crate) fn begin_observing(&mut self, args: &Value) {
        let verify = args["verify"].as_str();
        self.observed = Observations {
            erc_asked: verify == Some("erc"),
            gated: args["save"] == true,
            erc_when_dirty: matches!(verify, None | Some("both")),
            asked_revision: args["if_revision"].as_u64(),
            ..Default::default()
        };
    }

    fn reconnect(&mut self) -> Result<(), String> {
        if locked(&self.line).client_gone {
            return Err(withheld());
        }
        let lost = || format!("Kelvin is not running on port {}; start it and call again", self.port);
        let mut hello = self.hello.clone();
        if let Ok(token) = attach_token(self.port) {
            hello["token"] = json!(token);
        }
        let stream = TcpStream::connect(("127.0.0.1", self.port)).map_err(|_| lost())?;
        let writer = stream.try_clone().map_err(|_| lost())?;
        let cancel = stream.try_clone().map_err(|_| lost())?;
        let mut socket = &writer;
        stream.set_nodelay(true).map_err(|_| lost())?;
        socket.write_all(format!("{hello}\n").as_bytes()).map_err(|_| lost())?;
        self.reader = BufReader::new(stream);
        self.writer = writer;
        let mut line = locked(&self.line);
        if line.client_gone {
            let _ = cancel.shutdown(Shutdown::Both);
            return Err(withheld());
        }
        line.socket = cancel;
        drop(line);
        self.hello = hello;
        Ok(())
    }
}

impl Remote {
    fn heard(&mut self, line: String) -> Result<ToolOutput, String> {
        let reply: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
        self.news.extend(reply["note"].as_str().map(str::to_owned));
        reply_of(&reply)
    }
}

impl mcp::Recover for Remote {
    fn recover(&mut self) {
        self.keys = Default::default();
        self.observed = Default::default();
    }

    fn begin_call(&mut self) -> Arc<Job> {
        locked(&self.line).cancelled = false;
        Default::default()
    }

    fn canceller(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        let line = self.line.clone();
        Some(Arc::new(move || {
            let mut line = locked(&line);
            line.cancelled = true;
            let _ = line.socket.write_all(format!("{}\n", json!({ "cancel": true })).as_bytes());
        }))
    }

    fn client_gone(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        let line = self.line.clone();
        Some(Arc::new(move || {
            let mut line = locked(&line);
            line.client_gone = true;
            let _ = line.socket.shutdown(Shutdown::Both);
        }))
    }

    fn take_late_note(&mut self) -> Option<String> {
        (!self.news.is_empty()).then(|| latest(&std::mem::take(&mut self.news)))
    }

    fn stops_jobs(&self) -> bool {
        false
    }

    fn explain(&self, error: String) -> String {
        if self.source.is_empty() || !error.contains("this session runs at level") {
            return error;
        }
        format!("{error}\nthis MCP server was started with {}", self.source)
    }
}

pub(crate) fn forward(remote: &mut Remote, tool: &str, mut args: Value) -> Result<ToolOutput, String> {
    if let (Some(saw), true) = (remote.observed.asked_revision, matches!(tool, "execute" | "plugin" | "edit" | "apply_batch")) {
        args["if_revision"] = json!(saw);
    }
    let request = json!({ "tool": tool, "args": args }).to_string();
    if request.len() > MAX_LINE_BYTES {
        return Err(format!("the call is {} bytes and the app takes at most {MAX_LINE_BYTES}; split it into smaller calls", request.len()));
    }
    match attempt(remote, &request) {
        Attempt::Replied(line) => match remote.heard(line) {
            Err(error) if matches!(tool, "execute" | "edit") && args["if_revision"].is_null() && error.contains(kelvin_ax::attach::UNTOUCHED) => resend(remote, &request),
            reply => reply,
        },
        Attempt::Cancelled => Err(withheld()),
        Attempt::WriteFailed => {
            remote.reconnect()?;
            resend(remote, &request)
        }
        Attempt::ReadFailed => {
            if !read_only(tool) {
                remote.reconnect().map_err(|why| format!("{} {why}", lost_reply()))?;
                return Err(lost_reply());
            }
            remote.reconnect()?;
            resend(remote, &request)
        }
    }
}

pub(crate) fn observed(remote: &mut Remote, tool: &str, args: Value) -> Result<ToolOutput, String> {
    if tool == "check" && args["ahead"].is_array() {
        return Ok(ToolOutput { text: String::new(), png_base64: Vec::new() });
    }
    let wanted = call(tool, &args);
    if let Some(reply) = take(remote, &wanted)? {
        return reply;
    }
    remote.observed.held.clear();
    if tool == "check" && (args["saved"] == true || args["identities"] == true) {
        let calls = remote.observed.checks(&args);
        observe(remote, calls)?;
        if let Some(reply) = take(remote, &wanted)? {
            return reply;
        }
    }
    let whole_summary = tool == "summary" && args["of"].is_null();
    let out = forward(remote, tool, args)?;
    if whole_summary && let Ok(summary) = serde_json::from_str::<Value>(&out.text) {
        remote.observed.schematic = summary.get("schematic").is_some() || summary.get("board").is_none();
        remote.observed.unsaved = summary["unsaved"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    }
    Ok(out)
}

fn take(remote: &mut Remote, wanted: &Value) -> Result<Option<Result<ToolOutput, String>>, String> {
    let Some(at) = remote.observed.held.iter().position(|(held, _)| held == wanted) else { return Ok(None) };
    if locked(&remote.line).withheld() {
        return Err(withheld());
    }
    Ok(Some(remote.observed.held.remove(at).1))
}

fn observe(remote: &mut Remote, calls: Vec<Value>) -> Result<(), String> {
    let out = match forward(remote, OBSERVE, json!({ "calls": calls })) {
        Err(error) if error == UNOBSERVABLE => return Ok(()),
        out => out?,
    };
    let reply: Value = serde_json::from_str(&out.text).map_err(|error| error.to_string())?;
    let replies = reply["replies"].as_array().ok_or("the app answered observe without replies")?;
    remote.observed.held = calls.into_iter().zip(replies).map(|(call, reply)| (call, output_of(reply.get("error"), &reply["ok"]))).collect();
    Ok(())
}

fn resend(remote: &mut Remote, request: &str) -> Result<ToolOutput, String> {
    match attempt(remote, request) {
        Attempt::Replied(line) => remote.heard(line),
        Attempt::Cancelled => Err(withheld()),
        Attempt::WriteFailed => Err(format!("Kelvin is not running on port {}; start it and call again", remote.port)),
        Attempt::ReadFailed => Err(lost_reply()),
    }
}

fn withheld() -> String {
    "the client cancelled this call, so no further request was sent to the app; a request sent before the cancel may have been applied".to_owned()
}

fn lost_reply() -> String {
    "the app closed the connection while the call ran; the change may or may not have been proposed: call `open` or ask for the state before retrying".to_owned()
}

fn read_only(tool: &str) -> bool {
    matches!(tool, "summary" | "check" | "observe" | "render" | "search")
}

enum Attempt {
    Replied(String),
    Cancelled,
    WriteFailed,
    ReadFailed,
}

fn attempt(remote: &mut Remote, request: &str) -> Attempt {
    let whole_line = locked(&remote.line);
    if whole_line.withheld() {
        return Attempt::Cancelled;
    }
    if remote.writer.write_all(format!("{request}\n").as_bytes()).is_err() {
        return Attempt::WriteFailed;
    }
    drop(whole_line);
    let mut line = String::new();
    match remote.reader.read_line(&mut line) {
        Ok(_) if line.ends_with('\n') => Attempt::Replied(line),
        _ => Attempt::ReadFailed,
    }
}

fn reply_of(reply: &Value) -> Result<ToolOutput, String> {
    output_of(reply.get("error"), &reply["ok"])
}

fn output_of(error: Option<&Value>, ok: &Value) -> Result<ToolOutput, String> {
    if let Some(message) = error {
        return Err(message.as_str().unwrap_or("the app refused the call").to_owned());
    }
    match (ok["text"].as_str(), ok["png_base64"].as_array()) {
        (Some(text), pngs) => Ok(ToolOutput {
            text: text.to_owned(),
            png_base64: pngs.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        }),
        (None, _) => Ok(ToolOutput::json(ok.clone())),
    }
}

pub(crate) fn prefetch(remote: &mut Remote, calls: Vec<(&str, Value)>) -> Result<(), String> {
    if calls.len() > 1 {
        observe(remote, calls.into_iter().map(|(tool, args)| call(tool, &args)).collect())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread::JoinHandle;

    use serde_json::{Value, json};

    use super::{Remote, forward};
    use crate::mcp::{Recover, ToolOutput};

    #[derive(Clone, Copy, PartialEq)]
    enum App {
        Observes,
        Older,
        Switched,
    }

    fn answered(tool: &str, args: &Value, app: App) -> Value {
        let text = |body: Value| json!({ "ok": { "text": body.to_string(), "png_base64": [] } });
        match tool {
            "observe" if app == App::Older => json!({ "error": "unknown tool: observe" }),
            "observe" if app == App::Switched => json!({ "error": "the user opened another project; the call did not finish on it, so run it again" }),
            "observe" => json!({ "ok": { "replies": args["calls"].as_array().unwrap().iter().map(|call| answered(call["tool"].as_str().unwrap(), &call["args"], app)).collect::<Vec<_>>() } }),
            "execute" => text(json!({ "applied": true })),
            "summary" => text(json!({ "board": {}, "schematic": {}, "unsaved": ["a.kicad_pcb"], "revision": 1, "project": "p" })),
            "check" => text(json!({ "revision": 1, "project": "p", "errors": 0, "warnings": 0, "rules": [] })),
            "save" => text(json!({ "saved": ["a.kicad_pcb"] })),
            other => panic!("the app was asked for {other}"),
        }
    }

    fn attached(answer: impl Fn(&Value) -> Value + Send + 'static) -> (Remote, JoinHandle<Vec<Value>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = std::thread::spawn(move || {
            let (mut connection, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            for line in BufReader::new(connection.try_clone().unwrap()).lines().map_while(Result::ok) {
                let message: Value = serde_json::from_str(&line).unwrap();
                if message.get("tool").is_some() {
                    writeln!(connection, "{}", answer(&message)).unwrap();
                }
                got.push(message);
            }
            got
        });
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut remote = Remote::join(stream, port, json!({ "hello": "Probe" })).unwrap();
        remote.begin_call();
        (remote, app)
    }

    fn against(app: App, run: impl FnOnce(&mut Remote)) -> Vec<Value> {
        let (mut remote, served) = attached(move |message| answered(message["tool"].as_str().unwrap(), &message["args"], app));
        run(&mut remote);
        drop(remote);
        served.join().unwrap().into_iter().filter(|message| message.get("tool").is_some()).collect()
    }

    fn surface(remote: &mut Remote, name: &str, args: Value) -> Result<ToolOutput, String> {
        let tool = crate::surface::attached().into_iter().find(|tool| tool.name == name).unwrap();
        (tool.call)(remote, name, args)
    }

    fn tools(sent: &[Value]) -> Vec<&str> {
        sent.iter().map(|message| message["tool"].as_str().unwrap()).collect()
    }

    fn partial_replies() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for (tool, reply) in [("search", "{"), ("search", "{\"ok\":{\"text\":\"R1\"}}\n"), ("summary", "{\"ok\":{\"text\":\"saved\"}}\n")] {
                let mut socket = listener.accept().unwrap().0;
                let mut lines = BufReader::new(socket.try_clone().unwrap()).lines().skip(1);
                let mut next = || serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap()["tool"].clone();
                assert_eq!(next(), tool);
                socket.write_all(reply.as_bytes()).unwrap();
                if tool == "search" && reply.ends_with('\n') {
                    assert_eq!(next(), "save");
                    socket.write_all(b"{").unwrap();
                }
            }
        });
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut remote = Remote::join(stream, port, json!({"hello": "Probe"})).unwrap();
        assert_eq!(forward(&mut remote, "search", json!({})).unwrap().text, "R1");
        let err = forward(&mut remote, "save", json!({})).err().unwrap();
        assert!(err.contains("may or may not have been proposed"), "{err}");
        assert_eq!(forward(&mut remote, "summary", json!({})).unwrap().text, "saved");
        server.join().unwrap();
    }

    #[test]
    fn contract_a_failed_batch_is_not_split_and_only_interrupted_reads_are_retried() {
        partial_replies();
        let sent = against(App::Switched, |remote| {
            let reply = surface(remote, "do", json!({ "code": "return 1;", "save": true })).unwrap().text;
            assert!(reply.contains("persisted: false") && reply.contains("opened another project"), "{reply}");
        });
        assert_eq!(tools(&sent), ["execute", "summary", "observe", "observe"]);
    }

    #[test]
    fn after_a_cancel_the_same_call_sends_the_app_nothing_more() {
        let (mut remote, app) = attached(|_| json!({ "ok": { "text": "fine", "png_base64": [] } }));
        forward(&mut remote, "summary", json!({})).unwrap();
        remote.canceller().expect("an attached session cancels through the app")();
        let refused = forward(&mut remote, "save", json!({})).map(|out| out.text).unwrap_err();
        assert!(refused.contains("no further request was sent"), "{refused}");
        remote.begin_call();
        forward(&mut remote, "check", json!({})).unwrap();
        drop(remote);
        let sent: Vec<Value> = app.join().unwrap().into_iter().skip(1).map(|message| message.get("tool").unwrap_or(&message["cancel"]).clone()).collect();
        assert_eq!(sent, [json!("summary"), json!(true), json!("check")]);
    }

    #[test]
    fn if_revision_reaches_the_app_on_the_call_that_writes_and_on_no_other() {
        let sent = against(App::Observes, |remote| {
            surface(remote, "do", json!({"code": "return 1", "if_revision": 5})).unwrap();
        });
        let carried: Vec<(&str, Option<u64>)> = sent.iter().map(|message| (message["tool"].as_str().unwrap(), message["args"]["if_revision"].as_u64())).collect();
        assert!(carried.contains(&("execute", Some(5))), "{carried:?}");
        assert!(carried.iter().filter(|(tool, _)| *tool != "execute").all(|(_, saw)| saw.is_none()), "{carried:?}");
    }
}
