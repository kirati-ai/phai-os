//! Directories (the specification's section 6): 32-byte slots in the fixed root (FAT12/16) or in a cluster
//! chain, read through the sector cache; an index of names and free slots kept per directory.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use crate::name::{self, Lfn};
use crate::{BlockDevice, DIR_CACHE, Entry, Error, FatType, Fs, Loc, MAX_DIR_ENTRIES, Result, Timestamp};

/// One entry found by a scan: its slots `first..=slot`, the short entry, and its long name if it had one.
pub(crate) struct Raw {
    pub first: u32,
    pub slot: u32,
    pub e: [u8; 32],
    pub long: Option<Vec<u16>>,
}

pub(crate) enum Scan {
    Item(Raw),
    /// No more entries; the slot where the end mark is (or the directory's size).
    End(u32),
}

/// A directory's names (long and 8.3, folded) to their slots, its 8.3 names, its free slots and its end.
#[derive(Default)]
pub(crate) struct DirIndex {
    pub names: BTreeMap<Vec<u16>, (u32, u32)>,
    pub shorts: BTreeMap<[u8; 11], u32>,
    pub free: BTreeSet<u32>,
    pub end: u32,
    /// Units of UTF-16 in all of `names`.
    units: usize,
}

impl DirIndex {
    /// What it takes in memory, at the most: a name's list and its places in the maps, half-full nodes counted.
    fn bytes(&self) -> usize {
        self.units * 3 + self.names.len() * 128 + self.shorts.len() * 48 + self.free.len() * 16
    }
}

/// How many free slots a search for a run looks at before it adds at the end instead.
const FREE_LOOK: usize = 4096;

pub(crate) fn keys(long: Option<&[u16]>, e: &[u8]) -> Vec<Vec<u16>> {
    let mut k = Vec::with_capacity(2);
    if let Some(l) = long {
        k.push(name::fold(l.iter().copied()));
    }
    let s = name::fold_str(&name::short_display(e, false));
    if !k.contains(&s) {
        k.push(s);
    }
    k
}

fn short_of(e: &[u8]) -> [u8; 11] {
    let mut s = [0u8; 11];
    s.copy_from_slice(&e[..11]);
    s
}

impl<D: BlockDevice> Fs<D> {
    pub(crate) fn cluster_of(&self, e: &[u8]) -> u32 {
        let lo = u32::from(u16::from_le_bytes([e[26], e[27]]));
        if self.g.fat_type == FatType::Fat32 {
            lo | u32::from(u16::from_le_bytes([e[20], e[21]])) << 16
        } else {
            lo
        }
    }

    pub(crate) fn set_cluster(&self, e: &mut [u8], c: u32) {
        e[26..28].copy_from_slice(&(c as u16).to_le_bytes());
        let hi = if self.g.fat_type == FatType::Fat32 { (c >> 16) as u16 } else { 0 };
        e[20..22].copy_from_slice(&hi.to_le_bytes());
    }

    /// How many slots directory `dir` has now.
    pub(crate) fn capacity(&mut self, dir: u32) -> Result<u32> {
        if dir == 0 {
            return Ok(self.g.root_entries);
        }
        let lim = self.g.max_dir_clusters();
        let per = self.g.cluster_bytes() / 32;
        let len = self.chain(dir, lim)?.len;
        Ok((len * per).min(MAX_DIR_ENTRIES))
    }

    fn slot_place(&mut self, dir: u32, slot: u32) -> Result<Option<(u64, usize)>> {
        let bps = u64::from(self.g.bytes_per_sector);
        let off = u64::from(slot) * 32;
        if dir == 0 {
            if slot >= self.g.root_entries {
                return Ok(None);
            }
            return Ok(Some((u64::from(self.g.first_root_sector) + off / bps, (off % bps) as usize)));
        }
        if slot >= MAX_DIR_ENTRIES {
            return Ok(None);
        }
        let cb = u64::from(self.g.cluster_bytes());
        let lim = self.g.max_dir_clusters();
        let Some((c, _)) = self.chain(dir, lim)?.run((off / cb) as u32) else {
            return Ok(None);
        };
        Ok(Some((self.g.cluster_sector(c) + (off % cb) / bps, (off % bps) as usize)))
    }

    pub(crate) fn read_slot(&mut self, dir: u32, slot: u32) -> Result<Option<[u8; 32]>> {
        let Some((s, at)) = self.slot_place(dir, slot)? else { return Ok(None) };
        let (sec, base) = self.meta_slot(s)?;
        let at = base + at;
        let mut e = [0u8; 32];
        e.copy_from_slice(&sec.data[at..at + 32]);
        Ok(Some(e))
    }

    pub(crate) fn write_slot(&mut self, dir: u32, slot: u32, e: &[u8; 32]) -> Result<()> {
        let Some((s, at)) = self.slot_place(dir, slot)? else {
            return Err(Error::Corrupt("directory slot past the directory's end"));
        };
        let (sec, base) = self.meta_slot(s)?;
        let at = base + at;
        sec.data[at..at + 32].copy_from_slice(e);
        sec.dirty = true;
        Ok(())
    }

    /// The next entry from slot `from` on: free slots, volume labels, broken short names and orphaned long-name
    /// pieces skipped; `.` and `..` given.
    pub(crate) fn scan(&mut self, dir: u32, from: u32) -> Result<Scan> {
        let cap = self.capacity(dir)?;
        let mut lfn: Option<Lfn> = None;
        let mut slot = from;
        while slot < cap {
            let Some(e) = self.read_slot(dir, slot)? else { break };
            if e[0] == 0 {
                return Ok(Scan::End(slot));
            }
            if e[0] == 0xE5 {
                lfn = None;
            } else if e[11] & 0x3F == 0x0F {
                lfn = name::lfn_step(lfn.take(), slot, &e);
            } else if e[11] & 0x18 == 0x08 || e[0] == b' ' {
                lfn = None;
            } else {
                let (first, long) = match lfn.take().and_then(|l| l.finish(&e)) {
                    Some((f, l)) => (f, Some(l)),
                    None => (slot, None),
                };
                return Ok(Scan::Item(Raw { first, slot, e, long }));
            }
            slot += 1;
        }
        Ok(Scan::End(cap))
    }

    pub(crate) fn to_entry(&self, dir: u32, r: &Raw) -> Entry {
        let e = &r.e;
        let u16at = |o: usize| u16::from_le_bytes([e[o], e[o + 1]]);
        let name = match &r.long {
            Some(l) if char::decode_utf16(l.iter().copied()).all(|res| res.is_ok()) => name::to_string(l),
            _ => name::short_display(e, true),
        };
        Entry {
            name,
            short_name: name::short_display(e, false),
            attributes: e[11],
            size: u32::from_le_bytes([e[28], e[29], e[30], e[31]]),
            cluster: self.cluster_of(e),
            created: Timestamp::from_disk(u16at(16), u16at(14), e[13]),
            modified: Timestamp::from_disk(u16at(24), u16at(22), 0),
            accessed: Timestamp::from_disk(u16at(18), 0, 0),
            loc: Some(Loc { dir, first: r.first, slot: r.slot, short: short_of(e) }),
            nameless: false,
        }
    }

    /// The kept indexes make room for `more` bytes; false when all of them would not be enough.
    fn index_room(&mut self, more: usize) -> bool {
        while more + self.dirs.values().map(DirIndex::bytes).sum::<usize>() > self.names_most {
            if self.dirs.pop_first().is_none() {
                return false;
            }
        }
        true
    }

    /// Build the index of `dir` if it is not kept; false when it takes more memory than there is for names.
    fn index(&mut self, dir: u32) -> Result<bool> {
        if self.dirs.contains_key(&dir) {
            return Ok(true);
        }
        if self.unindexed.contains(&dir) {
            return Ok(false);
        }
        let mut idx = DirIndex::default();
        let mut slot = 0;
        loop {
            let (gap_end, item) = match self.scan(dir, slot)? {
                Scan::Item(r) => (r.first, Some(r)),
                Scan::End(s) => (s, None),
            };
            for s in slot..gap_end {
                if let Some(e) = self.read_slot(dir, s)? {
                    if e[0] == 0xE5 {
                        idx.free.insert(s);
                    }
                }
            }
            match item {
                Some(r) => {
                    if !name::is_dot(&r.e) {
                        for k in keys(r.long.as_deref(), &r.e) {
                            let n = k.len();
                            idx.names.entry(k).or_insert_with(|| {
                                idx.units += n;
                                (r.first, r.slot)
                            });
                        }
                        *idx.shorts.entry(short_of(&r.e)).or_insert(0) += 1;
                    }
                    slot = r.slot + 1;
                }
                None => {
                    idx.end = gap_end;
                    break;
                }
            }
            if !self.index_room(idx.bytes()) {
                self.leave_unindexed(dir);
                return Ok(false);
            }
        }
        while self.dirs.len() >= DIR_CACHE {
            self.dirs.pop_first();
        }
        self.dirs.insert(dir, idx);
        Ok(true)
    }

    /// The index of `dir`; None when it takes more memory than there is for names: the directory is then looked through.
    pub(crate) fn idx(&mut self, dir: u32) -> Result<Option<&mut DirIndex>> {
        if !self.index(dir)? {
            return Ok(None);
        }
        Ok(self.dirs.get_mut(&dir))
    }

    /// Looks `dir` through from now on, for as long as it is one of the last eight so left.
    fn leave_unindexed(&mut self, dir: u32) {
        self.dirs.remove(&dir);
        self.unindexed.rotate_right(1);
        self.unindexed[0] = dir;
    }

    /// Directory `dir` is no more: another may begin at its cluster.
    pub(crate) fn forget_dir(&mut self, dir: u32) {
        self.dirs.remove(&dir);
        for d in self.unindexed.iter_mut().filter(|d| **d == dir) {
            *d = 1;
        }
    }

    /// Changes the index of `dir` when it is kept. Outgrown, it goes.
    fn note(&mut self, dir: u32, f: impl FnOnce(&mut DirIndex)) {
        let Some(mut idx) = self.dirs.remove(&dir) else { return };
        f(&mut idx);
        if self.index_room(idx.bytes()) {
            self.dirs.insert(dir, idx);
        } else {
            self.leave_unindexed(dir);
        }
    }

    /// Where the first entry named `key` is in a directory without an index.
    pub(crate) fn seek(&mut self, dir: u32, key: &[u16]) -> Result<Option<(u32, u32)>> {
        let mut at = 0;
        while let Scan::Item(r) = self.scan(dir, at)? {
            if !name::is_dot(&r.e) && keys(r.long.as_deref(), &r.e).iter().any(|k| k == key) {
                return Ok(Some((r.first, r.slot)));
            }
            at = r.slot + 1;
        }
        Ok(None)
    }

    /// Which of `shorts` a directory without an index has, by their places.
    pub(crate) fn seek_shorts(&mut self, dir: u32, shorts: &[[u8; 11]]) -> Result<BTreeSet<usize>> {
        let mut at = 0;
        let mut wanted = BTreeMap::new();
        for (i, s) in shorts.iter().enumerate() {
            wanted.entry(*s).or_insert(i);
        }
        let mut there = BTreeSet::new();
        while let Scan::Item(r) = self.scan(dir, at)? {
            if let Some(&i) = wanted.get(&short_of(&r.e)).filter(|_| !name::is_dot(&r.e)) {
                there.insert(i);
            }
            at = r.slot + 1;
        }
        // One twice among them is there twice.
        for (i, s) in shorts.iter().enumerate() {
            if wanted.get(s).is_some_and(|k| there.contains(k)) {
                there.insert(i);
            }
        }
        Ok(there)
    }

    /// Where `k` free slots are together in a directory without an index, and where it ends.
    fn seek_free(&mut self, dir: u32, k: u32) -> Result<(Option<u32>, u32)> {
        let cap = self.capacity(dir)?;
        let (mut run, mut found) = (0, None);
        for s in 0..cap {
            let Some(e) = self.read_slot(dir, s)? else { return Ok((found, s)) };
            match e[0] {
                0 => return Ok((found, s)),
                0xE5 => run += 1,
                _ => run = 0,
            }
            if run == k && found.is_none() {
                found = Some(s + 1 - k);
            }
        }
        Ok((found, cap))
    }

    /// Add a cluster to directory `dir` (zeroed before it is linked).
    fn grow_dir(&mut self, dir: u32) -> Result<()> {
        if dir == 0 {
            return Err(Error::DirFull);
        }
        let lim = self.g.max_dir_clusters();
        let ch = self.chain(dir, lim)?;
        if ch.len >= lim {
            return Err(Error::DirFull);
        }
        let last = ch.last().ok_or(Error::Io)?;
        let c = self.alloc()?;
        if let Err(e) = self.zero_dir_cluster(c).and_then(|()| self.fat_set(last, c)) {
            // Nothing names it yet. What cannot be given back is lost space, no more.
            let _ = self.unalloc(c);
            return Err(e);
        }
        // One that cannot be kept is walked again.
        let _ = self.chain_push(dir, c);
        Ok(())
    }

    /// Zero cluster `c` for a directory and put it, zeroed and sealed, into the directories' cache: its first
    /// read never comes from the device (which may have ignored the zeroing), only later reads are compared.
    pub(crate) fn zero_dir_cluster(&mut self, c: u32) -> Result<()> {
        self.zero_cluster(c)?;
        let s = self.g.cluster_sector(c);
        let (key, _) = self.meta.unit_of(s);
        let bytes = self.g.cluster_bytes() as usize;
        self.meta.install(&mut self.dev, key, alloc::vec![0u8; bytes])
    }

    pub(crate) fn zero_cluster(&mut self, c: u32) -> Result<()> {
        let spb = u64::from(self.g.bytes_per_sector / 512);
        let lba = self.g.cluster_sector(c) * spb;
        self.dev.write_zeros(lba, u64::from(self.g.sectors_per_cluster) * spb)?;
        Ok(())
    }

    /// Write `slots` (long-name pieces, then the short entry) into `dir`: into freed slots if a run of them is
    /// long enough, else at the end, growing the directory. Returns the first slot and the short entry's.
    pub(crate) fn add_entry(&mut self, dir: u32, slots: &[[u8; 32]], long: Option<&[u16]>) -> Result<(u32, u32)> {
        let k = slots.len() as u32;
        let (found, end) = match self.idx(dir)? {
            Some(idx) => {
                let mut found = None;
                let (mut run_start, mut run_len, mut prev) = (0u32, 0u32, None::<u32>);
                for &s in idx.free.iter().take(FREE_LOOK) {
                    if prev.map(|p| p + 1) == Some(s) {
                        run_len += 1;
                    } else {
                        run_start = s;
                        run_len = 1;
                    }
                    prev = Some(s);
                    if run_len == k {
                        found = Some(run_start);
                        break;
                    }
                }
                (found, idx.end)
            }
            None => self.seek_free(dir, k)?,
        };
        let first = match found {
            Some(f) => f,
            None => {
                if end + k > MAX_DIR_ENTRIES {
                    return Err(Error::DirFull);
                }
                while self.capacity(dir)? < end + k {
                    self.grow_dir(dir)?;
                }
                end
            }
        };
        let new_end = first + k;
        let wrote = (|| {
            for (i, e) in slots.iter().enumerate() {
                self.write_slot(dir, first + i as u32, e)?;
            }
            if found.is_none() && new_end < self.capacity(dir)? {
                // The slot after the new last entry becomes the end mark.
                self.write_slot(dir, new_end, &[0u8; 32])?;
            }
            Ok(())
        })();
        self.begun(wrote)?;
        let short = slots[slots.len() - 1];
        let slot = first + k - 1;
        self.note(dir, |idx| {
            if found.is_some() {
                for s in first..first + k {
                    idx.free.remove(&s);
                }
            } else {
                idx.end = new_end;
            }
            for key in keys(long, &short) {
                let n = key.len();
                if idx.names.insert(key, (first, slot)).is_none() {
                    idx.units += n;
                }
            }
            *idx.shorts.entry(short_of(&short)).or_insert(0) += 1;
        });
        Ok((first, slot))
    }

    /// Mark an entry's slots free and take its names out of the index.
    pub(crate) fn remove_entry(&mut self, e: &Entry) -> Result<()> {
        let loc = e.loc.ok_or(Error::Invalid)?;
        let short = self.verify(e)?;
        let wrote = (|| {
            for s in loc.first..=loc.slot {
                if let Some(mut x) = self.read_slot(loc.dir, s)? {
                    x[0] = 0xE5;
                    self.write_slot(loc.dir, s, &x)?;
                }
            }
            Ok(())
        })();
        self.begun(wrote)?;
        let long: Vec<u16> = e.name.encode_utf16().collect();
        self.note(loc.dir, |idx| {
            for s in loc.first..=loc.slot {
                if s < idx.end {
                    idx.free.insert(s);
                }
            }
            for key in keys(Some(&long), &short) {
                if idx.names.get(&key) == Some(&(loc.first, loc.slot)) {
                    idx.names.remove(&key);
                    idx.units = idx.units.saturating_sub(key.len());
                }
            }
            let sk = short_of(&short);
            if let Some(n) = idx.shorts.get_mut(&sk) {
                *n -= 1;
                if *n == 0 {
                    idx.shorts.remove(&sk);
                }
            }
        });
        Ok(())
    }

    /// The short entry of `e` as it is on the disk now, if it is still the same entry.
    pub(crate) fn verify(&mut self, e: &Entry) -> Result<[u8; 32]> {
        if e.nameless {
            return Ok([0; 32]);
        }
        let loc = e.loc.ok_or(Error::Invalid)?;
        let Some(x) = self.read_slot(loc.dir, loc.slot)? else { return Err(Error::Stale) };
        if x[0] == 0 || x[0] == 0xE5 || x[..11] != loc.short || self.cluster_of(&x) != e.cluster {
            return Err(Error::Stale);
        }
        Ok(x)
    }

    /// Write `e`'s size, cluster, attributes and times into its short entry (its name checked, not its cluster,
    /// which may have just been given).
    pub(crate) fn store(&mut self, e: &Entry) -> Result<()> {
        if e.nameless {
            return Ok(());
        }
        let loc = e.loc.ok_or(Error::Invalid)?;
        let Some(mut x) = self.read_slot(loc.dir, loc.slot)? else { return Err(Error::Stale) };
        if x[0] == 0 || x[0] == 0xE5 || x[..11] != loc.short {
            return Err(Error::Stale);
        }
        x[11] = e.attributes;
        x[13] = e.created.tenth();
        x[14..16].copy_from_slice(&e.created.time().to_le_bytes());
        x[16..18].copy_from_slice(&e.created.date().to_le_bytes());
        x[18..20].copy_from_slice(&e.accessed.date().to_le_bytes());
        x[22..24].copy_from_slice(&e.modified.time().to_le_bytes());
        x[24..26].copy_from_slice(&e.modified.date().to_le_bytes());
        self.set_cluster(&mut x, e.cluster);
        x[28..32].copy_from_slice(&e.size.to_le_bytes());
        self.write_slot(loc.dir, loc.slot, &x)
    }

    /// The parent of directory `dir`, from its `..` entry.
    pub(crate) fn parent_of(&mut self, dir: u32) -> Result<u32> {
        let Some(x) = self.read_slot(dir, 1)? else { return Err(Error::Corrupt("directory without '..'")) };
        if &x[..11] != b"..         " {
            return Err(Error::Corrupt("directory without '..'"));
        }
        let c = self.cluster_of(&x);
        Ok(if c == 0 { self.root_id() } else { c })
    }
}
