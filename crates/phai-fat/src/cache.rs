//! A bounded write-back cache of sectors: when full, everything changed is written and the cache starts again.
//!
//! Seals (SHA-256, phai-crypto: a hash a device built to attack cannot make collide) catch a device that
//! changes what was read before:
//! - The FAT's cache holds 4 KiB units (eight 512-byte sectors, one 4 KiB sector), each with its seal; a unit
//!   read again after it left the cache must match it.
//! - The directories' cache holds whole directory clusters and seals each one it reads, in a map: read again,
//!   it must match. Which units read for the first time after the mount are suspect is the filesystem's call
//!   (`fresh` says one was).
//! A mismatch sets `changed`; the filesystem then stops trusting the device (read-only, `frozen`: nothing in
//! the caches is written any more).

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use crate::{BLOCK_SIZE, BlockDevice, Error, Result};

/// Where FAT sectors live: the key is a unit (`per` sectors) within one FAT, read from one copy, written to each.
pub(crate) struct FatPlace {
    pub first: u64,
    pub size: u64,
    pub read: u64,
    pub write: Vec<u64>,
}

pub(crate) struct Slot {
    pub data: Vec<u8>,
    pub dirty: bool,
}

pub(crate) struct Cache {
    map: BTreeMap<u64, Slot>,
    cap: usize,
    bps: usize,
    /// Sectors per unit (the FAT's: 4 KiB; the directories': a cluster from `data_from` on, else one sector).
    per: u64,
    /// The directories: where the clusters start (units before it are one sector).
    data_from: u64,
    fat: Option<FatPlace>,
    /// The FAT: one seal per unit (all zeros: not seen yet), or empty when sealing is off.
    seal: Vec<Seal>,
    /// The directories: a seal per unit read, when on.
    sector_seal: Option<BTreeMap<u64, Seal>>,
    /// The last `load` read a unit sealed for the first time (a directories' cache).
    pub fresh: bool,
    /// A sector came back different from its seal.
    pub changed: bool,
    /// Nothing is written any more (the device is no longer trusted); what is dirty is dropped.
    pub frozen: bool,
}

/// A sector's seal: its SHA-256 (FIPS 180-4, phai-crypto). A hash a device cannot make collide: a device built
/// to attack would otherwise choose two FAT sectors with one seal. All zeros marks a sector not seen yet.
type Seal = [u8; 32];

fn seal_of(data: &[u8]) -> Seal {
    phai_crypto::Sha256::digest(data)
}

/// What a unit in the cache takes: its bytes and its place in the map.
pub(crate) fn slot_bytes(unit: usize) -> usize {
    crate::given(unit) + 128
}

impl Cache {
    /// A cache of `cap` sectors of 512 bytes' worth of units (as many bytes whatever the sector); a FAT cache's units are 4 KiB (or one sector if larger).
    pub fn new(cap: usize, bps: usize, fat: Option<FatPlace>) -> Cache {
        let per = if fat.is_some() { (4096 / bps).max(1) as u64 } else { 1 };
        let cap = (cap * BLOCK_SIZE / (per as usize * bps)).max(1);
        Cache {
            map: BTreeMap::new(),
            cap,
            bps,
            per,
            data_from: u64::MAX,
            fat,
            seal: Vec::new(),
            sector_seal: None,
            fresh: false,
            changed: false,
            frozen: false,
        }
    }

    /// A directories' cache: a unit is a whole cluster of `spc` sectors from `data_from` on (one seal per
    /// directory cluster); the cache still holds about as many sectors as it was made for.
    pub fn clusters(&mut self, data_from: u64, spc: u64) {
        self.data_from = data_from;
        self.per = spc.max(1);
        self.cap = (self.cap / self.per as usize).max(1);
    }

    /// Holds `bytes` of units at the most, and never less than one.
    pub fn limit(&mut self, bytes: usize) {
        self.cap = self.cap.min(bytes / slot_bytes(self.unit() as usize)).max(1);
    }

    /// The unit holding `sector`, and the byte where the sector starts in it (a directories' cache).
    pub fn unit_of(&self, sector: u64) -> (u64, usize) {
        if self.fat.is_some() || sector < self.data_from {
            return (sector, 0);
        }
        let key = self.data_from + (sector - self.data_from) / self.per * self.per;
        (key, (sector - key) as usize * self.bps)
    }

    /// The bytes of one unit.
    pub fn unit(&self) -> u64 {
        self.per * self.bps as u64
    }

    /// Seal every directory sector read from now on.
    pub fn seal_sectors(&mut self) {
        self.sector_seal = Some(BTreeMap::new());
    }

    /// Whether the directories' unit holding `sector` was read (or made) as one of theirs, when that is kept.
    pub fn is_sealed(&self, sector: u64) -> Option<bool> {
        let key = self.unit_of(sector).0;
        self.sector_seal.as_ref().map(|m| m.contains_key(&key))
    }

    /// How many directory units are sealed.
    pub fn seals(&self) -> usize {
        self.sector_seal.as_ref().map_or(0, BTreeMap::len)
    }

    /// Keep a seal of every FAT unit from now on. False if the memory is not there.
    pub fn seal_on(&mut self) -> bool {
        let Some(f) = &self.fat else { return false };
        let Ok(n) = usize::try_from(f.size.div_ceil(self.per)) else { return false };
        let mut v = Vec::new();
        if v.try_reserve_exact(n).is_err() {
            return false;
        }
        v.resize(n, [0u8; 32]);
        for (&k, s) in &self.map {
            if let Some(x) = v.get_mut(k as usize) {
                *x = seal_of(&s.data);
            }
        }
        self.seal = v;
        true
    }

    pub fn seal_off(&mut self) {
        self.seal = Vec::new();
        self.sector_seal = None;
    }

    /// The bytes this cache holds now: its sectors (with their map's share) and the seals.
    pub fn bytes(&self) -> usize {
        // A map entry: its key, the slot, the seal and about three words of tree. Every unit counted as a whole one: asked
        // for each directory of a mount, so not summed.
        self.map.len() * (self.unit() as usize + core::mem::size_of::<Slot>() + 4 * 8)
            + self.seal.capacity() * core::mem::size_of::<Seal>()
            + self.sector_seal.as_ref().map_or(0, |m| m.len() * (8 + 32 + 3 * 8))
    }

    fn spb(&self) -> u64 {
        (self.bps / BLOCK_SIZE) as u64
    }

    /// How many sectors unit `key` has (the FAT's last unit may be short).
    fn count(&self, key: u64) -> u64 {
        match &self.fat {
            Some(f) => self.per.min(f.size.saturating_sub(key * self.per)).max(1),
            None if key >= self.data_from => self.per,
            None => 1,
        }
    }

    /// Have unit `key` in the cache: read (and checked against its seal) if it is not.
    pub fn load<D: BlockDevice>(&mut self, dev: &mut D, key: u64) -> Result<()> {
        self.fresh = false;
        if self.map.contains_key(&key) {
            return Ok(());
        }
        let sector = match &self.fat {
            Some(f) => f.first + f.read * f.size + key * self.per,
            None => key,
        };
        let mut data = vec![0u8; self.count(key) as usize * self.bps];
        dev.read(sector * self.spb(), &mut data)?;
        // Checked before anything else is written: a changed FAT or directory stops the work where it is.
        if let Some(x) = usize::try_from(key).ok().and_then(|k| self.seal.get_mut(k)) {
            let h = seal_of(&data);
            if *x == [0u8; 32] {
                *x = h;
            } else if *x != h {
                self.changed = true;
                return Err(Error::Corrupt("the FAT changed on the device between two reads"));
            }
        }
        if let Some(m) = self.sector_seal.as_mut() {
            let h = seal_of(&data);
            match m.get(&key) {
                Some(x) if *x != h => {
                    self.changed = true;
                    return Err(Error::Corrupt("a directory changed on the device between two reads"));
                }
                Some(_) => {}
                None => {
                    m.insert(key, h);
                    self.fresh = true;
                }
            }
        }
        if self.map.len() >= self.cap {
            self.flush(dev)?;
            self.map.clear();
        }
        self.map.insert(key, Slot { data, dirty: false });
        Ok(())
    }

    /// Put unit `key` into the cache as `data` (just written to the device), sealed with it: the device's copy is
    /// never read to fill it, only compared with this if it is read again.
    pub fn install<D: BlockDevice>(&mut self, dev: &mut D, key: u64, data: Vec<u8>) -> Result<()> {
        if !self.map.contains_key(&key) && self.map.len() >= self.cap {
            self.flush(dev)?;
            self.map.clear();
        }
        if let Some(m) = self.sector_seal.as_mut() {
            m.insert(key, seal_of(&data));
        }
        self.map.insert(key, Slot { data, dirty: false });
        Ok(())
    }

    pub fn get(&mut self, key: u64) -> Result<&mut Slot> {
        self.map.get_mut(&key).ok_or(Error::Io)
    }

    pub fn flush<D: BlockDevice>(&mut self, dev: &mut D) -> Result<()> {
        if self.frozen {
            return Ok(());
        }
        let spb = self.spb();
        for (&k, s) in self.map.iter_mut() {
            if !s.dirty {
                continue;
            }
            match &self.fat {
                Some(f) => {
                    for &c in &f.write {
                        dev.write((f.first + c * f.size + k * self.per) * spb, &s.data)?;
                    }
                }
                None => dev.write(k * spb, &s.data)?,
            }
            if let Some(x) = usize::try_from(k).ok().and_then(|k| self.seal.get_mut(k)) {
                *x = seal_of(&s.data);
            }
            if let Some(m) = self.sector_seal.as_mut() {
                m.insert(k, seal_of(&s.data));
            }
            s.dirty = false;
        }
        Ok(())
    }

    /// Drop sectors `from..to` without writing them (their cluster was freed or is about to hold file data).
    pub fn forget(&mut self, from: u64, to: u64) {
        if from >= to {
            return;
        }
        let keys: Vec<u64> = self.map.range(from..to).map(|(&k, _)| k).collect();
        for k in keys {
            self.map.remove(&k);
        }
        // Their seals go too: the cluster now holds a file's bytes, or a new directory's first read.
        if let Some(m) = self.sector_seal.as_mut() {
            let keys: Vec<u64> = m.range(from..to).map(|(&k, _)| k).collect();
            for k in keys {
                m.remove(&k);
            }
        }
    }
}

/// Whether a directory unit holds a short entry that names a cluster (free entries, long-name pieces and
/// clusterless entries name none; the end mark 0x00 and every entry after it are free, as the specification
/// says, whatever bytes they hold).
pub(crate) fn names_a_cluster(data: &[u8], fat32: bool) -> bool {
    data.chunks_exact(32).take_while(|e| e[0] != 0).any(|e| {
        if e[0] == 0xE5 || e[11] & 0x3F == 0x0F {
            return false;
        }
        let lo = u32::from(u16::from_le_bytes([e[26], e[27]]));
        let hi = if fat32 { u32::from(u16::from_le_bytes([e[20], e[21]])) } else { 0 };
        hi << 16 | lo != 0
    })
}
