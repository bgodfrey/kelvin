use std::sync::Arc;
use std::time::Duration;

use kelvin_ax::ax::Out;
use kelvin_ax::codemode;
use kelvin_engine::core::Author;
use kelvin_plugins::{Caller, Failure, Invocation, Mode, Outcome, Progress, Runner, Scope, Session};

use super::super::attach::owner::Answer;
use super::super::engine_away::{Preview, Returned};
use super::super::{State, tools};
use super::ghost::{Seen, inspect, result_lines};
use super::params::{Consent, Said};
use crate::shell::feedback::Kind;
use crate::shell::order;

const STEP: Duration = Duration::from_micros(1500);
const AWAY: Duration = Duration::from_millis(5);

pub(super) enum Origin {
    User { id: String },
    Agent { session: u64, reply: Answer, out: Out, preview: bool, reach: bool },
}

pub(in crate::shell) struct Run {
    session: Option<Box<Session>>,
    pub(super) origin: Origin,
    pub(super) title: String,
    pub(super) author: String,
    pub(super) started: f64,
    cancel: bool,
    stop: Arc<kelvin_plugins::Clock>,
    orders: bool,
}

impl Run {
    fn ended(&self) -> bool {
        matches!(&self.origin, Origin::Agent { reply, .. } if reply.ended())
    }

    pub(super) fn stopping(&self) -> bool {
        self.cancel && self.session.is_none()
    }
}

impl State {
    pub(super) fn settle_tools(&mut self) {
        if tools::any_active(self) {
            tools::cancel(self);
        }
        self.finish_edit();
    }

    pub fn run_panel_plugin(&mut self) {
        let Some(panel) = &self.native.panel else { return };
        if self.native.running() {
            return;
        }
        if self.agents.pending.is_some() {
            self.say(Kind::Refusal { near: None }, "Review the proposal first", "Accept or reject it, then run the plugin again.");
            return;
        }
        let Some(plugin) = self.native.plugin(&panel.id).cloned() else { return };
        let params = self.plugin_values(panel);
        let selection = self.panel_selection();
        let callable = self.native.callable();
        self.settle_tools();
        let external = self.opens_programs();
        let Some(engine) = self.engine.as_mut() else { return };
        let invocation = Invocation { params: &params, selection: &selection, callable, mode: Mode::Park, limits: None, external };
        match Runner::new(Caller::User).start(engine, &plugin, invocation) {
            Ok(mut session) => {
                if let Some(panel) = self.native.panel.as_mut() {
                    panel.started = true;
                }
                session.started_by_user();
                let name = plugin.manifest.name;
                let orders = plugin.manifest.id == "fab-bundle" && plugin.scope == Scope::BuiltIn;
                self.run_session(session, Origin::User { id: plugin.manifest.id }, name.clone(), name);
                if let Some(run) = self.native.run.as_mut() {
                    run.orders = orders;
                }
            }
            Err(failure) => {
                let consent = (failure.error == "plugin not trusted").then(|| Consent::of(&plugin)).flatten();
                if let Some(panel) = self.native.panel.as_mut() {
                    panel.said = consent.is_none().then(|| Said::failed(failure));
                    panel.consent = consent;
                }
            }
        }
    }

    pub(super) fn run_session(&mut self, mut session: Session, origin: Origin, title: String, author: String) {
        self.native.watch.iter().for_each(super::watch::Watch::wake);
        if let (Origin::User { .. }, Some(panel)) = (&origin, self.native.panel.as_mut()) {
            panel.said = None;
            panel.listing = None;
        }
        if let Origin::Agent { session: by, .. } = origin && self.mode_of(by).applies_at_once() && !self.mode_of(by).saves_unasked() {
            session.review_file_writes();
        }
        let stop = session.stop_handle();
        self.native.run = Some(super::Run { session: Some(Box::new(session)), origin, title, author, started: self.ui.now, cancel: false, stop, orders: false });
        if let Some(wake) = &self.waker {
            wake();
        }
    }

    pub(in crate::shell) fn settle_write(&mut self, accept: bool) {
        if accept {
            if let Some(session) = self.native.run.as_mut().and_then(|run| run.session.as_mut()) {
                session.accept_write();
            }
        } else {
            self.cancel_plugin_run();
        }
    }

    pub(super) fn step_plugin(&mut self) -> bool {
        if let Some(run) = &self.native.run
            && let Origin::Agent { session, .. } = run.origin
            && let Some((target, args)) = run.session.as_ref().and_then(|script| script.waiting_write())
        {
            if self.agents.pending.is_some() {
                return false;
            }
            let line = format!("{target} {args}");
            self.propose_write(session, line);
            return true;
        }
        let Some(engine) = self.engine.as_mut() else { return false };
        let Some(session) = self.native.run.as_mut().and_then(|run| run.session.as_mut()) else { return false };
        match session.step(engine, STEP, false) {
            Progress::Waiting => {}
            Progress::Done => self.finish_plugin_run(),
            Progress::Heavy => self.step_plugin_away(),
        }
        if let Some(wake) = self.waker.as_ref().filter(|_| self.away.is_none()) {
            wake();
        }
        true
    }

    fn step_plugin_away(&mut self) {
        let away = self.may_go_away();
        let Some(mut session) = self.native.run.as_mut().and_then(|run| run.session.take()) else { return };
        if away {
            self.send_away(Preview::None, None, move |engine| {
                let progress = session.step(engine, AWAY, true);
                Returned::Script(session, progress)
            });
            return;
        }
        let Some(engine) = self.engine.as_mut() else { return };
        let progress = session.step(engine, AWAY, true);
        self.plugin_stepped(session, progress);
    }

    pub(in crate::shell) fn plugin_stepped(&mut self, session: Box<Session>, progress: Progress) {
        let Some(run) = self.native.run.as_mut() else {
            if let Some(engine) = self.engine.as_mut() {
                session.cancel(engine);
            }
            return;
        };
        run.session = Some(session);
        run.cancel |= run.ended();
        if progress == Progress::Done || run.cancel {
            self.finish_plugin_run();
        }
    }

    pub(in crate::shell) fn stop_ended_script(&mut self) -> bool {
        let ended = self.native.run.as_ref().is_some_and(|run| !run.cancel && run.ended());
        if ended {
            self.cancel_plugin_run();
        }
        ended
    }

    pub fn cancel_plugin_run(&mut self) {
        if self.agents.pending.as_ref().is_some_and(|p| matches!(p.change, super::Change::Write)) {
            self.agents.pending = None;
            self.doc.agent.proposal = None;
        }
        let Some(run) = self.native.run.as_mut() else { return };
        run.stop.stop();
        run.cancel = true;
        if run.session.is_some() {
            self.finish_plugin_run();
        }
    }

    fn finish_plugin_run(&mut self) {
        let away = self.may_go_away();
        let commits = self.native.run.as_ref().is_some_and(|run| matches!(&run.origin, Origin::Agent { session, preview: false, reach: false, .. } if self.auto_review(*session)));
        let Some(run) = self.native.run.as_mut() else { return };
        let cancel = run.cancel;
        let Some(session) = run.session.take() else { return };
        if away {
            self.send_away(Preview::None, None, move |engine| {
                let (ran, seen) = ended(engine, *session, cancel, commits);
                Returned::ScriptEnded(Box::new(ran), seen)
            });
            return;
        }
        let Some(engine) = self.engine.as_mut() else { return };
        let (ran, seen) = ended(engine, *session, cancel, commits);
        self.plugin_ended(ran, seen);
    }

    pub(in crate::shell) fn plugin_ended(&mut self, mut ran: Outcome, seen: Option<Seen>) {
        let Some(mut run) = self.native.run.take() else { return };
        run.cancel |= run.ended();
        if run.cancel {
            ran.parked = None;
        }
        self.plugin_finished(run, ran, seen);
    }

    fn plugin_finished(&mut self, run: super::Run, mut ran: Outcome, seen: Option<Seen>) {
        let report = kelvin_plugins::outcome(&ran);
        let parked = ran.parked.take();
        let author = match run.origin {
            Origin::User { .. } => Author::Human,
            Origin::Agent { .. } => Author::Agent { name: run.author },
        };
        match run.origin {
            Origin::User { id } => {
                if let Some(panel) = self.native.panel.as_mut().filter(|panel| panel.id == id) {
                    let mut said = if run.cancel { Said::cancelled() } else { Said::of(&ran) };
                    if run.orders {
                        said.export = order::export_of(&said.files);
                    }
                    panel.said = Some(said);
                }
                match parked {
                    Some(parked) => self.propose_parked(parked, seen, run.title, author, 0, None, None, result_lines(&report), report),
                    None if ran.result.is_ok() => match ran.outputs.files.first().and_then(|written| written.path.parent()) {
                        Some(folder) => {
                            let count = ran.outputs.files.len();
                            let files = if count == 1 { "1 file".to_string() } else { format!("{count} files") };
                            self.say(Kind::Info, format!("{} wrote {files}", run.title), folder.file_name().map_or_else(|| "In the output folder".to_owned(), |name| format!("In {}", name.to_string_lossy())))
                        }
                        None => self.say(Kind::Info, format!("{} changed nothing", run.title), "The design is as it was."),
                    },
                    None => {}
                }
            }
            Origin::Agent { session, reply, out, preview, reach } => match parked {
                Some(parked) if self.auto_review(session) && !preview && !reach && ran.outputs.files.is_empty() => {
                    self.commit_parked(parked, run.title, author, session, true, Some(reply), Some(out), kelvin_plugins::reply(&ran));
                }
                Some(parked) => self.propose_parked(parked, seen, run.title, author, session, Some(reply), Some(out), result_lines(&report), kelvin_plugins::reply(&ran)),
                None if reply.refused() => {}
                None if run.cancel => {
                    let cancelled = Failure::new("cancelled", run.title, "the user stopped the run", "ask the user before running it again");
                    let _ = reply.send(Err(codemode::failed_run(&cancelled, &ran.logs, out)));
                }
                None => {
                    let _ = reply.send(codemode::answer(&ran, preview, None, out).map(super::agent::text));
                }
            },
        }
    }

    pub(super) fn panel_selection(&self) -> Vec<String> {
        if self.native.panel.as_ref().is_some_and(|panel| matches!(panel.id.as_str(), "via-stitch" | "trace-shape")) {
            self.selected.iter().map(ToString::to_string).collect()
        } else {
            self.selected_references()
        }
    }

    pub(in crate::shell) fn selected_references(&self) -> Vec<String> {
        let chosen = |id: &kelvin_engine::kiid::Kiid| self.selected.contains(id);
        self.doc
            .components
            .iter()
            .filter(|component| component.footprint_id.as_ref().is_some_and(chosen) || component.symbols.iter().any(|symbol| chosen(&symbol.id)))
            .map(|component| component.reference.clone())
            .collect()
    }

    pub(super) fn plugin_elapsed(&self) -> Option<f64> {
        self.native.run.as_ref().map(|run| (self.ui.now - run.started).max(0.0))
    }
}

fn ended(engine: &mut kelvin_engine::core::Engine, session: Session, cancel: bool, commits: bool) -> (Outcome, Option<Seen>) {
    let mut ran = if cancel { session.cancel(engine) } else { session.finish(engine) };
    let seen = if commits && ran.outputs.files.is_empty() { None } else { ran.parked.as_mut().and_then(|parked| inspect(engine, parked)) };
    (ran, seen)
}
