use std::collections::BTreeMap;
use std::ops::{Index, Range};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use rayon::prelude::*;

const COMPARED: usize = 512;

#[derive(Clone)]
pub(crate) struct Pool<T> {
    pub(crate) items: Arc<Vec<T>>,
    pub(crate) dirty: Vec<Range<u32>>,
    pub(crate) live: usize,
    pub(super) free: BTreeMap<u32, Vec<u32>>,
    pub(super) base: Option<(Arc<Vec<T>>, Vec<Range<u32>>)>,
}

impl<T> Default for Pool<T> {
    fn default() -> Pool<T> {
        Pool { items: Arc::default(), dirty: Vec::new(), live: 0, free: BTreeMap::new(), base: None }
    }
}

impl<T> Index<u32> for Pool<T> {
    type Output = T;
    fn index(&self, id: u32) -> &T {
        &self.items[id as usize]
    }
}

fn wide(range: &Range<u32>) -> Range<usize> {
    range.start as usize..range.end as usize
}

impl<T: Clone> Pool<T> {
    pub(crate) fn slice(&self, range: &Range<u32>) -> &[T] {
        &self.items[wide(range)]
    }

    pub(crate) fn slice_mut(&mut self, range: &Range<u32>) -> &mut [T] {
        &mut Arc::make_mut(&mut self.items)[wide(range)]
    }

    pub(crate) fn whole(&self) -> Range<u32> {
        0..self.items.len() as u32
    }
}

impl<T: Pod + Zeroable> Pool<T> {
    pub(super) fn alloc(&mut self, items: &[T]) -> Range<u32> {
        if items.is_empty() {
            return 0..0;
        }
        let n = items.len() as u32;
        let start = match self.free.range_mut(n..).next() {
            Some((&len, starts)) => {
                let start = starts.pop().expect("a listed length has a free range");
                if starts.is_empty() {
                    self.free.remove(&len);
                }
                if len > n {
                    self.free.entry(len - n).or_default().push(start + n);
                }
                start
            }
            None => {
                let start = self.items.len() as u32;
                let len = self.items.len() + items.len();
                let grown = Arc::make_mut(&mut self.items);
                reserve_slowly(grown, items.len());
                grown.resize(len, T::zeroed());
                start
            }
        };
        let range = start..start + n;
        self.slice_mut(&range).copy_from_slice(items);
        self.mark(range.clone());
        self.live += items.len();
        range
    }

    pub(super) fn release(&mut self, range: Range<u32>) {
        if range.is_empty() {
            return;
        }
        self.live -= range.len();
        self.slice_mut(&range).fill(T::zeroed());
        self.mark(range.clone());
        self.free.entry(range.end - range.start).or_default().push(range.start);
    }

    pub(super) fn rewrite(&mut self, range: Range<u32>, items: &[T]) -> Range<u32> {
        if range.len() == items.len() {
            if bytemuck::cast_slice::<T, u8>(self.slice(&range)) == bytemuck::cast_slice::<T, u8>(items) {
                return range;
            }
            self.slice_mut(&range).copy_from_slice(items);
            self.mark(range.clone());
            return range;
        }
        self.release(range);
        self.alloc(items)
    }

    pub(super) fn append_marked(&mut self, count: usize) {
        if count > 0 {
            let end = self.items.len() as u32;
            self.mark(end - count as u32..end);
            self.live += count;
        }
    }

    pub(super) fn write(&mut self, index: u32, item: T) {
        Arc::make_mut(&mut self.items)[index as usize] = item;
        self.mark(index..index + 1);
    }

    pub(super) fn mark(&mut self, range: Range<u32>) {
        self.base = None;
        match self.dirty.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => self.dirty.push(range),
        }
    }

    pub(super) fn share_with(&mut self, base: &Pool<T>)
    where
        T: Sync,
    {
        let (len, shown) = (self.items.len(), base.items.len());
        if len < shown {
            return;
        }
        let mut ranges = if Arc::ptr_eq(&self.items, &base.items) { Vec::new() } else { differing(&self.items[..shown], &base.items) };
        if len > shown {
            ranges.push(shown as u32..len as u32);
        } else if ranges.is_empty() {
            self.items = base.items.clone();
        }
        self.base = Some((base.items.clone(), ranges));
    }

    pub(super) fn inherit(&mut self, uploaded: &mut Pool<T>) -> bool {
        let Some((_, ranges)) = self.base.take().filter(|(base, _)| Arc::ptr_eq(base, &uploaded.items)) else {
            self.dirty = vec![self.whole()];
            return false;
        };
        self.dirty = ranges;
        self.dirty.extend(uploaded.dirty.iter().cloned());
        if Arc::ptr_eq(&self.items, &uploaded.items) {
            uploaded.items = Arc::default();
        }
        true
    }

    pub(crate) fn unshared(&self) -> u64 {
        match &self.base {
            Some((_, ranges)) => ranges.iter().map(|r| u64::from(r.end.saturating_sub(r.start))).sum(),
            None => self.items.len() as u64,
        }
    }

    pub(crate) fn take_dirty(&mut self) -> Vec<Range<u32>> {
        merge_dirty(std::mem::take(&mut self.dirty))
    }
}

pub(super) fn reserve_slowly<T>(items: &mut Vec<T>, extra: usize) {
    if items.len() + extra > items.capacity() {
        items.reserve_exact(extra.max(items.len() / 8));
    }
}

fn differing<T: Pod + Sync>(a: &[T], b: &[T]) -> Vec<Range<u32>> {
    let compared = |(k, (x, y)): (usize, (&[T], &[T]))| (bytemuck::cast_slice::<T, u8>(x) != bytemuck::cast_slice::<T, u8>(y)).then(|| (k * COMPARED) as u32..(k * COMPARED + x.len()) as u32);
    let ranges: Vec<Range<u32>> = a.par_chunks(COMPARED).zip(b.par_chunks(COMPARED)).enumerate().filter_map(compared).collect();
    merge_dirty(ranges)
}

pub(super) fn merge_dirty(mut dirty: Vec<Range<u32>>) -> Vec<Range<u32>> {
    dirty.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<u32>> = Vec::with_capacity(dirty.len());
    for r in dirty {
        match merged.last_mut() {
            Some(last) if r.start <= last.end + 64 => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}
