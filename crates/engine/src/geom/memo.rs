use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

pub type Digest = u128;

pub const DEFAULT_BUDGET_BYTES: usize = 192 << 20;
const MIN_BUDGET_BYTES: usize = 16 << 20;
const KEEP_PASSES: u32 = 3;
const BUDGET_PER_RETAINED_BYTE: usize = 2;
pub const DEFAULT_MIN_VERTICES: i32 = 3000;
const ENTRY_OVERHEAD_BYTES: usize = 96;

struct Entry {
    value: Arc<dyn Any + Send + Sync>,
    bytes: usize,
    nanos: u64,
    last_pass: u32,
}

#[derive(Default)]
struct Store {
    map: HashMap<Digest, Entry>,
    bytes: usize,
    pass: u32,
    put_bytes: usize,
}

impl Store {
    fn evict_to(&mut self, budget: usize) {
        while self.bytes > budget {
            let cheapest = self
                .map
                .iter()
                .min_by(|a, b| (u128::from(a.1.nanos) * b.1.bytes.max(1) as u128).cmp(&(u128::from(b.1.nanos) * a.1.bytes.max(1) as u128)).then_with(|| a.0.cmp(b.0)))
                .map(|(key, _)| *key);
            let Some(cheapest) = cheapest else { break };
            if let Some(entry) = self.map.remove(&cheapest) {
                self.bytes -= entry.bytes;
            }
        }
    }
}

pub struct Memo {
    store: Mutex<Store>,
    budget: AtomicUsize,
    last_used: Mutex<Instant>,
    min_vertices: i32,
    seed: u64,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl Memo {
    pub fn new(budget_bytes: usize, min_vertices: i32) -> Memo {
        let seed = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), budget_bytes as u64 ^ 0x5EED);
        Memo { store: Mutex::new(Store::default()), budget: AtomicUsize::new(budget_bytes), last_used: Mutex::new(Instant::now()), min_vertices, seed, hits: AtomicU64::new(0), misses: AtomicU64::new(0) }
    }

    pub fn hasher(&self, tag: u64) -> Hasher {
        Hasher::new(tag ^ self.seed.rotate_left(29)).seeded(self.seed)
    }

    fn with_store<R>(&self, f: impl FnOnce(&mut Store) -> R) -> R {
        f(&mut self.store.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    pub fn budget(&self) -> usize {
        self.budget.load(Ordering::Relaxed)
    }

    pub fn touch(&self) {
        *self.last_used.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
    }

    pub fn idle_for(&self) -> Duration {
        self.last_used.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).elapsed()
    }

    pub fn put_bytes(&self) -> usize {
        self.with_store(|store| store.put_bytes)
    }

    pub fn end_pass(&self) {
        let budget = self.with_store(|store| {
            let pass = store.pass;
            store.map.retain(|_, entry| pass - entry.last_pass < KEEP_PASSES);
            store.bytes = store.map.values().map(|entry| entry.bytes).sum();
            store.pass += 1;
            (store.bytes * BUDGET_PER_RETAINED_BYTE).clamp(MIN_BUDGET_BYTES, DEFAULT_BUDGET_BYTES)
        });
        self.budget.store(budget, Ordering::Relaxed);
        self.with_store(|store| store.evict_to(budget));
        self.touch();
    }

    pub fn end_partial_pass(&self) {
        let budget = self.budget();
        self.with_store(|store| store.evict_to(budget));
        self.touch();
    }

    pub fn stats(&self) -> (u64, u64) {
        (self.hits.load(Ordering::Relaxed), self.misses.load(Ordering::Relaxed))
    }

    pub fn size(&self) -> (usize, usize) {
        self.with_store(|store| (store.map.len(), store.bytes))
    }

    pub fn get<T: Any + Send + Sync>(&self, key: Digest) -> Option<Arc<T>> {
        let found = self
            .with_store(|store| {
                let pass = store.pass;
                store.map.get_mut(&key).map(|entry| {
                    entry.last_pass = pass;
                    entry.value.clone()
                })
            })
            .and_then(|value| value.downcast::<T>().ok());
        if found.is_some() {
            self.hits.fetch_add(1, Ordering::Relaxed);
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
        }
        found
    }

    pub fn put<T: Any + Send + Sync>(&self, key: Digest, value: T, heap_bytes: usize, cost: Duration) {
        self.put_arc(key, Arc::new(value), heap_bytes, cost);
    }

    pub fn put_arc<T: Any + Send + Sync>(&self, key: Digest, value: Arc<T>, heap_bytes: usize, cost: Duration) {
        let bytes = heap_bytes + ENTRY_OVERHEAD_BYTES + std::mem::size_of::<T>();
        let budget = self.budget();
        if bytes > budget {
            return;
        }
        self.with_store(|store| {
            if store.map.contains_key(&key) {
                return;
            }
            store.bytes += bytes;
            store.put_bytes += bytes;
            let last_pass = store.pass;
            store.map.insert(key, Entry { value, bytes, nanos: cost.as_nanos() as u64, last_pass });
            store.evict_to(budget);
        });
    }

    pub fn worth_keeping(&self, vertices: i32) -> bool {
        vertices >= self.min_vertices
    }

    pub fn poly_key(&self, tag: u64, parts: &[&ShapePolySet], scalars: &[i64]) -> Option<Digest> {
        let vertices: i32 = parts.iter().map(|part| part.total_vertices()).sum();
        if !self.worth_keeping(vertices) {
            return None;
        }
        let mut hasher = self.hasher(tag);
        for &scalar in scalars {
            hasher.int(scalar);
        }
        for part in parts {
            if !hasher.poly(part) {
                return None;
            }
        }
        Some(hasher.finish())
    }
}

pub struct Hasher {
    a: u64,
    b: u64,
}

fn mix(value: u64, constant: u64) -> u64 {
    let product = u128::from(value) * u128::from(constant);
    (product as u64) ^ ((product >> 64) as u64)
}

impl Hasher {
    pub fn new(tag: u64) -> Hasher {
        Hasher { a: mix(tag ^ 0x9E37_79B9_7F4A_7C15, 0xA076_1D64_78BD_642F), b: mix(tag ^ 0x5851_F42D_4C95_7F2D, 0xE703_7ED1_A0B4_28DB) }
    }

    fn seeded(mut self, seed: u64) -> Hasher {
        self.word(seed);
        self
    }

    pub fn word(&mut self, word: u64) -> &mut Hasher {
        self.a = mix(self.a ^ word, 0xA076_1D64_78BD_642F) ^ self.b.rotate_left(17);
        self.b = mix(self.b ^ word.rotate_left(32), 0xE703_7ED1_A0B4_28DB).wrapping_add(self.a);
        self
    }

    pub fn int(&mut self, value: i64) -> &mut Hasher {
        self.word(value as u64)
    }

    pub fn flag(&mut self, value: bool) -> &mut Hasher {
        self.word(u64::from(value))
    }

    pub fn poly(&mut self, poly: &ShapePolySet) -> bool {
        self.word(poly.outline_count() as u64);
        for polygon in poly.cpolygons() {
            self.word(polygon.len() as u64);
            for chain in polygon {
                if !self.chain(chain) {
                    return false;
                }
            }
        }
        true
    }

    pub fn chain(&mut self, chain: &ShapeLineChain) -> bool {
        if chain.arc_count() > 0 {
            return false;
        }
        let points = chain.cpoints();
        self.word(points.len() as u64).flag(chain.is_closed()).int(i64::from(chain.width()));
        for point in points {
            self.word(u64::from(point.x as u32) | (u64::from(point.y as u32) << 32));
        }
        true
    }

    pub fn finish(&self) -> Digest {
        let a = mix(self.a ^ 0x1234_5678_9ABC_DEF1, 0xA076_1D64_78BD_642F);
        let b = mix(self.b ^ self.a, 0xE703_7ED1_A0B4_28DB);
        u128::from(a) | (u128::from(b) << 64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::shape_arc::ShapeArc;
    use crate::geom::V2;

    fn square(size: i32, vertices_per_side: i32) -> ShapePolySet {
        let mut chain = ShapeLineChain::new();
        let step = size / vertices_per_side;
        for i in 0..vertices_per_side {
            chain.append(V2::new(i * step, 0), false);
        }
        for i in 0..vertices_per_side {
            chain.append(V2::new(size, i * step), false);
        }
        for i in 0..vertices_per_side {
            chain.append(V2::new(size - i * step, size), false);
        }
        for i in 0..vertices_per_side {
            chain.append(V2::new(0, size - i * step), false);
        }
        chain.set_closed(true);
        let mut set = ShapePolySet::new();
        set.add_outline(&chain);
        set
    }

    #[test]
    fn a_set_with_an_arc_is_never_keyed() {
        let memo = Memo::new(DEFAULT_BUDGET_BYTES, 1);
        let plain = square(100_000, 4);
        assert!(memo.poly_key(1, &[&plain], &[]).is_some());
        let mut chain = ShapeLineChain::new();
        chain.append_arc(&ShapeArc::new(V2::new(0, 0), V2::new(50_000, 50_000), V2::new(100_000, 0), 0));
        chain.append(V2::new(50_000, -50_000), false);
        chain.set_closed(true);
        assert!(chain.arc_count() > 0);
        let mut with_arc = ShapePolySet::new();
        with_arc.add_outline(&chain);
        assert!(memo.poly_key(1, &[&plain, &with_arc], &[]).is_none());
    }

    #[test]
    fn the_key_follows_every_vertex_the_tag_the_scalars_and_the_memo() {
        let memo = Memo::new(DEFAULT_BUDGET_BYTES, 1);
        let base = square(100_000, 4);
        let key = memo.poly_key(1, &[&base], &[7]).expect("keyed");
        assert_eq!(key, memo.poly_key(1, &[&base], &[7]).expect("keyed"));
        assert_ne!(key, memo.poly_key(2, &[&base], &[7]).expect("keyed"));
        assert_ne!(key, memo.poly_key(1, &[&base], &[8]).expect("keyed"));
        assert_ne!(key, memo.poly_key(1, &[&square(100_001, 4)], &[7]).expect("keyed"));
        assert_ne!(key, Memo::new(DEFAULT_BUDGET_BYTES, 1).poly_key(1, &[&base], &[7]).expect("keyed"));
    }

}
