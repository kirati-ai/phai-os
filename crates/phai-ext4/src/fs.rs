//! The mounted file system: mount (with journal replay), inodes, group descriptors, bitmaps and
//! allocation, the commit of a transaction, and the reading calls.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use crate::bytes::*;
use crate::cache::{BLOCK_MORE, CHANGED_LEAST, CHANGED_MOST, CLEAN_LEAST, Cache, pool_for};
use crate::device::BlockDevice;
use crate::dir::DirCaches;
use crate::extent::{EXTENTS_MAX, Map, Step};
use crate::inode::*;
use crate::journal::{self, Journal};
use crate::layout::*;
use crate::pieces::{List, lay};
use crate::{Error, Result};

/// A time: seconds since 1970 and nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time {
    pub sec: i64,
    pub nsec: u32,
}

impl Time {
    pub const fn new(sec: i64, nsec: u32) -> Time {
        Time { sec, nsec }
    }
}

/// The kind of an inode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileType {
    Regular,
    Directory,
    Symlink,
    CharDevice,
    BlockDevice,
    Fifo,
    Socket,
    Unknown,
}

impl FileType {
    pub(crate) fn from_mode(m: u16) -> FileType {
        match m & S_IFMT {
            S_IFREG => FileType::Regular,
            S_IFDIR => FileType::Directory,
            S_IFLNK => FileType::Symlink,
            S_IFCHR => FileType::CharDevice,
            S_IFBLK => FileType::BlockDevice,
            S_IFIFO => FileType::Fifo,
            S_IFSOCK => FileType::Socket,
            _ => FileType::Unknown,
        }
    }
    /// The directory entry's file type byte.
    pub(crate) fn dirent(self) -> u8 {
        match self {
            FileType::Regular => 1,
            FileType::Directory => 2,
            FileType::CharDevice => 3,
            FileType::BlockDevice => 4,
            FileType::Fifo => 5,
            FileType::Socket => 6,
            FileType::Symlink => 7,
            FileType::Unknown => 0,
        }
    }
    pub(crate) fn from_dirent(t: u8) -> FileType {
        match t {
            1 => FileType::Regular,
            2 => FileType::Directory,
            3 => FileType::CharDevice,
            4 => FileType::BlockDevice,
            5 => FileType::Fifo,
            6 => FileType::Socket,
            7 => FileType::Symlink,
            _ => FileType::Unknown,
        }
    }
    pub(crate) fn mode_bits(self) -> u16 {
        match self {
            FileType::Regular => S_IFREG,
            FileType::Directory => S_IFDIR,
            FileType::Symlink => S_IFLNK,
            FileType::CharDevice => S_IFCHR,
            FileType::BlockDevice => S_IFBLK,
            FileType::Fifo => S_IFIFO,
            FileType::Socket => S_IFSOCK,
            FileType::Unknown => 0,
        }
    }
}

/// What `stat` gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub ino: u32,
    pub kind: FileType,
    /// The whole mode, type bits included.
    pub mode: u16,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
    pub links: u16,
    /// Space used, in 512-byte sectors.
    pub sectors: u64,
    pub atime: Time,
    pub mtime: Time,
    pub ctime: Time,
    pub crtime: Time,
    /// Device numbers (major, minor) of a device inode.
    pub rdev: (u32, u32),
    pub generation: u32,
}

/// One name in a directory, as `readdir` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub ino: u32,
    pub kind: FileType,
    pub name: Vec<u8>,
    /// The position to go on from after this one ([`Fs::readdir`]).
    pub next: u64,
}

/// What `statfs` gives, in blocks and inodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub block_size: u32,
    pub blocks: u64,
    pub free: u64,
    /// What is left for everyone but root: `free` without root's reserve.
    pub available: u64,
    pub inodes: u32,
    pub free_inodes: u32,
}

/// Changes `setattr` makes (`None` leaves a field).
#[derive(Clone, Copy, Debug, Default)]
pub struct SetAttr {
    /// Permission bits (0o7777); the type is kept.
    pub perm: Option<u16>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub atime: Option<Time>,
    pub mtime: Option<Time>,
}

/// How to mount.
#[derive(Clone, Copy, Debug)]
pub struct MountOptions {
    pub read_only: bool,
    /// The most bytes the mount holds, for as long as it stands and while it begins: its tables, the blocks read and changed,
    /// the names of directories, the replay of the journal, and what a call needs while it runs. Not in it are the inodes the
    /// caller holds open (some 32 bytes each), what a call gives back, and the memory given to a check or a repair. Tables come
    /// first, about 200 bytes a group (128 MiB of a disk with 4 KiB blocks); a disk whose tables leave too little is refused
    /// with [`Error::NoMemory`], one whose journal needs more to be replayed with [`Error::ReplayLimit`], and nothing written.
    /// [`MEMORY_LEAST`] is the least for a small disk. The limits below only make parts of it smaller.
    pub memory: usize,
    /// Clean metadata blocks kept in memory.
    pub cache_blocks: usize,
    /// The time to stamp until [`Fs::set_time`] says otherwise.
    pub time: Time,
    /// Commit by itself when this many metadata blocks are dirty (0: only on [`Fs::sync`]
    /// and when the journal needs it).
    pub commit_every: usize,
    /// The most log blocks a journal replay at mount keeps track of (about 72 bytes each, with its SHA-256; the copies'
    /// bytes are never held): the tags of the transaction being read, the places of its revoke blocks
    /// and the home blocks found so far. A journal needing more is refused with [`Error::ReplayLimit`]
    /// and nothing written: it may be valid, and a mount with a larger limit replays it.
    pub replay_limit: usize,
    /// The most bytes of tables the mount may hold for as long as it stands: where the file system's own blocks and the
    /// journal's lie, some three runs a group. A disk needing more is refused with [`Error::NoMemory`] and nothing written.
    /// 0: nothing may be held, so no disk is mounted. Reckoned as [`RUN_BYTES`] says; the replay's memory is apart.
    pub tables_limit: usize,
}

/// What one run in a table takes of the kernel's heap, at most. A map's node holds up to 11 runs and at least 5, with one more
/// for each node in the nodes above: a leaf of 192 bytes for 6 runs is 32, a node above (288 bytes, given 384) for each 6
/// leaves 11 more, those above them 2: 45, and 47 with what is left over at the end of a slab's page and the slabs' own table.
/// tests/l25.rs counts it.
const RUN_BYTES: usize = 48;
/// A piece of the journal is in two tables, and once more in the journal's own list, of 24 bytes in pages of 170.
const JOURNAL_RUN_BYTES: usize = RUN_BYTES + 32;
/// Why a disk whose orphans could not be finished is only read.
fn orphans_left(e: Error, broken: &'static str) -> &'static str {
    match e {
        Error::NoSpace => "the journal is too small to finish the orphans",
        // Linux left it so: nothing on the disk is wrong, but only a repair or Linux can give its blocks back.
        crate::extent::BLOCK_MAPPED => "an orphan without extents",
        _ => broken,
    }
}
const GD_CSUM: &str = "group descriptor checksum";
const GD_COUNTS: &str = "group descriptor counts";
/// The most runs one transaction frees, whatever memory the mount has.
const FREES_MOST: usize = 1 << 16;
/// Groups whose first free inode is remembered.
const HINTS_MOST: usize = 4096;
/// The least [`MountOptions::memory`] that mounts a disk of 4 KiB blocks, of a few groups.
pub const MEMORY_LEAST: usize = 1 << 20;

/// What the calls themselves take while they run: a walk down a tree holds a block of each level, a split two directory
/// blocks with their names.
const fn working(bs: usize) -> usize {
    (48 << 10) + 40 * bs
}

impl Default for MountOptions {
    fn default() -> Self {
        MountOptions {
            read_only: false,
            memory: 64 << 20,
            cache_blocks: 4096,
            time: Time::new(0, 0),
            commit_every: 0,
            replay_limit: crate::journal::DEFAULT_REPLAY_LIMIT,
            tables_limit: 16 << 20,
        }
    }
}

/// What a disk is opened for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Open {
    /// To be used: marked or broken, it is only read.
    Use,
    /// To be looked at before a repair: nothing is written, and why it may not be is told apart from what a repair mends.
    Look,
    /// To be repaired: written, whatever a repair mends.
    Mend,
}

/// A mounted ext4 file system on a device `D`. Unmount with [`Fs::unmount`] to leave the disk clean;
/// dropping it instead leaves a disk whose journal is replayed at the next mount (as after a power cut).
pub struct Fs<D: BlockDevice> {
    pub(crate) dev: D,
    pub(crate) sb: Super,
    pub(crate) cache: Cache,
    pub(crate) rw: bool,
    pub(crate) ro_reason: Option<&'static str>,
    /// What the groups say is free, when the disk is only read: the superblock's totals may be behind (`add_up_free`), and are
    /// not mended there.
    totals: Option<(u64, u32)>,
    pub(crate) journal: Option<Journal>,
    pub(crate) pending_free: List<(u64, u64)>,
    pub(crate) dirty_groups: BTreeSet<u32>,
    /// Those of them the change under way added, taken out again when it is undone.
    new_groups: List<u32>,
    pub(crate) dirs: DirCaches,
    pub(crate) now: Time,
    /// The blocks that hold file system metadata (superblock copies, descriptor tables, bitmaps, inode tables, the
    /// journal): runs by their first block, each within one group. A bitmap that calls one free is corrupt.
    pub(crate) meta: BTreeMap<u64, u64>,
    /// The journal's own blocks (its log's extents and its extent tree's nodes), as runs: they are in
    /// `meta` too, so nothing allocates them, and the block bitmap must mark them used.
    pub(crate) journal_blocks: BTreeMap<u64, u64>,
    pub(crate) next_gen: u32,
    /// By group: no inode below this index is free (a hint, so allocation does not rescan). None for a group not looked at.
    pub(crate) inode_hint: BTreeMap<u32, u32>,
    /// The group whose inode table was asked for last, and where that table begins: asked at every look at an inode.
    pub(crate) table_of: Option<(u32, u64)>,
    /// The room for one inode's bytes while its file is read, kept from read to read; nothing in it counts between them.
    hand: Vec<u8>,
    pub(crate) commit_every: usize,
    tables_limit: usize,
    pub(crate) replayed: usize,
    /// Inodes the VFS holds open, and how many times ([`Fs::open_ref`]).
    pub(crate) open: alloc::collections::BTreeMap<u32, u32>,
    /// Who the changes are made for: uid, gid, and whether they may use the blocks kept for root.
    pub(crate) caller: (u32, u32, bool),
    pub(crate) orphans_freed: usize,
    /// A commit failed: what was changed since the one before is lost, and whoever asks for it to be kept is told so.
    failed: bool,
    /// What the mount may hold in all.
    memory: usize,
    /// The most runs freed in one transaction.
    pub(crate) frees_most: usize,
    hints_most: usize,
    /// A last name is being taken from a file too large to be freed at once ([`Fs::op_dropping`]), and which that was.
    pub(crate) by_steps: bool,
    pub(crate) dropped: Option<u32>,
}

impl<D: BlockDevice> Fs<D> {
    /// Mounts the file system on `dev`: checks the superblock and every group descriptor, replays the
    /// journal when it holds transactions (read through an overlay, never written, on a read-only mount,
    /// or when what the replay would leave fails a check: a changed geometry is refused; a superblock that
    /// may not be written (it is asked all that the disk's own was), a copy with a wrong checksum, a descriptor
    /// with a wrong checksum, a journal inode that is no longer the journal replayed, a home block inside
    /// the journal, or a bitmap calling the journal free mount read-only), and on a read-write mount
    /// marks the disk as in use (`needs_recovery`) and opens the journal.
    pub fn mount(dev: D, opts: MountOptions) -> Result<Fs<D>> {
        Fs::open_for(dev, opts, Open::Use)
    }

    /// As [`Fs::mount`]. For a repair, what it mends (the marks, checksums and counts of the groups, the orphans) is no reason
    /// for reading only; every other reason holds.
    pub(crate) fn open_for(mut dev: D, opts: MountOptions, what: Open) -> Result<Fs<D>> {
        let size = dev.size();
        let mut raw = alloc::vec![0u8; 1024];
        if size < 2048 {
            return Err(Error::Corrupt("device too small"));
        }
        dev.read_at(1024, &mut raw).map_err(|_| Error::Io)?;
        let sb = Super::parse(&raw, size)?;
        let used = what == Open::Use;
        let why_only_read = |sb: &Super| if used { sb.read_only_reason() } else { sb.unwritable() };
        let ro_reason = if opts.read_only { Some("mounted read-only") } else { why_only_read(&sb) };
        let bs = sb.bs as usize;
        let mut fs = Fs {
            dev,
            sb,
            cache: Cache::new(bs, opts.cache_blocks),
            rw: false,
            ro_reason,
            totals: None,
            journal: None,
            pending_free: List::new(),
            dirty_groups: BTreeSet::new(),
            new_groups: List::new(),
            dirs: DirCaches::new(),
            now: opts.time,
            meta: BTreeMap::new(),
            journal_blocks: BTreeMap::new(),
            next_gen: (opts.time.sec as u32).wrapping_mul(2_654_435_761) | 1,
            inode_hint: BTreeMap::new(),
            table_of: None,
            hand: Vec::new(),
            commit_every: opts.commit_every,
            tables_limit: opts.tables_limit,
            replayed: 0,
            open: alloc::collections::BTreeMap::new(),
            caller: (0, 0, true),
            orphans_freed: 0,
            failed: false,
            memory: opts.memory,
            frees_most: FREES_MOST,
            hints_most: HINTS_MOST,
            by_steps: false,
            dropped: None,
        };
        // The blocks read while the mount begins are few: what they may take is not known before the tables are.
        fs.cache.limit(2 * CLEAN_LEAST, 2 * CLEAN_LEAST, CHANGED_LEAST);
        let begin = opts.memory.saturating_sub(working(bs) + 2 * CLEAN_LEAST * (bs + BLOCK_MORE));
        fs.tables_limit = opts.tables_limit.min(begin);
        // Two bitmaps and an inode table for each group at the least: told before anything is made for them.
        let least = fs.sb.groups as u64 * 3 * RUN_BYTES as u64;
        if least > fs.tables_limit as u64 {
            return Err(Error::NoMemory);
        }
        if fs.sb.journal_ino != 0 {
            let jg = (fs.sb.journal_ino - 1) / fs.sb.ipg;
            fs.gd_for(jg, what)?;
            let jino = fs.read_inode(fs.sb.journal_ino)?;
            let pieces = fs.tables_limit / JOURNAL_RUN_BYTES;
            let (exts, nodes) = match fs.ext_walk(&jino, EXTENTS_MAX.min(pieces)) {
                Err(Error::TooBig) if pieces < EXTENTS_MAX => return Err(Error::NoMemory),
                Err(Error::TooBig) => return Err(Error::Corrupt("a journal in too many pieces")),
                r => r?,
            };
            let jsize = jino.size();
            let mut j = Journal::load(&mut fs.dev, &fs.sb, exts, jsize)?;
            for (s, l) in j.map.iter().map(|e| (e.p, e.len as u64)).chain(nodes.iter().map(|&n| (n, 1))) {
                if fs.tables_bytes(0) + JOURNAL_RUN_BYTES > fs.tables_limit {
                    return Err(Error::NoMemory);
                }
                if !lay(&mut fs.journal_blocks, s, l) {
                    return Err(Error::Corrupt("file system metadata overlaps"));
                }
            }
            let mut replay_pending: Option<u32> = None;
            if j.needs_recovery() {
                let (blocks, next, whole) = {
                    // All but the tables, those still to be made too.
                    let room = begin.saturating_sub(fs.tables_bytes(0) + fs.journal_blocks.len() * RUN_BYTES).saturating_sub(2 * least as usize);
                    journal::replay(&mut fs.dev, &j, &fs.sb, opts.replay_limit.min(room / journal::REPLAY_BYTES))?
                };
                if !whole {
                    // What it belongs with would be written without it.
                    fs.ro_reason.get_or_insert("a block in the journal has a wrong checksum");
                }
                fs.replayed = blocks.len();
                // Replayed blocks are staged in the overlay first (they are read from the log in place
                // of their homes), and the superblock, descriptors, metadata layout and the journal's
                // own inode they make are checked before any home block is written.
                if blocks.keys().any(|&h| fs.in_journal(h)) {
                    fs.ro_reason.get_or_insert("the journal replays a block over the journal");
                }
                fs.cache.overlay = blocks;
                fs.tables_limit = fs.tables_limit.min(begin.saturating_sub(fs.cache.overlay.len() * journal::REPLAY_BYTES));
                if fs.ro_reason.is_none() {
                    replay_pending = Some(next);
                } else {
                    j.seq = next;
                }
            }
            let why = if used { j.writable_reason() } else { j.unwritable() };
            fs.ro_reason = fs.ro_reason.or(why);
            fs.journal = Some(j);
            fs.cache.clear();
            fs.table_of = None;
            // The replay may have changed the superblock: read it again through the overlay.
            let mut raw = alloc::vec![0u8; 1024];
            if fs.cache.overlay.contains_key(&fs.sb.sb_blk) {
                let (blk, off) = (fs.sb.sb_blk, fs.sb.sb_off);
                let b = fs.cache.get(&mut fs.dev, blk)?;
                if b.len() < off + 1024 {
                    return Err(Error::Corrupt("replayed superblock truncated"));
                }
                raw.copy_from_slice(&b[off..off + 1024]);
                fs.cache.clear();
                fs.table_of = None;
            } else {
                fs.dev.read_at(1024, &mut raw).map_err(|_| Error::Io)?;
            }
            let nsb = Super::parse(&raw, size)?;
            if nsb.geometry() != fs.sb.geometry() {
                return Err(Error::Corrupt("journal replay changed the geometry"));
            }
            fs.sb = nsb;
            // It is asked what the first was, before a block is written home (review L31).
            if let Some(why) = why_only_read(&fs.sb) {
                fs.ro_reason.get_or_insert(why);
            }
            if replay_pending.is_some() {
                // Every descriptor and the metadata layout, as the replay leaves them.
                for g in 0..fs.sb.groups {
                    fs.gd_for(g, what)?;
                }
                fs.build_meta()?;
                // The journal's inode as the replay leaves it must still be the journal that was
                // loaded and replayed: the same extents, the same tree nodes, the same size. One that
                // differs (or cannot be read) would leave a disk whose next mount finds no journal.
                let same = match fs.read_inode(fs.sb.journal_ino).and_then(|i| fs.is_journal(&i, jsize, &nodes)) {
                    Ok(same) => same,
                    Err(e @ (Error::Io | Error::NoMemory)) => return Err(e),
                    Err(_) => false,
                };
                if !same {
                    fs.ro_reason.get_or_insert("the journal replay changes the journal's inode");
                }
                fs.check_journal_bitmap(what)?;
                fs.cache.clear();
                fs.table_of = None;
            }
            if let Some(next) = replay_pending {
                if fs.ro_reason.is_none() && what != Open::Look {
                    // Known to be enough before the first write.
                    fs.share_out(&opts, 0)?;
                    fs.cache.limit(2 * CLEAN_LEAST, 2 * CLEAN_LEAST, CHANGED_LEAST);
                    let blocks = core::mem::take(&mut fs.cache.overlay);
                    let mut data = alloc::vec![0u8; bs];
                    // Every copy read again and compared before the first write, so a device that
                    // answers differently now is refused with nothing written; then each is written
                    // from the bytes just compared (a change in between stops the replay: what was
                    // written is committed copies, and the journal stays to be replayed).
                    for c in blocks.values() {
                        c.read(&mut fs.dev, &mut data)?;
                    }
                    for (&home, c) in &blocks {
                        c.read(&mut fs.dev, &mut data)?;
                        fs.dev.write_at(home * bs as u64, &data).map_err(|_| Error::Io)?;
                    }
                    fs.dev.flush().map_err(|_| Error::Io)?;
                    if let Some(j) = fs.journal.as_mut() {
                        j.set_clean(&mut fs.dev, next)?;
                    }
                    fs.tables_limit = opts.tables_limit.min(begin);
                } else if let Some(j) = fs.journal.as_mut() {
                    j.seq = next;
                }
            }
        }
        for g in 0..fs.sb.groups {
            fs.gd_for(g, what)?;
        }
        fs.build_meta()?;
        fs.check_journal_bitmap(what)?;
        if fs.sb.meta_csum() && used {
            for g in 0..fs.sb.groups {
                if let Err(Error::Corrupt(msg)) = fs.check_bitmap_csum(g, false) {
                    fs.ro_reason.get_or_insert(msg);
                    break;
                }
                if let Err(Error::Corrupt(msg)) = fs.check_bitmap_csum(g, true) {
                    fs.ro_reason.get_or_insert(msg);
                    break;
                }
            }
        }
        fs.share_out(&opts, fs.cache.overlay.len())?;
        if fs.ro_reason.is_none() && what != Open::Look {
            fs.rw = true;
            let now = fs.now;
            let sb = fs.sb_mut()?;
            let inc = g32(sb, S_FEATURE_INCOMPAT);
            p32(sb, S_FEATURE_INCOMPAT, inc | feat::INCOMPAT_RECOVER);
            let mc = g16(sb, S_MNT_COUNT);
            p16(sb, S_MNT_COUNT, mc.wrapping_add(1));
            p32(sb, S_MTIME, now.sec as u32);
            p32(sb, S_WTIME, now.sec as u32);
            if what == Open::Use {
                fs.add_up_free()?;
            }
            fs.write_dirty_home()?;
            let dev = &mut fs.dev;
            if let Some(j) = fs.journal.as_mut() {
                j.start(dev)?;
            }
            if what == Open::Mend {
                return Ok(fs);
            }
            // Files unlinked while open, or cut short, when the power went: finished now.
            if fs.sb.compat & feat::COMPAT_ORPHAN_FILE != 0 && fs.sb.orphan_file_inum != 0 {
                match fs.process_orphan_file() {
                    Ok(()) => {}
                    Err(e @ (Error::Io | Error::NoMemory)) => return Err(e),
                    Err(e) => {
                        fs.rw = false;
                        fs.ro_reason = Some(orphans_left(e, "the orphan file is corrupt"));
                    }
                }
            }
            if fs.sb.last_orphan != 0 {
                match fs.process_orphans() {
                    Ok(()) => {}
                    Err(e @ (Error::Io | Error::NoMemory)) => return Err(e),
                    Err(e) => {
                        fs.rw = false;
                        fs.ro_reason = Some(orphans_left(e, "the orphan list is corrupt"));
                    }
                }
            }
        }
        if what == Open::Use && !fs.rw {
            fs.totals = Some(fs.groups_free().map(|(b, i)| (b, i as u32))?);
        }
        Ok(fs)
    }

    /// Whether inode `i` is still the journal that was loaded: the same size, extents and tree blocks.
    fn is_journal(&mut self, i: &Inode, size: u64, nodes: &List<u64>) -> Result<bool> {
        let (mut runs, mut blocks) = (0, 0);
        let mut walk = self.ext_steps(i)?;
        while let Some(s) = self.ext_next(i, &mut walk)? {
            let same = match s {
                Step::Node(b) => {
                    blocks += 1;
                    nodes.get(blocks - 1) == Some(&b)
                }
                Step::Run(e) => {
                    runs += 1;
                    self.journal.as_ref().is_some_and(|j| j.map.get(runs - 1) == Some(&e))
                }
            };
            if !same {
                return Ok(false);
            }
        }
        Ok(i.size() == size && blocks == nodes.len() && self.journal.as_ref().is_some_and(|j| j.map.len() == runs))
    }

    /// Gives each part its share of what the tables and a replay read in place (`overlay` blocks) leave of the memory: a
    /// quarter for the names of directories, a sixteenth for small lists, the rest for blocks. [`Error::NoMemory`] when it is
    /// too little for a change.
    fn share_out(&mut self, opts: &MountOptions, overlay: usize) -> Result<()> {
        let bs = self.sb.bs as usize;
        let held = working(bs) + self.tables_bytes(self.meta.len()) + overlay * journal::REPLAY_BYTES;
        let rest = self.memory.saturating_sub(held);
        let names = (rest / 4).min(crate::dir::NAMES_MOST);
        let lists = (rest / 16).min(1 << 20);
        let pool = (rest - names - lists) / (bs + BLOCK_MORE);
        if pool < pool_for(CHANGED_LEAST) {
            return Err(Error::NoMemory);
        }
        let most = ((pool - CLEAN_LEAST) / 5 * 4).min(CHANGED_MOST);
        self.cache.limit(pool.min(pool_for(most) + opts.cache_blocks), opts.cache_blocks, most);
        self.dirs.most = names;
        self.hints_most = (lists / 4 / 32).min(HINTS_MOST);
        self.frees_most = (lists / 4 / 16).min(FREES_MOST);
        if let Some(j) = self.journal.as_mut() {
            j.homes_most = pool_for(most) + lists / 2 / 32;
        }
        Ok(())
    }

    /// Something is broken that a repair mends: to be used, the disk is only read.
    fn broken(&mut self, what: Open, why: &'static str) {
        if what == Open::Use {
            self.ro_reason.get_or_insert(why);
        }
    }

    /// Asks group `g`'s descriptor all a mount needs of it.
    fn gd_for(&mut self, g: u32, what: Open) -> Result<()> {
        match self.check_gd(g) {
            Err(Error::Corrupt(why)) if why == GD_CSUM || (why == GD_COUNTS && what != Open::Use) => {
                self.broken(what, why);
                Ok(())
            }
            r => r,
        }
    }

    /// Commits what is pending, closes the journal and marks the disk clean; gives the device back.
    ///
    /// On an error nothing is left to ask, and the disk is this: every change synced before is on it; those since are all on
    /// it or none, as one transaction; and it still says it is in use (`needs_recovery`), so the next mount replays the journal
    /// and goes on from there. Only when the very last flush is refused may it say it is clean, and then all of it was written
    /// before. An error is also the answer after a commit that failed earlier.
    pub fn unmount(mut self) -> Result<D> {
        if self.failed {
            return Err(Error::Io);
        }
        if self.rw {
            self.sync()?;
            if let Some(j) = self.journal.as_mut() {
                j.stop(&mut self.dev)?;
            }
            let now = self.now;
            let sb = self.sb_mut()?;
            let inc = g32(sb, S_FEATURE_INCOMPAT);
            p32(sb, S_FEATURE_INCOMPAT, inc & !feat::INCOMPAT_RECOVER);
            p32(sb, S_WTIME, now.sec as u32);
            self.write_dirty_home()?;
        }
        Ok(self.dev)
    }

    /// Leaves the mark on the disk that errors were found (`s_state`), as Linux does, and writes nothing after it: until a
    /// repair clears it, every mount is for reading only. It goes past the journal, for what is not committed must not follow
    /// it, and a mount asks the disk's super block before the journal's copy. Whether the mark is there and durable; it is
    /// not when the file system was only read, the disk refused a write, or what stands in the super block's place is not one.
    pub fn mark_errors(&mut self) -> bool {
        if !self.rw || self.dev.write_failed() {
            return false;
        }
        self.rw = false;
        self.ro_reason = Some("the disk is marked as having errors");
        self.write_mark().is_ok()
    }

    fn write_mark(&mut self) -> Result<()> {
        let bs = self.sb.bs as usize;
        // The super block is at byte 1024: a block of its own, or inside block 0.
        let (at, inside) = if bs == 1024 { (1024, 0) } else { (0, 1024) };
        let mut b = Vec::new();
        b.try_reserve_exact(bs).map_err(|_| Error::NoMemory)?;
        b.resize(bs, 0);
        self.dev.read_at(at, &mut b).map_err(|_| Error::Io)?;
        let raw = &mut b[inside..inside + 1024];
        // One that is broken itself is not given a good checksum.
        Super::parse(raw, self.dev.size())?;
        let state = g16(raw, S_STATE);
        p16(raw, S_STATE, state | STATE_ERRORS);
        sb_set_csum(&self.sb, raw);
        self.dev.write_at(at, &b).map_err(|_| Error::Io)?;
        self.dev.flush().map_err(|_| Error::Io)
    }

    /// What the disk says of the writes it took ([`BlockDevice::write_failed`]).
    pub fn write_failed(&self) -> bool {
        self.dev.write_failed()
    }

    /// Gives the device back as it is, without committing (what a power cut leaves; for tests).
    pub fn into_device(self) -> D {
        self.dev
    }

    /// The device, to look at (for tests).
    pub fn device(&self) -> &D {
        &self.dev
    }

    /// Why the file system is read-only, or `None` when it can be written.
    pub fn read_only_reason(&self) -> Option<&'static str> {
        if self.rw { None } else { self.ro_reason.or(Some("an earlier write failed")) }
    }

    /// The largest size a file may have.
    pub fn max_file_size(&self) -> u64 {
        (self.sb.max_lblocks() * u64::from(self.sb.bs)).min(i64::MAX as u64)
    }

    /// The block size.
    pub fn block_size(&self) -> u32 {
        self.sb.bs
    }
    /// Blocks in the file system.
    pub fn blocks(&self) -> u64 {
        self.sb.blocks
    }
    /// How many metadata blocks the journal replay at mount put back.
    pub fn replayed_blocks(&self) -> usize {
        self.replayed
    }
    /// Sets the time new changes are stamped with.
    pub fn set_time(&mut self, t: Time) {
        self.now = t;
    }
    /// Free blocks and free inodes as the superblock counts them.
    /// How many orphan inodes the mount finished (freed, or cut to their size).
    pub fn orphans_processed(&self) -> usize {
        self.orphans_freed
    }

    /// Who the next changes are made for. Blocks the superblock keeps for root (`s_r_blocks_count`) go
    /// only to uid 0, the reserved uid or gid (`s_def_resuid`, `s_def_resgid`), or a caller allowed them
    /// (`may_use_reserve`, as CAP_SYS_RESOURCE); others get `NoSpace` first. Root by default.
    pub fn set_caller(&mut self, uid: u32, gid: u32, may_use_reserve: bool) {
        self.caller = (uid, gid, may_use_reserve);
    }

    /// How many blocks a caller who may not use root's reserve can still take.
    fn unreserved(&mut self) -> Result<Option<u64>> {
        let (uid, gid, cap) = self.caller;
        if cap || uid == 0 || uid == self.sb.resuid || gid == self.sb.resgid || self.sb.r_blocks == 0 {
            return Ok(None);
        }
        let (free, _) = self.free_counts()?;
        Ok(Some(free.saturating_sub(self.sb.r_blocks)))
    }

    /// What there is and what is free, as the superblock counts it.
    pub fn counts(&mut self) -> Result<Counts> {
        let (free, free_inodes) = self.free_counts()?;
        Ok(Counts {
            block_size: self.sb.bs,
            blocks: self.sb.blocks,
            free,
            available: free.saturating_sub(self.sb.r_blocks),
            inodes: self.sb.inodes,
            free_inodes,
        })
    }

    pub fn free_counts(&mut self) -> Result<(u64, u32)> {
        if let Some(t) = self.totals {
            return Ok(t);
        }
        let (blk, off) = (self.sb.sb_blk, self.sb.sb_off);
        let is64 = self.sb.is64();
        let b = &self.cache.get(&mut self.dev, blk)?[off..off + 1024];
        let mut fb = g32(b, S_FREE_BLOCKS_LO) as u64;
        if is64 {
            fb |= (g32(b, S_FREE_BLOCKS_HI) as u64) << 32;
        }
        Ok((fb, g32(b, S_FREE_INODES)))
    }

    // ---- blocks -------------------------------------------------------------------------------

    pub(crate) fn check_blk(&self, blk: u64) -> Result<()> {
        if blk < self.sb.first_data as u64 || blk >= self.sb.blocks {
            return Err(Error::Corrupt("block number outside the file system"));
        }
        Ok(())
    }
    pub(crate) fn meta(&mut self, blk: u64) -> Result<&[u8]> {
        if blk >= self.sb.blocks {
            return Err(Error::Corrupt("block number outside the file system"));
        }
        self.cache.get(&mut self.dev, blk)
    }
    pub(crate) fn meta_mut(&mut self, blk: u64) -> Result<&mut [u8]> {
        if blk >= self.sb.blocks {
            return Err(Error::Corrupt("block number outside the file system"));
        }
        self.cache.get_mut(&mut self.dev, blk)
    }
    pub(crate) fn sb_mut(&mut self) -> Result<&mut [u8]> {
        let (blk, off) = (self.sb.sb_blk, self.sb.sb_off);
        Ok(&mut self.cache.get_mut(&mut self.dev, blk)?[off..off + 1024])
    }

    /// Writes every dirty block straight home and flushes (at mount and unmount, with no transaction).
    pub(crate) fn write_dirty_home(&mut self) -> Result<()> {
        self.seal_sb()?;
        let bs = self.sb.bs as u64;
        for (b, data) in self.cache.dirty() {
            self.dev.write_at(b * bs, data).map_err(|_| Error::Io)?;
        }
        self.dev.flush().map_err(|_| Error::Io)?;
        self.cache.mark_clean();
        Ok(())
    }

    fn seal_sb(&mut self) -> Result<()> {
        let sb = self.sb.clone();
        let raw = self.sb_mut()?;
        sb_set_csum(&sb, raw);
        Ok(())
    }

    // ---- group descriptors --------------------------------------------------------------------

    pub(crate) fn gd(&mut self, g: u32) -> Result<GdInfo> {
        if g >= self.sb.groups {
            return Err(Error::Corrupt("group number"));
        }
        let (blk, off) = self.sb.gd_loc(g);
        let ds = self.sb.desc_size as usize;
        let big = ds >= 64;
        let b = self.cache.get(&mut self.dev, blk)?;
        let d = Gd { b: &b[off..off + ds], big };
        Ok(GdInfo {
            bb: d.block_bitmap(),
            ib: d.inode_bitmap(),
            it: d.inode_table(),
            free_blocks: d.free_blocks(),
            free_inodes: d.free_inodes(),
            used_dirs: d.used_dirs(),
            flags: d.flags(),
            itable_unused: d.itable_unused(),
        })
    }

    /// A group descriptor's bytes to change (its checksum is set at commit).
    pub(crate) fn gd_mut(&mut self, g: u32) -> Result<&mut [u8]> {
        self.table_of = None;
        let (blk, off) = self.sb.gd_loc(g);
        let ds = self.sb.desc_size as usize;
        if !self.dirty_groups.contains(&g) {
            // A commit changes them too, and makes no list: nothing it needs may be refused (reviews L24, L53).
            if self.cache.changing() {
                self.new_groups.push(g)?;
            }
            self.dirty_groups.insert(g);
        }
        Ok(&mut self.cache.get_mut(&mut self.dev, blk)?[off..off + ds])
    }

    fn check_gd(&mut self, g: u32) -> Result<()> {
        let (blk, off) = self.sb.gd_loc(g);
        let ds = self.sb.desc_size as usize;
        let sb = self.sb.clone();
        let b = self.meta(blk)?;
        let desc = &b[off..off + ds];
        let csum_bad = gd_csum(&sb, g, desc).is_some_and(|c| g16(desc, BG_CHECKSUM) != c);
        let gi = self.gd(g)?;
        let tb = self.sb.itable_blocks() as u64;
        let ok = |x: u64, n: u64| x >= sb.first_data as u64 && x.checked_add(n).is_some_and(|e| e <= sb.blocks);
        if !ok(gi.bb, 1) || !ok(gi.ib, 1) || !ok(gi.it, tb) {
            return Err(Error::Corrupt("group descriptor points outside the file system"));
        }
        if gi.free_blocks > self.sb.group_len(g) || gi.free_inodes > self.sb.ipg || gi.itable_unused > self.sb.ipg || gi.used_dirs > self.sb.ipg {
            return Err(Error::Corrupt(GD_COUNTS));
        }
        if csum_bad {
            return Err(Error::Corrupt(GD_CSUM));
        }
        Ok(())
    }

    fn build_meta(&mut self) -> Result<()> {
        // The one before goes first: two of them would pass the limit.
        self.meta.clear();
        let mut meta = BTreeMap::new();
        let sb = self.sb.clone();
        let most = self.tables_limit.saturating_sub(self.tables_bytes(0)) / RUN_BYTES;
        let push = |meta: &mut BTreeMap<u64, u64>, mut s: u64, mut len: u64| -> Result<()> {
            while len > 0 {
                let g = sb.group_of(s);
                let end = sb
                    .group_start(g)
                    .checked_add(sb.group_len(g) as u64)
                    .ok_or(Error::Corrupt("group range overflow"))?;
                let avail = end
                    .checked_sub(s)
                    .filter(|&a| a > 0)
                    .ok_or(Error::Corrupt("metadata block outside group"))?;
                let take = core::cmp::min(len, avail);
                if g >= sb.groups {
                    return Err(Error::Corrupt("metadata block group out of range"));
                }
                if meta.len() >= most {
                    return Err(Error::NoMemory);
                }
                if !lay(meta, s, take) {
                    return Err(Error::Corrupt("file system metadata overlaps"));
                }
                s = s.checked_add(take).ok_or(Error::Corrupt("metadata range overflow"))?;
                len -= take;
            }
            Ok(())
        };
        for g in 0..sb.groups {
            if sb.has_super(g) {
                let s = sb.group_start(g);
                let span = 1u64
                    .checked_add(sb.gdt_blocks as u64)
                    .and_then(|v| v.checked_add(sb.reserved_gdt as u64))
                    .ok_or(Error::Corrupt("group metadata span overflow"))?;
                push(&mut meta, s, span)?;
            }
            let gi = self.gd(g)?;
            push(&mut meta, gi.bb, 1)?;
            push(&mut meta, gi.ib, 1)?;
            push(&mut meta, gi.it, sb.itable_blocks() as u64)?;
        }
        for (&s, &l) in &self.journal_blocks {
            push(&mut meta, s, l)?;
        }
        // resize_inode: inode 7 maps the reserved GDT blocks (counted above) through its double-indirect block
        // (i_block[13]), which mkfs.ext4 puts anywhere (block 4384 on ค5.7's Alpine image) and marks used: it is
        // the file system's own, as the journal's blocks are.
        if sb.compat & feat::COMPAT_RESIZE_INODE != 0 && sb.reserved_gdt > 0 {
            let ri = self.read_inode(7)?;
            let dind = ri.raw.get(0x28 + 13 * 4..0x28 + 14 * 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            if dind != 0 {
                if dind as u64 >= sb.blocks {
                    return Err(Error::Corrupt("resize inode's block outside the disk"));
                }
                push(&mut meta, dind as u64, 1)?;
            }
        }
        self.meta = meta;
        Ok(())
    }

    /// Refuses a run that lies over the file system's own blocks or the journal: no file has them (review L28).
    pub(crate) fn not_ours(&self, s: u64, len: u64) -> Result<()> {
        // The last run that begins before the end of this one is the only one that can reach furthest: none lie over each other.
        match self.meta.range(..s.saturating_add(len)).next_back() {
            Some((&a, &n)) if a + n > s => Err(Error::Corrupt("a file with the file system's own blocks")),
            _ => Ok(()),
        }
    }

    /// What the tables take, the metadata's of `runs` runs.
    fn tables_bytes(&self, runs: usize) -> usize {
        self.journal_blocks.len() * JOURNAL_RUN_BYTES + runs * RUN_BYTES
    }

    /// Remembers that no inode of `g` below `below` is free.
    fn set_hint(&mut self, g: u32, below: u32) {
        if self.inode_hint.len() >= self.hints_most {
            self.inode_hint.clear();
        }
        self.inode_hint.insert(g, below);
    }

    /// The metadata's runs in group `g`.
    pub(crate) fn meta_in(&self, g: u32) -> impl Iterator<Item = (u64, u64)> + '_ {
        let start = self.sb.group_start(g);
        self.meta.range(start..start.saturating_add(self.sb.group_len(g) as u64)).map(|(&s, &l)| (s, l))
    }

    /// Whether block `b` is one of the journal's own.
    pub(crate) fn in_journal(&self, b: u64) -> bool {
        self.journal_blocks.range(..=b).next_back().is_some_and(|(&s, &l)| b < s.saturating_add(l))
    }

    /// The journal's blocks must be marked used in the block bitmaps (a group still `BLOCK_UNINIT` has
    /// them by `meta`): a bitmap that calls one free would let a file's data land on the log, so the
    /// file system is mounted read-only.
    fn check_journal_bitmap(&mut self, what: Open) -> Result<()> {
        let mut held: Option<(u32, Vec<u8>)> = None;
        let mut from = 0;
        while let Some((&s, &l)) = self.journal_blocks.range(from..).next() {
            from = s.saturating_add(l);
            for b in s..s.saturating_add(l) {
                if b >= self.sb.blocks {
                    return Err(Error::Corrupt("journal block outside the file system"));
                }
                let g = self.sb.group_of(b);
                if held.as_ref().is_none_or(|h| h.0 != g) {
                    let gi = self.gd(g)?;
                    let bits = if gi.flags & BG_BLOCK_UNINIT != 0 {
                        self.computed_block_bitmap(g)
                    } else {
                        self.meta(gi.bb)?.to_vec()
                    };
                    held = Some((g, bits));
                }
                let i = (b - self.sb.group_start(g)) as usize;
                if held.as_ref().is_some_and(|h| !get_bit(&h.1, i)) {
                    self.broken(what, "the block bitmap marks the journal free");
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// The block bitmap a group would have with nothing but its metadata in use (for `BLOCK_UNINIT`).
    pub(crate) fn computed_block_bitmap(&self, g: u32) -> Vec<u8> {
        let bs = self.sb.bs as usize;
        let mut b = alloc::vec![0u8; bs];
        let start = self.sb.group_start(g);
        for (s, l) in self.meta_in(g) {
            for x in s..s + l {
                set_bit(&mut b, (x - start) as usize);
            }
        }
        for i in self.sb.group_len(g) as usize..bs * 8 {
            set_bit(&mut b, i);
        }
        b
    }

    /// Checks group `g`'s block or inode bitmap checksum against the group descriptor when
    /// `metadata_csum` is enabled and the bitmap is initialized.
    pub(crate) fn check_bitmap_csum(&mut self, g: u32, is_inode: bool) -> Result<()> {
        let sb = self.sb.clone();
        if !sb.meta_csum() {
            return Ok(());
        }
        let gi = self.gd(g)?;
        let uninit = if is_inode { BG_INODE_UNINIT } else { BG_BLOCK_UNINIT };
        if gi.flags & uninit != 0 {
            return Ok(());
        }
        let (blk, off) = sb.gd_loc(g);
        let ds = sb.desc_size as usize;
        let big = sb.desc_size >= 64;
        let desc = self.meta(blk)?[off..off + ds].to_vec();
        let stored = if is_inode {
            g16(&desc, BG_INODE_BITMAP_CSUM_LO) as u32
                | if big { (g16(&desc, BG_INODE_BITMAP_CSUM_HI) as u32) << 16 } else { 0 }
        } else {
            g16(&desc, BG_BLOCK_BITMAP_CSUM_LO) as u32
                | if big { (g16(&desc, BG_BLOCK_BITMAP_CSUM_HI) as u32) << 16 } else { 0 }
        };
        let mask = if big { u32::MAX } else { 0xffff };
        let (bm_blk, nbytes, err_msg) = if is_inode {
            (gi.ib, (sb.ipg / 8) as usize, "inode bitmap checksum")
        } else {
            (gi.bb, (sb.bpg / 8) as usize, "block bitmap checksum")
        };
        let bm = self.meta(bm_blk)?;
        if nbytes > bm.len() {
            return Err(Error::Corrupt(err_msg));
        }
        let want = crate::crc::crc32c(sb.seed, &bm[..nbytes]) & mask;
        if stored != want {
            return Err(Error::Corrupt(err_msg));
        }
        Ok(())
    }

    /// The block number of group `g`'s block bitmap, made real first if the group is `BLOCK_UNINIT`.
    pub(crate) fn block_bitmap(&mut self, g: u32) -> Result<u64> {
        let gi = self.gd(g)?;
        if gi.flags & BG_BLOCK_UNINIT != 0 {
            let bits = self.computed_block_bitmap(g);
            self.cache.zeroed(gi.bb)?.copy_from_slice(&bits);
            let d = self.gd_mut(g)?;
            let f = g16(d, BG_FLAGS);
            p16(d, BG_FLAGS, f & !BG_BLOCK_UNINIT);
        }
        Ok(gi.bb)
    }

    pub(crate) fn inode_bitmap(&mut self, g: u32) -> Result<u64> {
        let gi = self.gd(g)?;
        if gi.flags & BG_INODE_UNINIT != 0 {
            let bs = self.sb.bs as usize;
            let ipg = self.sb.ipg as usize;
            let b = self.cache.zeroed(gi.ib)?;
            for i in ipg..bs * 8 {
                set_bit(b, i);
            }
            let d = self.gd_mut(g)?;
            let f = g16(d, BG_FLAGS);
            p16(d, BG_FLAGS, f & !BG_INODE_UNINIT);
        }
        Ok(gi.ib)
    }

    fn groups_free(&mut self) -> Result<(u64, u64)> {
        let (mut blocks, mut inodes) = (0u64, 0u64);
        for g in 0..self.sb.groups {
            let gi = self.gd(g)?;
            blocks += u64::from(gi.free_blocks);
            inodes += u64::from(gi.free_inodes);
        }
        Ok((blocks, inodes))
    }

    /// The superblock's totals of what is free, from the groups' own: whoever wrote the disk before may have kept them out of its
    /// journal (Linux does), so that after its power cut they are behind.
    fn add_up_free(&mut self) -> Result<()> {
        let (blocks, inodes) = self.groups_free()?;
        if self.free_counts()? == (blocks, inodes as u32) {
            return Ok(());
        }
        let is64 = self.sb.is64();
        let sb = self.sb_mut()?;
        p32(sb, S_FREE_BLOCKS_LO, blocks as u32);
        if is64 {
            p32(sb, S_FREE_BLOCKS_HI, (blocks >> 32) as u32);
        }
        // Each group has no more than its inodes, and the superblock's own number of them all is 32 bits.
        p32(sb, S_FREE_INODES, inodes as u32);
        Ok(())
    }

    fn sb_add_free_blocks(&mut self, delta: i64) -> Result<()> {
        let is64 = self.sb.is64();
        let sb = self.sb_mut()?;
        let mut v = g32(sb, S_FREE_BLOCKS_LO) as u64;
        if is64 {
            v |= (g32(sb, S_FREE_BLOCKS_HI) as u64) << 32;
        }
        let v = (v as i64).saturating_add(delta).max(0) as u64;
        p32(sb, S_FREE_BLOCKS_LO, v as u32);
        if is64 {
            p32(sb, S_FREE_BLOCKS_HI, (v >> 32) as u32);
        }
        Ok(())
    }
    fn sb_add_free_inodes(&mut self, delta: i64) -> Result<()> {
        let sb = self.sb_mut()?;
        let v = (g32(sb, S_FREE_INODES) as i64 + delta).max(0) as u32;
        p32(sb, S_FREE_INODES, v);
        Ok(())
    }

    /// Takes a run of up to `want` free blocks, looking from `goal` on.
    pub(crate) fn alloc_blocks(&mut self, goal: u64, want: u32) -> Result<(u64, u32)> {
        let mut want = want.max(1);
        if let Some(left) = self.unreserved()? {
            if left == 0 {
                return Err(Error::NoSpace);
            }
            want = want.min(left.min(u32::MAX as u64) as u32);
        }
        let goal = goal.clamp(self.sb.first_data as u64, self.sb.blocks - 1);
        let g0 = self.sb.group_of(goal);
        let groups = self.sb.groups;
        for i in 0..=groups {
            let g = (g0 + i) % groups;
            let from = if i == 0 { (goal - self.sb.group_start(g)) as usize } else { 0 };
            if self.gd(g)?.free_blocks == 0 {
                continue;
            }
            if let Some(r) = self.alloc_in_group(g, from, want)? {
                return Ok(r);
            }
        }
        Err(Error::NoSpace)
    }

    fn alloc_in_group(&mut self, g: u32, from: usize, want: u32) -> Result<Option<(u64, u32)>> {
        let bb = self.block_bitmap(g)?;
        let len = self.sb.group_len(g) as usize;
        let start = self.sb.group_start(g);
        let (first, mut run) = {
            let b = self.meta(bb)?;
            let Some(first) = find_zero(b, from, len) else { return Ok(None) };
            let mut run = 1usize;
            while run < want as usize && first + run < len && !get_bit(b, first + run) {
                run += 1;
            }
            (first, run)
        };
        let s = start + first as u64;
        for (ms, ml) in self.meta_in(g) {
            if s >= ms && s < ms + ml {
                return Err(Error::Corrupt("block bitmap marks metadata free"));
            }
            if ms > s && ms < s + run as u64 {
                run = (ms - s) as usize;
            }
        }
        let b = self.meta_mut(bb)?;
        for i in first..first + run {
            set_bit(b, i);
        }
        let big = self.sb.desc_size >= 64;
        let free = self.gd(g)?.free_blocks;
        if free < run as u32 {
            return Err(Error::Corrupt("group free block count"));
        }
        let d = self.gd_mut(g)?;
        gd_set_free_blocks(d, big, free - run as u32);
        self.sb_add_free_blocks(-(run as i64))?;
        Ok(Some((s, run as u32)))
    }

    /// Frees blocks at the next commit (until then they stay taken, so nothing reuses them before the
    /// change that freed them is durable).
    pub(crate) fn free_blocks(&mut self, start: u64, len: u64) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        self.check_blk(start)?;
        if start.checked_add(len).is_none_or(|e| e > self.sb.blocks) {
            return Err(Error::Corrupt("freed run past the end"));
        }
        self.not_ours(start, len)?;
        // Each must be in use. A tree that names its own blocks, freed and committed, is as it was before: freeing the same
        // runs again would never end (review L28).
        let (mut s, mut left) = (start, len);
        while left > 0 {
            let g = self.sb.group_of(s);
            let gs = self.sb.group_start(g);
            let take = left.min(gs + self.sb.group_len(g) as u64 - s);
            let gi = self.gd(g)?;
            let used = |b: &[u8]| (s..s + take).all(|x| get_bit(b, (x - gs) as usize));
            if gi.flags & BG_BLOCK_UNINIT != 0 || !used(self.meta(gi.bb)?) {
                return Err(Error::Corrupt("freeing a block the bitmap calls free"));
            }
            s += take;
            left -= take;
        }
        // Refused, the change under way is undone whole (`op`).
        if self.pending_free.len() >= self.frees_most {
            return Err(Error::NoSpace);
        }
        self.pending_free.push((start, len))
    }

    fn apply_frees(&mut self, frees: &List<(u64, u64)>) -> Result<()> {
        let big = self.sb.desc_size >= 64;
        for &(s0, l0) in frees.iter() {
            let (mut s, mut l) = (s0, l0);
            while l > 0 {
                let g = self.sb.group_of(s);
                let gs = self.sb.group_start(g);
                let take = core::cmp::min(l, gs + self.sb.group_len(g) as u64 - s);
                let bb = self.block_bitmap(g)?;
                let b = self.meta_mut(bb)?;
                let mut cleared = 0u32;
                for x in s..s + take {
                    let i = (x - gs) as usize;
                    if get_bit(b, i) {
                        clear_bit(b, i);
                        cleared += 1;
                    }
                }
                let free = self.gd(g)?.free_blocks;
                let d = self.gd_mut(g)?;
                gd_set_free_blocks(d, big, free.saturating_add(cleared));
                self.sb_add_free_blocks(cleared as i64)?;
                s += take;
                l -= take;
            }
        }
        Ok(())
    }

    /// Takes a free inode, looking from group `g0` on.
    pub(crate) fn alloc_inode(&mut self, g0: u32, dir: bool) -> Result<u32> {
        let groups = self.sb.groups;
        let ipg = self.sb.ipg;
        let big = self.sb.desc_size >= 64;
        for i in 0..groups {
            let g = (g0 + i) % groups;
            let gi = self.gd(g)?;
            if gi.free_inodes == 0 {
                continue;
            }
            let ib = self.inode_bitmap(g)?;
            let reserved = if g == 0 { self.sb.first_ino as usize - 1 } else { 0 };
            let skip = reserved.max(self.inode_hint.get(&g).copied().unwrap_or(0) as usize);
            let idx = {
                let b = self.meta(ib)?;
                match find_zero(b, skip, ipg as usize) {
                    Some(x) => x,
                    None => {
                        self.set_hint(g, ipg);
                        continue;
                    }
                }
            };
            if self.own_inode(g * ipg + idx as u32 + 1) {
                return Err(Error::Corrupt("the inode bitmap marks the orphan file free"));
            }
            self.set_hint(g, idx as u32 + 1);
            set_bit(self.meta_mut(ib)?, idx);
            let gi = self.gd(g)?;
            let d = self.gd_mut(g)?;
            gd_set_free_inodes(d, big, gi.free_inodes - 1);
            if dir {
                gd_set_used_dirs(d, big, gi.used_dirs + 1);
            }
            let unused = gi.itable_unused;
            if unused > 0 && idx as u32 >= ipg - unused {
                gd_set_itable_unused(d, big, ipg - idx as u32 - 1);
            }
            self.sb_add_free_inodes(-1)?;
            return Ok(g * ipg + idx as u32 + 1);
        }
        Err(Error::NoSpace)
    }

    pub(crate) fn free_inode(&mut self, ino: u32, dir: bool) -> Result<()> {
        let ipg = self.sb.ipg;
        let g = (ino - 1) / ipg;
        let idx = ((ino - 1) % ipg) as usize;
        let big = self.sb.desc_size >= 64;
        let ib = self.inode_bitmap(g)?;
        let b = self.meta_mut(ib)?;
        if !get_bit(b, idx) {
            return Err(Error::Corrupt("freeing an inode the bitmap calls free"));
        }
        clear_bit(b, idx);
        if let Some(h) = self.inode_hint.get_mut(&g) {
            *h = (*h).min(idx as u32);
        }
        let gi = self.gd(g)?;
        let d = self.gd_mut(g)?;
        gd_set_free_inodes(d, big, gi.free_inodes + 1);
        if dir {
            gd_set_used_dirs(d, big, gi.used_dirs.saturating_sub(1));
        }
        self.sb_add_free_inodes(1)
    }

    // ---- inodes -------------------------------------------------------------------------------

    pub(crate) fn inode_loc(&mut self, ino: u32) -> Result<(u64, usize)> {
        if ino == 0 || ino > self.sb.inodes {
            return Err(Error::Corrupt("inode number"));
        }
        let g = (ino - 1) / self.sb.ipg;
        let idx = ((ino - 1) % self.sb.ipg) as u64;
        let table = match self.table_of {
            Some((of, table)) if of == g => table,
            _ => {
                let table = self.gd(g)?.it;
                self.table_of = Some((g, table));
                table
            }
        };
        let byte = idx * self.sb.isz as u64;
        Ok((table + byte / self.sb.bs as u64, (byte % self.sb.bs as u64) as usize))
    }

    pub(crate) fn read_inode(&mut self, ino: u32) -> Result<Inode> {
        Ok(Inode { ino, raw: self.inode_raw(ino)?.to_vec() })
    }

    /// An inode's bytes as they are held, its checksum right. Summed once for the bytes held, not at every look: a call on a file
    /// asks for its inode several times. An inode past the block's 64th has no mark (none in blocks of 4 KiB with 128 bytes or
    /// more each), and is summed each time.
    pub(crate) fn inode_raw(&mut self, ino: u32) -> Result<&[u8]> {
        let (blk, off) = self.inode_loc(ino)?;
        let isz = self.sb.isz as usize;
        let seed = self.sb.seed;
        let meta = self.sb.meta_csum();
        if blk >= self.sb.blocks {
            return Err(Error::Corrupt("block number outside the file system"));
        }
        let (b, good) = self.cache.get_marked(&mut self.dev, blk)?;
        let raw = &b[off..off + isz];
        let mark = 1u64.checked_shl((off / isz) as u32).unwrap_or(0);
        if meta && *good & mark == 0 {
            if !(Inode { ino, raw }).csum_ok(seed) {
                return Err(Error::Corrupt("inode checksum"));
            }
            *good |= mark;
        }
        if raw.len() > 128 && 128 + g16(raw, I_EXTRA_ISIZE) as usize > isz {
            return Err(Error::Corrupt("inode extra size"));
        }
        Ok(raw)
    }

    /// Whether inode `ino` is the file system's own, which no name leads to: those below the first for files (the journal's
    /// among them) and the orphan file's (review L30). Never the root, whatever the super block says: such a disk is only
    /// read, and its files can still be saved.
    pub(crate) fn own_inode(&self, ino: u32) -> bool {
        let orphan_file = self.sb.compat & feat::COMPAT_ORPHAN_FILE != 0 && ino == self.sb.orphan_file_inum;
        ino != crate::ROOT_INO && (ino < self.sb.first_ino || orphan_file)
    }

    /// An inode that is in use (a directory entry or the caller names it).
    pub(crate) fn live_inode(&mut self, ino: u32) -> Result<Inode> {
        Ok(Inode { ino, raw: self.live_view(ino)?.raw.to_vec() })
    }

    /// The same from the bytes held, no copy of them: what an open and a stat ask of every directory of a path.
    pub(crate) fn live_view(&mut self, ino: u32) -> Result<Inode<&[u8]>> {
        if self.own_inode(ino) {
            return Err(Error::Corrupt("a name for the file system's own inode"));
        }
        let open = self.open.contains_key(&ino);
        let i = Inode { ino, raw: self.inode_raw(ino)? };
        if i.mode() & S_IFMT == 0 || (i.links() == 0 && !open) {
            return Err(Error::Corrupt("a name points at a free inode"));
        }
        usable(&i)?;
        Ok(i)
    }

    pub(crate) fn write_inode(&mut self, ino: &mut Inode) -> Result<()> {
        if self.sb.meta_csum() {
            ino.set_csum(self.sb.seed);
        }
        let (blk, off) = self.inode_loc(ino.ino)?;
        let n = ino.raw.len();
        self.meta_mut(blk)?[off..off + n].copy_from_slice(&ino.raw);
        Ok(())
    }

    // ---- commit -------------------------------------------------------------------------------

    /// Commits the pending changes as one journal transaction and writes them home.
    pub fn sync(&mut self) -> Result<()> {
        if self.failed {
            return Err(Error::Io);
        }
        if !self.rw {
            return Ok(());
        }
        if self.cache.dirty_count() == 0 && self.pending_free.is_empty() {
            return Ok(());
        }
        let r = self.commit();
        self.or_stop(r)
    }

    /// What fdatasync(2) asks: every file's data on the disk, with what is needed to find it. When nothing but files' times
    /// changed since the last commit, that is the device's own flush, and the times wait for the next one.
    pub fn sync_data(&mut self) -> Result<()> {
        if self.failed || !self.rw || self.cache.more || !self.pending_free.is_empty() {
            return self.sync();
        }
        let r = self.dev.flush().map_err(|_| Error::Io);
        self.or_stop(r)
    }

    fn or_stop(&mut self, r: Result<()>) -> Result<()> {
        if r.is_err() {
            // The disk's state is unknown: stop writing; the journal sets it right at the next mount.
            self.rw = false;
            self.failed = true;
            self.ro_reason = Some("a commit failed");
            self.cache.clear();
            self.table_of = None;
            self.dirs.clear();
        }
        r
    }

    /// Makes no list of what it writes: a transaction in the middle is not refused for memory (review L24).
    fn commit(&mut self) -> Result<()> {
        let frees = core::mem::replace(&mut self.pending_free, List::new());
        self.apply_frees(&frees)?;
        for &(s, l) in frees.iter() {
            self.cache.discard_range(s, l);
        }
        let groups = core::mem::take(&mut self.dirty_groups);
        for g in groups {
            self.seal_group(g)?;
        }
        self.seal_sb()?;
        let now = self.now;
        match self.journal.as_mut() {
            Some(j) => j.commit(&mut self.dev, &self.cache, &frees, now)?,
            None => return Err(Error::ReadOnly),
        }
        self.cache.mark_clean();
        Ok(())
    }

    /// Sets group `g`'s bitmap checksums and descriptor checksum.
    fn seal_group(&mut self, g: u32) -> Result<()> {
        let sb = self.sb.clone();
        let gi = self.gd(g)?;
        let big = sb.desc_size >= 64;
        if sb.meta_csum() {
            let bcs = if gi.flags & BG_BLOCK_UNINIT == 0 {
                crate::crc::crc32c(sb.seed, &self.meta(gi.bb)?[..(sb.bpg / 8) as usize])
            } else {
                crate::crc::crc32c(sb.seed, &self.computed_block_bitmap(g)[..(sb.bpg / 8) as usize])
            };
            let ics = crate::crc::crc32c(sb.seed, &self.meta(gi.ib)?[..(sb.ipg / 8) as usize]);
            let d = self.gd_mut(g)?;
            gd_set_bitmap_csums(d, big, bcs, ics);
        }
        let d = self.gd_mut(g)?;
        if let Some(c) = gd_csum(&sb, g, d) {
            p16(d, BG_CHECKSUM, c);
        }
        self.dirty_groups.remove(&g);
        Ok(())
    }

    /// Runs one change: on failure every block it touched is put back, so a transaction holds only
    /// whole changes; on success it commits when the transaction has grown large.
    pub(crate) fn op<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<T> {
        match self.op_once(&mut f) {
            // Blocks freed earlier in this transaction come free at its commit, and so do the list of them and the room for
            // changed blocks: commit, and try again.
            Err(Error::NoSpace | Error::NoMemory) if !self.pending_free.is_empty() || self.cache.dirty_count() > 0 => {
                self.sync()?;
                self.op_once(&mut f)
            }
            r => r,
        }
    }

    /// Whether what is changed and freed so far fits the journal as one transaction. Not `exact`, no is only perhaps: each run
    /// freed is taken to be in groups of its own.
    fn fits(&self, exact: bool) -> bool {
        let Some(j) = &self.journal else { return true };
        let sb = &self.sb;
        let bpg = sb.bpg as u64;
        // The commit changes the bitmap and the descriptor's block of each group with something freed, and the super block.
        let mut groups = 0;
        if exact {
            let mut seen = BTreeSet::new();
            for &(s, l) in self.pending_free.iter() {
                for g in sb.group_of(s)..=sb.group_of(s + l.max(1) - 1) {
                    seen.insert(g);
                    if seen.len() > j.capacity().min(pool_for(self.cache.most)) {
                        return false;
                    }
                }
            }
            groups += seen.len() as u64;
        } else {
            for &(_, l) in self.pending_free.iter() {
                groups += l / bpg + 2;
            }
        }
        let groups = groups.min(sb.groups as u64);
        let more = groups + groups.min(sb.gdt_blocks as u64) + 1;
        // Nor may the commit hold more blocks than there is room for.
        if self.cache.dirty_count() + more as usize + CLEAN_LEAST > pool_for(self.cache.most) {
            return false;
        }
        j.takes(self.cache.dirty_count() + more as usize, j.journaled.len()) <= j.capacity()
    }

    fn op_once<T>(&mut self, f: &mut impl FnMut(&mut Self) -> Result<T>) -> Result<T> {
        if !self.rw {
            return Err(Error::ReadOnly);
        }
        self.cache.begin();
        let pf = self.pending_free.len();
        self.new_groups = List::new();
        // A transaction larger than the disk's journal is never begun: this change is undone, and tried alone (`op`).
        let r = f(self).and_then(|v| if self.fits(false) || self.fits(true) { Ok(v) } else { Err(Error::NoSpace) });
        match r {
            Ok(v) => {
                self.cache.end();
                let limit = self.journal.as_ref().map(|j| j.capacity() / 4).unwrap_or(256).min(self.cache.most);
                let every = if self.commit_every == 0 { usize::MAX } else { self.commit_every };
                // Not surely within the journal: it is now, so it goes before more is added.
                let full = !self.fits(false);
                if full || self.cache.dirty_count() >= limit.min(every) || self.pending_free.len() >= (self.frees_most / 2).min(4096) {
                    self.sync()?;
                }
                Ok(v)
            }
            Err(e) => {
                self.cache.rollback();
                self.pending_free.truncate(pf);
                for &g in core::mem::replace(&mut self.new_groups, List::new()).iter() {
                    self.dirty_groups.remove(&g);
                }
                self.dirs.clear();
                self.inode_hint.clear();
                Err(e)
            }
        }
    }

    // ---- reading ------------------------------------------------------------------------------

    /// An inode's attributes.
    pub fn stat(&mut self, ino: u32) -> Result<Stat> {
        let bs = self.sb.bs;
        Ok(stat_from(&self.live_view(ino)?, bs))
    }

    /// The same for a number kept from before, with the generation it had then: `None` when that inode is gone, whoever has its
    /// place now ([`Fs::generation`] and [`Fs::stat`] in one look).
    pub fn stat_of(&mut self, ino: u32, generation: u32) -> Result<Option<Stat>> {
        self.stat_and(ino, generation, None)
    }

    /// The same, its bytes copied into `raw` in the one look.
    fn stat_and(&mut self, ino: u32, generation: u32, raw: Option<&mut Vec<u8>>) -> Result<Option<Stat>> {
        if ino == 0 || ino > self.sb.inodes || self.own_inode(ino) {
            return Ok(None);
        }
        let (bs, open) = (self.sb.bs, self.open.contains_key(&ino));
        let i = Inode { ino, raw: self.inode_raw(ino)? };
        if i.mode() & S_IFMT == 0 || (i.links() == 0 && !open) || i.generation() != generation {
            return Ok(None);
        }
        usable(&i)?;
        if let Some(raw) = raw {
            raw.clear();
            raw.extend_from_slice(i.raw);
        }
        Ok(Some(stat_from(&i, bs)))
    }

    /// Reads from a regular file at `off`; gives how many bytes were read (0 at or past the end).
    /// Holes and unwritten extents read as zeros.
    pub fn read(&mut self, ino: u32, off: u64, buf: &mut [u8]) -> Result<usize> {
        let i = self.live_inode(ino)?;
        self.read_file(&i, off, buf)
    }

    /// [`Fs::read`] of the file `ino` was when its `generation` was that, with what it is, in one look at its inode; `None`
    /// when it is another's by now, or nobody's ([`Fs::stat_of`]).
    pub fn read_of(&mut self, ino: u32, generation: u32, off: u64, buf: &mut [u8]) -> Result<Option<(usize, Stat)>> {
        let mut i = Inode { ino, raw: core::mem::take(&mut self.hand) };
        let r = match self.stat_and(ino, generation, Some(&mut i.raw)) {
            Ok(Some(s)) => self.read_file(&i, off, buf).map(|n| Some((n, s))),
            r => r.map(|_| None),
        };
        self.hand = i.raw;
        r
    }

    fn read_file(&mut self, i: &Inode, off: u64, buf: &mut [u8]) -> Result<usize> {
        if i.is_dir() {
            return Err(Error::IsDir);
        }
        if !i.is_reg() {
            return Err(Error::Invalid);
        }
        self.read_inode_data(i, off, buf)
    }

    pub(crate) fn read_inode_data(&mut self, i: &Inode, off: u64, buf: &mut [u8]) -> Result<usize> {
        let size = i.size();
        if off >= size {
            return Ok(0);
        }
        let n = core::cmp::min(buf.len() as u64, size - off) as usize;
        let bs = self.sb.bs as u64;
        let mut done = 0usize;
        while done < n {
            let pos = off + done as u64;
            let l = pos / bs;
            let bo = pos % bs;
            let m = if l > u32::MAX as u64 { Map::Hole { len: u64::MAX } } else { self.ext_map(i, l as u32)? };
            match m {
                Map::Hole { len } | Map::Mapped { len, unwritten: true, .. } => {
                    let span = len.saturating_mul(bs).saturating_sub(bo);
                    let k = core::cmp::min((n - done) as u64, span) as usize;
                    buf[done..done + k].fill(0);
                    done += k;
                }
                Map::Mapped { p, len, unwritten: false } => {
                    let span = len.saturating_mul(bs).saturating_sub(bo);
                    let k = core::cmp::min((n - done) as u64, span) as usize;
                    self.dev.read_at(p * bs + bo, &mut buf[done..done + k]).map_err(|_| Error::Io)?;
                    done += k;
                }
            }
        }
        Ok(n)
    }

    /// A symbolic link's target.
    pub fn readlink(&mut self, ino: u32) -> Result<Vec<u8>> {
        let i = self.live_inode(ino)?;
        if !i.is_lnk() {
            return Err(Error::Invalid);
        }
        let size = i.size();
        if size == 0 || size >= self.sb.bs as u64 || size > 4095 {
            return Err(Error::Corrupt("symbolic link length"));
        }
        if i.flags() & FL_EXTENTS == 0 {
            if size >= 60 {
                return Err(Error::Unsupported("a block-mapped symbolic link"));
            }
            return Ok(i.i_block()[..size as usize].to_vec());
        }
        let mut v = alloc::vec![0u8; size as usize];
        match self.ext_map(&i, 0)? {
            Map::Mapped { p, unwritten: false, .. } => {
                let b = self.meta(p)?;
                v.copy_from_slice(&b[..size as usize]);
            }
            _ => return Err(Error::Corrupt("symbolic link without its block")),
        }
        Ok(v)
    }
}

/// A group descriptor's fields.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GdInfo {
    pub bb: u64,
    pub ib: u64,
    pub it: u64,
    pub free_blocks: u32,
    pub free_inodes: u32,
    pub used_dirs: u32,
    pub flags: u16,
    pub itable_unused: u32,
}

#[inline]
pub(crate) fn get_bit(b: &[u8], i: usize) -> bool {
    b.get(i / 8).is_some_and(|x| x & (1 << (i % 8)) != 0)
}
#[inline]
pub(crate) fn set_bit(b: &mut [u8], i: usize) {
    if let Some(x) = b.get_mut(i / 8) {
        *x |= 1 << (i % 8);
    }
}
#[inline]
pub(crate) fn clear_bit(b: &mut [u8], i: usize) {
    if let Some(x) = b.get_mut(i / 8) {
        *x &= !(1 << (i % 8));
    }
}

/// The first clear bit in `[from, len)`, skipping full bytes.
pub(crate) fn find_zero(b: &[u8], from: usize, len: usize) -> Option<usize> {
    let len = core::cmp::min(len, b.len() * 8);
    let mut i = from;
    while i < len {
        if i % 8 == 0 && i + 8 <= len && b[i / 8] == 0xff {
            i += 8;
            continue;
        }
        if !get_bit(b, i) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// An inode this crate can go by: its data where every other's is, its size one a file can have.
fn usable<B: AsRef<[u8]>>(i: &Inode<B>) -> Result<()> {
    if i.flags() & (FL_INLINE_DATA | FL_EA_INODE) != 0 {
        return Err(Error::Unsupported("inline data or an extended attribute inode"));
    }
    if i.size() > i64::MAX as u64 {
        return Err(Error::Corrupt("a file larger than any can be"));
    }
    Ok(())
}

fn stat_from<B: AsRef<[u8]>>(i: &Inode<B>, bs: u32) -> Stat {
    let kind = FileType::from_mode(i.mode());
    Stat {
        ino: i.ino,
        kind,
        mode: i.mode(),
        uid: i.uid(),
        gid: i.gid(),
        size: i.size(),
        links: i.links(),
        sectors: i.sectors(bs),
        atime: i.atime(),
        mtime: i.mtime(),
        ctime: i.ctime(),
        crtime: i.crtime(),
        rdev: if matches!(kind, FileType::CharDevice | FileType::BlockDevice) { i.rdev() } else { (0, 0) },
        generation: i.generation(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemDevice;
    use crate::cache::CHANGED_MOST;
    use crate::mkfs::{MkfsOptions, make};

    fn disk(journal: u64) -> Fs<MemDevice> {
        let mut d = MemDevice::new(512 << 20);
        make(&mut d, &MkfsOptions { journal_blocks: Some(journal), ..MkfsOptions::default() }).unwrap();
        Fs::mount(d, MountOptions::default()).unwrap()
    }
    /// One operation that changes `n` blocks at the disk's end, each to `v`.
    fn change(fs: &mut Fs<MemDevice>, n: usize, v: u8) -> Result<()> {
        let last = fs.sb.blocks;
        fs.op(|fs| (1..=n as u64).try_for_each(|k| fs.meta_mut(last - k).map(|b| b.fill(v))))
    }
    /// How many of the disk's last blocks hold `v` on the device itself, with `n` looked at.
    fn home(fs: &mut Fs<MemDevice>, n: usize, v: u8) -> usize {
        let (last, mut b) = (fs.sb.blocks, [0; 1]);
        (1..=n as u64).filter(|k| fs.dev.read_at((last - k) * 4096, &mut b).is_ok() && b[0] == v).count()
    }

    #[test]
    fn a_transaction_changes_4096_blocks_at_the_most() {
        let mut fs = disk(16384);
        for (n, v) in [(4095, 1), (4096, 2)] {
            assert_eq!(change(&mut fs, n, v), Ok(()));
            assert_eq!((fs.cache.dirty_count(), home(&mut fs, 5000, v)), (0, n), "committed at once, whole");
        }
        // One more: refused, undone, and what was changed before it is kept.
        assert_eq!(change(&mut fs, 10, 3), Ok(()));
        assert_eq!(change(&mut fs, 4097, 4), Err(Error::NoSpace));
        assert_eq!((fs.cache.dirty_count(), fs.rw, home(&mut fs, 5000, 4)), (0, true, 0));
        assert_eq!(home(&mut fs, 5000, 3), 10);
        // Two that do not go together go one after the other.
        assert_eq!(change(&mut fs, 100, 5), Ok(()));
        assert_eq!(change(&mut fs, CHANGED_MOST, 6), Ok(()));
        assert_eq!(home(&mut fs, 5000, 6), CHANGED_MOST);
        assert!(fs.check().unwrap().is_clean(), "clean");
    }

    #[test]
    fn a_transaction_fits_the_disk_s_own_journal() {
        // 1,024 blocks: 1,023 for the log. Each number from what surely fits to what does not.
        let mut fs = disk(1024);
        let mut fitted = 0;
        for n in 1000..1030 {
            let before = change(&mut fs, 7, 9).map(|_| ());
            assert_eq!(before, Ok(()));
            match change(&mut fs, n, 1) {
                Ok(()) => fitted = n,
                Err(e) => {
                    assert_eq!((e, fs.rw, fs.cache.dirty_count()), (Error::NoSpace, true, 0));
                    assert_eq!(home(&mut fs, 7, 9), 7);
                }
            }
        }
        assert!((1000..1023).contains(&fitted), "{fitted}");
        assert_eq!(fs.sync(), Ok(()));
        assert!(fs.rw && fs.check().unwrap().is_clean());
    }

    /// The groups a change touched: one undone takes its own out again and no other, and a commit makes no list (L53).
    #[test]
    fn groups_a_change_added() {
        let mut d = MemDevice::new(18 << 20);
        let o = crate::mkfs::MkfsOptions { block_size: 1024, journal_blocks: Some(1024), ..Default::default() };
        crate::mkfs::make(&mut d, &o).unwrap();
        let mut fs = Fs::mount(d, MountOptions::default()).unwrap();
        fs.sync().unwrap();
        fs.op(|fs| fs.gd_mut(0).map(|_| ())).unwrap();
        let r: Result<()> = fs.op_once(&mut |fs: &mut Fs<MemDevice>| {
            fs.gd_mut(0)?;
            fs.gd_mut(1)?;
            Err(Error::Exists)
        });
        assert_eq!(r, Err(Error::Exists));
        assert_eq!(fs.dirty_groups.iter().copied().collect::<Vec<u32>>(), [0]);
        assert!(fs.new_groups.is_empty());
        let f = fs.create(crate::ROOT_INO, b"f", 0o644, 0, 0).unwrap();
        fs.write(f, 0, &[7; 5000]).unwrap();
        fs.unlink(crate::ROOT_INO, b"f").unwrap();
        let before = fs.new_groups.len();
        assert!(!fs.dirty_groups.is_empty());
        fs.sync().unwrap();
        assert_eq!(fs.new_groups.len(), before);
    }
}
