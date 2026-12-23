use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use rquickjs::allocator::{Allocator, RustAllocator};

#[derive(Debug)]
pub(crate) struct Heap {
    used: AtomicUsize,
    limit: usize,
    exhausted: AtomicBool,
}

impl Heap {
    pub(crate) fn new(limit: usize) -> Arc<Heap> {
        Arc::new(Heap { used: AtomicUsize::new(0), limit, exhausted: AtomicBool::new(false) })
    }

    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    pub(crate) fn exhausted(&self) -> bool {
        self.exhausted.load(Ordering::Relaxed)
    }

    fn reserve(&self, bytes: usize) -> bool {
        let reserved = self.used.try_update(Ordering::Relaxed, Ordering::Relaxed, |used| used.checked_add(bytes).filter(|&total| total <= self.limit));
        if reserved.is_err() {
            self.exhausted.store(true, Ordering::Relaxed);
        }
        reserved.is_ok()
    }

    fn add(&self, bytes: usize) {
        self.used.fetch_add(bytes, Ordering::Relaxed);
    }

    fn release(&self, bytes: usize) {
        self.used.fetch_sub(bytes, Ordering::Relaxed);
    }
}

#[derive(Clone)]
pub(crate) struct Meter {
    own: Arc<Heap>,
    bound: Arc<OnceLock<Arc<Heap>>>,
}

impl Meter {
    pub(crate) fn unbound() -> Meter {
        Meter { own: Heap::new(usize::MAX), bound: Arc::default() }
    }

    pub(crate) fn bind(&self, heap: &Arc<Heap>) -> bool {
        let held = self.own.used.load(Ordering::Relaxed);
        if heap.used.load(Ordering::Relaxed).saturating_add(held) > heap.limit {
            return false;
        }
        heap.add(held);
        self.bound.set(heap.clone()).is_ok()
    }

    fn heap(&self) -> &Heap {
        self.bound.get().unwrap_or(&self.own)
    }
}

pub(crate) struct Counted(pub(crate) Meter);

impl Counted {
    fn counted(&self, block: *mut u8, reserved: usize) -> *mut u8 {
        if block.is_null() {
            self.0.heap().release(reserved);
            return block;
        }
        self.0.heap().add(unsafe { RustAllocator::usable_size(block) }.saturating_sub(reserved));
        block
    }
}

unsafe impl Allocator for Counted {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if !self.0.heap().reserve(size) {
            return null_mut();
        }
        self.counted(RustAllocator.alloc(size), size)
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        let Some(total) = count.checked_mul(size) else { return null_mut() };
        if !self.0.heap().reserve(total) {
            return null_mut();
        }
        self.counted(RustAllocator.calloc(count, size), total)
    }

    unsafe fn dealloc(&mut self, block: *mut u8) {
        let size = unsafe { RustAllocator::usable_size(block) };
        unsafe { RustAllocator.dealloc(block) };
        self.0.heap().release(size);
    }

    unsafe fn realloc(&mut self, block: *mut u8, new_size: usize) -> *mut u8 {
        if block.is_null() {
            return self.alloc(new_size);
        }
        let old = unsafe { RustAllocator::usable_size(block) };
        let growth = new_size.saturating_sub(old);
        if !self.0.heap().reserve(growth) {
            return null_mut();
        }
        let moved = unsafe { RustAllocator.realloc(block, new_size) };
        if moved.is_null() {
            self.0.heap().release(growth);
            return moved;
        }
        let now = unsafe { RustAllocator::usable_size(moved) };
        self.0.heap().add(now.saturating_sub(old + growth));
        self.0.heap().release((old + growth).saturating_sub(now));
        moved
    }

    unsafe fn usable_size(block: *mut u8) -> usize {
        unsafe { RustAllocator::usable_size(block) }
    }
}
