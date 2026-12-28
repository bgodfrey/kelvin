use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

use kelvin_ax::attach::DEFAULT_PORT;
use kelvin_ax::crew::window;
use serde_json::{Value, json};

use crate::mcp::{Hints, Tool, ToolOutput};
use crate::session::{Session, attach_token};

const ANSWER: Duration = Duration::from_secs(12);
const CLOSED: &str = "app: Kelvin's window is not open. Put what you want to show in your reply.";

pub(crate) fn tool() -> Tool<Session> {
    Tool { name: "app".to_owned(), title: "App", description: window::DESCRIPTION.to_owned(), input_schema: window::schema(), hints: Hints { read_only: false, destructive: false, idempotent: false, open_world: false }, call }
}

fn port() -> u16 {
    std::env::var("KELVIN_ATTACH_PORT").ok().and_then(|port| port.parse().ok()).unwrap_or(DEFAULT_PORT)
}

fn send(chat: &str, args: &Value) -> Result<Value, String> {
    let closed = |_| CLOSED.to_owned();
    let port = port();
    let token = attach_token(port).map_err(|_| CLOSED.to_owned())?;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(closed)?;
    stream.set_read_timeout(Some(ANSWER)).map_err(closed)?;
    stream.write_all(format!("{}\n{args}\n", json!({ "hello": "Kelvin", "token": token, "chat": chat })).as_bytes()).map_err(closed)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(|_| "app: Kelvin's window did not answer. Go on without it.".to_owned())?;
    let reply: Value = serde_json::from_str(&line).map_err(|_| CLOSED.to_owned())?;
    match reply["error"].as_str() {
        Some(why) => Err(format!("app: {why}")),
        None => Ok(reply["ok"].clone()),
    }
}

fn call(session: &mut Session, _: &str, mut args: Value) -> Result<ToolOutput, String> {
    let chat = session.chat().ok_or("app: this session is in no chat")?;
    if !args["show"].is_null() {
        if session.has_unsaved() {
            return Err("app: the window shows your saved copy. Save first, then show.".to_owned());
        }
        let engine = session.engine.as_ref().ok_or("app: your job has no design to show")?;
        args["show"] = json!(window::shown(engine, &mut session.views, args["show"].take())?);
    }
    send(&chat, &args).map(ToolOutput::json)
}
