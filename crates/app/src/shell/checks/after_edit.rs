use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use kelvin_engine::core::Stamp;
use kelvin_engine::core::checks::DrcInput;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::drc::incremental::{Checked, Refused, Wanted};
use kelvin_engine::pcb::drc::marker_list::DrcMarkers;
use kelvin_engine::progress_reporter::ProgressReporter;

use super::run::{Checker, Finished};
use super::super::State;

struct Done {
    outcome: Result<(DrcMarkers, Option<Checked>), Refused>,
    base: Option<Checked>,
    seconds: f64,
    cancelled: bool,
}

struct Job {
    of: Stamp,
    revision: u64,
    nonce: u64,
    stop: Arc<ProgressReporter>,
    result: Receiver<Done>,
}

#[derive(Default)]
pub(in crate::shell) struct AfterEdit {
    base: Option<Checked>,
    job: Option<Job>,
}

impl AfterEdit {
    pub(super) fn seed(&mut self, checked: Option<Checked>) {
        self.base = checked;
    }

    pub(super) fn rebase(&mut self, live: Arc<Board>) {
        if let Some(base) = &mut self.base {
            base.rebase(live);
        }
    }

    pub(super) fn forget(&mut self) {
        self.base = None;
        if let Some(job) = self.job.take() {
            job.stop.cancel();
        }
    }
}

impl State {
    fn edit_in_progress(&self) -> bool {
        self.engine.as_ref().is_some_and(|engine| engine.drafting()) || super::super::tools::gesture_active(self)
    }

    fn after_edit_due(&self) -> bool {
        let Some(engine) = self.engine.as_ref() else { return false };
        let ran_for = self.checks.ran_for(Checker::Design);
        engine.design().board.is_some()
            && !self.edit_in_progress()
            && self.away.is_none()
            && super::super::dock::checks_open(self)
            && self.checks.drc.is_some()
            && !self.checks.test_footprints
            && self.checks.running.is_none()
            && self.checks.fill.is_none()
            && self.checks.after_edit.job.is_none()
            && ran_for.is_some_and(|ran| ran != &engine.stamp())
    }

    fn start_after_edit(&mut self) {
        let Some(engine) = self.engine.as_ref() else { return };
        let Ok(input) = DrcInput::new(engine) else { return };
        let (of, revision, nonce) = (engine.stamp(), engine.revision(), self.engine_nonce);
        let wanted = Wanted { units: self.report_units().0, report_all_track_errors: self.ui.pcbnew.drc_report_all_track_errors, refill: self.checks.refill_zones, parity: false, every: false };
        let fit = super::fit::prepare(engine, self.doc.cursor.units);
        let base = self.checks.after_edit.base.take();
        let waker = self.waker.clone();
        let (send, result) = channel();
        let stop = Arc::new(ProgressReporter::new(0));
        let stopped = stop.clone();
        let started = kelvin_engine::threads::spawn_or_give_back("kelvin-checks-after-edit", move || {
            kelvin_engine::threads::lower_priority();
            let started = Instant::now();
            let outcome = kelvin_engine::threads::background_pool().install(|| input.check_after_edit(base.as_ref(), wanted, Some(&stopped), |context, checker, violations| DrcMarkers::new(context, checker, violations, false)));
            let outcome = outcome.map(|mut outcome| {
                if !stopped.is_cancelled() && let Some(add) = fit {
                    add(&mut outcome.result);
                }
                (outcome.result, outcome.checked)
            });
            if send.send(Done { outcome, base, seconds: started.elapsed().as_secs_f64(), cancelled: stopped.is_cancelled() }).is_ok()
                && let Some(waker) = waker
            {
                waker();
            }
        });
        if started.is_ok() {
            self.checks.after_edit.job = Some(Job { of, revision, nonce, stop, result });
        }
    }

    fn collect_after_edit(&mut self) -> bool {
        let Some(job) = &self.checks.after_edit.job else { return false };
        let done = match job.result.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                self.checks.after_edit.job = None;
                return false;
            }
        };
        let Some(Job { of, revision, nonce, .. }) = self.checks.after_edit.job.take() else { return false };
        let (markers, checked) = match done.outcome {
            Ok(result) if !done.cancelled => result,
            Ok(_) | Err(Refused::Rules(_)) | Err(Refused::Cancelled) => {
                self.checks.after_edit.base = done.base;
                return false;
            }
        };
        self.checks.after_edit.base = checked;
        if nonce != self.engine_nonce || self.checks.running.is_some() {
            return false;
        }
        let followed = if self.checks.shown == Checker::Design { self.followed_finding() } else { None };
        self.checks.drc = Some(Finished { markers, seconds: done.seconds, cancelled: false });
        self.checks.updated_after_edit = true;
        *self.checks.ran_at = Some(revision);
        self.checks.set_ran_for(Checker::Design, Some(of));
        self.list_price_cliffs();
        self.show_markers();
        self.announce_cleared(followed);
        true
    }

    pub(in crate::shell) fn poll_after_edit(&mut self) -> bool {
        if let Some(job) = &self.checks.after_edit.job
            && self.edit_in_progress()
        {
            job.stop.cancel();
        }
        let shown = self.collect_after_edit();
        if self.after_edit_due() {
            self.start_after_edit();
        }
        shown
    }

    #[cfg(test)]
    pub(in crate::shell) fn wait_for_check_after_edit(&mut self) -> bool {
        let Some(job) = &self.checks.after_edit.job else { return false };
        let Ok(done) = job.result.recv() else { return false };
        let (send, result) = channel();
        let _ = send.send(done);
        if let Some(job) = &mut self.checks.after_edit.job {
            job.result = result;
        }
        self.collect_after_edit()
    }
}

#[cfg(test)]
#[path = "after_edit_tests.rs"]
mod tests;
