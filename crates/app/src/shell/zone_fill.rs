use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use kelvin_engine::background_jobs::BackgroundJob;
use kelvin_engine::core::{Call, Stamp};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::zone_fill::{REFILL_PHASES, kept_zone_warning};
use kelvin_engine::progress_reporter::ProgressReporter;
use serde_json::json;

use super::State;

pub(in crate::shell) struct Run {
    pub(super) job: Arc<BackgroundJob>,
    pub(super) progress: Arc<ProgressReporter>,
    result: Receiver<Result<Option<(Board, Vec<Kiid>)>, String>>,
    of: Stamp,
    started: Instant,
}

impl State {
    pub(in crate::shell) fn fill_all_zones(&mut self) {
        if self.waker.is_none() || self.engine.as_ref().is_none_or(|engine| engine.design().board.is_none()) {
            return self.engine_call(Call { command: "zone.fill".into(), args: json!({}) });
        }
        if self.checks.fill.is_some() {
            return self.say(super::feedback::Kind::Info, "Fill all zones", "The zones are being filled already.");
        }
        let Some(Ok(input)) = self.engine.as_ref().map(|engine| engine.zone_fill_input()) else { return };
        let job = self.background_jobs.create("Fill all zones");
        let progress = Arc::new(ProgressReporter::mirrored_to(REFILL_PHASES, job.clone()));
        let cancel = Arc::downgrade(&progress);
        job.set_cancel(Arc::new(move || {
            if let Some(progress) = cancel.upgrade() {
                progress.cancel();
            }
        }));
        job.report("Starting");
        let of = input.stamp().clone();
        let (send, result) = channel();
        let reporter = progress.clone();
        let waker = self.waker.clone();
        kelvin_engine::threads::run_on_thread_or_here("kelvin-zone-fill", move || {
            let _ = send.send(input.run(&reporter));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.checks.fill = Some(Run { job, progress, result, of, started: Instant::now() });
    }

    pub(in crate::shell) fn cancel_zone_fill(&mut self) {
        if let Some(run) = &self.checks.fill {
            run.progress.cancel();
        }
    }

    pub(in crate::shell) fn forget_work_beside_the_frame(&mut self) {
        super::tools::forget_autoroute(self);
        if let Some(run) = self.checks.fill.take() {
            run.progress.cancel();
            self.background_jobs.remove(&run.job);
            self.say(super::feedback::Kind::Info, "Fill all zones", "The project was left, so the running fill was stopped.");
        }
        if let Some(running) = self.checks.running.take() {
            running.progress.cancel();
        }
        if let Some(running) = self.autoplace_run.take() {
            running.cancel();
        }
        if let Some(bar) = self.find_bar.as_mut() {
            bar.forget_results();
        }
    }

    pub(in crate::shell) fn take_zone_fill(&mut self) -> bool {
        if self.away.is_some() || self.autoroute_locks_board() || self.engine.as_ref().is_some_and(|engine| engine.drafting()) {
            return false;
        }
        let Some(run) = &self.checks.fill else { return false };
        let filled = match run.result.try_recv() {
            Ok(filled) => filled,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Ok(None),
        };
        let Some(run) = self.checks.fill.take() else { return false };
        self.background_jobs.remove(&run.job);
        let filled = match filled {
            Ok(filled) => filled,
            Err(error) => {
                self.say(super::feedback::Kind::Refusal { near: None }, "Fill all zones", &error);
                return true;
            }
        };
        match filled {
            Some(filled) => self.keep_filled_zones(filled, &run.of, run.started.elapsed().as_secs_f64(), true),
            None if run.progress.is_cancelled() => self.say(super::feedback::Kind::Info, "Fill all zones", "Canceled. The zones keep their fills."),
            None => self.say(super::feedback::Kind::Info, "Fill all zones", "The fill stopped before it finished."),
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn finish_zone_fill_for_test(&mut self) {
        while self.checks.fill.is_some() && self.away.is_none() && !self.engine.as_ref().is_some_and(|engine| engine.drafting()) && !self.take_zone_fill() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    pub(in crate::shell) fn keep_filled_zones(&mut self, (filled, refused): (Board, Vec<Kiid>), of: &Stamp, seconds: f64, explicit: bool) {
        let kept: Vec<String> = refused.iter().map(|&zone| kept_zone_warning(&filled, zone)).collect();
        let handed = self.engine.as_mut().is_some_and(|engine| engine.hand_over_filled_board(filled, of));
        if handed {
            let call = Call { command: "zone.merge_filled".into(), args: json!({}) };
            let before = of.clone();
            self.engine_send_checked_now(vec![call], move |s| {
                if explicit {
                    if s.engine.as_ref().is_some_and(|engine| engine.stamp() == before) {
                        s.say(super::feedback::Kind::HiddenEdit { undo: false }, "Fill all zones", super::words::NOTHING_CHANGED);
                    }
                } else {
                    s.checked_fills_merged(&before);
                }
            }, |s, cause| s.say(super::feedback::Kind::Refusal { near: None }, "Fill all zones", cause));
            if !kept.is_empty() {
                self.say(super::feedback::Kind::Refusal { near: None }, "Zone not refilled", kept.join(" "));
            }
        } else {
            self.say(super::feedback::Kind::Refusal { near: None }, "Fill all zones", format!("The board changed during the {seconds:.1} s of the fill, so the new fills were not kept. Fill again."));
        }
    }
}
