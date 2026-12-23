use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kelvin_engine::ax::Effects;
use kelvin_engine::core::{Author, Diff, Engine, Parked, Refill};
use kelvin_engine::progress_reporter::ProgressReporter;
use kelvin_engine::pcb::board::Board;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::check;
use crate::clock::{Clock, Limits, Over};
use crate::error::Failure;
use crate::guest::{Event, Guest};
use crate::heap::Heap;
use crate::host::{Host, HostState, Savepoint};
use crate::invoke;
use crate::logs::{LogSink, Logs};
use crate::manifest::Runtime;
use crate::outputs::Outputs;
use crate::policy::{Caller, Level, Permissions};
use crate::registry::Plugin;
use crate::sandbox;

const GRACE: Duration = Duration::from_millis(500);
const NESTING: u32 = 3;
const BLOCKING: Duration = Duration::from_secs(3600);
const BATCH: Duration = Duration::from_millis(50);
const NAMED_FILES: usize = 10;
const TAKEN_BACK: &str = "Nothing kept: kelvin.build returned a failure, so every edit this script made was taken back, as a throw does. Earlier steps stay. Check any remaining file writes and run the corrected script again.";

pub struct Script {
    pub source: String,
    pub file: String,
    pub params: Value,
    pub label: String,
    pub author: Author,
    pub(crate) caller: Caller,
    pub permissions: Permissions,
    pub selection: Vec<String>,
    pub limits: Limits,
    pub callable: Vec<Plugin>,
    pub external: bool,
    pub reads: Vec<std::path::PathBuf>,
    pub shell_docs: Option<fn() -> Vec<kelvin_engine::ax::Doc>>,
    pub refill: bool,
    pub app: Option<Value>,
}

impl Script {
    pub fn agent(source: impl Into<String>, caller: Caller) -> Script {
        Script {
            source: source.into(),
            file: "script.js".to_string(),
            params: json!({}),
            label: "Agent script".to_string(),
            author: Author::Agent { name: "Agent".to_string() },
            caller,
            permissions: caller.permissions(),
            selection: Vec::new(),
            limits: Limits::default(),
            callable: Vec::new(),
            external: false,
            reads: Vec::new(),
            shell_docs: None,
            refill: true,
            app: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Apply,
    Preview,
    Park,
}

pub struct Report {
    pub command: String,
    pub digest: Value,
    pub output: Value,
}

pub struct Outcome {
    pub result: Result<Option<Value>, Failure>,
    pub logs: Logs,
    pub diff: Diff,
    pub revision: u64,
    pub parked: Option<Parked>,
    pub timing: Timing,
    pub outputs: Outputs,
    pub reports: Vec<Report>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Timing {
    pub script: Duration,
    pub engine: Duration,
    pub total: Duration,
}

pub fn run(engine: &mut Engine, script: Script, mode: Mode) -> Outcome {
    match Session::start(engine, script, mode) {
        Ok(session) => session.drive(engine),
        Err(failure) => Outcome::refused(engine, failure),
    }
}

impl Outcome {
    pub fn refused(engine: &Engine, failure: Failure) -> Outcome {
        let failure = failure.settled(false, false);
        Outcome { result: Err(failure), logs: Logs::default(), diff: Diff::default(), revision: engine.revision(), parked: None, timing: Timing::default(), outputs: Outputs::default(), reports: Vec::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Heavy,
    Done,
}

struct Frame {
    guest: Box<dyn Guest>,
    clock: Arc<Clock>,
    file: String,
    outer: Option<Outer>,
}

struct Outer {
    permissions: Permissions,
    marks: Vec<Savepoint>,
    reports: Vec<Report>,
    mark: Savepoint,
    asked: Instant,
}

pub struct Session {
    state: HostState,
    frames: Vec<Frame>,
    clock: Arc<Clock>,
    heap: Arc<Heap>,
    held: Option<(String, String, Instant)>,
    aside: Option<check::Aside>,
    prepared: bool,
    review_writes: bool,
    approved: bool,
    result: Option<Result<String, Failure>>,
    mode: Mode,
    label: String,
    author: Author,
    file: String,
    before: Option<Arc<Board>>,
}

impl HostState {
    fn refill_edits(&mut self, engine: &mut Engine) -> Result<Refill, Failure> {
        if !self.auto_refill || self.by_user || !self.draft.damages_zones() || engine.draft_diff(&self.draft).is_empty() {
            return Ok(Refill::default());
        }
        let clock = self.clock.clone();
        let progress = ProgressReporter::watching(move || clock.must_interrupt());
        engine.refill_damaged(&mut self.draft, &progress).map_err(|error| {
            Failure::new("the zone refill did not finish", "zone refill", error.error.to_string(), "run the edit again")
        })
    }

    pub(crate) fn checked_report(&mut self, engine: &mut Engine, check: crate::reads::Check, options: Value) -> Result<Value, Failure> {
        let drc = matches!(check, crate::reads::Check::Drc);
        if drc && options.get("refill").is_none() {
            let refill = self.refill_edits(engine)?;
            if !refill.left_stale.is_empty() {
                return Err(Failure::new("DRC needs fresh pours", "kelvin.drc", refill.left_stale.join(", "), "Read kelvin.drc({refill:true}).zone_fill for the refill problems. Use refill:false only to inspect existing fills."));
            }
            self.refilled.extend(refill.filled);
        }
        let mut report = crate::reads::report(engine, check, options)?;
        if drc && report.get("zone_fill").is_none() && self.draft.has_stale_pour(engine.design()) {
            report["coverage"]["zones"] = json!("may_be_stale");
            report["coverage"]["refill"] = json!("zone.fill_dirty");
        }
        Ok(report)
    }
}

impl Session {
    pub fn start(engine: &mut Engine, script: Script, mode: Mode) -> Result<Session, Failure> {
        let logs = LogSink::new(script.limits.log_bytes);
        let clock = Arc::new(Clock::start(script.limits));
        let state = HostState::new(engine, &script, mode, logs.clone(), clock.clone())?;
        let heap = Heap::new(script.limits.memory);
        let request = sandbox::JsRequest { source: script.source.clone(), file: script.file.clone(), params: script.params.clone(), heap: heap.clone() };
        let guest = sandbox::spawn(request, clock.clone(), logs).map(|guest| Box::new(guest) as Box<dyn Guest>);
        let mut session = Session::over(state, script, mode, clock, heap, guest);
        session.before = engine.design().board.as_ref().map(|(_, board)| board.clone());
        Ok(session)
    }

    pub(crate) fn over(mut state: HostState, script: Script, mode: Mode, clock: Arc<Clock>, heap: Arc<Heap>, guest: Result<Box<dyn Guest>, Failure>) -> Session {
        state.clock = clock.clone();
        let (frames, result) = match guest {
            Ok(guest) => (vec![Frame { guest, clock: clock.clone(), file: script.file.clone(), outer: None }], None),
            Err(failure) => (Vec::new(), Some(Err(failure))),
        };
        Session { state, frames, clock, heap, held: None, aside: None, prepared: false, review_writes: false, approved: false, result, mode, label: script.label, author: script.author, file: script.file, before: None }
    }

    pub fn review_file_writes(&mut self) {
        self.review_writes = self.mode == Mode::Park;
    }

    fn needs_review(&self, op: &str) -> Option<&'static str> {
        if !self.review_writes || self.approved {
            return None;
        }
        self.state.review_target(op)
    }

    pub fn waiting_write(&self) -> Option<(&'static str, &str)> {
        let (op, args, _) = self.held.as_ref()?;
        Some((self.needs_review(op)?, args))
    }

    pub fn accept_write(&mut self) {
        self.approved = self.waiting_write().is_some();
    }

    pub fn started_by_user(&mut self) {
        self.state.by_user = true;
    }

    pub fn elapsed(&self) -> Duration {
        self.clock.total()
    }

    #[cfg(test)]
    pub(crate) fn pdfs_read(&self) -> usize {
        self.state.datasheets.pages.len()
    }

    #[cfg(test)]
    pub(crate) fn set_fetch(&mut self, fetch: check::Fetch) {
        self.state.datasheets.fetch = fetch;
    }

    pub fn stop_handle(&self) -> Arc<Clock> {
        self.clock.clone()
    }

    pub fn step(&mut self, engine: &mut Engine, patience: Duration, heavy: bool) -> Progress {
        let started = Instant::now();
        let mut deadline = started + patience;
        while self.result.is_none() {
            let frame = self.frames.last_mut().expect("a running session has a script");
            let event = match self.held.take() {
                Some((op, args, sent)) => Event::Call { op, args, sent },
                None => frame.guest.wait(deadline.saturating_duration_since(Instant::now()).min(frame.clock.remaining() + GRACE)),
            };
            match event {
                Event::Call { op, args, sent } => {
                    if self.needs_review(&op).is_some() {
                        self.held = Some((op, args, sent));
                        return Progress::Waiting;
                    }
                    if !self.prepared {
                        if self.aside.is_none() {
                            self.aside = check::aside(engine, &self.state, &op, &args);
                        }
                        if let Some(aside) = &self.aside {
                            if self.clock.stopped() {
                                let failure = Failure::new("cancelled", &self.file, "the run was stopped before it finished", "run it again");
                                self.abandon(failure);
                                continue;
                            }
                            let done = aside.wait(deadline.saturating_duration_since(Instant::now()));
                            if let Ok(None) = done {
                                self.held = Some((op, args, sent));
                                return Progress::Waiting;
                            }
                            self.aside = None;
                            self.prepared = true;
                            match done {
                                Ok(Some(check::Prepared::Fetched(fetched))) => self.state.datasheets.fetched = Some(fetched),
                                Ok(Some(check::Prepared::Read(path, Some(pages)))) => {
                                    self.state.datasheets.pages.insert(path, pages);
                                }
                                _ => {}
                            }
                        }
                    }
                    if !heavy && !engine_free(&op) {
                        self.held = Some((op, args, sent));
                        return Progress::Heavy;
                    }
                    self.approved = false;
                    self.prepared = false;
                    self.answer(engine, op, args, sent);
                    if heavy {
                        deadline = (Instant::now() + patience).min(started + BATCH);
                    }
                }
                Event::Quiet => {
                    if frame.clock.over().is_some() {
                        frame.guest.abandon();
                        let failure = sandbox::timed_out(&frame.clock, &frame.file);
                        self.end(engine, Err(failure));
                    }
                }
                Event::Done(result) => self.end(engine, result),
                Event::Lost(cause) => {
                    let failure = Failure::new("the script stopped", &frame.file, cause, "run the script again");
                    self.end(engine, Err(failure));
                }
            }
            if self.result.is_none() && Instant::now() >= deadline {
                return Progress::Waiting;
            }
        }
        Progress::Done
    }

    pub fn drive(mut self, engine: &mut Engine) -> Outcome {
        while self.step(engine, BLOCKING, true) != Progress::Done {}
        self.finish(engine)
    }

    pub fn cancel(mut self, engine: &mut Engine) -> Outcome {
        if self.result.is_none() {
            self.abandon(Failure::new("cancelled", &self.file.clone(), "the run was stopped before it finished", "run it again"));
        }
        self.finish(engine)
    }

    pub fn finish(mut self, engine: &mut Engine) -> Outcome {
        let result = match self.result.take() {
            Some(result) => result,
            None => return self.cancel(engine),
        };
        let result = result.and_then(|text| match text.as_str() {
            "" => Ok(None),
            text => serde_json::from_str(text).map(Some).map_err(|error| Failure::new("unreadable result", &self.file, error.to_string(), "return plain data")),
        });
        let taken_back = result.is_ok() && self.state.outputs.build_failure.is_some();
        let result = result.and_then(|value| {
            if !taken_back && self.mode != Mode::Preview && self.state.for_agent() {
                crate::outside::staged_inside(engine, &self.label, &engine.draft_targets(&self.state.draft))?;
            }
            Ok(value)
        });
        let mut refill = Refill::default();
        let result = result.and_then(|value| {
            if taken_back {
                return Ok(value);
            }
            match self.state.refill_edits(engine) {
                Ok(done) => refill = done,
                Err(_) if self.clock.must_interrupt() && !self.clock.stopped() => self.state.logs.warn("The time limit stopped the zone refill, so pours may be stale. Run zone.fill_dirty before saving.".to_owned()),
                Err(error) => return Err(error),
            }
            Ok(value)
        });
        let result = result.map_err(|mut failure| {
            if let Some(withdrawn) = self.state.outputs.withdraw() {
                failure.cause = format!("{}\n{withdrawn}", failure.cause);
            }
            if !self.state.outputs.files.is_empty() {
                let kept: Vec<String> = self.state.outputs.files.iter().map(|file| file.path.display().to_string()).collect();
                failure.cause = format!("{}\nThe run failed, but these files it wrote stay: {}", failure.cause, kept.join(", "));
            }
            let direct = self.state.logs.files();
            for (removed, did) in [(false, "wrote"), (true, "removed")] {
                let paths: Vec<&str> = direct.iter().filter(|(_, gone)| **gone == removed).map(|(path, _)| path.as_str()).collect();
                if !paths.is_empty() {
                    let more = paths.len().checked_sub(NAMED_FILES).filter(|more| *more > 0).map_or_else(String::new, |more| format!(" and {more} more"));
                    failure.cause = format!("{}\nUndo does not restore what the plugin {did} itself: {}{more}", failure.cause, paths[..paths.len().min(NAMED_FILES)].join(", "));
                }
            }
            failure.settled(!self.state.outputs.files.is_empty() || !direct.is_empty(), self.state.doubtful)
        });
        let draft = self.state.draft;
        let mut diff = Diff::default();
        let mut parked = None;
        if result.is_ok() && !taken_back {
            diff = engine.draft_diff(&draft);
        }
        if !diff.modified.is_empty()
            && let (Some(was), Some((_, now))) = (&self.before, &engine.design().board)
        {
            self.state.outputs.changed = crate::changed::properties(was, now);
        }
        if result.is_ok() && !diff.modified.is_empty() {
            let mut pours = self.state.refilled;
            pours.extend(refill.filled);
            pours.sort_unstable_by_key(|(id, _)| *id);
            pours.dedup_by_key(|(id, _)| *id);
            pours.retain(|(id, _)| diff.modified.iter().any(|item| item.id == id.to_string()));
            if !pours.is_empty() {
                let names = pours.iter().map(|(_, name)| name.as_str()).filter(|name| !name.is_empty()).take(4).collect::<Vec<_>>();
                let detail = if names.is_empty() { String::new() } else { format!(" ({})", names.join(", ")) };
                self.state.outputs.changed.push(format!("zone fill: refilled {} in this step{detail}", pours.len()));
            }
        }
        if !refill.left_stale.is_empty() {
            self.state.logs.warn(format!("Zone refill was refused or did not converge, so these fills were left as they were: {}. Run zone.fill and read its warnings.", refill.left_stale.join(", ")));
        }
        if result.is_ok() && !taken_back
            && let Some((_, board)) = &engine.design().board
            && let Some(last) = self.state.outputs.autoroute.iter().rev().find_map(|run| run.get("board_copper"))
        {
            let copper = kelvin_engine::core::board_copper(board);
            if &copper != last {
                self.state.outputs.final_copper = Some(copper);
            }
        }
        let undo_before = engine.undo_depth();
        let marked = result.is_ok() && diff.is_empty() && (draft.has_checkpoints() || draft.has_route_changes());
        match self.mode {
            _ if taken_back => engine.abort_draft(draft),
            Mode::Apply | Mode::Park if marked => {
                engine.commit_draft(draft, &self.label, self.author);
            }
            Mode::Apply if !diff.is_empty() => {
                engine.commit_draft(draft, &self.label, self.author);
            }
            Mode::Park if !diff.is_empty() => parked = Some(engine.park_draft(draft)),
            Mode::Apply | Mode::Park | Mode::Preview => engine.abort_draft(draft),
        }
        engine.unstage_libraries();
        if taken_back && let Some(withdrawn) = self.state.outputs.withdraw() {
            self.state.logs.warn(withdrawn);
        }
        if taken_back || result.is_err() {
            self.state.outputs.reload_withdrawn(engine);
        }
        if taken_back {
            self.state.outputs.autoroute.clear();
            self.state.outputs.unchanged_edit = Some(TAKEN_BACK.to_owned());
        } else if result.is_ok() && diff.is_empty() && engine.undo_depth() == undo_before && self.mode == Mode::Apply
            && (self.state.changes > 0 || !self.state.outputs.autoroute.is_empty())
        {
            self.state.outputs.unchanged_edit = Some(match engine.history_top(false) {
                Some((label, _)) => format!("No step added. Undo would affect the earlier step {:?}.", label.chars().take(100).collect::<String>()),
                None => "No step added. Nothing to undo.".to_owned(),
            });
        }
        let timing = Timing { script: self.clock.script(), engine: self.clock.host(), total: self.clock.total() };
        let reports = if result.is_ok() && !taken_back { std::mem::take(&mut self.state.reports) } else { Vec::new() };
        Outcome { result, logs: self.state.logs.take(), diff, revision: engine.revision(), parked, timing, outputs: std::mem::take(&mut self.state.outputs), reports }
    }

    fn answer(&mut self, engine: &mut Engine, op: String, args: String, sent: Instant) {
        self.state.calls += 1;
        if self.state.calls > self.state.limits.calls {
            let limit = self.state.limits.calls;
            return self.abandon(Failure::new(
                "too many engine calls",
                format!("kelvin.{op}"),
                format!("the run made more than {limit} kelvin calls"),
                "read in bulk, such as kelvin.find({kind: \"pad\", net: \"GND\"}), and pass many calls to one kelvin.apply",
            ));
        }
        let heap = self.heap.clone();
        let frame = self.frames.last_mut().expect("a call comes from a script");
        frame.clock.add_host(sent.elapsed());
        if frame.clock.must_stop() || self.clock.must_interrupt() {
            if frame.clock.over().is_some() || self.clock.over() == Some(Over::Total) {
                frame.guest.abandon();
                let failure = sandbox::timed_out(&frame.clock, &frame.file);
                return self.end(engine, Err(failure));
            }
            let file = frame.file.clone();
            return self.abandon(Failure::new("cancelled", file, "the run was stopped before it finished", "run the plugin again to start over"));
        }
        let frame_clock = frame.clock.clone();
        self.state.clock = frame_clock.clone();
        let (watched, root) = (frame_clock, self.clock.clone());
        let interrupted = Arc::new(AtomicBool::new(false));
        let told = interrupted.clone();
        let reporter = Arc::new(ProgressReporter::watching(move || {
            let stop = watched.must_interrupt() || root.must_interrupt();
            told.fetch_or(stop, Ordering::Relaxed);
            stop
        }));
        self.state.interrupt = Some(reporter.clone());
        engine.set_interrupt(Some(reporter.clone()));
        let started = Instant::now();
        let state = &mut self.state;
        let reply = catch_unwind(AssertUnwindSafe(|| {
            let args = serde_json::from_str(&args).map_err(|error| crate::host::bad_arguments(&op, &error))?;
            match op.as_str() {
                "plugin" => nested(engine, state, args, &frame.clock, heap).map(Err),
                _ => Host { engine, state }.call(&op, args).map(Ok),
            }
        }));
        state.datasheets.fetched = None;
        let cancelled = interrupted.load(Ordering::Relaxed);
        engine.set_interrupt(None);
        self.state.interrupt = None;
        frame.clock.add_host(started.elapsed());
        if !cancelled {
            frame.clock.allow_to_report();
            self.clock.allow_to_report();
        }
        let stopped = cancelled || frame.clock.must_stop() || self.clock.must_interrupt();
        let timed = frame.clock.over().is_some() || self.clock.over() == Some(Over::Total);
        match reply {
            Ok(Ok(Ok(_))) | Ok(Err(_)) if stopped && op != "plugin" => {
                if timed {
                    frame.guest.abandon();
                    let failure = sandbox::timed_out(&frame.clock, &frame.file);
                    self.end(engine, Err(failure));
                } else {
                    let file = frame.file.clone();
                    self.abandon(Failure::new("cancelled", file, "the run was stopped before it finished", "run the plugin again to start over"));
                }
            }
            Ok(Ok(Ok(value))) => frame.guest.reply(json!({ "ok": value }).to_string()),
            Ok(Ok(Err(child))) => self.frames.push(child),
            Ok(Err(failure)) => frame.guest.reply(json!({ "err": failure.detailed("kelvin.plugin", Effects::UNTOUCHED) }).to_string()),
            Err(panic) => {
                let cause = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
                self.abandon(Failure::new(
                    "engine fault",
                    format!("kelvin.{op}"),
                    cause.unwrap_or_else(|| "the engine panicked".to_string()),
                    "the changes of this run were taken back; avoid this call and report it as a Kelvin bug",
                ));
            }
        }
    }

    fn abandon(&mut self, failure: Failure) {
        self.frames.iter_mut().for_each(|frame| frame.guest.abandon());
        self.frames.clear();
        self.held = None;
        self.aside = None;
        self.result = Some(Err(failure));
    }

    fn end(&mut self, engine: &mut Engine, result: Result<String, Failure>) {
        let frame = self.frames.pop().expect("a script ends once");
        let Some(outer) = frame.outer else {
            self.result = Some(result);
            return;
        };
        self.state.depth -= 1;
        self.state.permissions = outer.permissions;
        self.state.marks = outer.marks;
        let inner_reports = std::mem::take(&mut self.state.reports);
        self.state.reports = outer.reports;
        let value = result.and_then(|text| match text.as_str() {
            "" => Ok(Value::Null),
            text => serde_json::from_str(text).map_err(|error| Failure::new("unreadable result", &frame.file, error.to_string(), "return plain data")),
        });
        if value.is_ok() {
            self.state.reports.extend(inner_reports);
        }
        let reply = match value {
            Ok(value) => json!({ "ok": value }),
            Err(failure) => {
                self.state.rewind(engine, outer.mark);
                json!({ "err": failure.settled(!self.state.outputs.files.is_empty(), self.state.doubtful) })
            }
        };
        let parent = self.frames.last_mut().expect("a nested script has a caller");
        parent.clock.add_host(outer.asked.elapsed().saturating_sub(frame.clock.script()));
        parent.guest.reply(reply.to_string());
    }
}

fn engine_free(op: &str) -> bool {
    matches!(op, "selection" | "plugins" | "commands" | "help" | "mark" | "release")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nested {
    id: String,
    #[serde(default)]
    params: Option<Map<String, Value>>,
}

fn nested(engine: &mut Engine, state: &mut HostState, args: Value, clock: &Clock, heap: Arc<Heap>) -> Result<Frame, Failure> {
    let asked = Instant::now();
    let call: Nested = serde_json::from_value(args).map_err(|error| Failure::new("bad arguments", "kelvin.plugin", error.to_string(), "kelvin.plugin(id, {name: value})"))?;
    let Some(plugin) = state.callable.iter().find(|plugin| plugin.manifest.id == call.id).cloned() else {
        let known: Vec<&str> = state.callable.iter().map(|plugin| plugin.manifest.id.as_str()).collect();
        return Err(Failure::new("no plugin has this id", call.id, "scripts call plugins that mount mcp", format!("callable: {}", known.join(", "))));
    };
    if plugin.manifest.runtime != Runtime::Js {
        return Err(Failure::new("a Python plugin cannot run inside a script", call.id, "only JavaScript plugins nest", "run it with the plugin tool"));
    }
    if state.depth == NESTING {
        return Err(Failure::new("plugins nest too deep", call.id, format!("the limit is {NESTING}"), "call plugins one level deep; run the inner plugin with the plugin tool instead"));
    }
    let plugin = invoke::checked(&plugin)?;
    invoke::sandboxed(state.permissions.level().unwrap_or(Level::All), &plugin)?;
    let params = invoke::params(engine, &plugin.manifest, &call.params.unwrap_or_default(), &state.selection)?;
    let limits = Limits { cpu: clock.limits.cpu.saturating_sub(clock.script()), wall: clock.limits.wall.saturating_sub(clock.total()), ..clock.limits };
    let inner = Arc::new(Clock::start(limits));
    let request = sandbox::JsRequest { source: plugin.source.clone(), file: format!("{}/{}", plugin.manifest.id, plugin.manifest.entry), params, heap };
    let file = request.file.clone();
    let guest = Box::new(sandbox::spawn(request, inner.clone(), state.logs.clone())?);
    let narrowed = Permissions::of(&plugin.manifest.permissions).within(&state.permissions);
    let outer = Outer {
        mark: state.savepoint(),
        permissions: std::mem::replace(&mut state.permissions, narrowed),
        marks: std::mem::take(&mut state.marks),
        reports: std::mem::take(&mut state.reports),
        asked,
    };
    state.depth += 1;
    Ok(Frame { guest, clock: inner, file, outer: Some(outer) })
}

#[cfg(test)]
mod refill_tests {
    use kelvin_engine::core::Engine;
    use kelvin_engine::pcb::zone::Zone;

    use super::{Mode, Outcome, Script, run};

    const ZONE: &str = "eeeeeeee-0000-4000-8000-0000000000a1";
    const INTO_POUR: &str = "kelvin.apply('item.move', {ids: ['P1'], dx: mm(-20)})";

    fn engine(name: &str) -> Engine {
        let file = crate::testing::scratch(name).join("t.kicad_pcb");
        let square = "(pts (xy 100 100) (xy 120 100) (xy 120 120) (xy 100 120))";
        let part = r#"(footprint "P" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222222") (at 130 110) (property "Reference" "P1" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333333")) (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu") (net "A") (uuid "55555555-5555-5555-5555-555555555555")))"#;
        let zone = format!("(zone (net \"\") (layer \"F.Cu\") (uuid \"{ZONE}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {square}) (filled_polygon (layer \"F.Cu\") {square}))");
        std::fs::write(&file, format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {part} {zone})")).unwrap();
        Engine::open(&file).unwrap()
    }

    fn go(engine: &mut Engine, source: &str, mode: Mode) -> Outcome {
        let outcome = run(engine, Script::agent(source, crate::Caller::User), mode);
        assert!(outcome.result.is_ok(), "{:?}", outcome.result.as_ref().err().map(ToString::to_string));
        outcome
    }

    fn pour(engine: &Engine) -> Zone {
        Zone::clone(&engine.design().board.as_ref().unwrap().1.zones[0])
    }

    #[test]
    fn a_script_that_moves_copper_into_a_pour_refills_it_in_the_same_undo_step() {
        let mut engine = engine("refill-edit");
        let before = pour(&engine);
        let outcome = go(&mut engine, INTO_POUR, Mode::Apply);
        assert_ne!(pour(&engine).fills, before.fills);
        assert!(outcome.outputs.changed.iter().any(|line| line.starts_with("zone fill: refilled")), "{:?}", outcome.outputs.changed);
        assert!(engine.dirty_zones().is_empty());
        assert_eq!(engine.undo_depth(), 1);
        engine.undo().unwrap();
        assert_eq!(pour(&engine), before);
    }

    #[test]
    fn a_check_in_an_edit_sees_the_same_pour_as_the_committed_board() {
        let mut engine = engine("refill-inline");
        let before = pour(&engine);
        let script = format!("{INTO_POUR}; const stale = kelvin.drc({{refill:false}}).errors; return [stale, kelvin.drc().errors, kelvin.drc().errors]");
        let checked = go(&mut engine, &script, Mode::Apply);
        let report = checked.result.unwrap().unwrap();
        let after = go(&mut engine, "return kelvin.drc().errors", Mode::Apply).result.unwrap().unwrap();
        assert!(report[0].as_u64().unwrap() > after.as_u64().unwrap(), "{report}");
        assert_eq!(report[1], after);
        assert_eq!(report[2], after);
        assert_eq!(engine.undo_depth(), 1);
        engine.undo().unwrap();
        assert_eq!(pour(&engine), before);
    }

    #[test]
    fn an_unfilled_pour_stays_unfilled_and_a_run_that_only_reads_fills_nothing() {
        let mut engine = engine("refill-unfill");
        let before = pour(&engine);
        go(&mut engine, "return kelvin.footprint('P1').x", Mode::Apply);
        assert_eq!((pour(&engine), engine.undo_depth()), (before, 0));
        go(&mut engine, &format!("kelvin.apply('zone.unfill', {{zones: ['{ZONE}']}}); {INTO_POUR}"), Mode::Apply);
        assert!(!pour(&engine).is_filled);
    }

    #[test]
    fn a_preview_lists_the_refill_and_leaves_the_pour() {
        let mut engine = engine("refill-preview");
        let before = pour(&engine);
        let outcome = go(&mut engine, INTO_POUR, Mode::Preview);
        assert!(outcome.diff.modified.iter().any(|change| change.id == ZONE), "{:?}", outcome.diff);
        assert_eq!((pour(&engine), engine.undo_depth()), (before, 0));
    }
}

#[cfg(test)]
mod build_rollback_tests {
    use kelvin_engine::core::Engine;
    use serde_json::{Value, json};

    use super::{Mode, Outcome, Script, run};

    const SCHEMATIC: &str = "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"eeeeeeee-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))\n";
    const BOARD: &str = "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(generator_version \"10.0\")\n\t(general (thickness 1.6))\n\t(paper \"A4\")\n\t(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n\t(net 0 \"\")\n)\n";
    const GOOD: &str = r#"kelvin.build({parts:[{ref:"J1",symbol:"Connector_Generic:Conn_01x03",footprint:"Connector_PinHeader_2.54mm:PinHeader_1x03_P2.54mm_Vertical"},{ref:"R2",pick:"res 1k 0603"}],nets:{BUS:["J1.3","R2.1"]},board:{place:"auto",size_mm:[25,25]}})"#;
    const BAD: &str = r#"kelvin.build({parts:[{ref:"U9",symbol:"Nope_Kelvin_Test:Nope"}],nets:{}})"#;
    const MOVE: &str = r#"kelvin.apply("item.move",{ids:[kelvin.footprint("J1").id],dx:mm(5)})"#;
    const J1_X: &str = r#"kelvin.footprint("J1").x"#;

    fn placed(name: &str) -> Engine {
        let dir = crate::testing::scratch(name);
        std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
        std::fs::write(dir.join("t.kicad_sch"), SCHEMATIC).unwrap();
        std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
        let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
        let built = go(&mut engine, &format!("return {GOOD}"), Mode::Apply);
        assert!(built.outputs.build_failure.is_none(), "{:?}", built.result);
        engine
    }

    fn go(engine: &mut Engine, source: &str, mode: Mode) -> Outcome {
        let outcome = run(engine, Script::agent(source, crate::Caller::User), mode);
        assert!(outcome.result.is_ok(), "{:?}", outcome.result.as_ref().err().map(ToString::to_string));
        outcome
    }

    fn x(engine: &mut Engine) -> i64 {
        go(engine, &format!("return {J1_X}"), Mode::Apply).result.unwrap().unwrap().as_i64().unwrap()
    }

    #[test]
    fn a_returned_failed_build_takes_back_every_edit_of_the_script_and_keeps_the_step_before() {
        let mut engine = placed("rollback-failed-build");
        go(&mut engine, MOVE, Mode::Apply);
        let (moved, depth) = (x(&mut engine), engine.undo_depth());
        let outcome = go(&mut engine, &format!("{MOVE}; {MOVE}; console.warn('kept warning'); return {BAD}"), Mode::Apply);
        assert!(outcome.diff.is_empty(), "{:?}", outcome.diff);
        assert_eq!((x(&mut engine), engine.undo_depth()), (moved, depth));
        let failure = outcome.outputs.build_failure.as_ref().expect("the failed build is still reported");
        assert!(failure.reason.contains("Nope_Kelvin_Test"), "{}", failure.reason);
        assert!(failure.spec.as_deref().is_some_and(|spec| spec.contains("U9")));
        assert!(outcome.outputs.unchanged_edit.as_deref().is_some_and(|note| note.starts_with("Nothing kept")));
        assert_eq!(outcome.logs.warnings, vec!["kept warning".to_owned()]);
        assert_eq!(outcome.result.unwrap().unwrap()["error"], "spec");
        assert!(outcome.reports.is_empty());
        engine.undo().unwrap();
        assert_ne!(x(&mut engine), moved);
    }

    #[test]
    fn a_failed_build_in_a_preview_shows_no_change() {
        let mut engine = placed("rollback-preview");
        let before = x(&mut engine);
        let outcome = go(&mut engine, &format!("{MOVE}; return {BAD}"), Mode::Preview);
        assert!(outcome.diff.is_empty() && outcome.parked.is_none());
        assert_eq!(x(&mut engine), before);
    }

    #[test]
    fn a_successful_build_beside_another_edit_keeps_both() {
        let mut engine = placed("rollback-control-success");
        let before = x(&mut engine);
        let outcome = go(&mut engine, &format!("const again = {GOOD}; {MOVE}; return again.error ?? null"), Mode::Apply);
        assert!(outcome.outputs.build_failure.is_none() && outcome.outputs.unchanged_edit.is_none());
        assert_eq!(outcome.result.unwrap().unwrap(), Value::Null);
        assert!(!outcome.diff.is_empty());
        assert_eq!(x(&mut engine), before + 5_000_000);
    }

    #[test]
    fn a_speculative_build_that_the_script_rewinds_does_not_take_back_its_other_edits() {
        let mut engine = placed("rollback-control-attempt");
        let before = x(&mut engine);
        let script = format!("const tried = kelvin.attempt(() => !{BAD}.error); {MOVE}; return tried.ok");
        let outcome = go(&mut engine, &script, Mode::Apply);
        assert!(outcome.outputs.build_failure.is_none() && outcome.outputs.unchanged_edit.is_none());
        assert_eq!(outcome.result.unwrap().unwrap(), json!(false));
        assert_eq!(x(&mut engine), before + 5_000_000);
    }

    #[test]
    fn data_that_only_looks_like_a_failed_build_takes_nothing_back() {
        let mut engine = placed("rollback-control-lookalike");
        let before = x(&mut engine);
        let outcome = go(&mut engine, &format!("{MOVE}; return {{error: 'spec', problems: [], finish: {{blocked: ['x']}}}}"), Mode::Apply);
        assert!(outcome.outputs.build_failure.is_none());
        assert_eq!(x(&mut engine), before + 5_000_000);
    }
}
