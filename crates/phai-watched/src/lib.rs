//! The system's allocator with two plain functions beside it, for a test that counts what a crate holds or refuses what it
//! asks. Implementing `GlobalAlloc` is `unsafe`, which the kernel's crates and their tests may not say
//! (tools/unsafe-count.sh); it is said once, here, and never built into the kernel.
//!
//! ```
//! #[global_allocator]
//! static G: phai_watched::Watched = phai_watched::Watched { refuse: |l| l.size() > 1 << 30, freed: |_| {} };
//! assert!(Vec::<u8>::new().try_reserve_exact(2 << 30).is_err());
//! ```
#![warn(unsafe_op_in_unsafe_fn)]

use std::alloc::{GlobalAlloc, Layout, System};

pub struct Watched {
    /// Asked before each block is given: true, and the caller gets none. It must take no memory itself.
    pub refuse: fn(&Layout) -> bool,
    /// Told of each block given back.
    pub freed: fn(&Layout),
}

// SAFETY: every block is the system allocator's own, given and taken back with the layout it was asked with; a refused one is
// null, as the trait allows. `realloc` and `alloc_zeroed` are the trait's, made of these two.
unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if (self.refuse)(&l) {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's own promise about `l`.
        unsafe { System.alloc(l) }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        (self.freed)(&l);
        // SAFETY: `p` came from `alloc` above with this `l`.
        unsafe { System.dealloc(p, l) }
    }
}
