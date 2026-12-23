//! Names in directories: lookup, open by path, read a directory, create, mkdir, unlink, rmdir, rename.

use alloc::vec::Vec;

use crate::dir::Scan;
use crate::name;
use crate::{ATTR_ARCHIVE, ATTR_DIRECTORY, BlockDevice, Entry, Error, Fs, Result, Timestamp};

/// The attribute bits [`Fs::set_attributes`] may change.
pub const SETTABLE_ATTRIBUTES: u8 = crate::ATTR_READ_ONLY | crate::ATTR_HIDDEN | crate::ATTR_SYSTEM | ATTR_ARCHIVE;

impl<D: BlockDevice> Fs<D> {
    /// The directory a directory entry is (its first cluster; 0 for the fixed root).
    pub(crate) fn dir_id(&self, d: &Entry) -> Result<u32> {
        if !d.is_dir() {
            return Err(Error::NotDir);
        }
        if d.is_root() {
            return Ok(self.root_id());
        }
        if d.cluster < 2 || d.cluster > self.g.max_cluster() {
            return Err(Error::Corrupt("directory whose first cluster is outside the volume"));
        }
        Ok(d.cluster)
    }

    fn entry_at(&mut self, dir: u32, first: u32, slot: u32) -> Result<Entry> {
        match self.scan(dir, first)? {
            Scan::Item(r) if r.slot == slot => Ok(self.to_entry(dir, &r)),
            _ => {
                self.dirs.remove(&dir);
                Err(Error::Corrupt("directory changed under its index"))
            }
        }
    }

    fn find(&mut self, dir: u32, name: &str) -> Result<Option<Entry>> {
        if name.encode_utf16().count() > crate::MAX_NAME {
            return Err(Error::NameTooLong);
        }
        let key = name::fold_str(name);
        let at = match self.idx(dir)? {
            Some(idx) => idx.names.get(&key).copied(),
            None => self.seek(dir, &key)?,
        };
        let Some((first, slot)) = at else { return Ok(None) };
        self.entry_at(dir, first, slot).map(Some)
    }

    /// The entry whose short entry is at `place` ([`Entry::place`]); [`Error::Stale`] when none is there now. Its name is the
    /// 8.3 one: a file system that numbers its files by their place needs no more.
    pub fn entry_in(&mut self, place: (u32, u32)) -> Result<Entry> {
        let (dir, slot) = place;
        self.known_dir(dir)?;
        match self.scan(dir, slot) {
            Ok(Scan::Item(r)) if r.slot == slot && !name::is_dot(&r.e) => Ok(self.to_entry(dir, &r)),
            Ok(_) => Err(Error::Stale),
            Err(e) => Err(e),
        }
    }

    /// The directory whose first cluster is `cluster`; [`Error::Stale`] when that is no directory's now. Its times are its
    /// `.` entry's.
    pub fn dir_in(&mut self, cluster: u32) -> Result<Entry> {
        if cluster == self.root_id() {
            return Ok(self.root());
        }
        self.known_dir(cluster)?;
        match self.scan(cluster, 0)? {
            Scan::Item(r) if r.slot == 0 && r.e[0] == b'.' && self.cluster_of(&r.e) == cluster => {
                let mut e = self.to_entry(cluster, &r);
                e.attributes |= ATTR_DIRECTORY;
                Ok(e)
            }
            _ => Err(Error::Stale),
        }
    }

    /// The first cluster of the directory that holds directory `cluster` (the root's is the root).
    pub fn parent_in(&mut self, cluster: u32) -> Result<u32> {
        if cluster == self.root_id() {
            return Ok(cluster);
        }
        self.known_dir(cluster)?;
        self.parent_of(cluster)
    }

    /// A number from outside is not read as a directory before it is known to be one: a file's cluster read so would look
    /// like a disk that changed under us, and end every write to the volume.
    fn known_dir(&mut self, c: u32) -> Result<()> {
        if c == self.root_id() {
            return Ok(());
        }
        if c < 2 || c > self.g.max_cluster() {
            return Err(Error::Stale);
        }
        let theirs = self.dir_bits.get((c / 64) as usize).is_some_and(|w| w & (1u64 << (c % 64)) != 0);
        match self.meta.is_sealed(self.g.cluster_sector(c)) {
            Some(read) if !read && !theirs => Err(Error::Stale),
            _ => Ok(()),
        }
    }

    /// Find `name` in directory `dir`, ignoring case. `.` is `dir` itself; `..` is [`Error::Invalid`] (the
    /// caller keeps the path it walked).
    pub fn lookup(&mut self, dir: &Entry, name: &str) -> Result<Entry> {
        let id = self.dir_id(dir)?;
        if name == "." {
            return Ok(dir.clone());
        }
        if name == ".." || name.is_empty() || name.contains('/') {
            return Err(Error::Invalid);
        }
        self.find(id, name)?.ok_or(Error::NotFound)
    }

    /// Follow a path of names split by `/` from the root (`.` stays, `..` goes back up, never past the root).
    pub fn open(&mut self, path: &str) -> Result<Entry> {
        let mut stack: Vec<Entry> = Vec::new();
        let mut cur = self.root();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if let Some(p) = stack.pop() {
                        cur = p;
                    }
                }
                _ => {
                    if !cur.is_dir() {
                        return Err(Error::NotDir);
                    }
                    let next = self.lookup(&cur, part)?;
                    stack.push(core::mem::replace(&mut cur, next));
                }
            }
        }
        if path.ends_with('/') && !cur.is_dir() {
            return Err(Error::NotDir);
        }
        Ok(cur)
    }

    /// The entry at or after position `pos` of directory `dir` (start at 0), with the position after it; `None`
    /// at the end. `.` and `..` are not given. Names added or removed between calls never make it repeat one.
    pub fn read_dir(&mut self, dir: &Entry, pos: u32) -> Result<Option<(Entry, u32)>> {
        let id = self.dir_id(dir)?;
        let mut at = pos;
        loop {
            match self.scan(id, at)? {
                Scan::End(_) => return Ok(None),
                Scan::Item(r) => {
                    if name::is_dot(&r.e) {
                        at = r.slot + 1;
                        continue;
                    }
                    return Ok(Some((self.to_entry(id, &r), r.slot + 1)));
                }
            }
        }
    }

    /// Every entry of `dir` (`.` and `..` left out).
    pub fn list(&mut self, dir: &Entry) -> Result<Vec<Entry>> {
        let mut out = Vec::new();
        let mut pos = 0;
        while let Some((e, next)) = self.read_dir(dir, pos)? {
            out.push(e);
            pos = next;
        }
        Ok(out)
    }

    /// The slots for a new name in `dir` with the short entry's other bytes from `template`.
    fn name_slots(&mut self, dir: u32, name: &str, units: &[u16], template: &[u8; 32]) -> Result<(Vec<[u8; 32]>, bool)> {
        let (short, case, long) = match name::exact_short(name) {
            Some((s, c)) => (s, c, false),
            None => {
                let s = match self.idx(dir)? {
                    Some(idx) => name::generate(units, |s| idx.shorts.contains_key(s)),
                    None => {
                        // All it would try (some 600), asked of the directory in one reading.
                        let all = core::cell::RefCell::new(Vec::new());
                        name::generate(units, |s| {
                            all.borrow_mut().push(*s);
                            true
                        });
                        let all = all.into_inner();
                        let there = self.seek_shorts(dir, &all)?;
                        (0..all.len()).find(|i| !there.contains(i)).map(|i| all[i])
                    }
                };
                let s = s.ok_or(Error::Exists)?;
                (s, 0, true)
            }
        };
        let mut e = *template;
        e[..11].copy_from_slice(&short);
        e[12] = case;
        let mut slots = if long { name::lfn_slots(units, name::checksum(&short)) } else { Vec::new() };
        slots.push(e);
        Ok((slots, long))
    }

    fn template(&self, attr: u8, cluster: u32, now: Timestamp) -> [u8; 32] {
        let mut e = [0u8; 32];
        e[11] = attr;
        e[13] = now.tenth();
        e[14..16].copy_from_slice(&now.time().to_le_bytes());
        e[16..18].copy_from_slice(&now.date().to_le_bytes());
        e[18..20].copy_from_slice(&now.date().to_le_bytes());
        e[22..24].copy_from_slice(&now.time().to_le_bytes());
        e[24..26].copy_from_slice(&now.date().to_le_bytes());
        self.set_cluster(&mut e, cluster);
        e
    }

    fn add_named(&mut self, dir: u32, name: &str, units: &[u16], template: &[u8; 32]) -> Result<Entry> {
        let (slots, long) = self.name_slots(dir, name, units, template)?;
        let (first, slot) = self.add_entry(dir, &slots, if long { Some(units) } else { None })?;
        // The name is there: an error now, and what it names must not be given back.
        let e = self.entry_at(dir, first, slot);
        self.begun(e)
    }

    /// Make an empty file `name` in `dir`.
    pub fn create(&mut self, dir: &Entry, name: &str, now: Timestamp) -> Result<Entry> {
        self.modify()?;
        let id = self.dir_id(dir)?;
        let units = name::check_long(name)?;
        if self.find(id, name)?.is_some() {
            return Err(Error::Exists);
        }
        let t = self.template(ATTR_ARCHIVE, 0, now);
        self.add_named(id, name, &units, &t)
    }

    /// Make a directory `name` in `dir`, with its `.` and `..`.
    pub fn mkdir(&mut self, dir: &Entry, name: &str, now: Timestamp) -> Result<Entry> {
        self.modify()?;
        let id = self.dir_id(dir)?;
        let units = name::check_long(name)?;
        if self.find(id, name)?.is_some() {
            return Err(Error::Exists);
        }
        let c = self.alloc()?;
        let r = (|| -> Result<Entry> {
            self.zero_dir_cluster(c)?;
            let mut dot = self.template(ATTR_DIRECTORY, c, now);
            dot[..11].copy_from_slice(b".          ");
            let parent = if id == self.root_id() { 0 } else { id };
            let mut dotdot = self.template(ATTR_DIRECTORY, parent, now);
            dotdot[..11].copy_from_slice(b"..         ");
            self.write_slot(c, 0, &dot)?;
            self.write_slot(c, 1, &dotdot)?;
            let t = self.template(ATTR_DIRECTORY, c, now);
            self.add_named(id, name, &units, &t)
        })();
        if r.is_err() {
            self.forget_dir(c);
            self.free_chain(c)?;
        }
        r
    }

    /// Whether directory `id` holds nothing but `.` and `..`.
    fn is_empty_dir(&mut self, id: u32) -> Result<bool> {
        let mut at = 0;
        loop {
            match self.scan(id, at)? {
                Scan::End(_) => return Ok(true),
                Scan::Item(r) if name::is_dot(&r.e) => at = r.slot + 1,
                Scan::Item(_) => return Ok(false),
            }
        }
    }

    /// Free what a removed entry held.
    fn release(&mut self, e: &Entry) -> Result<()> {
        if e.cluster >= 2 && e.cluster <= self.g.max_cluster() {
            if e.is_dir() {
                self.forget_dir(e.cluster);
            }
            self.free_chain(e.cluster)?;
        }
        Ok(())
    }

    /// Remove file `name` from `dir` and free its clusters.
    pub fn unlink(&mut self, dir: &Entry, name: &str) -> Result<()> {
        self.modify()?;
        let e = self.lookup(dir, name)?;
        if e.is_dir() {
            return Err(Error::IsDir);
        }
        self.remove_entry(&e)?;
        self.release(&e)
    }

    /// As [`Fs::unlink`], for a file still open: only the name goes. What comes back reads and writes as before, and its
    /// clusters are freed by [`Fs::free_nameless`]. A power cut before that loses the clusters ([`Fs::check`] finds them).
    pub fn unlink_open(&mut self, dir: &Entry, name: &str) -> Result<Entry> {
        self.modify()?;
        let e = self.lookup(dir, name)?;
        if e.is_dir() {
            return Err(Error::IsDir);
        }
        self.remove_entry(&e)?;
        Ok(Entry { loc: None, nameless: true, ..e })
    }

    /// Frees the clusters of what lost its name before ([`Fs::unlink_open`], [`Fs::rmdir_open`], [`Fs::rename_open`]).
    pub fn free_nameless(&mut self, e: Entry) -> Result<()> {
        if !e.nameless {
            return Err(Error::Invalid);
        }
        self.modify()?;
        self.release(&e)
    }

    /// Remove the empty directory `name` from `dir`.
    pub fn rmdir(&mut self, dir: &Entry, name: &str) -> Result<()> {
        let e = self.rmdir_open(dir, name)?;
        self.release(&e)
    }

    /// As [`Fs::rmdir`], for a directory someone is still in: only the name goes. Its cluster is nobody else's before
    /// [`Fs::free_nameless`], so its number is not given to a new directory under them.
    pub fn rmdir_open(&mut self, dir: &Entry, name: &str) -> Result<Entry> {
        self.modify()?;
        if name == "." {
            return Err(Error::Invalid);
        }
        let e = self.lookup(dir, name)?;
        let id = self.dir_id(&e)?;
        if !self.is_empty_dir(id)? {
            return Err(Error::NotEmpty);
        }
        self.remove_entry(&e)?;
        Ok(Entry { loc: None, nameless: true, ..e })
    }

    /// Move `from_name` in `from_dir` to `to_name` in `to_dir`, replacing a file there by a file or an empty
    /// directory by a directory, as rename(2) does. A directory cannot move into itself ([`Error::Invalid`]).
    /// The times stay; the new name is written before the old one is removed.
    pub fn rename(&mut self, from_dir: &Entry, from_name: &str, to_dir: &Entry, to_name: &str) -> Result<Entry> {
        let (e, replaced) = self.rename_open(from_dir, from_name, to_dir, to_name)?;
        if let Some(t) = replaced {
            self.release(&t)?;
        }
        Ok(e)
    }

    /// As [`Fs::rename`], giving what was replaced, nameless, for whoever has it open: it is to be given to
    /// [`Fs::free_nameless`].
    pub fn rename_open(&mut self, from_dir: &Entry, from_name: &str, to_dir: &Entry, to_name: &str) -> Result<(Entry, Option<Entry>)> {
        self.modify()?;
        if from_name == "." {
            return Err(Error::Invalid);
        }
        let src = self.lookup(from_dir, from_name)?;
        let src_loc = src.loc.ok_or(Error::Invalid)?;
        let tid = self.dir_id(to_dir)?;
        let units = name::check_long(to_name)?;
        let root = self.root_id();
        if src.is_dir() {
            let mut d = tid;
            let mut steps = 0u32;
            loop {
                if d == src.cluster {
                    return Err(Error::Invalid);
                }
                if d == root {
                    break;
                }
                d = self.parent_of(d)?;
                steps += 1;
                if steps > crate::MAX_DIR_ENTRIES {
                    return Err(Error::Corrupt("directories whose '..' entries loop"));
                }
            }
        }
        let mut replaced = None;
        if let Some(t) = self.find(tid, to_name)? {
            let same = t.loc.is_some_and(|l| l.dir == src_loc.dir && l.slot == src_loc.slot);
            if !same {
                if src.is_dir() && !t.is_dir() {
                    return Err(Error::NotDir);
                }
                if !src.is_dir() && t.is_dir() {
                    return Err(Error::IsDir);
                }
                if t.is_dir() && !self.is_empty_dir(self.dir_id(&t)?)? {
                    return Err(Error::NotEmpty);
                }
                replaced = Some(t);
            }
        }
        let template = self.verify(&src)?;
        let (slots, long) = self.name_slots(tid, to_name, &units, &template)?;
        let (first, slot) = self.add_entry(tid, &slots, if long { Some(&units) } else { None })?;
        // From here on two names lead to it until the old one is gone.
        let moved = (|| {
            if let Some(t) = &replaced {
                self.remove_entry(t)?;
            }
            self.remove_entry(&src)?;
            if src.is_dir() && src_loc.dir != tid {
                if let Some(mut x) = self.read_slot(src.cluster, 1)? {
                    if &x[..11] == b"..         " {
                        let p = if tid == root { 0 } else { tid };
                        self.set_cluster(&mut x, p);
                        self.write_slot(src.cluster, 1, &x)?;
                    }
                }
            }
            self.entry_at(tid, first, slot)
        })();
        let e = self.begun(moved)?;
        Ok((e, replaced.map(|t| Entry { loc: None, nameless: true, ..t })))
    }

    /// Set the times of access (its date) and of modification.
    pub fn set_times(&mut self, f: &mut Entry, accessed: Timestamp, modified: Timestamp) -> Result<()> {
        self.modify()?;
        self.verify(f)?;
        f.accessed = accessed;
        f.modified = modified;
        self.store(f)
    }

    /// Set the read-only, hidden, system and archive bits (others are kept as they are).
    pub fn set_attributes(&mut self, f: &mut Entry, attributes: u8) -> Result<()> {
        self.modify()?;
        self.verify(f)?;
        f.attributes = (f.attributes & !SETTABLE_ATTRIBUTES) | (attributes & SETTABLE_ATTRIBUTES);
        self.store(f)
    }
}
