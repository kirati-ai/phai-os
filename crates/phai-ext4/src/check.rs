//! A checker of the whole file system, for tests, for the kernel to look before it trusts a disk, and for the repair (`repair`):
//! every name reaches a live inode of the right kind, link counts match the names, every block is owned
//! once, the bitmaps say exactly what is used, the counts in the descriptors and the superblock add up,
//! and every checksum is right. Linux's `e2fsck` stays the independent checker (ค5's done-when).
//!
//! Its memory is the caller's to say, never the disk's: what it keeps of blocks and of inodes is in tables ([`Table`]) that end
//! lower when they are full, and the rest is another round's. Its time is bounded too: a round reads each inode, and the
//! blocks that files say are theirs; more of those than the disk has means some are named twice, and ends the look. Directories
//! are read once that is known. What is wrong is of two kinds: what can be reckoned again from what is right (`fix`), and
//! what a repair would have to guess at (`leave`).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::bytes::*;
use crate::crc::crc32c;
use crate::device::BlockDevice;
use crate::dir::{INDEXED_MAX, records};
use crate::extent::{Step, may_drop};
use crate::fs::{FileType, Fs, get_bit, set_bit};
use crate::inode::{
    FL_EA_INODE, FL_EXTENTS, FL_INDEX, FL_INLINE_DATA, I_BLOCK, I_FILE_ACL_HI, I_FILE_ACL_LO, I_LINKS, I_MODE, Inode, S_IFDIR, S_IFMT,
};
use crate::layout::*;
use crate::pieces::List;
use crate::table::{PAGE_BYTES, Table};
use crate::write::ORPHAN_FILE_MOST;
use crate::{Error, ROOT_INO, Result};

/// Things wrong told in words, and things a repair cannot mend after which the look ends.
const TOLD_MOST: usize = 1000;
const BEYOND_MOST: u64 = 100;
/// The most names an inode may have (Linux's `EXT4_LINK_MAX`).
const LINKS_MOST: u16 = 65000;
/// A directory's names held in memory take this many times its size, at the most.
const NAME_TIMES: u64 = 8;
/// What an extended attribute block and its count take of the heap.
const SHARE_BYTES: usize = 32;
/// What [`Fs::check`] may use: 128 GiB of files' blocks in a round, and the names of a million files.
const CHECK_MEMORY: usize = 8 << 20;

/// What the checker found.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Each thing wrong, in words: the first thousand.
    pub problems: Vec<String>,
    /// How many of all there are a repair can mend, and how many it cannot (the look ends early after a hundred).
    pub mendable: u64,
    pub beyond: u64,
    pub files: u64,
    pub dirs: u64,
    pub used_blocks: u64,
    pub used_inodes: u64,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.problems.is_empty()
    }
    fn tell(&mut self, s: String) {
        if self.problems.len() < TOLD_MOST {
            self.problems.push(s);
        }
    }
}

/// How far a look is, for people to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub round: Round,
    pub pass: Pass,
    /// Groups looked at of this pass, each time from 0 when the disk is too large for the memory given.
    pub done: u32,
    pub of: u32,
}

/// Which of a repair's looks at the whole disk it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    /// Nothing is written.
    Look,
    Mend,
    /// From the disk again, to see that nothing is wrong any more.
    Again,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// The inodes, the blocks they have and the bitmaps.
    Files,
    /// The directories and the names in them.
    Names,
}

/// What an inode is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Free,
    /// Free itself, in use by the bitmap.
    Empty,
    /// The file system's own; whether the bitmap has it in use.
    Own(bool),
    /// Has links; whether the bitmap has it in use.
    Live(bool),
    /// In use, with no links left.
    Gone,
}

/// A look under way.
pub(crate) struct Look<'a> {
    pub r: Report,
    round: Round,
    bytes: usize,
    told: &'a mut dyn FnMut(Progress),
    /// The orphans the disk names, and whether their list or file is broken: then some may be on neither.
    orphans: Table,
    list_broken: bool,
    /// Every inode is done: now the orphans' list and file may be mended. Until then they stay broken, for a power cut to be
    /// followed by a repair that still knows it.
    late: bool,
    /// What is free, as counted.
    free_blocks: u64,
    free_inodes: u64,
}

impl<'a> Look<'a> {
    pub fn new(round: Round, bytes: usize, told: &'a mut dyn FnMut(Progress)) -> Look<'a> {
        let orphans = Table::bits(0, 0, 1);
        Look { r: Report::default(), round, bytes, told, orphans, list_broken: false, late: false, free_blocks: 0, free_inodes: 0 }
    }
    /// Something is wrong that is reckoned again: whether to do it now.
    fn fix(&mut self, s: String) -> bool {
        self.r.mendable += 1;
        self.r.tell(s);
        self.round == Round::Mend
    }
    /// Something is wrong that nobody can know the right of.
    pub(crate) fn leave(&mut self, s: String) {
        self.r.beyond += 1;
        self.r.tell(s);
    }
    fn hopeless(&self) -> bool {
        self.r.beyond >= BEYOND_MOST
    }
    fn at(&mut self, pass: Pass, done: u32, of: u32) {
        (self.told)(Progress { round: self.round, pass, done, of });
    }
    /// What came of mending something.
    fn mended(&mut self, r: Result<()>) -> Result<()> {
        #[cfg(test)]
        let r = if MENDS_FAIL.get() { Err(Error::Corrupt("asked for by a test")) } else { r };
        if let Err(e) = r {
            let e = broken(e)?;
            self.leave(format!("not mended: {e:?}"));
        }
        Ok(())
    }
}

#[cfg(test)]
extern crate std;
#[cfg(test)]
std::thread_local! {
    /// Every mend says that it failed.
    pub(crate) static MENDS_FAIL: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// An error the disk's contents make; any other ends the look.
fn broken(e: Error) -> Result<Error> {
    match e {
        Error::Io | Error::NoMemory | Error::ReadOnly => Err(e),
        e => Ok(e),
    }
}

impl<D: BlockDevice> Fs<D> {
    /// Checks everything (commit first: changes not yet committed show as leaks).
    pub fn check(&mut self) -> Result<Report> {
        self.check_within(CHECK_MEMORY, &mut |_| {})
    }

    /// As [`Fs::check`] with about `memory` bytes for what it keeps, telling `told` how far it is.
    pub fn check_within(&mut self, memory: usize, told: &mut dyn FnMut(Progress)) -> Result<Report> {
        let mut l = Look::new(Round::Look, memory, told);
        if !self.pending_free.is_empty() || self.cache.dirty_count() > 0 {
            l.leave(String::from("uncommitted changes"));
            return Ok(l.r);
        }
        self.look(&mut l)?;
        Ok(l.r)
    }

    /// Looks at everything, and in a round that mends, mends what can be: only a disk that was looked at whole and had nothing
    /// else wrong, for what is right is taken from the rest of the disk. Each thing is mended in one transaction.
    pub(crate) fn look(&mut self, l: &mut Look) -> Result<()> {
        for g in 0..self.sb.groups {
            if !self.gd_whole(g)? && !self.gd_places_sure(g)? {
                l.leave(format!("group {g}: descriptor checksum, and no copy that says where its tables are"));
                if l.hopeless() {
                    break;
                }
            }
        }
        if l.r.beyond > 0 {
            return Ok(());
        }
        self.look_orphans(l)?;
        self.look_files(l)?;
        if l.r.beyond > 0 {
            return Ok(());
        }
        self.look_names(l)?;
        if l.r.beyond > 0 {
            return Ok(());
        }
        if l.round == Round::Mend {
            l.late = true;
            self.look_orphans(l)?;
        }
        self.look_tree(l)?;
        self.look_super(l)?;
        l.r.used_blocks = self.sb.blocks - self.sb.first_data as u64 - l.free_blocks;
        Ok(())
    }

    // ---- groups -------------------------------------------------------------------------------

    fn gd_bytes(&mut self, g: u32) -> Result<Vec<u8>> {
        let (blk, off) = self.sb.gd_loc(g);
        let n = self.sb.desc_size as usize;
        Ok(self.meta(blk)?[off..off + n].to_vec())
    }

    /// Whether group `g`'s descriptor has the checksum it should.
    fn gd_whole(&mut self, g: u32) -> Result<bool> {
        let d = self.gd_bytes(g)?;
        Ok(gd_csum(&self.sb, g, &d).is_none_or(|c| c == g16(&d, BG_CHECKSUM)))
    }

    /// Whether another copy of the descriptor table has the same places for group `g`: they never change once a disk is made.
    fn gd_places_sure(&mut self, g: u32) -> Result<bool> {
        let [a, b] = self.sb.backup_bgs;
        let Some(c) = [1, a, b].into_iter().find(|&c| c != 0 && c < self.sb.groups && self.sb.has_super(c)) else { return Ok(false) };
        let (blk, off) = self.sb.gd_loc(g);
        let (n, big) = (self.sb.desc_size as usize, self.sb.desc_size >= 64);
        let there = blk - self.sb.first_data as u64 + self.sb.group_start(c);
        let ours = self.gd_bytes(g)?;
        let copy = &self.meta(there)?[off..off + n];
        let places = |b| { let d = Gd { b, big }; (d.block_bitmap(), d.inode_bitmap(), d.inode_table()) };
        Ok(places(copy) == places(&ours))
    }

    // ---- orphans ------------------------------------------------------------------------------

    /// The orphan list, and the orphan file: inodes in use, each once, the files open and unlinked (or cut short). A broken list
    /// is emptied, and whoever was on it is found by having no links; of a broken orphan file what makes sense is kept.
    fn look_orphans(&mut self, l: &mut Look) -> Result<()> {
        let (inodes, pages) = (self.sb.inodes, l.bytes / 8 / PAGE_BYTES);
        let all = inodes as u64 + 1;
        l.orphans = Table::bits(0, all, pages);
        let mut o = g32(self.sb_bytes()?, S_LAST_ORPHAN);
        while o != 0 {
            let ok = self.may_be_orphan(o)? && !l.orphans.set(o as u64)?;
            let next = if ok { self.read_inode(o).map(|i| i.dtime()) } else { Err(Error::Invalid) };
            match next {
                Ok(n) => o = n,
                Err(e) => {
                    broken(e)?;
                    l.list_broken = true;
                    l.orphans = Table::bits(0, all, pages);
                    if l.fix(format!("orphan list: inode {o} does not belong there")) {
                        // The root is never on it. What is mended below could make the list look whole.
                        let head = if l.late { 0 } else { ROOT_INO };
                        let r = self.op(|fs| { p32(fs.sb_mut()?, S_LAST_ORPHAN, head); Ok(()) });
                        l.mended(r)?;
                    }
                    break;
                }
            }
        }
        if self.uses_orphan_file() {
            self.look_orphan_file(l)?;
        }
        if l.orphans.hi() < all { Err(Error::NoMemory) } else { Ok(()) }
    }

    /// With links left it can only be a file that was being cut short: a directory, link or device never is.
    fn may_be_orphan(&mut self, ino: u32) -> Result<bool> {
        if ino == 0 || ino > self.sb.inodes || ino == ROOT_INO {
            return Ok(false);
        }
        match self.state_of(ino)? {
            State::Gone => Ok(true),
            // One that cannot be read is told of where the files are looked at.
            State::Live(_) => self.read_inode(ino).map(|i| i.is_reg()).or_else(|e| broken(e).map(|_| true)),
            _ => Ok(false),
        }
    }

    fn look_orphan_file(&mut self, l: &mut Look) -> Result<()> {
        let (of_ino, bs) = (self.sb.orphan_file_inum, self.sb.bs as usize);
        let of = match self.read_inode(of_ino) {
            Ok(i) if i.size() <= ORPHAN_FILE_MOST && i.size() % bs as u64 == 0 => i,
            Ok(_) => return { l.leave(format!("orphan file: size")); Ok(()) },
            Err(e) => return { let e = broken(e)?; l.leave(format!("orphan file inode {of_ino}: {e:?}")); Ok(()) },
        };
        let mut any = false;
        for lblk in 0..(of.size() / bs as u64) as u32 {
            let pblk = match self.dir_pblk(&of, lblk) {
                Ok(p) => p,
                Err(e) => return { let e = broken(e)?; l.leave(format!("orphan file block {lblk}: {e:?}")); Ok(()) },
            };
            let mut b = self.meta(pblk)?.to_vec();
            let mut wrong = false;
            if g32(&b, bs - 8) != ORPHAN_BLOCK_MAGIC {
                wrong = true;
                l.fix(format!("orphan file block {lblk}: bad magic"));
            } else if self.sb.meta_csum() && g32(&b, bs - 4) != orphan_block_csum(self.orphan_block_seed(&of), pblk, &b) {
                wrong = true;
                l.fix(format!("orphan file block {lblk}: bad checksum"));
            }
            for s in 0..(bs - 8) / 4 {
                let o = g32(&b, s * 4);
                if o == 0 {
                    continue;
                }
                if self.may_be_orphan(o)? && !l.orphans.set(o as u64)? {
                    any = true;
                    continue;
                }
                p32(&mut b, s * 4, 0);
                wrong = true;
                l.fix(format!("orphan file: inode {o} does not belong there"));
            }
            l.list_broken |= wrong;
            if wrong && l.late {
                let r = self.op(|fs| {
                    let mut b = b.clone();
                    fs.orphan_block_seal(&mut b, &of, pblk);
                    fs.meta_mut(pblk)?.copy_from_slice(&b);
                    Ok(())
                });
                l.mended(r)?;
            }
        }
        // Linux looks into the file only where this is said.
        if any
            && g32(self.sb_bytes()?, S_FEATURE_RO_COMPAT) & feat::RO_ORPHAN_PRESENT == 0
            && l.fix(String::from("orphans nobody is told of"))
            && l.late
        {
            let r = self.op(|fs| {
                let sb = fs.sb_mut()?;
                let ro = g32(sb, S_FEATURE_RO_COMPAT) | feat::RO_ORPHAN_PRESENT;
                p32(sb, S_FEATURE_RO_COMPAT, ro);
                Ok(())
            });
            l.mended(r)?;
        }
        Ok(())
    }

    // ---- files --------------------------------------------------------------------------------

    pub(crate) fn sb_bytes(&mut self) -> Result<&[u8]> {
        let (blk, off) = (self.sb.sb_blk, self.sb.sb_off);
        Ok(&self.meta(blk)?[off..off + 1024])
    }

    /// What inode `ino` (from 1 on) is, by itself and its group's bitmap. Past the table's used part, which holds whatever was
    /// there before the disk was made, it is free unless the bitmap has it, or the descriptor cannot be believed.
    fn state_of(&mut self, ino: u32) -> Result<State> {
        let (g, k) = ((ino - 1) / self.sb.ipg, (ino - 1) % self.sb.ipg);
        let gi = self.gd(g)?;
        let uninit = gi.flags & BG_INODE_UNINIT != 0;
        let marked = !uninit && get_bit(self.meta(gi.ib)?, k as usize);
        if self.own_inode(ino) {
            return Ok(State::Own(marked));
        }
        let past = self.sb.csum != Csum::None && (uninit || k >= self.sb.ipg.saturating_sub(gi.itable_unused));
        if !marked && past && self.gd_whole(g)? {
            return Ok(State::Free);
        }
        let (mode, links) = self.mode_links(ino)?;
        Ok(match (mode & S_IFMT != 0, links > 0) {
            (false, _) if marked => State::Empty,
            (true, false) if marked => State::Gone,
            (true, true) if marked || !past => State::Live(marked),
            (true, true) if self.sb.meta_csum() => match self.read_inode(ino) {
                Ok(_) => State::Live(false),
                Err(e) => { broken(e)?; State::Free }
            },
            (true, true) => State::Live(false),
            _ => State::Free,
        })
    }

    fn mode_links(&mut self, ino: u32) -> Result<(u16, u16)> {
        let (blk, off) = self.inode_loc(ino)?;
        let b = self.meta(blk)?;
        Ok((g16(b, off + I_MODE), g16(b, off + I_LINKS)))
    }

    /// Every inode in use and the blocks it has, against each other and the bitmaps; as many rounds as the blocks' table takes.
    fn look_files(&mut self, l: &mut Look) -> Result<()> {
        let (first, groups, bpg) = (self.sb.first_data as u64, self.sb.groups, self.sb.bpg as u64);
        let total = self.sb.blocks - first;
        let mut from = 0;
        while from < groups {
            let mut t = Table::bits(from as u64 * bpg, total, l.bytes / 2 / PAGE_BYTES);
            for (&s, &n) in &self.meta {
                t.set_run(s - first, n)?;
            }
            let mut w = Files { first: from == 0, t, shared: BTreeMap::new(), claims: 0 };
            for g in 0..groups {
                l.at(Pass::Files, g, groups);
                self.look_group(l, &mut w, g)?;
                if w.claims > total {
                    l.leave(String::from("files have more blocks than there are: some are two files'"));
                }
                if l.hopeless() || w.claims > total {
                    return Ok(());
                }
            }
            let end = if w.t.hi() == total { groups } else { (w.t.hi() / bpg) as u32 };
            if end <= from {
                return Err(Error::NoMemory);
            }
            // Without every file's blocks nobody knows what is free.
            if l.r.beyond > 0 {
                return Ok(());
            }
            for g in from..end {
                self.look_blocks(l, &w.t, g)?;
            }
            let past = first + end as u64 * bpg;
            for (&blk, &n) in w.shared.range(..past) {
                let b = self.xattr_block(blk)?;
                if g32(&b, 4) != n && l.fix(format!("extended attribute block {blk}: {} references, {n} inodes", g32(&b, 4))) {
                    let r = self.op(|fs| {
                        let mut b = b.clone();
                        p32(&mut b, 4, n);
                        fs.xattr_block_set(blk, b)
                    });
                    l.mended(r)?;
                }
            }
            from = end;
        }
        Ok(())
    }

    /// The inodes of group `g`: what they are, and in the first round what is written of them in the group.
    fn look_group(&mut self, l: &mut Look, w: &mut Files, g: u32) -> Result<()> {
        let (ipg, bs) = (self.sb.ipg, self.sb.bs as usize);
        let mut want = alloc::vec![0u8; bs];
        let (mut used, mut dirs, mut last) = (0, 0, 0);
        for k in 0..ipg {
            let ino = g * ipg + k + 1;
            let s = self.state_of(ino)?;
            let marked = match s {
                State::Free => continue,
                State::Empty => {
                    if w.first {
                        l.fix(format!("inode {ino}: free, but in use in the bitmap"));
                    }
                    continue;
                }
                State::Own(m) | State::Live(m) => m,
                State::Gone => true,
            };
            if !marked && w.first {
                l.fix(format!("inode {ino}: in use, but free in the bitmap"));
            }
            set_bit(&mut want, k as usize);
            (used, last) = (used + 1, k + 1);
            if !matches!(s, State::Own(_)) || ino == self.sb.journal_ino || ino == self.sb.orphan_file_inum {
                let dir = self.look_inode(l, w, ino)?;
                dirs += (dir && !matches!(s, State::Own(_))) as u32;
            } else if let Err(e) = self.look_own(l, w, ino) {
                let e = broken(e)?;
                if w.first {
                    l.leave(format!("inode {ino}, the file system's own: {e:?}"));
                }
            }
            if l.hopeless() || w.claims > self.sb.blocks {
                return Ok(());
            }
        }
        if !w.first {
            return Ok(());
        }
        l.r.used_inodes += used as u64;
        l.free_inodes += (ipg - used) as u64;
        // The group's own words about its inodes.
        let before = l.r.mendable;
        let gi = self.gd(g)?;
        for k in ipg as usize..bs * 8 {
            set_bit(&mut want, k);
        }
        let uninit = gi.flags & BG_INODE_UNINIT != 0;
        let write = if uninit { used > 0 } else { self.meta(gi.ib)? != want };
        if !uninit && (ipg as usize / 8..bs).any(|k| self.meta(gi.ib).is_ok_and(|b| b[k] != 0xff)) {
            l.fix(format!("group {g}: inode bitmap padding not set"));
        }
        if gi.free_inodes != ipg - used {
            l.fix(format!("group {g}: {} free inodes counted {}", gi.free_inodes, ipg - used));
        }
        if gi.used_dirs != dirs {
            l.fix(format!("group {g}: {} directories counted {dirs}", gi.used_dirs));
        }
        let unused = if self.sb.csum == Csum::None { gi.itable_unused } else { gi.itable_unused.min(ipg - last) };
        if unused != gi.itable_unused {
            l.fix(format!("group {g}: inode in use past itable_unused"));
        }
        if self.sb.meta_csum() && self.check_bitmap_csum(g, true).is_err() {
            l.fix(format!("group {g}: inode bitmap checksum"));
        }
        if !self.gd_whole(g)? {
            l.fix(format!("group {g}: descriptor checksum"));
        }
        // An inode told of above may be in this group's bitmap alone.
        if (l.r.mendable > before || write) && l.round == Round::Mend {
            let big = self.sb.desc_size >= 64;
            let r = self.op(|fs| {
                if write {
                    fs.cache.zeroed(gi.ib)?.copy_from_slice(&want);
                }
                let d = fs.gd_mut(g)?;
                if write {
                    p16(d, BG_FLAGS, gi.flags & !BG_INODE_UNINIT);
                }
                gd_set_free_inodes(d, big, ipg - used);
                gd_set_used_dirs(d, big, dirs);
                gd_set_itable_unused(d, big, unused);
                Ok(())
            });
            l.mended(r)?;
        }
        Ok(())
    }

    /// An inode of the file system's own, the journal's and the orphan file's apart. Inode 1 has the disk's bad blocks, by the
    /// block map from before extents; the resize inode's are metadata, in the table already; of any other nobody here knows
    /// what its blocks are for.
    fn look_own(&mut self, l: &mut Look, w: &mut Files, ino: u32) -> Result<()> {
        let (blk, off) = self.inode_loc(ino)?;
        let raw = &self.meta(blk)?[off..off + 128];
        let acl = g32(raw, I_FILE_ACL_LO) != 0 || g16(raw, I_FILE_ACL_HI) != 0;
        if !acl && raw[I_BLOCK..I_BLOCK + 60].iter().all(|&b| b == 0) {
            return Ok(());
        }
        if ino == RESIZE_INO && !acl && self.sb.compat & feat::COMPAT_RESIZE_INODE != 0 {
            return Ok(());
        }
        let i = self.read_inode(ino)?;
        if ino != BAD_INO || acl || i.flags() & (FL_EXTENTS | FL_INLINE_DATA) != 0 {
            return Err(Error::Unsupported("it has blocks"));
        }
        for k in 0..15 {
            self.look_bad(l, w, g32(i.i_block(), k * 4) as u64, k.saturating_sub(11))?;
        }
        Ok(())
    }

    /// Bad block `p`, or a block with the numbers of more of them, `level` deep; 0 is none.
    fn look_bad(&mut self, l: &mut Look, w: &mut Files, p: u64, level: usize) -> Result<()> {
        if p == 0 || w.claims > self.sb.blocks || l.hopeless() {
            return Ok(());
        }
        self.check_blk(p)?;
        w.claims += 1;
        if w.t.set_run(p - self.sb.first_data as u64, 1)?.is_some() {
            return Err(Error::Corrupt("a bad block used twice"));
        }
        if level > 0 {
            let b = self.meta(p)?.to_vec();
            for k in 0..b.len() / 4 {
                self.look_bad(l, w, g32(&b, k * 4) as u64, level - 1)?;
            }
        }
        Ok(())
    }

    /// One inode in use: itself, and the blocks it has. Whether it is a directory.
    fn look_inode(&mut self, l: &mut Look, w: &mut Files, ino: u32) -> Result<bool> {
        let i = match self.read_inode(ino) {
            Ok(i) => i,
            Err(e) => {
                let e = broken(e)?;
                if w.first {
                    l.leave(format!("inode {ino}: {e:?}"));
                }
                return Ok(false);
            }
        };
        let blocks = if i.flags() & (FL_INLINE_DATA | FL_EA_INODE) != 0 {
            Err(Error::Unsupported("inline data or an extended attribute inode"))
        } else if i.size() > i64::MAX as u64 {
            Err(Error::Corrupt("a file larger than any can be"))
        } else {
            may_drop(&i).and_then(|()| self.look_blocks_of(l, w, &i))
        };
        let mut count = match blocks {
            Ok(n) => n,
            Err(e) => {
                let e = broken(e)?;
                if w.first {
                    l.leave(format!("inode {ino} extents: {e:?}"));
                }
                return Ok(i.is_dir());
            }
        };
        let acl = i.file_acl();
        let mut whole = !w.first;
        let mut sound = Ok(());
        if acl != 0 {
            count += 1;
            // One block may be many inodes': it is marked once, and must say how many.
            let at = acl.wrapping_sub(self.sb.first_data as u64);
            sound = if w.first { self.check_blk(acl) } else { Ok(()) };
            if sound.is_ok() && at >= w.t.lo() && at < w.t.hi() {
                let n = w.shared.entry(acl).or_insert(0);
                *n += 1;
                if *n == 1 {
                    if w.t.set(at)? {
                        l.leave(format!("block {acl} used twice (inode {ino})"));
                    }
                    whole = false;
                    sound = self.xattrs_sound(&i, true);
                    if w.shared.len() > l.bytes / 8 / SHARE_BYTES
                        && let Some((b, _)) = w.shared.pop_last()
                    {
                        w.t.cut(b - self.sb.first_data as u64);
                    }
                }
            }
        }
        if sound.is_ok() && !whole {
            sound = self.xattrs_sound(&i, false);
        }
        if let Err(e) = sound {
            let e = broken(e)?;
            l.leave(format!("inode {ino} extended attributes: {e:?}"));
        }
        let (bs, sectors) = (self.sb.bs, count * (self.sb.bs as u64 / 512));
        if w.first && i.sectors(bs) != sectors && l.fix(format!("inode {ino}: i_blocks {} but {count} blocks", i.sectors(bs))) {
            let r = self.op(|fs| {
                let mut i = fs.read_inode(ino)?;
                i.set_sectors(sectors, bs);
                fs.write_inode(&mut i)
            });
            l.mended(r)?;
        }
        Ok(i.is_dir())
    }

    /// Puts the blocks of `i` in the table; how many it has.
    fn look_blocks_of(&mut self, l: &mut Look, w: &mut Files, i: &Inode) -> Result<u64> {
        let first = self.sb.first_data as u64;
        let mut walk = self.ext_steps(i)?;
        let mut count = 0;
        while let Some(s) = self.ext_next(i, &mut walk)? {
            let (p, n) = match s {
                Step::Node(b) => (b, 1),
                Step::Run(e) => (e.p, e.len as u64),
            };
            (count, w.claims) = (count + n, w.claims + n);
            if w.claims > self.sb.blocks {
                break;
            }
            if i.ino == self.sb.journal_ino {
                // The journal's blocks are metadata, in the table already: each must be one of them.
                if w.first && (p..p + n).any(|b| !self.in_journal(b)) {
                    l.leave(format!("journal inode {}: a block not loaded as the journal's", i.ino));
                }
            } else if p < first {
                return Err(Error::Corrupt("block number outside the file system"));
            } else if let Some(b) = w.t.set_run(p - first, n)? {
                l.leave(format!("block {} used twice (inode {})", b + first, i.ino));
                if l.hopeless() {
                    break;
                }
            }
        }
        Ok(count)
    }

    /// Group `g`'s block bitmap against the blocks that have an owner.
    fn look_blocks(&mut self, l: &mut Look, t: &Table, g: u32) -> Result<()> {
        let (bs, bpg) = (self.sb.bs as usize, self.sb.bpg as usize);
        let (len, start) = (self.sb.group_len(g) as usize, self.sb.group_start(g));
        let mut want = alloc::vec![0u8; bs];
        t.copy_bits(g as u64 * bpg as u64, &mut want[..bpg / 8]);
        for k in len..bs * 8 {
            set_bit(&mut want, k);
        }
        let gi = self.gd(g)?;
        let uninit = gi.flags & BG_BLOCK_UNINIT != 0;
        let bits = if uninit { self.computed_block_bitmap(g) } else { self.meta(gi.bb)?.to_vec() };
        let before = l.r.mendable;
        let mut wrong = (0..len).filter(|&k| get_bit(&bits, k) != get_bit(&want, k));
        if let Some(k) = wrong.next() {
            let say = if get_bit(&bits, k) { "used" } else { "free" };
            l.fix(format!("block {}: bitmap says {say} ({} more in group {g})", start + k as u64, wrong.count()));
        }
        if (len..bs * 8).any(|k| !get_bit(&bits, k)) {
            l.fix(format!("group {g}: block bitmap padding not set"));
        }
        let free = (0..len).filter(|&k| !get_bit(&want, k)).count() as u32;
        l.free_blocks += free as u64;
        if free != gi.free_blocks {
            l.fix(format!("group {g}: {} free blocks counted {free}", gi.free_blocks));
        }
        // Mended with the inodes', its checksum is right by now: a group is sealed at the commit.
        if self.sb.meta_csum() && l.round != Round::Mend && self.check_bitmap_csum(g, false).is_err() {
            l.fix(format!("group {g}: block bitmap checksum"));
        }
        if l.round == Round::Mend && (l.r.mendable > before || self.check_bitmap_csum(g, false).is_err()) {
            let big = self.sb.desc_size >= 64;
            let r = self.op(|fs| {
                if bits != want {
                    fs.cache.zeroed(gi.bb)?.copy_from_slice(&want);
                }
                let d = fs.gd_mut(g)?;
                if bits != want {
                    let f = g16(d, BG_FLAGS);
                    p16(d, BG_FLAGS, f & !BG_BLOCK_UNINIT);
                }
                gd_set_free_blocks(d, big, free);
                Ok(())
            });
            l.mended(r)?;
        }
        Ok(())
    }

    // ---- names --------------------------------------------------------------------------------

    /// Every directory and the names in it, then every inode against its names; as many rounds as the inodes' table takes.
    fn look_names(&mut self, l: &mut Look) -> Result<()> {
        let (inodes, groups, ipg) = (self.sb.inodes as u64, self.sb.groups, self.sb.ipg);
        let mut lo = 0;
        while lo < inodes {
            // For each inode: who named it last, how often it is meant (names, `.`, `..`), how many names.
            let mut t = Table::slots(lo, inodes, SLOT, l.bytes / 2 / PAGE_BYTES);
            for g in 0..groups {
                l.at(Pass::Names, g, groups);
                for ino in g * ipg + 1..=g * ipg + ipg {
                    if matches!(self.state_of(ino)?, State::Live(_)) && self.mode_links(ino)?.0 & S_IFMT == S_IFDIR {
                        if lo == 0 {
                            l.r.dirs += 1;
                        }
                        if let Err(e) = self.look_dir(l, &mut t, ino, lo == 0) {
                            let e = broken(e)?;
                            l.leave(format!("directory {ino}: {e:?}"));
                        }
                    }
                    if l.hopeless() {
                        return Ok(());
                    }
                }
            }
            self.dirs.clear();
            // A directory not read whole has names nobody counted.
            if l.r.beyond > 0 {
                return Ok(());
            }
            for n in lo..t.hi() {
                self.look_links(l, &t, n as u32 + 1)?;
                if l.hopeless() {
                    return Ok(());
                }
            }
            lo = t.hi();
        }
        Ok(())
    }

    /// Reads directory `d`: its blocks, the names and whom they mean, and its index.
    fn look_dir(&mut self, l: &mut Look, t: &mut Table, d: u32, first: bool) -> Result<()> {
        let di = self.read_inode(d)?;
        let nblocks = self.dir_nblocks(&di)?;
        let (filetype, inodes) = (self.sb.filetype(), self.sb.inodes);
        let hashed = di.flags() & FL_INDEX != 0;
        let small = di.size() <= INDEXED_MAX;
        // A small linear one's names are all compared, as many at a time as there is memory for.
        let parts = if small && !hashed && first { (di.size() * NAME_TIMES).div_ceil(l.bytes as u64 / 4) as u32 } else { 0 };
        // Its own `.`, and the root is its own parent.
        for _ in 0..1 + (d == ROOT_INO) as u32 {
            mean(t, d, None)?;
        }
        let mut walk = self.ext_steps(&di)?;
        let mut expect = 0;
        while let Some(s) = self.ext_next(&di, &mut walk)? {
            let Step::Run(e) = s else { continue };
            if e.unwritten || e.l as u64 != expect || e.end() > nblocks as u64 {
                return Err(Error::Corrupt("directory blocks not contiguous"));
            }
            expect = e.end();
            for k in 0..e.len {
                let (lblk, p) = (e.l + k, e.p + k as u64);
                let b = self.meta(p)?.to_vec();
                let Some(limit) = self.dir_limit(&di, lblk, &b)? else { continue };
                let recs = records(&b, limit, filetype, inodes)?;
                let mut names = BTreeSet::new();
                for (n, r) in recs.iter().enumerate() {
                    let name = &b[r.off + 8..r.off + 8 + r.name_len];
                    if lblk == 0 && n < 2 {
                        if name != [&b"."[..], b".."][n] || r.ino == 0 || r.off != 12 * n {
                            return Err(Error::Corrupt("no . and .. at its beginning"));
                        }
                        // Another directory's, and no checksum to say whose the block is: it may be here by mistake.
                        if n == 0
                            && r.ino != d
                            && !self.sb.meta_csum()
                            && matches!(self.state_of(r.ino)?, State::Live(_))
                            && self.mode_links(r.ino)?.0 & S_IFMT == S_IFDIR
                        {
                            return Err(Error::Corrupt("its first block is another directory's"));
                        }
                        if n == 0 && r.ino != d && l.fix(format!("directory {d}: first entry is not .")) {
                            let r = self.dir_patch(&di, (lblk, p), r.off, Some(d), None);
                            l.mended(r)?;
                        }
                        continue;
                    }
                    if r.ino == 0 {
                        continue;
                    }
                    if name == b"." || name == b".." || (parts == 0 && !names.insert(name)) {
                        return Err(Error::Corrupt("a name twice in a directory"));
                    }
                    let state = self.state_of(r.ino)?;
                    if !matches!(state, State::Live(_)) {
                        if first {
                            let what = if matches!(state, State::Own(_)) { "the file system's own" } else { "free" };
                            l.leave(format!("directory {d}: {:?} names {what} inode {}", String::from_utf8_lossy(name), r.ino));
                        }
                        continue;
                    }
                    let kind = FileType::from_mode(self.mode_links(r.ino)?.0);
                    if filetype && r.ft != kind.dirent() && l.fix(format!("directory {d}: type of {} is wrong", r.ino)) {
                        let r = self.dir_patch(&di, (lblk, p), r.off, None, Some(kind.dirent()));
                        l.mended(r)?;
                    }
                    mean(t, r.ino, Some(d))?;
                    if kind == FileType::Directory {
                        // Its `..`, which must say so.
                        mean(t, d, None)?;
                    } else if first {
                        l.r.files += 1;
                    }
                }
                if lblk == 0 && recs.len() < 2 {
                    return Err(Error::Corrupt("no . and .. at its beginning"));
                }
            }
        }
        if expect != nblocks as u64 {
            return Err(Error::Corrupt("directory blocks not contiguous"));
        }
        if !first {
            return Ok(());
        }
        for part in 0..parts {
            self.look_twice(&di, part, parts)?;
        }
        if !hashed {
            return Ok(());
        }
        let bad = self.dx_verify(&di)?;
        if bad.is_empty() {
            return Ok(());
        }
        // All of it is written in one transaction, or none.
        if !small || nblocks as usize + 64 > self.journal.as_ref().map_or(0, |j| j.capacity()) {
            return Err(Error::Corrupt("the index of a large directory"));
        }
        let mut now = false;
        for s in bad {
            now = l.fix(s);
        }
        if now {
            let hash = self.can_index() && di.size() * NAME_TIMES <= l.bytes as u64 / 4;
            let mut again = |hash: bool| {
                self.op(|fs| {
                    let mut di = fs.read_inode(d)?;
                    if hash { fs.make_hashed_in(&mut di)? } else { fs.deindex(&mut di)? }
                    fs.write_inode(&mut di)
                })
            };
            // Without the memory for all its names, or the blocks for another index, it goes without: that takes neither.
            let r = if hash { again(true) } else { Err(Error::NoMemory) };
            let r = if matches!(r, Err(Error::NoMemory | Error::NoSpace | Error::TooBig)) { again(false) } else { r };
            l.mended(r)?;
        }
        Ok(())
    }

    /// Whether no name is twice in a linear directory, among those of `part` of `parts`.
    fn look_twice(&mut self, d: &Inode, part: u32, parts: u32) -> Result<()> {
        let (filetype, inodes) = (self.sb.filetype(), self.sb.inodes);
        let mut names: BTreeSet<Vec<u8>> = BTreeSet::new();
        for lblk in 0..self.dir_nblocks(d)? {
            let p = self.dir_pblk(d, lblk)?;
            let b = self.meta(p)?.to_vec();
            let Some(limit) = self.dir_limit(d, lblk, &b)? else { continue };
            for r in records(&b, limit, filetype, inodes)? {
                let name = &b[r.off + 8..r.off + 8 + r.name_len];
                if r.ino != 0 && crc32c(!0, name) % parts == part && !names.insert(name.to_vec()) {
                    return Err(Error::Corrupt("a name twice in a directory"));
                }
            }
        }
        Ok(())
    }

    /// Changes whom the record at `off` of a directory's block means, or its kind.
    fn dir_patch(&mut self, d: &Inode, (lblk, p): (u32, u64), off: usize, ino: Option<u32>, ft: Option<u8>) -> Result<()> {
        self.op(|fs| {
            let b = fs.meta(p)?.to_vec();
            let leaf = fs.dir_limit(d, lblk, &b)?.is_some_and(|n| n < b.len());
            let seed = d.csum_seed(fs.sb.seed);
            let b = fs.meta_mut(p)?;
            if let Some(ino) = ino {
                p32(b, off, ino);
            }
            if let Some(ft) = ft {
                p8(b, off + 7, ft);
            }
            if leaf {
                crate::dir::seal_block(b, seed);
            } else if fs.sb.meta_csum() {
                // An index that makes no sense is made again after this.
                match fs.dx_reseal_root(d) {
                    Err(Error::Corrupt(_)) => {}
                    r => return r,
                }
            }
            Ok(())
        })
    }

    /// Inode `ino` against the names that mean it.
    fn look_links(&mut self, l: &mut Look, t: &Table, ino: u32) -> Result<()> {
        let state = self.state_of(ino)?;
        if !matches!(state, State::Live(_) | State::Gone) {
            return Ok(());
        }
        let (parent, refs, names) = t.slot_at(ino as u64 - 1).map_or((0, 0, 0), |s| (g32(s, 0), g16(s, 4), s[6]));
        let orphan = l.orphans.has(ino as u64);
        if state == State::Gone {
            if !orphan && l.fix(format!("inode {ino}: in use with no links, not an orphan")) {
                let r = self.finish(ino);
                l.mended(r)?;
            }
            return Ok(());
        }
        let i = self.read_inode(ino)?;
        let dir = i.is_dir();
        if names != (ino != ROOT_INO) as u8 && (dir || names == 0) {
            let what = if names == 0 { "in use without a name" } else { "a directory with more than one name" };
            l.leave(format!("inode {ino}: {what}"));
            return Ok(());
        }
        let many = refs > LINKS_MOST;
        let nlink = self.sb.ro_compat & feat::RO_DIR_NLINK != 0;
        if many && !(dir && nlink) {
            l.leave(format!("inode {ino}: more names than an inode may have"));
            return Ok(());
        }
        let want = if many { 1 } else { refs };
        if i.links() != want && !(dir && nlink && i.links() == 1) && l.fix(format!("inode {ino}: {} links, {refs} names", i.links())) {
            let r = self.op(|fs| {
                let mut i = fs.read_inode(ino)?;
                i.set_links(want);
                fs.write_inode(&mut i)
            });
            l.mended(r)?;
        }
        // A cut the power stopped, whose list is lost: it goes on. Else a time of deletion is only a leftover.
        let cut = !orphan && l.list_broken && self.blocks_past_end(&i)?;
        if cut || (i.dtime() != 0 && !orphan) {
            let what = if cut { "blocks past its end" } else { "a time of deletion" };
            if l.fix(format!("inode {ino}: {what}")) {
                let r = if cut {
                    self.finish(ino)
                } else {
                    self.op(|fs| {
                        let mut i = fs.read_inode(ino)?;
                        i.set_dtime(0);
                        fs.write_inode(&mut i)
                    })
                };
                l.mended(r)?;
            }
        }
        if dir {
            let up = if ino == ROOT_INO { ROOT_INO } else { parent };
            let p = self.dir_pblk(&i, 0)?;
            if g32(self.meta(p)?, 12) != up && l.fix(format!("directory {ino}: second entry is not .. of {up}")) {
                let r = self.dir_patch(&i, (0, p), 12, Some(up), None);
                l.mended(r)?;
            }
        }
        Ok(())
    }

    /// Whether a regular file has written blocks past its size.
    pub(crate) fn blocks_past_end(&mut self, i: &Inode) -> Result<bool> {
        let end = i.size().div_ceil(self.sb.bs as u64);
        let mut walk = self.ext_steps(i)?;
        let mut past = false;
        while let Some(s) = self.ext_next(i, &mut walk)? {
            past |= matches!(s, Step::Run(e) if !e.unwritten && e.end() > end);
        }
        Ok(past && i.is_reg())
    }

    /// Does what an orphan waits for: gives it back, or cuts it to its size, in as many transactions as that takes.
    fn finish(&mut self, ino: u32) -> Result<()> {
        let mut most = 4096;
        loop {
            match self.op(|fs| fs.finish_orphan(ino, most)) {
                Ok(Some(_)) => return Ok(()),
                Ok(None) => {}
                Err(Error::NoMemory | Error::NoSpace) if most > 1 => most = 1,
                Err(e) => return Err(e),
            }
        }
    }

    // ---- the whole ----------------------------------------------------------------------------

    /// Whether the root leads to every directory. Each has one name, so a walk from the root meets it once or never; it holds
    /// the directories from the root to where it is.
    fn look_tree(&mut self, l: &mut Look) -> Result<()> {
        let mut path = List::new();
        path.push((ROOT_INO, 0u64))?;
        let mut met = 1;
        while let Some((d, pos)) = path.pop() {
            let Some((child, pos)) = self.next_dir(d, pos)? else { continue };
            if path.len() >= l.bytes / 8 / 16 {
                return Err(Error::NoMemory);
            }
            path.push((d, pos))?;
            path.push((child, 0))?;
            met += 1;
        }
        if met != l.r.dirs {
            l.leave(format!("{} directories the root does not lead to", l.r.dirs.saturating_sub(met)));
        }
        Ok(())
    }

    /// The first directory named in `d` from position `pos` on, and the position after it.
    fn next_dir(&mut self, d: u32, pos: u64) -> Result<Option<(u32, u64)>> {
        let di = self.read_inode(d)?;
        let bs = self.sb.bs as u64;
        let (filetype, inodes) = (self.sb.filetype(), self.sb.inodes);
        let mut from = (pos % bs) as usize;
        for lblk in (pos / bs) as u32..self.dir_nblocks(&di)? {
            let p = self.dir_pblk(&di, lblk)?;
            let b = self.meta(p)?.to_vec();
            if let Some(limit) = self.dir_limit(&di, lblk, &b)? {
                for r in records(&b, limit, filetype, inodes)? {
                    let dots = lblk == 0 && r.off < 24;
                    if r.off < from || r.ino == 0 || dots || self.mode_links(r.ino)?.0 & S_IFMT != S_IFDIR {
                        continue;
                    }
                    return Ok(Some((r.ino, lblk as u64 * bs + (r.off + r.rec_len) as u64)));
                }
            }
            from = 0;
        }
        Ok(None)
    }

    /// The super block's counts and checksum.
    fn look_super(&mut self, l: &mut Look) -> Result<()> {
        if l.round == Round::Mend {
            // The groups' counts are right by now, and what was given back since is in them.
            (l.free_blocks, l.free_inodes) = (0, 0);
            for g in 0..self.sb.groups {
                let gi = self.gd(g)?;
                l.free_blocks += gi.free_blocks as u64;
                l.free_inodes += gi.free_inodes as u64;
            }
        }
        let (blocks, inodes) = self.free_counts()?;
        let (free_blocks, free_inodes) = (l.free_blocks, l.free_inodes);
        if blocks != free_blocks {
            l.fix(format!("superblock: {blocks} free blocks counted {free_blocks}"));
        }
        if inodes as u64 != free_inodes {
            l.fix(format!("superblock: {inodes} free inodes counted {free_inodes}"));
        }
        if l.round == Round::Mend && (blocks, inodes as u64) != (free_blocks, free_inodes) {
            let is64 = self.sb.is64();
            let r = self.op(|fs| {
                let sb = fs.sb_mut()?;
                p32(sb, S_FREE_BLOCKS_LO, free_blocks as u32);
                if is64 {
                    p32(sb, S_FREE_BLOCKS_HI, (free_blocks >> 32) as u32);
                }
                p32(sb, S_FREE_INODES, free_inodes as u32);
                Ok(())
            });
            l.mended(r)?;
        }
        // Written, it is sealed; as the disk has it, a mount refused a wrong one.
        let raw = self.sb_bytes()?;
        if l.round != Round::Mend && g32(raw, S_FEATURE_RO_COMPAT) & feat::RO_METADATA_CSUM != 0 && crc32c(!0, &raw[..S_CHECKSUM]) != g32(raw, S_CHECKSUM) {
            l.leave(String::from("superblock checksum"));
        }
        Ok(())
    }

    /// The whole tree as (path, kind, size, contents or link target), sorted: two disks that give the
    /// same list hold the same files. For tests (a power cut must leave one of two such lists).
    pub fn snapshot(&mut self) -> Result<Vec<(Vec<u8>, FileType, u64, Vec<u8>)>> {
        let mut out = Vec::new();
        let mut stack = alloc::vec![(ROOT_INO, Vec::<u8>::new())];
        let mut guard = 0usize;
        while let Some((d, path)) = stack.pop() {
            guard += 1;
            if guard > 10_000_000 {
                return Err(Error::Loop);
            }
            for e in self.list(d)? {
                if e.name == b"." || e.name == b".." {
                    continue;
                }
                let mut p = path.clone();
                p.push(b'/');
                p.extend_from_slice(&e.name);
                let st = self.stat(e.ino)?;
                let body = match st.kind {
                    FileType::Regular => {
                        let mut b = alloc::vec![0u8; st.size.min(1 << 24) as usize];
                        self.read(e.ino, 0, &mut b)?;
                        b
                    }
                    FileType::Symlink => self.readlink(e.ino)?,
                    _ => Vec::new(),
                };
                if st.kind == FileType::Directory {
                    stack.push((e.ino, p.clone()));
                }
                out.push((p, st.kind, st.size, body));
            }
        }
        out.sort();
        Ok(out)
    }
}

/// What is kept through one round of [`Fs::look_files`].
struct Files {
    /// The first round, which looks at each inode by itself too.
    first: bool,
    /// Blocks with an owner, from the first data block on.
    t: Table,
    /// Extended attribute blocks and how many inodes have them.
    shared: BTreeMap<u64, u32>,
    /// Blocks said to be some file's, by all of them together.
    claims: u64,
}

const SLOT: usize = 8;
/// The inodes of the disk's bad blocks and of the room for more groups.
const BAD_INO: u32 = 1;
const RESIZE_INO: u32 = 7;

/// Counts that inode `ino` is meant once more, by a name in directory `by` when there is one.
fn mean(t: &mut Table, ino: u32, by: Option<u32>) -> Result<()> {
    if let Some(s) = t.slot(ino as u64 - 1)? {
        let n = g16(s, 4).saturating_add(1);
        p16(s, 4, n);
        if let Some(d) = by {
            p32(s, 0, d);
            s[6] = s[6].saturating_add(1);
        }
    }
    Ok(())
}
