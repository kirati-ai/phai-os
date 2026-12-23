//! What the checker keeps of a whole disk, in as much memory as the machine gives it: a table over the numbers `lo..hi` (blocks,
//! inodes), in pages taken when something is first put in them. When the pages are used up, or the heap has no more, the
//! highest one goes and `hi` comes down to it: what is left is whole, and the rest is another round's.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::{Error, Result};

const PAGE: usize = 4096;
/// What a page takes of the heap with its place in the map.
pub(crate) const PAGE_BYTES: usize = PAGE + 64;

pub(crate) struct Table {
    pages: BTreeMap<u64, Vec<u8>>,
    lo: u64,
    hi: u64,
    /// How many numbers a page holds.
    per: u64,
    most: usize,
}

impl Table {
    /// One bit for each number.
    pub fn bits(lo: u64, hi: u64, most: usize) -> Table {
        Table { pages: BTreeMap::new(), lo, hi, per: PAGE as u64 * 8, most: most.max(1) }
    }

    /// `size` bytes for each number, a power of two.
    pub fn slots(lo: u64, hi: u64, size: usize, most: usize) -> Table {
        Table { pages: BTreeMap::new(), lo, hi, per: (PAGE / size) as u64, most: most.max(1) }
    }

    pub fn lo(&self) -> u64 {
        self.lo
    }

    /// Where the table ends by now: all below has everything that was put in.
    pub fn hi(&self) -> u64 {
        self.hi
    }

    /// Ends the table at `hi`, when that is lower.
    pub fn cut(&mut self, hi: u64) {
        self.hi = self.hi.min(hi);
        while self.pages.last_key_value().is_some_and(|(&k, _)| k * self.per >= self.hi) {
            self.pages.pop_last();
        }
    }

    /// The page of number `n`, made when it is not there; None when `n` is not in the table (any more).
    fn page(&mut self, n: u64) -> Result<Option<&mut Vec<u8>>> {
        if n < self.lo || n >= self.hi {
            return Ok(None);
        }
        let k = n / self.per;
        if !self.pages.contains_key(&k) {
            let mut p = Vec::new();
            if self.pages.len() >= self.most || p.try_reserve_exact(PAGE).is_err() {
                match self.pages.last_key_value() {
                    None => return Err(Error::NoMemory),
                    Some((&last, _)) if last < k => {
                        self.hi = k * self.per;
                        return Ok(None);
                    }
                    Some((&last, _)) => {
                        self.hi = last * self.per;
                        p = self.pages.pop_last().map(|x| x.1).unwrap_or_default();
                        p.clear();
                    }
                }
            }
            p.resize(PAGE, 0);
            self.pages.insert(k, p);
        }
        Ok(self.pages.get_mut(&k))
    }

    /// Puts number `n` in; whether it was there before. One not in the table was not.
    pub fn set(&mut self, n: u64) -> Result<bool> {
        self.set_run(n, 1).map(|d| d.is_some())
    }

    /// Puts `s..s + len` in; gives the first that was there before.
    pub fn set_run(&mut self, s: u64, len: u64) -> Result<Option<u64>> {
        let (mut n, end) = (s.max(self.lo), s.saturating_add(len).min(self.hi));
        let per = self.per;
        let mut twice = None;
        while n < end {
            let Some(p) = self.page(n)? else { return Ok(twice) };
            let stop = end.min((n / per + 1) * per);
            while n < stop {
                let (at, bit) = ((n % per / 8) as usize, n % 8);
                if bit == 0 && stop - n >= 8 && p[at] == 0 {
                    p[at] = 0xff;
                    n += 8;
                    continue;
                }
                if p[at] & 1 << bit != 0 && twice.is_none() {
                    twice = Some(n);
                }
                p[at] |= 1 << bit;
                n += 1;
            }
        }
        Ok(twice)
    }

    pub fn has(&self, n: u64) -> bool {
        self.pages.get(&(n / self.per)).is_some_and(|p| p[(n % self.per / 8) as usize] & 1 << (n % 8) != 0)
    }

    /// Copies the bits from number `n` on, a multiple of 8, into `out`.
    pub fn copy_bits(&self, n: u64, out: &mut [u8]) {
        for (n, o) in (n..).step_by(8).zip(out) {
            *o = self.pages.get(&(n / self.per)).map_or(0, |p| p[(n % self.per / 8) as usize]);
        }
    }

    /// The slot of number `n` to change; None when it is not in the table.
    pub fn slot(&mut self, n: u64) -> Result<Option<&mut [u8]>> {
        let per = self.per;
        let size = PAGE / per as usize;
        let at = (n % per) as usize * size;
        Ok(self.page(n)?.map(|p| &mut p[at..at + size]))
    }

    /// The slot of number `n`; None when nothing was put in it.
    pub fn slot_at(&self, n: u64) -> Option<&[u8]> {
        let size = PAGE / self.per as usize;
        let at = (n % self.per) as usize * size;
        self.pages.get(&(n / self.per)).map(|p| &p[at..at + size])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_put_in_once() {
        let mut t = Table::bits(100, 1 << 20, 64);
        assert_eq!(t.set_run(90, 20), Ok(None));
        assert!(!t.has(99) && t.has(100) && t.has(109) && !t.has(110));
        assert_eq!(t.set_run(105, 1), Ok(Some(105)));
        assert_eq!(t.set_run(110, 100_000), Ok(None));
        assert_eq!(t.set_run(0, 1 << 20), Ok(Some(100)));
        assert_eq!(t.set_run((1 << 20) - 1, u64::MAX), Ok(Some((1 << 20) - 1)));
        assert_eq!(t.set(1 << 20), Ok(false));
        assert!((100..1 << 20).all(|n| t.has(n)) && !t.has(1 << 20));
        let mut b = [0; 3];
        t.copy_bits(96, &mut b);
        assert_eq!(b, [0xf0, 0xff, 0xff]);
    }

    #[test]
    fn a_full_table_ends_lower_and_what_is_left_is_whole() {
        let page = PAGE as u64 * 8;
        let mut t = Table::bits(0, 100 * page, 2);
        // The second page goes for the fourth's sake? No: the highest is another round's.
        assert_eq!((t.set(page), t.set(3 * page), t.hi()), (Ok(false), Ok(false), 100 * page));
        assert_eq!((t.set(5 * page), t.hi()), (Ok(false), 5 * page));
        assert_eq!((t.set(2 * page + 7), t.hi()), (Ok(false), 3 * page));
        assert_eq!((t.set(0), t.hi()), (Ok(false), 2 * page));
        assert!(t.has(0) && t.has(page) && !t.has(2 * page + 7) && !t.has(3 * page));
        t.cut(page + 5);
        assert!(t.hi() == page + 5 && t.has(page));
        t.cut(page);
        assert!(!t.has(page) && t.has(0));
        let mut s = Table::slots(512, 4096, 8, 1);
        s.slot(600).unwrap().unwrap()[7] = 9;
        assert_eq!((s.slot_at(600).map(|x| x[7]), s.slot_at(2000)), (Some(9), None));
        assert!(s.slot(1024).unwrap().is_none() && s.slot(511).unwrap().is_none() && s.hi() == 1024);
    }
}
