#![expect(
    unsafe_code,
    reason = "a global allocator that counts the allocations a test makes"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;

thread_local! {
    /// Where this thread counts, null while it does not.
    static COUNTER: Cell<*const AtomicUsize> = const { Cell::new(ptr::null()) };
}

struct Counting;

fn count() {
    // try_with: the allocator also runs while the thread's locals are torn down.
    if let Ok(counter) = COUNTER.try_with(Cell::get)
        && !counter.is_null()
    {
        // SAFETY: `counting_into` resets the pointer before its counter can go.
        unsafe { &*counter }.fetch_add(1, Relaxed);
    }
}

// SAFETY: every call is passed to the system allocator unchanged; counting allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's contract for `layout` is the system allocator's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: as `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        // SAFETY: `ptr` came from the system allocator with this `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: as `dealloc`, and the caller's contract for `new_size` is the system's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// The allocations and frees `f` makes on this thread.
pub fn allocations_in(f: impl FnOnce()) -> usize {
    let counter = AtomicUsize::new(0);
    counting_into(&counter, f);
    counter.into_inner()
}

/// Counts the allocations and frees `f` makes on this thread into `counter`.
pub fn counting_into(counter: &AtomicUsize, f: impl FnOnce()) {
    let before = COUNTER.replace(counter);
    f();
    COUNTER.set(before);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_allocation_on_purpose_is_counted() {
        let allocations = allocations_in(|| drop(std::hint::black_box(vec![1_u8])));
        assert_eq!(allocations, 2, "the allocation and its free");
    }
}
