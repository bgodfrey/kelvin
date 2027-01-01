use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

use super::agents::session_id_ok;
use super::models::{Catalog, Choice};
use super::run::{Said, Waker};

const VERSION: u64 = 1;
const LINE_MAX: usize = 16 * 1024 * 1024;
const AUTH_REQUIRED: i64 = -32000;
const METHOD_NOT_FOUND: i64 = -32601;

#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    SignedOut,
    CannotContinue,
    Version,
    Refused(String),
    TooLong,
    Garbled,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Fault::SignedOut => f.write_str("Signed out. Sign in to this agent in a terminal, then try again."),
            Fault::CannotContinue => f.write_str("This agent cannot continue an earlier conversation. Start a new one."),
            Fault::Version => f.write_str("This agent speaks another version of the Agent Client Protocol than Kelvin."),
            Fault::Refused(why) => f.write_str(why),
            Fault::TooLong => f.write_str("The agent wrote a line that is too long to read."),
            Fault::Garbled => f.write_str("The agent wrote something that is not the Agent Client Protocol."),
        }
    }
}

pub struct Opening {
    pub(super) cwd: String,
    pub(super) images: Vec<String>,
    pub(super) session: Option<String>,
    pub(super) servers: Value,
    pub(super) choice: Choice,
}

#[derive(Clone, Copy, PartialEq)]
enum Call {
    Initialize,
    Open,
    Model,
    Effort,
    Prompt,
}

struct Talk {
    out: Option<Sender<String>>,
    opening: Opening,
    calls: u64,
    waiting: Option<(u64, Call)>,
    session: String,
    options: Value,
    ready: bool,
    accepts_images: bool,
    queued: Option<String>,
    busy: bool,
    cancelled: bool,
    text: String,
    last: String,
    broken: Option<Fault>,
}

#[derive(Clone)]
pub(super) struct Client(Arc<Mutex<Talk>>);

fn choices(options: &Value, category: &str) -> Option<(String, Vec<(String, String)>)> {
    let all = options.as_array()?;
    let option = all.iter().find(|option| option["category"] == category).or_else(|| all.iter().find(|option| option["id"] == category))?;
    let values = option["options"].as_array()?.iter().flat_map(|entry| match entry["options"].as_array() {
        Some(group) => group.iter().collect(),
        None => vec![entry],
    });
    let values = values.filter_map(|entry| {
        let value = entry["value"].as_str()?;
        Some((value.to_owned(), entry["name"].as_str().unwrap_or(value).to_owned()))
    });
    Some((option["id"].as_str()?.to_owned(), values.collect()))
}

fn catalog(options: &Value) -> Catalog {
    let models = choices(options, "model").map(|(_, values)| values).unwrap_or_default();
    let efforts: Vec<String> = choices(options, "thought_level").map(|(_, values)| values.into_iter().map(|(value, _)| value).collect()).unwrap_or_default();
    Catalog::offered(models, &efforts)
}

fn kelvins_own(call: &Value) -> bool {
    call["_meta"]["gemini-cli"]["mcp"]["server_name"] == "kelvin" || call["name"].as_str().is_some_and(|name| name.starts_with("mcp__kelvin__"))
}

impl Talk {
    fn new(opening: Opening, prompt: String, out: Sender<String>) -> Self {
        Talk { out: Some(out), opening, calls: 0, waiting: None, session: String::new(), options: Value::Null, ready: false, accepts_images: false, queued: Some(prompt), busy: true, cancelled: false, text: String::new(), last: String::new(), broken: None }
    }

    fn write(&mut self, message: Value) {
        if let Some(out) = &self.out
            && out.send(format!("{message}\n")).is_err()
        {
            self.out = None;
        }
    }

    fn call(&mut self, call: Call, method: &str, params: Value) {
        self.calls += 1;
        self.waiting = Some((self.calls, call));
        let id = self.calls;
        self.write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
    }

    fn prompt(&mut self, text: &str, images: Vec<String>) {
        self.text.clear();
        self.last.clear();
        let mut prompt: Vec<Value> = images.into_iter().map(|data| json!({ "type": "image", "mimeType": "image/png", "data": data })).collect();
        if !text.is_empty() { prompt.push(json!({ "type": "text", "text": text })); }
        let params = json!({ "sessionId": self.session, "prompt": prompt });
        self.call(Call::Prompt, "session/prompt", params);
    }

    fn open(&mut self, capabilities: &Value) -> Result<(), Fault> {
        self.accepts_images = capabilities["promptCapabilities"]["image"] == true;
        if !self.accepts_images && !self.opening.images.is_empty() {
            return Err(Fault::Refused("This agent does not accept images. Choose another agent.".into()));
        }
        let mut params = json!({ "cwd": self.opening.cwd, "mcpServers": self.opening.servers });
        let method = match &self.opening.session {
            None => "session/new",
            Some(session) => {
                params["sessionId"] = json!(session);
                if capabilities["sessionCapabilities"]["resume"].is_object() {
                    "session/resume"
                } else if capabilities["loadSession"] == true {
                    "session/load"
                } else {
                    return Err(Fault::CannotContinue);
                }
            }
        };
        self.call(Call::Open, method, params);
        Ok(())
    }

    fn configure(&mut self, step: Call, said: &mut Vec<Said>) {
        let steps = [(Call::Model, "model", self.opening.choice.model.clone()), (Call::Effort, "thought_level", self.opening.choice.effort.clone())];
        for (call, category, wanted) in steps.into_iter().skip_while(|(call, ..)| *call != step) {
            if let Some((id, values)) = choices(&self.options, category)
                && values.iter().any(|(value, _)| *value == wanted)
            {
                let params = json!({ "sessionId": self.session, "configId": id, "value": wanted });
                return self.call(call, "session/set_config_option", params);
            }
            if call == Call::Model && !wanted.is_empty() {
                return self.call(call, "session/set_model", json!({ "sessionId": self.session, "modelId": wanted }));
            }
        }
        self.opened(said);
    }

    fn opened(&mut self, said: &mut Vec<Said>) {
        self.ready = true;
        said.push(Said::Offered(catalog(&self.options)));
        if session_id_ok(&self.session) {
            said.push(Said::Session(self.session.clone()));
        }
        if let Some(text) = self.queued.take() {
            let images = std::mem::take(&mut self.opening.images);
            self.prompt(&text, images);
        }
    }

    fn answered(&mut self, call: Call, message: &Value, said: &mut Vec<Said>) -> Result<(), Fault> {
        let result = &message["result"];
        let refused = message.get("error").map(|error| match error["code"].as_i64() {
            Some(AUTH_REQUIRED) => Fault::SignedOut,
            _ => Fault::Refused(error["message"].as_str().unwrap_or("The agent reported an error.").to_owned()),
        });
        match call {
            Call::Initialize => match refused {
                Some(fault) => return Err(fault),
                None if result["protocolVersion"].as_u64() != Some(VERSION) => return Err(Fault::Version),
                None => self.open(&result["agentCapabilities"])?,
            },
            Call::Open => {
                match refused {
                    Some(Fault::Refused(_)) if self.opening.session.is_some() => return Err(Fault::CannotContinue),
                    Some(fault) => return Err(fault),
                    None => {}
                }
                let session = self.opening.session.clone().or_else(|| result["sessionId"].as_str().map(str::to_owned));
                self.session = session.ok_or(Fault::Garbled)?;
                self.options = result["configOptions"].clone();
                self.configure(Call::Model, said);
            }
            Call::Model => {
                if let Some(fault) = refused { return Err(fault); }
                if let Some(options) = result.get("configOptions") {
                    self.options = options.clone();
                }
                self.configure(Call::Effort, said);
            }
            Call::Effort => {
                if refused.is_none() {
                    self.options = result["configOptions"].clone();
                }
                self.opened(said);
            }
            Call::Prompt => self.turn_ended(refused, result["stopReason"].as_str(), said),
        }
        Ok(())
    }

    fn turn_ended(&mut self, refused: Option<Fault>, stop: Option<&str>, said: &mut Vec<Said>) {
        let text = std::mem::take(&mut self.text);
        let reply = if text.is_empty() { std::mem::take(&mut self.last) } else { text };
        if !reply.is_empty() && stop != Some("cancelled") {
            said.push(Said::Reply(reply));
        }
        match (refused, stop) {
            (Some(Fault::Refused(why)), _) => said.push(Said::Failed(why)),
            (Some(fault), _) => said.push(Said::Fault(fault)),
            (None, Some("end_turn" | "cancelled")) => {}
            (None, Some("refusal")) => said.push(Said::Failed("The agent declined to answer.".to_owned())),
            (None, _) => said.push(Said::Failed("The agent stopped at its limit before it finished.".to_owned())),
        }
        said.push(Said::Done);
        self.busy = false;
    }

    fn update(&mut self, update: &Value, said: &mut Vec<Said>) {
        match update["sessionUpdate"].as_str() {
            Some("config_option_update") => {
                self.options = update["configOptions"].clone();
                said.push(Said::Offered(catalog(&self.options)));
            }
            Some("usage_update") => said.extend(update["used"].as_u64().map(Said::Used)),
            Some("agent_message_chunk") if self.busy => {
                if let Some(text) = update["content"]["text"].as_str()
                    && self.text.len() + text.len() <= LINE_MAX
                {
                    self.text.push_str(text);
                }
            }
            Some("tool_call") if self.busy => {
                if !self.text.is_empty() {
                    self.last = std::mem::take(&mut self.text);
                    said.push(Said::Note(self.last.clone()));
                }
                said.extend(update["title"].as_str().map(|title| Said::Note(title.to_owned())));
            }
            _ => {}
        }
    }

    fn permission(&self, params: &Value) -> Value {
        if self.cancelled || !self.busy {
            return json!({ "outcome": "cancelled" });
        }
        let allowed = params["sessionId"] == self.session.as_str() && kelvins_own(&params["toolCall"]);
        let kind = if allowed { "allow_once" } else { "reject_once" };
        let option = params["options"].as_array().into_iter().flatten().find(|option| option["kind"] == kind);
        match option.and_then(|option| option["optionId"].as_str()) {
            Some(id) => json!({ "outcome": "selected", "optionId": id }),
            None => json!({ "outcome": "cancelled" }),
        }
    }

    fn heard(&mut self, message: &Value, said: &mut Vec<Said>) -> Result<(), Fault> {
        let params = &message["params"];
        match (message["method"].as_str(), message.get("id")) {
            (Some("session/request_permission"), Some(id)) => {
                let outcome = self.permission(params);
                self.write(json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": outcome } }));
            }
            (Some(_), Some(id)) => self.write(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": METHOD_NOT_FOUND, "message": "Method not found" } })),
            (Some("session/update"), None) if self.ready && params["sessionId"] == self.session.as_str() => self.update(&params["update"], said),
            (Some(_), None) => {}
            (None, id) => {
                if let Some((waiting, call)) = self.waiting
                    && id.and_then(Value::as_u64) == Some(waiting)
                {
                    self.waiting = None;
                    self.answered(call, message, said)?;
                }
            }
        }
        Ok(())
    }
}

fn next_message(stream: &mut impl BufRead) -> Result<Option<Value>, Fault> {
    let mut line = Vec::new();
    loop {
        line.clear();
        match stream.by_ref().take(LINE_MAX as u64 + 1).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return Ok(None),
            Ok(_) if line.len() > LINE_MAX => return Err(Fault::TooLong),
            Ok(_) if line.trim_ascii().is_empty() => {}
            Ok(_) => return serde_json::from_slice::<Value>(&line).ok().filter(Value::is_object).map(Some).ok_or(Fault::Garbled),
        }
    }
}

impl Client {
    pub(super) fn start(opening: Opening, prompt: String, mut stdin: ChildStdin, stdout: ChildStdout, send: Sender<Said>, waker: Option<Waker>) -> std::io::Result<Client> {
        let (out, lines) = channel::<String>();
        std::thread::Builder::new().name("kelvin-agent-prompt".into()).spawn(move || {
            for line in lines {
                if stdin.write_all(line.as_bytes()).and_then(|()| stdin.flush()).is_err() {
                    break;
                }
            }
        })?;
        let mut talk = Talk::new(opening, prompt, out);
        talk.call(
            Call::Initialize,
            "initialize",
            json!({ "protocolVersion": VERSION, "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false }, "clientInfo": { "name": "kelvin", "version": env!("CARGO_PKG_VERSION") } }),
        );
        let client = Client(Arc::new(Mutex::new(talk)));
        let reader = client.clone();
        std::thread::Builder::new().name("kelvin-agent-output".into()).spawn(move || {
            reader.read(BufReader::new(stdout), &send, waker.as_ref());
            reader.talk().out = None;
            drop(send);
            if let Some(wake) = &waker {
                wake();
            }
        })?;
        Ok(client)
    }

    fn read(&self, mut stream: impl BufRead, send: &Sender<Said>, waker: Option<&Waker>) {
        loop {
            let mut said = Vec::new();
            let heard = match next_message(&mut stream) {
                Ok(Some(message)) => self.talk().heard(&message, &mut said),
                Ok(None) => return,
                Err(fault) => Err(fault),
            };
            let broke = heard.is_err();
            if let Err(fault) = heard {
                self.talk().broken = Some(fault.clone());
                said.extend([Said::Fault(fault), Said::Done]);
            }
            for said in said {
                if send.send(said).is_err() {
                    return;
                }
            }
            if let Some(wake) = waker {
                wake();
            }
            if broke {
                return;
            }
        }
    }

    fn talk(&self) -> MutexGuard<'_, Talk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn prompt(&self, text: &str, images: &[&[u8]]) -> std::io::Result<()> {
        let mut talk = self.talk();
        if talk.out.is_none() || talk.broken.is_some() {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        if talk.busy {
            return Err(std::io::ErrorKind::ResourceBusy.into());
        }
        if !images.is_empty() && !talk.accepts_images {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        talk.busy = true;
        talk.cancelled = false;
        talk.prompt(text, images.iter().map(|png| crate::ax::base64(png)).collect());
        Ok(())
    }

    pub(super) fn cancel(&self) -> bool {
        let mut talk = self.talk();
        talk.queued = None;
        if !talk.busy || !talk.ready || talk.out.is_none() {
            return false;
        }
        talk.cancelled = true;
        let session = talk.session.clone();
        talk.write(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } }));
        true
    }

    pub(super) fn busy(&self) -> bool {
        self.talk().busy
    }

    pub(super) fn broken(&self) -> Option<Fault> {
        self.talk().broken.clone()
    }
}

#[cfg(test)]
pub(super) fn check_image_turns() {
    let (out, lines) = channel();
    let opening = Opening { cwd: "/work".into(), images: vec!["YWJj".into()], session: None, servers: json!([]), choice: Choice::default() };
    let mut talk = Talk::new(opening, "first".into(), out);
    assert!(matches!(talk.open(&json!({})), Err(Fault::Refused(_))));
    assert!(lines.try_recv().is_err());
    talk.open(&json!({ "promptCapabilities": { "image": true } })).unwrap();
    let next = || serde_json::from_str::<Value>(&lines.try_recv().unwrap()).unwrap();
    assert_eq!(next()["method"], "session/new");
    let mut said = Vec::new();
    talk.opening.choice.model = "gemini-4-neon-high".into();
    talk.answered(Call::Open, &json!({"result":{"sessionId":"id"}}), &mut said).unwrap();
    let model = next();
    assert_eq!(model["method"], "session/set_model");
    assert_eq!(model["params"], json!({"sessionId":"id", "modelId":"gemini-4-neon-high"}));
    talk.answered(Call::Model, &json!({"result":{}}), &mut said).unwrap();
    let prompt = next();
    assert_eq!(prompt["params"]["prompt"], json!([
        {"type":"image","mimeType":"image/png","data":"YWJj"},
        {"type":"text","text":"first"}
    ]));
    talk.turn_ended(None, Some("end_turn"), &mut said);
    let client = Client(Arc::new(Mutex::new(talk)));
    assert!(!client.busy());
    client.prompt("", &[b"xyz"]).unwrap();
    assert!(client.busy());
    assert!(client.prompt("too soon", &[]).is_err());
    assert_eq!(next()["params"]["prompt"], json!([{"type":"image","mimeType":"image/png","data":"eHl6"}]));
    client.talk().turn_ended(None, Some("end_turn"), &mut said);
    client.prompt("third", &[]).unwrap();
    assert_eq!(next()["params"]["prompt"], json!([{"type":"text","text":"third"}]));
}
