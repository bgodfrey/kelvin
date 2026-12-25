// Port of KiCad 10.0.8 pcbnew/router/time_limit.h and time_limit.cpp.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use super::maze::Patience;
use super::pns_counters::{self, Counter};

pub const PAIRS_PER_MS: u64 = 500;

thread_local! {
    static DETERMINISTIC: Cell<bool> = const { Cell::new(false) };
    static PATIENCE: RefCell<Option<Patience>> = const { RefCell::new(None) };
}

pub(in crate::router) fn while_patient<T>(patience: &Patience, work: impl FnOnce() -> T) -> T {
    let before = PATIENCE.replace(Some(patience.clone()));
    let done = work();
    PATIENCE.set(before);
    done
}

fn is_impatient() -> bool {
    PATIENCE.with_borrow(|patience| patience.as_ref().is_some_and(Patience::is_out))
}

pub struct Deterministic(bool);

pub fn deterministic() -> Deterministic {
    Deterministic(DETERMINISTIC.with(|flag| flag.replace(true)))
}

impl Drop for Deterministic {
    fn drop(&mut self) {
        DETERMINISTIC.with(|flag| flag.set(self.0));
    }
}

fn work_over(start_pairs: u64, limit_ms: u64) -> bool {
    pns_counters::get(Counter::CollisionPairs) - start_pairs > limit_ms * PAIRS_PER_MS
}

#[derive(Clone, Copy, Debug)]
pub struct Started {
    at: Instant,
    pairs: u64,
}

impl Started {
    pub fn now() -> Started {
        Started { at: Instant::now(), pairs: pns_counters::get(Counter::CollisionPairs) }
    }
}

pub fn elapsed_over(start: Started, limit: Duration) -> bool {
    let over = if DETERMINISTIC.with(Cell::get) { work_over(start.pairs, limit.as_millis() as u64) } else { start.at.elapsed() > limit };
    if over {
        pns_counters::bump(Counter::Timeouts);
    }
    over
}

#[derive(Clone, Copy, Debug)]
pub struct TimeLimit {
    limit_ms: i32,
    start_tics: Instant,
    start_pairs: u64,
}

impl TimeLimit {
    pub fn new(milliseconds: i32) -> TimeLimit {
        TimeLimit { limit_ms: milliseconds, start_tics: Instant::now(), start_pairs: pns_counters::get(Counter::CollisionPairs) }
    }

    pub fn expired(&self) -> bool {
        let timed = self.limit_ms > 0;
        let over = if timed && DETERMINISTIC.with(Cell::get) { work_over(self.start_pairs, self.limit_ms as u64) } else { self.start_tics.elapsed().as_millis() as i64 >= self.limit_ms as i64 };
        if over && timed {
            pns_counters::bump(Counter::Timeouts);
        }
        over || is_impatient()
    }

    pub fn restart(&mut self) {
        self.start_tics = Instant::now();
        self.start_pairs = pns_counters::get(Counter::CollisionPairs);
    }

    pub fn set(&mut self, milliseconds: i32) {
        self.limit_ms = milliseconds;
    }

    pub fn get(&self) -> i32 {
        self.limit_ms
    }
}

impl Default for TimeLimit {
    fn default() -> TimeLimit {
        TimeLimit::new(0)
    }
}
