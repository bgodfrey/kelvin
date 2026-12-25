// Port of Microsoft STL stl/inc/xhash at commit e1ed302683e5e822f663fbb0f44cee7e9ddc6af0 (std::unordered_map with
// unique keys: operator[], clear, the rehash on growth, and iteration) and stl/inc/type_traits (FNV-1a).
// Microsoft STL is licensed under Apache-2.0 WITH LLVM-exception.
// KiCad's reference build uses MSVC, so the iteration order of an unordered_map must follow MSVC's hash table.

const MIN_BUCKETS: usize = 8;
const HEAD: usize = 0;

const FNV_OFFSET_BASIS: u64 = 14695981039346656037;
const FNV_PRIME: u64 = 1099511628211;

pub fn fnv1a_append_bytes(mut value: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        value ^= u64::from(byte);
        value = value.wrapping_mul(FNV_PRIME);
    }
    value
}

pub fn hash_int(value: i32) -> u64 {
    fnv1a_append_bytes(FNV_OFFSET_BASIS, &value.to_le_bytes())
}

pub fn hash_wstring(text: &str) -> u64 {
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    fnv1a_append_bytes(FNV_OFFSET_BASIS, &bytes)
}

pub struct StlUnorderedMap<K, V> {
    hasher: fn(&K) -> u64,
    entries: Vec<(K, V, u64)>,
    next: Vec<usize>,
    prev: Vec<usize>,
    buckets: Vec<(usize, usize)>,
}

impl<K: PartialEq, V> StlUnorderedMap<K, V> {
    pub fn new(hasher: fn(&K) -> u64) -> StlUnorderedMap<K, V> {
        StlUnorderedMap { hasher, entries: Vec::new(), next: vec![HEAD], prev: vec![HEAD], buckets: vec![(HEAD, HEAD); MIN_BUCKETS] }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.next = vec![HEAD];
        self.prev = vec![HEAD];
        self.buckets.fill((HEAD, HEAD));
    }

    fn key(&self, node: usize) -> &K {
        &self.entries[node - 1].0
    }

    fn bucket(&self, hash: u64) -> usize {
        (hash & (self.buckets.len() as u64 - 1)) as usize
    }

    fn find_last(&self, key: &K, hash: u64) -> (usize, Option<usize>) {
        let (lo, hi) = self.buckets[self.bucket(hash)];
        if hi == HEAD {
            return (HEAD, None);
        }
        let mut node = hi;
        loop {
            if self.key(node) == key {
                return (self.next[node], Some(node));
            }
            if node == lo {
                return (node, None);
            }
            node = self.prev[node];
        }
    }

    fn unlink(&mut self, node: usize) {
        let (before, after) = (self.prev[node], self.next[node]);
        self.next[before] = after;
        self.prev[after] = before;
    }

    fn link_before(&mut self, node: usize, before: usize) {
        let after = self.prev[before];
        self.prev[node] = after;
        self.next[node] = before;
        self.next[after] = node;
        self.prev[before] = node;
    }

    fn insert_new_node_before(&mut self, hash: u64, before: usize, node: usize) {
        let after = self.prev[before];
        self.link_before(node, before);
        let bucket = self.bucket(hash);
        let (lo, hi) = self.buckets[bucket];
        if lo == HEAD {
            self.buckets[bucket] = (node, node);
        } else if lo == before {
            self.buckets[bucket].0 = node;
        } else if hi == after {
            self.buckets[bucket].1 = node;
        }
    }

    fn desired_grow_bucket_count(&self, size: usize) -> usize {
        let old = self.buckets.len();
        let required = MIN_BUCKETS.max(size);
        if old >= required {
            old
        } else if old < 512 && old * 8 >= required {
            old * 8
        } else {
            required
        }
    }

    fn forced_rehash(&mut self, buckets: usize) {
        self.buckets = vec![(HEAD, HEAD); buckets.next_power_of_two()];
        let mut node = self.next[HEAD];
        while node != HEAD {
            let next = self.next[node];
            let bucket = self.bucket(self.entries[node - 1].2);
            let (lo, _) = self.buckets[bucket];
            if lo == HEAD {
                self.buckets[bucket] = (node, node);
            } else {
                self.unlink(node);
                self.link_before(node, lo);
                self.buckets[bucket].0 = node;
            }
            node = next;
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.find_last(key, (self.hasher)(key)).1.map(|node| &self.entries[node - 1].1)
    }

    pub fn entry(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V {
        let hash = (self.hasher)(&key);
        let (mut before, found) = self.find_last(&key, hash);
        if let Some(node) = found {
            return &mut self.entries[node - 1].1;
        }
        let size = self.entries.len() + 1;
        if size > self.buckets.len() {
            self.forced_rehash(self.desired_grow_bucket_count(size));
            before = self.find_last(&key, hash).0;
        }
        self.entries.push((key, make(), hash));
        self.next.push(HEAD);
        self.prev.push(HEAD);
        let node = self.entries.len();
        self.insert_new_node_before(hash, before, node);
        &mut self.entries[node - 1].1
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let mut node = self.next[HEAD];
        std::iter::from_fn(move || {
            if node == HEAD {
                return None;
            }
            let (key, value, _) = &self.entries[node - 1];
            node = self.next[node];
            Some((key, value))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(key: &u64) -> u64 {
        *key
    }

    fn order(map: &StlUnorderedMap<u64, ()>) -> Vec<u64> {
        map.iter().map(|(&key, _)| key).collect()
    }

        #[test]
    fn stl_unordered_map() {
        let cases: &[(&str, fn())] = &[
            ("a_new_key_goes_to_the_front_of_its_bucket", || {
        let mut map = StlUnorderedMap::new(identity);
        for key in [1, 9, 2, 17, 10] {
            map.entry(key, || ());
        }
        assert_eq!(order(&map), [17, 9, 1, 10, 2]);
    }),
            ("the_ninth_key_rehashes_to_64_buckets", || {
        let mut map = StlUnorderedMap::new(identity);
        for key in [0, 64, 1, 65, 2, 3, 4, 5, 6] {
            map.entry(key, || ());
        }
        assert_eq!(map.buckets.len(), 64);
        assert_eq!(order(&map), [0, 64, 1, 65, 2, 3, 4, 5, 6]);
    }),
        ];
        crate::test_ref::run_cases(cases);
    }

    #[test]
    fn the_hashes_are_fnv1a_over_the_bytes() {
        assert_eq!(fnv1a_append_bytes(FNV_OFFSET_BASIS, b"a"), 0xaf63dc4c8601ec8c);
        assert_eq!(hash_wstring("a"), 0x089be207b544f1e4);
        assert_eq!(hash_int(5), 0x2d401a55eec16520);
    }
}
