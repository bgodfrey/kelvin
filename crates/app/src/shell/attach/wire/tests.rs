use std::collections::BTreeSet;
use std::io::Read;

use super::*;
use crate::shell::attach::tests::documented;

const WAIT: Duration = Duration::from_secs(10);

fn listening(folder: Option<&Path>) -> Listening {
    listen(0, folder, Arc::new(|| {})).unwrap()
}

fn connect(app: &Listening) -> TcpStream {
    let client = TcpStream::connect(("127.0.0.1", app.port)).unwrap();
    client.set_read_timeout(Some(WAIT)).unwrap();
    client
}

fn hello(app: &Listening) -> String {
    json!({ "hello": "Probe", "token": app.token.text() }).to_string()
}

fn closed(client: &mut TcpStream) -> bool {
    match client.read(&mut [0; 64]) {
        Ok(read) => read == 0,
        Err(error) => !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut),
    }
}

fn joined(app: &Listening) -> TcpStream {
    let mut client = connect(app);
    writeln!(client, "{}", hello(app)).unwrap();
    assert!(matches!(app.events.recv_timeout(WAIT), Ok(Event::Connected { .. })));
    client
}

#[test]
fn a_connection_sends_hello_then_one_line_per_call() {
    let app = listening(None);
    let mut client = connect(&app);
    writeln!(client, "{}", json!({ "hello": "Probe", "run": "9-1", "token": app.token.text() })).unwrap();
    writeln!(client, "{}", json!({ "tool": "summary", "args": {} })).unwrap();
    let Ok(Event::Connected { session, name, run, .. }) = app.events.recv_timeout(WAIT) else { panic!("expected a connection") };
    assert_eq!((name.as_str(), run.as_deref()), ("Probe", Some("9-1")));
    let Ok(Event::Call(Asked { session: caller, tool, reply, .. })) = app.events.recv_timeout(WAIT) else { panic!("expected a call") };
    assert_eq!((caller, tool.as_str()), (session, "summary"));
    reply.send(Ok(json!({ "sheets": 5 }))).unwrap();
    let mut line = String::new();
    BufReader::new(client.try_clone().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({ "ok": { "sheets": 5 } }));
    drop(client);
    assert!(matches!(app.events.recv_timeout(WAIT), Ok(Event::Disconnected { session: left }) if left == session));
}

#[test]
fn a_web_pages_post_is_closed_at_its_first_line_and_nothing_of_it_reaches_the_app() {
    let app = listening(None);
    let mut client = connect(&app);
    let body = format!("{}\n{}\n", hello(&app), json!({ "tool": "save", "args": {} }));
    let _ = write!(client, "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    assert!(closed(&mut client));
    assert!(app.events.try_recv().is_err());
}

#[test]
fn a_first_line_without_the_token_closes_the_connection() {
    let app = listening(None);
    let token = app.token.text();
    for first in [
        json!({ "hello": "Agent", "token": "wrong" }).to_string(),
        json!({ "hello": "Agent", "token": format!("{token}0") }).to_string(),
        json!({ "hello": "Agent", "token": &token[..63] }).to_string(),
        json!({ "hello": "Agent", "token": 7 }).to_string(),
        json!({ "hello": "Agent", "token": Value::Null }).to_string(),
        json!({ "token": token }).to_string(),
        json!({ "tool": "summary", "args": {} }).to_string(),
        String::new(),
    ] {
        let mut client = connect(&app);
        let _ = write!(client, "{first}\n{}\n", json!({ "tool": "summary", "args": {} }));
        assert!(closed(&mut client), "{first}");
        assert!(app.events.try_recv().is_err(), "{first}");
    }
}

#[test]
fn a_line_that_is_not_json_ends_an_attached_session() {
    let app = listening(None);
    let mut client = joined(&app);
    let _ = write!(client, "not json\n{}\n", json!({ "tool": "save", "args": {} }));
    assert!(closed(&mut client));
    assert!(matches!(app.events.recv_timeout(WAIT), Ok(Event::Disconnected { .. })));
}

#[test]
fn a_line_of_the_limit_is_read_and_a_longer_one_closes_the_connection() {
    let app = listening(None);
    let mut client = connect(&app);
    let _ = client.write_all(&vec![b' '; MAX_LINE_BYTES + 1]);
    assert!(closed(&mut client));
    assert!(app.events.try_recv().is_err());

    let mut client = joined(&app);
    let padded = |length: usize| {
        let empty = json!({ "tool": "summary", "args": "" }).to_string().len();
        json!({ "tool": "summary", "args": "a".repeat(length - empty) }).to_string()
    };
    writeln!(client, "{}", padded(MAX_LINE_BYTES)).unwrap();
    let Ok(Event::Call(Asked { reply, .. })) = app.events.recv_timeout(WAIT) else { panic!("a line of the limit is a call") };
    reply.send(Ok(Value::Null)).unwrap();
    BufReader::new(client.try_clone().unwrap()).read_line(&mut String::new()).unwrap();
    let _ = writeln!(client, "{}", padded(MAX_LINE_BYTES + 1));
    assert!(closed(&mut client));
    assert!(matches!(app.events.recv_timeout(WAIT), Ok(Event::Disconnected { .. })));
}

#[test]
fn a_client_that_never_finishes_its_hello_is_dropped_and_an_attached_one_may_idle() {
    let app = listening(None);
    let mut idle = joined(&app);
    let mut silent = connect(&app);
    silent.set_read_timeout(Some(WAIT * 3)).unwrap();
    let started = Instant::now();
    let mut trickle = silent.try_clone().unwrap();
    let writer = std::thread::spawn(move || {
        while trickle.write_all(b" ").is_ok() && started.elapsed() < WAIT * 4 {
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    assert!(closed(&mut silent));
    assert!(started.elapsed() < WAIT * 3, "the time limit covers the whole line, not each read: {:?}", started.elapsed());
    writer.join().unwrap();
    writeln!(idle, "{}", json!({ "tool": "summary", "args": {} })).unwrap();
    let Ok(Event::Call(Asked { reply, .. })) = app.events.recv_timeout(WAIT) else { panic!("the idle client still calls") };
    reply.send(Ok(Value::Null)).unwrap();
}

#[test]
fn a_seventeenth_connection_waits_for_a_free_place() {
    let app = listening(None);
    let mut open: Vec<TcpStream> = (0..MAX_CONNECTIONS).map(|_| joined(&app)).collect();
    let mut refused = connect(&app);
    let _ = writeln!(refused, "{}", hello(&app));
    assert!(closed(&mut refused));
    assert!(app.events.try_recv().is_err());
    drop(open.pop());
    assert!(matches!(app.events.recv_timeout(WAIT), Ok(Event::Disconnected { .. })));
    let started = Instant::now();
    loop {
        let mut next = connect(&app);
        let _ = writeln!(next, "{}", hello(&app));
        if matches!(app.events.recv_timeout(Duration::from_millis(100)), Ok(Event::Connected { .. })) {
            break;
        }
        assert!(started.elapsed() < WAIT, "the place of the client that left is free again");
    }
}

#[test]
fn the_token_file_is_private_new_at_each_launch_and_gone_with_the_app() {
    let folder = crate::test_ref::scratch("attach-token");
    let app = listening(Some(&folder));
    let file = token_file(&folder, app.port);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), app.token.text());
    assert!(app.token.text().len() == 64 && app.token.text().bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "no temporary file stays");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let second = listening(Some(&folder));
    assert_ne!(second.token.text(), app.token.text());
    app.token.remove();
    assert!(!file.exists());
    std::fs::write(&file, "another app's token").unwrap();
    drop(app);
    assert!(file.exists(), "only the app's own token is removed");
    let kept = token_file(&folder, second.port);
    drop(second);
    assert!(!kept.exists());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_second_call_during_a_wait_is_refused_not_queued() {
    let app = listening(None);
    let mut client = joined(&app);
    client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut reader = BufReader::new(client.try_clone().unwrap());
    writeln!(client, "{}", json!({ "tool": "summary", "args": {} })).unwrap();
    let Ok(Event::Call(Asked { reply, .. })) = app.events.recv_timeout(WAIT) else { panic!("expected a call") };
    writeln!(client, "{}", json!({ "tool": "save", "args": {} })).unwrap();
    let mut refused = String::new();
    let read = reader.read_line(&mut refused);
    let _ = reply.send(Ok(json!({ "n": 1 })));
    let said_refused = read.is_ok_and(|read| read > 0) && serde_json::from_str::<Value>(&refused).is_ok_and(|value| value == json!({ "error": "a call is already waiting; cancel it first" }));
    let mut answered = String::new();
    let _ = reader.read_line(&mut answered);
    let said_n = serde_json::from_str::<Value>(&answered).is_ok_and(|value| value == json!({ "ok": { "n": 1 } }));
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut queued = false;
    while Instant::now() < deadline {
        match app.events.try_recv() {
            Ok(Event::Call(_)) => {
                queued = true;
                break;
            }
            Ok(_) => break,
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    assert!(said_refused, "the second call was not refused at once: line {refused:?}");
    assert!(said_n, "the first call was not answered: {answered:?}");
    assert!(!queued, "the second call was queued behind the first");
}

#[test]
fn silent_connections_do_not_lock_out_a_client_with_the_token() {
    let app = listening(None);
    let mut silent: Vec<TcpStream> = (0..3 * MAX_CONNECTIONS).map(|_| connect(&app)).collect();
    let started = Instant::now();
    let _client = joined(&app);
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    let first = Instant::now();
    assert!(closed(&mut silent[0]));
    assert!(first.elapsed() < Duration::from_secs(2), "the oldest silent connection is dropped at once: {:?}", first.elapsed());
}

#[test]
fn contract_the_documented_wire_fields_are_the_fields_the_parser_reads() {
    let read: BTreeSet<&str> = HELLO_FIELDS.into_iter().chain(CALL_FIELDS).chain([CANCEL_FIELD]).collect();
    assert_eq!(documented("### Fields a client sends"), read);
    let page = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ax/mcp.md"));
    for refusal in [OUTDATED, BUSY] {
        assert!(page.contains(&format!("`{refusal}`")), "{refusal}");
    }
}
