//! Makes an ext4 file system: lifted from phai-fs's `ext4.rs` (Phai's mkfs for the installer: its
//! `Layout::plan`, `has_super`, `journal_blocks`, `used_in_group`, the inode and directory-entry helpers
//! and `make`), made `no_std` and widened so the tests need no Linux: any block size from 1 KiB to 64 KiB,
//! 64-bit descriptors, and `metadata_csum` (checksums on the superblock, descriptors, bitmaps, inodes,
//! directory blocks and the journal) beside phai-fs's `uninit_bg`. The shape is phai-fs's: no flex_bg,
//! each group's bitmaps and inode table at its start, sparse superblock copies, a journal in inode 8 as
//! one extent (in the middle group when it fits there), `lost+found` of four blocks. Groups past the
//! first get `INODE_UNINIT` and, but for the last, when nothing but their own metadata is in them `BLOCK_UNINIT`, so a
//! mount must compute their bitmaps.

use alloc::vec::Vec;

use crate::bytes::*;
use crate::crc::{crc16, crc32c};
use crate::device::BlockDevice;
use crate::dir::{dir_block, seal_block};
use crate::extent::{Ext, root_bytes};
use crate::inode::*;
use crate::layout::*;
use crate::{Error, Result};

const ROOT_INO: u32 = 2;
const JOURNAL_INO: u32 = 8;
const FIRST_INO: u32 = 11;
const LOST_FOUND_INO: u32 = 11;
const ORPHAN_FILE_INO: u32 = 12;
const LOST_FOUND_BLOCKS: u64 = 4;
const INODE_SIZE: u64 = 256;

/// What to make.
#[derive(Clone, Debug)]
pub struct MkfsOptions {
    /// 1024, 2048 or 4096: a mount takes none larger.
    pub block_size: u32,
    pub uuid: [u8; 16],
    /// Up to 16 bytes.
    pub label: Vec<u8>,
    /// Checksums on all metadata (otherwise phai-fs's crc16 group descriptors).
    pub metadata_csum: bool,
    /// 64-byte group descriptors and 64-bit block numbers.
    pub bit64: bool,
    /// Bytes per inode (mke2fs's default 16384).
    pub inode_ratio: u64,
    /// Journal blocks (`None`: phai-fs's table).
    pub journal_blocks: Option<u64>,
    /// The time stamped on everything.
    pub time: u32,
    /// The directory hash seed.
    pub hash_seed: [u8; 16],
    /// Names hash with bytes read as signed (x86's way) or unsigned.
    pub signed_hash: bool,
    /// The hash new hashed directories use: 0 legacy, 1 half-MD4 (mke2fs's default), 2 TEA.
    pub hash_version: u8,
    /// Enable `orphan_file` feature (inode 12, 1 preallocated block).
    pub orphan_file: bool,
    /// Enable `largedir` feature (3-level htree directory index).
    pub largedir: bool,
}

impl Default for MkfsOptions {
    fn default() -> Self {
        MkfsOptions {
            block_size: 4096,
            uuid: *b"phai-ext4-tests!",
            label: Vec::new(),
            metadata_csum: true,
            bit64: true,
            inode_ratio: 16384,
            journal_blocks: None,
            time: 1_766_188_800,
            hash_seed: *b"phai-hash-seed-1",
            signed_hash: true,
            hash_version: 1,
            orphan_file: false,
            largedir: false,
        }
    }
}

/// Groups with a copy of the super block (sparse_super): 0, 1, and powers of 3, 5 and 7.
pub fn has_super(g: u64) -> bool {
    if g <= 1 {
        return true;
    }
    [3u64, 5, 7].iter().any(|&b| {
        let mut x = b;
        while x < g {
            x *= b;
        }
        x == g
    })
}

/// mke2fs's journal size for a file system of this many blocks, at most 16384 so it is one extent.
pub fn journal_blocks(blocks: u64) -> u64 {
    match blocks {
        0..2048 => 0,
        2048..32768 => 1024,
        32768..262144 => 4096,
        262144..524288 => 8192,
        _ => 16384,
    }
}

/// The plan of the file system, worked out before anything is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub block_size: u64,
    pub first_data: u64,
    pub blocks_per_group: u64,
    pub blocks: u64,
    pub groups: u64,
    pub inodes_per_group: u64,
    pub desc_size: u64,
    pub gdt_blocks: u64,
    pub itable_blocks: u64,
    pub journal_blocks: u64,
    /// The journal's first block (contiguous: one extent).
    pub journal_start: u64,
    pub root_block: u64,
    pub lost_found_block: u64,
    /// Orphan file's first block, when `orphan_file` is enabled.
    pub orphan_block: Option<u64>,
}

impl Layout {
    pub fn plan(bytes: u64, o: &MkfsOptions) -> Result<Layout> {
        let bs = o.block_size as u64;
        if !(1024..=4096).contains(&bs) || !bs.is_power_of_two() {
            return Err(Error::Invalid);
        }
        let bpg = 8 * bs;
        let first_data = if bs == 1024 { 1 } else { 0 };
        let desc_size = if o.bit64 { 64 } else { 32 };
        let mut blocks = bytes / bs;
        if !o.bit64 {
            blocks = blocks.min(u32::MAX as u64);
        }
        let journal_blocks = o.journal_blocks.unwrap_or_else(|| journal_blocks(blocks)).min(16384);
        if journal_blocks < 1024 || blocks < journal_blocks + 64 {
            return Err(Error::NoSpace);
        }
        let mut groups = (blocks - first_data).div_ceil(bpg);
        let ipg_for = |groups: u64, blocks: u64| {
            let inodes = (blocks * bs / o.inode_ratio.max(1024)).max(groups * 16);
            let per = inodes.div_ceil(groups);
            let step = (bs / INODE_SIZE).max(8);
            per.div_ceil(step) * step
        };
        let ipg_cap = (bs * 8).min(65536 - bs / INODE_SIZE);
        let mut ipg = ipg_for(groups, blocks).min(ipg_cap);
        let gdt = |groups: u64| (groups * desc_size).div_ceil(bs);
        let overhead = |g: u64, groups: u64, ipg: u64| (if has_super(g) { 1 + gdt(groups) } else { 0 }) + 2 + ipg * INODE_SIZE / bs;
        // A last group too small to hold its own metadata and some data is left off (mke2fs does).
        let last = blocks - first_data - (groups - 1) * bpg;
        if groups > 1 && last < overhead(groups - 1, groups, ipg) + 50 {
            groups -= 1;
            blocks = first_data + groups * bpg;
            ipg = ipg_for(groups, blocks).min(ipg_cap);
        }
        let itable_blocks = ipg * INODE_SIZE / bs;
        let data0 = first_data + overhead(0, groups, ipg);
        let root_block = data0;
        let lost_found_block = root_block + 1;
        // The journal: in the middle group when that is whole (out of the way of the first
        // files), else right after lost+found in group 0.
        let mid = groups / 2;
        let whole = |g: u64| g + 1 < groups || blocks == first_data + groups * bpg;
        let orphan_block = o.orphan_file.then_some(lost_found_block + LOST_FOUND_BLOCKS);
        let group0_data_end = lost_found_block + LOST_FOUND_BLOCKS + u64::from(o.orphan_file);
        let mid_free = if whole(mid) { bpg - overhead(mid, groups, ipg) } else { 0 };
        let journal_start = if mid > 0 && mid_free >= journal_blocks {
            first_data + mid * bpg + overhead(mid, groups, ipg)
        } else {
            group0_data_end
        };
        let group0_end = blocks.min(first_data + bpg);
        if journal_start < first_data + bpg && journal_start + journal_blocks > group0_end {
            return Err(Error::NoSpace);
        }
        Ok(Layout {
            block_size: bs,
            first_data,
            blocks_per_group: bpg,
            blocks,
            groups,
            inodes_per_group: ipg,
            desc_size,
            gdt_blocks: gdt(groups),
            itable_blocks,
            journal_blocks,
            journal_start,
            root_block,
            lost_found_block,
            orphan_block,
        })
    }

    pub fn group_start(&self, g: u64) -> u64 {
        self.first_data + g * self.blocks_per_group
    }

    pub fn group_blocks(&self, g: u64) -> u64 {
        if g + 1 == self.groups { self.blocks - self.group_start(g) } else { self.blocks_per_group }
    }

    /// (block bitmap, inode bitmap, inode table) of group g.
    pub fn group_meta(&self, g: u64) -> (u64, u64, u64) {
        let s = self.group_start(g) + if has_super(g) { 1 + self.gdt_blocks } else { 0 };
        (s, s + 1, s + 2)
    }

    /// The blocks in use in group g: its metadata, and the files' blocks that fall in it.
    pub fn used_in_group(&self, g: u64) -> Vec<(u64, u64)> {
        let start = self.group_start(g);
        let (_, _, it) = self.group_meta(g);
        let mut used = alloc::vec![(start, it + self.itable_blocks - start)];
        let end = start + self.group_blocks(g);
        for (a, n) in [(self.root_block, 1), (self.lost_found_block, LOST_FOUND_BLOCKS), (self.journal_start, self.journal_blocks)] {
            if n > 0 && a >= start && a < end {
                used.push((a, n));
            }
        }
        if let Some(ob) = self.orphan_block {
            if ob >= start && ob < end {
                used.push((ob, 1));
            }
        }
        used
    }
}

/// An inode with one extent (`len` blocks at `start`; none when `len` is 0).
fn inode(mode: u16, links: u16, size: u64, start: u64, len: u64, t: u32, bs: u64) -> Vec<u8> {
    let mut i = alloc::vec![0u8; INODE_SIZE as usize];
    p16(&mut i, I_MODE, mode);
    p32(&mut i, I_SIZE_LO, size as u32);
    p32(&mut i, I_ATIME, t);
    p32(&mut i, I_CTIME, t);
    p32(&mut i, I_MTIME, t);
    p16(&mut i, I_LINKS, links);
    p32(&mut i, I_BLOCKS_LO, (len * bs / 512) as u32);
    p32(&mut i, I_FLAGS, FL_EXTENTS);
    let ext = if len > 0 { alloc::vec![Ext { l: 0, len: len as u32, p: start, unwritten: false }] } else { Vec::new() };
    root_bytes(&mut i[I_BLOCK..I_BLOCK + 60], &ext);
    p32(&mut i, I_SIZE_HIGH, (size >> 32) as u32);
    p16(&mut i, I_EXTRA_ISIZE, 32);
    p32(&mut i, I_CRTIME, t);
    i
}

fn zero<D: BlockDevice>(d: &mut D, off: u64, len: u64) -> Result<()> {
    let z = alloc::vec![0u8; 65536];
    let mut done = 0;
    while done < len {
        let n = core::cmp::min(len - done, z.len() as u64);
        d.write_at(off + done, &z[..n as usize]).map_err(|_| Error::Io)?;
        done += n;
    }
    Ok(())
}

fn wr<D: BlockDevice>(d: &mut D, off: u64, data: &[u8]) -> Result<()> {
    d.write_at(off, data).map_err(|_| Error::Io)
}

/// Makes ext4 on the whole of `d`.
pub fn make<D: BlockDevice>(d: &mut D, o: &MkfsOptions) -> Result<Layout> {
    let l = Layout::plan(d.size(), o)?;
    let bs = l.block_size;
    let t = o.time;
    let ipg = l.inodes_per_group;
    let csum = o.metadata_csum;
    let big = l.desc_size >= 64;
    let seed = crc32c(!0, &o.uuid);
    let ds = l.desc_size as usize;

    // Block 0 up to the super block: nothing (old boot sectors and signatures go).
    zero(d, 0, 1024)?;

    // Group descriptors and each group's bitmaps.
    let mut gdt = alloc::vec![0u8; (l.gdt_blocks * bs) as usize];
    let mut free_blocks_total = 0u64;
    for g in 0..l.groups {
        let (bb, ib, it) = l.group_meta(g);
        let start = l.group_start(g);
        let n = l.group_blocks(g);
        // Block bitmap: a bit per block of the group; the bits past a short last group are set.
        let mut bmap = alloc::vec![0u8; bs as usize];
        let mut used = 0u64;
        let parts = l.used_in_group(g);
        let only_own = parts.len() == 1;
        for &(a, len) in &parts {
            for b in a..a + len {
                let k = (b - start) as usize;
                bmap[k / 8] |= 1 << (k % 8);
            }
            used += len;
        }
        for k in n as usize..(bs * 8) as usize {
            bmap[k / 8] |= 1 << (k % 8);
        }
        wr(d, bb * bs, &bmap)?;
        // Inode bitmap: group 0 has inodes 1-11 (or 1-12 with orphan_file) in use; the bits past inodes_per_group are set.
        let mut imap = alloc::vec![0u8; bs as usize];
        let used_inodes = if g == 0 {
            if o.orphan_file { ORPHAN_FILE_INO as u64 } else { FIRST_INO as u64 }
        } else {
            0
        };
        for k in 0..used_inodes as usize {
            imap[k / 8] |= 1 << (k % 8);
        }
        for k in ipg as usize..(bs * 8) as usize {
            imap[k / 8] |= 1 << (k % 8);
        }
        wr(d, ib * bs, &imap)?;
        let free = n - used;
        free_blocks_total += free;
        let e = &mut gdt[(g as usize * ds)..(g as usize * ds + ds)];
        gd_set_loc(e, big, bb, ib, it);
        gd_set_free_blocks(e, big, free as u32);
        gd_set_free_inodes(e, big, (ipg - used_inodes) as u32);
        gd_set_used_dirs(e, big, if g == 0 { 2 } else { 0 }); // / and lost+found
        let mut flags = if g == 0 { BG_INODE_ZEROED } else { BG_INODE_UNINIT };
        // The last group's is read whole by e2fsck, its padding too, and mke2fs never leaves it to be computed.
        if g > 0 && only_own && g + 1 < l.groups {
            flags |= BG_BLOCK_UNINIT;
        }
        p16(e, BG_FLAGS, flags);
        gd_set_itable_unused(e, big, (ipg - used_inodes) as u32);
        if csum {
            let bcs = crc32c(seed, &bmap[..(l.blocks_per_group / 8) as usize]);
            let ics = crc32c(seed, &imap[..(ipg / 8) as usize]);
            gd_set_bitmap_csums(e, big, bcs, ics);
            let mut c = crc32c(seed, &(g as u32).to_le_bytes());
            c = crc32c(c, &e[..BG_CHECKSUM]);
            c = crc32c(c, &[0, 0]);
            c = crc32c(c, &e[BG_CHECKSUM + 2..]);
            p16(e, BG_CHECKSUM, c as u16);
        } else {
            let mut c = crc16(0xFFFF, &o.uuid);
            c = crc16(c, &(g as u32).to_le_bytes());
            c = crc16(c, &e[..BG_CHECKSUM]);
            if e.len() > BG_CHECKSUM + 2 {
                c = crc16(c, &e[BG_CHECKSUM + 2..]);
            }
            p16(e, BG_CHECKSUM, c);
        }
    }

    // Group 0's inode table, zeroed, then its inodes.
    let (_, _, it0) = l.group_meta(0);
    zero(d, it0 * bs, l.itable_blocks * bs)?;
    let ino_at = |ino: u32| it0 * bs + (ino as u64 - 1) * INODE_SIZE;
    let seal = |ino: u32, raw: Vec<u8>| -> Vec<u8> {
        let mut i = Inode { ino, raw };
        if csum {
            i.set_csum(seed);
        }
        i.raw
    };
    let root = inode(0o040755, 3, bs, l.root_block, 1, t, bs);
    wr(d, ino_at(ROOT_INO), &seal(ROOT_INO, root))?;
    let lf = inode(0o040700, 2, LOST_FOUND_BLOCKS * bs, l.lost_found_block, LOST_FOUND_BLOCKS, t, bs);
    wr(d, ino_at(LOST_FOUND_INO), &seal(LOST_FOUND_INO, lf))?;
    let journal_inode = inode(0o100600, 1, l.journal_blocks * bs, l.journal_start, l.journal_blocks, t, bs);
    wr(d, ino_at(JOURNAL_INO), &seal(JOURNAL_INO, journal_inode.clone()))?;
    if let Some(ob) = l.orphan_block {
        let of_inode = inode(0o100600, 1, bs, ob, 1, t, bs);
        wr(d, ino_at(ORPHAN_FILE_INO), &seal(ORPHAN_FILE_INO, of_inode))?;
        let mut block = alloc::vec![0u8; bs as usize];
        p32(&mut block, bs as usize - 8, ORPHAN_BLOCK_MAGIC);
        if csum {
            let oseed = crc32c(crc32c(seed, &ORPHAN_FILE_INO.to_le_bytes()), &0u32.to_le_bytes());
            let c = crate::layout::orphan_block_csum(oseed, ob, &block);
            p32(&mut block, bs as usize - 4, c);
        }
        wr(d, ob * bs, &block)?;
    }
    if csum {
        // The other reserved inodes are zeros, which is not their checksum: give each its own.
        for ino in 1..FIRST_INO {
            if ino != ROOT_INO && ino != JOURNAL_INO {
                wr(d, ino_at(ino), &seal(ino, alloc::vec![0u8; INODE_SIZE as usize]))?;
            }
        }
    }
    let dseed = |ino: u32| crc32c(crc32c(seed, &ino.to_le_bytes()), &0u32.to_le_bytes());

    // The root directory: ".", "..", "lost+found" (file type 2: directory).
    let mut rb = alloc::vec![0u8; bs as usize];
    dir_block(&mut rb, &[(ROOT_INO, b".", 2), (ROOT_INO, b"..", 2), (LOST_FOUND_INO, b"lost+found", 2)], csum);
    if csum {
        seal_block(&mut rb, dseed(ROOT_INO));
    }
    wr(d, l.root_block * bs, &rb)?;
    // lost+found: "." and ".." in its first block, then empty blocks (an entry of inode 0
    // spanning the block), so e2fsck can put files back without asking for blocks.
    let mut lb = alloc::vec![0u8; bs as usize];
    dir_block(&mut lb, &[(LOST_FOUND_INO, b".", 2), (ROOT_INO, b"..", 2)], csum);
    if csum {
        seal_block(&mut lb, dseed(LOST_FOUND_INO));
    }
    wr(d, l.lost_found_block * bs, &lb)?;
    let mut empty = alloc::vec![0u8; bs as usize];
    dir_block(&mut empty, &[], csum);
    if csum {
        seal_block(&mut empty, dseed(LOST_FOUND_INO));
    }
    for k in 1..LOST_FOUND_BLOCKS {
        wr(d, (l.lost_found_block + k) * bs, &empty)?;
    }

    // The journal: zeroed, and its super block (big-endian) in its first block.
    zero(d, l.journal_start * bs, l.journal_blocks * bs)?;
    let mut js = alloc::vec![0u8; 1024];
    pb32(&mut js, 0x0, crate::journal::MAGIC); // h_magic
    pb32(&mut js, 0x4, 4); // h_blocktype: super block v2
    pb32(&mut js, 0xC, bs as u32); // s_blocksize
    pb32(&mut js, 0x10, l.journal_blocks as u32); // s_maxlen
    pb32(&mut js, 0x14, 1); // s_first: the first block of log data
    pb32(&mut js, 0x18, 1); // s_sequence
    // s_start 0: the journal is empty, nothing to replay.
    let mut jinc = 0x1; // revoke
    if o.bit64 {
        jinc |= 0x2;
    }
    if csum {
        jinc |= 0x10; // checksum v3
    }
    pb32(&mut js, 0x28, jinc);
    js[0x30..0x40].copy_from_slice(&o.uuid);
    pb32(&mut js, 0x40, 1); // s_nr_users
    if csum {
        js[0x50] = 4; // crc32c
    }
    js[0x100..0x110].copy_from_slice(&o.uuid); // s_users[0]
    if csum {
        let c = crc32c(!0, &js);
        pb32(&mut js, 0xFC, c);
    }
    wr(d, l.journal_start * bs, &js)?;

    // The super block.
    let total_inodes = ipg * l.groups;
    let mut sb = alloc::vec![0u8; 1024];
    p32(&mut sb, S_INODES_COUNT, total_inodes as u32);
    p32(&mut sb, S_BLOCKS_LO, l.blocks as u32);
    p32(&mut sb, S_BLOCKS_HI, (l.blocks >> 32) as u32);
    p32(&mut sb, S_R_BLOCKS_LO, (l.blocks / 20) as u32); // 5% for root
    p32(&mut sb, S_FREE_BLOCKS_LO, free_blocks_total as u32);
    if o.bit64 {
        p32(&mut sb, S_FREE_BLOCKS_HI, (free_blocks_total >> 32) as u32);
    }
    let first_ino = FIRST_INO;
    let used0 = if o.orphan_file { ORPHAN_FILE_INO as u64 } else { FIRST_INO as u64 };
    p32(&mut sb, S_FREE_INODES, (total_inodes - used0) as u32);
    p32(&mut sb, S_FIRST_DATA_BLOCK, l.first_data as u32);
    let log = bs.trailing_zeros() - 10;
    p32(&mut sb, S_LOG_BLOCK_SIZE, log);
    p32(&mut sb, S_LOG_CLUSTER_SIZE, log);
    p32(&mut sb, S_BLOCKS_PER_GROUP, l.blocks_per_group as u32);
    p32(&mut sb, S_CLUSTERS_PER_GROUP, l.blocks_per_group as u32);
    p32(&mut sb, S_INODES_PER_GROUP, ipg as u32);
    p32(&mut sb, S_WTIME, t);
    p16(&mut sb, S_MAX_MNT_COUNT, 0xFFFF); // -1, no check by count
    p16(&mut sb, S_MAGIC, MAGIC);
    p16(&mut sb, S_STATE, 1); // clean
    p16(&mut sb, S_ERRORS, 1); // continue
    p32(&mut sb, S_LASTCHECK, t);
    p32(&mut sb, S_REV_LEVEL, 1); // dynamic
    p32(&mut sb, S_FIRST_INO, first_ino);
    p16(&mut sb, S_INODE_SIZE, INODE_SIZE as u16);
    let mut compat = feat::COMPAT_HAS_JOURNAL | feat::COMPAT_EXT_ATTR | feat::COMPAT_DIR_INDEX;
    if o.orphan_file {
        compat |= feat::COMPAT_ORPHAN_FILE;
    }
    p32(&mut sb, S_FEATURE_COMPAT, compat);
    let mut inc = feat::INCOMPAT_FILETYPE | feat::INCOMPAT_EXTENTS;
    if o.bit64 {
        inc |= feat::INCOMPAT_64BIT;
    }
    if o.largedir {
        inc |= feat::INCOMPAT_LARGEDIR;
    }
    p32(&mut sb, S_FEATURE_INCOMPAT, inc);
    let ro = feat::RO_SPARSE_SUPER
        | feat::RO_LARGE_FILE
        | feat::RO_HUGE_FILE
        | feat::RO_DIR_NLINK
        | feat::RO_EXTRA_ISIZE
        | if csum { feat::RO_METADATA_CSUM } else { feat::RO_GDT_CSUM };
    p32(&mut sb, S_FEATURE_RO_COMPAT, ro);
    sb[S_UUID..S_UUID + 16].copy_from_slice(&o.uuid);
    let name = &o.label[..o.label.len().min(16)];
    sb[S_VOLUME_NAME..S_VOLUME_NAME + name.len()].copy_from_slice(name);
    p32(&mut sb, S_JOURNAL_INUM, JOURNAL_INO);
    if o.orphan_file {
        p32(&mut sb, S_ORPHAN_FILE_INUM, ORPHAN_FILE_INO);
    }
    sb[S_HASH_SEED..S_HASH_SEED + 16].copy_from_slice(&o.hash_seed);
    sb[S_DEF_HASH_VERSION] = o.hash_version.min(2);
    sb[S_JNL_BACKUP_TYPE] = 1; // s_jnl_blocks holds the journal inode's i_block
    p16(&mut sb, S_DESC_SIZE, if o.bit64 { l.desc_size as u16 } else { 0 });
    p32(&mut sb, 0x100, 0x000C); // s_default_mount_opts: user_xattr, acl
    p32(&mut sb, S_MKFS_TIME, t);
    sb[S_JNL_BLOCKS..S_JNL_BLOCKS + 60].copy_from_slice(&journal_inode[I_BLOCK..I_BLOCK + 60]);
    p32(&mut sb, S_JNL_BLOCKS + 60, ((l.journal_blocks * bs) >> 32) as u32); // [15]: i_size_high
    p32(&mut sb, S_JNL_BLOCKS + 64, (l.journal_blocks * bs) as u32); // [16]: i_size
    p16(&mut sb, S_MIN_EXTRA_ISIZE, 32);
    p16(&mut sb, S_WANT_EXTRA_ISIZE, 32);
    // s_flags: how directory hashes treat a byte (signed on x86, unsigned on ARM).
    p32(&mut sb, S_FLAGS, if o.signed_hash { 0x1 } else { 0x2 });
    if csum {
        sb[S_CHECKSUM_TYPE] = 1; // crc32c
    }

    // The primary copy at byte 1024, its descriptors from the next block; the backups at each
    // sparse group's first block, each saying which group it is in.
    for g in 0..l.groups {
        if !has_super(g) {
            continue;
        }
        let mut copy = sb.clone();
        p16(&mut copy, S_BLOCK_GROUP_NR, g as u16);
        if csum {
            let c = crc32c(!0, &copy[..S_CHECKSUM]);
            p32(&mut copy, S_CHECKSUM, c);
        }
        let at = l.group_start(g) * bs;
        wr(d, if g == 0 { 1024 } else { at }, &copy)?;
        wr(d, at + bs, &gdt)?;
    }
    d.flush().map_err(|_| Error::Io)?;
    Ok(l)
}
