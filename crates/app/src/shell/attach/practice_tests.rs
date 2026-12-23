use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use kelvin_ax::access::Level;
use serde_json::{Value, json};

use super::tests::pic_programmer;
use super::*;
use crate::shell::open;

const WAIT: Duration = Duration::from_secs(10);

struct Client {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
}

fn attached(s: &State, level: &str) -> Client {
    let (port, token) = (s.agents.port.unwrap(), s.agents.token.as_ref().unwrap().text().to_owned());
    let writer = TcpStream::connect(("127.0.0.1", port)).unwrap();
    writer.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let mut client = Client { reader: BufReader::new(writer.try_clone().unwrap()), writer };
    writeln!(client.writer, "{}", json!({ "hello": "Probe", "token": token, "level": level })).unwrap();
    client
}

fn heard(s: &mut State, client: &mut Client) -> Option<Value> {
    let started = Instant::now();
    let mut line = String::new();
    while started.elapsed() < WAIT {
        s.agent_events();
        match client.reader.read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) => return serde_json::from_str(&line).ok(),
            Err(error) if matches!(error.kind(), ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted) => return None,
            Err(_) => {}
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the client heard nothing but {line:?}");
}

fn pumped(s: &mut State, done: impl Fn(&State) -> bool) {
    let started = Instant::now();
    while !done(s) {
        assert!(started.elapsed() < WAIT, "the app did not get there");
        s.agent_events();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn listening(test: &str) -> State {
    let mut s = State::blank();
    s.ui.window_size = [1440.0, 900.0];
    s.install(open::open(&pic_programmer(test), s.look(), None).unwrap());
    s.listen_for_agents(0, None, Arc::new(|| {}));
    assert!(s.agents.port.is_some(), "the listener runs");
    s
}

#[test]
fn an_agent_that_attached_before_the_tour_is_cleaned_up_when_it_leaves_during_it_and_a_newcomer_is_refused_at_the_door() {
    let mut s = listening("practice-door");
    let mut early = attached(&s, "read");
    pumped(&mut s, |s| s.agents.sessions.len() == 1);
    let session = s.agents.sessions[0].0;
    assert!(s.agents.levels.contains_key(&session));
    s.begin_tour().expect("the practice board opens");
    let mut late = attached(&s, "design");
    let refusal = heard(&mut s, &mut late).expect("the newcomer is told why");
    assert!(refusal["error"].as_str().unwrap().contains("practice board"), "{refusal}");
    assert!(heard(&mut s, &mut late).is_none(), "and the door closes behind it");
    assert!(s.agents.sessions.is_empty(), "the practice board never saw the newcomer");
    writeln!(early.writer, "{}", json!({ "tool": "summary", "args": {} })).unwrap();
    let busy = heard(&mut s, &mut early).expect("a call of the original session is answered");
    assert!(busy["error"].as_str().unwrap().contains("practice board"), "{busy}");
    drop(early);
    for _ in 0..40 {
        s.agent_events();
        std::thread::sleep(Duration::from_millis(5));
    }
    s.leave_tour();
    pumped(&mut s, |s| s.agents.sessions.is_empty());
    assert!(!s.agents.levels.contains_key(&session), "the disconnect during the practice was not lost");
    let mut after = attached(&s, "read");
    pumped(&mut s, |s| s.agents.sessions.len() == 1);
    writeln!(after.writer, "{}", json!({ "tool": "summary", "args": {} })).unwrap();
    assert!(heard(&mut s, &mut after).expect("the door is open again").get("ok").is_some());
}

#[test]
fn a_session_that_slipped_in_during_the_tour_is_rejected_on_return_and_keeps_no_level() {
    let mut s = listening("practice-unknown");
    s.begin_tour().expect("the practice board opens");
    let (send, events) = channel();
    s.agents.events = Some(events);
    send.send(Event::Connected { session: 99, name: "Late".into(), run: None, level: Some(Level::Read) }).unwrap();
    let (reply, during) = channel();
    send.send(Event::Call { session: 99, tool: "summary".into(), args: json!({}), reply }).unwrap();
    s.agent_events();
    assert!(during.recv().unwrap().is_err(), "the call during the practice is answered with a refusal");
    s.leave_tour();
    let (reply, after) = channel();
    send.send(Event::Call { session: 99, tool: "summary".into(), args: json!({}), reply }).unwrap();
    s.agent_events();
    assert!(after.recv().unwrap().unwrap_err().contains("connect again"));
    assert!(!s.agents.levels.contains_key(&99) && s.agents.sessions.is_empty(), "no session state was invented for it");
}
