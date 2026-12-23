//! Memory that can be counted and refused, for the tests of every crate on the build computer. No part of the kernel: lib.rs
//! does not name it, a test takes it by its path. It is here because this crate alone may hold what the compiler cannot
//! check, and is counted with it (tools/unsafe-count.sh, docs/kernel-unsafe.md).
//!
//! What if: the question asks for memory itself (it is asked again for that, without end, and the test dies of its stack:
//! keep to `Cell`s of the thread); memory is given on one thread and back on another (each thread's own count is told).

use std::alloc::{GlobalAlloc, Layout, System};

/// The system's memory, each piece asked of the test's own function first: `true` with a piece wanted, whose answer says
/// whether it is given; `false` with a piece given back, whose answer is not looked at.
pub struct Scarce(pub fn(Layout, bool) -> bool);

// SAFETY: every piece is the system allocator's, asked for and given back with the very layout the caller gave; the only
// other answer is null, which GlobalAlloc allows at any time.
unsafe impl GlobalAlloc for Scarce {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: the caller's promise (a size that is not 0) goes on unchanged.
        if (self.0)(l, true) { unsafe { System.alloc(l) } } else { std::ptr::null_mut() }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        (self.0)(l, false);
        // SAFETY: `p` came from System.alloc above with this layout, as the caller promises.
        unsafe { System.dealloc(p, l) }
    }
}
