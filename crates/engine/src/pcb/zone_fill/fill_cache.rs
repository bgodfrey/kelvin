use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};

use crate::geom::memo::{Digest, Hasher};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

use super::memo::JobResult;

const BUDGET_BYTES: usize = 12 << 20;

#[allow(clippy::too_many_arguments)]
pub(super) fn back_half_key(
    min_thickness: i32,
    max_error: i32,
    iterative_refill: bool,
    copper_thieving: bool,
    fill: &ShapePolySet,
    clearance_holes: &ShapePolySet,
    zone_clearances: &ShapePolySet,
    thermal_spokes: &[ShapeLineChain],
    thermal_pad_holes: &ShapePolySet,
    higher_priority_knockouts: &ShapePolySet,
    smoothed_outline: &ShapePolySet,
    max_extents: &ShapePolySet,
) -> Option<Digest> {
    if copper_thieving {
        return None;
    }
    let vertices: i32 = [fill, clearance_holes, zone_clearances, thermal_pad_holes, higher_priority_knockouts, smoothed_outline, max_extents].iter().map(|poly| poly.total_vertices()).sum();
    if vertices < 3000 {
        return None;
    }
    let mut hasher = Hasher::new(0x5A4E_5EED);
    hasher
        .int(i64::from(min_thickness))
        .int(i64::from(max_error))
        .flag(iterative_refill)
        .flag(copper_thieving)
        .int(thermal_spokes.len() as i64);
    for spoke in thermal_spokes {
        if !hasher.chain(spoke) {
            return None;
        }
    }
    for poly in [fill, clearance_holes, zone_clearances, thermal_pad_holes, higher_priority_knockouts, smoothed_outline, max_extents] {
        if !hasher.poly(poly) {
            return None;
        }
    }
    Some(hasher.finish())
}

pub(super) struct PendingJob<'a> {
    cache: &'a SharedBackHalf,
    key: Digest,
}

impl Drop for PendingJob<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.cache.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).pending.remove(&self.key);
        }
    }
}

pub(super) enum SharedClaim<'a> {
    Cached(Arc<JobResult>),
    Lead(PendingJob<'a>),
}

struct CachedJob {
    key: Digest,
    result: Arc<JobResult>,
    bytes: usize,
    last_used: u64,
}

#[derive(Default)]
struct SharedState {
    entries: Vec<CachedJob>,
    pending: HashMap<Digest, Vec<mpsc::Sender<Arc<JobResult>>>>,
    clock: u64,
}

#[derive(Default)]
pub(super) struct SharedBackHalf {
    state: Mutex<SharedState>,
}

fn job_bytes(result: &JobResult) -> usize {
    result.fill.heap_bytes()
        + result.pre_knockout_fill.as_ref().map_or(0, ShapePolySet::heap_bytes)
        + result.same_net_apron.as_ref().map_or(0, ShapePolySet::heap_bytes)
}

impl SharedBackHalf {
    pub(super) fn claim(&self, key: Digest) -> SharedClaim<'_> {
        let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(index) = state.entries.iter().position(|entry| entry.key == key) {
            state.clock += 1;
            let clock = state.clock;
            let entry = &mut state.entries[index];
            entry.last_used = clock;
            return SharedClaim::Cached(entry.result.clone());
        }
        if let Some(waiters) = state.pending.get_mut(&key) {
            let (tx, rx) = mpsc::channel();
            waiters.push(tx);
            drop(state);
            return SharedClaim::Cached(rx.recv().expect("the shared fill completed"));
        }
        state.pending.insert(key, Vec::new());
        SharedClaim::Lead(PendingJob { cache: self, key })
    }
}

impl PendingJob<'_> {
    pub(super) fn finish(self, result: Arc<JobResult>) {
        let key = self.key;
        let bytes = job_bytes(&result);
        let pending = {
            let mut state = self.cache.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if bytes <= BUDGET_BYTES {
                state.clock += 1;
                let clock = state.clock;
                state.entries.push(CachedJob { key, result: result.clone(), bytes, last_used: clock });
                loop {
                    let total: usize = state.entries.iter().map(|entry| entry.bytes).sum();
                    if total <= BUDGET_BYTES {
                        break;
                    }
                    let oldest = state.entries.iter().enumerate().min_by_key(|(_, entry)| entry.last_used).map(|(index, _)| index);
                    let Some(index) = oldest else { break };
                    state.entries.remove(index);
                }
            }
            state.pending.remove(&key)
        };
        for waiter in pending.into_iter().flatten() {
            let _ = waiter.send(result.clone());
        }
    }
}
