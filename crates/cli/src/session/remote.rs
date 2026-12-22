use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kelvin_ax::attach::MAX_LINE_BYTES;
use kelvin_engine::core::job::Job;
use serde_json::{Value, json};

use super::attach_token;
use crate::mcp::{self, ToolOutput};

struct Line {
    socket: TcpStream,
    cancelled: bool,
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
    pub(crate) source: String,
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
        let mut asked = vec![first.clone(), live];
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
        let line = Arc::new(Mutex::new(Line { socket: stream.try_clone()?, cancelled: false }));
        writeln!(writer, "{hello}")?;
        Ok(Remote { reader: BufReader::new(stream), writer, line, port, hello, keys: Default::default(), observed: Default::default(), source: String::new() })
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
        let lost = || format!("Kelvin is not running on port {}; start it and call again", self.port);
        let mut hello = self.hello.clone();
        if let Ok(token) = attach_token(self.port) {
            hello["token"] = json!(token);
        }
        let stream = TcpStream::connect(("127.0.0.1", self.port)).map_err(|_| lost())?;
        let writer = stream.try_clone().map_err(|_| lost())?;
        let cancel = stream.try_clone().map_err(|_| lost())?;
        let mut socket = &writer;
        writeln!(socket, "{hello}").map_err(|_| lost())?;
        self.reader = BufReader::new(stream);
        self.writer = writer;
        locked(&self.line).socket = cancel;
        self.hello = hello;
        Ok(())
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
            let _ = writeln!(line.socket, "{}", json!({ "cancel": true }));
        }))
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
        Attempt::Replied(line) => reply_of(line),
        Attempt::Cancelled => Err(withheld()),
        Attempt::WriteFailed => {
            remote.reconnect()?;
            resend(remote, &request)
        }
        Attempt::ReadFailed => {
            remote.reconnect()?;
            if !read_only(tool) {
                return Err(lost_reply());
            }
            resend(remote, &request)
        }
    }
}

pub(crate) fn observed(remote: &mut Remote, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let wanted = call(tool, &args);
    if let Some(reply) = take(remote, &wanted)? {
        return reply;
    }
    remote.observed.held.clear();
    if tool == "check" && args["saved"] == true {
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
    if locked(&remote.line).cancelled {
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
        Attempt::Replied(line) => reply_of(line),
        Attempt::Cancelled => Err(withheld()),
        Attempt::WriteFailed => Err(format!("Kelvin is not running on port {}; start it and call again", remote.port)),
        Attempt::ReadFailed => Err(lost_reply()),
    }
}

fn withheld() -> String {
    "the client cancelled this call, so no further request was sent to the app; a request sent before the cancel may have been applied".to_string()
}

fn lost_reply() -> String {
    "the app closed the connection while the call ran; the change may or may not have been proposed: call `open` or ask for the state before retrying".to_string()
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
    if whole_line.cancelled {
        return Attempt::Cancelled;
    }
    if writeln!(remote.writer, "{request}").is_err() {
        return Attempt::WriteFailed;
    }
    drop(whole_line);
    let mut line = String::new();
    match remote.reader.read_line(&mut line) {
        Ok(0) | Err(_) => Attempt::ReadFailed,
        Ok(_) => Attempt::Replied(line),
    }
}

fn reply_of(line: String) -> Result<ToolOutput, String> {
    let reply: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
    output_of(reply.get("error"), &reply["ok"])
}

fn output_of(error: Option<&Value>, ok: &Value) -> Result<ToolOutput, String> {
    if let Some(message) = error {
        return Err(message.as_str().unwrap_or("the app refused the call").to_string());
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

    use serde_json::{Value, json};

    use super::{Remote, forward, observed, prefetch};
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

    fn against(app: App, run: impl FnOnce(&mut Remote)) -> Vec<Value> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = std::thread::spawn(move || {
            let (mut connection, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            for line in BufReader::new(connection.try_clone().unwrap()).lines().map_while(Result::ok) {
                let message: Value = serde_json::from_str(&line).unwrap();
                if let Some(tool) = message["tool"].as_str() {
                    writeln!(connection, "{}", answered(tool, &message["args"], app)).unwrap();
                    got.push(message);
                }
            }
            got
        });
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut remote = Remote::join(stream, port, json!({ "hello": "Probe" })).unwrap();
        remote.begin_call();
        run(&mut remote);
        drop(remote);
        served.join().unwrap()
    }

    fn surface(remote: &mut Remote, name: &str, args: Value) -> Result<ToolOutput, String> {
        let tool = crate::surface::attached().into_iter().find(|tool| tool.name == name).unwrap();
        (tool.call)(remote, name, args)
    }

    fn tools(sent: &[Value]) -> Vec<&str> {
        sent.iter().map(|message| message["tool"].as_str().unwrap()).collect()
    }

    fn asked(message: &Value) -> Vec<(&str, bool, bool)> {
        message["args"]["calls"].as_array().unwrap().iter().map(|call| (call["tool"].as_str().unwrap(), call["args"]["erc"] == true, call["args"]["saved"] == true)).collect()
    }

    const DRC: [(&str, bool, bool); 2] = [("check", false, true), ("check", false, false)];
    const ERC: [(&str, bool, bool); 2] = [("check", true, true), ("check", true, false)];

    #[test]
    fn attached_session_help_never_suggests_a_local_path_or_job_stop() {
        let sent = against(App::Observes, |remote| {
            let mut ask = |query| {
                let reply = surface(remote, "search", json!({"query":query,"format":"json"})).unwrap();
                serde_json::from_str::<Value>(&reply.text).unwrap()
            };
            for query in ["open project", "recover draft"] {
                assert_eq!(ask(query)["recipe"], "open {}", "{query}");
            }
            let stop = ask("stop routing");
            assert_eq!(stop.get("recipe"), None, "{stop}");
            assert!(stop["results"][0].as_str().unwrap().starts_with("do [mcp] Use Stop the agent in the app."), "{stop}");
        });
        assert_eq!(sent, Vec::<Value>::new());
    }

    #[test]
    fn an_attached_setup_forwards_data_without_putting_settings_into_source_or_claiming_approval() {
        let patch = json!({"title_block":{"title":"Rev 'A'\\section"}});
        let sent = against(App::Observes, |remote| {
            let reply = surface(remote, "do", json!({"setup":patch,"save":true})).unwrap().text;
            assert!(!reply.contains("exact_setup"), "{reply}");
        });
        assert_eq!(tools(&sent), ["execute", "summary", "observe", "save"]);
        let script = &sent[0]["args"];
        assert_eq!(script["snapshot"], patch);
        assert!(!script["code"].as_str().unwrap().contains("section"));
        assert!(script.get("save").is_none());
        assert_eq!(sent[3]["args"]["checked"]["revision"], 1);
    }

    #[test]
    fn contract_a_saving_do_reads_all_its_checks_in_one_request_every_time() {
        let sent = against(App::Observes, |remote| {
            for _ in 0..2 {
                let reply = surface(remote, "do", json!({ "code": "return 1;", "save": true })).unwrap().text;
                assert!(reply.contains("persisted: true"), "{reply}");
            }
        });
        assert_eq!(tools(&sent), ["execute", "summary", "observe", "save"].repeat(2));
        assert_eq!(asked(&sent[2]), [DRC, ERC].concat());
        assert_eq!(sent[3]["args"]["checked"], json!({ "revision": 1, "project": "p", "uncovered": false }));
    }

    #[test]
    fn contract_a_do_asks_for_no_check_it_did_not_ask_for() {
        for (verify, checks) in [("drc", DRC), ("erc", ERC)] {
            let sent = against(App::Observes, |remote| {
                surface(remote, "do", json!({ "code": "return 1;", "verify": verify })).unwrap();
            });
            assert_eq!(tools(&sent), ["execute", "summary", "observe"], "{verify}");
            assert_eq!(asked(&sent[2]), checks, "{verify}");
        }
    }

    #[test]
    fn contract_an_edit_that_leaves_only_the_board_unsaved_asks_for_no_erc() {
        let sent = against(App::Observes, |remote| {
            surface(remote, "do", json!({ "code": "return 1;" })).unwrap();
        });
        assert_eq!(tools(&sent), ["execute", "summary", "observe"]);
        assert_eq!(asked(&sent[2]), DRC);
    }

    #[test]
    fn contract_an_app_without_observe_still_gets_every_check() {
        let sent = against(App::Older, |remote| {
            let reply = surface(remote, "do", json!({ "code": "return 1;", "save": true })).unwrap().text;
            assert!(reply.contains("persisted: true"), "{reply}");
        });
        assert_eq!(tools(&sent), ["execute", "summary", "observe", "check", "check", "observe", "check", "check", "save"]);
    }

    #[test]
    fn contract_a_batch_that_fails_saves_nothing_and_is_not_asked_again_call_by_call() {
        let sent = against(App::Switched, |remote| {
            let reply = surface(remote, "do", json!({ "code": "return 1;", "save": true })).unwrap().text;
            assert!(reply.contains("persisted: false") && reply.contains("opened another project"), "{reply}");
        });
        assert_eq!(tools(&sent), ["execute", "summary", "observe", "observe"]);
    }

    #[test]
    fn contract_an_attached_open_with_focus_and_check_is_one_request() {
        let sent = against(App::Observes, |remote| {
            surface(remote, "open", json!({ "focus": "U1", "check": true })).unwrap();
        });
        assert_eq!(tools(&sent), ["observe"]);
        assert_eq!(asked(&sent[0]), [("summary", false, false), ("summary", false, false), ("check", false, false)]);
    }

    #[test]
    fn contract_after_a_cancel_no_answer_read_earlier_is_handed_out() {
        let sent = against(App::Observes, |remote| {
            prefetch(remote, vec![("summary", json!({})), ("check", json!({}))]).unwrap();
            remote.canceller().unwrap()();
            let refused = observed(remote, "summary", json!({})).map(|out| out.text).unwrap_err();
            assert!(refused.contains("no further request was sent"), "{refused}");
        });
        assert_eq!(tools(&sent), ["observe"]);
    }

    #[test]
    fn after_a_cancel_the_same_call_sends_the_app_nothing_more() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = std::thread::spawn(move || {
            let (mut connection, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            for line in BufReader::new(connection.try_clone().unwrap()).lines().map_while(Result::ok) {
                let message: Value = serde_json::from_str(&line).unwrap();
                if message.get("tool").is_some() {
                    writeln!(connection, "{}", json!({ "ok": { "text": "fine", "png_base64": [] } })).unwrap();
                }
                got.push(message);
            }
            got
        });
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut remote = Remote::join(stream, port, json!({ "hello": "Probe" })).unwrap();
        remote.begin_call();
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
    fn a_level_refusal_from_the_app_says_how_this_server_was_started_and_other_errors_stay_as_they_are() {
        let sent = against(App::Observes, |remote| {
            let refusal = "needs level design (item.move): this session runs at level read: the app's Session access is all, the MCP server asked level read".to_owned();
            assert_eq!(remote.explain(refusal.clone()), refusal);
            remote.source = "--level read, KELVIN_LEVEL=all".to_owned();
            assert_eq!(remote.explain(refusal.clone()), format!("{refusal}\nthis MCP server was started with --level read, KELVIN_LEVEL=all"));
            let other = "the app has no project open".to_owned();
            assert_eq!(remote.explain(other.clone()), other);
        });
        assert_eq!(sent, Vec::<Value>::new());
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
