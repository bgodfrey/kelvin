use std::path::PathBuf;

use kelvin_engine::core::{Author, Call, DocId, Transaction};
use serde_json::json;

use super::super::model::AgentMode;
use super::super::workspace::sync;
use super::super::{State, View};
use kelvin_ax::programs::agents::{Agent, Launch, Like, passed_env};
use kelvin_ax::programs::run::Process;
use super::store::{Outcome, Turn};
use super::{Home, Menu, Running, toggle};

fn agent(like: Like, name: &str) -> Agent {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    Agent { name: name.to_owned(), like, program: home.join(".local/bin").join(name.to_lowercase()), args: Vec::new(), env: Vec::new(), configured: false }
}

fn opened(s: &mut State, agents: Vec<Agent>) {
    let store = std::env::temp_dir().join(format!("kelvin-agent-scene-{}", std::process::id()));
    s.agent_bar.home = Some(Home { config: store.join("agents.json"), work: store.join("work"), store, dirs: Vec::new(), kelvin: None });
    toggle(s);
    s.agent_bar.agents = agents;
    s.agent_bar.chosen = 0;
}

fn turn(prompt: &str, steps: &[&str], reply: &str, outcome: Outcome) -> Turn {
    Turn { image_count: 0, attachments: Vec::new(), agent: "Claude".into(), prompt: prompt.into(), steps: steps.iter().map(|step| (*step).to_owned()).collect(), reply: reply.into(), outcome, scripts: Vec::new(), points: Vec::new() }
}

pub fn empty(s: &mut State) {
    s.set_view(View::Board);
    opened(s, Vec::new());
}

pub fn none(s: &mut State) {
    empty(s);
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
    s.agent_bar.history.active.turns = vec![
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
    s.agents.seat(1, "Claude");
    s.follow_agent(1);
    let (reply, _) = std::sync::mpsc::channel();
    s.propose(1, calls, Some(asked), None, reply.into());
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
    let waiter = if cfg!(windows) { Launch { program: "powershell".into(), args: vec!["-NoProfile".into(), "-Command".into(), "Start-Sleep 600".into()], env: passed_env(Like::Claude, std::env::vars()), stdin: String::new(), files: Vec::new(), keep: None, acp: None } } else { Launch { program: "sleep".into(), args: vec!["600".into()], env: passed_env(Like::Claude, std::env::vars()), stdin: String::new(), files: Vec::new(), keep: None, acp: None } };
    let Ok(process) = Process::start(waiter, &std::env::temp_dir(), None) else {
        eprintln!("kelvin: scene set-up agentbar-waiting: the waiter process did not start");
        return false;
    };
    s.agent_bar.history.active.turns = vec![
        turn(
            "Review the power and decoupling",
            &["summary", "check  review"],
            "Only C1 (100 \u{b5}F) bridges VCC to GND, 33 mm from U2. Every chip lacks a local 100 nF capacitor; I would add one beside pin 14 of U2 and pin 4 of U1.",
            Outcome::Answered,
        ),
        turn("Move U2 3 mm right so its capacitor fits", &["summary", "find  kind part, ref U2", "edit  item.move U2"], "", Outcome::Running),
    ];
    s.agent_bar.running = Some(Running { process, run: "scene".into(), started: s.ui.now, sessions: vec![1], reader_done: false, fresh: false, key: String::new(), failed: None });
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
    s.agent_bar.history.active.turns = outcome.map(|(outcome, reply)| turn(crate::shell::checks::datasheets::ASKED, &[], reply, outcome)).into_iter().collect();
    s.agent_bar.open = false;
}

pub fn working(s: &mut State) {
    if working_run(s) {
        s.agents.seat(1, "Claude");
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
    s.agent_bar.agents.push(agent(Like::Acp, "Antigravity"));
    s.agent_bar.needs_access.push(agent(Like::Acp, "Grok Build"));
    s.agent_bar.menu = Some(Menu::Provider);
}

pub fn show_edits(s: &mut State) {
    tick_until(s, |s| s.agents.proposing.is_none());
    s.agent_bar.open = true;
    s.agent_bar.menu = Some(Menu::Edits);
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
    s.agent_bar.history.active.turns[1].reply = "**Clearance violations**\n\n| Part | Count | Status |\n|---|---:|---|\n| U2 | 6 | Move rejected |\n| C1 | 0 | Unchanged |".to_owned();
}

fn scripted(s: &mut State) {
    history(s);
    let mut nudged = turn("Nudge the selected parts 2 mm right", &["summary", "execute  a script"], "Moved U2 2 mm right. You accepted it.", Outcome::Answered);
    nudged.scripts = vec!["const step = 2;".to_owned()];
    s.agent_bar.history.active.turns.push(nudged);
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
    proposed(s, vec![Call { command: "item.delete".into(), args: json!({ "ids": [track] }) }], vec![Call { command: "item.delete".into(), args: json!({ "ids": [track] }) }]);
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
    s.agents.seat(1, "Claude");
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
    s.agent_bar.history.active.turns = vec![
        turn("Review the power and decoupling", &["summary", "find  kind capacitor", "check  review", "query  net VCC"], REVIEW, Outcome::Answered),
        turn("Move U2 3 mm right so its capacitor fits", &["find  kind part, ref U2", "edit  item.move U2"], "You rejected the move: it put 6 new clearance violations near `U2`.", Outcome::Answered),
    ];
    s.agent_bar.expanded_steps.insert(1);
    dock(s);
}

pub fn chat_top(s: &mut State) {
    chat(s);
    s.agent_bar.expanded_steps.clear();
    s.agent_bar.history.active.turns.truncate(1);
    s.agent_bar.history.active.choices.insert("Claude".into(), kelvin_ax::programs::models::Choice { model: "sonnet".into(), effort: "high".into() });
    s.agent_bar.edit = rune::TextEdit::new("Add a 100 nF capacitor beside pin 14 of U2 and another beside pin 4 of U1, then check the clearances around both");
}

pub fn chat_narrow(s: &mut State) {
    chat(s);
    super::chat::resize(s, 320.0);
}

pub fn chat_empty(s: &mut State) {
    bar(s);
    s.agent_bar.history.active.turns.clear();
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
    let turns = &mut s.agent_bar.history.active.turns;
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

fn tasks(s: &mut State, direction: super::tasks::Direction) {
    use super::super::ghost_diff::Drc;
    use super::store::Conversation;
    use super::tasks::Bot;
    s.set_view(View::Board);
    opened(s, vec![agent(Like::Claude, "Claude"), agent(Like::Codex, "Codex")]);
    let Some((calls, asked)) = move_u2(s) else { return };
    let Some((_, board)) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
    let Some(chip) = board.footprints.iter().find(|part| part.reference() == "U2") else { return };
    let neighbor = board.footprints.iter().filter(|part| part.pos.x > chip.pos.x)
        .min_by_key(|part| (i64::from(part.pos.x) - i64::from(chip.pos.x)).abs() + (i64::from(part.pos.y) - i64::from(chip.pos.y)).abs())
        .map(|part| part.reference()).unwrap_or("another part");
    let origin = format!("U2 is the {} with {} pads. **{}** is close to its right side. How much room do you need?", chip.value(), chip.pads.len(), neighbor);
    let answer = |id, bot, question: &str, reply: String| Conversation {
        id, bot, agent: Some("Claude".into()), turns: vec![turn(question, &["Read the board"], &reply, Outcome::Answered)], ..Default::default()
    };
    let count = |prefix: &str| board.footprints.iter().filter(|fp| fp.reference().starts_with(prefix)).count();
    s.agent_bar.history.saved = vec![
        answer(1, Bot::Reviewer, "Count the capacitors", format!("I found {} capacitor references.", count("C"))),
        answer(2, Bot::Parts, "How many parts are there?", format!("There are {} parts on the board.", board.footprints.len())),
        Conversation { id: 3, bot: Bot::Case, draft: "Check the mounting holes".into(), ..Default::default() },
        answer(4, Bot::Projects, "How much of the board is routed?", format!("I counted {} tracks and vias.", board.tracks.len())),
    ];
    s.agent_bar.history.active = answer(5, Bot::Layout, "I need room for a capacitor beside U2. Can we move the chip?", origin);
    super::tasks::enter(s, direction);
    proposed(s, calls, asked);
    tick_until(s, |s| s.agents.ghost.as_ref().is_some_and(|ghost| ghost.drc != Drc::Checking));
    let reply = match s.agents.ghost.as_ref().map(|g| &g.drc) {
        Some(Drc::Delta { new, .. }) if !new.is_empty() => {
            let collision = new.iter().find(|issue| issue.rule == "courtyards_overlap").and_then(|issue| issue.items.split_once(", "));
            if let Some((left, right)) = collision {
                format!("No. The space reserved for **{left}** would overlap **{right}**. I’d keep {left} in place and check the other side for the capacitor.")
            } else {
                format!("That move introduces **{} new violations**. I’d keep U2 in place.", new.len())
            }
        }
        Some(Drc::Delta { .. }) => "The local check found no new violations.".into(),
        _ => "I couldn’t check this move.".into(),
    };
    s.agent_bar.history.active.turns.push(turn("Try moving it 3 mm to the right. Will it still fit?", &["Found U2", "Moved U2 on a copy", "Checked the area around U2"], &reply, Outcome::Answered));
}

pub fn tasks_contacts(s: &mut State) {
    tasks(s, super::tasks::Direction::Contacts);
}

pub fn tasks_journal(s: &mut State) {
    tasks(s, super::tasks::Direction::Journal);
}

pub fn tasks_focus(s: &mut State) {
    tasks(s, super::tasks::Direction::Focus);
}

pub fn tasks_idea(s: &mut State) {
    opened(s, vec![agent(Like::Claude, "Claude"), agent(Like::Codex, "Codex"), agent(Like::Codex, "Codex · Work"), agent(Like::OpenCode, "OpenCode")]);
    super::tasks::enter(s, super::tasks::Direction::Contacts);
}

pub fn tasks_report(s: &mut State) {
    tasks_idea(s);
    let Some((_, board)) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()) else { return };
    let layers = board.copper_layer_count;
    let count = board.footprints.len();
    let request = "Count the parts. Check the copper layer count. Confirm delivery by Friday.";
    let answer = format!("I found **{count} footprints** on a **{layers}-layer board**. I still need a production quote to check delivery.");
    let mut entry = turn(request, &[], &answer, Outcome::Answered);
    entry.points = super::points::ask(request, &mut String::new());
    let report = json!([
        [1, true, format!("{count} footprints in the layout.")],
        [2, true, format!("{layers} copper layers enabled in Board Setup.")],
        [3, false, "No factory has confirmed a production slot or shipping time."],
    ]);
    super::points::receive(&mut entry, &format!("~~~kelvin-checks\n{report}\n~~~"));
    s.agent_bar.history.active.bot = super::tasks::Bot::Reviewer;
    s.agent_bar.history.active.turns.push(entry);
}

pub fn tasks_firmware(s: &mut State) {
    tasks_idea(s);
    s.agent_bar.history.active.bot = super::tasks::Bot::Firmware;
}

pub fn tasks_case(s: &mut State) {
    tasks_idea(s);
    s.agent_bar.history.active.bot = super::tasks::Bot::Case;
}

pub fn tasks_case_files(s: &mut State) {
    tasks_case(s);
    let Some(root) = std::env::var_os("KELVIN_SCENE_DIR") else { return };
    super::jobs::casing::inspect_built(s, PathBuf::from(root).join("case"), Vec::new());
}

pub fn tasks_disconnected(s: &mut State) {
    opened(s, Vec::new());
    super::tasks::enter(s, super::tasks::Direction::Contacts);
    s.agent_bar.edit = rune::TextEdit::new("I want a tiny weather sensor.");
}

pub fn tasks_brief(s: &mut State) {
    tasks_idea(s);
    let first = turn("I want a tiny weather sensor for my window.", &[],
        "What should it connect to? I’d use a cable if a laptop is nearby. That also keeps the sensor away from the laptop’s heat.", Outcome::Answered);
    let brief = kelvin_ax::project_run::Brief {
        title: "Window weather sensor".into(),
        purpose: "Measure the temperature and humidity by a window and send both readings to a laptop.".into(),
        size_mm: [36.0, 24.0], power: "5 V from the laptop".into(), connectors: "USB-C on the short edge".into(),
        quantity: 5, usd_per_board: 12.0, case: true,
        requirements: vec!["Report both readings over USB every minute.".into(), "Keep the sensor clear of heat from the regulator.".into()],
    };
    let mut next = turn("USB-C, please. Five boards, up to $12 each, with a case.", &[],
        &format!("I’ve allowed 36 × 24 mm and a vented case. You can adjust either before we start.\n~~~kelvin-brief\n{}\n~~~", serde_json::json!(brief)), Outcome::Answered);
    let chat = &mut s.agent_bar.history.active;
    super::jobs::project_answered(&mut next, &mut chat.project_run);
    chat.turns = vec![first, next];
}
