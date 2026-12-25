use std::collections::HashMap;

use super::outline::Bounds;

#[derive(Clone)]
pub(crate) struct Cells {
    size: i32,
    held: HashMap<(i32, i32), Vec<u32>>,
}

impl Cells {
    pub(crate) fn new(size: i32) -> Cells {
        Cells { size, held: HashMap::new() }
    }

    fn over(&self, bounds: Bounds) -> impl Iterator<Item = (i32, i32)> + use<> {
        let size = self.size;
        let (x0, x1) = (bounds.low.x.div_euclid(size), bounds.high.x.div_euclid(size));
        (bounds.low.y.div_euclid(size)..=bounds.high.y.div_euclid(size)).flat_map(move |y| (x0..=x1).map(move |x| (x, y)))
    }

    pub(crate) fn put(&mut self, bounds: Bounds, item: u32) {
        for cell in self.over(bounds) {
            let held = self.held.entry(cell).or_default();
            if !held.contains(&item) {
                held.push(item);
            }
        }
    }

    pub(crate) fn take(&mut self, bounds: Bounds, item: u32) {
        for cell in self.over(bounds) {
            if let Some(held) = self.held.get_mut(&cell) {
                held.retain(|&other| other != item);
            }
        }
    }

    pub(crate) fn near(&self, bounds: Bounds) -> impl Iterator<Item = u32> + '_ {
        self.over(bounds).filter_map(|cell| self.held.get(&cell)).flatten().copied()
    }
}
