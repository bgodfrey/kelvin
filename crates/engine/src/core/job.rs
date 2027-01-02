use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use super::pcb_route_auto::draft::RouteDraft;
use crate::pcb::board::Board;
use crate::progress_reporter::ProgressReporter;
use crate::router::pns_kicad_iface::BoardChange;

#[derive(Debug)]
pub struct Checkpoint {
    pub unfilled: bool,
    pub clean_len: usize,
    pub routed: usize,
    pub vias: usize,
    pub length_nm: i64,
    pub elapsed_ms: u64,
    pub changes: Arc<Vec<BoardChange>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stop {
    Run,
    Finish,
    Discard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Reading,
    Routing,
    Checking,
    RoutingAgain,
    Tuning,
    Finishing,
}

impl Phase {
    const ALL: [Phase; 6] = [Phase::Reading, Phase::Routing, Phase::Checking, Phase::RoutingAgain, Phase::Tuning, Phase::Finishing];

    pub fn name(self) -> &'static str {
        match self {
            Phase::Reading => "reading",
            Phase::Routing => "routing",
            Phase::Checking => "checking",
            Phase::RoutingAgain => "routing_again",
            Phase::Tuning => "tuning",
            Phase::Finishing => "finishing",
        }
    }

    pub fn counts_connections(self) -> bool {
        matches!(self, Phase::Routing | Phase::RoutingAgain)
    }
}

const RUNNING: u8 = 0;
const STOPPED_BY_USER: u8 = 1;
const STOPPED_BY_TIME: u8 = 2;

#[derive(Debug)]
pub struct Job {
    stop: AtomicU8,
    cause: AtomicU8,
    done: AtomicUsize,
    total: AtomicUsize,
    phase: AtomicU8,
    started: Mutex<Instant>,
    held: Mutex<Option<Duration>>,
    deadline: Mutex<Option<Instant>>,
    ceiling: Mutex<Option<(Instant, Duration)>>,
    call: Mutex<Option<(Instant, Duration)>>,
    after_route_ms: AtomicU64,
    setup_ms: AtomicU64,
    routing: AtomicBool,
    checked_ms: AtomicU64,
    keeps_drafts: AtomicBool,
    previewing: AtomicBool,
    draft: Mutex<RouteDraft>,
    draft_note: Mutex<Option<String>>,
    history: Mutex<Vec<(Phase, Duration)>>,
    reporters: Mutex<Vec<(Weak<ProgressReporter>, Stop)>>,
    checkpoint: Mutex<Option<Arc<Checkpoint>>>,
    #[cfg(test)]
    pub(super) stop_at_checkpoint: Option<usize>,
}

impl Default for Job {
    fn default() -> Job {
        Job::new(None)
    }
}

impl Job {
    pub fn with_limit(limit: Duration) -> Job {
        Job::new(Some(limit))
    }

    pub fn bound(&self, limit: Duration) {
        *self.ceiling.lock().expect("the ceiling lock is not poisoned") = Some((Instant::now() + limit, limit));
    }

    pub fn time_left(&self) -> Option<Duration> {
        self.ceiling.lock().expect("the ceiling lock is not poisoned").map(|(end, _)| end.saturating_duration_since(Instant::now()))
    }

    pub fn keep_after_route(&self, time: Duration) {
        self.after_route_ms.store(u64::try_from(time.as_millis()).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    fn ends(&self) -> Option<(Instant, Instant)> {
        let ceiling = *self.ceiling.lock().expect("the ceiling lock is not poisoned");
        let call = *self.call.lock().expect("the call limit lock is not poisoned");
        let (end, limit) = ceiling.into_iter().chain(call).min_by_key(|&(end, _)| end)?;
        if !self.routing.load(Ordering::Relaxed) {
            return Some((end, end));
        }
        let kept = self.after_route_ms.load(Ordering::Relaxed).max(self.setup_ms.load(Ordering::Relaxed));
        let after = Duration::from_millis(kept).min(limit / 2);
        let end = end.checked_sub(after).unwrap_or(end);
        let check = Duration::from_millis(self.checked_ms.load(Ordering::Relaxed));
        let before = |margin: Duration| end.checked_sub(margin.min(limit)).unwrap_or(end);
        let search = (limit / 10).min(Duration::from_secs(10)).saturating_add(check.saturating_mul(3));
        let checking = (limit / 50).min(Duration::from_secs(1)).saturating_add(check);
        Some((before(search), before(checking)))
    }

    fn checking_ends(&self) -> Option<Instant> {
        self.ends().filter(|_| self.routing.load(Ordering::Relaxed)).map(|(_, end)| end)
    }

    pub(super) fn note_check(&self, took: Duration) {
        self.checked_ms.store(u64::try_from(took.as_millis()).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    pub(super) fn route_limit(&self) -> (Option<Instant>, bool) {
        let deadline = *self.deadline.lock().expect("the deadline lock is not poisoned");
        (deadline, self.cause.load(Ordering::Relaxed) == STOPPED_BY_TIME)
    }

    pub(super) fn rewind_route_limit(&self, (deadline, timed_out): (Option<Instant>, bool)) {
        self.route_ended();
        *self.deadline.lock().expect("the deadline lock is not poisoned") = deadline;
        if self.stop() != Stop::Run || self.time_left() == Some(Duration::ZERO) {
            return;
        }
        let (from, to) = if timed_out { (RUNNING, STOPPED_BY_TIME) } else { (STOPPED_BY_TIME, RUNNING) };
        let _ = self.cause.compare_exchange(from, to, Ordering::Relaxed, Ordering::Relaxed);
    }

    pub(super) fn route_ended(&self) {
        if !self.routing.swap(false, Ordering::Relaxed) {
            return;
        }
        self.call.lock().expect("the call limit lock is not poisoned").take();
        self.deadline.lock().expect("the deadline lock is not poisoned").take();
    }

    pub fn keep_drafts(&self) {
        self.keeps_drafts.store(true, Ordering::Relaxed);
    }

    pub fn set_previewing(&self, previewing: bool) {
        self.previewing.store(previewing, Ordering::Relaxed);
    }

    pub(super) fn keeps_drafts(&self) -> bool {
        self.keeps_drafts.load(Ordering::Relaxed) && !self.previewing.load(Ordering::Relaxed)
    }

    pub(super) fn draft(&self) -> MutexGuard<'_, RouteDraft> {
        self.draft.lock().expect("the draft lock is not poisoned")
    }

    pub(super) fn keep_draft(&self, base: &Board, changes: &[BoardChange], routed: usize) {
        if !self.keeps_drafts() {
            return;
        }
        let progress = self.reporter();
        let mut draft = self.draft();
        if self.stop() == Stop::Discard {
            return;
        }
        if let Some(note) = draft.keep(base, changes, routed, &progress) {
            *self.draft_note.lock().expect("the draft note lock is not poisoned") = Some(note);
        }
    }

    pub fn retract_draft(&self) {
        self.draft().retract();
        self.draft_note.lock().expect("the draft note lock is not poisoned").take();
    }

    pub fn draft_note(&self) -> Option<String> {
        self.draft_note.lock().expect("the draft note lock is not poisoned").clone()
    }

    pub fn restart(&self, limit: Option<Duration>) {
        self.clear_checkpoint();
        let now = Instant::now();
        *self.started.lock().expect("the start lock is not poisoned") = now;
        *self.deadline.lock().expect("the deadline lock is not poisoned") = limit.map(|limit| now + limit);
        *self.call.lock().expect("the call limit lock is not poisoned") = limit.map(|limit| (now + limit, limit));
        self.history.lock().expect("the history lock is not poisoned").clear();
        self.checked_ms.store(0, Ordering::Relaxed);
        self.setup_ms.store(0, Ordering::Relaxed);
        self.routing.store(true, Ordering::Relaxed);
        let _ = self.cause.compare_exchange(STOPPED_BY_TIME, RUNNING, Ordering::Relaxed, Ordering::Relaxed);
    }

    fn new(limit: Option<Duration>) -> Job {
        let created = Instant::now();
        Job {
            stop: AtomicU8::new(Stop::Run as u8),
            cause: AtomicU8::new(RUNNING),
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            phase: AtomicU8::new(Phase::Reading as u8),
            started: Mutex::new(created),
            held: Mutex::new(None),
            deadline: Mutex::new(limit.map(|limit| created + limit)),
            ceiling: Mutex::new(None),
            call: Mutex::new(None),
            after_route_ms: AtomicU64::new(0),
            setup_ms: AtomicU64::new(0),
            routing: AtomicBool::new(false),
            checked_ms: AtomicU64::new(0),
            keeps_drafts: AtomicBool::new(false),
            previewing: AtomicBool::new(false),
            draft: Mutex::default(),
            draft_note: Mutex::new(None),
            history: Mutex::new(Vec::new()),
            reporters: Mutex::new(Vec::new()),
            checkpoint: Mutex::new(None),
            #[cfg(test)]
            stop_at_checkpoint: None,
        }
    }

    pub(super) fn clear_checkpoint(&self) {
        self.checkpoint.lock().expect("checkpoint lock").take();
    }

    pub(super) fn publish(&self, checkpoint: Arc<Checkpoint>) -> bool {
        let mut slot = self.checkpoint.lock().expect("checkpoint lock");
        if self.stop() != Stop::Run {
            return false;
        }
        *slot = Some(checkpoint);
        true
    }

    pub fn latest(&self) -> Option<Arc<Checkpoint>> {
        self.checkpoint.lock().expect("checkpoint lock").clone()
    }

    pub fn cancel(&self) {
        self.finish(STOPPED_BY_USER);
    }

    pub fn finish_on_timeout(&self) {
        self.finish(STOPPED_BY_TIME);
    }

    fn finish(&self, cause: u8) {
        self.stop.fetch_max(Stop::Finish as u8, Ordering::Relaxed);
        let _ = self.cause.compare_exchange(RUNNING, cause, Ordering::Relaxed, Ordering::Relaxed);
        self.cancel_reporters();
    }

    pub fn discard(&self) {
        self.stop.store(Stop::Discard as u8, Ordering::Relaxed);
        let _ = self.cause.compare_exchange(RUNNING, STOPPED_BY_USER, Ordering::Relaxed, Ordering::Relaxed);
        self.clear_checkpoint();
        self.cancel_reporters();
    }

    fn cancel_reporters(&self) {
        let reporters = self.reporters.lock().expect("the reporter lock is not poisoned");
        for reporter in reporters.iter().filter(|(_, stop)| self.stop() >= *stop).filter_map(|(weak, _)| weak.upgrade()) {
            reporter.cancel();
        }
    }

    pub fn stop(&self) -> Stop {
        match self.stop.load(Ordering::Relaxed) {
            0 if self.checking_ends().is_some_and(|end| Instant::now() >= end) => {
                let _ = self.cause.compare_exchange(RUNNING, STOPPED_BY_TIME, Ordering::Relaxed, Ordering::Relaxed);
                Stop::Finish
            }
            0 => Stop::Run,
            1 => Stop::Finish,
            _ => Stop::Discard,
        }
    }

    pub(super) fn search_time_left(&self) -> Option<Duration> {
        let deadline = *self.deadline.lock().expect("the deadline lock is not poisoned");
        let search = self.ends().map(|(end, _)| end);
        deadline.into_iter().chain(search).min().map(|end| end.saturating_duration_since(Instant::now()))
    }

    pub fn cancelled(&self) -> bool {
        if self.search_time_left() == Some(Duration::ZERO) {
            let _ = self.cause.compare_exchange(RUNNING, STOPPED_BY_TIME, Ordering::Relaxed, Ordering::Relaxed);
            return true;
        }
        self.stop() != Stop::Run
    }

    pub fn discarded(&self) -> bool {
        self.stop() == Stop::Discard
    }

    pub fn stopped_because(&self) -> Option<&'static str> {
        match (self.stop(), self.cause.load(Ordering::Relaxed)) {
            (Stop::Discard, _) => Some("discarded"),
            (_, STOPPED_BY_TIME) => Some("time_limit"),
            (_, STOPPED_BY_USER) => Some("stopped"),
            _ => None,
        }
    }

    pub fn progress(&self) -> (usize, usize) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }

    pub fn begin_phase(&self, phase: Phase, total: usize) {
        self.set_phase(phase);
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    pub(super) fn reach(&self, done: usize) {
        self.done.store(done, Ordering::Relaxed);
    }

    pub fn step(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_phase(&self, phase: Phase) {
        self.phase.store(phase as u8, Ordering::Relaxed);
        let at = self.elapsed();
        if phase == Phase::Routing && self.setup_ms.load(Ordering::Relaxed) == 0 {
            self.setup_ms.store(u64::try_from(at.as_millis()).unwrap_or(u64::MAX), Ordering::Relaxed);
        }
        self.history.lock().expect("the history lock is not poisoned").push((phase, at));
    }

    pub fn phase(&self) -> Phase {
        Phase::ALL[usize::from(self.phase.load(Ordering::Relaxed))]
    }

    pub fn label(&self) -> &'static str {
        match self.phase() {
            Phase::Reading => "Reading the board",
            Phase::Routing => "Routing",
            Phase::Checking if self.stop() != Stop::Run => "Checking what is routed so far",
            Phase::Checking => "Checking the result",
            Phase::RoutingAgain => "Routing again",
            Phase::Tuning => "Tuning lengths",
            Phase::Finishing => "Finishing",
        }
    }

    pub fn history(&self) -> Vec<(Phase, Duration)> {
        self.history.lock().expect("the history lock is not poisoned").clone()
    }

    pub fn elapsed(&self) -> Duration {
        if let Some(held) = *self.held.lock().expect("the held lock is not poisoned") {
            return held;
        }
        self.started.lock().expect("the start lock is not poisoned").elapsed()
    }

    pub fn freeze_elapsed(&self, elapsed: Duration) {
        *self.held.lock().expect("the held lock is not poisoned") = Some(elapsed);
    }

    pub fn reporter(&self) -> Arc<ProgressReporter> {
        self.reporter_until(Stop::Discard)
    }

    pub(super) fn reporter_until(&self, stop: Stop) -> Arc<ProgressReporter> {
        let reporter = Arc::new(match self.checking_ends().filter(|_| stop == Stop::Finish) {
            Some(end) => ProgressReporter::watching(move || Instant::now() >= end),
            None => ProgressReporter::default(),
        });
        let mut reporters = self.reporters.lock().expect("the reporter lock is not poisoned");
        reporters.retain(|(known, _)| known.strong_count() > 0);
        reporters.push((Arc::downgrade(&reporter), stop));
        if self.stop() >= stop {
            reporter.cancel();
        }
        reporter
    }
}
