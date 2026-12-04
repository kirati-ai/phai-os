//! ext4, laid out as the Linux kernel's documentation describes it
//! (Documentation/filesystems/ext4/: "Super Block", "Block Group Descriptors", "Block and inode
//! Bitmaps", "Inode Table", "Index Nodes", "The Contents of inode.i_block" (extents),
//! "Directory Entries", "Journal (jbd2)").
//!
//! The shape made: 4 KiB blocks, 32768 blocks and up to 8192 inodes of 256 bytes per group,
//! sparse super block copies (groups 0, 1 and powers of 3, 5, 7), extents, a journal in inode 8,
//! group descriptors checked by CRC-16 (uninit_bg), so only group 0's inode table is written and
//! the kernel zeroes the others later, as mke2fs's default does. No 64-bit block numbers (up to
//! 16 TiB), no flex_bg, no metadata_csum: each is a later step, none is needed to be ext4.

use crate::{now, put16, put32, random16, size, write_at, zero, Device};
use std::io;

pub const BLOCK: u64 = 4096;
pub const BLOCKS_PER_GROUP: u64 = 32768;
pub const INODE_SIZE: u64 = 256;
/// One inode per 16 KiB, mke2fs's default ratio.
const INODE_RATIO: u64 = 16384;
const ROOT_INO: u32 = 2;
const JOURNAL_INO: u32 = 8;
const FIRST_INO: u32 = 11;
const LOST_FOUND_INO: u32 = 11;
const LOST_FOUND_BLOCKS: u64 = 4;

// Feature bits (the "Super Block" page).
const COMPAT_HAS_JOURNAL: u32 = 0x4;
const COMPAT_EXT_ATTR: u32 = 0x8;
const COMPAT_DIR_INDEX: u32 = 0x20;
const INCOMPAT_FILETYPE: u32 = 0x2;
const INCOMPAT_EXTENTS: u32 = 0x40;
const RO_COMPAT_SPARSE_SUPER: u32 = 0x1;
const RO_COMPAT_LARGE_FILE: u32 = 0x2;
const RO_COMPAT_HUGE_FILE: u32 = 0x8;
const RO_COMPAT_GDT_CSUM: u32 = 0x10;
const RO_COMPAT_DIR_NLINK: u32 = 0x20;
const RO_COMPAT_EXTRA_ISIZE: u32 = 0x40;

const BG_INODE_UNINIT: u16 = 0x1;
const BG_INODE_ZEROED: u16 = 0x4;
const EXTENTS_FL: u32 = 0x80000;

#[derive(Debug, Clone)]
pub struct Options {
    /// Up to 16 bytes.
    pub label: String,
    pub uuid: [u8; 16],
}

impl Default for Options {
    fn default() -> Options {
        Options { label: String::new(), uuid: random16() }
    }
}

/// The plan of the file system, worked out before anything is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub blocks: u64,
    pub groups: u64,
    pub inodes_per_group: u64,
    pub gdt_blocks: u64,
    pub itable_blocks: u64,
    pub journal_blocks: u64,
    /// The journal's first block (contiguous: one extent).
    pub journal_start: u64,
    pub root_block: u64,
    pub lost_found_block: u64,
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

/// mke2fs's journal size for a file system of this many 4 KiB blocks, at most 64 MiB here so
/// it fits one group as one extent.
pub fn journal_blocks(blocks: u64) -> u64 {
    match blocks {
        0..2048 => 0,
        2048..32768 => 1024,
        32768..262144 => 4096,
        262144..524288 => 8192,
        _ => 16384,
    }
}

impl Layout {
    pub fn plan(bytes: u64) -> io::Result<Layout> {
        let mut blocks = bytes / BLOCK;
        if blocks < 4096 {
            return Err(io::Error::other("too small for ext4 here (at least 16 MiB)"));
        }
        blocks = blocks.min(u32::MAX as u64);
        let mut groups = blocks.div_ceil(BLOCKS_PER_GROUP);
        let ipg_for = |groups: u64, blocks: u64| {
            let inodes = (blocks * BLOCK / INODE_RATIO).max(groups * 16);
            let per = inodes.div_ceil(groups);
            per.div_ceil(BLOCK / INODE_SIZE) * (BLOCK / INODE_SIZE)
        };
        let mut ipg = ipg_for(groups, blocks).min(BLOCKS_PER_GROUP / 4 * 4).min(8192);
        let gdt = |groups: u64| (groups * 32).div_ceil(BLOCK);
        let overhead = |g: u64, groups: u64, ipg: u64| (if has_super(g) { 1 + gdt(groups) } else { 0 }) + 2 + ipg * INODE_SIZE / BLOCK;
        // A last group too small to hold its own metadata and some data is left off (mke2fs does).
        let last = blocks - (groups - 1) * BLOCKS_PER_GROUP;
        if groups > 1 && last < overhead(groups - 1, groups, ipg) + 50 {
            groups -= 1;
            blocks = groups * BLOCKS_PER_GROUP;
            ipg = ipg_for(groups, blocks).min(8192);
        }
        let itable_blocks = ipg * INODE_SIZE / BLOCK;
        let data0 = overhead(0, groups, ipg);
        let root_block = data0;
        let lost_found_block = root_block + 1;
        let journal_blocks = journal_blocks(blocks);
        // The journal: in the middle group when that is whole (out of the way of the first
        // files), else right after lost+found in group 0.
        let mid = groups / 2;
        let mid_free = if mid + 1 < groups || blocks == groups * BLOCKS_PER_GROUP { BLOCKS_PER_GROUP - overhead(mid, groups, ipg) } else { 0 };
        let journal_start = if mid > 0 && mid_free >= journal_blocks {
            mid * BLOCKS_PER_GROUP + overhead(mid, groups, ipg)
        } else {
            lost_found_block + LOST_FOUND_BLOCKS
        };
        let group0_end = blocks.min(BLOCKS_PER_GROUP);
        if journal_start < BLOCKS_PER_GROUP && journal_start + journal_blocks > group0_end {
            return Err(io::Error::other("too small for a journal"));
        }
        Ok(Layout { blocks, groups, inodes_per_group: ipg, gdt_blocks: gdt(groups), itable_blocks, journal_blocks, journal_start, root_block, lost_found_block })
    }

    pub fn group_start(&self, g: u64) -> u64 {
        g * BLOCKS_PER_GROUP
    }

    pub fn group_blocks(&self, g: u64) -> u64 {
        if g + 1 == self.groups {
            self.blocks - g * BLOCKS_PER_GROUP
        } else {
            BLOCKS_PER_GROUP
        }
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
        let mut used = vec![(start, it + self.itable_blocks - start)];
        let end = start + self.group_blocks(g);
        for (a, n) in [(self.root_block, 1), (self.lost_found_block, LOST_FOUND_BLOCKS), (self.journal_start, self.journal_blocks)] {
            if n > 0 && a >= start && a < end {
                used.push((a, n));
            }
        }
        used
    }
}

/// CRC-16 as the kernel's lib/crc16.c computes it (polynomial 0x8005, least significant bit
/// first), for group descriptors under uninit_bg ("Block Group Descriptors": bg_checksum).
pub fn crc16(mut crc: u16, data: &[u8]) -> u16 {
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xA001 } else { crc >> 1 };
        }
    }
    crc
}

fn dirent(b: &mut [u8], at: usize, ino: u32, rec_len: u16, name: &[u8], file_type: u8) {
    put32(b, at, ino);
    put16(b, at + 4, rec_len);
    b[at + 6] = name.len() as u8;
    b[at + 7] = file_type;
    b[at + 8..at + 8 + name.len()].copy_from_slice(name);
}

/// An inode with one extent (`len` blocks at `start`).
fn inode(mode: u16, links: u16, size: u64, start: u64, len: u64, t: u32) -> [u8; 256] {
    let mut i = [0u8; 256];
    put16(&mut i, 0, mode);
    put32(&mut i, 4, size as u32); // i_size_lo
    put32(&mut i, 8, t); // atime
    put32(&mut i, 12, t); // ctime
    put32(&mut i, 16, t); // mtime
    put16(&mut i, 26, links);
    put32(&mut i, 28, (len * BLOCK / 512) as u32); // i_blocks_lo, 512-byte units
    put32(&mut i, 32, EXTENTS_FL);
    // i_block: the extent header and one extent (the "Extent Tree" page).
    put16(&mut i, 40, 0xF30A); // eh_magic
    put16(&mut i, 42, 1); // eh_entries
    put16(&mut i, 44, 4); // eh_max: four fit in the inode
    put16(&mut i, 46, 0); // eh_depth: leaves
    put32(&mut i, 52, 0); // ee_block
    put16(&mut i, 56, len as u16); // ee_len
    put16(&mut i, 58, (start >> 32) as u16); // ee_start_hi
    put32(&mut i, 60, start as u32); // ee_start_lo
    put32(&mut i, 108, (size >> 32) as u32); // i_size_high
    put16(&mut i, 128, 32); // i_extra_isize
    put32(&mut i, 144, t); // i_crtime
    i
}

/// Makes ext4 on the whole of `d`.
pub fn make(d: &mut dyn Device, o: &Options) -> io::Result<Layout> {
    let l = Layout::plan(size(d)?)?;
    let t = now();
    let ipg = l.inodes_per_group;

    // Block 0: nothing before the super block (old boot sectors and signatures go).
    zero(d, 0, BLOCK)?;

    // Group descriptors (32 bytes each) and each group's bitmaps.
    let mut gdt = vec![0u8; (l.gdt_blocks * BLOCK) as usize];
    let mut free_blocks_total = 0u64;
    for g in 0..l.groups {
        let (bb, ib, it) = l.group_meta(g);
        let start = l.group_start(g);
        let n = l.group_blocks(g);
        // Block bitmap: a bit per block of the group; the bits past a short last group are set.
        let mut bmap = vec![0u8; BLOCK as usize];
        let mut used = 0u64;
        for (a, len) in l.used_in_group(g) {
            for b in a..a + len {
                let k = (b - start) as usize;
                bmap[k / 8] |= 1 << (k % 8);
            }
            used += len;
        }
        for k in n as usize..BLOCKS_PER_GROUP as usize {
            bmap[k / 8] |= 1 << (k % 8);
        }
        write_at(d, bb * BLOCK, &bmap)?;
        // Inode bitmap: group 0 has inodes 1-11 in use; the bits past inodes_per_group are set.
        let mut imap = vec![0u8; BLOCK as usize];
        let used_inodes = if g == 0 { FIRST_INO as u64 } else { 0 };
        for k in 0..used_inodes as usize {
            imap[k / 8] |= 1 << (k % 8);
        }
        for k in ipg as usize..(BLOCK * 8) as usize {
            imap[k / 8] |= 1 << (k % 8);
        }
        write_at(d, ib * BLOCK, &imap)?;
        let free = n - used;
        free_blocks_total += free;
        let e = &mut gdt[(g * 32) as usize..(g * 32 + 32) as usize];
        put32(e, 0, bb as u32);
        put32(e, 4, ib as u32);
        put32(e, 8, it as u32);
        put16(e, 12, free as u16);
        put16(e, 14, (ipg - used_inodes) as u16);
        put16(e, 16, if g == 0 { 2 } else { 0 }); // directories: / and lost+found
        put16(e, 18, if g == 0 { BG_INODE_ZEROED } else { BG_INODE_UNINIT });
        put16(e, 28, (ipg - used_inodes) as u16); // bg_itable_unused
        let mut crc = crc16(0xFFFF, &o.uuid);
        crc = crc16(crc, &(g as u32).to_le_bytes());
        crc = crc16(crc, &e[..30]);
        put16(e, 30, crc);
    }

    // Group 0's inode table, zeroed, then its inodes.
    let (_, _, it0) = l.group_meta(0);
    zero(d, it0 * BLOCK, l.itable_blocks * BLOCK)?;
    let ino_at = |ino: u32| it0 * BLOCK + (ino as u64 - 1) * INODE_SIZE;
    write_at(d, ino_at(ROOT_INO), &inode(0o040755, 3, BLOCK, l.root_block, 1, t))?;
    write_at(d, ino_at(LOST_FOUND_INO), &inode(0o040700, 2, LOST_FOUND_BLOCKS * BLOCK, l.lost_found_block, LOST_FOUND_BLOCKS, t))?;
    let journal_inode = inode(0o100600, 1, l.journal_blocks * BLOCK, l.journal_start, l.journal_blocks, t);
    write_at(d, ino_at(JOURNAL_INO), &journal_inode)?;

    // The root directory: ".", "..", "lost+found" (file type 2: directory).
    let mut root = vec![0u8; BLOCK as usize];
    dirent(&mut root, 0, ROOT_INO, 12, b".", 2);
    dirent(&mut root, 12, ROOT_INO, 12, b"..", 2);
    dirent(&mut root, 24, LOST_FOUND_INO, (BLOCK - 24) as u16, b"lost+found", 2);
    write_at(d, l.root_block * BLOCK, &root)?;
    // lost+found: "." and ".." in its first block, then empty blocks (an entry of inode 0
    // spanning the block), so e2fsck can put files back without asking for blocks.
    let mut lf = vec![0u8; BLOCK as usize];
    dirent(&mut lf, 0, LOST_FOUND_INO, 12, b".", 2);
    dirent(&mut lf, 12, ROOT_INO, (BLOCK - 12) as u16, b"..", 2);
    write_at(d, l.lost_found_block * BLOCK, &lf)?;
    let mut empty = vec![0u8; BLOCK as usize];
    put16(&mut empty, 4, BLOCK as u16);
    for k in 1..LOST_FOUND_BLOCKS {
        write_at(d, (l.lost_found_block + k) * BLOCK, &empty)?;
    }

    // The journal: zeroed, and its super block (big-endian) in its first block.
    zero(d, l.journal_start * BLOCK, l.journal_blocks * BLOCK)?;
    let mut js = vec![0u8; 1024];
    let be = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_be_bytes());
    be(&mut js, 0x0, 0xC03B_3998); // h_magic
    be(&mut js, 0x4, 4); // h_blocktype: super block v2
    be(&mut js, 0xC, BLOCK as u32); // s_blocksize
    be(&mut js, 0x10, l.journal_blocks as u32); // s_maxlen
    be(&mut js, 0x14, 1); // s_first: the first block of log data
    be(&mut js, 0x18, 1); // s_sequence
    // s_start 0: the journal is empty, nothing to replay.
    js[0x30..0x40].copy_from_slice(&o.uuid);
    be(&mut js, 0x40, 1); // s_nr_users
    js[0x100..0x110].copy_from_slice(&o.uuid); // s_users[0]
    write_at(d, l.journal_start * BLOCK, &js)?;

    // The super block.
    let total_inodes = ipg * l.groups;
    let mut sb = vec![0u8; 1024];
    put32(&mut sb, 0x0, total_inodes as u32);
    put32(&mut sb, 0x4, l.blocks as u32);
    put32(&mut sb, 0x8, (l.blocks / 20) as u32); // 5% for root
    put32(&mut sb, 0xC, free_blocks_total as u32);
    put32(&mut sb, 0x10, (total_inodes - FIRST_INO as u64) as u32);
    put32(&mut sb, 0x14, 0); // s_first_data_block: 0 with 4 KiB blocks
    put32(&mut sb, 0x18, 2); // s_log_block_size: 1024 << 2
    put32(&mut sb, 0x1C, 2); // s_log_cluster_size
    put32(&mut sb, 0x20, BLOCKS_PER_GROUP as u32);
    put32(&mut sb, 0x24, BLOCKS_PER_GROUP as u32);
    put32(&mut sb, 0x28, ipg as u32);
    put32(&mut sb, 0x30, t); // s_wtime
    put16(&mut sb, 0x36, 0xFFFF); // s_max_mnt_count: -1, no check by count
    put16(&mut sb, 0x38, 0xEF53); // s_magic
    put16(&mut sb, 0x3A, 1); // s_state: clean
    put16(&mut sb, 0x3C, 1); // s_errors: continue
    put32(&mut sb, 0x40, t); // s_lastcheck
    put32(&mut sb, 0x4C, 1); // s_rev_level: dynamic
    put32(&mut sb, 0x54, FIRST_INO);
    put16(&mut sb, 0x58, INODE_SIZE as u16);
    put32(&mut sb, 0x5C, COMPAT_HAS_JOURNAL | COMPAT_EXT_ATTR | COMPAT_DIR_INDEX);
    put32(&mut sb, 0x60, INCOMPAT_FILETYPE | INCOMPAT_EXTENTS);
    put32(
        &mut sb,
        0x64,
        RO_COMPAT_SPARSE_SUPER | RO_COMPAT_LARGE_FILE | RO_COMPAT_HUGE_FILE | RO_COMPAT_GDT_CSUM | RO_COMPAT_DIR_NLINK | RO_COMPAT_EXTRA_ISIZE,
    );
    sb[0x68..0x78].copy_from_slice(&o.uuid);
    let name = o.label.as_bytes();
    sb[0x78..0x78 + name.len().min(16)].copy_from_slice(&name[..name.len().min(16)]);
    put32(&mut sb, 0xE0, JOURNAL_INO);
    sb[0xEC..0xFC].copy_from_slice(&random16()); // s_hash_seed
    sb[0xFC] = 1; // s_def_hash_version: half_md4
    sb[0xFD] = 1; // s_jnl_backup_type: s_jnl_blocks holds the journal inode's i_block
    put32(&mut sb, 0x100, 0x000C); // s_default_mount_opts: user_xattr, acl
    put32(&mut sb, 0x108, t); // s_mkfs_time
    sb[0x10C..0x10C + 60].copy_from_slice(&journal_inode[40..100]); // s_jnl_blocks[0..15]
    put32(&mut sb, 0x10C + 60, ((l.journal_blocks * BLOCK) >> 32) as u32); // [15]: i_size_high
    put32(&mut sb, 0x10C + 64, (l.journal_blocks * BLOCK) as u32); // [16]: i_size
    put16(&mut sb, 0x15C, 32); // s_min_extra_isize
    put16(&mut sb, 0x15E, 32); // s_want_extra_isize
    // s_flags: how directory hashes treat a char (signed on x86, unsigned on ARM).
    put32(&mut sb, 0x160, if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { 0x2 } else { 0x1 });

    // The primary copy at byte 1024, its descriptors from block 1; the backups at each
    // sparse group's first block, each saying which group it is in.
    for g in 0..l.groups {
        if !has_super(g) {
            continue;
        }
        let mut copy = sb.clone();
        put16(&mut copy, 0x5A, g as u16); // s_block_group_nr
        let at = l.group_start(g) * BLOCK;
        write_at(d, if g == 0 { 1024 } else { at }, &copy)?;
        write_at(d, at + BLOCK, &gdt)?;
    }
    d.flush()?;
    Ok(l)
}
