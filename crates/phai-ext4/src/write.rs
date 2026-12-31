//! The changing calls: create, mkdir, symlink, mknod, link, write, truncate, unlink, rmdir, rename,
//! setattr. Each runs as one operation (all of it or none of it in the transaction).

use alloc::vec::Vec;

use crate::bytes::*;
use crate::device::BlockDevice;
use crate::dir::{check_name, dir_block, seal_block};
use crate::extent::{Map, root_bytes};
use crate::fs::{FileType, Fs, SetAttr};
use crate::inode::*;
use crate::layout::{ORPHAN_BLOCK_MAGIC, S_FEATURE_RO_COMPAT, S_LAST_ORPHAN, feat};
use crate::{Error, MAX_DEPTH, ROOT_INO, Result};

/// Links a directory may have before `dir_nlink` counts it as 1.
const LINK_MAX: u16 = 65000;
/// The largest orphan file, as Linux has it: a small disk may say a few of its blocks are billions of one, and the mount
/// reads them all.
pub(crate) const ORPHAN_FILE_MOST: u64 = 8 << 20;
/// Bytes one write operation covers before it is cut into another (each part is atomic).
const WRITE_PART: usize = 32 << 20;

/// One extended attribute of an inode being made.
#[derive(Debug, Clone, Copy)]
pub struct Xattr<'a> {
    pub index: u8,
    pub name: &'a [u8],
    pub value: &'a [u8],
}

/// What [`Fs::make`] makes.
#[derive(Debug, Clone, Copy)]
pub struct NewInode<'a> {
    pub kind: FileType,
    pub perm: u16,
    /// Of a device: its major and minor numbers.
    pub rdev: (u32, u32),
    pub uid: u32,
    pub gid: u32,
    pub xattrs: &'a [Xattr<'a>],
}

impl NewInode<'_> {
    /// Of `kind`, root's, with no rights and no attributes.
    pub fn of(kind: FileType) -> NewInode<'static> {
        NewInode { kind, perm: 0, rdev: (0, 0), uid: 0, gid: 0, xattrs: &[] }
    }
}

impl<D: BlockDevice> Fs<D> {
    fn new_inode(&mut self, dir: &Inode, kind: FileType, perm: u16, uid: u32, gid: u32) -> Result<Inode> {
        let g = (dir.ino - 1) / self.sb.ipg;
        let ino = self.alloc_inode(g, kind == FileType::Directory)?;
        let mut i = Inode { ino, raw: alloc::vec![0u8; self.sb.isz as usize] };
        p16(&mut i.raw, I_MODE, kind.mode_bits() | (perm & 0o7777));
        i.set_uid(uid);
        i.set_gid(gid);
        i.set_links(1);
        if i.raw.len() >= 160 {
            p16(&mut i.raw, I_EXTRA_ISIZE, 32);
        } else if i.raw.len() > 128 {
            let x = (i.raw.len() - 128) as u16;
            p16(&mut i.raw, I_EXTRA_ISIZE, x);
        }
        let now = self.now;
        i.set_atime(now);
        i.set_mtime(now);
        i.set_ctime(now);
        i.set_crtime(now);
        self.next_gen = self.next_gen.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        p32(&mut i.raw, I_GENERATION, self.next_gen);
        if matches!(kind, FileType::Regular | FileType::Directory) {
            i.set_flags(FL_EXTENTS);
            root_bytes(i.i_block_mut(), &[]);
        }
        Ok(i)
    }

    fn touch_dir(&mut self, d: &mut Inode) {
        let now = self.now;
        d.set_mtime(now);
        d.set_ctime(now);
    }

    fn dir_link_inc(&self, d: &mut Inode) -> Result<()> {
        let n = d.links();
        if n == 1 && self.sb.ro_compat & feat::RO_DIR_NLINK != 0 {
            return Ok(());
        }
        if n + 1 >= LINK_MAX {
            if self.sb.ro_compat & feat::RO_DIR_NLINK != 0 {
                d.set_links(1);
                return Ok(());
            }
            return Err(Error::TooManyLinks);
        }
        d.set_links(n + 1);
        Ok(())
    }

    fn dir_link_dec(&self, d: &mut Inode) {
        let n = d.links();
        if n > 2 {
            d.set_links(n - 1);
        }
    }

    fn make_node(&mut self, dir: u32, name: &[u8], kind: FileType, perm: u16, uid: u32, gid: u32, xattrs: &[Xattr<'_>], mut fill: impl FnMut(&mut Self, &mut Inode, &mut Inode) -> Result<()>) -> Result<u32> {
        check_name(name)?;
        self.op(|fs| {
            let mut d = fs.dir_inode(dir)?;
            if d.links() == 0 {
                return Err(Error::NotFound);
            }
            if fs.dir_find(&d, name)?.is_some() {
                return Err(Error::Exists);
            }
            let mut i = fs.new_inode(&d, kind, perm, uid, gid)?;
            fill(fs, &mut i, &mut d)?;
            if !xattrs.is_empty() {
                let set: Vec<_> = xattrs.iter().map(|x| (x.index, x.name, Some(x.value))).collect();
                fs.xattr_put(&mut i, &set, d.file_acl())?;
            }
            fs.write_inode(&mut i)?;
            fs.dir_add(&mut d, name, i.ino, kind.dirent())?;
            fs.touch_dir(&mut d);
            fs.write_inode(&mut d)?;
            Ok(i.ino)
        })
    }

    /// Makes an empty regular file; gives its inode.
    pub fn create(&mut self, dir: u32, name: &[u8], perm: u16, uid: u32, gid: u32) -> Result<u32> {
        self.make(dir, name, NewInode { perm, uid, gid, ..NewInode::of(FileType::Regular) })
    }

    /// Makes a directory holding `.` and `..`; gives its inode.
    pub fn mkdir(&mut self, dir: u32, name: &[u8], perm: u16, uid: u32, gid: u32) -> Result<u32> {
        self.make(dir, name, NewInode { perm, uid, gid, ..NewInode::of(FileType::Directory) })
    }

    /// Makes an inode of any kind but a symbolic link, with its extended attributes from the start; gives its inode. All of it
    /// is there after a power cut, or none of it: no file is ever seen without the ACL it was to begin with.
    pub fn make(&mut self, dir: u32, name: &[u8], n: NewInode<'_>) -> Result<u32> {
        if matches!(n.kind, FileType::Symlink | FileType::Unknown) {
            return Err(Error::Invalid);
        }
        self.make_node(dir, name, n.kind, n.perm, n.uid, n.gid, n.xattrs, |fs, i, d| {
            if matches!(n.kind, FileType::CharDevice | FileType::BlockDevice) {
                i.set_rdev(n.rdev.0, n.rdev.1);
            }
            if n.kind != FileType::Directory {
                return Ok(());
            }
            fs.dir_link_inc(d)?;
            i.set_links(2);
            let goal = fs.gd((i.ino - 1) / fs.sb.ipg)?.it;
            let (p, _) = fs.alloc_blocks(goal, 1)?;
            fs.ext_insert(i, 0, 1, p)?;
            let bs = fs.sb.bs;
            i.add_blocks(1, bs);
            i.set_size(bs as u64);
            let csum = fs.sb.meta_csum();
            let seed = i.csum_seed(fs.sb.seed);
            let (me, parent) = (i.ino, d.ino);
            let b = fs.cache.zeroed(p)?;
            dir_block(b, &[(me, b".", 2), (parent, b"..", 2)], csum);
            if csum {
                seal_block(b, seed);
            }
            Ok(())
        })
    }

    /// Makes a symbolic link to `target`; gives its inode.
    pub fn symlink(&mut self, dir: u32, name: &[u8], target: &[u8], uid: u32, gid: u32) -> Result<u32> {
        if target.is_empty() || target.contains(&0) {
            return Err(Error::Invalid);
        }
        if target.len() >= self.sb.bs as usize || target.len() > 4095 {
            return Err(Error::NameTooLong);
        }
        let t = target.to_vec();
        self.make_node(dir, name, FileType::Symlink, 0o777, uid, gid, &[], move |fs, i, _| {
            i.set_size(t.len() as u64);
            if t.len() < 60 {
                let b = i.i_block_mut();
                b.fill(0);
                b[..t.len()].copy_from_slice(&t);
                return Ok(());
            }
            i.set_flags(FL_EXTENTS);
            root_bytes(i.i_block_mut(), &[]);
            let (p, _) = fs.alloc_blocks(0, 1)?;
            fs.ext_insert(i, 0, 1, p)?;
            i.add_blocks(1, fs.sb.bs);
            fs.cache.zeroed(p)?[..t.len()].copy_from_slice(&t);
            Ok(())
        })
    }

    /// Makes a device, fifo or socket inode.
    pub fn mknod(&mut self, dir: u32, name: &[u8], kind: FileType, perm: u16, rdev: (u32, u32), uid: u32, gid: u32) -> Result<u32> {
        if !matches!(kind, FileType::CharDevice | FileType::BlockDevice | FileType::Fifo | FileType::Socket) {
            return Err(Error::Invalid);
        }
        self.make(dir, name, NewInode { perm, rdev, uid, gid, ..NewInode::of(kind) })
    }

    /// Adds another name for inode `ino` (not a directory).
    pub fn link(&mut self, dir: u32, name: &[u8], ino: u32) -> Result<()> {
        check_name(name)?;
        self.op(|fs| {
            let mut i = fs.live_inode(ino)?;
            if i.is_dir() {
                return Err(Error::IsDir);
            }
            if i.links() >= LINK_MAX {
                return Err(Error::TooManyLinks);
            }
            let mut d = fs.dir_inode(dir)?;
            if fs.dir_find(&d, name)?.is_some() {
                return Err(Error::Exists);
            }
            fs.dir_add(&mut d, name, ino, FileType::from_mode(i.mode()).dirent())?;
            i.set_links(i.links() + 1);
            i.set_ctime(fs.now);
            fs.write_inode(&mut i)?;
            fs.touch_dir(&mut d);
            fs.write_inode(&mut d)
        })
    }

    /// Writes `data` into a regular file at `off`; gives how many bytes were written. Large writes are
    /// cut into parts of 32 MiB, each its own operation. A disk that fills in the middle takes what fits
    /// (write(2): "as many bytes as there is room for"): `NoSpace` only when nothing did.
    pub fn write(&mut self, ino: u32, off: u64, data: &[u8]) -> Result<usize> {
        let bs = self.sb.bs as u64;
        let end = off.checked_add(data.len() as u64).ok_or(Error::TooBig)?;
        if end.div_ceil(bs) > self.sb.max_lblocks() {
            return Err(Error::TooBig);
        }
        self.none_past(ino, end)?;
        let more = self.cache.more;
        let mut only_times = true;
        let mut done = 0usize;
        let mut most = WRITE_PART;
        while done < data.len() || (data.is_empty() && done == 0) {
            let n = core::cmp::min(most, data.len() - done);
            let part = &data[done..done + n];
            let at = off + done as u64;
            match self.op(|fs| fs.write_part(ino, at, part)) {
                Ok(times) => {
                    done += n;
                    only_times &= times;
                }
                // Half as much, down to what stays in one block: each size fails once at most.
                Err(Error::NoSpace) if n as u64 > bs => {
                    most = n.div_ceil(2);
                    continue;
                }
                Err(_) if done > 0 => break,
                Err(e) => return Err(e),
            }
            if data.is_empty() {
                break;
            }
        }
        // Nothing but the file's times: fdatasync(2) finds its data by what is on the disk already.
        if only_times {
            self.cache.more = more;
        }
        Ok(done)
    }

    /// Asked before a file grows to `size` bytes: what was cut off it and could not be given back then goes now, for between its
    /// old end and its new one there are zeros. Refused, the file does not grow.
    fn none_past(&mut self, ino: u32, size: u64) -> Result<()> {
        let i = self.live_inode(ino)?;
        if !i.is_reg() || size <= i.size() {
            return Ok(());
        }
        let bs = self.sb.bs as u64;
        let keep = i.size().div_ceil(bs);
        let mut l = keep;
        while l < size.div_ceil(bs) {
            match self.ext_map(&i, l as u32)? {
                Map::Hole { len } | Map::Mapped { len, unwritten: true, .. } => l = l.saturating_add(len.max(1)),
                Map::Mapped { .. } => return self.drop_blocks(ino, keep as u32, |fs, i| fs.write_inode(i)),
            }
        }
        Ok(())
    }

    /// Whether only the file's times changed beside its data: no block of it is new, or written for the first time, and its
    /// size is what it was.
    fn write_part(&mut self, ino: u32, off: u64, data: &[u8]) -> Result<bool> {
        let mut only_times = true;
        let mut i = self.live_inode(ino)?;
        if i.is_dir() {
            return Err(Error::IsDir);
        }
        if !i.is_reg() {
            return Err(Error::Invalid);
        }
        let bs = self.sb.bs as u64;
        if off > i.size() {
            self.zero_tail(&i, off)?;
        }
        let mut done = 0usize;
        while done < data.len() {
            let pos = off + done as u64;
            let l = (pos / bs) as u32;
            let bo = (pos % bs) as usize;
            match self.ext_map(&i, l)? {
                Map::Mapped { p, len, unwritten } => {
                    let span = (len * bs) as usize - bo;
                    let k = core::cmp::min(data.len() - done, span);
                    let nblk = ((bo + k) as u64).div_ceil(bs) as u32;
                    if unwritten {
                        only_times = false;
                        // Zero the blocks first, then write, then call them written.
                        let zero = alloc::vec![0u8; bs as usize];
                        for x in 0..nblk as u64 {
                            self.dev.write_at((p + x) * bs, &zero).map_err(|_| Error::Io)?;
                        }
                        self.write_data(p, bo, &data[done..done + k])?;
                        self.ext_mark_written(&mut i, l, nblk)?;
                    } else {
                        self.write_data(p, bo, &data[done..done + k])?;
                    }
                    done += k;
                }
                Map::Hole { len } => {
                    only_times = false;
                    let want_bytes = (bo + data.len() - done) as u64;
                    let want = core::cmp::min(want_bytes.div_ceil(bs), len).min(1 << 15) as u32;
                    let goal = self.goal_for(&i, l)?;
                    let (p, got) = self.alloc_blocks(goal, want)?;
                    let k = core::cmp::min(data.len() - done, got as usize * bs as usize - bo);
                    // A new block holds nothing old: what the write leaves is zeros.
                    for x in 0..got as u64 {
                        self.cache.forget(p + x);
                    }
                    self.write_new(p, got, bo, &data[done..done + k])?;
                    self.ext_insert(&mut i, l, got, p)?;
                    i.add_blocks(got as u64, bs as u32);
                    done += k;
                }
            }
        }
        let end = off + data.len() as u64;
        if end > i.size() {
            only_times = false;
            i.set_size(end);
        }
        let now = self.now;
        i.set_mtime(now);
        i.set_ctime(now);
        self.write_inode(&mut i)?;
        Ok(only_times)
    }

    /// Before a file grows from its size to `new_size`: the rest of its last block, which the old size
    /// left out (a shrink keeps old bytes there), becomes zeros. Those bytes lie past the end until the
    /// change commits, so a power cut before then shows nothing of it.
    fn zero_tail(&mut self, i: &Inode, new_size: u64) -> Result<()> {
        let bs = self.sb.bs as u64;
        let size = i.size();
        if size % bs == 0 || size / bs > u32::MAX as u64 {
            return Ok(());
        }
        if let Map::Mapped { p, unwritten: false, .. } = self.ext_map(i, (size / bs) as u32)? {
            let end = core::cmp::min(new_size, (size / bs + 1) * bs);
            let z = alloc::vec![0u8; (end - size) as usize];
            self.write_data(p, (size % bs) as usize, &z)?;
        }
        Ok(())
    }

    /// Writes `got` new blocks from `p`: zeros but for `data`, `bo` bytes into the first. Whole blocks go straight from
    /// `data`: a second copy of a 1 MiB write is a piece the heap may not have, and it cannot be refused (review L24).
    fn write_new(&mut self, p: u64, got: u32, bo: usize, data: &[u8]) -> Result<()> {
        let bs = self.sb.bs as usize;
        let mut block = alloc::vec![0u8; bs];
        let (mut x, mut done) = (0, 0);
        while x < got as usize {
            let at = if x == 0 { bo } else { 0 };
            let whole = if at == 0 { (data.len() - done) / bs * bs } else { 0 };
            let from = (p + x as u64) * bs as u64;
            if whole > 0 {
                self.dev.write_at(from, &data[done..done + whole]).map_err(|_| Error::Io)?;
                done += whole;
                x += whole / bs;
            } else {
                let n = (bs - at).min(data.len() - done);
                block.fill(0);
                block[at..at + n].copy_from_slice(&data[done..done + n]);
                self.dev.write_at(from, &block).map_err(|_| Error::Io)?;
                done += n;
                x += 1;
            }
        }
        Ok(())
    }

    fn write_data(&mut self, p: u64, bo: usize, data: &[u8]) -> Result<()> {
        let bs = self.sb.bs as u64;
        for x in 0..((bo + data.len()) as u64).div_ceil(bs) {
            self.cache.forget(p + x);
        }
        self.dev.write_at(p * bs + bo as u64, data).map_err(|_| Error::Io)
    }

    /// Where to look for blocks for logical block `l`: after the block before it, or near the inode.
    fn goal_for(&mut self, i: &Inode, l: u32) -> Result<u64> {
        if l > 0 {
            if let Map::Mapped { p, .. } = self.ext_map(i, l - 1)? {
                return Ok(p + 1);
            }
        }
        let g = (i.ino - 1) / self.sb.ipg;
        let gi = self.gd(g)?;
        Ok(gi.it + self.sb.itable_blocks() as u64)
    }

    /// Sets a regular file's size: past the end reads as zeros, blocks past a smaller size are freed.
    pub fn truncate(&mut self, ino: u32, size: u64) -> Result<()> {
        let bs = self.sb.bs as u64;
        if size.div_ceil(bs) > self.sb.max_lblocks() {
            return Err(Error::TooBig);
        }
        self.none_past(ino, size)?;
        let r = self.op(|fs| fs.truncate_in(ino, size, true));
        let was = match r {
            Err(Error::NoSpace | Error::NoMemory) => self.stat(ino)?,
            r => return r,
        };
        if size >= was.size {
            return r;
        }
        // More blocks than one transaction gives back, or than there is memory for: it is cut in the first, and an orphan
        // until the last, so that a power cut between them is made good at the next mount.
        self.op(|fs| fs.truncate_in(ino, size, false))?;
        let keep = size.div_ceil(bs) as u32;
        let r = self.drop_blocks(ino, keep, |fs, i| {
            if i.links() != 0 {
                fs.orphan_remove(i)?;
                i.set_dtime(0);
            }
            fs.write_inode(i)
        });
        if r.is_ok() {
            return r;
        }
        if was.links != 0 {
            // It has a name: it is no orphan, whatever is left past its end.
            let _ = self.op(|fs| {
                let mut i = fs.read_inode(ino)?;
                fs.orphan_remove(&i)?;
                i.set_dtime(0);
                fs.write_inode(&mut i)
            });
        }
        // It is as long as was asked. What there was no memory to give back stays the file's, until it is cut again,
        // grows (`none_past`) or goes.
        if matches!(r, Err(Error::NoSpace | Error::NoMemory)) { Ok(()) } else { r }
    }

    /// Drops the blocks of `ino` from `keep` on, in as many changes as it takes, then runs `last` in the last of them.
    fn drop_blocks(&mut self, ino: u32, keep: u32, mut last: impl FnMut(&mut Self, &mut Inode) -> Result<()>) -> Result<()> {
        let mut most = 4096;
        loop {
            let r = self.op(|fs| {
                let mut i = fs.read_inode(ino)?;
                if fs.ext_truncate_some(&mut i, keep, most)? {
                    return last(fs, &mut i).map(|()| true);
                }
                fs.write_inode(&mut i).map(|()| false)
            });
            match r {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(Error::NoSpace | Error::NoMemory) if most > 1 => most /= 8,
                Err(e) => return Err(e),
            }
        }
    }

    /// Sets a regular file's size in one change; `whole`, its blocks past it are freed too, else it is made an orphan.
    fn truncate_in(&mut self, ino: u32, size: u64, whole: bool) -> Result<()> {
        let bs = self.sb.bs as u64;
        let fs = self;
        {
            let mut i = fs.live_inode(ino)?;
            if i.is_dir() {
                return Err(Error::IsDir);
            }
            if !i.is_reg() {
                return Err(Error::Invalid);
            }
            if size < i.size() {
                if whole {
                    fs.ext_truncate(&mut i, size.div_ceil(bs) as u32)?;
                } else if i.links() != 0 {
                    fs.orphan_add(&mut i)?;
                }
            } else if size > i.size() {
                fs.zero_tail(&i, size)?;
            }
            i.set_size(size);
            let now = fs.now;
            i.set_mtime(now);
            i.set_ctime(now);
            fs.write_inode(&mut i)
        }
    }

    /// Runs a change that may take a file's or a directory's last name. When its blocks are more than one transaction gives
    /// back, or than there is memory for, the name goes in the first with the file on the orphan list, and the blocks after:
    /// a power cut between them is made good at the next mount.
    fn op_dropping(&mut self, mut f: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        let r = self.op(&mut f);
        if !matches!(r, Err(Error::NoSpace | Error::NoMemory)) {
            return r;
        }
        (self.by_steps, self.dropped) = (true, None);
        let again = self.op(&mut f);
        self.by_steps = false;
        again?;
        if let Some(ino) = self.dropped.take() {
            // The name is gone, as was asked: what could not be given back now is at the next mount.
            let _ = self.free_orphan(ino);
        }
        Ok(())
    }

    /// Gives back all of an orphan nobody holds open.
    fn free_orphan(&mut self, ino: u32) -> Result<()> {
        self.drop_blocks(ino, 0, |fs, i| {
            fs.orphan_remove(i)?;
            let dir = i.is_dir();
            fs.free_inode_all(i, dir)
        })
    }

    /// Whether an inode whose last name goes stays for now: it is open, or freed in steps.
    fn stays(&mut self, ino: u32) -> bool {
        if self.open.contains_key(&ino) {
            return true;
        }
        if self.by_steps {
            self.dropped = Some(ino);
        }
        self.by_steps
    }

    /// An empty directory whose name was just taken away (its parent's link count is the caller's). While it is open it
    /// stays, as a file does: its number is not given to another directory under whoever stands in it.
    fn drop_dir(&mut self, i: &mut Inode) -> Result<()> {
        if !self.stays(i.ino) {
            return self.free_inode_all(i, true);
        }
        i.set_links(0);
        i.set_ctime(self.now);
        self.orphan_add(i)?;
        self.write_inode(i)
    }

    /// Drops one link of `i`; frees it (blocks, extended attribute block, inode) at the last.
    fn drop_link(&mut self, i: &mut Inode) -> Result<()> {
        let dir = i.is_dir();
        let n = i.links();
        if !dir && n > 1 {
            i.set_links(n - 1);
            i.set_ctime(self.now);
            return self.write_inode(i);
        }
        crate::extent::may_drop(i)?;
        if !dir && self.stays(i.ino) {
            // Still open: nameless until its last close, and on the orphan list in this same transaction,
            // so a power cut before then frees it at the next mount.
            i.set_links(0);
            i.set_ctime(self.now);
            self.orphan_add(i)?;
            return self.write_inode(i);
        }
        self.free_inode_all(i, dir)
    }

    pub(crate) fn uses_orphan_file(&self) -> bool {
        self.sb.compat & feat::COMPAT_ORPHAN_FILE != 0 && self.sb.orphan_file_inum != 0
    }

    pub(crate) fn orphan_block_seed(&self, of_inode: &Inode) -> u32 {
        of_inode.csum_seed(self.sb.seed)
    }

    pub(crate) fn orphan_block_seal(&self, buf: &mut [u8], of_inode: &Inode, pblk: u64) {
        let bs = self.sb.bs as usize;
        p32(buf, bs - 8, ORPHAN_BLOCK_MAGIC);
        if self.sb.meta_csum() {
            let seed = self.orphan_block_seed(of_inode);
            let c = crate::layout::orphan_block_csum(seed, pblk, &buf[..bs]);
            p32(buf, bs - 4, c);
        } else {
            p32(buf, bs - 4, 0);
        }
    }

    fn orphan_file_add(&mut self, ino: u32) -> Result<()> {
        let of_ino = self.sb.orphan_file_inum;
        let of = self.read_inode(of_ino)?;
        let bs = self.sb.bs as usize;
        let slots = (bs - 8) / 4;
        let nblocks = of.size().div_ceil(bs as u64) as u32;
        for lblk in 0..nblocks {
            let pblk = self.dir_pblk(&of, lblk)?;
            let b = self.meta_mut(pblk)?;
            for s in 0..slots {
                if g32(b, s * 4) == 0 {
                    p32(b, s * 4, ino);
                    let mut copy = b.to_vec();
                    self.orphan_block_seal(&mut copy, &of, pblk);
                    self.meta_mut(pblk)?.copy_from_slice(&copy);
                    let sb = self.sb_mut()?;
                    let ro = g32(sb, S_FEATURE_RO_COMPAT) | feat::RO_ORPHAN_PRESENT;
                    p32(sb, S_FEATURE_RO_COMPAT, ro);
                    return Ok(());
                }
            }
        }
        Err(Error::NoSpace)
    }

    fn orphan_file_remove(&mut self, ino: u32) -> Result<()> {
        let of_ino = self.sb.orphan_file_inum;
        let of = self.read_inode(of_ino)?;
        let bs = self.sb.bs as usize;
        let slots = (bs - 8) / 4;
        let nblocks = of.size().div_ceil(bs as u64) as u32;
        for lblk in 0..nblocks {
            let pblk = self.dir_pblk(&of, lblk)?;
            let b = self.meta_mut(pblk)?;
            for s in 0..slots {
                if g32(b, s * 4) == ino {
                    p32(b, s * 4, 0);
                    let mut copy = b.to_vec();
                    self.orphan_block_seal(&mut copy, &of, pblk);
                    self.meta_mut(pblk)?.copy_from_slice(&copy);
                    return Ok(());
                }
            }
        }
        Err(Error::Corrupt("inode not in the orphan file"))
    }

    /// Finishes every inode the orphan file names (at mount), as [`Fs::process_orphans`] does the list's.
    pub(crate) fn process_orphan_file(&mut self) -> Result<()> {
        let bs = self.sb.bs as usize;
        let slots = (bs - 8) / 4;
        let of = self.read_inode(self.sb.orphan_file_inum)?;
        if of.size() > ORPHAN_FILE_MOST {
            return Err(Error::Corrupt("orphan file size"));
        }
        let nblocks = of.size().div_ceil(bs as u64) as u32;
        // Where to look next, and the block whose checksum was seen to be right.
        let (mut lblk, mut slot, mut good) = (0, 0, None);
        self.finish_orphans(|fs, most| {
            while lblk < nblocks {
                let pblk = fs.dir_pblk(&of, lblk)?;
                let seed = fs.orphan_block_seed(&of);
                let csum = fs.sb.meta_csum();
                let b = fs.meta(pblk)?;
                if good != Some(lblk) {
                    if g32(b, bs - 8) != ORPHAN_BLOCK_MAGIC {
                        return Err(Error::Corrupt("orphan file block magic"));
                    }
                    if csum && g32(b, bs - 4) != crate::layout::orphan_block_csum(seed, pblk, &b[..bs]) {
                        return Err(Error::Corrupt("orphan file block checksum"));
                    }
                    good = Some(lblk);
                }
                let Some(s) = (slot..slots).find(|&s| g32(b, s * 4) != 0) else {
                    (lblk, slot) = (lblk + 1, 0);
                    continue;
                };
                let ino = g32(b, s * 4);
                let done = fs.finish_orphan(ino, most)?.is_some();
                if done {
                    let mut b = fs.meta(pblk)?.to_vec();
                    p32(&mut b, s * 4, 0);
                    fs.orphan_block_seal(&mut b, &of, pblk);
                    fs.meta_mut(pblk)?.copy_from_slice(&b);
                }
                slot = s;
                return Ok(Some(done));
            }
            let sb = fs.sb_mut()?;
            let ro = g32(sb, S_FEATURE_RO_COMPAT) & !feat::RO_ORPHAN_PRESENT;
            p32(sb, S_FEATURE_RO_COMPAT, ro);
            Ok(None)
        })
    }

    /// Runs `step` until it answers None, each time as a change of its own, so a power cut or a refusal keeps every orphan
    /// finished before it and a disk full of them holds no more memory than one (review L25). `step` is told how many runs it
    /// may free, and answers whether its orphan is done with.
    fn finish_orphans(&mut self, mut step: impl FnMut(&mut Self, usize) -> Result<Option<bool>>) -> Result<()> {
        let mut most = 4096;
        loop {
            match self.op(|fs| step(fs, most)) {
                Ok(None) => return self.sync(),
                Ok(Some(done)) => self.orphans_freed += done as usize,
                // No memory, or no room in the journal, for so many at once.
                Err(Error::NoMemory | Error::NoSpace) if most > 1 => most /= 8,
                Err(e) => {
                    // What was finished stays finished.
                    self.sync()?;
                    return Err(e);
                }
            }
        }
    }

    /// Finishes orphan `ino`: with no links it is freed, with links cut to its size (a truncation the power cut stopped).
    /// Gives the next on the list, or None when `most` runs were freed and there are more: it stays an orphan until then.
    pub(crate) fn finish_orphan(&mut self, ino: u32, most: usize) -> Result<Option<u32>> {
        if ino > self.sb.inodes || ino == crate::ROOT_INO || self.own_inode(ino) {
            return Err(Error::Corrupt("orphan inode number"));
        }
        let mut i = self.read_inode(ino)?;
        if i.mode() & S_IFMT == 0 {
            return Err(Error::Corrupt("an orphan that is a free inode"));
        }
        let next = i.dtime();
        let gone = i.links() == 0;
        let keep = if gone { 0 } else { i.size().div_ceil(self.sb.bs as u64).min(u32::MAX as u64) as u32 };
        if !self.ext_truncate_some(&mut i, keep, most)? {
            self.write_inode(&mut i)?;
            return Ok(None);
        }
        if gone {
            let dir = i.is_dir();
            self.free_inode_all(&mut i, dir)?;
        } else {
            i.set_dtime(0);
            self.write_inode(&mut i)?;
        }
        Ok(Some(next))
    }

    fn orphan_add(&mut self, i: &mut Inode) -> Result<()> {
        if self.uses_orphan_file() {
            return self.orphan_file_add(i.ino);
        }
        let sb = self.sb_mut()?;
        let head = g32(sb, S_LAST_ORPHAN);
        p32(sb, S_LAST_ORPHAN, i.ino);
        i.set_dtime(head);
        Ok(())
    }

    /// Takes `i` off the orphan list (a walk from the head; the list holds the files open and unlinked).
    fn orphan_remove(&mut self, i: &Inode) -> Result<()> {
        if self.uses_orphan_file() {
            return self.orphan_file_remove(i.ino);
        }
        let next = i.dtime();
        let head = g32(self.sb_mut()?, S_LAST_ORPHAN);
        if head == i.ino {
            p32(self.sb_mut()?, S_LAST_ORPHAN, next);
            return Ok(());
        }
        let mut prev = head;
        for _ in 0..self.sb.inodes {
            if prev < self.sb.first_ino || prev > self.sb.inodes {
                return Err(Error::Corrupt("inode not on the orphan list"));
            }
            let mut pi = self.read_inode(prev)?;
            let n = pi.dtime();
            if n == i.ino {
                pi.set_dtime(next);
                return self.write_inode(&mut pi);
            }
            prev = n;
        }
        Err(Error::Loop)
    }

    /// Finishes every inode on the orphan list (at mount), from its head on. A list that turns back on itself ends: an inode
    /// freed twice is refused, and one cut to its size has no next.
    pub(crate) fn process_orphans(&mut self) -> Result<()> {
        self.finish_orphans(|fs, most| {
            let ino = g32(fs.sb_mut()?, S_LAST_ORPHAN);
            if ino == 0 {
                return Ok(None);
            }
            let next = fs.finish_orphan(ino, most)?;
            if let Some(next) = next {
                p32(fs.sb_mut()?, S_LAST_ORPHAN, next);
            }
            Ok(Some(next.is_some()))
        })
    }

    /// The VFS opened inode `ino`. While it stays open, an unlink of its last name keeps it, nameless
    /// and on the orphan list, until [`Fs::close_ref`] drops the last open.
    pub fn open_ref(&mut self, ino: u32) -> Result<()> {
        self.live_view(ino)?;
        *self.open.entry(ino).or_insert(0) += 1;
        Ok(())
    }

    /// The VFS closed inode `ino`; at the last close of a file with no names left it is freed.
    pub fn close_ref(&mut self, ino: u32) -> Result<()> {
        let c = self.open.get_mut(&ino).ok_or(Error::Invalid)?;
        *c -= 1;
        if *c > 0 {
            return Ok(());
        }
        self.open.remove(&ino);
        // Looked at where it is held: the usual close has nothing more to do.
        let i = Inode { ino, raw: self.inode_raw(ino)? };
        if i.links() != 0 || i.mode() & S_IFMT == 0 || !self.rw {
            return Ok(());
        }
        self.free_orphan(ino)
    }

    fn free_inode_all(&mut self, i: &mut Inode, dir: bool) -> Result<()> {
        self.ext_truncate(i, 0)?;
        let acl = i.file_acl();
        if acl != 0 {
            self.release_xattr_block(acl)?;
            i.set_file_acl(0);
        }
        i.set_links(0);
        i.set_size(0);
        // never below the inode count: a deleted inode's dtime of 0 is "not deleted" to e2fsck, and one under the
        // inode count reads as the next link of the old orphan list (ค5.7: with the clock at 1970, as on a machine
        // that has no time yet, e2fsck said "Deleted inode has zero dtime", then "part of the orphaned inode list")
        i.set_dtime((self.now.sec as u32).max(self.sb.inodes));
        self.write_inode(i)?;
        self.dirs.drop_dir(i.ino);
        self.free_inode(i.ino, dir)
    }

    /// Removes a name that is not a directory.
    pub fn unlink(&mut self, dir: u32, name: &[u8]) -> Result<()> {
        self.op_dropping(|fs| {
            let mut d = fs.dir_inode(dir)?;
            let (ino, _) = fs.dir_find(&d, name)?.ok_or(Error::NotFound)?;
            if name == b"." || name == b".." {
                return Err(Error::IsDir);
            }
            let mut i = fs.live_inode(ino)?;
            if i.is_dir() {
                return Err(Error::IsDir);
            }
            fs.dir_remove(&mut d, name)?;
            fs.touch_dir(&mut d);
            fs.write_inode(&mut d)?;
            fs.drop_link(&mut i)
        })
    }

    /// Removes an empty directory.
    pub fn rmdir(&mut self, dir: u32, name: &[u8]) -> Result<()> {
        if name == b"." || name == b".." {
            return Err(Error::Invalid);
        }
        self.op_dropping(|fs| {
            let mut d = fs.dir_inode(dir)?;
            let (ino, _) = fs.dir_find(&d, name)?.ok_or(Error::NotFound)?;
            let mut i = fs.live_inode(ino)?;
            if !i.is_dir() {
                return Err(Error::NotDir);
            }
            if !fs.dir_empty(&mut i)? {
                return Err(Error::NotEmpty);
            }
            fs.dir_remove(&mut d, name)?;
            fs.dir_link_dec(&mut d);
            fs.touch_dir(&mut d);
            fs.write_inode(&mut d)?;
            fs.drop_dir(&mut i)
        })
    }

    /// The directory holding directory `dir` (the root's is the root).
    pub fn parent(&mut self, dir: u32) -> Result<u32> {
        let d = self.dir_inode(dir)?;
        self.parent_of(&d)
    }

    /// The directory holding directory `d` (its `..`).
    fn parent_of(&mut self, d: &Inode) -> Result<u32> {
        Ok(self.dir_find(d, b"..")?.ok_or(Error::Corrupt("directory without .."))?.0)
    }

    /// Moves `oname` in `odir` to `nname` in `ndir`, replacing what is there when allowed.
    pub fn rename(&mut self, odir: u32, oname: &[u8], ndir: u32, nname: &[u8]) -> Result<()> {
        if oname == b"." || oname == b".." || nname == b"." || nname == b".." {
            return Err(Error::Invalid);
        }
        check_name(nname)?;
        self.op_dropping(|fs| {
            let mut od = fs.dir_inode(odir)?;
            let (src, ft) = fs.dir_find(&od, oname)?.ok_or(Error::NotFound)?;
            let mut s = fs.live_inode(src)?;
            if src == ROOT_INO {
                return Err(Error::Corrupt("a name for the root"));
            }
            let src_dir = s.is_dir();
            let mut nd = if ndir == odir { od.clone() } else { fs.dir_inode(ndir)? };
            if src_dir && ndir != odir {
                // The new parent must not be the moved directory or inside it.
                let mut cur = ndir;
                let mut steps = 0;
                while cur != ROOT_INO {
                    if cur == src {
                        return Err(Error::Invalid);
                    }
                    steps += 1;
                    if steps > MAX_DEPTH {
                        return Err(Error::Loop);
                    }
                    let c = fs.dir_inode(cur)?;
                    cur = fs.parent_of(&c)?;
                }
            }
            let target = fs.dir_find(&nd, nname)?;
            if let Some((t, _)) = target {
                if t == src {
                    return Ok(());
                }
                let mut ti = fs.live_inode(t)?;
                if ti.is_dir() {
                    if !src_dir {
                        return Err(Error::IsDir);
                    }
                    if !fs.dir_empty(&mut ti)? {
                        return Err(Error::NotEmpty);
                    }
                } else if src_dir {
                    return Err(Error::NotDir);
                }
                fs.dir_set(&mut nd, nname, src, ft)?;
                if ti.is_dir() {
                    fs.dir_link_dec(&mut nd);
                    fs.drop_dir(&mut ti)?;
                } else {
                    fs.drop_link(&mut ti)?;
                }
            } else {
                fs.dir_add(&mut nd, nname, src, ft)?;
            }
            if ndir == odir {
                fs.dir_remove(&mut nd, oname)?;
                fs.touch_dir(&mut nd);
                fs.write_inode(&mut nd)?;
            } else {
                fs.dir_remove(&mut od, oname)?;
                if src_dir {
                    fs.dir_set(&mut s, b"..", ndir, 2)?;
                    fs.dir_link_dec(&mut od);
                    fs.dir_link_inc(&mut nd)?;
                }
                fs.touch_dir(&mut od);
                fs.touch_dir(&mut nd);
                fs.write_inode(&mut od)?;
                fs.write_inode(&mut nd)?;
            }
            s.set_ctime(fs.now);
            fs.write_inode(&mut s)
        })
    }

    /// Changes permissions, owners or times.
    pub fn setattr(&mut self, ino: u32, a: SetAttr) -> Result<()> {
        let more = self.cache.more;
        self.op(|fs| {
            let mut i = fs.live_inode(ino)?;
            fs.set_fields(&mut i, &a);
            fs.write_inode(&mut i)
        })?;
        if a.perm.is_none() && a.uid.is_none() && a.gid.is_none() {
            self.cache.more = more;
        }
        Ok(())
    }

    /// Sets the extended attribute (`index`, `name`), or with None takes it away, and changes `a` with it, both or neither;
    /// whether it was there before. `NoSpace` when neither the inode nor one block holds it beside the others.
    pub fn set_xattr(&mut self, ino: u32, index: u8, name: &[u8], value: Option<&[u8]>, a: SetAttr) -> Result<bool> {
        if name.len() > crate::NAME_MAX {
            return Err(Error::NameTooLong);
        }
        // Asked here, not found out in the operation: a full transaction would be committed first, to try again.
        if value.is_some_and(|v| v.len() > self.sb.bs as usize) {
            return Err(Error::NoSpace);
        }
        self.op(|fs| {
            let mut i = fs.live_inode(ino)?;
            let had = fs.xattr_put(&mut i, &[(index, name, value)], 0)?;
            fs.set_fields(&mut i, &a);
            fs.write_inode(&mut i)?;
            Ok(had)
        })
    }

    fn set_fields(&self, i: &mut Inode, a: &SetAttr) {
        if let Some(p) = a.perm {
            let m = i.mode();
            p16(&mut i.raw, I_MODE, (m & S_IFMT) | (p & 0o7777));
        }
        if let Some(u) = a.uid {
            i.set_uid(u);
        }
        if let Some(g) = a.gid {
            i.set_gid(g);
        }
        if let Some(t) = a.atime {
            i.set_atime(t);
        }
        if let Some(t) = a.mtime {
            i.set_mtime(t);
        }
        i.set_ctime(self.now);
    }

    /// Names of a directory, all of them (a helper over [`Fs::readdir`]).
    pub fn list(&mut self, dir: u32) -> Result<Vec<crate::DirEntry>> {
        let mut out = Vec::new();
        let mut pos = 0;
        loop {
            let (v, next) = self.readdir(dir, pos, 1024)?;
            out.extend(v);
            match next {
                Some(p) => pos = p,
                None => return Ok(out),
            }
        }
    }
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
