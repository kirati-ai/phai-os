//! A memory allocator for programs with many threads (PHS's sites), in front of the system's.
//!
//! Why: musl, the C library of a PHS site built for every Linux, keeps one heap behind one lock.
//! Measured on a 4-core server (2026-12-13, perf): a page of 100 rows spent about 60 % of its
//! time in that lock (`__lock`, `__unlock`, futex), and the page itself a few percent.
//!
//! How: blocks up to 32 KiB, aligned to at most 16, are rounded up to one of 40 sizes (16 to 128
//! in steps of 16, then four steps between each power of two). A block freed goes on a list of its
//! size in a shard; a block asked for comes from that list when it has one. Each thread uses one of
//! [`SHARDS`] shards (given in turn when a thread first asks), each behind its own small lock, so
//! threads rarely meet. Only what the lists cannot give goes to the system, and a list keeps at most
//! [`KEEP`] bytes: past that a block goes back to the system. Larger blocks go to the system as
//! they are.
//!
//! What it holds at most: SHARDS x 40 sizes x KEEP = 10 MiB of free blocks, only if the program
//! once used that much in small blocks; nothing grows past it. Nothing is lost when a thread ends:
//! the shards are the program's, not the thread's.
//!
//! Every block of a size is made with that size and alignment 16, so any request of that size can
//! take it and the system gets back the very layout it gave.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// How many shards (threads beyond this share them).
pub const SHARDS: usize = 8;
/// The largest block kept in the lists.
pub const LARGEST: usize = 32 * 1024;
/// Bytes of free blocks a list keeps, for each size in each shard.
pub const KEEP: usize = 32 * 1024;
/// How many sizes.
pub const CLASSES: usize = 40;
const ALIGN: usize = 16;

/// The size kept for a request of `size` bytes, and its number; None past [`LARGEST`].
pub fn class_of(size: usize) -> Option<(usize, usize)> {
    if size > LARGEST {
        return None;
    }
    if size <= 128 {
        let i = size.max(1).div_ceil(16) - 1;
        return Some((i, (i + 1) * 16));
    }
    // size in (2^(b-1), 2^b]: four steps of 2^(b-3) above 2^(b-1)
    let b = usize::BITS - (size - 1).leading_zeros();
    let base = 1usize << (b - 1);
    let step = base / 4;
    let k = (size - base).div_ceil(step); // 1..=4
    let i = 8 + (b as usize - 8) * 4 + (k - 1);
    Some((i, base + k * step))
}

struct List {
    head: *mut u8,
    bytes: usize,
}

struct Shard {
    lock: AtomicBool,
    lists: std::cell::UnsafeCell<[List; CLASSES]>,
}

// SAFETY: the lists are touched only while `lock` is held (Shard::with).
unsafe impl Sync for Shard {}

impl Shard {
    const fn new() -> Shard {
        const EMPTY: List = List { head: null_mut(), bytes: 0 };
        Shard { lock: AtomicBool::new(false), lists: std::cell::UnsafeCell::new([EMPTY; CLASSES]) }
    }

    fn with<R>(&self, f: impl FnOnce(&mut [List; CLASSES]) -> R) -> R {
        let mut spins = 0u32;
        while self.lock.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            spins += 1;
            if spins < 64 {
                std::hint::spin_loop();
            } else {
                // another thread holds it for long (taken off the CPU): give it the CPU
                std::thread::yield_now();
            }
        }
        // SAFETY: the lock is held, so no other thread touches the lists until it is let go
        let r = f(unsafe { &mut *self.lists.get() });
        self.lock.store(false, Ordering::Release);
        r
    }
}

static SHARD_OF: [Shard; SHARDS] = [const { Shard::new() }; SHARDS];
static NEXT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    // no destructor, so reading it never allocates (it is read inside the allocator)
    static MINE: Cell<usize> = const { Cell::new(usize::MAX) };
}

fn my_shard() -> &'static Shard {
    let i = MINE
        .try_with(|m| {
            let mut i = m.get();
            if i == usize::MAX {
                i = NEXT.fetch_add(1, Ordering::Relaxed) % SHARDS;
                m.set(i);
            }
            i
        })
        .unwrap_or(0);
    &SHARD_OF[i]
}

/// The allocator: `#[global_allocator] static A: phai_alloc::Shards = phai_alloc::Shards;`
pub struct Shards;

unsafe impl GlobalAlloc for Shards {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match class_of(layout.size()).filter(|_| layout.align() <= ALIGN) {
            Some((i, size)) => {
                let p = my_shard().with(|lists| {
                    let l = &mut lists[i];
                    let p = l.head;
                    if !p.is_null() {
                        // SAFETY: a block on the list holds the next one's address at its start
                        l.head = unsafe { *(p as *mut *mut u8) };
                        l.bytes -= size;
                    }
                    p
                });
                if !p.is_null() {
                    return p;
                }
                // SAFETY: size is not 0 and ALIGN a power of two
                unsafe { System.alloc(Layout::from_size_align_unchecked(size, ALIGN)) }
            }
            // SAFETY: the caller's layout, as given
            None => unsafe { System.alloc(layout) },
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        match class_of(layout.size()).filter(|_| layout.align() <= ALIGN) {
            Some((i, size)) => {
                let kept = my_shard().with(|lists| {
                    let l = &mut lists[i];
                    if l.bytes + size > KEEP {
                        return false;
                    }
                    // SAFETY: the block is at least 16 bytes, aligned to 16, and the caller's no more
                    unsafe { *(ptr as *mut *mut u8) = l.head };
                    l.head = ptr;
                    l.bytes += size;
                    true
                });
                if !kept {
                    // SAFETY: made by System.alloc with this very layout
                    unsafe { System.dealloc(ptr, Layout::from_size_align_unchecked(size, ALIGN)) }
                }
            }
            // SAFETY: made by System.alloc with this layout
            None => unsafe { System.dealloc(ptr, layout) },
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let small = layout.align() <= ALIGN;
        let (old, new) = (class_of(layout.size()).filter(|_| small), class_of(new_size).filter(|_| small));
        match (old, new) {
            // the same size kept: the block already has room
            (Some((a, _)), Some((b, _))) if a == b => ptr,
            // both large: the system moves it (and may grow it in place)
            // SAFETY: the caller's block and layout
            (None, None) => unsafe { System.realloc(ptr, layout, new_size) },
            _ => {
                // SAFETY: new_size is not 0 (the caller's promise) and the alignment is the block's
                let to = unsafe { self.alloc(Layout::from_size_align_unchecked(new_size, layout.align())) };
                if !to.is_null() {
                    // SAFETY: both blocks hold at least the smaller of the two sizes
                    unsafe {
                        std::ptr::copy_nonoverlapping(ptr, to, layout.size().min(new_size));
                        self.dealloc(ptr, layout);
                    }
                }
                to
            }
        }
    }
}

/// A thread's memory budget, as the server sees it from another thread (its watch).
///
/// Why: a page that keeps growing (a string, a list) would take the whole machine's memory, and
/// the process would die with every request in it (docs/status.md, lesson 4). With a budget one
/// request can take at most its share and the rest go on.
///
/// How, and why it is sound: [`Counted`] counts what each thread takes and gives back, but only
/// on a thread armed with [`arm`] (a server's worker while it runs a page). Rust allows an
/// allocator neither to unwind (a panic out of `GlobalAlloc::alloc` is undefined behaviour) nor,
/// on stable, to make a failed allocation anything but the end of the whole process
/// (`handle_alloc_error` aborts). So the budget has two lines:
/// - past `soft` the allocation is still given and the thread is marked [`OVER`]; the page's own
///   safe points (phs's `Out` on every write) see [`over`] and end the page with an error, which
///   unwinds nothing inside the allocator: the page returns, its memory is given back and the
///   thread takes the next request;
/// - an allocation that would pass `hard` is never made: the thread is marked [`FROZEN`] and sleeps
///   for good inside the allocator (`std::thread::sleep` takes no memory). It holds at most `hard`
///   bytes and nothing more; the server's watch sees it, answers the request and starts a thread in
///   its place. Its memory comes back only when the process ends, so the server ends itself (and
///   `phs serve` starts it again) before frozen threads add up.
pub struct Watch(std::sync::atomic::AtomicU8);

/// Within the budget.
pub const WITHIN: u8 = 0;
/// Past `soft`: the page should stop at its next safe point.
pub const OVER: u8 = 1;
/// An allocation would have passed `hard`: the thread sleeps for good, holding what it has.
pub const FROZEN: u8 = 2;

impl Watch {
    pub const fn new() -> Watch {
        Watch(std::sync::atomic::AtomicU8::new(WITHIN))
    }
    /// [`WITHIN`], [`OVER`] or [`FROZEN`].
    pub fn state(&self) -> u8 {
        self.0.load(Ordering::SeqCst)
    }
    fn raise(&self, to: u8) {
        self.0.fetch_max(to, Ordering::SeqCst);
    }
}

impl Default for Watch {
    fn default() -> Self {
        Watch::new()
    }
}

struct Budget {
    /// Bytes taken less bytes given back on this thread since [`arm`] (may go below 0: what was
    /// taken before and is given back now).
    used: Cell<isize>,
    /// 0: not armed.
    soft: Cell<usize>,
    hard: Cell<usize>,
    /// The armed thread's watch, kept alive by the strong count [`arm`] took (`Arc::into_raw`).
    watch: Cell<*const Watch>,
}

thread_local! {
    // no destructor, so reading it never allocates (it is read inside the allocator)
    static BUDGET: Budget = const { Budget { used: Cell::new(0), soft: Cell::new(0), hard: Cell::new(0), watch: Cell::new(std::ptr::null()) } };
}

/// Threads frozen for good in this process (see [`Watch`]).
static FROZEN_THREADS: AtomicUsize = AtomicUsize::new(0);

/// How many threads are frozen for good (they hold at most their `hard` each).
pub fn frozen_threads() -> usize {
    FROZEN_THREADS.load(Ordering::SeqCst)
}

/// Gives this thread a budget: from now, past `soft` bytes taken it is [`OVER`], and an allocation
/// that would pass `hard` (at least `soft`) freezes it. The count starts at 0 and `watch` is set to
/// [`WITHIN`]. `soft` 0: no budget (as [`disarm`]). Only [`Counted`] counts.
pub fn arm(soft: usize, hard: usize, watch: &std::sync::Arc<Watch>) {
    disarm();
    if soft == 0 {
        return;
    }
    watch.0.store(WITHIN, Ordering::SeqCst);
    let p = std::sync::Arc::into_raw(watch.clone());
    BUDGET.with(|b| {
        b.used.set(0);
        b.hard.set(hard.max(soft));
        b.watch.set(p);
        b.soft.set(soft);
    });
}

/// This thread has no budget any more (its watch keeps its last state).
pub fn disarm() {
    let p = BUDGET.with(|b| {
        b.soft.set(0);
        b.hard.set(0);
        b.used.set(0);
        b.watch.replace(std::ptr::null())
    });
    if !p.is_null() {
        // SAFETY: made by Arc::into_raw in arm, given back once (the cell was emptied above)
        drop(unsafe { std::sync::Arc::from_raw(p) });
    }
}

/// This thread has passed its soft budget (a page's safe point asks this).
#[inline]
pub fn over() -> bool {
    BUDGET.with(|b| b.soft.get() != 0 && b.used.get() > b.soft.get() as isize)
}

/// Bytes this thread has taken since [`arm`] less those given back.
pub fn used() -> isize {
    BUDGET.with(|b| b.used.get())
}

/// Counts `grow` bytes more on this thread; never returns if they would pass its hard line.
#[inline]
fn take(grow: usize) {
    let _ = BUDGET.try_with(|b| {
        let soft = b.soft.get();
        if soft == 0 {
            return;
        }
        let now = b.used.get().saturating_add(grow.min(isize::MAX as usize) as isize);
        if now > b.hard.get() as isize {
            freeze(b.watch.get());
        }
        b.used.set(now);
        if now > soft as isize {
            // SAFETY: armed, so the pointer is the live Arc that arm took
            unsafe { (*b.watch.get()).raise(OVER) };
        }
    });
}

#[inline]
fn give(back: usize) {
    let _ = BUDGET.try_with(|b| {
        if b.soft.get() != 0 {
            b.used.set(b.used.get().saturating_sub(back.min(isize::MAX as usize) as isize));
        }
    });
}

#[cold]
fn freeze(watch: *const Watch) -> ! {
    // SAFETY: armed, so the pointer is the live Arc that arm took (never given back: the thread
    // never comes out of here)
    unsafe { (*watch).raise(FROZEN) };
    FROZEN_THREADS.fetch_add(1, Ordering::SeqCst);
    loop {
        // takes no memory (Sleep on Windows, nanosleep on Linux)
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

/// An allocator `A` that counts each armed thread's bytes against its budget (see [`Watch`]):
/// `#[global_allocator] static A: phai_alloc::Counted<std::alloc::System> = phai_alloc::Counted(std::alloc::System);`
/// A thread that is not armed costs one thread-local read an allocation.
pub struct Counted<A>(pub A);

unsafe impl<A: GlobalAlloc> GlobalAlloc for Counted<A> {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        take(layout.size());
        // SAFETY: the caller's layout
        let p = unsafe { self.0.alloc(layout) };
        if p.is_null() {
            give(layout.size());
        }
        p
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        take(layout.size());
        // SAFETY: the caller's layout
        let p = unsafe { self.0.alloc_zeroed(layout) };
        if p.is_null() {
            give(layout.size());
        }
        p
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's block and layout
        unsafe { self.0.dealloc(ptr, layout) };
        give(layout.size());
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let old = layout.size();
        if new_size > old {
            take(new_size - old);
        }
        // SAFETY: the caller's block, layout and size
        let p = unsafe { self.0.realloc(ptr, layout, new_size) };
        if p.is_null() {
            // the old block stays as it was
            if new_size > old {
                give(new_size - old);
            }
        } else if new_size < old {
            give(old - new_size);
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(class_of(1), Some((0, 16)));
        assert_eq!(class_of(16), Some((0, 16)));
        assert_eq!(class_of(17), Some((1, 32)));
        assert_eq!(class_of(128), Some((7, 128)));
        assert_eq!(class_of(129), Some((8, 160)));
        assert_eq!(class_of(256), Some((11, 256)));
        assert_eq!(class_of(257), Some((12, 320)));
        assert_eq!(class_of(LARGEST), Some((CLASSES - 1, LARGEST)));
        assert_eq!(class_of(LARGEST + 1), None);
        // every size has room, the numbers go up by one, and the waste is at most a quarter
        let mut last = 0;
        for s in 1..=LARGEST {
            let (i, c) = class_of(s).unwrap();
            assert!(c >= s && c % 16 == 0 && i < CLASSES, "{s}");
            assert!(i == last || i == last + 1, "{s}");
            assert!(s <= 128 || c - s < s / 4 + 1, "{s} in {c}");
            last = i;
        }
    }

    /// Many threads at once, blocks of every size made on one thread and freed on another, each
    /// one's bytes checked: nothing is given twice or written over.
    #[test]
    fn many_threads_and_blocks_freed_elsewhere() {
        let a = Shards;
        let (tx, rx) = std::sync::mpsc::channel::<Vec<(usize, usize, u8)>>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        let mut hs = Vec::new();
        for t in 0..12u8 {
            let tx = tx.clone();
            let rx = rx.clone();
            hs.push(std::thread::spawn(move || {
                let a = Shards;
                let mut seed = 0x9e37_79b9u32 ^ t as u32;
                for round in 0..200 {
                    let mut held = Vec::new();
                    for _ in 0..50 {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        let size = 1 + (seed as usize % (if round % 3 == 0 { 70_000 } else { 600 }));
                        let mark = (seed >> 8) as u8;
                        let l = Layout::from_size_align(size, 8).unwrap();
                        let p = unsafe { a.alloc(l) };
                        assert!(!p.is_null());
                        unsafe { std::ptr::write_bytes(p, mark, size) };
                        held.push((p as usize, size, mark));
                    }
                    // half freed here, half sent to another thread
                    let other = held.split_off(held.len() / 2);
                    for (p, size, mark) in held {
                        let s = unsafe { std::slice::from_raw_parts(p as *const u8, size) };
                        assert!(s.iter().all(|b| *b == mark), "a block was written over");
                        unsafe { a.dealloc(p as *mut u8, Layout::from_size_align(size, 8).unwrap()) };
                    }
                    tx.send(other).unwrap();
                    if let Ok(got) = rx.lock().unwrap().try_recv() {
                        for (p, size, mark) in got {
                            let s = unsafe { std::slice::from_raw_parts(p as *const u8, size) };
                            assert!(s.iter().all(|b| *b == mark), "a block was written over");
                            unsafe { a.dealloc(p as *mut u8, Layout::from_size_align(size, 8).unwrap()) };
                        }
                    }
                }
            }));
        }
        drop(tx);
        for h in hs {
            h.join().unwrap();
        }
        for got in rx.lock().unwrap().iter() {
            for (p, size, mark) in got {
                let s = unsafe { std::slice::from_raw_parts(p as *const u8, size) };
                assert!(s.iter().all(|b| *b == mark));
                unsafe { a.dealloc(p as *mut u8, Layout::from_size_align(size, 8).unwrap()) };
            }
        }
    }

    #[test]
    fn grows_and_shrinks_keeping_its_bytes() {
        let a = Shards;
        let mut l = Layout::from_size_align(10, 1).unwrap();
        let mut p = unsafe { a.alloc(l) };
        unsafe { std::ptr::copy_nonoverlapping(b"0123456789".as_ptr(), p, 10) };
        for n in [12, 16, 100, 5_000, 40_000, 200_000, 33_000, 20, 10] {
            p = unsafe { a.realloc(p, l, n) };
            assert!(!p.is_null());
            l = Layout::from_size_align(n, 1).unwrap();
            assert_eq!(unsafe { std::slice::from_raw_parts(p, 10) }, b"0123456789", "after {n}");
        }
        unsafe { a.dealloc(p, l) };
        // over-aligned ones go to the system as they are
        let big = Layout::from_size_align(64, 64).unwrap();
        let q = unsafe { a.alloc(big) };
        assert_eq!(q as usize % 64, 0);
        unsafe { a.dealloc(q, big) };
    }

    /// What the lists hold stays within KEEP: freeing many blocks of one size keeps no more.
    #[test]
    fn keeps_no_more_than_keep() {
        let a = Shards;
        let l = Layout::from_size_align(1000, 8).unwrap();
        let ps: Vec<_> = (0..500).map(|_| unsafe { a.alloc(l) } as usize).collect();
        for p in ps {
            unsafe { a.dealloc(p as *mut u8, l) };
        }
        let (i, _) = class_of(1000).unwrap();
        for s in &SHARD_OF {
            s.with(|lists| assert!(lists[i].bytes <= KEEP));
        }
    }
    /// The budget counts only an armed thread, marks it past soft, and gives the count back.
    /// (The freeze itself is the server's test: a frozen thread never returns.)
    #[test]
    fn the_budget_counts_an_armed_thread() {
        let a = Counted(std::alloc::System);
        let w = std::sync::Arc::new(Watch::new());
        let l = Layout::from_size_align(1000, 8).unwrap();
        // not armed: nothing counted
        let p = unsafe { a.alloc(l) };
        assert_eq!(used(), 0);
        arm(2500, 5000, &w);
        assert_eq!(std::sync::Arc::strong_count(&w), 2);
        let q = unsafe { a.alloc(l) };
        let r = unsafe { a.alloc_zeroed(l) };
        assert_eq!(used(), 2000);
        assert!(!over());
        assert_eq!(w.state(), WITHIN);
        let r = unsafe { a.realloc(r, l, 1600) };
        assert_eq!(used(), 2600);
        assert!(over());
        assert_eq!(w.state(), OVER);
        unsafe { a.dealloc(r, Layout::from_size_align(1600, 8).unwrap()) };
        assert_eq!(used(), 1000);
        assert!(!over());
        // what was taken before arm and given back now goes below 0, never wraps
        unsafe { a.dealloc(p, l) };
        assert_eq!(used(), 0);
        unsafe { a.dealloc(q, l) };
        assert_eq!(used(), -1000);
        disarm();
        assert_eq!(std::sync::Arc::strong_count(&w), 1);
        // its last state stays for the watch to read; another thread's count is its own
        assert_eq!(w.state(), OVER);
        let w2 = w.clone();
        std::thread::spawn(move || {
            arm(10, 20, &w2);
            assert_eq!(used(), 0);
            disarm();
        })
        .join()
        .unwrap();
        assert_eq!(frozen_threads(), 0);
    }
}
