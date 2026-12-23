//! A file's bytes: read, write, grow and shrink, through the runs of its chain.

use crate::{BLOCK_SIZE, BlockDevice, Entry, Error, Fs, MAX_FILE_SIZE, Result, Timestamp};

/// Clusters just put at the end of a file: the first of them, and the one it was linked after (none: the file had none).
#[derive(Clone, Copy)]
struct Added {
    after: Option<u32>,
    first: u32,
}

impl<D: BlockDevice> Fs<D> {
    pub(crate) fn needed(&self, size: u64) -> u32 {
        size.div_ceil(u64::from(self.g.cluster_bytes())) as u32
    }

    /// Check `f`'s chain against its size; how many clusters it has.
    pub(crate) fn file_chain(&mut self, f: &Entry) -> Result<u32> {
        if f.cluster == 0 {
            if f.size != 0 {
                return Err(Error::Corrupt("file has bytes but no cluster"));
            }
            return Ok(0);
        }
        let need = self.needed(u64::from(f.size)).max(1);
        let len = self.chain(f.cluster, need)?.len;
        if len != need {
            return Err(Error::Corrupt("cluster chain shorter than its file"));
        }
        Ok(len)
    }

    /// Where file offset `off` is on the disk (a byte offset) and how many bytes from there are contiguous.
    fn locate(&mut self, first: u32, limit: u32, off: u64) -> Result<(u64, u64)> {
        let cb = u64::from(self.g.cluster_bytes());
        let (c, run) = self.chain(first, limit)?.run((off / cb) as u32).ok_or(Error::Corrupt("offset past the chain"))?;
        let within = off % cb;
        let at = self.g.cluster_sector(c) * u64::from(self.g.bytes_per_sector) + within;
        Ok((at, u64::from(run) * cb - within))
    }

    fn dev_read(&mut self, mut at: u64, buf: &mut [u8]) -> Result<()> {
        let mut done = 0;
        while done < buf.len() {
            let lba = at / BLOCK_SIZE as u64;
            let within = (at % BLOCK_SIZE as u64) as usize;
            let left = buf.len() - done;
            let n = if within == 0 && left >= BLOCK_SIZE {
                let n = left / BLOCK_SIZE * BLOCK_SIZE;
                self.dev.read(lba, &mut buf[done..done + n])?;
                n
            } else {
                let mut blk = [0u8; BLOCK_SIZE];
                self.dev.read(lba, &mut blk)?;
                let n = (BLOCK_SIZE - within).min(left);
                buf[done..done + n].copy_from_slice(&blk[within..within + n]);
                n
            };
            done += n;
            at += n as u64;
        }
        Ok(())
    }

    fn dev_write(&mut self, mut at: u64, buf: &[u8]) -> Result<()> {
        let mut done = 0;
        while done < buf.len() {
            let lba = at / BLOCK_SIZE as u64;
            let within = (at % BLOCK_SIZE as u64) as usize;
            let left = buf.len() - done;
            let n = if within == 0 && left >= BLOCK_SIZE {
                let n = left / BLOCK_SIZE * BLOCK_SIZE;
                self.dev.write(lba, &buf[done..done + n])?;
                n
            } else {
                let mut blk = [0u8; BLOCK_SIZE];
                self.dev.read(lba, &mut blk)?;
                let n = (BLOCK_SIZE - within).min(left);
                blk[within..within + n].copy_from_slice(&buf[done..done + n]);
                self.dev.write(lba, &blk)?;
                n
            };
            done += n;
            at += n as u64;
        }
        Ok(())
    }

    fn dev_zero(&mut self, mut at: u64, len: u64) -> Result<()> {
        let end = at + len;
        let b = BLOCK_SIZE as u64;
        while at < end {
            let within = at % b;
            if within == 0 && end - at >= b {
                let n = (end - at) / b;
                self.dev.write_zeros(at / b, n)?;
                at += n * b;
            } else {
                let mut blk = [0u8; BLOCK_SIZE];
                self.dev.read(at / b, &mut blk)?;
                let n = (b - within).min(end - at);
                blk[within as usize..(within + n) as usize].fill(0);
                self.dev.write(at / b, &blk)?;
                at += n;
            }
        }
        Ok(())
    }

    /// Read from `offset` into `buf`; how many bytes (0 at or past the end).
    pub fn read(&mut self, f: &Entry, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if f.is_dir() {
            return Err(Error::IsDir);
        }
        let size = u64::from(f.size);
        if offset >= size || buf.is_empty() {
            return Ok(0);
        }
        let n = (size - offset).min(buf.len() as u64) as usize;
        let limit = self.file_chain(f)?;
        let mut done = 0;
        while done < n {
            let (at, run) = self.locate(f.cluster, limit, offset + done as u64)?;
            let k = run.min((n - done) as u64) as usize;
            self.dev_read(at, &mut buf[done..done + k])?;
            done += k;
        }
        Ok(n)
    }

    /// The whole file, if it is at most `max` bytes ([`Error::FileTooLarge`] otherwise).
    pub fn read_all(&mut self, f: &Entry, max: usize) -> Result<alloc::vec::Vec<u8>> {
        if f.size as usize > max {
            return Err(Error::FileTooLarge);
        }
        let mut v = alloc::vec![0u8; f.size as usize];
        let n = self.read(f, 0, &mut v)?;
        v.truncate(n);
        Ok(v)
    }

    /// Give `f` `want` clusters, linking new ones after its last; `zero` zeroes them first. What was added, for
    /// [`Fs::give_back`]; on failure the chain is as it was.
    fn ensure_clusters(&mut self, f: &mut Entry, have: u32, want: u32, zero: bool) -> Result<Option<Added>> {
        if want <= have {
            return Ok(None);
        }
        let after = if have == 0 { None } else { self.chain(f.cluster, have)?.last() };
        let mut added: Option<Added> = None;
        let mut last = after;
        let r = (|| -> Result<()> {
            for _ in have..want {
                let c = self.alloc()?;
                let linked = (|| {
                    if zero {
                        self.zero_cluster(c)?;
                    }
                    match last {
                        None => {
                            f.cluster = c;
                            self.drop_chain(c);
                            let ch = crate::fat::Chain::default();
                            self.chain_bytes += ch.bytes();
                            self.chains.insert(c, ch);
                        }
                        Some(l) => self.fat_set(l, c)?,
                    }
                    Ok(())
                })();
                if let Err(e) = linked {
                    // Nothing names it yet. What cannot be given back is lost space, no more.
                    let _ = self.unalloc(c);
                    return Err(e);
                }
                last = Some(c);
                added.get_or_insert(Added { after, first: c });
                self.chain_push(f.cluster, c)?;
            }
            Ok(())
        })();
        if let Err(e) = r {
            self.give_back(f, added);
            return Err(e);
        }
        Ok(added)
    }

    /// Takes what [`Fs::ensure_clusters`] added off the end of `f` again, after an error that is told instead of one here.
    /// The file lets go of the clusters before they are freed: when the disk fails again halfway, those left are lost space,
    /// and never the file's while another file has them too.
    fn give_back(&mut self, f: &mut Entry, added: Option<Added>) {
        let Some(Added { after, first }) = added else { return };
        match after {
            None => f.cluster = 0,
            Some(l) => {
                let eoc = self.g.eoc();
                if self.fat_set(l, eoc).is_err() {
                    // Still the file's.
                    return;
                }
                self.drop_chain(f.cluster);
            }
        }
        let _ = self.free_chain(first);
    }

    /// Make `f` `new` bytes long: new bytes are zeros on the disk; clusters past the new end are freed. On failure the file
    /// is as it was.
    fn set_size(&mut self, f: &mut Entry, new: u64) -> Result<()> {
        let old = u64::from(f.size);
        let have = self.file_chain(f)?;
        let cb = u64::from(self.g.cluster_bytes());
        if new > old {
            // Asked first: else a disk's whole free space is zeroed before it is found too small.
            let want = self.needed(new);
            if want > have && want - have > self.free_clusters()? {
                return Err(Error::NoSpace);
            }
            let alloc_end = u64::from(have) * cb;
            let mut off = old;
            while off < alloc_end.min(new) {
                let (at, run) = self.locate(f.cluster, have, off)?;
                let k = run.min(alloc_end.min(new) - off);
                self.dev_zero(at, k)?;
                off += k;
            }
            let added = self.ensure_clusters(f, have, want, true)?;
            f.size = new as u32;
            if let Err(e) = self.store(f) {
                f.size = old as u32;
                self.give_back(f, added);
                return Err(e);
            }
        } else if new < old {
            let need = self.needed(new);
            if need == 0 {
                let was = (f.size, f.cluster);
                (f.size, f.cluster) = (0, 0);
                if let Err(e) = self.store(f) {
                    (f.size, f.cluster) = was;
                    return Err(e);
                }
                if was.1 != 0 {
                    self.free_chain(was.1)?;
                }
            } else {
                let mut cut = None;
                if need < have {
                    let ch = self.chain(f.cluster, have)?;
                    let last = ch.run(need - 1).ok_or(Error::Io)?.0;
                    let next = ch.run(need).ok_or(Error::Io)?.0;
                    // The chain first: were the size less and the chain not cut, the next look would call the disk broken.
                    let eoc = self.g.eoc();
                    self.fat_set(last, eoc)?;
                    cut = Some((last, next));
                }
                f.size = new as u32;
                if let Err(e) = self.store(f) {
                    f.size = old as u32;
                    if let Some((last, next)) = cut {
                        self.fat_set(last, next)?;
                    }
                    return Err(e);
                }
                if let Some((_, next)) = cut {
                    self.chain_cut(f.cluster, need);
                    self.free_chain(next)?;
                }
            }
        }
        Ok(())
    }

    /// Make `f` `size` bytes long (zeros when it grows).
    pub fn truncate(&mut self, f: &mut Entry, size: u64, now: Timestamp) -> Result<()> {
        self.modify()?;
        if f.is_dir() {
            return Err(Error::IsDir);
        }
        if size > MAX_FILE_SIZE {
            return Err(Error::FileTooLarge);
        }
        self.verify(f)?;
        self.set_size(f, size)?;
        f.modified = now;
        f.accessed = now;
        f.attributes |= crate::ATTR_ARCHIVE;
        self.store(f)
    }

    /// Read like [`Fs::read`], and if mounted with [`Options::update_atime`] and not read-only,
    /// updates the file's access date when it differs from `now`.
    pub fn read_at(&mut self, f: &mut Entry, offset: u64, buf: &mut [u8], now: Timestamp) -> Result<usize> {
        let got = self.read(f, offset, buf)?;
        if got > 0
            && self.update_atime
            && !self.read_only
            && (f.accessed.year, f.accessed.month, f.accessed.day) != (now.year, now.month, now.day)
        {
            f.accessed = Timestamp { year: now.year, month: now.month, day: now.day, ..f.accessed };
            self.store(f)?;
        }
        Ok(got)
    }

    /// Write `data` at `offset`, growing the file (a gap before `offset` reads as zeros). Writes up to the
    /// 4 GiB limit, and up to a full disk, and says how many bytes; at the limit, [`Error::FileTooLarge`], and with
    /// no room for a byte [`Error::NoSpace`], the file as it was. On an error of the disk its size and
    /// clusters are as they were (or as the gap before `offset` left them); the bytes written over may be new.
    pub fn write(&mut self, f: &mut Entry, offset: u64, data: &[u8], now: Timestamp) -> Result<usize> {
        self.modify()?;
        if f.is_dir() {
            return Err(Error::IsDir);
        }
        self.verify(f)?;
        if data.is_empty() {
            return Ok(0);
        }
        if offset >= MAX_FILE_SIZE {
            return Err(Error::FileTooLarge);
        }
        let n = (MAX_FILE_SIZE - offset).min(data.len() as u64) as usize;
        let mut n = n;
        let have = self.file_chain(f)?;
        if self.needed(offset + n as u64) > have {
            // write(2): "as many bytes as there is room for".
            let room = (u64::from(have) + u64::from(self.free_clusters()?)) * u64::from(self.g.cluster_bytes());
            if room <= offset {
                return Err(Error::NoSpace);
            }
            n = (room - offset).min(n as u64) as usize;
        }
        let data = &data[..n];
        if offset > u64::from(f.size) {
            self.set_size(f, offset)?;
        }
        let end = offset + n as u64;
        let have = self.file_chain(f)?;
        let want = self.needed(end);
        let added = self.ensure_clusters(f, have, want, false)?;
        let was = f.clone();
        let wrote = (|| {
            let limit = want.max(have);
            let mut done = 0;
            while done < n {
                let (at, run) = self.locate(f.cluster, limit, offset + done as u64)?;
                let k = run.min((n - done) as u64) as usize;
                self.dev_write(at, &data[done..done + k])?;
                done += k;
            }
            if end > u64::from(f.size) {
                f.size = end as u32;
            }
            f.modified = now;
            f.accessed = now;
            f.attributes |= crate::ATTR_ARCHIVE;
            self.store(f)
        })();
        if let Err(e) = wrote {
            // Else the file has more clusters than its size needs, and one bad sector is taken for a broken disk.
            *f = was;
            self.give_back(f, added);
            return Err(e);
        }
        Ok(n)
    }
}
