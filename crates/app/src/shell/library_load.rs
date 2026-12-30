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
    Preview,
}

pub struct LibraryLoad {
    result: Receiver<LibraryManager>,
    job: Option<Arc<BackgroundJob>>,
    then: Then,
}

impl LibraryLoad {
    pub fn reported(&self) -> bool {
        self.job.is_some()
    }
}

pub fn start(s: &mut State, then: Then) {
    if s.library_load.as_ref().is_some_and(LibraryLoad::reported) {
        return;
    }
    let Some(engine) = &s.engine else { return };
    let kind = match then {
        Then::SymbolEditor => LibraryKind::Symbol,
        Then::Search(kind) => kind,
        Then::FootprintEditor | Then::Chooser | Then::Preview => LibraryKind::Footprint,
    };
    let manager = engine.libraries().fork();
    let total = manager.load_count(kind);
    let job = s.background_jobs.create(if kind == LibraryKind::Symbol { "Loading symbol libraries" } else { "Loading footprint libraries" });
    job.report(&format!("0 of {total}"));
    let (send, result) = channel();
    let (worker_job, waker) = (job.clone(), s.waker.clone());
    kelvin_engine::threads::run_on_thread_or_here("kelvin-libraries", move || {
        let report = |count: usize| {
            worker_job.set_current_progress(count as f64 / total.max(1) as f64);
            worker_job.report(&format!("{count} of {total}"));
        };
        match then {
            Then::Search(_) => manager.list_all_reporting(kind, &report),
            _ => manager.load_all_reporting(kind, &report),
        }
        let _ = send.send(manager);
        if let Some(waker) = waker {
            waker();
        }
    });
    s.library_load = Some(LibraryLoad { result, job: Some(job), then });
}

fn footprint_of(manager: &LibraryManager, lib_id: &str) -> Option<String> {
    let lib = manager.symbol(lib_id).ok()?;
    lib.field_by_name("Footprint").map(|field| field.text.text.clone()).filter(|footprint| !footprint.is_empty())
}

fn unread(manager: &LibraryManager, kind: LibraryKind, lib_id: &str) -> bool {
    lib_id.split_once(':').is_some_and(|(nickname, _)| manager.unread(kind, nickname))
}

pub fn for_preview(s: &mut State, lib_id: &str, footprint: bool) -> bool {
    let (Some(waker), Some(engine)) = (s.waker.clone(), &s.engine) else { return false };
    let libraries = engine.libraries();
    let ready = if footprint {
        !unread(libraries, LibraryKind::Footprint, lib_id)
    } else {
        !unread(libraries, LibraryKind::Symbol, lib_id) && !footprint_of(libraries, lib_id).is_some_and(|footprint| unread(libraries, LibraryKind::Footprint, &footprint))
    };
    if ready {
        return false;
    }
    if let Some(load) = &s.library_load {
        return !load.reported();
    }
    let (manager, lib_id) = (libraries.share(), lib_id.to_owned());
    let (send, result) = channel();
    kelvin_engine::threads::run_on_thread_or_here("kelvin-preview", move || {
        if let Some(footprint) = if footprint { Some(lib_id) } else { footprint_of(&manager, &lib_id) } {
            let _ = manager.footprint(&footprint);
        }
        let _ = send.send(manager);
        waker();
    });
    s.library_load = Some(LibraryLoad { result, job: None, then: Then::Preview });
    true
}

impl State {
    pub(super) fn take_libraries(&mut self, tx: &mut rune::Tx) -> bool {
        let previewed = chooser::take_preview(self, tx);
        let Some(load) = &self.library_load else { return previewed };
        let received = if rune::is_headless() {
            let waited = std::time::Instant::now();
            let received = load.result.recv().map_err(|_| TryRecvError::Disconnected);
            eprintln!("kelvin: headless library wait {} ms at {} ms", waited.elapsed().as_secs_f64() * 1000.0, self.ui.now * 1000.0);
            received
        } else {
            load.result.try_recv()
        };
        let manager = match received {
            Err(TryRecvError::Empty) => return previewed,
            Err(TryRecvError::Disconnected) => None,
            Ok(manager) => Some(manager),
        };
        let load = self.library_load.take().expect("a load was waiting");
        if let Some(job) = &load.job {
            self.background_jobs.remove(job);
        }
        let (Some(manager), Some(engine)) = (manager, &self.engine) else { return true };
        engine.libraries().adopt(manager);
        match load.then {
            Then::SymbolEditor => self.expanded_all_symbol_libraries(),
            Then::FootprintEditor => self.expanded_all_footprint_libraries(),
            Then::Chooser => chooser::expanded_all(self),
            Then::Search(_) => chooser::index_ready(self),
            Then::Preview => chooser::refresh_preview(self),
        }
        true
    }
}

#[cfg(test)]
impl State {
}
