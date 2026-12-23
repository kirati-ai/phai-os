//! A table of values, each under a [`Key`] of an index and a generation, so a key kept after its value was taken out
//! never names the value that uses the index next.
//!
//! What a program can make the kernel keep many of (files, open files, pipes) is kept here, so two things hold:
//!
//! - **Growing can be refused.** Every piece of memory is asked for with `try_reserve`: when there is none, [`Slots::insert`]
//!   says so and the table is as it was.
//! - **No piece grows with the count.** The slots stand in pieces of one page, the pieces in lists of one page, and those in
//!   one list whose entries each stand for [`PER_LIST`] slots (43,520: it is 24 KiB long for 44 million values). Each value has
//!   memory of its own, given back when it is taken out.
//!
//! What stays when the values are gone is 16 bytes for each of the most there ever were at once: the generations, without
//! which an old key would work again. The free slots are a list through the slots themselves, so taking a value out never
//! needs memory.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;

/// Sorts `v` in place by `before` (whether the first belongs before the second), equal ones in any order. A heap sort: no memory,
/// no recursion, at most 2 n log2 n looks whatever the values. The standard library's sorts keep up to 4 KiB of buffer on the
/// stack (`sort`) or call themselves a level deeper for each halving (`sort_unstable`), and a kernel's stack is 16 KiB.
pub fn sort_in_place<T>(v: &mut [T], before: impl Fn(&T, &T) -> bool) {
    let sift = |v: &mut [T], mut at: usize, len: usize| {
        loop {
            let mut child = 2 * at + 1;
            if child >= len {
                return;
            }
            if child + 1 < len && before(&v[child], &v[child + 1]) {
                child += 1;
            }
            if !before(&v[at], &v[child]) {
                return;
            }
            v.swap(at, child);
            at = child;
        }
    };
    for at in (0..v.len() / 2).rev() {
        sift(v, at, v.len());
    }
    for len in (1..v.len()).rev() {
        v.swap(0, len);
        sift(v, 0, len);
    }
}

/// An index and its generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub index: u32,
    pub generation: u32,
}

struct Slot<T> {
    /// One value, in memory of its own.
    val: Option<Box<[T; 1]>>,
    generation: u32,
    /// The next free slot, when this one is free.
    next: u32,
}

type Piece<T> = Vec<Slot<T>>;

const PAGE: usize = 4096;
/// Slots in a piece, pieces in a list: as many as a page holds (256 of 16 bytes and 170 of 24 on a 64-bit machine).
const PER_PIECE: usize = PAGE / size_of::<Slot<u8>>();
const PIECES: usize = PAGE / size_of::<Piece<u8>>();
/// Slots each entry of the first list stands for.
pub const PER_LIST: usize = PER_PIECE * PIECES;
/// Bytes a value costs the table besides itself.
pub const SLOT_BYTES: usize = size_of::<Slot<u8>>();
/// No slot. The last index is never given, so it is free to say this.
const NIL: u32 = u32::MAX;

/// The table.
pub struct Slots<T> {
    lists: Vec<Vec<Piece<T>>>,
    /// Slots made, free ones too.
    made: usize,
    free: u32,
    len: usize,
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// `val` in memory of its own, or None when there is none (`Box::new` cannot say so).
fn boxed<T>(val: T) -> Option<Box<[T; 1]>> {
    let mut v = Vec::new();
    v.try_reserve_exact(1).ok()?;
    v.push(val);
    v.try_into().ok()
}

impl<T> Slots<T> {
    pub const fn new() -> Self {
        Slots { lists: Vec::new(), made: 0, free: NIL, len: 0 }
    }

    /// Values in the table.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn slot(&self, index: u32) -> Option<&Slot<T>> {
        let i = index as usize;
        self.lists.get(i / PER_LIST)?.get(i % PER_LIST / PER_PIECE)?.get(i % PER_PIECE)
    }

    fn slot_mut(&mut self, index: u32) -> Option<&mut Slot<T>> {
        let i = index as usize;
        self.lists.get_mut(i / PER_LIST)?.get_mut(i % PER_LIST / PER_PIECE)?.get_mut(i % PER_PIECE)
    }

    /// One slot more, free: None when memory is out, or every index is used.
    fn grow(&mut self) -> Option<u32> {
        let index = u32::try_from(self.made).ok().filter(|&i| i != NIL)?;
        let (list, piece) = (self.made / PER_LIST, self.made % PER_LIST / PER_PIECE);
        if list == self.lists.len() {
            let mut l = Vec::new();
            l.try_reserve_exact(PIECES).ok()?;
            self.lists.try_reserve(1).ok()?;
            self.lists.push(l);
        }
        // A list or a piece got when what came after it was refused is there, empty, for the next time.
        let pieces = self.lists.get_mut(list)?;
        if piece == pieces.len() {
            let mut p = Vec::new();
            p.try_reserve_exact(PER_PIECE).ok()?;
            pieces.push(p);
        }
        pieces.get_mut(piece)?.push(Slot { val: None, generation: 0, next: NIL });
        self.made += 1;
        Some(index)
    }

    /// Puts `val` in: its key, or None (`val` dropped, the table as it was) when memory is out or 2^32 - 1 slots are used.
    /// The index freed last is used first.
    pub fn insert(&mut self, val: T) -> Option<Key> {
        let val = boxed(val)?;
        let index = if self.free == NIL { self.grow()? } else { self.free };
        let slot = self.slot_mut(index)?;
        slot.val = Some(val);
        let generation = slot.generation;
        // Of a slot just made: none, as the list was empty.
        self.free = core::mem::replace(&mut slot.next, NIL);
        self.len += 1;
        Some(Key { index, generation })
    }

    pub fn get(&self, k: Key) -> Option<&T> {
        let s = self.slot(k.index)?;
        if s.generation == k.generation { s.val.as_ref().map(|v| &v[0]) } else { None }
    }

    pub fn get_mut(&mut self, k: Key) -> Option<&mut T> {
        let s = self.slot_mut(k.index)?;
        if s.generation == k.generation { s.val.as_mut().map(|v| &mut v[0]) } else { None }
    }

    pub fn contains(&self, k: Key) -> bool {
        self.get(k).is_some()
    }

    /// Takes the value out; the slot's generation moves on. A slot whose generation would wrap is never used again, so no
    /// key can ever name two values.
    pub fn remove(&mut self, k: Key) -> Option<T> {
        let free = self.free;
        let s = self.slot_mut(k.index)?;
        if s.generation != k.generation {
            return None;
        }
        let [v] = *s.val.take()?;
        if let Some(g) = s.generation.checked_add(1) {
            s.generation = g;
            s.next = free;
            self.free = k.index;
        }
        self.len -= 1;
        Some(v)
    }

    /// Every value with its key, by index. It looks at every slot ever made, free ones too.
    pub fn iter(&self) -> impl Iterator<Item = (Key, &T)> {
        self.lists.iter().flatten().flatten().enumerate().filter_map(|(i, s)| {
            Some((Key { index: i as u32, generation: s.generation }, &s.val.as_ref()?[0]))
        })
    }
}
