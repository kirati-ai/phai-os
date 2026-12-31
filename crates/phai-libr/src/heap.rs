//! malloc (POSIX.1-2024 malloc, calloc, realloc, free, posix_memalign, aligned_alloc), Phai's own.
//!
//! What it is for, before speed: memory misused ends the program at once, with a word why. The thoughts are those OpenBSD's malloc made
//! known (what is written about a piece lies apart from the pieces; a random place each time; a freed piece rests before it is used
//! again; pages nobody may touch between them); the design and the code are Phai's.
//!
//! - A small piece (to 128 KiB) lies in a slab of pieces of one size. Two zones of address space are kept for slabs, their pages opened
//!   as they are needed; which slab a piece is in is a subtraction and a shift. What is known of a slab (its size of piece, which are
//!   given out) lies in a table elsewhere, so nothing written over the end of a piece can change it.
//! - After each piece stands a word made of a secret and its address. Freed with that word changed: something wrote over its end.
//! - Freed twice, or an address never given out: seen in the table.
//! - Small pieces rest: a freed one is written over, and goes back into use only when a later one, picked by chance, takes its place.
//!   Changed meanwhile: something wrote to it after it was freed.
//! - A large piece is a mapping of its own with a page after it that nobody may touch.
//!
//! Eight shards, each with its lock; a thread keeps to one (the one with the fewest threads when it began) and a piece goes back to the shard it came from.
//!
//! # Safety
//! The names of POSIX: a piece given back is one that was given out here; one that was not is looked for and ends the program. What is
//! behind a lock (`shard`, `BIG`) is touched by who holds that lock, and `begin` runs before there is a second thread.
use crate::sys::*;
use core::cell::Cell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};

pub const SHARDS: usize = 8;
const CLASSES: usize = 48;
/// Classes below this one are of the first zone (slabs of 64 KiB), the others of the second (1 MiB).
const SMALL: usize = 32;
const LARGEST: usize = 128 * 1024;
const WORDS: usize = 8;
const REST: usize = 16;
/// Pieces up to this size rest after they are freed.
const RESTS: usize = 4096;
const BLOCK: usize = 1 << 20;
/// Slabs with nothing in them that are kept, for each class and shard, and the most bytes of them in a shard: a program that takes and
/// gives back all the time then asks the kernel for nothing, and one that has grown small again gives its memory back.
const KEPT: u8 = 4;
const SPARE: usize = 4 << 20;
const NONE: u32 = u32::MAX;

/// What is known of a slab.
#[repr(C, align(64))]
struct Slab {
    /// Given out, or resting.
    used: [u64; WORDS],
    resting: [u64; WORDS],
    next: u32,
    prev: u32,
    size: u32,
    /// 2^32 / size, rounded up: a division without dividing.
    part: u32,
    free: u16,
    total: u16,
    class: u8,
    shard: u8,
    live: bool,
}

struct Zone {
    base: usize,
    slabs: *mut Slab,
    shift: u32,
    room: u32,
    lock: Lock,
    /// Slabs never used begin here.
    fresh: AtomicU32,
    /// Slabs given back, by `next`; behind the lock.
    back: Cell<u32>,
}

/// Behind its lock (`LOCKS`), all of it.
#[repr(C, align(64))]
struct Shard {
    /// For each class the slabs that have a free piece.
    lists: [u32; CLASSES],
    rest: [usize; REST],
    chance: u64,
    /// Of each class the slabs with nothing given out, and the bytes of all of them.
    empty: [u8; CLASSES],
    spare: usize,
}

const fn zone(shift: u32) -> Zone {
    Zone { base: 0, slabs: null_mut(), shift, room: 0, lock: Lock::new(), fresh: AtomicU32::new(0), back: Cell::new(NONE) }
}
#[repr(align(64))]
struct Apart(Lock);
// Written by `begin` before there is a second thread; after it only through locks, atomics and cells.
static mut KEY: usize = 0;
static mut ZONES: [Zone; 2] = [zone(16), zone(20)];
static LOCKS: [Apart; SHARDS] = [const { Apart(Lock::new()) }; SHARDS];
static mut ROOMS: [Shard; SHARDS] = [const { Shard { lists: [NONE; CLASSES], rest: [0; REST], chance: 1, empty: [0; CLASSES], spare: 0 } }; SHARDS];
static BIG_LOCK: Lock = Lock::new();
static mut BIG: Big = Big { at: null_mut(), room: 0, count: 0 };
/// A second thread has been: until then no lock is needed.
static MANY: AtomicBool = AtomicBool::new(false);

#[inline(always)]
fn zones() -> &'static [Zone; 2] {
    // SAFETY: changed only by `begin`.
    unsafe { &*(&raw const ZONES) }
}
/// A shard's lock and what is behind it, for who takes the lock before touching it.
#[inline(always)]
unsafe fn shard(which: usize) -> (&'static Lock, &'static mut Shard) {
    let which = which % SHARDS;
    (&(*(&raw const LOCKS).cast::<Apart>().add(which)).0, &mut *(&raw mut ROOMS).cast::<Shard>().add(which))
}

/// The smallest class of at least `n` bytes (1 to 128 KiB): steps of 16 to 128, then four to each doubling.
#[inline(always)]
fn class_of(n: usize) -> usize {
    let n = n.max(1) - 1;
    if n < 128 {
        n >> 4
    } else {
        let lg = usize::BITS as usize - 1 - n.leading_zeros() as usize;
        8 + (lg - 7) * 4 + ((n >> (lg - 2)) & 3)
    }
}
#[inline(always)]
fn size_of(class: usize) -> usize {
    if class < 8 {
        (class + 1) * 16
    } else {
        (32 << ((class - 8) / 4)) * (5 + (class - 8) % 4)
    }
}

/// Before `main`, by the one thread there is.
pub unsafe fn begin() {
    let mut secret = [0usize; 1 + SHARDS];
    let n = core::mem::size_of_val(&secret);
    // before the kernel has gathered chance enough (the first moments of a boot): wait for it, as getrandom(2) does
    let mut had = 0;
    while had < n {
        let r = k!(318, secret.as_mut_ptr() as usize + had, n - had, 0);
        if r > 0 {
            had += r as usize;
        } else if r != -4 {
            stop(b"phai-libr: no random numbers from the kernel\n");
        }
    }
    let mut words = secret.into_iter();
    KEY = words.next().unwrap_or(0);
    for (which, w) in words.enumerate() {
        shard(which).1.chance = w as u64 | 1;
    }
    for z in &mut *(&raw mut ZONES) {
        // Address space only: nothing is taken until it is touched. A machine or a limit that has not so much gives less.
        let mut room = (64usize << 30) >> z.shift;
        while room >= (64 << 20) >> z.shift {
            let table = room * core::mem::size_of::<Slab>();
            let at = k!(9, 0, (room << z.shift) + BLOCK, 0, 0x4022, -1isize, 0);
            if at > 0 {
                let slabs = k!(9, 0, table + 2 * PAGE, 0, 0x4022, -1isize, 0);
                if slabs > 0 && k!(10, slabs as usize + PAGE, table, 3) == 0 {
                    z.base = (at as usize + BLOCK - 1) & !(BLOCK - 1);
                    z.slabs = (slabs as usize + PAGE) as *mut Slab;
                    z.room = room as u32;
                    break;
                }
                if slabs > 0 {
                    k!(11, slabs, table + 2 * PAGE);
                }
                k!(11, at, (room << z.shift) + BLOCK);
            }
            room /= 2;
        }
    }
}
pub fn many() {
    MANY.store(true, Relaxed);
}
fn locks() -> impl Iterator<Item = &'static Lock> {
    LOCKS.iter().map(|l| &l.0).chain(zones().iter().map(|z| &z.lock)).chain(core::iter::once(&BIG_LOCK))
}
/// Every lock taken, for fork.
pub fn hold() {
    locks().for_each(Lock::hold);
}
pub fn free_all(child: bool) {
    locks().for_each(|l| if child { l.renew() } else { l.free() });
}

struct Held<'a>(&'a Lock, bool);
impl Drop for Held<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        if self.1 {
            self.0.free();
        }
    }
}
/// A lock, taken only once there is a second thread. The thread that makes the second one is not in here while it does.
#[inline(always)]
fn take(l: &Lock) -> Held<'_> {
    let many = MANY.load(Relaxed);
    if many {
        l.hold();
    }
    Held(l, many)
}

impl Zone {
    #[inline(always)]
    unsafe fn slab(&self, i: u32) -> *mut Slab {
        self.slabs.add(i as usize)
    }
    /// A slab for pieces of this class: one given back, or a fresh one.
    unsafe fn new_slab(&self, class: usize, shard: usize) -> u32 {
        let _held = take(&self.lock);
        let i = if self.back.get() != NONE {
            let i = self.back.get();
            self.back.set((*self.slab(i)).next);
            i
        } else {
            let i = self.fresh.load(Relaxed);
            if i >= self.room {
                return NONE;
            }
            let at = self.base + ((i as usize) << self.shift);
            // pages are opened a MiB at a time, but for its last one: something running on over the slabs is stopped there
            if at % BLOCK == 0 && k!(10, at, BLOCK - PAGE, 3) < 0 {
                return NONE;
            }
            self.fresh.store(i + 1, Release);
            i
        };
        let at = self.base + ((i as usize) << self.shift);
        let size = size_of(class);
        let room = (1usize << self.shift).min(BLOCK - PAGE - at % BLOCK);
        let total = (room / size).min(WORDS * 64);
        let s = &mut *self.slab(i);
        *s = Slab {
            used: [0; WORDS],
            resting: [0; WORDS],
            next: NONE,
            prev: NONE,
            size: size as u32,
            part: ((1u64 << 32) / size as u64 + 1) as u32,
            free: total as u16,
            total: total as u16,
            class: class as u8,
            shard: shard as u8,
            live: true,
        };
        // places past the last piece are given out for ever
        for (w, bits) in s.used.iter_mut().enumerate() {
            let left = total.saturating_sub(w * 64);
            *bits = if left >= 64 { 0 } else { !0 << left };
        }
        i
    }
    /// An empty slab's pages go back to the kernel, and it may become one of another size.
    unsafe fn give_back(&self, i: u32) {
        let s = &mut *self.slab(i);
        s.live = false;
        let at = self.base + ((i as usize) << self.shift);
        let room = (1usize << self.shift).min(BLOCK - PAGE - at % BLOCK);
        k!(28, at, room, 4); // MADV_DONTNEED: empty, all zero again
        let _held = take(&self.lock);
        s.next = self.back.replace(i);
    }
}

impl Shard {
    unsafe fn link(&mut self, z: &Zone, i: u32) {
        let s = &mut *z.slab(i);
        let Some(head) = self.lists.get_mut(s.class as usize) else { return };
        (s.next, s.prev) = (*head, NONE);
        if *head != NONE {
            (*z.slab(*head)).prev = i;
        }
        *head = i;
    }
    unsafe fn unlink(&mut self, z: &Zone, i: u32) {
        let s = &mut *z.slab(i);
        if s.prev != NONE {
            (*z.slab(s.prev)).next = s.next;
        } else if let Some(head) = self.lists.get_mut(s.class as usize) {
            *head = s.next;
        }
        if s.next != NONE {
            (*z.slab(s.next)).prev = s.prev;
        }
    }
    /// A slab of class `c` has nothing given out any more, or has something again (or is gone).
    fn emptied(&mut self, z: &Zone, c: usize) {
        if let Some(n) = self.empty.get_mut(c) {
            *n += 1;
            self.spare += 1 << z.shift;
        }
    }
    fn filled(&mut self, z: &Zone, c: usize) {
        if let Some(n) = self.empty.get_mut(c) {
            *n -= 1;
            self.spare -= 1 << z.shift;
        }
    }
    #[inline(always)]
    fn dice(&mut self) -> u32 {
        // xorshift64*, begun by the kernel's own randomness: to make places hard to foresee, not to keep secrets by
        let mut x = self.chance;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.chance = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 58) as u32
    }
}

/// The word that stands after a piece.
#[inline(always)]
unsafe fn seal(at: usize, size: usize, key: usize) -> (*mut usize, usize) {
    ((at + size - 8) as *mut usize, key ^ at.rotate_left(17))
}

/// A piece of class `c`, or 0.
#[inline(always)]
unsafe fn give(c: usize) -> usize {
    let which = (*crate::thread::me()).shard as usize % SHARDS;
    let [first, second] = zones();
    let z = if c < SMALL { first } else { second };
    let (lock, shard) = shard(which);
    let _held = take(lock);
    let mut i = shard.lists.get(c).copied().unwrap_or(NONE);
    if i == NONE {
        i = z.new_slab(c, which);
        if i == NONE {
            return 0;
        }
        shard.link(z, i);
        shard.emptied(z, c);
    }
    let s = &mut *z.slab(i);
    if s.free == s.total {
        shard.filled(z, c);
    }
    let dice = shard.dice();
    for (w, bits) in s.used.iter_mut().enumerate() {
        if *bits == !0 {
            continue;
        }
        // of the free places among the first 64 that has one: any. Of the larger pieces (10 KiB and up) one of the first eight: with any
        // of 64 a program that used one at a time would soon have touched the whole MiB of its slab, and it stays touched.
        let bit = if c < SMALL {
            ((!*bits).rotate_right(dice).trailing_zeros() + dice) % 64
        } else {
            let mut free = !*bits;
            for _ in 0..dice % 8 {
                match free & (free - 1) {
                    0 => break,
                    less => free = less,
                }
            }
            free.trailing_zeros()
        };
        *bits |= 1 << bit;
        s.free -= 1;
        let (size, full) = (s.size as usize, s.free == 0);
        if full {
            shard.unlink(z, i);
        }
        let at = z.base + ((i as usize) << z.shift) + (w * 64 + bit as usize) * size;
        let (word, v) = seal(at, size, KEY);
        *word = v;
        return at;
    }
    0
}

/// The slab an address lies in, and its zone; `None` when it is none of the zones'.
#[inline(always)]
unsafe fn whose(at: usize) -> Option<(&'static Zone, u32)> {
    for z in zones() {
        let far = at.wrapping_sub(z.base);
        if far < (z.room as usize) << z.shift {
            let i = (far >> z.shift) as u32;
            if i >= z.fresh.load(Acquire) {
                strange();
            }
            return Some((z, i));
        }
    }
    None
}
#[cold]
unsafe fn strange() -> ! {
    stop(b"phai-libr: free of an address that was not given out\n")
}
#[cold]
unsafe fn over() -> ! {
    stop(b"phai-libr: written over the end of a piece of memory\n")
}

const JUNK: usize = 0xdfdf_dfdf_dfdf_dfdf;
/// What a resting piece is written over with: its first 32 bytes, as many as it has before its seal.
#[inline(always)]
unsafe fn junk(at: usize, size: usize) -> impl Iterator<Item = *mut usize> {
    (0..((size - 8) / 8).min(4)).map(move |i| (at as *mut usize).add(i))
}

unsafe fn put_back(z: &Zone, shard: &mut Shard, i: u32, n: usize) {
    let s = &mut *z.slab(i);
    let (Some(used), Some(resting)) = (s.used.get_mut(n / 64), s.resting.get_mut(n / 64)) else { return };
    *used &= !(1 << (n % 64));
    *resting &= !(1 << (n % 64));
    s.free += 1;
    if s.free == 1 {
        shard.link(z, i);
    }
    if s.free == s.total {
        let class = s.class as usize;
        shard.emptied(z, class);
        // of the small ones the last of its class stays whatever it is
        let kept = shard.empty.get(class).copied().unwrap_or(0);
        if kept > KEPT || (shard.spare > SPARE && (kept > 1 || class >= SMALL)) {
            shard.filled(z, class);
            shard.unlink(z, i);
            z.give_back(i);
        }
    }
}

#[inline(always)]
unsafe fn free_small(z: &Zone, i: u32, at: usize) {
    let s = &mut *z.slab(i);
    // The shard of a slab that holds a piece still out does not change; of one that does not, whatever is read here is refused below.
    let (lock, shard) = shard(s.shard as usize);
    let _held = take(lock);
    let size = s.size as usize;
    let far = at - (z.base + ((i as usize) << z.shift));
    let n = (far as u64 * u64::from(s.part) >> 32) as usize;
    if !s.live || n * size != far || n >= s.total as usize {
        strange();
    }
    let bit = 1u64 << (n % 64);
    let (Some(used), Some(resting)) = (s.used.get(n / 64), s.resting.get_mut(n / 64)) else { strange() };
    if used & bit == 0 || *resting & bit != 0 {
        stop(b"phai-libr: memory freed twice\n");
    }
    let (word, v) = seal(at, size, KEY);
    if *word != v {
        over();
    }
    if size > RESTS {
        return put_back(z, shard, i, n);
    }
    *resting |= bit;
    for w in junk(at, size) {
        *w = JUNK;
    }
    let place = shard.dice() as usize % REST;
    let Some(slot) = shard.rest.get_mut(place) else { return };
    let was = core::mem::replace(slot, at);
    if was != 0 {
        let far = was - z.base; // only pieces of the first zone rest
        let i = (far >> z.shift) as u32;
        let s = &*z.slab(i);
        for w in junk(was, s.size as usize) {
            if *w != JUNK {
                stop(b"phai-libr: memory written to after it was freed\n");
            }
        }
        let far = far - ((i as usize) << z.shift);
        let n = (far as u64 * u64::from(s.part) >> 32) as usize;
        put_back(z, shard, i, n);
    }
}

// ---- large pieces: a mapping each, and a table of them (address, length asked for)

/// Behind `BIG_LOCK`.
struct Big {
    at: *mut (usize, usize),
    room: usize,
    count: usize,
}
impl Big {
    fn begin(&self, p: usize) -> usize {
        (p >> 12).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20 & (self.room - 1)
    }
    /// Where `p` stands, or the empty place where it would.
    unsafe fn place(&self, p: usize) -> *mut (usize, usize) {
        let mut i = self.begin(p);
        loop {
            let e = self.at.add(i);
            if (*e).0 == p || (*e).0 == 0 {
                return e;
            }
            i = (i + 1) & (self.room - 1);
        }
    }
    unsafe fn put(&mut self, p: usize, n: usize) -> bool {
        if (self.count + 1) * 2 > self.room {
            let room = (self.room * 2).max(256);
            let m = k!(9, 0, room * 16, 3, 0x22, -1isize, 0);
            if m < 0 {
                return false;
            }
            let old = (self.at, self.room);
            (self.at, self.room) = (m as *mut (usize, usize), room);
            for i in 0..old.1 {
                let e = *old.0.add(i);
                if e.0 != 0 {
                    *self.place(e.0) = e;
                }
            }
            if old.1 != 0 {
                k!(11, old.0, old.1 * 16);
            }
        }
        *self.place(p) = (p, n);
        self.count += 1;
        true
    }
    unsafe fn find(&self, p: usize) -> usize {
        if self.room == 0 || p % PAGE != 0 {
            strange();
        }
        let e = *self.place(p);
        if e.0 == 0 {
            strange();
        }
        e.1
    }
    unsafe fn take_off(&mut self, p: usize) {
        let mut hole = self.place(p);
        *hole = (0, 0);
        self.count -= 1;
        // those that stood behind it move up, so that no search stops short (Knuth 6.4, algorithm R)
        let mut i = (hole.offset_from(self.at) as usize + 1) & (self.room - 1);
        loop {
            let e = self.at.add(i);
            if (*e).0 == 0 {
                return;
            }
            let (want, gap) = (self.begin((*e).0), hole.offset_from(self.at) as usize);
            if (i.wrapping_sub(want) & (self.room - 1)) >= (i.wrapping_sub(gap) & (self.room - 1)) {
                *hole = *e;
                *e = (0, 0);
                hole = e;
            }
            i = (i + 1) & (self.room - 1);
        }
    }
}
/// The mapping of a large piece of `n` bytes: whole pages, room for a seal when it does not end on one, and the closed page.
fn pages(n: usize) -> usize {
    (n + PAGE - 1) & !(PAGE - 1)
}
unsafe fn seal_big(at: usize, n: usize, key: usize) -> Option<(*mut usize, usize)> {
    let end = pages(n);
    (end - n >= 8).then(|| seal(at, end, key))
}

#[cold]
unsafe fn give_big(n: usize, align: usize) -> usize {
    if n > isize::MAX as usize - 2 * PAGE || align > 1 << 40 {
        return 0;
    }
    let len = pages(n.max(1));
    let more = if align > PAGE { align } else { 0 };
    let m = k!(9, 0, len + PAGE + more, 3, 0x22, -1isize, 0);
    if m < 0 {
        return 0;
    }
    let m = m as usize;
    let at = if more == 0 { m } else { (m + align - 1) & !(align - 1) };
    if at > m {
        k!(11, m, at - m);
    }
    let end = m + len + PAGE + more;
    if end > at + len + PAGE {
        k!(11, at + len + PAGE, end - (at + len + PAGE));
    }
    if k!(10, at + len, PAGE, 0) < 0 || !put_big(at, n) {
        k!(11, at, len + PAGE);
        return 0;
    }
    if let Some((word, v)) = seal_big(at, n, KEY) {
        *word = v;
    }
    at
}
unsafe fn put_big(at: usize, n: usize) -> bool {
    let _held = take(&BIG_LOCK);
    (*(&raw mut BIG)).put(at, n)
}
/// Out of the table, its seal looked at; how long it was. The kernel is asked only after, with no lock held: until then nobody else
/// can be given the address.
unsafe fn take_big(at: usize) -> usize {
    let n = {
        let _held = take(&BIG_LOCK);
        let big = &mut *(&raw mut BIG);
        let n = big.find(at);
        big.take_off(at);
        n
    };
    if let Some((word, v)) = seal_big(at, n, KEY) {
        if *word != v {
            over();
        }
    }
    n
}
unsafe fn free_big(at: usize) {
    let n = take_big(at);
    k!(11, at, pages(n.max(1)) + PAGE);
}
/// A large piece made longer or shorter by moving its pages, not its bytes (mremap(2)).
unsafe fn grow_big(at: usize, n: usize) -> usize {
    let was = take_big(at);
    let (old, new) = (pages(was.max(1)), pages(n));
    let (mut to, mut now) = (at, n);
    if new < old {
        k!(11, at + new + PAGE, old - new);
        if k!(9, at + new, PAGE, 0, 0x32, -1isize, 0) < 0 {
            stop(b"phai-libr: a page of the heap was lost\n");
        }
    } else if new > old {
        let r = k!(25, at, old, new + PAGE, 1);
        if r < 0 {
            now = was; // it stays as it is
        } else {
            to = r as usize;
            if k!(10, to + new, PAGE, 0) < 0 {
                stop(b"phai-libr: a page of the heap was lost\n");
            }
            k!(11, at + old, PAGE); // the closed page that stood behind it
        }
    }
    if let Some((word, _)) = seal_big(at, was, KEY).filter(|_| now != was && to == at && new >= old) {
        *word = 0; // it becomes a part of the piece
    }
    if !put_big(to, now) {
        stop(b"phai-libr: the heap's own table is full\n");
    }
    if let Some((word, v)) = seal_big(to, now, KEY) {
        *word = v;
    }
    if now == n { to } else { 0 }
}

// ---- the names

#[cold]
unsafe fn none_left() -> P {
    set_errno(ENOMEM);
    null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn malloc(n: usize) -> P {
    if n <= LARGEST - 8 {
        let at = give(class_of(n + 8));
        if at != 0 {
            return at as P;
        }
    }
    let at = give_big(n, PAGE);
    if at == 0 { none_left() } else { at as P }
}
#[no_mangle]
pub unsafe extern "C" fn free(p: P) {
    if p.is_null() {
        return;
    }
    match whose(p as usize) {
        Some((z, i)) => free_small(z, i, p as usize),
        None => free_big(p as usize),
    }
}
#[no_mangle]
pub unsafe extern "C" fn calloc(a: usize, b: usize) -> P {
    let Some(n) = a.checked_mul(b) else { return none_left() };
    let p = malloc(n);
    // a mapping of its own is zero already
    if !p.is_null() && whose(p as usize).is_some() {
        crate::mem::memset(p, 0, n);
    }
    p
}
/// How many bytes a piece has for its owner.
unsafe fn has(at: usize) -> (usize, bool) {
    match whose(at) {
        Some((z, i)) => ((*z.slab(i)).size as usize - 8, true),
        None => {
            let _held = take(&BIG_LOCK);
            ((*(&raw const BIG)).find(at), false)
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn realloc(p: P, n: usize) -> P {
    if p.is_null() {
        return malloc(n);
    }
    let (had, small) = has(p as usize);
    if small && n <= had && (had <= 256 || n > had / 2) {
        return p;
    }
    if !small && n > LARGEST - 8 && n <= isize::MAX as usize - 2 * PAGE {
        let at = grow_big(p as usize, n);
        return if at == 0 { none_left() } else { at as P };
    }
    let q = malloc(n);
    if !q.is_null() {
        crate::mem::memcpy(q, p, had.min(n));
        free(p);
    }
    q
}
unsafe fn aligned(align: usize, n: usize) -> usize {
    if align <= 16 {
        return malloc(n) as usize;
    }
    if n <= LARGEST - 8 && align <= LARGEST {
        // a slab begins on its own size, so a piece whose size is a multiple of `align` lies on one
        for c in class_of((n + 8).max(align))..CLASSES {
            if size_of(c) % align == 0 && align <= if c < SMALL { 1 << 16 } else { BLOCK } {
                let at = give(c);
                if at != 0 {
                    return at;
                }
                break;
            }
        }
    }
    give_big(n, align.max(PAGE))
}
#[no_mangle]
pub unsafe extern "C" fn posix_memalign(out: *mut P, align: usize, n: usize) -> c_int {
    if !align.is_power_of_two() || align < 8 {
        return EINVAL;
    }
    let at = aligned(align, n);
    if at == 0 {
        return ENOMEM;
    }
    *out = at as P;
    0
}
#[no_mangle]
pub unsafe extern "C" fn aligned_alloc(align: usize, n: usize) -> P {
    if !align.is_power_of_two() {
        set_errno(EINVAL);
        return null_mut();
    }
    let at = aligned(align, n);
    if at == 0 { none_left() } else { at as P }
}
#[no_mangle]
pub unsafe extern "C" fn malloc_usable_size(p: P) -> usize {
    if p.is_null() { 0 } else { has(p as usize).0 }
}
