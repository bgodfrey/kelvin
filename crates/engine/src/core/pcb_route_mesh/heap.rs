const BUCKETS: usize = 33;

pub(super) struct RadixHeap {
    buckets: [Vec<(u32, u32)>; BUCKETS],
    last: u32,
}

impl RadixHeap {
    pub(super) fn new() -> RadixHeap {
        RadixHeap { buckets: std::array::from_fn(|_| Vec::new()), last: 0 }
    }

    pub(super) fn clear(&mut self) {
        self.buckets.iter_mut().for_each(Vec::clear);
        self.last = 0;
    }

    fn slot(&self, key: u32) -> usize {
        (u32::BITS - (key ^ self.last).leading_zeros()) as usize
    }

    pub(super) fn push(&mut self, key: u32, value: u32) {
        let key = key.max(self.last);
        let slot = self.slot(key);
        self.buckets[slot].push((key, value));
    }

    #[inline(always)]
    pub(super) fn pop(&mut self) -> Option<(u32, u32)> {
        if self.buckets[0].is_empty() {
            self.refill()?;
        }
        self.buckets[0].pop()
    }

    #[inline(never)]
    fn refill(&mut self) -> Option<()> {
        let slot = self.buckets.iter().position(|bucket| !bucket.is_empty())?;
        let mut moved = std::mem::take(&mut self.buckets[slot]);
        self.last = moved.iter().map(|&(key, _)| key).min()?;
        for entry in moved.drain(..) {
            let slot = self.slot(entry.0);
            self.buckets[slot].push(entry);
        }
        self.buckets[slot] = moved;
        Some(())
    }
}
