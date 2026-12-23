//! Lists that never ask for more than a page at once, for what a disk can make long: the kernel's heap gives no large piece
//! when memory is short, and a list that cannot be told no would stop the kernel (docs/kernel-desk-review.md, L24). The one
//! list that grows larger, 24 bytes for each page of values, can be refused too: every way in answers [`Error::NoMemory`].

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::{Error, Result};

const PAGE: usize = 4096;

/// Values in the order they were put in, in pieces of a page.
pub(crate) struct List<T> {
    /// Every piece but the last is full; none is empty.
    pieces: Vec<Vec<T>>,
}

impl<T: Copy> List<T> {
    /// Values in a piece.
    const PER: usize = PAGE / size_of::<T>();

    pub const fn new() -> Self {
        List { pieces: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.pieces.last().map_or(0, |l| (self.pieces.len() - 1) * Self::PER + l.len())
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    pub fn get(&self, i: usize) -> Option<&T> {
        self.pieces.get(i / Self::PER)?.get(i % Self::PER)
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> + Clone {
        self.pieces.iter().flatten()
    }

    /// Puts `v` last. On an error nothing changed.
    pub fn push(&mut self, v: T) -> Result<()> {
        if let Some(l) = self.pieces.last_mut().filter(|l| l.len() < Self::PER) {
            if l.len() == l.capacity() {
                l.try_reserve_exact(l.len().min(Self::PER - l.len())).map_err(|_| Error::NoMemory)?;
            }
            l.push(v);
            return Ok(());
        }
        self.pieces.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let mut l = Vec::new();
        l.try_reserve_exact(4.min(Self::PER)).map_err(|_| Error::NoMemory)?;
        l.push(v);
        self.pieces.push(l);
        Ok(())
    }

    /// Takes the last one out.
    pub fn pop(&mut self) -> Option<T> {
        let v = self.pieces.last_mut()?.pop();
        if self.pieces.last().is_some_and(Vec::is_empty) {
            self.pieces.pop();
        }
        v
    }

    /// Keeps the first `n`.
    pub fn truncate(&mut self, n: usize) {
        let pieces = n.div_ceil(Self::PER);
        if pieces > self.pieces.len() {
            return;
        }
        self.pieces.truncate(pieces);
        if let Some(l) = self.pieces.last_mut().filter(|_| n % Self::PER != 0) {
            l.truncate(n % Self::PER);
        }
    }

    pub fn clear(&mut self) {
        self.pieces.clear();
    }

    /// The first place for which `before` is false; it is true for all those in front (as a slice's).
    pub fn partition_point(&self, mut before: impl FnMut(&T) -> bool) -> usize {
        let k = self.pieces.partition_point(|p| p.last().is_some_and(&mut before));
        self.pieces.get(k).map_or(self.len(), |p| k * Self::PER + p.partition_point(before))
    }
}

impl<T: Copy + PartialEq> PartialEq for List<T> {
    fn eq(&self, other: &Self) -> bool {
        self.pieces == other.pieces
    }
}

/// Runs of blocks by their first: puts `len` blocks from `s` among them, false when they lie over one that is there.
pub(crate) fn lay(runs: &mut BTreeMap<u64, u64>, s: u64, len: u64) -> bool {
    let Some(end) = s.checked_add(len) else { return false };
    let before = runs.range(..=s).next_back().is_none_or(|(&a, &n)| a + n <= s && a != s);
    let after = runs.range(s..).next().is_none_or(|(&a, _)| end <= a);
    if before && after {
        runs.insert(s, len);
    }
    before && after
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_as_a_vec() {
        let (mut l, mut v) = (List::new(), Vec::new());
        assert!(l.is_empty() && l.len() == 0 && l.partition_point(|_| true) == 0);
        for i in 0..3000u64 {
            l.push([i, i]).unwrap();
            v.push([i, i]);
            assert_eq!(l.len(), v.len());
        }
        assert!(l.iter().eq(&v) && l.pieces.iter().all(|p| p.capacity() * 16 <= PAGE));
        for x in [0, 1, 255, 256, 257, 512, 2999, 3000, 9000] {
            assert_eq!(l.partition_point(|a| a[0] < x), v.partition_point(|a| a[0] < x), "{x}");
            assert_eq!(l.get(x as usize), v.get(x as usize));
        }
        for n in [5000, 3000, 2561, 2560, 2559, 257, 256, 255, 1, 0] {
            l.truncate(n);
            v.truncate(n);
            assert!(l.len() == v.len() && l.iter().eq(&v), "{n}");
            assert!(l.pieces.iter().all(|p| !p.is_empty()));
        }
        l.push([7, 7]).unwrap();
        assert_eq!(l.get(0), Some(&[7, 7]));
    }

    #[test]
    fn runs_do_not_lie_over_each_other() {
        let mut m = BTreeMap::new();
        assert!(lay(&mut m, 10, 5) && lay(&mut m, 15, 1) && lay(&mut m, 5, 5));
        for (s, n) in [(10, 5), (10, 1), (14, 1), (4, 2), (0, 100), (15, 1), (u64::MAX, 2)] {
            assert!(!lay(&mut m, s, n), "{s} {n}");
        }
        assert!(lay(&mut m, 16, u64::MAX - 16) && m.len() == 4);
    }
}
