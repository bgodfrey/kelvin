use std::path::PathBuf;
use std::sync::mpsc::{TryRecvError, channel};
use std::time::{Duration, Instant};

use kelvin_ax::do_tool::{self, Answer};
use serde_json::{Value, json};

use crate::shell::model::Proposal;
use crate::shell::{State, open};

const MOVE: &str = "const r = kelvin.footprint('U1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); return r.reference";

struct Driven {
    s: State,
    accept: bool,
    cards: Vec<Proposal>,
    tools: Vec<String>,
    dir: PathBuf,
}

fn driven(test: &str, accept: bool) -> Driven {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
    let dir = crate::test_ref::scratch(&format!("do-{test}")).join("project");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&dir.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s.agents.seat(1, "Probe");
    Driven { s, accept, cards: Vec::new(), tools: Vec::new(), dir }
}

fn through(driven: &mut Driven, tool: &str, args: Value) -> Result<Answer, String> {
    driven.tools.push(tool.to_owned());
    let (reply, answer) = channel();
    driven.s.agent_call(1, tool, &args, reply.into());
    let started = Instant::now();
    loop {
        driven.s.agent_events();
        driven.s.plugins_poll();
        driven.s.take_plugin_run();
        if let Some(card) = driven.s.doc.agent.proposal.clone() {
            driven.cards.push(card);
            driven.s.settle_proposal(driven.accept);
        }
        match answer.try_recv() {
            Ok(Ok(value)) => return Ok(Answer { text: value["text"].as_str().map_or_else(|| value.to_string(), str::to_owned), png_base64: Vec::new() }),
            Ok(Err(refusal)) => return Err(refusal),
            Err(TryRecvError::Disconnected) => panic!("{tool} dropped its reply"),
            Err(TryRecvError::Empty) => {}
        }
        assert!(started.elapsed() < Duration::from_secs(300), "{tool} did not answer");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn board(driven: &Driven) -> Vec<u8> {
    std::fs::read(driven.dir.join("pic_programmer.kicad_pcb")).unwrap()
}

fn placeless(text: &str, driven: &Driven) -> String {
    text.replace(&*driven.dir.parent().unwrap().file_name().unwrap().to_string_lossy(), "<test>")
}

fn both(test: &str, code: &str) -> (Driven, Driven, String) {
    let (mut legacy, mut new) = (driven(&format!("{test}-legacy"), false), driven(&format!("{test}-do"), false));
    let as_tool = through(&mut legacy, "execute", json!({ "code": code, "preview": false, "format": "json" })).expect_err("the legacy tool refuses");
    let as_do = do_tool::run(&mut new, &mut kelvin_ax::do_keys::Keys::default(), through, json!({ "code": code, "save": true })).expect_err("do refuses");
    assert_eq!(placeless(&as_tool, &legacy), placeless(&as_do, &new));
    assert_eq!(legacy.cards, new.cards);
    assert!(!new.tools.iter().any(|tool| tool == "save"), "{:?}", new.tools);
    assert_eq!(board(&legacy), board(&new));
    (legacy, new, as_do)
}

#[test]
fn a_changing_do_call_is_a_proposal_and_a_read_is_not() {
    let mut changing = driven("do-proposal-change", false);
    let untouched = board(&changing);
    let refused = do_tool::run(&mut changing, &mut kelvin_ax::do_keys::Keys::default(), through, json!({ "code": MOVE })).expect_err("the change waits for the person");
    assert_eq!(changing.cards.len(), 1, "{refused}");
    assert!(refused.contains("rejected the proposal"), "{refused}");
    assert_eq!(board(&changing), untouched);
    let mut reading = driven("do-proposal-read", true);
    let revision = reading.s.engine.as_ref().unwrap().revision();
    let answer = do_tool::run(&mut reading, &mut kelvin_ax::do_keys::Keys::default(), through, json!({ "code": "return kelvin.footprint('U1').reference" })).unwrap();
    assert!(reading.cards.is_empty(), "a read through do makes no proposal: {:?}", reading.cards);
    assert!(answer.text.contains("U1"), "{}", answer.text);
    through(&mut reading, "summary", json!({})).unwrap();
    assert!(reading.cards.is_empty(), "the read behind the attached open makes no proposal: {:?}", reading.cards);
    assert_eq!(reading.s.engine.as_ref().unwrap().revision(), revision);
}

#[test]
fn a_file_written_after_a_change_is_refused_through_do_as_through_execute() {
    let code = MOVE.replace("return r.reference", "kelvin.export.fab({house: 'jlcpcb', folder: 'fab'}); return r.reference");
    let (legacy, new, refusal) = both("export", &code);
    assert!(refusal.contains("not accepted"), "{refusal}");
    assert!(new.cards.is_empty() && !legacy.dir.join("fab").exists() && !new.dir.join("fab").exists());
}

#[test]
fn a_write_outside_the_project_is_refused_through_do_as_through_execute() {
    let (_, new, _) = both("outside", "return kelvin.export.fab({house: 'jlcpcb', folder: '../outside'})");
    assert!(!new.dir.parent().unwrap().join("outside").exists());
}

#[test]
fn attached_setup_needs_the_same_review_as_a_script_and_a_refusal_keeps_the_design() {
    let args = json!({"setup":{"title_block":{"title":"inspector's board"}},"save":true});
    let mut refused = driven("setup-refused", false);
    let before = board(&refused);
    let error = do_tool::run(&mut refused, &mut kelvin_ax::do_keys::Keys::default(), through, args.clone()).unwrap_err();
    assert!(error.contains("rejected the proposal"), "{error}");
    assert_eq!(refused.tools, ["execute"]);
    assert_eq!(refused.cards.len(), 1);
    assert_eq!(board(&refused), before);
    let mut approved = driven("setup-approved", true);
    let reply = do_tool::run(&mut approved, &mut kelvin_ax::do_keys::Keys::default(), through, args).unwrap().text;
    assert_eq!(approved.cards, refused.cards);
    assert_eq!(approved.tools.last().map(String::as_str), Some("save"), "{reply}");
    assert!(String::from_utf8(board(&approved)).unwrap().contains(r#"(title "inspector's board")"#), "{reply}");
}

#[test]
fn an_accepted_change_through_do_has_the_card_of_execute_and_is_saved_after_the_user_said_yes() {
    let (mut legacy, mut new) = (driven("accept-legacy", true), driven("accept-do", true));
    let untouched = board(&new);
    through(&mut legacy, "execute", json!({ "code": TITLE, "preview": false, "format": "json" })).unwrap();
    let reply = do_tool::run(&mut new, &mut kelvin_ax::do_keys::Keys::default(), through, json!({ "code": TITLE, "save": true, "verify": "none" })).unwrap().text;
    assert_eq!(legacy.cards, new.cards);
    assert_eq!(new.tools, ["execute", "summary", "check", "check", "check", "check", "save"], "{reply}");
    assert_ne!(board(&new), untouched);
    assert!(String::from_utf8(board(&new)).unwrap().contains(r#"(title "agent")"#), "{reply}");
}

const SHORT: &str = "const rows = kelvin.find({kind: 'pad', ref: 'U2', limit: 60}).pads; const a = rows.find(r => r.pad === 'U2.14'), b = rows.find(r => r.pad === 'U2.13'); kelvin.apply({command: 'board.add_track', args: {layer: 'F.Cu', start: [mm(a.x), mm(a.y)], end: [mm(b.x), mm(b.y)]}}); return 1;";

#[test]
fn an_accepted_change_that_adds_an_error_is_not_saved_by_that_call_or_the_next() {
    let mut new = driven("held-do", true);
    let untouched = board(&new);
    let first = do_tool::run(&mut new, &mut kelvin_ax::do_keys::Keys::default(), through, json!({ "code": SHORT, "save": true })).unwrap().text;
    assert!(first.contains("an error is new"), "{first}");
    let second = do_tool::run(&mut new, &mut kelvin_ax::do_keys::Keys::default(), through, json!({ "save": true })).unwrap().text;
    assert!(second.contains("an error is new"), "{second}");
    assert!(!new.tools.iter().any(|tool| tool == "save"), "{:?}", new.tools);
    assert_eq!(board(&new), untouched);
}

#[test]
fn a_preview_of_a_redo_is_refused_and_reaches_no_tool() {
    let mut new = driven("redo-preview", true);
    let untouched = board(&new);
    let refused = do_tool::run(&mut new, &mut kelvin_ax::do_keys::Keys::default(), through, json!({ "undo": "redo", "preview": true, "save": true })).expect_err("do refuses");
    assert!(refused.contains("no preview") && new.tools.is_empty(), "{refused} {:?}", new.tools);
    assert_eq!(board(&new), untouched);
}

fn user_draws_over_the_edge(driven: &mut Driven) {
    let call = kelvin_engine::core::Call { command: "board.add_track".into(), args: json!({ "layer": "F.Cu", "start": [80_000_000, 43_000_000], "end": [80_000_000, 39_000_000] }) };
    driven.s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
}

fn tracks(bytes: &[u8]) -> usize {
    String::from_utf8_lossy(bytes).matches("(segment").count()
}

const TITLE: &str = "kelvin.apply({command: 'board.set_page_settings', args: {title: 'agent'}}); return 1;";

fn the_user_draws_between_check_and_save(driven: &mut Driven, tool: &str, args: Value) -> Result<Answer, String> {
    if tool == "save" {
        user_draws_over_the_edge(driven);
    }
    through(driven, tool, args)
}

#[test]
fn attack3_an_edit_of_the_user_between_check_and_save_is_not_written() {
    let mut new = driven("c3-between", true);
    let clean = tracks(&board(&new));
    let reply = do_tool::run(&mut new, &mut kelvin_ax::do_keys::Keys::default(), the_user_draws_between_check_and_save, json!({ "code": TITLE, "save": true }));
    assert_eq!(tracks(&board(&new)), clean, "a track with an edge error, drawn after the check, is on disk: {reply:?}");
}

fn the_user_opens_another_project_before_the_save(driven: &mut Driven, tool: &str, args: Value) -> Result<Answer, String> {
    if tool == "save" {
        let other = driven.dir.parent().unwrap().join("other");
        std::fs::create_dir_all(&other).unwrap();
        for entry in std::fs::read_dir(&driven.dir).unwrap().flatten().filter(|entry| entry.path().is_file()) {
            std::fs::copy(entry.path(), other.join(entry.file_name())).unwrap();
        }
        let opened = open::open(&other.join("pic_programmer.kicad_pro"), driven.s.look(), None).unwrap();
        driven.s.install(opened);
        user_draws_over_the_edge(driven);
    }
    through(driven, tool, args)
}

fn pump_line(driven: &mut Driven, client: &mut std::net::TcpStream, received: &mut Vec<u8>, wait: Duration) -> bool {
    use std::io::Read as _;

    let deadline = Instant::now() + wait;
    loop {
        driven.s.agent_events();
        driven.s.plugins_poll();
        driven.s.take_plugin_run();
        if received.contains(&b'\n') {
            return true;
        }
        let mut chunk = [0u8; 1024];
        match client.read(&mut chunk) {
            Ok(0) => return received.contains(&b'\n'),
            Ok(read) => received.extend_from_slice(&chunk[..read]),
            Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return received.contains(&b'\n'),
        }
        if Instant::now() >= deadline {
            return received.contains(&b'\n');
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn pump_until_pending(driven: &mut Driven, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        driven.s.agent_events();
        driven.s.plugins_poll();
        driven.s.take_plugin_run();
        if driven.s.agents.pending.is_some() {
            return true;
        }
        if Instant::now() >= deadline {
            return driven.s.agents.pending.is_some();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn first_line(received: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(received).ok()?;
    let line = text.lines().next()?;
    serde_json::from_str(line).ok()
}

#[test]
fn cancelling_a_waiting_do_withdraws_the_proposal() {
    use std::io::Write as _;
    use std::net::TcpStream;

    let mut driven = driven("cancel-do", false);
    let before = driven.s.engine.as_ref().unwrap().revision();
    let u1_before = {
        let engine = driven.s.engine.as_ref().unwrap();
        let index = engine.ax().names().part("U1").unwrap() as usize;
        engine.design().board.as_ref().unwrap().1.footprints[index].pos.x
    };
    let listening = crate::shell::attach::listen(0, None, std::sync::Arc::new(|| {})).unwrap();
    let port = listening.port;
    let token = listening.token.text().to_owned();
    driven.s.agents.events = Some(listening.events);
    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    writeln!(client, "{}", json!({ "hello": "Probe", "token": token })).unwrap();
    writeln!(client, "{}", json!({ "tool": "execute", "args": { "code": MOVE, "preview": false, "format": "json" } })).unwrap();
    assert!(pump_until_pending(&mut driven, Duration::from_secs(30)), "the proposal never waited for the user");
    writeln!(client, "{}", json!({ "cancel": true })).unwrap();
    let mut received: Vec<u8> = Vec::new();
    let answered = pump_line(&mut driven, &mut client, &mut received, Duration::from_secs(15));
    let pending_after = driven.s.agents.pending.is_some();
    let proposal_after = driven.s.doc.agent.proposal.is_some();
    let revision_after = driven.s.engine.as_ref().unwrap().revision();
    let withdrew = driven.s.ui.toasts.iter().any(|toast| toast.title == "The agent withdrew its proposal.");
    let refusal = first_line(&received);
    if driven.s.agents.pending.is_some() {
        driven.s.settle_proposal(false);
        let _ = pump_line(&mut driven, &mut client, &mut received, Duration::from_secs(15));
    }
    writeln!(client, "{}", json!({ "tool": "execute", "args": { "code": MOVE, "preview": false, "format": "json" } })).unwrap();
    assert!(pump_until_pending(&mut driven, Duration::from_secs(30)), "the next proposal never waited for the user");
    driven.s.settle_proposal(true);
    let mut second: Vec<u8> = Vec::new();
    let second_answered = pump_line(&mut driven, &mut client, &mut second, Duration::from_secs(15));
    let revision_final = driven.s.engine.as_ref().unwrap().revision();
    let u1_final = {
        let engine = driven.s.engine.as_ref().unwrap();
        let index = engine.ax().names().part("U1").unwrap() as usize;
        engine.design().board.as_ref().unwrap().1.footprints[index].pos.x
    };
    let accepted = first_line(&second);
    assert!(answered, "the client never read an answer to the cancelled call");
    assert!(!pending_after, "the proposal stayed pending after the cancel");
    assert!(!proposal_after, "the proposal card stayed after the cancel");
    assert_eq!(revision_after, before, "the design changed although the proposal was withdrawn");
    assert!(withdrew, "the app did not toast the withdrawal: {:?}", driven.s.ui.toasts.iter().map(|toast| &toast.title).collect::<Vec<_>>());
    assert_eq!(refusal, Some(json!({ "error": "cancelled by the client" })));
    assert!(second_answered, "the next call was not answered");
    assert!(accepted.as_ref().is_some_and(|line| line.get("ok").is_some()), "the next call did not succeed: {accepted:?}");
    assert_eq!(u1_final, u1_before + 1_000_000, "the retried change was not applied exactly once (revision {revision_final} from {before})");
}

#[test]
fn attack3_the_save_of_a_do_does_not_write_a_project_it_never_checked() {
    let mut new = driven("c3-switch", true);
    let clean = tracks(&board(&new));
    let reply = do_tool::run(&mut new, &mut kelvin_ax::do_keys::Keys::default(), the_user_opens_another_project_before_the_save, json!({ "code": TITLE, "save": true }));
    let other = std::fs::read(new.dir.parent().unwrap().join("other/pic_programmer.kicad_pcb")).unwrap();
    assert_eq!(tracks(&other), clean, "project B, never checked, was written with the user's unsaved error: {reply:?}");
}
