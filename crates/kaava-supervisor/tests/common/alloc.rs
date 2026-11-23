//! A counting `#[global_allocator]` for the one test binary that includes this file (as
//! `mod common { pub mod alloc; }`, so the other test binaries keep the system allocator as is).
//! Counts are per thread, so tests running in parallel do not see each other's allocations.
#![allow(dead_code)]
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Counting;

thread_local! {
    /// Bytes allocated and not yet freed by this thread.
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

fn add(delta: isize) {
    // `try_with`: an allocation during thread teardown is simply not counted.
    let _ = LIVE.try_with(|live| live.set(live.get() + delta));
}

// SAFETY: every call is forwarded unchanged to the system allocator; only a counter is updated.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        add(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        add(layout.size() as isize);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        add(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        add(new_size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Bytes this thread holds right now.
pub fn live() -> isize {
    LIVE.with(Cell::get)
}

/// Bytes held by the value `make` returns, measured while it is alive (then it is dropped).
pub fn measure<T>(make: impl FnOnce() -> T) -> usize {
    let before = live();
    let value = make();
    let held = live() - before;
    drop(value);
    held.max(0) as usize
}

/// Bytes `run` left allocated on this thread (what it grew, net of what it freed).
pub fn measure_growth(run: impl FnOnce()) -> usize {
    let before = live();
    run();
    (live() - before).max(0) as usize
}
