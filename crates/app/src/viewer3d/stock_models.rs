use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;

use kelvin_engine::background_jobs::BackgroundJob;
use kelvin_engine::pcb::model3d::stock::{self, megabytes, Outcome, Plan, Source};
use rune::{Cursor, El, icon, text};

use crate::shell::chrome::pill;
use crate::shell::icons;
use crate::shell::keymap::Action;
use crate::shell::State;
use crate::theme::{space, text as ty};
use crate::shell::feedback::Kind;

pub struct Fetching {
    done: Arc<AtomicUsize>,
    total: usize,
    cancel: Arc<AtomicBool>,
    reply: Receiver<Outcome>,
    job: Arc<BackgroundJob>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Last {
    Offline,
    Failed(usize),
}

#[derive(Default)]
pub struct StockModels {
    pub fetching: Option<Fetching>,
    pub last: Option<Last>,
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub fn summary(outcome: &Outcome) -> (String, String) {
    let cache = stock::cache_dir().map(|dir| format!(" The cache holds {} in {}.", megabytes(stock::cache_size(&dir)), dir.display())).unwrap_or_default();
    if outcome.offline() {
        return ("3D models not fetched".to_owned(), format!("Kelvin could not reach KiCad's model library ({}). Simple placeholder models stay until you try again.", outcome.failed[0].1));
    }
    let mut detail = format!("{} from KiCad's library {} ({}) in {:.1} s.", plural(outcome.fetched.len(), "model", "models"), stock::LIBRARY_TAG, megabytes(outcome.bytes()), outcome.seconds);
    if outcome.present > 0 {
        detail.push_str(&format!(" {} already on this machine.", plural(outcome.present, "model was", "models were")));
    }
    if let Some((relative, reason)) = outcome.failed.first() {
        detail.push_str(&format!(" {} not fetched; {}: {reason}.", plural(outcome.failed.len(), "model", "models"), stock::file_name(relative)));
    }
    detail.push_str(&cache);
    let title = if outcome.cancelled { "3D model download stopped" } else { "3D models fetched" };
    (title.to_owned(), detail)
}

impl State {
    fn stock_plan(&self) -> Option<&Plan> {
        self.viewer3d.built.as_ref().map(|built| &built.stock).filter(|plan| !plan.wanted.is_empty())
    }

    pub fn fetch_stock_models(&mut self) {
        if let Some(fetching) = &self.viewer3d.stock.fetching {
            fetching.cancel.store(true, Ordering::Relaxed);
            return;
        }
        let Some(plan) = self.stock_plan().cloned() else {
            self.say(Kind::Info, "No 3D models to fetch", "Every model this board names is on this machine, or none of the missing ones is in KiCad's library.");
            return;
        };
        let Some(dir) = stock::cache_dir() else {
            self.say(Kind::Refusal { near: None }, "3D models not fetched", "Kelvin has no folder for downloaded 3D models on this machine.");
            return;
        };
        let installed = self.viewer3d.installed_model_dirs();
        let done = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let total = plan.wanted.len();
        let job = self.background_jobs.create(&format!("Fetching {}", plural(total, "3D model", "3D models")));
        let (send, reply) = channel();
        let (progress, stop, reporter, waker) = (done.clone(), cancel.clone(), job.clone(), self.waker.clone());
        let work = move || {
            let outcome = stock::fetch(&plan, &Source::kicad(), &dir, &installed, &stop, &|done, total| {
                progress.store(done, Ordering::Relaxed);
                reporter.set_current_progress(done as f64 / total.max(1) as f64);
                if let Some(waker) = &waker {
                    waker();
                }
            });
            let _ = send.send(outcome);
        };
        if kelvin_engine::threads::spawn_or_give_back("kelvin-3d-stock", work).is_err() {
            self.background_jobs.remove(&job);
            self.say(Kind::Refusal { near: None }, "3D models not fetched", "Kelvin could not start a thread for the download. Try again.");
            return;
        }
        self.viewer3d.stock = StockModels { fetching: Some(Fetching { done, total, cancel, reply, job }), last: None };
    }

    pub(crate) fn take_stock_models(&mut self) -> bool {
        let Some(fetching) = &self.viewer3d.stock.fetching else { return false };
        let received = if rune::is_headless() { fetching.reply.recv().map_err(|_| TryRecvError::Disconnected) } else { fetching.reply.try_recv() };
        if matches!(received, Err(TryRecvError::Empty)) {
            return false;
        }
        let fetching = self.viewer3d.stock.fetching.take().expect("a fetch is running");
        self.background_jobs.remove(&fetching.job);
        let Ok(outcome) = received else { return true };
        self.viewer3d.stock.last = if outcome.offline() {
            Some(Last::Offline)
        } else {
            (!outcome.failed.is_empty()).then_some(Last::Failed(outcome.failed.len()))
        };
        let (title, detail) = summary(&outcome);
        self.say(Kind::Info, title, detail);
        if !outcome.fetched.is_empty() || outcome.present > 0 || outcome.lacked() > 0 {
            self.viewer3d.forget_models();
        }
        true
    }

    pub fn forget_absent_stock_models(&mut self) -> Result<usize, String> {
        let dir = stock::cache_dir().ok_or("Kelvin has no folder for downloaded 3D models on this machine.")?;
        let forgotten = stock::forget_absent(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        self.viewer3d.forget_models();
        Ok(forgotten)
    }

    pub fn clear_stock_models(&mut self) -> Result<u64, String> {
        let dir = stock::cache_dir().ok_or("Kelvin has no folder for downloaded 3D models on this machine.")?;
        let freed = stock::clear(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        self.viewer3d.forget_models();
        Ok(freed)
    }
}

pub fn control(s: &State) -> Option<El> {
    let viewer = &s.viewer3d;
    let c = &s.theme.c;
    let (label, help) = match &viewer.stock.fetching {
        Some(fetching) => (
            format!("Fetching {} of {}", fetching.done.load(Ordering::Relaxed).min(fetching.total), fetching.total),
            "Press to stop. Models fetched so far are kept.".to_owned(),
        ),
        None => {
            let plan = s.stock_plan()?;
            let count = plan.wanted.len();
            let label = match viewer.stock.last {
                Some(Last::Offline) => "Offline. Try again".to_owned(),
                Some(Last::Failed(_)) => format!("Try {} again", plural(count, "model", "models")),
                None => format!("Get {}", plural(count, "model", "models")),
            };
            let help = format!(
                "Downloads {} for {} from KiCad's 3D model library (kicad-packages3D {} on gitlab.com) into Kelvin's cache, checks each against the library's checksum, and replaces the stand-ins. The board file does not change.",
                plural(count, "model", "models"),
                plural(plan.part_count(), "part", "parts"),
                stock::LIBRARY_TAG
            );
            (label, help)
        }
    };
    let name = s.keymap.binding(Action::V3dFetchModels).name.clone();
    Some(
        pill(c)
            .key("viewer3d-stock")
            .px(space::ROW_PAD + space::STRIP_GAP)
            .role("button")
            .label(label.clone())
            .help(format!("{name}\n{help}"))
            .cursor(Cursor::Pointer)
            .hover(c.hover)
            .press(c.pressed)
            .focusable(true)
            .on_press(|s: &mut State| s.fetch_stock_models())
            .gap(space::ROW_PAD)
            .child(icon(if viewer.stock.fetching.is_some() { &icons::STOP } else { &icons::DOWNLOAD }, ty::LABEL.line_height).color(c.ink_muted).a11y_hidden())
            .child(text(label).font(ty::FIGURE).color(c.ink)),
    )
}
