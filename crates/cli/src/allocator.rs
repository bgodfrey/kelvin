use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::{CStr, c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering};

use mimalloc::MiMalloc;

pub struct Allocator;

static LIMITED: AtomicBool = AtomicBool::new(false);

// Forced by mimalloc 2.3: it crashes where a memory limit refuses it a large block, and the simulation worker must report that limit.
extern "C" fn choose(count: c_int, words: *const *const c_char, _: *const *const c_char) {
    if count > 1 && unsafe { CStr::from_ptr(*words.add(1)) }.to_bytes() == kelvin_ax::sim_worker::SIM_WORKER.as_bytes() {
        LIMITED.store(true, Ordering::Relaxed);
    }
}

#[used]
#[unsafe(link_section = ".init_array")]
static CHOOSE: extern "C" fn(c_int, *const *const c_char, *const *const c_char) = choose;

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { if LIMITED.load(Ordering::Relaxed) { System.alloc(layout) } else { MiMalloc.alloc(layout) } }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { if LIMITED.load(Ordering::Relaxed) { System.alloc_zeroed(layout) } else { MiMalloc.alloc_zeroed(layout) } }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        unsafe { if LIMITED.load(Ordering::Relaxed) { System.dealloc(block, layout) } else { MiMalloc.dealloc(block, layout) } }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe { if LIMITED.load(Ordering::Relaxed) { System.realloc(block, layout, size) } else { MiMalloc.realloc(block, layout, size) } }
    }
}
