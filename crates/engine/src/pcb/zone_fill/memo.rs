use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub use crate::geom::memo::{Digest, Memo};
use crate::geom::memo::{DEFAULT_BUDGET_BYTES, DEFAULT_MIN_VERTICES};
use crate::geom::shape_poly_set::ShapePolySet;

static ENABLED: AtomicBool = AtomicBool::new(false);
static MIN_VERTICES: AtomicI32 = AtomicI32::new(DEFAULT_MIN_VERTICES);
static OWNERS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
static SLOT_ADDED: Condvar = Condvar::new();

const IDLE_RELEASE_AFTER: Duration = Duration::from_secs(60);
const TOTAL_BUDGET_BYTES: usize = DEFAULT_BUDGET_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Whole,
    Partial,
}

struct Slot {
    path: PathBuf,
    memo: Arc<Memo>,
}

fn owners() -> std::sync::MutexGuard<'static, Vec<Slot>> {
    OWNERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_min_vertices(vertices: i32) {
    MIN_VERTICES.store(vertices, Ordering::Relaxed);
}

pub fn for_board(path: &Path) -> Option<Arc<Memo>> {
    if !enabled() {
        return None;
    }
    start_idle_release();
    Some(slot_for(path))
}

fn slot_for(path: &Path) -> Arc<Memo> {
    let mut owners = owners();
    let memo = match owners.iter().find(|slot| slot.path == path) {
        Some(slot) => slot.memo.clone(),
        None => {
            let memo = Arc::new(Memo::new(DEFAULT_BUDGET_BYTES, MIN_VERTICES.load(Ordering::Relaxed)));
            owners.push(Slot { path: path.to_path_buf(), memo: memo.clone() });
            SLOT_ADDED.notify_all();
            memo
        }
    };
    memo.touch();
    memo
}

pub fn finish_fill(path: &Path, pass: Pass) {
    let mut owners = owners();
    if let Some(slot) = owners.iter().find(|slot| slot.path == path) {
        match pass {
            Pass::Whole => slot.memo.end_pass(),
            Pass::Partial => slot.memo.end_partial_pass(),
        }
    }
    release_least_recent_over(&mut owners, path, TOTAL_BUDGET_BYTES);
}

fn release_least_recent_over(owners: &mut Vec<Slot>, keep: &Path, total_budget: usize) {
    while owners.iter().map(|slot| slot.memo.size().1).sum::<usize>() > total_budget {
        let oldest = owners
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.path != keep && Arc::strong_count(&slot.memo) == 1)
            .max_by_key(|(_, slot)| slot.memo.idle_for())
            .map(|(at, _)| at);
        let Some(at) = oldest else { break };
        owners.remove(at);
    }
}

pub fn release(path: &Path) {
    owners().retain(|slot| slot.path != path);
}

pub fn release_idle(older_than: Duration) {
    release_idle_from(&mut owners(), older_than);
}

fn release_idle_from(owners: &mut Vec<Slot>, older_than: Duration) {
    owners.retain(|slot| Arc::strong_count(&slot.memo) > 1 || slot.memo.idle_for() < older_than);
}

fn start_idle_release() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("fill-memo-idle".into()).spawn(|| release_when_due(&OWNERS, &SLOT_ADDED, IDLE_RELEASE_AFTER));
    });
}

fn release_when_due(owners: &Mutex<Vec<Slot>>, slot_added: &Condvar, after: Duration) -> ! {
    let mut held = owners.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    loop {
        release_idle_from(&mut held, after);
        held = match next_due(&held, after) {
            None => slot_added.wait(held).unwrap_or_else(|poisoned| poisoned.into_inner()),
            Some(wait) => slot_added.wait_timeout(held, wait).unwrap_or_else(|poisoned| poisoned.into_inner()).0,
        };
    }
}

fn next_due(owners: &[Slot], after: Duration) -> Option<Duration> {
    owners.iter().map(|slot| Some(after.saturating_sub(slot.memo.idle_for())).filter(|left| !left.is_zero()).unwrap_or(after)).min()
}

#[derive(Debug)]
pub struct Owner(PathBuf);

impl Owner {
    pub fn new(board: PathBuf) -> Owner {
        Owner(board)
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        release(&self.0);
    }
}

pub fn release_all() {
    owners().clear();
}

pub fn owned_stats(path: &Path) -> Option<((u64, u64), (usize, usize))> {
    owners().iter().find(|slot| slot.path == path).map(|slot| (slot.memo.stats(), slot.memo.size()))
}

pub struct JobResult {
    pub fill: ShapePolySet,
    pub pre_knockout_fill: Option<ShapePolySet>,
    pub same_net_apron: Option<ShapePolySet>,
}

pub struct RefillResult {
    pub fill: ShapePolySet,
}

fn heap(poly: &Option<ShapePolySet>) -> usize {
    poly.as_ref().map_or(0, ShapePolySet::heap_bytes)
}

pub fn get_poly(memo: Option<&Memo>, key: Digest) -> Option<Arc<ShapePolySet>> {
    memo?.get::<ShapePolySet>(key)
}

pub fn put_poly(memo: Option<&Memo>, key: Digest, poly: &ShapePolySet, cost: Duration) {
    if let Some(memo) = memo {
        let stored = poly.clone_drop_triangulation();
        let bytes = stored.heap_bytes();
        memo.put(key, stored, bytes, cost);
    }
}

pub fn get_job(memo: Option<&Memo>, key: Digest) -> Option<Arc<JobResult>> {
    memo?.get::<JobResult>(key)
}

pub fn put_job(memo: Option<&Memo>, key: Digest, result: &JobResult, cost: Duration) {
    let Some(memo) = memo else { return };
    let stored = JobResult {
        fill: result.fill.clone_drop_triangulation(),
        pre_knockout_fill: result.pre_knockout_fill.as_ref().map(ShapePolySet::clone_drop_triangulation),
        same_net_apron: result.same_net_apron.as_ref().map(ShapePolySet::clone_drop_triangulation),
    };
    let bytes = stored.fill.heap_bytes() + heap(&stored.pre_knockout_fill) + heap(&stored.same_net_apron);
    memo.put(key, stored, bytes, cost);
}

pub fn get_refill(memo: Option<&Memo>, key: Digest) -> Option<Arc<RefillResult>> {
    memo?.get::<RefillResult>(key)
}

pub fn put_refill(memo: Option<&Memo>, key: Digest, fill: &ShapePolySet, cost: Duration) {
    if let Some(memo) = memo {
        let stored = fill.clone_drop_triangulation();
        let bytes = stored.heap_bytes();
        memo.put(key, RefillResult { fill: stored }, bytes, cost);
    }
}

pub fn simplify(memo: Option<&Memo>, poly: &mut ShapePolySet) {
    let Some(key) = memo.and_then(|memo| memo.poly_key(1, &[poly], &[])) else {
        poly.simplify();
        return;
    };
    if let Some(done) = get_poly(memo, key) {
        *poly = done.clone_drop_triangulation();
        return;
    }
    let started = Instant::now();
    poly.simplify();
    put_poly(memo, key, poly, started.elapsed());
}

pub fn inflate_round(memo: Option<&Memo>, source: &ShapePolySet, amount: i32, max_error: i32) -> ShapePolySet {
    let key = memo.and_then(|memo| memo.poly_key(4, &[source], &[amount as i64, max_error as i64]));
    if let Some(done) = key.and_then(|key| get_poly(memo, key)) {
        return done.clone_drop_triangulation();
    }
    let started = Instant::now();
    let mut inflated = source.clone();
    inflated.inflate(amount, crate::geom::corner_strategy::CornerStrategy::RoundAllCorners, max_error, false);
    if let Some(key) = key {
        put_poly(memo, key, &inflated, started.elapsed());
    }
    inflated
}

pub fn inflate_with_linked_holes(memo: Option<&Memo>, poly: &mut ShapePolySet, amount: i32, max_error: i32) {
    let key = memo.and_then(|memo| memo.poly_key(6, &[poly], &[amount as i64, max_error as i64]));
    if let Some(done) = key.and_then(|key| get_poly(memo, key)) {
        *poly = done.clone_drop_triangulation();
        return;
    }
    let started = Instant::now();
    poly.inflate_with_linked_holes(amount, crate::geom::corner_strategy::CornerStrategy::RoundAllCorners, max_error);
    if let Some(key) = key {
        put_poly(memo, key, poly, started.elapsed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(name: &str, held_bytes: usize) -> Slot {
        let memo = Arc::new(Memo::new(DEFAULT_BUDGET_BYTES, 1));
        memo.put(1, 0u8, held_bytes, Duration::from_millis(1));
        Slot { path: PathBuf::from(name), memo }
    }

    #[test]
    fn two_boards_together_never_hold_more_than_the_total_and_the_older_one_goes() {
        let mut owners = vec![slot("old", 120 << 20), slot("new", 120 << 20)];
        std::thread::sleep(Duration::from_millis(5));
        owners[1].memo.touch();
        release_least_recent_over(&mut owners, Path::new("new"), TOTAL_BUDGET_BYTES);
        assert_eq!(owners.len(), 1);
        assert_eq!(owners[0].path, PathBuf::from("new"));
    }

    #[test]
    fn the_board_that_is_filling_and_a_board_in_use_are_never_released() {
        let mut owners = vec![slot("running", 150 << 20), slot("other", 150 << 20)];
        let in_use = owners[1].memo.clone();
        release_least_recent_over(&mut owners, Path::new("running"), TOTAL_BUDGET_BYTES);
        assert_eq!(owners.len(), 2);
        drop(in_use);
    }

    #[test]
    fn a_memo_idle_past_the_limit_is_released_unless_a_fill_holds_it() {
        let mut owners = vec![slot("idle", 1 << 20), slot("busy", 1 << 20)];
        let busy = owners[1].memo.clone();
        std::thread::sleep(Duration::from_millis(5));
        release_idle_from(&mut owners, Duration::from_millis(1));
        assert_eq!(owners.len(), 1);
        assert_eq!(owners[0].path, PathBuf::from("busy"));
        drop(busy);
        release_idle_from(&mut owners, Duration::from_secs(3600));
        assert_eq!(owners.len(), 1);
    }

    #[test]
    fn the_idle_thread_waits_for_the_earliest_memo_and_a_full_period_for_one_that_a_fill_holds() {
        let after = Duration::from_secs(60);
        assert_eq!(next_due(&[], after), None);
        let owners = vec![slot("a", 1), slot("b", 1)];
        std::thread::sleep(Duration::from_millis(20));
        owners[1].memo.touch();
        let wait = next_due(&owners, after).expect("two memos wait");
        assert!(wait < after - Duration::from_millis(19) && wait > after - Duration::from_secs(5), "{wait:?}");
        assert_eq!(next_due(&owners, Duration::from_nanos(1)), Some(Duration::from_nanos(1)));
    }

    #[test]
    fn a_memo_added_while_the_idle_thread_sleeps_without_a_due_time_is_released() {
        static OWNERS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
        static ADDED: Condvar = Condvar::new();
        std::thread::spawn(|| release_when_due(&OWNERS, &ADDED, Duration::from_millis(30)));
        std::thread::sleep(Duration::from_millis(60));
        let added = std::time::Instant::now();
        OWNERS.lock().unwrap().push(slot("late", 1));
        ADDED.notify_all();
        while !OWNERS.lock().unwrap().is_empty() {
            assert!(added.elapsed() < Duration::from_secs(20), "never released");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(added.elapsed() >= Duration::from_millis(25), "{:?}", added.elapsed());
    }
}
