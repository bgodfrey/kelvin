pub(super) mod audit;
mod editor;
mod materials;
mod saved;
mod view;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use kelvin_ax::access::Job;
use kelvin_ax::project_run::{Brief, Built};
use kelvin_engine::threads::run_on_thread_or_here;
use serde::{Deserialize, Serialize};

use super::super::store::History;
use super::super::{Bar, Home, State, tasks};
use super::{Bot, Conversation, Folder, Live, Outcome, Phase, Record, Stage, Turn};
pub(super) use editor::Edit;
pub(in crate::shell::agentbar) use view::card;
pub(in crate::shell::agentbar) use editor::view as edit;
pub(in crate::shell::agentbar) use saved::recover;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::shell::agentbar) struct Project {
    brief: Brief,
    repair: bool,
    pub(super) product: Option<Product>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Version {
    brief: Brief,
    product: Product,
}

impl Project {
    fn revise(&mut self, brief: Brief) {
        if self.brief == brief { return; }
        let previous = std::mem::replace(&mut self.brief, brief);
        if let Some(product) = self.product.take() {
            self.earlier.push(Version { brief: previous, product });
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Product {
    run: String,
    attempt: u8,
    board: Built,
    review: Option<Review>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    case: Option<Result<kelvin_ax::project_run::CaseReport, String>>,
    package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    requirements: Vec<Decision>,
    concerns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    point: String,
    evidence: String,
    met: bool,
}

pub(super) enum Event {
    Step(String),
    Board(Product),
    End(Result<(Product, String), String>),
}

pub(super) fn outline(chat: &Conversation, prompt: &str) -> String {
    let current = chat.project_run.as_ref().map(|project| &project.brief);
    let reference = serde_json::json!(current);
    format!(r#"{prompt}

Current brief, as data
{reference}

Talk through the board before drawing. Ask one short question when a decision changes the design. Offer a practical default and explain the trade-off. When you know the purpose, power and connectors, propose a brief. Use the person's constraints and put each testable request in requirements. Keep the first reply useful even if they have never designed a board.

For a question, reply in ordinary text. For a proposed or revised brief, end with a single fenced kelvin-brief block containing this JSON shape, with realistic values for this request.
~~~kelvin-brief
{{"title":"Board name","purpose":"What it does","size_mm":[40,25],"power":"Power input","connectors":"Ports and their locations","quantity":5,"usd_per_board":12,"case":false,"requirements":["First check","Second check"]}}
~~~
State which details you assumed. The person can edit the brief before they approve it."#)
}

fn object(text: &str) -> &str {
    let text = text.trim();
    if let Some((_, body)) = text.split_once('\n').filter(|(head, _)| head.starts_with("~~~") || head.starts_with("\u{60}\u{60}\u{60}")) {
        return body.trim_end_matches('~').trim_end_matches('\u{60}').trim();
    }
    text
}

pub(in crate::shell::agentbar) fn answered(turn: &mut Turn, project: &mut Option<Project>) {
    let reply = turn.reply.trim();
    let marked = reply.rfind("kelvin-brief").or_else(|| reply.rfind("~~~json")).or_else(|| reply.rfind("\u{60}\u{60}\u{60}json"));
    if marked.is_none() && !(reply.starts_with('{') && reply.contains("\"size_mm\"")) { return; }
    let start = marked.unwrap_or(0);
    let Some(index) = reply[start..].find('{').map(|offset| start + offset) else { return };
    let Some(end) = reply.rfind('}').filter(|end| *end >= index) else { return };
    let prefix = reply[..start].trim_end_matches(['~', '\u{60}']).trim();
    let parsed = serde_json::from_str::<Brief>(&reply[index..=end]).map_err(|e| e.to_string())
        .and_then(|brief| { brief.validate()?; Ok(brief) });
    match parsed {
        Ok(brief) => {
            let update = project.is_some();
            if let Some(existing) = project {
                existing.revise(brief);
            } else {
                *project = Some(Project { brief, repair: true, product: None, earlier: Vec::new() });
            }
            turn.reply = if prefix.is_empty() {
                if update { "I updated the brief." } else { "Here’s a first brief. Check the details before we build." }.to_owned()
            } else { prefix.to_owned() };
        }
        Err(problem) => {
            turn.reply = format!("I couldn’t put that into a brief. {problem}");
        }
    }
}

pub(super) fn advance(events: &Receiver<Event>, product: &mut Option<Product>, turn: &mut Turn, changed: &mut bool) -> Result<Option<Stage>, String> {
    loop {
        match events.try_recv() {
            Ok(Event::Step(step)) => {
                turn.steps.push(step);
                *changed = true;
            }
            Ok(Event::Board(board)) => {
                *product = Some(board);
                *changed = true;
            }
            Ok(Event::End(result)) => {
                let (board, text) = result?;
                *product = Some(board);
                turn.reply = text;
                return Ok(Some(Stage::Answer));
            }
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => return Err("The build stopped unexpectedly. Your brief is saved.".into()),
        }
    }
}

pub(super) const BUILD: &str = "Build this board";

fn build(s: &mut State) {
    if let Err(problem) = begin(s) {
        s.agent_bar.problem = Some(problem);
    }
}

fn begin(s: &mut State) -> Result<(), String> {
    let bar = &mut s.agent_bar;
    if s.engine.is_some() || bar.project.is_some() || bar.busy() || bar.history.active.bot != Bot::Projects {
        return Err("Start a board from a Projects conversation with no design open.".into());
    }
    let project = bar.history.active.project_run.as_ref().ok_or("Review the brief first.")?.clone();
    if project.product.is_some() { return Err("Review the existing board before starting another build.".into()); }
    project.brief.validate()?;
    let account = bar.assignment("", None)?;
    if account.job != Job::Brief {
        return Err("The Projects bot needs access to the brief.".into());
    }
    let home = bar.home.clone().ok_or("Reopen Agent mode to load your account.")?;
    let run = super::super::run_id();
    let folder = Folder::new(&home.work, &run)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let stop = cancelled.clone();
    let (send, events) = mpsc::channel();
    let wake = s.waker.clone();
    let progress = move |event| {
        send.send(event).map_err(|_| "The build was stopped.".to_owned())?;
        if let Some(wake) = &wake { wake(); }
        Ok::<_, String>(())
    };
    let action = worker::Work { brief: project.brief, repair: project.repair, home, folder: folder.clone(), run: run.clone(),
        agent: account.agent, choice: account.choice, cancelled: stop };
    bar.problem = None;
    bar.select_account();
    let chat = &mut bar.history.active;
    let id = chat.id;
    let request = BUILD.to_owned();
    chat.task = Some(Record { run, request: request.clone(), bot: Bot::Projects, job: Job::Brief, stage: Stage::InProgress });
    chat.turns.push(Turn { image_count: 0, attachments: Vec::new(), agent: action.agent.name.clone(), prompt: request, steps: vec!["Preparing the pin plan".into()],
        reply: String::new(), outcome: Outcome::Running, scripts: Vec::new(), points: Vec::new() });
    bar.save();
    if bar.file().is_none_or(|file| bar.journal.unsaved.contains_key(&file)) {
        let error = bar.journal.problem.clone().unwrap_or_else(|| "Could not save this brief.".to_owned());
        if let Some(turn) = bar.history.active.turns.last_mut() { turn.outcome = Outcome::Failed(error.clone()); }
        if let Some(task) = &mut bar.history.active.task { task.stage = Stage::Interrupted; }
        bar.save();
        return Err(error);
    }
    let live = Live { started: s.ui.now, phase: Phase::Building(events), folder, job: Job::Brief, design: false,
        cancelled, failure: None, reader_done: false, product: None, scheduled: None, idea: false, answer: String::new() };
    bar.jobs.live.insert(id, live);
    run_on_thread_or_here("kelvin-board-build", move || {
        let result = action.build(&progress);
        if progress(Event::End(result)).is_err() { return; }
    });
    Ok(())
}

impl Product {
    fn root(&self, home: &Home) -> Result<PathBuf, String> {
        Folder::new(&home.work, &self.run)?.attempt(self.attempt, false)
    }
}

#[derive(Clone)]
pub(in crate::shell::agentbar) struct Opening {
    pub(in crate::shell::agentbar) file: PathBuf,
    destination: Destination,
}

#[derive(Clone)]
enum Destination {
    Design,
    Case,
    Chat(Bot, String),
}

fn open(s: &mut State, previous: Option<usize>) {
    if let Err(problem) = open_product(s, previous, Destination::Design) { s.agent_bar.problem = Some(problem); }
}

fn case(s: &mut State) {
    if let Err(problem) = open_product(s, None, Destination::Case) { s.agent_bar.problem = Some(problem); }
}

fn open_product(s: &mut State, previous: Option<usize>, destination: Destination) -> Result<(), String> {
    let bar = &mut s.agent_bar;
    if !bar.jobs.live.is_empty() {
        return Err("Wait for the other tasks to finish or stop them before opening the board.".into());
    }
    let home = bar.home.as_ref().ok_or("Missing local project folder.")?;
    let project = current(bar).ok_or("Missing board brief.")?;
    let product = match previous {
        None => project.product.as_ref(),
        Some(index) => project.earlier.get(index).map(|version| &version.product),
    }.ok_or("There is no board yet.")?;
    let root = product.root(home)?;
    let file = kelvin_ax::project_run::project(&root);
    if s.engine.is_some() {
        if bar.project.as_ref() != Some(&file) { return Err("Open the saved version of this board to inspect it.".into()); }
        arrive(s, destination);
        return Ok(());
    }
    if !file.is_file() { return Err("This copy has moved. Open the saved project from the editor.".into()); }
    saved::transfer(bar, &file, previous)?;
    bar.save();
    if let Some(error) = &bar.journal.problem { return Err(error.clone()); }
    bar.jobs.opening = Some(Opening { file: file.clone(), destination });
    crate::project_manager::open(s, &file, false);
    Ok(())
}

pub(in crate::shell::agentbar) fn attach(s: &mut State, tx: &mut rune::Tx) {
    if s.engine.is_some() || !s.agent_bar.jobs.live.is_empty() {
        s.agent_bar.problem = Some("Wait for your active tasks to finish before opening another board.".into());
        return;
    }
    let options = rune::FileDialogOptions { title: "Open a project in Agent mode".into(), ..Default::default() }
        .filter("KiCad project", &["kicad_pro"]);
    tx.open_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut rune::Tx| {
        if !tasks::shown(s) || s.engine.is_some() { return; }
        match result {
            Ok(Some(file)) => {
                let bar = &mut s.agent_bar;
                if !bar.jobs.live.is_empty() {
                    bar.problem = Some("Wait for your active tasks to finish before opening another board.".into());
                    return;
                }
                bar.save();
                if bar.journal.problem.is_some() { return; }
                let destination = Destination::Chat(bar.history.active.bot, bar.edit.text.clone());
                bar.jobs.opening = Some(Opening { file: file.clone(), destination });
                crate::project_manager::open(s, &file, false);
            }
            Ok(None) => {}
            Err(error) => s.agent_bar.problem = Some(error.to_string()),
        }
    });
}

pub(super) fn opened(s: &mut State) {
    if s.agent_bar.jobs.opening.is_none() { return; }
    let Some(path) = super::super::project_of(s) else { return };
    let Some(opening) = s.agent_bar.jobs.opening.take().filter(|op| op.file == path) else { return };
    if tasks::shown(s) { super::super::follow_project(s); } else { tasks::enter(s, tasks::Direction::Contacts); }
    arrive(s, opening.destination);
}

fn arrive(s: &mut State, destination: Destination) {
    match destination {
        Destination::Design => tasks::inspect(s),
        Destination::Case => {
            let bar = &s.agent_bar;
            let saved = current(bar).and_then(|p| p.product.as_ref()).and_then(|product| {
                let report = product.case.as_ref()?.as_ref().ok()?;
                let root = product.root(bar.home.as_ref()?).ok()?;
                Some((root.join("case"), report.openings.clone()))
            });
            if tasks::inspecting(s) { tasks::inspect(s); }
            tasks::open_bot(s, Bot::Case);
            if let Some((path, openings)) = saved {
                super::casing::inspect_built(s, path, openings);
            } else {
                super::casing::measure(s);
            }
        }
        Destination::Chat(bot, draft) => {
            if !draft.trim().is_empty() {
                super::super::select_chat(s, None);
                let bar = &mut s.agent_bar;
                bar.history.active.bot = bot;
                bar.bot_defaults(bot);
                bar.edit = rune::TextEdit::new(&draft);
                bar.save();
            } else if bot != Bot::Projects {
                tasks::open_bot(s, bot);
            }
        }
    }
}

fn current(bar: &Bar) -> Option<&Project> {
    bar.history.active.project_run.as_ref()
}
