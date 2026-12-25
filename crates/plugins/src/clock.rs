use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub memory: usize,
    pub stack: usize,
    pub cpu: Duration,
    pub wall: Duration,
    pub grace: Duration,
    pub log_bytes: usize,
    pub calls: usize,
    pub changes: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            memory: 256 << 20,
            stack: 1 << 20,
            cpu: Duration::from_secs(5),
            wall: Duration::from_secs(120),
            grace: Duration::ZERO,
            log_bytes: 32 << 10,
            calls: 100_000,
            changes: 20_000,
        }
    }
}

impl Limits {
    pub fn agent() -> Limits {
        Limits::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Script,
    Total,
}

#[derive(Debug, Clone, Default)]
pub struct Stopper(Arc<AtomicBool>);

impl Stopper {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
pub struct Clock {
    pub limits: Limits,
    started: Instant,
    host_nanos: AtomicU64,
    stopped: AtomicBool,
    owner: Stopper,
    allowed_nanos: AtomicU64,
}

impl Clock {
    pub fn start(limits: Limits, owner: Stopper) -> Clock {
        Clock { limits, started: Instant::now(), host_nanos: AtomicU64::new(0), stopped: AtomicBool::new(false), owner, allowed_nanos: AtomicU64::new(0) }
    }

    pub fn total(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn host(&self) -> Duration {
        Duration::from_nanos(self.host_nanos.load(Ordering::Relaxed))
    }

    pub fn script(&self) -> Duration {
        self.total().saturating_sub(self.host())
    }

    pub fn add_host(&self, spent: Duration) {
        self.host_nanos.fetch_add(u64::try_from(spent.as_nanos()).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    fn wall(&self) -> Duration {
        self.limits.wall.max(Duration::from_nanos(self.allowed_nanos.load(Ordering::Relaxed)))
    }

    pub fn allow_to_report(&self) {
        if !self.limits.grace.is_zero() && self.total() >= self.limits.wall {
            let until = u64::try_from((self.total() + self.limits.grace).as_nanos()).unwrap_or(u64::MAX);
            if self.allowed_nanos.load(Ordering::Relaxed) == 0 {
                self.allowed_nanos.store(until, Ordering::Relaxed);
            }
        }
    }

    pub fn over(&self) -> Option<Over> {
        if self.total() >= self.wall() {
            Some(Over::Total)
        } else if self.script() >= self.limits.cpu {
            Some(Over::Script)
        } else {
            None
        }
    }

    pub(crate) fn over_by(&self, grace: Duration) -> bool {
        self.total() >= self.wall() + grace || self.script() >= self.limits.cpu + grace
    }

    pub fn remaining(&self) -> Duration {
        self.limits.cpu.saturating_sub(self.script()).min(self.wall().saturating_sub(self.total()))
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed) || self.owner.stopped()
    }

    pub(crate) fn owner(&self) -> Stopper {
        self.owner.clone()
    }

    pub fn must_stop(&self) -> bool {
        self.stopped() || self.over().is_some()
    }

    pub fn must_interrupt(&self) -> bool {
        self.stopped() || self.total() >= self.wall().max(self.limits.wall.saturating_add(self.limits.grace))
    }
}
