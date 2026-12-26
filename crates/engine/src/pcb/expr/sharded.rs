use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use rustc_hash::{FxHashMap as HashMap, FxHasher};

const SHARDS: usize = 64;

pub struct ShardedMap<K, V> {
    shards: Box<[Mutex<HashMap<K, V>>]>,
}

pub type OnceMap<K, V> = ShardedMap<K, Arc<OnceLock<V>>>;

impl<K, V> Default for ShardedMap<K, V> {
    fn default() -> ShardedMap<K, V> {
        ShardedMap { shards: (0..SHARDS).map(|_| Mutex::default()).collect() }
    }
}

impl<K: Hash + Eq, V: Clone> ShardedMap<K, V> {
    fn shard(&self, key: &K) -> MutexGuard<'_, HashMap<K, V>> {
        let mut hasher = FxHasher::default();
        key.hash(&mut hasher);
        self.shards[hasher.finish() as usize % SHARDS].lock().expect("the lock is not poisoned")
    }

    pub fn get(&self, key: &K) -> Option<V> {
        self.shard(key).get(key).cloned()
    }

    pub fn insert(&self, key: K, value: V) {
        self.shard(&key).insert(key, value);
    }

    pub fn retain(&self, keep: impl Fn(&K) -> bool) {
        for shard in &self.shards {
            shard.lock().expect("the lock is not poisoned").retain(|key, _| keep(key));
        }
    }

    pub fn clear(&self) {
        for shard in &self.shards {
            shard.lock().expect("the lock is not poisoned").clear();
        }
    }
}

impl<K: Hash + Eq, V: Clone> OnceMap<K, V> {
    pub fn get_or_init(&self, key: K, init: impl FnOnce() -> V) -> V {
        let cell = self.shard(&key).entry(key).or_default().clone();
        cell.get_or_init(init).clone()
    }
}
