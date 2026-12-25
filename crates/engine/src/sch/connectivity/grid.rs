use std::collections::HashMap;

use crate::geom::V2;

const CELL: i64 = 254_000;
const MAX_CELLS: i64 = 4096;

pub struct SegmentGrid {
    cells: HashMap<(i64, i64), Vec<u32>>,
    long: Vec<u32>,
}

impl SegmentGrid {
    pub fn new(segments: impl IntoIterator<Item = (V2, V2, i32)>) -> SegmentGrid {
        let mut cells: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        let mut long = Vec::new();
        for (index, (a, b, margin)) in (0..).zip(segments) {
            let margin = i64::from(margin);
            let (x0, x1) = ((i64::from(a.x.min(b.x)) - margin).div_euclid(CELL), (i64::from(a.x.max(b.x)) + margin).div_euclid(CELL));
            let (y0, y1) = ((i64::from(a.y.min(b.y)) - margin).div_euclid(CELL), (i64::from(a.y.max(b.y)) + margin).div_euclid(CELL));
            if (x1 - x0 + 1) * (y1 - y0 + 1) > MAX_CELLS {
                long.push(index);
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    cells.entry((x, y)).or_default().push(index);
                }
            }
        }
        SegmentGrid { cells, long }
    }

    pub fn near(&self, point: V2) -> impl Iterator<Item = u32> + '_ {
        let cell = self.cells.get(&(i64::from(point.x).div_euclid(CELL), i64::from(point.y).div_euclid(CELL))).map_or(&[][..], Vec::as_slice);
        Merge { a: cell, b: &self.long }
    }

    pub fn near_of<'a, T>(&'a self, segments: &'a [T], point: V2) -> impl Iterator<Item = &'a T> {
        self.near(point).filter_map(|index| segments.get(index as usize))
    }
}

struct Merge<'a> {
    a: &'a [u32],
    b: &'a [u32],
}

impl Iterator for Merge<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        let from_a = match (self.a.first(), self.b.first()) {
            (Some(a), Some(b)) => a < b,
            (first, _) => first.is_some(),
        };
        let list = if from_a { &mut self.a } else { &mut self.b };
        list.split_off_first().copied()
    }
}
