use std::collections::VecDeque;

use serde_json::{Value, json};

use super::{Tool, call_response, each, error_response, items, list_response};

const WAITING: usize = 16;

#[derive(Default)]
pub(super) struct Queue {
    waiting: VecDeque<Value>,
    full: bool,
}

impl Queue {
    pub(super) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub(super) fn pop(&mut self) -> Option<Value> {
        self.waiting.pop_front()
    }

    pub(super) fn take(&mut self) -> VecDeque<Value> {
        std::mem::take(&mut self.waiting)
    }

    pub(super) fn reopen(&mut self) {
        self.full = false;
    }

    pub(super) fn admit<S>(&mut self, tools: &[Tool<S>], message: Value) -> Option<Value> {
        match message["method"].as_str() {
            Some("ping") => message.get("id").map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            Some("tools/list") => message.get("id").map(|id| list_response(id.clone(), tools, &message["params"])),
            Some("notifications/cancelled") => {
                let cancelled = &message["params"]["requestId"];
                if !cancelled.is_null() {
                    self.waiting.retain(|waiting| waiting.get("id") != Some(cancelled));
                }
                None
            }
            _ if !message.is_array() && message.get("id").is_none() => None,
            _ if self.full || self.waiting.len() == WAITING => {
                self.full = true;
                each(&message, |item| item.get("id").map(|id| error_response(id.clone(), -32000, &format!("not run: {WAITING} requests already wait for the call in progress"))))
            }
            _ => {
                self.waiting.push_back(message);
                None
            }
        }
    }

    pub(super) fn refuse_writes<S>(&mut self, tools: &[Tool<S>], cancelled: &str) -> Vec<Value> {
        let why = format!("not run: call {cancelled} was cancelled while this one waited behind it; send it again if you still want it");
        let (refused, kept): (VecDeque<Value>, VecDeque<Value>) = self.take().into_iter().partition(|message| items(message).iter().any(|item| writes(tools, item)));
        self.waiting = kept;
        refused
            .iter()
            .filter_map(|message| {
                each(message, |item| {
                    let id = item.get("id")?;
                    Some(if item["method"] == "tools/call" { call_response(id, Err(why.clone())) } else { error_response(id.clone(), -32000, &why) })
                })
            })
            .collect()
    }
}

fn writes<S>(tools: &[Tool<S>], message: &Value) -> bool {
    let params = &message["params"];
    message["method"] == "tools/call" && params["arguments"]["job"].is_null() && !tools.iter().any(|tool| tool.hints.read_only && params["name"] == tool.name.as_str())
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, PipeWriter, Write};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use crate::mcp::{Hints, Recover, Tool, ToolOutput, serve};

    #[derive(Clone, Default)]
    struct Written {
        bytes: Arc<Mutex<Vec<u8>>>,
        stall: Arc<Mutex<Option<Receiver<()>>>>,
    }

    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.bytes.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            let stall = self.stall.lock().unwrap().take();
            if let Some(stall) = stall {
                let _ = stall.recv_timeout(Duration::from_secs(60));
            }
            Ok(())
        }
    }

    struct Session {
        ran: Arc<Mutex<Vec<u64>>>,
        started: Sender<u64>,
        release: Receiver<()>,
    }

    impl Recover for Session {
        fn recover(&mut self) {}
    }

    fn act(session: &mut Session, name: &str, arguments: Value) -> Result<ToolOutput, String> {
        let number = arguments["n"].as_u64().unwrap_or_default();
        if name == "do" {
            session.ran.lock().unwrap().push(number);
        }
        if arguments["block"] == true {
            session.started.send(number).map_err(|error| error.to_string())?;
            session.release.recv_timeout(Duration::from_secs(60)).map_err(|error| error.to_string())?;
        }
        Ok(ToolOutput { text: format!("ran {number}"), png_base64: Vec::new() })
    }

    fn tools() -> [Tool<Session>; 2] {
        let tool = |name: &str, read_only| Tool { name: name.to_owned(), title: "", description: String::new(), input_schema: json!({ "type": "object" }), hints: Hints { read_only, ..Hints::unspecified() }, call: act };
        [tool("do", false), tool("search", true)]
    }

    fn request(id: u64, tool: &str, arguments: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": arguments } })
    }

    fn edit(id: u64) -> Value {
        request(id, "do", json!({ "n": id }))
    }

    fn held(id: u64) -> Value {
        request(id, "do", json!({ "n": id, "block": true }))
    }

    fn cancel(id: u64) -> Value {
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id } })
    }

    struct Client {
        input: PipeWriter,
        output: Written,
        ran: Arc<Mutex<Vec<u64>>>,
        started: Receiver<u64>,
        release: Sender<()>,
        pings: u64,
    }

    impl Client {
        fn send(&mut self, message: Value) {
            writeln!(self.input, "{message}").unwrap();
        }

        fn lines(&self) -> Vec<Value> {
            let text = String::from_utf8_lossy(&self.output.bytes.lock().unwrap()).into_owned();
            text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
        }

        fn found(&self, id: u64) -> Option<Value> {
            self.lines().into_iter().find(|reply| reply["id"] == id)
        }

        fn reply(&self, id: u64) -> Value {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if let Some(reply) = self.found(id) {
                    return reply;
                }
                assert!(Instant::now() < deadline, "no reply to {id}: {:?}", self.lines());
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn text(&self, id: u64) -> (String, bool) {
            let reply = self.reply(id);
            (reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_owned(), reply["result"]["isError"] == true)
        }

        fn read_by_the_server(&mut self) {
            self.pings += 1;
            let id = 1000 + self.pings;
            self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "ping" }));
            self.reply(id);
        }

        fn started(&self) -> u64 {
            self.started.recv_timeout(Duration::from_secs(30)).unwrap()
        }

        fn ran(&self) -> Vec<u64> {
            self.ran.lock().unwrap().clone()
        }
    }

    fn against(script: impl FnOnce(&mut Client)) {
        let (reader, input) = std::io::pipe().unwrap();
        let output = Written::default();
        let written = output.clone();
        let ran = Arc::new(Mutex::new(Vec::new()));
        let (started_send, started) = channel();
        let (release, released) = channel();
        let mut session = Session { ran: ran.clone(), started: started_send, release: released };
        std::thread::scope(|scope| {
            scope.spawn(move || serve(&mut session, &tools(), "", BufReader::new(reader), written).unwrap());
            let mut client = Client { input, output, ran, started, release, pings: 0 };
            script(&mut client);
        });
    }

    #[test]
    fn a_waiting_call_that_is_cancelled_never_runs() {
        against(|client| {
            client.send(held(1));
            client.started();
            client.send(edit(2));
            client.send(cancel(2));
            client.send(edit(3));
            client.read_by_the_server();
            client.release.send(()).unwrap();
            client.reply(3);
            assert_eq!(client.ran(), [1, 3]);
            assert!(client.found(2).is_none(), "a cancelled request has no reply: {:?}", client.lines());
        });
    }

    #[test]
    fn a_cancel_of_a_running_write_refuses_the_writes_that_waited_behind_it() {
        against(|client| {
            client.send(held(1));
            client.started();
            client.send(edit(2));
            client.send(request(3, "search", json!({ "n": 3 })));
            client.send(cancel(1));
            client.send(edit(4));
            client.read_by_the_server();
            let (refused, failed) = client.text(2);
            assert!(failed && refused.starts_with("not run: call 1 was cancelled"), "{refused}");
            client.release.send(()).unwrap();
            client.reply(4);
            assert_eq!(client.ran(), [1, 4]);
            assert_eq!(client.text(3), ("ran 3".to_owned(), false));
            assert!(client.found(1).is_none(), "{:?}", client.lines());
        });
    }

    #[test]
    fn a_full_queue_refuses_every_later_request_until_the_server_is_idle() {
        against(|client| {
            client.send(held(1));
            client.started();
            client.send(held(2));
            for id in 3..=18 {
                client.send(edit(id));
            }
            assert_eq!(client.reply(18)["error"]["code"], -32000);
            client.release.send(()).unwrap();
            assert_eq!(client.started(), 2);
            client.send(edit(19));
            assert_eq!(client.reply(19)["error"]["code"], -32000, "a later write must not run after a refused one");
            client.release.send(()).unwrap();
            client.reply(17);
            std::thread::sleep(Duration::from_millis(50));
            client.send(held(20));
            assert_eq!(client.started(), 20);
            client.send(edit(21));
            client.release.send(()).unwrap();
            assert_eq!(client.text(21), ("ran 21".to_owned(), false));
            assert_eq!(client.ran(), (1..=17).chain([20, 21]).collect::<Vec<u64>>());
        });
    }

    struct Gone;

    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_client_that_stopped_reading_gets_no_further_waiting_write_run() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let (started, _started) = channel();
        let (_release, release) = channel();
        let mut session = Session { ran: ran.clone(), started, release };
        let input = format!("{}\n{}\n", edit(1), edit(2));
        assert!(serve(&mut session, &tools(), "", input.as_bytes(), Gone).is_err());
        assert_eq!(*ran.lock().unwrap(), [1]);
    }
}
