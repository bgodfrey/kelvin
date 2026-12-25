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
    let key = memo.and_then(|memo| memo.poly_key(4, &[source], &[i64::from(amount), i64::from(max_error)]));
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
    let key = memo.and_then(|memo| memo.poly_key(6, &[poly], &[i64::from(amount), i64::from(max_error)]));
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
