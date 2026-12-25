use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::background_jobs::BackgroundJob;
use kelvin_engine::library::{LibraryKind, LibraryManager};

use super::{State, chooser};

#[derive(Clone, Copy)]
pub enum Then {
    SymbolEditor,
    FootprintEditor,
    Chooser,
    Search(LibraryKind),
}

pub struct LibraryLoad {
    result: Receiver<LibraryManager>,
    job: Arc<BackgroundJob>,
    then: Then,
}

pub fn start(s: &mut State, then: Then) {
    if s.library_load.is_some() {
        return;
    }
    let Some(engine) = &s.engine else { return };
    let kind = match then {
        Then::SymbolEditor => LibraryKind::Symbol,
        Then::Search(kind) => kind,
        Then::FootprintEditor | Then::Chooser => LibraryKind::Footprint,
    };
    let manager = engine.libraries().fork();
    let total = manager.load_count(kind);
    let job = s.background_jobs.create(if kind == LibraryKind::Symbol { "Loading symbol libraries" } else { "Loading footprint libraries" });
    job.report(&format!("0 of {total}"));
    let (send, result) = channel();
    let (worker_job, waker) = (job.clone(), s.waker.clone());
    kelvin_engine::threads::run_on_thread_or_here("kelvin-libraries", move || {
        manager.load_all_reporting(kind, &|count| {
            worker_job.set_current_progress(count as f64 / total.max(1) as f64);
            worker_job.report(&format!("{count} of {total}"));
        });
        let _ = send.send(manager);
        if let Some(waker) = waker {
            waker();
        }
    });
    s.library_load = Some(LibraryLoad { result, job, then });
}

impl State {
    pub(super) fn take_libraries(&mut self) -> bool {
        let previewed = chooser::take_preview(self);
        let Some(load) = &self.library_load else { return previewed };
        let received = if rune::is_headless() { load.result.recv().map_err(|_| TryRecvError::Disconnected) } else { load.result.try_recv() };
        let manager = match received {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
            Ok(manager) => Some(manager),
        };
        let load = self.library_load.take().expect("a load was waiting");
        self.background_jobs.remove(&load.job);
        let (Some(manager), Some(engine)) = (manager, &self.engine) else { return true };
        engine.libraries().adopt(manager);
        match load.then {
            Then::SymbolEditor => self.expanded_all_symbol_libraries(),
            Then::FootprintEditor => self.expanded_all_footprint_libraries(),
            Then::Chooser => chooser::expanded_all(self),
            Then::Search(_) => chooser::search_again(self),
        }
        true
    }
}

#[cfg(test)]
impl State {
}
