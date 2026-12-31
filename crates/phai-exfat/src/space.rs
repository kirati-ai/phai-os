//! The disk's bytes: a cache of the FAT and of folders, the allocation bitmap (7.1) in memory, and files' clusters as rows.

use crate::entry::Stream;
use crate::{BlockDevice, Error, Geometry, Result, u32_at};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec;
use alloc::vec::Vec;

/// The end of a chain (4.1).
pub const END: u32 = 0xFFFF_FFFF;
/// Blocks of folders and FAT kept.
const CACHE: usize = 2048;

/// Rows of clusters, (first, count), in a file's order.
pub type Rows = Vec<(u32, u32)>;

struct Block {
    b: Box<[u8]>,
    dirty: bool,
}

/// One region in blocks, written back at [`Region::write_out`] or never: what is not to be there early stays until then.
struct Region {
    at: u64,
    len: u64,
    block: usize,
    kept: BTreeMap<u64, Block>,
    dirty: usize,
    /// Blocks of clusters just taken: written before anything leads to them.
    fresh: BTreeSet<u64>,
}

impl Region {
    fn new(at: u64, len: u64, block: usize) -> Region {
        Region { at, len, block, kept: BTreeMap::new(), dirty: 0, fresh: BTreeSet::new() }
    }

    fn get(&mut self, d: &mut impl BlockDevice, n: u64) -> Result<&mut Block> {
        if !self.kept.contains_key(&n) {
            // Clean ones go when there are many; a block that waits to be written never does.
            if self.kept.len() - self.dirty >= CACHE {
                self.kept.retain(|_, b| b.dirty);
            }
            let at = n * self.block as u64;
            let mut b = vec![0u8; self.block.min(self.len.saturating_sub(at) as usize)].into_boxed_slice();
            d.read(self.at + at, &mut b)?;
            self.kept.insert(n, Block { b, dirty: false });
        }
        self.kept.get_mut(&n).ok_or(Error::Io)
    }

    fn read(&mut self, d: &mut impl BlockDevice, mut at: u64, mut out: &mut [u8]) -> Result<()> {
        while !out.is_empty() {
            let (n, from) = (at / self.block as u64, (at % self.block as u64) as usize);
            let b = &self.get(d, n)?.b;
            let k = out.len().min(b.len().saturating_sub(from));
            if k == 0 {
                return Err(Error::Corrupt("a place outside the volume"));
            }
            let (now, rest) = out.split_at_mut(k);
            now.copy_from_slice(&b[from..from + k]);
            (out, at) = (rest, at + k as u64);
        }
        Ok(())
    }

    fn write(&mut self, d: &mut impl BlockDevice, mut at: u64, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let (n, from) = (at / self.block as u64, (at % self.block as u64) as usize);
            let b = self.get(d, n)?;
            let k = data.len().min(b.b.len().saturating_sub(from));
            if k == 0 {
                return Err(Error::Corrupt("a place outside the volume"));
            }
            b.b[from..from + k].copy_from_slice(&data[..k]);
            let new = !core::mem::replace(&mut b.dirty, true);
            self.dirty += usize::from(new);
            (data, at) = (&data[k..], at + k as u64);
        }
        Ok(())
    }

    fn write_fresh(&mut self, d: &mut impl BlockDevice) -> Result<()> {
        while let Some(&n) = self.fresh.first() {
            if let Some(b) = self.kept.get_mut(&n).filter(|b| b.dirty) {
                d.write(self.at + n * self.block as u64, &b.b)?;
                b.dirty = false;
                self.dirty -= 1;
            }
            self.fresh.remove(&n);
        }
        Ok(())
    }

    fn write_out(&mut self, d: &mut impl BlockDevice) -> Result<()> {
        for (n, b) in self.kept.iter_mut().filter(|(_, b)| b.dirty) {
            d.write(self.at + n * self.block as u64, &b.b)?;
            b.dirty = false;
            self.dirty -= 1;
        }
        Ok(())
    }

    /// `len` bytes at `at` are nothing any more: not written, not remembered.
    fn forget(&mut self, at: u64, len: u64) {
        let (a, b) = (at / self.block as u64, (at + len).div_ceil(self.block as u64));
        while let Some(n) = self.kept.range(a..b).next().map(|(n, _)| *n) {
            self.fresh.remove(&n);
            if self.kept.remove(&n).is_some_and(|b| b.dirty) {
                self.dirty -= 1;
            }
        }
    }

    /// `len` bytes at `at`, whole blocks, are zeros from now.
    fn zero(&mut self, at: u64, len: u64) {
        self.forget(at, len);
        for n in at / self.block as u64..(at + len) / self.block as u64 {
            self.kept.insert(n, Block { b: vec![0u8; self.block].into_boxed_slice(), dirty: true });
            self.fresh.insert(n);
            self.dirty += 1;
        }
    }
}

pub struct Space<D> {
    pub d: D,
    pub g: Geometry,
    fat: Region,
    folders: Region,
    /// One bit a cluster, 1: in use.
    bits: Vec<u8>,
    bits_at: Rows,
    changed: BTreeSet<u32>,
    pub free: u32,
    /// Where to look for free ones next.
    next: u32,
    /// Given back, and not free before no entry on the disk names them.
    leaving: Rows,
    /// Words of the FAT to be written only after the folders are: a shorter file's new end, the root's next cluster.
    late: BTreeMap<u32, u32>,
}

impl<D: BlockDevice> Space<D> {
    pub fn new(d: D, g: Geometry) -> Space<D> {
        let one = (g.cluster as usize).min(4096);
        let heap = u64::from(g.clusters) * u64::from(g.cluster);
        // The second FAT (TexFAT) is the one in use when the flag says so (3.1.13.1).
        let active = if g.fats == 2 && g.flags & 1 != 0 { g.fat + g.fat_len } else { g.fat };
        Space {
            d,
            fat: Region::new(active, g.fat_len, 4096),
            folders: Region::new(g.heap, heap, one),
            g,
            bits: Vec::new(),
            bits_at: Vec::new(),
            changed: BTreeSet::new(),
            free: 0,
            next: 0,
            leaving: Vec::new(),
            late: BTreeMap::new(),
        }
    }

    pub fn bitmap(&mut self, s: &Stream) -> Result<()> {
        let need = u64::from(self.g.clusters).div_ceil(8);
        if need > crate::BITMAP_MOST {
            return Err(Error::TooLarge);
        }
        if s.size < need {
            return Err(Error::NotExfat("the length of its bitmap"));
        }
        let rows = self.rows(&Stream { size: need, ..*s })?;
        let mut bits = vec![0u8; need as usize];
        self.bytes(&rows, 0, &mut bits)?;
        let used: u32 = bits.iter().map(|b| b.count_ones()).sum();
        // Bits past the last cluster count for nothing.
        let past = (need * 8 - u64::from(self.g.clusters)) as u32;
        let over = if past == 0 { 0 } else { (bits[need as usize - 1] >> (8 - past)).count_ones() };
        (self.bits, self.bits_at, self.free) = (bits, rows, self.g.clusters - (used - over));
        Ok(())
    }

    fn next_of(&mut self, c: u32) -> Result<u32> {
        if let Some(to) = self.late.get(&c) {
            return Ok(*to);
        }
        let mut b = [0u8; 4];
        self.fat.read(&mut self.d, u64::from(c) * 4, &mut b)?;
        Ok(u32_at(&b, 0))
    }

    fn link(&mut self, c: u32, to: u32) -> Result<()> {
        self.late.remove(&c);
        self.fat.write(&mut self.d, u64::from(c) * 4, &to.to_le_bytes())
    }

    /// The clusters of a file, no more than its size takes: a chain that goes round, or ends early, is told.
    pub fn rows(&mut self, s: &Stream) -> Result<Rows> {
        let need = self.g.span(s.size);
        if need == 0 {
            return Ok(Vec::new());
        }
        if need > u64::from(self.g.clusters) || !self.g.is_cluster(s.first) {
            return Err(Error::Corrupt("a file larger than the disk, or outside it"));
        }
        if s.row {
            return if u64::from(s.first - 2) + need <= u64::from(self.g.clusters) {
                Ok(vec![(s.first, need as u32)])
            } else {
                Err(Error::Corrupt("a file that goes past the end of the disk"))
            };
        }
        self.chain(s.first, need).and_then(|(r, n)| if n == need { Ok(r) } else { Err(Error::Corrupt("a chain that ends early")) })
    }

    /// A chain from `c`, `most` clusters of it at the most, and how many it has.
    pub fn chain(&mut self, mut c: u32, most: u64) -> Result<(Rows, u64)> {
        let (mut rows, mut n) = (Rows::new(), 0u64);
        while n < most {
            if !self.g.is_cluster(c) {
                return Err(Error::Corrupt("a chain that leaves the disk"));
            }
            add(&mut rows, c, 1);
            n += 1;
            let to = self.next_of(c)?;
            if to == END {
                break;
            }
            c = to;
        }
        Ok((rows, n))
    }

    fn is_used(&self, c: u32) -> bool {
        self.bits.get((c - 2) as usize / 8).is_some_and(|b| b >> ((c - 2) % 8) & 1 != 0)
    }

    fn mark(&mut self, c: u32, used: bool) {
        let (i, bit) = ((c - 2) as usize / 8, 1u8 << ((c - 2) % 8));
        self.bits[i] = if used { self.bits[i] | bit } else { self.bits[i] & !bit };
        self.changed.insert((i / 4096) as u32);
        if used { self.free -= 1 } else { self.free += 1 }
    }

    /// `n` free clusters, marked as used: right after `after` when it can be, else where the last ones were found, in as few rows as that gives.
    pub fn take(&mut self, n: u64, after: Option<u32>) -> Result<Rows> {
        if n > u64::from(self.free) {
            // Those that leave are free after a sync; the caller makes one and asks again.
            return Err(Error::NoSpace);
        }
        let mut rows = Rows::new();
        let mut left = n;
        if let Some(a) = after {
            let mut c = a + 1;
            while left > 0 && self.g.is_cluster(c) && !self.is_used(c) {
                self.mark(c, true);
                add(&mut rows, c, 1);
                (c, left) = (c + 1, left - 1);
            }
        }
        let (mut i, mut looked) = (self.next % self.g.clusters, 0u64);
        while left > 0 {
            // Eight that are used are passed at once.
            if i % 8 == 0 && self.bits[i as usize / 8] == 0xFF && i + 8 <= self.g.clusters {
                i += 8;
                looked += 8;
            } else {
                if !self.is_used(i + 2) {
                    self.mark(i + 2, true);
                    add(&mut rows, i + 2, 1);
                    left -= 1;
                }
                i += 1;
                looked += 1;
            }
            if i >= self.g.clusters {
                i = 0;
            }
            if looked > u64::from(self.g.clusters) + 8 {
                self.undo(&rows);
                return Err(Error::Corrupt("the count of free clusters"));
            }
        }
        self.next = rows.last().map_or(self.next, |r| r.0 - 2 + r.1);
        Ok(rows)
    }

    /// Rows just taken that nothing names.
    pub fn undo(&mut self, rows: &Rows) {
        for &(c, n) in rows {
            (c..c + n).for_each(|c| self.mark(c, false));
        }
    }

    /// Gives clusters back, free after the next sync. One that was free already belongs to nobody, or to two: told, nothing given.
    pub fn give(&mut self, rows: &[(u32, u32)], folder: bool) -> Result<()> {
        if rows.iter().any(|&(c, n)| (c..c + n).any(|c| !self.is_used(c))) {
            return Err(Error::Corrupt("a file on clusters that are free"));
        }
        if folder {
            for &(c, n) in rows {
                self.folders.forget(self.g.place(c) - self.g.heap, u64::from(n) * u64::from(self.g.cluster));
            }
        }
        self.leaving.extend_from_slice(rows);
        Ok(())
    }

    /// `c` leads to `to`, or is an end, once the folders say so too.
    pub fn link_late(&mut self, c: u32, to: u32) {
        self.late.insert(c, to);
    }

    pub fn is_late(&self, c: u32) -> bool {
        self.late.contains_key(&c)
    }

    pub fn leaves(&self) -> bool {
        !self.leaving.is_empty()
    }

    /// The FAT made to say these rows, one after another.
    pub fn link_rows(&mut self, rows: &[(u32, u32)]) -> Result<()> {
        for (i, &(c, n)) in rows.iter().enumerate() {
            for k in c..c + n - 1 {
                self.link(k, k + 1)?;
            }
            self.link(c + n - 1, rows.get(i + 1).map_or(END, |r| r.0))?;
        }
        Ok(())
    }

    /// Where byte `at` of the rows is, and how many follow it there.
    fn find(&self, rows: &Rows, at: u64) -> Option<(u64, u64)> {
        let one = u64::from(self.g.cluster);
        let mut from = 0u64;
        for &(c, n) in rows {
            let len = u64::from(n) * one;
            if at < from + len {
                return Some((self.g.place(c) + at - from, from + len - at));
            }
            from += len;
        }
        None
    }

    /// Bytes of a folder; written ones wait for the sync's second step.
    pub fn folder(&mut self, rows: &Rows, mut at: u64, mut out: &mut [u8]) -> Result<()> {
        while !out.is_empty() {
            let (p, left) = self.find(rows, at).ok_or(Error::Corrupt("a folder that ends early"))?;
            let k = (out.len() as u64).min(left) as usize;
            let (now, rest) = out.split_at_mut(k);
            self.folders.read(&mut self.d, p - self.g.heap, now)?;
            (out, at) = (rest, at + k as u64);
        }
        Ok(())
    }

    pub fn write_folder(&mut self, rows: &Rows, mut at: u64, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let (p, left) = self.find(rows, at).ok_or(Error::Corrupt("a folder that ends early"))?;
            let k = (data.len() as u64).min(left) as usize;
            self.folders.write(&mut self.d, p - self.g.heap, &data[..k])?;
            (data, at) = (&data[k..], at + k as u64);
        }
        Ok(())
    }

    /// New clusters of a folder: empty.
    pub fn empty(&mut self, rows: &Rows) {
        for &(c, n) in rows {
            self.folders.zero(self.g.place(c) - self.g.heap, u64::from(n) * u64::from(self.g.cluster));
        }
    }

    /// Bytes of a file, straight from the disk.
    pub fn bytes(&mut self, rows: &Rows, mut at: u64, mut out: &mut [u8]) -> Result<()> {
        let s = self.g.sector as usize;
        while !out.is_empty() {
            let (p, left) = self.find(rows, at).ok_or(Error::Corrupt("a file that ends early"))?;
            let k = (out.len() as u64).min(left) as usize;
            let into = (p % s as u64) as usize;
            let k = if into != 0 || k < s {
                let k = k.min(s - into);
                let mut one = vec![0u8; s];
                self.d.read(p - into as u64, &mut one)?;
                out[..k].copy_from_slice(&one[into..into + k]);
                k
            } else {
                let k = k / s * s;
                self.d.read(p, &mut out[..k])?;
                k
            };
            (out, at) = (&mut out[k..], at + k as u64);
        }
        Ok(())
    }

    /// `data` None: `len` zeros.
    pub fn write_bytes(&mut self, rows: &Rows, mut at: u64, data: Option<&[u8]>, mut len: u64) -> Result<()> {
        let s = self.g.sector as usize;
        let zeros = if data.is_none() { vec![0u8; 65536] } else { Vec::new() };
        let mut data = data;
        while len > 0 {
            let (p, left) = self.find(rows, at).ok_or(Error::Corrupt("a file that ends early"))?;
            let now = data.unwrap_or(&zeros);
            let k = len.min(left).min(now.len() as u64) as usize;
            let into = (p % s as u64) as usize;
            let k = if into != 0 || k < s {
                let k = k.min(s - into);
                let mut one = vec![0u8; s];
                self.d.read(p - into as u64, &mut one)?;
                one[into..into + k].copy_from_slice(&now[..k]);
                self.d.write(p - into as u64, &one)?;
                k
            } else {
                let k = k / s * s;
                self.d.write(p, &now[..k])?;
                k
            };
            data = data.map(|d| &d[k..]);
            (at, len) = (at + k as u64, len - k as u64);
        }
        Ok(())
    }

    fn write_bits(&mut self) -> Result<()> {
        let rows = core::mem::take(&mut self.bits_at);
        let mut r = Ok(());
        while let Some(&n) = self.changed.first() {
            let from = n as usize * 4096;
            let part = self.bits[from..self.bits.len().min(from + 4096)].to_vec();
            r = self.write_bytes(&rows, from as u64, Some(&part), part.len() as u64);
            if r.is_err() {
                break;
            }
            self.changed.remove(&n);
        }
        self.bits_at = rows;
        r
    }

    /// Everything written, in the order a pulled stick can bear: what is taken, then the folders, then what is given back.
    pub fn sync(&mut self) -> Result<()> {
        self.fat.write_out(&mut self.d)?;
        self.write_bits()?;
        self.folders.write_fresh(&mut self.d)?;
        self.d.flush()?;
        if self.folders.dirty > 0 {
            self.folders.write_out(&mut self.d)?;
            self.d.flush()?;
        }
        if !self.late.is_empty() || !self.leaving.is_empty() {
            for (c, to) in core::mem::take(&mut self.late) {
                self.link(c, to)?;
            }
            self.fat.write_out(&mut self.d)?;
            let gone = core::mem::take(&mut self.leaving);
            for &(c, n) in &gone {
                for c in c..c + n {
                    if self.is_used(c) {
                        self.mark(c, false);
                    }
                }
            }
            self.write_bits()?;
            self.d.flush()?;
        }
        Ok(())
    }
}

/// One more row at the end, as part of the last when it goes on from there.
pub fn add(rows: &mut Rows, c: u32, n: u32) {
    match rows.last_mut() {
        Some(r) if r.0 + r.1 == c => r.1 += n,
        _ => rows.push((c, n)),
    }
}
