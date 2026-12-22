use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use kelvin_ax::access::Level;
use kelvin_ax::attach::tool_name;
use kelvin_ax::ax::{Out, Reply, Started, Syntax, TOOLS, Views, base64, format_of, syntax_of};
use kelvin_engine::ax::{self as facade, AxError, Doc, Fault, batch_error};
use kelvin_engine::core::{Applied, Author, COMMANDS, Call, DocId, Editor, Engine, QUERIES, describe};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use rune::Waker;
use serde_json::{Value, json};

use super::model::{AgentMode, AgentSession, Proposal};
use super::plugins::Change;
use super::{BoardChange, State, View};
use crate::shell::feedback::Kind;

mod bound;
pub(super) mod benchmark;
#[cfg(test)]
mod do_tests;
#[cfg(test)]
mod show_tests;
pub(super) mod level;
mod follow;
mod observe;
mod outside;
mod practice;
mod review;
pub(super) use review::RunCard;
mod seen;
mod stale;
pub(super) mod show;
pub(super) mod show_scenes;
mod sheet_ghost;
mod wire;
pub use sheet_ghost::SheetGhost;
pub use wire::{Event, Listening, PORT_VAR, Token, listen, port};

const SUMMARY_COMMANDS: usize = 4;
type Previewed = Result<(kelvin_engine::core::Diff, HashSet<Kiid>, Vec<std::path::PathBuf>), kelvin_engine::core::BatchError>;
const OTHER_PROJECT: &str = "the user opened another project; the call did not finish on it, so run it again";
const WIRE_NAMES: [&str; 8] = ["execute", "plugin", "vcs", "project", "preview_batch", "redo", "apply_batch", observe::OBSERVE];

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectKey {
    pub dir: std::path::PathBuf,
    pub nonce: u64,
}

pub struct Pending {
    pub project: Option<ProjectKey>,
    pub session: u64,
    pub asked: Vec<Call>,
    pub author: String,
    pub revision: u64,
    pub change: Change,
    pub changed: HashSet<Kiid>,
    pub bounds: Option<(V2, V2)>,
    pub was: Option<Option<(V2, V2)>>,
    pub named: Option<Out>,
    pub reply: Option<Sender<Result<Value, String>>>,
}

#[derive(Default)]
pub struct Agents {
    pub events: Option<Receiver<Event>>,
    pub sessions: Vec<(u64, String, f64)>,
    pub port: Option<u16>,
    pub token: Option<Arc<Token>>,
    pub ghost: Option<super::ghost_diff::Ghost>,
    pub(super) ghost_job: Option<GhostJob>,
    pub(super) proposing: Option<Proposing>,
    ghost_for: Option<u64>,
    pub(super) sheet_ghost: SheetGhost,
    pub pending: Option<Pending>,
    pub(super) run_card: Option<Box<RunCard>>,
    next_run: u64,
    views: Views,
    docs: Vec<Doc>,
    cancelled: Arc<Mutex<Vec<u64>>>,
    running_session: Option<u64>,
    running: Option<JoinHandle<Views>>,
    queued: VecDeque<Event>,
    project: Arc<Mutex<u64>>,
    named: Vec<String>,
    pub(super) wake_window: Option<Waker>,
    denied: Vec<u64>,
    stopped_runs: Vec<String>,
    levels: BTreeMap<u64, level::SessionLevel>,
    bound: BTreeMap<u64, bound::Binding>,
    now: f64,
    seen: stale::SeenBy,
    pub(super) pointing: Option<show::Pointing>,
}


pub(super) struct Proposing {
    session: u64,
    calls: Vec<Call>,
    asked: Option<Vec<Call>>,
    named: Option<Out>,
    reply: Sender<Result<Value, String>>,
    revision: u64,
    preview: JoinHandle<Previewed>,
}

pub(super) struct GhostJob {
    revision: u64,
    frame: bool,
    handle: JoinHandle<Option<super::ghost_diff::Ghost>>,
}

impl Agents {
    pub(crate) fn listening(&mut self, listening: Listening) {
        self.port = Some(listening.port);
        self.token = Some(listening.token);
        self.events = Some(listening.events);
    }

    pub(crate) fn serves(&self, event: &Event) -> bool {
        event.session().is_some_and(|session| self.sessions.iter().any(|known| known.0 == session))
    }

    pub(crate) fn denies(&self, event: &Event) -> bool {
        match event {
            Event::Connected { run: Some(run), .. } => self.stopped_runs.contains(run),
            _ => event.session().is_some_and(|session| self.denied.contains(&session)),
        }
    }

    pub(crate) fn deny(&mut self, run: &str, sessions: &[u64]) {
        self.stopped_runs.push(run.to_owned());
        self.denied.extend(sessions);
        self.sessions.retain(|known| !sessions.contains(&known.0));
    }

    pub(crate) fn turn_away(&mut self, event: Event) {
        match event {
            Event::Connected { session, .. } => self.denied.push(session),
            Event::Call { reply, .. } => {
                let _ = reply.send(Err("the user stopped this agent in Kelvin; it can do nothing more".into()));
            }
            Event::Cancel { .. } => {}
            Event::Disconnected { session } => self.denied.retain(|known| *known != session),
        }
    }

    pub(crate) fn queue(&mut self, event: Event) {
        self.queued.push_back(event);
    }

    pub(crate) fn waits_for_review(&self) -> Option<&str> {
        self.pending.as_ref().map(|pending| pending.author.as_str())
    }
}

struct AboutToWrite {
    documents: Vec<(DocId, PathBuf)>,
    rules: Option<PathBuf>,
    project: Option<PathBuf>,
}

fn about_to_write(engine: &Engine) -> AboutToWrite {
    let design = engine.design();
    let mut docs: BTreeSet<DocId> = engine.modified().clone();
    if let Some(schematic) = design.schematic.as_ref().filter(|_| engine.writes_every_sheet(Editor::Board)) {
        docs.extend((0..schematic.screens.len()).map(DocId::Screen));
    }
    let file = |doc: DocId| match doc {
        DocId::Footprint(index) => design.library_footprints[index].file(),
        _ => design.file(doc).to_path_buf(),
    };
    let kept = |file: &Path| design.schematic.as_ref().is_some_and(|schematic| schematic.kept_from_writing(file).is_some());
    AboutToWrite {
        documents: docs.into_iter().map(|doc| (doc, file(doc))).filter(|(_, file)| !kept(file)).collect(),
        rules: design.drc_rules_file().filter(|_| engine.drc_rules_modified()),
        project: engine.project.as_ref().filter(|_| engine.project_modified()).map(|project| project.path.clone()),
    }
}

fn written_of(engine: &Engine, writing: AboutToWrite) -> Vec<PathBuf> {
    let documents = writing.documents.into_iter().filter(|(doc, _)| !engine.modified().contains(doc)).map(|(_, file)| file);
    let rules = writing.rules.filter(|_| !engine.drc_rules_modified());
    let project = writing.project.filter(|_| !engine.project_modified());
    documents.chain(rules).chain(project).collect()
}

fn in_memory_only(calls: &[Call]) -> bool {
    !calls.is_empty()
        && calls.iter().all(|call| {
            kelvin_plugins::operation(&call.command).is_some_and(|op| op.effects.is_empty()) && kelvin_plugins::file_arguments(&call.command, &call.args).is_empty()
        })
}

fn calls_of(tool: &str, args: &Value) -> Result<Option<Vec<Call>>, String> {
    if tool == "apply_batch" {
        return serde_json::from_value(args["calls"].clone()).map(Some).map_err(|error| format!("argument `calls`: {error}"));
    }
    Ok(COMMANDS.iter().find(|def| tool_name(def.name) == tool).map(|def| vec![Call { command: def.name.to_owned(), args: args.clone() }]))
}

fn answers(tool: &str) -> bool {
    WIRE_NAMES.contains(&tool)
        || TOOLS.iter().any(|def| def.name == tool)
        || QUERIES.iter().any(|def| tool_name(def.name) == tool)
        || COMMANDS.iter().any(|def| tool_name(def.name) == tool)
}

fn to_value(applied: &Applied) -> Value {
    serde_json::to_value(applied).expect("engine results serialize")
}

fn reply_value(reply: Reply) -> Value {
    json!({ "text": reply.text, "png_base64": reply.images.iter().map(|png| base64(png)).collect::<Vec<_>>() })
}

impl State {
    pub(crate) fn start_agent_listener(&mut self) {
        if self.retiring_listener.is_some() || self.support.helper_launch || (rune::is_headless() && std::env::var_os(PORT_VAR).is_none()) {
            return;
        }
        if let Some(waker) = self.waker.clone() {
            self.listen_for_agents(port(), kelvin_engine::project::user_settings_dir().as_deref(), waker);
        }
    }

    pub(crate) fn listen_for_agents(&mut self, port: u16, dir: Option<&Path>, waker: Waker) {
        if !self.ui.ai || self.first_run.is_some() || self.agents.port.is_some() {
            return;
        }
        match listen(port, dir, waker) {
            Ok(listening) => {
                listening.token.refuse_new(self.tour.is_some());
                self.agents.listening(listening);
            }
            Err(error) if !cfg!(test) => eprintln!("kelvin: agents cannot attach on port {port}: {error}"),
            Err(_) => {}
        }
    }

    pub(crate) fn agents_practice(&self, on: bool) {
        self.agents.token.iter().for_each(|token| token.refuse_new(on));
    }

    pub(crate) fn owns_agent_event(&self, event: &Event) -> bool {
        match event {
            Event::Connected { run: Some(run), .. } => super::agentbar::holds_run(self, run),
            _ => self.agents.serves(event),
        }
    }

    pub fn agent_events(&mut self) -> bool {
        self.agents.note_frame(self.ui.now);
        if self.retiring_listener.as_ref().is_some_and(|listener| listener.strong_count() == 0) {
            self.retiring_listener = None;
            self.start_agent_listener();
        }
        let mut changed = self.agent_joined(false);
        let fresh: Vec<Event> = self.agents.events.as_ref().map(|events| events.try_iter().collect()).unwrap_or_default();
        changed |= !fresh.is_empty();
        for event in fresh {
            match super::workspace::route_agent_event(self, event) {
                Some(Event::Cancel { session }) => self.agent_cancel(session),
                Some(event) => self.agents.queued.push_back(event),
                None => {}
            }
        }
        let mut queued: VecDeque<Event> = VecDeque::new();
        for event in std::mem::take(&mut self.agents.queued) {
            match event {
                Event::Cancel { session } => {
                    self.agent_cancel(session);
                    changed = true;
                }
                other => queued.push_back(other),
            }
        }
        self.agents.queued = queued;
        while self.agents.running.is_none() {
            let Some(event) = self.agents.queued.pop_front() else { break };
            match event {
                Event::Connected { session, name, run, level } => {
                    self.agents.levels.insert(session, level::SessionLevel::asked(level));
                    if self.engine.is_some() {
                        super::agentbar::follow_project(self);
                        let effective = self.level_of(session);
                        self.agent_bar.level = effective;
                    }
                    let taken = self.agents.named.iter().filter(|known| **known == name).count();
                    self.agents.named.push(name.clone());
                    let shown = if taken == 0 { name } else { format!("{name} {}", taken + 1) };
                    self.agents.sessions.push((session, shown, self.ui.now));
                    super::agentbar::joined(self, session, run.as_deref());
                }
                Event::Disconnected { session } => self.agent_left(session),
                Event::Cancel { session } => self.agent_cancel(session),
                Event::Call { session, tool, args, reply } => {
                    let steps = observe::steps(&tool, &args);
                    let activity = steps.last().map_or_else(|| super::agent::activity(&tool, &args), |(tool, args)| super::agent::activity(tool, args));
                    if let Some(s) = self.agents.sessions.iter().position(|s| s.0 == session) {
                        let entry = self.agents.sessions.remove(s);
                        self.agents.sessions.push(entry);
                    }
                    self.doc.agent.session = None;
                    for (tool, args) in steps {
                        super::agentbar::called(self, session, tool, args);
                    }
                    self.agent_status(activity);
                    self.agent_call(session, &tool, &args, reply);
                }
            }
        }
        changed |= self.review_tick() | self.proposal_tick() | self.ghost_tick() | self.sheet_ghost_tick();
        if let Some(last) = self.agents.sessions.last() {
            if self.doc.agent.session.is_none() {
                self.doc.agent.session = Some(AgentSession { name: last.1.clone(), activity: "Attached".into(), elapsed_s: 0 });
            }
        } else {
            self.doc.agent.session = None;
        }
        changed
    }

    fn agent_joined(&mut self, wait: bool) -> bool {
        let Some(running) = self.agents.running.take_if(|running| wait || running.is_finished()) else { return false };
        if let Ok(views) = running.join() {
            self.agents.views = views;
        }
        self.agents.running_session = None;
        true
    }

    fn agent_cancel(&mut self, session: u64) {
        if let Some(pending) = self.agents.pending.take_if(|pending| pending.session == session) {
            if matches!(pending.change, Change::Write) {
                self.cancel_agent_run(session);
            }
            let author = pending.author.clone();
            self.doc.agent.proposal = None;
            if let Some(reply) = pending.reply {
                let _ = reply.send(Err("cancelled by the client".to_owned()));
            }
            self.say(Kind::Info, "The agent withdrew its proposal.", format!("{author} withdrew a proposal; the design is as it was."));
            match pending.change {
                Change::Parked(change) if !change.on_board.is_empty() => self.rebuild_board(BoardChange::Items(change.on_board)),
                _ => self.rebuild_sheet(),
            }
            return;
        }
        if let Some(proposing) = self.agents.proposing.take_if(|proposing| proposing.session == session) {
            let _ = proposing.reply.send(Err("cancelled by the client".to_owned()));
            return;
        }
        if let Some(at) = self.agents.queued.iter().position(|event| matches!(event, Event::Call { session: queued, .. } if *queued == session)) {
            if let Some(Event::Call { reply, .. }) = self.agents.queued.remove(at) {
                let _ = reply.send(Err("cancelled by the client".to_owned()));
            }
            return;
        }
        self.cancel_agent_run(session);
        if self.agents.running_session == Some(session) {
            let mut cancelled = self.agents.cancelled.lock().unwrap_or_else(PoisonError::into_inner);
            if !cancelled.contains(&session) {
                cancelled.push(session);
            }
        }
    }

    pub(super) fn stop_agent(&mut self) {
        if self.agent_bar.running.is_some() || self.agent_bar.warm.is_some() {
            super::agentbar::stop(self);
        } else if let Some(&(session, _, _)) = self.agents.sessions.last() {
            self.agents.denied.push(session);
            self.agent_cancel(session);
            self.agent_left(session);
        }
    }

    fn agent_left(&mut self, session: u64) {
        self.agents.sessions.retain(|s| s.0 != session);
        self.agents.levels.remove(&session);
        self.agents.bound.remove(&session);
        self.agents.seen.remove(&session);
        self.cancel_agent_run(session);
        self.drop_proposal_in_flight(Some(&[session]), "the agent left");
        if let Some(pending) = self.agents.pending.take_if(|pending| pending.session == session) {
            self.doc.agent.proposal = None;
            self.say(Kind::Info, "The agent left", format!("{} disconnected; its proposal was dropped.", pending.author));
            match pending.change {
                Change::Parked(change) if !change.on_board.is_empty() => self.rebuild_board(BoardChange::Items(change.on_board)),
                _ => self.rebuild_sheet(),
            }
        }
    }

    pub(crate) fn agents_forget_project(&mut self) {
        self.agents.run_card = None;
        super::agentbar::stop(self);
        *self.agents.project.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.agents.running = None;
        self.agents.running_session = None;
        self.agents.cancelled.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.agents.views = Views::default();
        self.agents.seen.clear();
        self.agents.pointing = None;
        for event in std::mem::take(&mut self.agents.queued) {
            match event {
                Event::Call { reply, .. } => {
                    let _ = reply.send(Err(OTHER_PROJECT.into()));
                }
                other => self.agents.queued.push_back(other),
            }
        }
        self.drop_proposal_in_flight(None, "the user opened another project; the proposal was dropped");
        if let Some(pending) = self.agents.pending.take() {
            self.doc.agent.proposal = None;
            if let Some(reply) = pending.reply {
                let _ = reply.send(Err(refused(pending.named, "the user opened another project; the proposal was dropped", "summary shows the project that is open now")));
            }
        }
    }

    fn agent_name(&self, session: u64) -> String {
        self.agents.sessions.iter().find(|s| s.0 == session).map_or_else(|| "Agent".into(), |s| s.1.clone())
    }

    pub fn agent_status(&mut self, activity: String) {
        if let Some(last) = self.agents.sessions.last() {
            let elapsed_s = (self.ui.now - last.2).max(0.0) as u32;
            self.doc.agent.session = Some(AgentSession { name: last.1.clone(), activity, elapsed_s });
        }
    }

    fn agent_call(&mut self, session: u64, tool: &str, args: &Value, reply: Sender<Result<Value, String>>) {
        if self.agents.denied.contains(&session) {
            let _ = reply.send(Err("the user stopped this agent in Kelvin; it can do nothing more".into()));
            return;
        }
        self.agent_joined(true);
        if self.engine.is_some() {
            super::agentbar::follow_project(self);
        }
        if self.engine.is_none() {
            let _ = reply.send(Err(self.no_design_refusal(session)));
            return;
        }
        if let Some(refusal) = self.design_refusal(session, tool, args) {
            let _ = reply.send(Err(refusal));
            return;
        }
        let author = Author::Agent { name: self.agent_name(session) };
        let engine = self.engine.as_mut().expect("a design is open");
        let run = self.agents.run_card.as_ref().filter(|card| card.session == session).map_or(session * 2, |card| card.run);
        engine.set_agent_run(Some(run));
        if tool == observe::OBSERVE {
            return self.agent_observe(session, args, reply);
        }
        if let Some(refusal) = outside::barred(tool, args) {
            let _ = reply.send(Err(refusal));
            return;
        }
        let mut args = args.clone();
        if let Some(map) = args.as_object_mut() {
            map.remove("why");
        }
        if let Err(refusal) = self.admit_agent(session, tool, &mut args) {
            let _ = reply.send(Err(refusal));
            return;
        }
        if let Some(refusal) = self.stale_refusal(session, tool, &mut args) {
            let _ = reply.send(Err(refusal));
            return;
        }
        if tool == "render" && args["to"] == "window" {
            return self.show_in_window(args, reply);
        }
        if self.doc.agent.mode.applies_at_once() {
            let trusted = self.doc.agent.mode.saves_unasked();
            let hold = match tool {
                "render" => args["save"].is_string() && !trusted,
                "plugin" if args["action"] == "scaffold" => self.level_of(session) >= Level::Project && !trusted,
                "plugin" if matches!(args["action"].as_str(), Some("run" | "test")) && self.level_of(session) == Level::All => {
                    self.python_plugin(&args)
                }
                _ => false,
            };
            if hold {
                return self.propose_file_call(session, tool, args, reply);
            }
        }
        if !answers(tool) {
            let _ = reply.send(Err(format!("unknown tool: {tool}")));
            return;
        }
        let args = &args;
        if matches!(tool, "execute" | "plugin") {
            return self.plugin_agent_call(session, tool, args, reply);
        }
        let engine = self.engine.as_mut().expect("admission needs the open project");
        if TOOLS.iter().any(|def| def.name == tool) {
            return self.agent_tool(session, tool, args.clone(), reply);
        }
        if matches!(tool, "vcs" | "project") {
            return self.agent_step(session, tool, args, reply, false);
        }
        if let Some(def) = QUERIES.iter().find(|def| tool_name(def.name) == tool) {
            let _ = reply.send(engine.query(def.name, args).map_err(|error| error.to_string()));
            return;
        }
        let answer = match tool {
            "preview_batch" => match calls_of("apply_batch", args) {
                Ok(Some(calls)) => {
                    let mut aside = engine.aside();
                    return self.agent_away(session, reply, move |_, _| aside.preview_batch(&calls).map(|diff| json!({ "diff": diff })).map_err(|error| error.to_string()));
                }
                Ok(None) => unreachable!("apply_batch has calls"),
                Err(message) => Err(message),
            },
            "redo" => match facade::undo(engine, true, Some(&author), true) {
                Ok((_, applied)) => {
                    let board = self.board_change(&applied.diff);
                    self.refresh(board);
                    Ok(to_value(&applied))
                }
                Err(error) => Err(error.cause),
            },
            _ => match calls_of(tool, args) {
                Ok(Some(calls)) => return self.propose(session, calls, None, None, reply),
                Ok(None) => Err(format!("unknown tool: {tool}")),
                Err(message) => Err(message),
            },
        };
        let _ = reply.send(answer);
    }

    fn agent_tool(&mut self, session: u64, tool: &str, mut args: Value, reply: Sender<Result<Value, String>>) {
        let name = self.agent_name(session);
        let author = Author::Agent { name: name.clone() };
        let engine = self.engine.as_mut().expect("calls arrive only with a project open");
        let answer = match tool {
            "open" | "edit" | "undo" => {
                let syntax = syntax_of(&mut args, Syntax::Mcp);
                let out = match format_of(&mut args) {
                    Ok(format) => Out { format, syntax },
                    Err(error) => {
                        let _ = reply.send(Err(Out { format: Default::default(), syntax }.error(&error)));
                        return;
                    }
                };
                match tool {
                    "open" => Err(out.error(&AxError::new(Fault::Refused, None, "the app holds its own project", "open the other project in the app"))),
                    "edit" if args["preview"].as_bool() != Some(true) => {
                        let asked = serde_json::from_value::<Vec<Call>>(args["calls"].clone()).map_err(|error| AxError::argument("calls", error.to_string(), "pass [{command, args}]"));
                        match asked.and_then(|asked| engine.ax().resolve(&asked).map(|calls| (asked, calls))) {
                            Ok((asked, calls)) => return self.propose(session, calls, Some(asked), Some(out), reply),
                            Err(error) => Err(out.error(&error)),
                        }
                    }
                    "edit" => {
                        args["format"] = serde_json::to_value(out.format).expect("formats serialize");
                        return self.agent_start(session, tool, args, reply);
                    }
                    _ => {
                        let redo = args["redo"].as_bool() == Some(true);
                        let result = if args["all"] == true || args["to"].is_string() {
                            facade::undo_run(engine, args["to"].as_str())
                        } else {
                            facade::undo(engine, redo, Some(&author), out.syntax != Syntax::Do)
                        };
                        match result {
                            Ok((edited, applied)) => {
                                self.sync_run_history();
                                let text = out.text(&edited, &edited.next);
                                let board = self.board_change(&applied.diff);
                                self.refresh(board);
                                Ok(json!({ "text": text }))
                            }
                            Err(error) => Err(out.error(&error)),
                        }
                    }
                }
            }
            "save" if self.doc.agent.mode.applies_at_once() && !self.doc.agent.mode.saves_unasked() => return self.propose_file_call(session, "save", args, reply),
            "save" => return self.agent_save_now(session, args, reply),
            "summary" if args["of"].is_null() => self.digest_seen(args).map(reply_value),
            _ => return self.agent_start(session, tool, args, reply),
        };
        let _ = reply.send(answer);
    }

    fn agent_save_now(&mut self, session: u64, args: Value, reply: Sender<Result<Value, String>>) {
        let name = self.agent_name(session);
        let engine = self.engine.as_mut().expect("calls arrive only with a project open");
        if let Some(card) = self.agents.run_card.as_ref().filter(|card| card.session == session) {
            engine.set_agent_run(Some(card.run));
        }
        let title = engine.run_title(&name);
        let writing = about_to_write(engine);
        let before = super::workspace::shared::unsaved(self);
        self.agent_start(session, "save", args, reply);
        let after = super::workspace::shared::unsaved(self);
        let saved: Vec<std::path::PathBuf> = before.into_iter().filter(|file| !after.contains(file)).collect();
        super::workspace::shared::written(self, &saved);
        let written = self.engine.as_ref().map(|engine| written_of(engine, writing)).unwrap_or_default();
        let kept = self.engine.as_ref().map(|engine| engine.kept_sheets().to_vec()).unwrap_or_default();
        self.warn_of_kept_sheets(&kept);
        if !written.is_empty() {
            if let Some(title) = title {
                self.autosave.title_next_save(title);
            }
            self.autosave_saved(&written);
        }
        self.refresh(BoardChange::None);
    }

    pub(super) fn propose_write(&mut self, session: u64, line: String) {
        let author = self.agent_name(session);
        let revision = self.engine.as_ref().map_or(0, Engine::revision);
        self.agents.ghost = None;
        self.doc.agent.proposal = Some(Proposal { title: "Allow this file operation?".into(), author: author.clone(), summary: "Undo run cannot restore files on disk.".into(), commands: vec![line], files: 1 });
        self.agents.pending = Some(Pending { project: self.project_key(), session, asked: Vec::new(), author, revision, change: Change::Write, changed: HashSet::new(), bounds: None, was: None, named: None, reply: None });
    }

    fn propose_file_call(&mut self, session: u64, tool: &str, args: Value, reply: Sender<Result<Value, String>>) {
        if self.agents.pending.is_some() || self.agents.proposing.is_some() {
            let _ = reply.send(Err("another proposal waits for review".into()));
            return;
        }
        if self.native.running() {
            let _ = reply.send(Err("a script runs; try again when it ends".into()));
            return;
        }
        let author = self.agent_name(session);
        let revision = self.engine.as_ref().map_or(0, Engine::revision);
        let named = Some(Out { format: Default::default(), syntax: Syntax::Mcp });
        self.agents.ghost = None;
        let (title, summary, commands) = if tool == "save" {
            let writing = about_to_write(self.engine.as_ref().expect("a save needs an open engine"));
            let files = writing.documents.into_iter().map(|(_, path)| path).chain(writing.project).chain(writing.rules).map(|path| path.display().to_string()).collect();
            ("Save the design", "Writes the changed documents to the project files.", files)
        } else {
            ("Allow this file operation?", "Undo run cannot restore files on disk.", vec![format!("{tool} {args}")])
        };
        self.doc.agent.proposal = Some(Proposal { title: title.into(), author: author.clone(), summary: summary.into(), files: commands.len(), commands });
        self.agents.pending = Some(Pending { project: self.project_key(), session, asked: Vec::new(), author, revision, change: Change::File(tool.into(), args), changed: HashSet::new(), bounds: None, was: None, named, reply: Some(reply) });
    }

    fn settle_file_call(&mut self, session: u64, tool: &str, args: Value, reply: Option<Sender<Result<Value, String>>>, named: Option<Out>, accept: bool) {
        let reply = reply.expect("a file operation carries its reply");
        if !accept {
            let _ = reply.send(Err(refused(named, "the user did not accept the file operation", "ask the user what to change, or propose something else")));
            self.say(super::feedback::Kind::Refusal { near: None }, "File operation declined", "Nothing was written.");
            self.rebuild_sheet();
            return;
        }
        let mut args = args;
        if let Err(message) = self.admit_agent(session, tool, &mut args) {
            let _ = reply.send(Err(message));
            return;
        }
        match tool {
            "save" => self.agent_save_now(session, args, reply),
            "plugin" => self.plugin_agent_call(session, tool, &args, reply),
            "render" => self.agent_start(session, tool, args, reply),
            _ => self.agent_step(session, tool, &args, reply, true),
        }
    }

    fn apply_agent_now(&mut self, session: u64, calls: Vec<Call>, named: Option<Out>, reply: Sender<Result<Value, String>>) {
        let author = self.agent_name(session);
        self.start_run_step(session);
        let described = describe(&calls);
        let engine = self.engine.as_mut().expect("calls arrive only with a project open");
        match outside::apply_for_agent(engine, calls, Author::Agent { name: author.clone() }, named) {
            Ok((answer, applied)) => {
                let board = self.board_change(&applied.diff);
                let answer = if applied.diff.is_empty() { outside::unchanged_reply(applied.revision, described, named, applied.diff.clone()) } else { answer };
                let _ = reply.send(Ok(answer));
                self.record_run_step(session, &author, &applied.description, &applied.diff);
                self.refresh(board);
            }
            Err((answer, cause)) => {
                let _ = reply.send(Err(answer));
                let words = self.refusal_words(cause);
                self.say(super::feedback::Kind::Refusal { near: None }, "The agent's change failed", words);
            }
        }
    }

    fn agent_start(&mut self, session: u64, tool: &str, args: Value, reply: Sender<Result<Value, String>>) {
        if self.agents.docs.is_empty() {
            self.agents.docs = kelvin_ax::codemode::docs();
        }
        let job = match kelvin_ax::ax::start(self.engine.as_mut(), &mut self.agents.views, &self.agents.docs, tool, args, Syntax::Mcp) {
            Started::Done(answer) => {
                let _ = reply.send(answer.map(reply_value));
                return;
            }
            Started::Away(job) => job,
        };
        self.agent_away(session, reply, move |views, _| job(views).map(reply_value));
    }

    fn agent_away(&mut self, session: u64, reply: Sender<Result<Value, String>>, job: impl FnOnce(&mut Views, &dyn Fn() -> bool) -> Result<Value, String> + Send + 'static) {
        let mut views = std::mem::take(&mut self.agents.views);
        let waker = self.waker.clone().or_else(|| self.agents.wake_window.clone());
        let project = self.agents.project.clone();
        let cancelled = self.agents.cancelled.clone();
        self.agents.running_session = Some(session);
        let generation = move || *project.lock().unwrap_or_else(PoisonError::into_inner);
        let started_on = generation();
        let running = std::thread::Builder::new()
            .name("kelvin-agent-call".into())
            .spawn(move || {
                let cancelled = |consume| {
                    let mut cancelled = cancelled.lock().unwrap_or_else(PoisonError::into_inner);
                    let was = cancelled.contains(&session);
                    if consume {
                        cancelled.retain(|known| *known != session);
                    }
                    was
                };
                let answer = job(&mut views, &|| cancelled(false) || generation() != started_on);
                let sent = if cancelled(true) {
                    Err("cancelled by the client".to_owned())
                } else if generation() != started_on {
                    Err(OTHER_PROJECT.into())
                } else {
                    answer
                };
                let _ = reply.send(sent);
                if let Some(wake) = waker {
                    wake();
                }
                views
            })
            .expect("the agent call thread starts");
        self.agents.running = Some(running);
    }

    pub fn propose(&mut self, session: u64, calls: Vec<Call>, asked: Option<Vec<Call>>, named: Option<Out>, reply: Sender<Result<Value, String>>) {
        if self.agents.pending.is_some() || self.agents.proposing.is_some() {
            let _ = reply.send(Err("another proposal waits for review".into()));
            return;
        }
        if self.native.running() {
            let _ = reply.send(Err("a script runs; try again when it ends".into()));
            return;
        }
        let engine = self.engine.as_ref().expect("calls arrive only with a project open");
        let mut calls = calls;
        if let Err(failure) = kelvin_plugins::admit(engine, &mut calls) {
            let _ = reply.send(Err(outside::said(&failure, named)));
            return;
        }
        if self.auto_review(session) && in_memory_only(&calls) {
            return self.apply_agent_now(session, calls, named, reply);
        }
        let (mut aside, revision, previewed) = (engine.aside(), engine.revision(), calls.clone());
        let waker = self.waker.clone().or_else(|| self.agents.wake_window.clone());
        let preview = std::thread::Builder::new()
            .name("kelvin-proposal".into())
            .spawn(move || {
                let preview = aside.preview_batch_staged(&previewed, |_, diff| diff.added.iter().chain(&diff.modified).filter_map(|c| Kiid::parse(&c.id)).collect::<HashSet<Kiid>>());
                if let Some(wake) = waker {
                    wake();
                }
                preview
            })
            .expect("the proposal thread starts");
        self.agents.proposing = Some(Proposing { session, calls, asked, named, reply, revision, preview });
    }

    fn proposal_tick(&mut self) -> bool {
        if !self.agents.proposing.as_ref().is_some_and(|proposing| proposing.preview.is_finished()) {
            return false;
        }
        let Proposing { session, calls, asked, named, reply, revision, preview } = self.agents.proposing.take().expect("checked above");
        let Ok(preview) = preview.join() else {
            let _ = reply.send(Err("Kelvin could not preview the proposal".into()));
            return true;
        };
        if self.engine.as_ref().is_none_or(|engine| engine.revision() != revision) {
            self.propose(session, calls, asked, named, reply);
            return true;
        }
        self.proposed(session, calls, asked, named, reply, preview);
        true
    }

    pub(crate) fn drop_proposal_in_flight(&mut self, sessions: Option<&[u64]>, cause: &str) {
        if let Some(proposing) = self.agents.proposing.take_if(|proposing| sessions.is_none_or(|sessions| sessions.contains(&proposing.session))) {
            let _ = proposing.reply.send(Err(refused(proposing.named, cause, "ask the user what to do next")));
        }
    }

    fn proposed(&mut self, session: u64, calls: Vec<Call>, asked: Option<Vec<Call>>, named: Option<Out>, reply: Sender<Result<Value, String>>, preview: Previewed) {
        let engine = self.engine.as_ref().expect("a proposal is made only with a project open");
        let sheets = self.sheets.as_ref();
        let preview = preview.map(|(diff, changed, targets)| {
            let sheet = engine.design().schematic.as_ref().zip(sheets).and_then(|(schematic, sheets)| sheets.holding(schematic, &changed));
            (diff, (changed, sheet), targets)
        });
        let (diff, (changed, sheet)) = match preview {
            Ok((diff, seen, targets)) => {
                if let Err(failure) = kelvin_plugins::staged_inside(engine, &describe(&calls), &targets) {
                    let _ = reply.send(Err(outside::said(&failure, named)));
                    return;
                }
                if diff.is_empty() && !(self.doc.agent.mode.applies_at_once() && kelvin_plugins::runs_alone(&calls)) {
                    return self.nothing_to_review(session, calls, named, reply, diff);
                }
                (diff, seen)
            }
            Err(error) => {
                let _ = reply.send(Err(match named {
                    Some(out) => out.error(&batch_error(error)),
                    None => error.to_string(),
                }));
                return;
            }
        };
        let revision = engine.revision();
        let asked = asked.unwrap_or_else(|| calls.clone());
        let author = self.agent_name(session);
        let (commands, files) = outside::card_lines(self, &calls, &asked, SUMMARY_COMMANDS);
        self.doc.agent.proposal = Some(Proposal {
            title: self.sample_title().map_or_else(|| describe(&calls), str::to_owned),
            author: author.clone(),
            summary: format!("{} added, {} changed, {} removed.", diff.added.len(), diff.modified.len(), diff.removed.len()),
            commands,
            files,
        });
        self.agents.ghost = None;
        self.agents.ghost_for = None;
        self.agents.sheet_ghost = SheetGhost::default();
        self.agents.pending = Some(Pending { project: self.project_key(), session, author, revision, change: Change::Calls(calls), asked, changed, bounds: None, was: None, named, reply: Some(reply) });
        self.start_ghost(sheet.is_none());
        if sheet.is_some() {
            self.set_view(View::Schematic);
        }
        match sheet {
            Some(k) if self.sheets.as_ref().is_some_and(|s| s.current != k) => self.go_to_sheet(k),
            _ => self.rebuild_sheet(),
        }
        if self.ui.view == View::Schematic {
            self.frame_sheet_ghost();
        }
    }

    pub fn project_key(&self) -> Option<ProjectKey> {
        self.engine.as_ref().map(|engine| ProjectKey { dir: engine.design().dir.clone(), nonce: self.engine_nonce })
    }

    fn pending_here(&self) -> bool {
        self.agents.pending.as_ref().is_some_and(|pending| pending.project == self.project_key())
    }

    fn start_ghost(&mut self, frame: bool) {
        let (Some(Pending { change: Change::Calls(calls), asked, .. }), Some(engine)) = (self.agents.pending.as_ref(), self.engine.as_ref()) else { return };
        let (calls, asked, mut aside, revision) = (calls.clone(), asked.clone(), engine.aside(), engine.revision());
        let waker = self.waker.clone().or_else(|| self.agents.wake_window.clone());
        let handle = std::thread::Builder::new()
            .name("kelvin-ghost".into())
            .spawn(move || {
                let ghost = super::ghost_diff::of_calls(&mut aside, &calls, &asked, waker.clone());
                if let Some(wake) = waker {
                    wake();
                }
                ghost
            })
            .expect("the ghost thread starts");
        self.agents.ghost_job = Some(GhostJob { revision, frame, handle });
    }

    fn take_ghost(&mut self, job: GhostJob) {
        let fresh = job.handle.join().unwrap_or(None);
        self.agents.ghost_for = Some(job.revision);
        self.agents.ghost = match (fresh, self.agents.ghost.take()) {
            (Some(mut new), Some(old)) if new.is_empty() && new.stale.is_some() => Some(old.stale_at(new.revision, new.stale.take())),
            (fresh, _) if job.frame => fresh.filter(|ghost| !ghost.is_empty() || ghost.stale.is_some()),
            (fresh, _) => fresh,
        };
        if let (true, Some(area)) = (job.frame, self.agents.ghost.as_ref().and_then(|ghost| ghost.bounds())) {
            if self.ui.view != View::Board {
                self.set_view(View::Board);
            }
            self.go_to(area.origin(), area.end(), true);
        }
    }

    fn ghost_tick(&mut self) -> bool {
        if !self.pending_here() {
            self.agents.ghost_job = None;
            self.agents.ghost_for = None;
            return self.agents.ghost.take().is_some();
        }
        let mut changed = false;
        if self.agents.ghost_job.as_ref().is_some_and(|job| job.handle.is_finished()) {
            let job = self.agents.ghost_job.take().expect("the job is there");
            self.take_ghost(job);
            changed = true;
        }
        let revision = self.engine.as_ref().map_or(0, |engine| engine.revision());
        let computed = self.agents.ghost_job.as_ref().map(|job| job.revision).or(self.agents.ghost_for);
        if computed != Some(revision) && self.agents.pending.as_ref().is_some_and(|pending| matches!(pending.change, Change::Calls(_))) {
            let frame = self.agents.ghost_job.as_ref().is_some_and(|job| job.frame);
            self.start_ghost(frame);
        }
        changed | self.agents.ghost.as_mut().is_some_and(|ghost| ghost.take_drc())
    }

    pub fn settle_proposal(&mut self, accept: bool) {
        let Some(pending) = self.agents.pending.take() else { return };
        self.doc.agent.proposal = None;
        if pending.project != self.project_key() {
            if let Some(reply) = pending.reply {
                let _ = reply.send(Err(refused(pending.named, "the proposal was made on a project that is no longer in front; it was dropped", "summary shows the project that is open now")));
            }
            self.say(Kind::Info, "Proposal dropped", format!("{}'s proposal was for another project.", pending.author));
            return;
        }
        let Pending { session, author, revision, change, asked, named, reply, .. } = pending;
        let calls = match change {
            Change::Calls(calls) => calls,
            Change::Parked(change) => return self.settle_parked(*change, reply, named, accept, session),
            Change::Write => return self.settle_write(accept),
            Change::File(tool, args) if accept && self.engine.as_ref().is_some_and(|engine| engine.revision() != revision) => {
                self.say(Kind::Refusal { near: None }, "The design changed", "Review the current design before continuing.");
                return self.propose_file_call(session, &tool, args, reply.expect("a file call carries its reply"));
            }
            Change::File(tool, args) => return self.settle_file_call(session, &tool, args, reply, named, accept),
        };
        let reply = reply.expect("an agent's calls carry its reply");
        let title = self.sample_title().map_or_else(|| describe(&calls), str::to_owned);
        if !accept {
            let _ = reply.send(Err(refused(named, "the user rejected the proposal", "ask the user what to change, or propose something else")));
            if self.tour.is_none() {
                self.say(Kind::Info, "Proposal rejected", title);
            }
            self.rebuild_sheet();
            return;
        }
        let engine = self.engine.as_mut().expect("a proposal needs a project");
        engine.set_agent_run(Some(session * 2));
        if engine.revision() != revision {
            self.say(Kind::Info, "The design changed", "The proposal now shows what it does to the current design. Review it again.");
            return self.propose(session, calls, Some(asked), named, reply);
        }
        let agent = Author::Agent { name: author.clone() };
        let board = match outside::apply_for_agent(engine, calls, agent, named) {
            Ok((answer, applied)) => {
                let board = self.board_change(&applied.diff);
                let _ = reply.send(Ok(answer));
                if self.tour.is_none() {
                    crate::ledger::record(crate::ledger::Event::Agent { stage: "first_accepted".into() });
                    self.say(Kind::HiddenEdit { undo: !applied.diff.is_empty() }, "Proposal accepted", format!("{title}, by {author}."));
                }
                board
            }
            Err((answer, cause)) => {
                let _ = reply.send(Err(answer));
                let words = self.refusal_words(cause);
                self.say(Kind::Refusal { near: None }, "Proposal failed", words);
                BoardChange::None
            }
        };
        self.refresh(board);
    }
}

fn refused(named: Option<Out>, cause: &str, hint: &str) -> String {
    match named {
        Some(out) => out.error(&AxError::new(Fault::Refused, None, cause, hint)),
        None => cause.to_owned(),
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod practice_tests;
#[cfg(test)]
mod stale_tests;
#[cfg(test)]
mod project_tests;
#[cfg(test)]
mod no_design_tests;
