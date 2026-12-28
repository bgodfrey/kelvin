use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SendError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use kelvin_ax::access::{Access, Level};
use kelvin_plugins::Stopper;
use serde_json::Value;

pub(crate) type Said = Result<Value, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    Cancelled,
    Left,
    Stopped,
    AiOff,
    Practice,
    Project,
}

impl End {
    pub(crate) fn words(self) -> &'static str {
        match self {
            End::Cancelled => "cancelled by the client",
            End::Left => "the agent disconnected before this call ended",
            End::Stopped => "the user stopped this agent in Kelvin; it can do nothing more",
            End::AiOff => "the user turned AI off in Kelvin",
            End::Practice => "Kelvin is showing a practice board to its user; try again when the tour has ended",
            End::Project => "the user opened another project; the call did not finish on it, so run it again",
        }
    }

    fn refuses_next(self) -> bool {
        matches!(self, End::Left | End::Stopped | End::AiOff | End::Practice)
    }
}

#[derive(Default)]
pub(crate) struct Ending {
    stop: Stopper,
    why: OnceLock<End>,
    asked: AtomicBool,
}

impl Ending {
    pub(crate) fn end(&self, why: End) {
        self.why.get_or_init(|| why);
        self.stop.stop();
    }

    pub(crate) fn why(&self) -> Option<End> {
        self.why.get().copied()
    }

    pub(crate) fn stopper(&self) -> Stopper {
        self.stop.clone()
    }
}

#[derive(Clone)]
pub struct Answer {
    to: Sender<Said>,
    pub(crate) ending: Arc<Ending>,
}

impl Answer {
    pub(super) fn of(to: Sender<Said>, ending: Arc<Ending>) -> Answer {
        Answer { to, ending }
    }

    pub(crate) fn send(&self, said: Said) -> Result<(), SendError<Said>> {
        self.ending.asked.store(false, Ordering::Release);
        self.to.send(said)
    }

    pub(crate) fn ended(&self) -> bool {
        self.ending.why().is_some()
    }

    pub(crate) fn refused(&self) -> bool {
        let Some(why) = self.ending.why() else { return false };
        let _ = self.send(Err(why.words().to_owned()));
        true
    }
}

impl From<Sender<Said>> for Answer {
    fn from(to: Sender<Said>) -> Answer {
        Answer::of(to, Arc::default())
    }
}

#[derive(Default)]
struct Held {
    refusal: Option<End>,
    call: Arc<Ending>,
}

pub(crate) struct Owner {
    pub(crate) session: u64,
    pub(crate) asked: Option<Level>,
    pub(super) run: Option<String>,
    held: Mutex<Held>,
    pub(super) entered: Mutex<Option<(PathBuf, Access)>>,
    news: Mutex<Vec<String>>,
}

fn locked<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Owner {
    pub(super) fn tell(&self, news: String) {
        locked(&self.news).push(news);
    }

    pub(super) fn news(&self) -> Option<String> {
        let told = std::mem::take(&mut *locked(&self.news));
        (!told.is_empty()).then(|| told.join("\n"))
    }

    pub(super) fn begin(&self) -> Result<Arc<Ending>, End> {
        let mut held = locked(&self.held);
        if let Some(refusal) = held.refusal {
            return Err(refusal);
        }
        held.call = Arc::new(Ending { asked: true.into(), ..Ending::default() });
        Ok(held.call.clone())
    }

    pub(super) fn end(&self, why: End) {
        let mut held = locked(&self.held);
        if why.refuses_next() {
            held.refusal = Some(held.refusal.filter(|was| *was != End::Practice).unwrap_or(why));
        }
        held.call.end(why);
    }

    fn works(&self) -> bool {
        let call = &locked(&self.held).call;
        call.asked.load(Ordering::Acquire) && call.why().is_none() && Arc::strong_count(call) > 1
    }

    pub(super) fn dismissed(&self) -> bool {
        locked(&self.held).refusal.is_some_and(|refusal| refusal != End::Practice)
    }
}

#[derive(Default)]
struct Door {
    shut: Option<End>,
    stopped_runs: Vec<String>,
    owners: Vec<Arc<Owner>>,
}

#[derive(Default)]
pub(crate) struct Owners(Mutex<Door>);

impl Owners {
    pub(crate) fn join(&self, session: u64, run: Option<String>, asked: Option<Level>) -> Result<Arc<Owner>, End> {
        let mut door = locked(&self.0);
        if let Some(why) = door.shut {
            return Err(why);
        }
        let refusal = run.as_ref().filter(|run| door.stopped_runs.contains(run)).map(|_| End::Stopped);
        let owner = Arc::new(Owner { session, asked, run, held: Mutex::new(Held { refusal, call: Arc::default() }), entered: Mutex::default(), news: Mutex::default() });
        door.owners.push(owner.clone());
        Ok(owner)
    }

    pub(super) fn leave(&self, owner: &Arc<Owner>) {
        locked(&self.0).owners.retain(|known| !Arc::ptr_eq(known, owner));
        owner.end(End::Left);
    }

    pub(super) fn get(&self, session: u64) -> Option<Arc<Owner>> {
        locked(&self.0).owners.iter().find(|owner| owner.session == session).cloned()
    }

    pub(super) fn working(&self) -> Vec<u64> {
        locked(&self.0).owners.iter().filter(|owner| owner.works()).map(|owner| owner.session).collect()
    }

    pub(crate) fn retire(&self, whom: impl Fn(&Owner) -> bool, why: End) {
        let mut door = locked(&self.0);
        if matches!(why, End::AiOff | End::Practice) {
            door.shut = door.shut.filter(|was| *was == End::AiOff).or(Some(why));
        }
        door.owners.iter().filter(|owner| whom(owner)).for_each(|owner| owner.end(why));
    }

    pub(crate) fn stop_run(&self, run: &str) {
        locked(&self.0).stopped_runs.push(run.to_owned());
        self.retire(|owner| owner.run.as_deref() == Some(run), End::Stopped);
    }

    pub(crate) fn end_practice(&self) {
        let mut door = locked(&self.0);
        door.shut = door.shut.filter(|why| *why != End::Practice);
        for owner in &door.owners {
            let mut held = locked(&owner.held);
            held.refusal = held.refusal.filter(|why| *why != End::Practice);
        }
    }
}
