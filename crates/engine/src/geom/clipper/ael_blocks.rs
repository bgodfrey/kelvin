const BLK_CAP: usize = 64;
#[cfg(any(test, feature = "kernel-oracle"))]
const LOWERED_BLK_CAP: usize = 4;

#[inline]
fn block_cap() -> usize {
    #[cfg(any(test, feature = "kernel-oracle"))]
    if super::horz_index::thresholds_are_lowered() {
        return LOWERED_BLK_CAP;
    }
    BLK_CAP
}

#[cfg(any(test, feature = "kernel-oracle"))]
thread_local! {
    static SPLITS_ON_THIS_THREAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "kernel-oracle"))]
pub fn take_ael_block_splits_on_this_thread() -> u64 {
    SPLITS_ON_THIS_THREAD.with(|cell| cell.replace(0))
}

#[derive(Clone, Copy)]
struct AelBlock {
    edges: [u32; BLK_CAP],
    len: u8,
    order_key: u32,
}

impl Default for AelBlock {
    fn default() -> Self {
        AelBlock { edges: [0; BLK_CAP], len: 0, order_key: 0 }
    }
}

#[derive(Default)]
pub(super) struct AelBlocks {
    blocks: Vec<AelBlock>,
    free_blocks: Vec<u32>,
    block_order: Vec<u32>,
    edge_loc: Vec<(u32, u8)>,
}

impl AelBlocks {
    pub(super) fn clear(&mut self) {
        self.blocks.clear();
        self.free_blocks.clear();
        self.block_order.clear();
        self.edge_loc.clear();
    }

    #[inline]
    fn ensure_loc(&mut self, e: u32) {
        let idx = e as usize;
        if idx >= self.edge_loc.len() {
            self.edge_loc.resize(idx + 1, (u32::MAX, 0));
        }
    }

    fn alloc_block(&mut self) -> u32 {
        if let Some(id) = self.free_blocks.pop() {
            self.blocks[id as usize].len = 0;
            id
        } else {
            let id = self.blocks.len() as u32;
            self.blocks.push(AelBlock::default());
            id
        }
    }

    fn renumber_keys(&mut self) {
        let n = self.block_order.len();
        let step = (1u32 << 25) / (n as u32 + 1).max(1);
        for (i, &bid) in self.block_order.iter().enumerate() {
            self.blocks[bid as usize].order_key = (i as u32 + 1) * step;
        }
    }

    fn split_block(&mut self, order_idx: usize) {
        let bid = self.block_order[order_idx];
        let new_bid = self.alloc_block();
        let len = self.blocks[bid as usize].len as usize;
        let half = block_cap() / 2;
        let move_cnt = len - half;
        #[cfg(any(test, feature = "kernel-oracle"))]
        SPLITS_ON_THIS_THREAD.with(|cell| cell.set(cell.get() + 1));
        for i in 0..move_cnt {
            let edge = self.blocks[bid as usize].edges[half + i];
            self.blocks[new_bid as usize].edges[i] = edge;
            self.edge_loc[edge as usize] = (new_bid, i as u8);
        }
        self.blocks[bid as usize].len = half as u8;
        self.blocks[new_bid as usize].len = move_cnt as u8;
        let lo_key = self.blocks[bid as usize].order_key;
        let hi_key = if order_idx + 1 < self.block_order.len() {
            self.blocks[self.block_order[order_idx + 1] as usize].order_key
        } else {
            1u32 << 25
        };
        self.block_order.insert(order_idx + 1, new_bid);
        if hi_key - lo_key >= 2 {
            self.blocks[new_bid as usize].order_key = lo_key + (hi_key - lo_key) / 2;
        } else {
            self.renumber_keys();
        }
    }

    fn find_order_idx(&self, bid: u32) -> usize {
        let key = self.blocks[bid as usize].order_key;
        let mut lo = 0usize;
        let mut hi = self.block_order.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let mk = self.blocks[self.block_order[mid] as usize].order_key;
            if mk < key { lo = mid + 1; } else { hi = mid; }
        }
        lo
    }

    pub(super) fn insert_pair_front(&mut self, e1: u32, e2: u32) {
        self.ensure_loc(e1);
        self.ensure_loc(e2);
        if self.block_order.is_empty() {
            let bid = self.alloc_block();
            let blk = &mut self.blocks[bid as usize];
            blk.edges[0] = e1;
            blk.edges[1] = e2;
            blk.len = 2;
            blk.order_key = 1u32 << 24;
            self.block_order.push(bid);
            self.edge_loc[e1 as usize] = (bid, 0);
            self.edge_loc[e2 as usize] = (bid, 1);
            return;
        }
        let bid = self.block_order[0];
        if self.blocks[bid as usize].len as usize + 2 > block_cap() {
            self.split_block(0);
        }
        let bid = self.block_order[0];
        let blk = &mut self.blocks[bid as usize];
        let len = blk.len as usize;
        blk.edges.copy_within(0..len, 2);
        blk.edges[0] = e1;
        blk.edges[1] = e2;
        blk.len = (len + 2) as u8;
        for p in 0..len + 2 {
            self.edge_loc[blk.edges[p] as usize] = (bid, p as u8);
        }
    }

    pub(super) fn insert_pair_after(&mut self, prev_e: u32, e1: u32, e2: u32) {
        self.ensure_loc(e1);
        self.ensure_loc(e2);
        let (mut bid, mut pos) = self.edge_loc[prev_e as usize];
        if self.blocks[bid as usize].len as usize + 2 > block_cap() {
            let oi = self.find_order_idx(bid);
            self.split_block(oi);
            let loc = self.edge_loc[prev_e as usize];
            bid = loc.0;
            pos = loc.1;
        }
        let ip = pos as usize + 1;
        let blk = &mut self.blocks[bid as usize];
        let len = blk.len as usize;
        blk.edges.copy_within(ip..len, ip + 2);
        blk.edges[ip] = e1;
        blk.edges[ip + 1] = e2;
        blk.len = (len + 2) as u8;
        for p in ip..len + 2 {
            self.edge_loc[blk.edges[p] as usize] = (bid, p as u8);
        }
    }

    pub(super) fn insert_front(&mut self, e: u32) {
        self.ensure_loc(e);
        if self.block_order.is_empty() {
            let bid = self.alloc_block();
            self.blocks[bid as usize].edges[0] = e;
            self.blocks[bid as usize].len = 1;
            self.blocks[bid as usize].order_key = 1u32 << 24;
            self.block_order.push(bid);
            self.edge_loc[e as usize] = (bid, 0);
            return;
        }
        let bid = self.block_order[0];
        if self.blocks[bid as usize].len as usize == block_cap() {
            self.split_block(0);
        }
        let bid = self.block_order[0];
        let blk = &mut self.blocks[bid as usize];
        let len = blk.len as usize;
        blk.edges.copy_within(0..len, 1);
        blk.edges[0] = e;
        blk.len = (len + 1) as u8;
        for p in 0..=len {
            let edge = blk.edges[p];
            self.edge_loc[edge as usize] = (bid, p as u8);
        }
    }

    pub(super) fn insert_after(&mut self, prev_e: u32, e: u32) {
        self.ensure_loc(e);
        let (mut bid, mut pos) = self.edge_loc[prev_e as usize];
        if self.blocks[bid as usize].len as usize == block_cap() {
            let oi = self.find_order_idx(bid);
            self.split_block(oi);
            let loc = self.edge_loc[prev_e as usize];
            bid = loc.0;
            pos = loc.1;
        }
        let insert_pos = pos as usize + 1;
        let blk = &mut self.blocks[bid as usize];
        let len = blk.len as usize;
        blk.edges.copy_within(insert_pos..len, insert_pos + 1);
        blk.edges[insert_pos] = e;
        blk.len = (len + 1) as u8;
        for p in insert_pos..=len {
            let edge = blk.edges[p];
            self.edge_loc[edge as usize] = (bid, p as u8);
        }
    }

    pub(super) fn remove(&mut self, e: u32) {
        let (bid, pos) = self.edge_loc[e as usize];
        self.edge_loc[e as usize] = (u32::MAX, 0);
        let blk = &mut self.blocks[bid as usize];
        let len = blk.len as usize;
        let p = pos as usize;
        blk.edges.copy_within(p + 1..len, p);
        let new_len = len - 1;
        blk.len = new_len as u8;
        if new_len == 0 {
            let oi = self.find_order_idx(bid);
            self.block_order.remove(oi);
            self.free_blocks.push(bid);
        } else {
            for i in p..new_len {
                let edge = blk.edges[i];
                self.edge_loc[edge as usize] = (bid, i as u8);
            }
        }
    }

    #[inline]
    pub(super) fn swap(&mut self, e1: u32, e2: u32) {
        let (b1, p1) = self.edge_loc[e1 as usize];
        let (b2, p2) = self.edge_loc[e2 as usize];
        self.blocks[b1 as usize].edges[p1 as usize] = e2;
        self.blocks[b2 as usize].edges[p2 as usize] = e1;
        self.edge_loc[e1 as usize] = (b2, p2);
        self.edge_loc[e2 as usize] = (b1, p1);
    }
    #[inline]
    pub(super) fn order_key(&self, e: u32) -> u32 {
        let (bid, pos) = self.edge_loc[e as usize];
        (self.blocks[bid as usize].order_key << 6) | u32::from(pos)
    }

    #[inline]
    pub(super) fn rank(&self, e: u32) -> usize {
        let (bid, pos) = self.edge_loc[e as usize];
        let mut r = 0usize;
        for &b in &self.block_order {
            if b == bid {
                return r + pos as usize;
            }
            r += self.blocks[b as usize].len as usize;
        }
        unreachable!("active edge must be in block_order")
    }

    #[inline]
    pub(super) fn find_last_lt(&self, target_x: i64, mut edge_x: impl FnMut(u32) -> i64) -> Option<u32> {
        let nb = self.block_order.len();
        if nb == 0 {
            return None;
        }
        let mut lo = 0usize;
        let mut hi = nb;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let bid = self.block_order[mid];
            let first_e = self.blocks[bid as usize].edges[0];
            if edge_x(first_e) < target_x {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return None;
        }
        let bid = self.block_order[lo - 1];
        let blk = &self.blocks[bid as usize];
        let len = blk.len as usize;
        let mut blo = 1usize;
        let mut bhi = len;
        while blo < bhi {
            let bmid = blo + (bhi - blo) / 2;
            if edge_x(blk.edges[bmid]) < target_x {
                blo = bmid + 1;
            } else {
                bhi = bmid;
            }
        }
        Some(blk.edges[blo - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::clipper::lower_stripe_thresholds_on_this_thread;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % bound.max(1) as u64) as usize
        }
    }

    fn check(blocks: &AelBlocks, model: &[u32], rng: &mut Rng) {
        let keys: Vec<u32> = model.iter().map(|&e| blocks.order_key(e)).collect();
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "order keys do not follow the list");
        if model.is_empty() {
            assert_eq!(blocks.find_last_lt(0, |_| 0), None);
            return;
        }
        let at = rng.below(model.len());
        assert_eq!(blocks.rank(model[at]), at);
        let position: std::collections::HashMap<u32, i64> = model.iter().enumerate().map(|(i, &e)| (e, (i / 3) as i64)).collect();
        let target = rng.below(model.len() / 3 + 3) as i64 - 1;
        let expected = model.iter().rev().find(|&&e| position[&e] < target).copied();
        assert_eq!(blocks.find_last_lt(target, |e| position[&e]), expected);
    }

    fn follow_a_vec(lowered: bool, steps: usize, grow: usize) -> u64 {
        lower_stripe_thresholds_on_this_thread(lowered);
        take_ael_block_splits_on_this_thread();
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        let (mut blocks, mut model, mut next) = (AelBlocks::default(), Vec::<u32>::new(), 0u32);
        for step in 0..steps {
            let op = if (step / grow) % 2 == 0 { rng.below(8) } else { 4 + rng.below(4) };
            match op {
                0 | 4 if !model.is_empty() => {
                    let at = rng.below(model.len());
                    blocks.insert_after(model[at], next);
                    model.insert(at + 1, next);
                    next += 1;
                }
                1 if !model.is_empty() => {
                    let at = rng.below(model.len());
                    blocks.insert_pair_after(model[at], next, next + 1);
                    model.splice(at + 1..at + 1, [next, next + 1]);
                    next += 2;
                }
                2 => {
                    blocks.insert_front(next);
                    model.insert(0, next);
                    next += 1;
                }
                3 => {
                    blocks.insert_pair_front(next, next + 1);
                    model.splice(0..0, [next, next + 1]);
                    next += 2;
                }
                5 | 6 if !model.is_empty() => {
                    let at = rng.below(model.len());
                    blocks.remove(model.remove(at));
                }
                7 if model.len() > 1 => {
                    let (a, b) = (rng.below(model.len()), rng.below(model.len()));
                    if a != b {
                        blocks.swap(model[a], model[b]);
                        model.swap(a, b);
                    }
                }
                _ => {}
            }
            check(&blocks, &model, &mut rng);
        }
        lower_stripe_thresholds_on_this_thread(false);
        take_ael_block_splits_on_this_thread()
    }

    #[test]
    fn the_block_list_follows_a_vec_with_blocks_of_four() {
        assert!(follow_a_vec(true, 5_000, 500) > 125);
    }

}
