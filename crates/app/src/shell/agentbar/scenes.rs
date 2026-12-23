use std::path::PathBuf;

use kelvin_engine::core::{Author, Call, DocId, Transaction};
use serde_json::json;

use super::super::model::AgentMode;
use super::super::workspace::sync;
use super::super::{State, View};
use super::agents::{Agent, Launch, Like, passed_env};
use super::run::Process;
use super::store::{Outcome, Turn};
use super::{Home, Menu, Running, toggle};

fn agent(like: Like, name: &str) -> Agent {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    Agent { name: name.to_owned(), like, program: home.join(".local/bin").join(name.to_lowercase()), env: Vec::new(), configured: false }
}

fn opened(s: &mut State, agents: Vec<Agent>) {
    let store = std::env::temp_dir().join(format!("kelvin-agent-scene-{}", std::process::id()));
    s.agent_bar.home = Some(Home { store, dirs: Vec::new(), config: std::env::temp_dir().join("kelvin-agent-scene-none.json"), ..Home::of_this_computer() });
    toggle(s);
    s.agent_bar.agents = agents;
    s.agent_bar.chosen = 0;
}

fn turn(prompt: &str, steps: &[&str], reply: &str, outcome: Outcome) -> Turn {
    Turn { agent: "Claude".into(), prompt: prompt.into(), steps: steps.iter().map(|step| (*step).to_owned()).collect(), reply: reply.into(), outcome, scripts: Vec::new() }
}

pub fn empty(s: &mut State) {
    s.set_view(View::Board);
    opened(s, Vec::new());
}

pub fn none(s: &mut State) {
    empty(s);
    s.agent_bar.problem = Some(super::agents::CODEX_UNFENCED_ON_WINDOWS.to_owned());
}

pub fn first_use(s: &mut State) {
    s.set_view(View::Board);
    opened(s, vec![agent(Like::Claude, "Claude Code")]);
}

pub fn offer(s: &mut State) {
    s.set_view(View::Board);
    super::offer_toast(s, "Claude Code");
}

pub fn no_project(s: &mut State) {
    opened(s, vec![agent(Like::Claude, "Claude"), agent(Like::Codex, "Codex")]);
}

pub fn bar(s: &mut State) {
    s.set_view(View::Board);
    opened(s, Vec::new());
    sample(s);
}

pub fn sample(s: &mut State) {
    s.agent_bar.open = true;
    s.agent_bar.agents = vec![agent(Like::Claude, "Claude"), agent(Like::Codex, "Codex")];
    s.agent_bar.chosen = 0;
    s.agent_bar.conversation.turns = vec![
        turn(
            "Review the power and decoupling",
            &["summary", "check  review"],
            "Only C1 (100 µF) bridges VCC to GND, 33 mm from U2. Every chip lacks a local 100 nF capacitor; I would add one beside pin 14 of U2 and pin 4 of U1.",
            Outcome::Answered,
        ),
        turn("Move U2 3 mm right so its capacitor fits", &["find  kind part, ref U2", "edit  item.move U2"], "You rejected the move: it put 6 new clearance violations near U2.", Outcome::Answered),
    ];
    s.agent_bar.edit = rune::TextEdit::new("Add a 100 nF capacitor beside pin 14 of U2");
}

fn part(s: &State, name: &str) -> Option<String> {
    let engine = s.engine.as_ref()?;
    let (_, board) = engine.design().board.as_ref()?;
    let index = engine.ax().names().part(name).ok()?;
    Some(board.footprints[index as usize].uuid.to_string())
}

fn proposed(s: &mut State, calls: Vec<Call>, asked: Vec<Call>) {
    s.set_view(View::Board);
    s.agents.sessions.push((1, "Claude".into(), 0.0));
    let (reply, _) = std::sync::mpsc::channel();
    s.propose(1, calls, Some(asked), None, reply);
    s.agent_status("edit".into());
}

fn move_u2(s: &mut State) -> Option<(Vec<Call>, Vec<Call>)> {
    let moved = part(s, "U2")?;
    Some((vec![Call { command: "item.move".into(), args: json!({ "ids": [moved], "dx": 3_000_000 }) }], vec![Call { command: "item.move".into(), args: json!({ "ids": ["U2"], "dx": 3 }) }]))
}

fn dnp_u1(s: &State) -> Option<(Call, Call)> {
    let id = part(s, "U1")?;
    Some((Call { command: "board.set_footprint_properties".into(), args: json!({ "selection": [id], "dnp": true }) }, Call { command: "board.set_footprint_properties".into(), args: json!({ "selection": ["U1"], "dnp": true }) }))
}

pub fn ghost_fields(s: &mut State) {
    let Some((call, asked)) = dnp_u1(s) else {
        eprintln!("kelvin: scene set-up agentbar-ghost-fields: no part U1");
        return;
    };
    proposed(s, vec![call], vec![asked]);
    tick_until(s, |s| s.agents.ghost.is_some());
    s.agent_bar.menu = Some(Menu::Edits);
}

pub fn ghost_edits(s: &mut State) {
    let (Some((moved, moved_asked)), Some((call, asked))) = (move_u2(s), dnp_u1(s)) else {
        eprintln!("kelvin: scene set-up agentbar-ghost-edits: no part U1 or U2");
        return;
    };
    proposed(s, moved.into_iter().chain([call]).collect(), moved_asked.into_iter().chain([asked]).collect());
    tick_until(s, |s| s.agents.ghost.is_some());
    s.agent_bar.menu = Some(Menu::Edits);
}

pub fn ghost(s: &mut State) {
    let Some((calls, asked)) = move_u2(s) else {
        eprintln!("kelvin: scene set-up agentbar-ghost: no part U2 to move");
        return;
    };
    proposed(s, calls, asked);
}

fn working_run(s: &mut State) -> bool {
    s.set_view(View::Board);
    opened(s, vec![agent(Like::Claude, "Claude"), agent(Like::Codex, "Codex")]);
    let waiter = if cfg!(windows) { Launch { program: "powershell".into(), args: vec!["-NoProfile".into(), "-Command".into(), "Start-Sleep 600".into()], env: passed_env(Like::Claude, std::env::vars()), stdin: String::new(), files: Vec::new(), keep: None } } else { Launch { program: "sleep".into(), args: vec!["600".into()], env: passed_env(Like::Claude, std::env::vars()), stdin: String::new(), files: Vec::new(), keep: None } };
    let Ok(process) = Process::start(&waiter, &std::env::temp_dir(), None) else {
        eprintln!("kelvin: scene set-up agentbar-waiting: the waiter process did not start");
        return false;
    };
    s.agent_bar.conversation.turns = vec![
        turn(
            "Review the power and decoupling",
            &["summary", "check  review"],
            "Only C1 (100 \u{b5}F) bridges VCC to GND, 33 mm from U2. Every chip lacks a local 100 nF capacitor; I would add one beside pin 14 of U2 and pin 4 of U1.",
            Outcome::Answered,
        ),
        turn("Move U2 3 mm right so its capacitor fits", &["summary", "find  kind part, ref U2", "edit  item.move U2"], "", Outcome::Running),
    ];
    s.agent_bar.running = Some(Running { process, run: "scene".into(), started: s.ui.now, sessions: vec![1], reader_done: false, key: String::new() });
    true
}

pub(in crate::shell) fn check_run(s: &mut State, connected: bool, outcome: Option<(Outcome, &str)>) {
    let agents = if connected { vec![agent(Like::Claude, "Claude")] } else { Vec::new() };
    let running = matches!(outcome, Some((Outcome::Running, _)));
    if running && !working_run(s) {
        return;
    }
    if !running {
        opened(s, agents);
    }
    s.agent_bar.conversation.turns = outcome.map(|(outcome, reply)| turn(crate::shell::checks::datasheets::ASKED, &[], reply, outcome)).into_iter().collect();
    s.agent_bar.open = false;
}

pub fn working(s: &mut State) {
    if working_run(s) {
        s.agents.sessions.push((1, "Claude".into(), 0.0));
        s.agent_status("Looking at the board".into());
    }
}

pub fn waiting(s: &mut State) {
    if !working_run(s) {
        return;
    }
    let Some((calls, asked)) = move_u2(s) else {
        eprintln!("kelvin: scene set-up agentbar-waiting: no part U2 to move");
        return;
    };
    proposed(s, calls, asked);
}

pub fn details(s: &mut State) {
    waiting(s);
    s.agent_bar.menu = Some(Menu::Edits);
}

pub fn provider_menu(s: &mut State) {
    bar(s);
    s.agent_bar.menu = Some(Menu::Provider);
}

pub fn mode_menu(s: &mut State) {
    bar(s);
    s.agent_bar.menu = Some(Menu::Mode);
}

pub fn mode_menu_read_only(s: &mut State) {
    mode_menu(s);
    s.agent_bar.level = kelvin_ax::access::Level::Read;
}

pub fn history(s: &mut State) {
    bar(s);
    s.agent_bar.menu = Some(Menu::History);
}

fn scripted(s: &mut State) {
    history(s);
    let mut nudged = turn("Nudge the selected parts 2 mm right", &["summary", "execute  a script"], "Moved U2 2 mm right. You accepted it.", Outcome::Answered);
    nudged.scripts = vec!["const step = 2;".to_owned()];
    s.agent_bar.conversation.turns.push(nudged);
}

pub fn save_command(s: &mut State) {
    scripted(s);
}

pub fn save_command_name(s: &mut State) {
    scripted(s);
    super::save::begin(s, 2);
}

pub fn save_command_done(s: &mut State) {
    scripted(s);
    s.agent_bar.save.saved = Some((2, "Nudge the selected parts 2 mm right".to_owned()));
}

fn settle_board_check(s: &mut State) {
    sync::check_now(s);
    tick_until(s, |s| {
        sync::poll(s, s.ui.now);
        !sync::checking(s)
    });
}

pub fn waiting_stale(s: &mut State) {
    waiting(s);
    tick_until(s, |s| s.agents.ghost.is_some());
    user_deletes_u2(s);
    tick_until(s, |s| s.agents.ghost.as_ref().is_some_and(|ghost| ghost.stale.is_some()));
    settle_board_check(s);
}

pub fn added(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else {
        eprintln!("kelvin: scene set-up agentbar-added: no engine is open");
        return;
    };
    let design = engine.design();
    let Some(file) = design.file(DocId::Board).file_name().map(|name| name.to_string_lossy().into_owned()) else {
        eprintln!("kelvin: scene set-up agentbar-added: the board has no file name");
        return;
    };
    let Some(at) = design.board.as_ref().and_then(|(_, board)| engine.ax().names().part("U2").ok().map(|index| board.footprints[index as usize].pos)) else {
        eprintln!("kelvin: scene set-up agentbar-added: no part U2 on the board");
        return;
    };
    let (x, y) = (f64::from(at.x) / 1e6, f64::from(at.y) / 1e6 + 8.0);
    let track = format!("(segment (start {x} {y}) (end {} {y}) (width 0.5) (layer \"F.Cu\") (net \"VCC\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\"))", x + 12.0);
    let call = Call { command: "item.add".into(), args: json!({ "document": file, "text": track }) };
    proposed(s, vec![call.clone()], vec![call]);
    tick_until(s, |s| s.agents.ghost.is_some());
    if let Some(bounds) = s.agents.ghost.as_ref().and_then(|ghost| ghost.bounds()) {
        let (lo, hi) = (bounds.origin(), bounds.end());
        let centre = [f64::from(lo.x + hi.x) / 2.0, f64::from(lo.y + hi.y) / 2.0];
        let wide = f64::from((hi.x - lo.x).abs()).max(20_000_000.0) * 2.5;
        let viewport = s.canvases[super::super::BOARD].viewport();
        s.canvases[super::super::BOARD].jump_to((centre, viewport[0].max(1.0) / wide));
    }
}

pub fn removed(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else {
        eprintln!("kelvin: scene set-up agentbar-removed: no engine is open");
        return;
    };
    let Some((_, board)) = engine.design().board.as_ref() else {
        eprintln!("kelvin: scene set-up agentbar-removed: no board is open");
        return;
    };
    let Some(track) = board.tracks.iter().find_map(|track| match track {
        kelvin_engine::pcb::track::BoardTrack::Track(track) if kelvin_engine::ax::mm(i64::from((track.end.x - track.start.x).abs() + (track.end.y - track.start.y).abs())) > 10.0 => Some(track.uuid.to_string()),
        _ => None,
    }) else {
        eprintln!("kelvin: scene set-up agentbar-removed: no track longer than 10 mm");
        return;
    };
    proposed(s, vec![Call { command: "item.delete".into(), args: json!({ "ids": [track.clone()] }) }], vec![Call { command: "item.delete".into(), args: json!({ "ids": [track] }) }]);
}

pub(super) fn user_deletes_u2(s: &mut State) {
    let Some(u2) = part(s, "U2") else {
        eprintln!("kelvin: scene set-up agentbar-stale: no part U2 to delete");
        return;
    };
    if let Some(engine) = s.engine.as_mut() {
        engine.apply(Transaction { label: "user delete".into(), author: Author::Human, calls: vec![Call { command: "item.delete".into(), args: json!({ "ids": [u2] }) }] }).expect("scene agentbar user_deletes_u2: item.delete");
    }
}

fn tick_until(s: &mut State, done: impl Fn(&mut State) -> bool) {
    let started = std::time::Instant::now();
    while !done(s) && started.elapsed().as_secs() < 30 {
        s.agent_events();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

pub fn stale(s: &mut State) {
    let Some((calls, asked)) = move_u2(s) else {
        eprintln!("kelvin: scene set-up agentbar-stale: no part U2 to move");
        return;
    };
    proposed(s, calls, asked);
    tick_until(s, |s| s.agents.ghost.is_some());
    user_deletes_u2(s);
    tick_until(s, |s| s.agents.ghost.as_ref().is_some_and(|ghost| ghost.stale.is_some()));
    settle_board_check(s);
}

pub fn presence_why(s: &mut State) {
    s.set_view(View::Board);
    s.agents.sessions.push((1, "Claude".into(), 0.0));
    s.agent_status(super::super::agent::activity("execute", &json!({ "why": "Moving 6 capacitors near U3" })));
}

fn run(s: &mut State, stale: bool) {
    presence_why(s);
    s.doc.agent.mode = AgentMode::ApplyThenReview;
    let ids: Vec<_> = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref())
        .into_iter().flat_map(|(_, board)| &board.footprints).take(12).map(|footprint| (footprint.uuid.to_string(), footprint.reference().to_string())).collect();
    if ids.len() != 12 {
        eprintln!("kelvin: scene set-up agent-run needs 12 footprints");
        return;
    }
    for (id, name) in ids {
        s.start_run_step(1);
        let moved = s.engine.as_mut().unwrap().apply(Transaction {
            label: format!("Move {name}"),
            author: Author::Agent { name: "Claude".into() },
            calls: vec![Call { command: "item.move".into(), args: json!({ "ids": [id], "dx": 1_000_000 }) }],
        }).expect("the scene footprint moves");
        s.record_run_step(1, "Claude", &moved.description, &moved.diff);
    }
    s.agent_status("Moved 12 footprints".into());
    if stale {
        user_deletes_u2(s);
        settle_board_check(s);
    }
    tick_until(s, |s| s.agents.run_card.as_ref().is_some_and(|card| card.review.is_some()));
}

pub fn run_card(s: &mut State) {
    run(s, false);
}

pub fn run_card_stale(s: &mut State) {
    run(s, true);
}

pub fn stale_before_the_ghost(s: &mut State) {
    let Some((calls, asked)) = move_u2(s) else {
        eprintln!("kelvin: scene set-up agentbar-stale: no part U2 to move");
        return;
    };
    proposed(s, calls, asked);
    tick_until(s, |s| s.agents.proposing.is_none());
    user_deletes_u2(s);
    s.agents.ghost = None;
    s.agents.ghost_job = None;
    tick_until(s, |s| s.agents.ghost.is_some());
    settle_board_check(s);
    s.agent_bar.menu = Some(Menu::Edits);
}

const REVIEW: &str = "Two things stand out on the supply.\n\n### Decoupling\n\n`U2` and `U1` share **C1 (100 \u{b5}F)**, 33 mm from `U2`. Neither chip has a local capacitor:\n\n| Part | Pin | Nearest capacitor | Distance |\n|---|---|---|---|\n| U1 | 4 | C1 | 41 mm |\n| U2 | 14 | C1 | 33 mm |\n| U5 | 20 | C2 | 12 mm |\n\n### What I would change\n\n1. Add 100 nF beside pin 14 of `U2`.\n2. Add 100 nF beside pin 4 of `U1`.\n3. Widen the `VCC` track from D11 to 0.8 mm.\n\n```\nVCC  0.50 mm  1.2 A  +18 \u{b0}C\nVCC  0.80 mm  1.2 A  +10 \u{b0}C\n```\n\nNothing on the board has been changed yet.";

fn dock(s: &mut State) {
    super::chat::set(s, true);
    s.agent_bar.edit = rune::TextEdit::default();
    s.agent_bar.edit.focused = true;
}

pub fn chat(s: &mut State) {
    bar(s);
    s.agent_bar.conversation.turns = vec![
        turn("Review the power and decoupling", &["summary", "find  kind capacitor", "check  review", "query  net VCC"], REVIEW, Outcome::Answered),
        turn("Move U2 3 mm right so its capacitor fits", &["find  kind part, ref U2", "edit  item.move U2"], "You rejected the move: it put 6 new clearance violations near `U2`.", Outcome::Answered),
    ];
    s.agent_bar.expanded_steps.insert(1);
    dock(s);
}

pub fn chat_top(s: &mut State) {
    chat(s);
    s.agent_bar.expanded_steps.clear();
    s.agent_bar.conversation.turns.truncate(1);
    s.agent_bar.conversation.choices.insert("Claude".into(), super::models::Choice { model: "sonnet".into(), effort: "high".into() });
    s.agent_bar.edit = rune::TextEdit::new("Add a 100 nF capacitor beside pin 14 of U2 and another beside pin 4 of U1, then check the clearances around both");
}

pub fn chat_narrow(s: &mut State) {
    chat(s);
    super::chat::resize(s, 320.0);
}

pub fn chat_empty(s: &mut State) {
    bar(s);
    s.agent_bar.conversation.turns.clear();
    dock(s);
}

pub fn chat_working(s: &mut State) {
    working(s);
    dock(s);
}

pub fn chat_review(s: &mut State) {
    waiting(s);
    dock(s);
    tick_until(s, |s| s.agents.ghost.is_some());
}

pub fn chat_review_narrow(s: &mut State) {
    chat_review(s);
    super::chat::resize(s, 320.0);
}

pub fn chat_review_details(s: &mut State) {
    chat_review(s);
    s.agent_bar.menu = Some(Menu::Edits);
}

pub fn chat_menu(s: &mut State) {
    chat(s);
    s.agent_bar.menu = Some(Menu::Provider);
}

pub fn chat_mode_menu(s: &mut State) {
    chat(s);
    s.agent_bar.menu = Some(Menu::Mode);
}

pub fn chat_failed(s: &mut State) {
    chat(s);
    let turns = &mut s.agent_bar.conversation.turns;
    turns.push(turn("Route the VCC net on F.Cu", &["summary"], "", Outcome::Stopped));
    let mut failed = turn("Route the VCC net on F.Cu", &["summary", "execute  a script"], "", Outcome::Failed("Codex ended before it answered: the usage limit of this account is reached.".into()));
    failed.agent = "Codex".into();
    turns.push(failed);
}

pub fn chat_none(s: &mut State) {
    empty(s);
    dock(s);
}

pub fn chat_dark(s: &mut State) {
    chat(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}
