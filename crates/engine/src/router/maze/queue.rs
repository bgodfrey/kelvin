const STEP: u32 = 16;

#[derive(Default)]
pub(super) struct Queue {
    buckets: Vec<Vec<(u32, u32)>>,
    lowest: usize,
    held: usize,
}

impl Queue {
    pub(super) fn push(&mut self, price: u32, reached: u32, state: u32) {
        let bucket = (price / STEP) as usize;
        if bucket >= self.buckets.len() {
            self.buckets.resize_with(bucket + 1, Vec::new);
        }
        self.buckets[bucket].push((reached, state));
        self.lowest = if self.held == 0 { bucket } else { self.lowest.min(bucket) };
        self.held += 1;
    }

    pub(super) fn pop(&mut self) -> Option<(u32, u32)> {
        if self.held == 0 {
            return None;
        }
        while self.buckets[self.lowest].is_empty() {
            self.lowest += 1;
        }
        self.held -= 1;
        self.buckets[self.lowest].pop()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.held == 0
    }

    pub(super) fn clear(&mut self) {
        if self.held > 0 {
            self.buckets[self.lowest..].iter_mut().for_each(Vec::clear);
        }
        self.held = 0;
    }
}
