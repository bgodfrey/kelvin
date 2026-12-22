use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

pub(super) struct Crashed;

enum Verdict {
    Go,
    Die,
}

struct Seat {
    reached: Sender<Option<String>>,
    verdict: Receiver<Verdict>,
}

thread_local! {
    static SEAT: RefCell<Option<Seat>> = const { RefCell::new(None) };
}

pub(super) fn reach(step: &str) {
    SEAT.with(|seat| {
        if let Some(seat) = seat.borrow().as_ref() {
            seat.reached.send(Some(step.to_owned())).expect("the test that runs this actor is gone");
            if let Verdict::Die = seat.verdict.recv().expect("the test that runs this actor is gone") {
                std::panic::resume_unwind(Box::new(Crashed));
            }
        }
    });
}

pub(super) struct Actor<T> {
    reached: Receiver<Option<String>>,
    verdict: Sender<Verdict>,
    handle: JoinHandle<Option<T>>,
    waiting: bool,
    pub seen: Vec<String>,
}

pub(super) fn run<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> Actor<T> {
    let (reached, arrivals) = channel();
    let (verdict, orders) = channel();
    let done = reached.clone();
    let handle = std::thread::spawn(move || {
        SEAT.with(|seat| *seat.borrow_mut() = Some(Seat { reached, verdict: orders }));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
        let _ = done.send(None);
        match outcome {
            Ok(value) => Some(value),
            Err(payload) if payload.is::<Crashed>() => None,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    });
    Actor { reached: arrivals, verdict, handle, waiting: false, seen: Vec::new() }
}

impl<T> Actor<T> {
    fn arrive(&mut self) -> Option<String> {
        let step = self.reached.recv().expect("the actor ended without saying so");
        self.waiting = step.is_some();
        if let Some(step) = &step {
            self.seen.push(step.clone());
        }
        step
    }

    fn release(&mut self, verdict: Verdict) {
        if std::mem::take(&mut self.waiting) {
            self.verdict.send(verdict).expect("the actor is gone");
        }
    }

    pub fn advance(&mut self) -> Option<String> {
        self.release(Verdict::Go);
        self.arrive()
    }

    pub fn until(&mut self, step: &str) {
        loop {
            if self.waiting && self.seen.last().is_some_and(|last| last == step) {
                return;
            }
            match self.advance() {
                Some(arrived) if arrived == step => return,
                Some(_) => {}
                None => panic!("the actor ended before it reached {step}; it passed {:?}", self.seen),
            }
        }
    }

    pub fn crash(mut self) -> Vec<String> {
        if !self.waiting && self.arrive().is_none() {
            let _ = self.handle.join();
            return self.seen;
        }
        self.release(Verdict::Die);
        while self.arrive().is_some() {
            self.release(Verdict::Die);
        }
        assert!(self.handle.join().expect("the actor panicked").is_none(), "the actor was told to die and finished");
        self.seen
    }

    pub fn finish(mut self) -> (T, Vec<String>) {
        loop {
            self.release(Verdict::Go);
            if self.arrive().is_none() {
                break;
            }
        }
        let value = self.handle.join().expect("the actor panicked").expect("the actor finished");
        (value, self.seen)
    }
}
