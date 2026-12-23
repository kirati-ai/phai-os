//! The superblock and the group descriptors: where things are, which features the disk uses, and the
//! checksums that guard them (ext4 documentation, "Super Block" and "Block Group Descriptors").

use crate::Error;
use crate::bytes::*;
use crate::crc::{crc16, crc32c};

pub(crate) const MAGIC: u16 = 0xEF53;

// Superblock fields (offsets inside the 1024-byte superblock).
pub(crate) const S_INODES_COUNT: usize = 0x0;
pub(crate) const S_BLOCKS_LO: usize = 0x4;
pub(crate) const S_R_BLOCKS_LO: usize = 0x8;
pub(crate) const S_FREE_BLOCKS_LO: usize = 0xC;
pub(crate) const S_FREE_INODES: usize = 0x10;
pub(crate) const S_FIRST_DATA_BLOCK: usize = 0x14;
pub(crate) const S_LOG_BLOCK_SIZE: usize = 0x18;
pub(crate) const S_LOG_CLUSTER_SIZE: usize = 0x1C;
pub(crate) const S_BLOCKS_PER_GROUP: usize = 0x20;
pub(crate) const S_CLUSTERS_PER_GROUP: usize = 0x24;
pub(crate) const S_INODES_PER_GROUP: usize = 0x28;
pub(crate) const S_MTIME: usize = 0x2C;
pub(crate) const S_WTIME: usize = 0x30;
pub(crate) const S_MNT_COUNT: usize = 0x34;
pub(crate) const S_MAX_MNT_COUNT: usize = 0x36;
pub(crate) const S_MAGIC: usize = 0x38;
pub(crate) const S_STATE: usize = 0x3A;
/// In `S_STATE`: errors were found.
pub(crate) const STATE_ERRORS: u16 = 0x2;
pub(crate) const S_ERRORS: usize = 0x3C;
pub(crate) const S_LASTCHECK: usize = 0x40;
pub(crate) const S_REV_LEVEL: usize = 0x4C;
pub(crate) const S_DEF_RESUID: usize = 0x50;
pub(crate) const S_DEF_RESGID: usize = 0x52;
pub(crate) const S_FIRST_INO: usize = 0x54;
pub(crate) const S_INODE_SIZE: usize = 0x58;
pub(crate) const S_BLOCK_GROUP_NR: usize = 0x5A;
pub(crate) const S_FEATURE_COMPAT: usize = 0x5C;
pub(crate) const S_FEATURE_INCOMPAT: usize = 0x60;
pub(crate) const S_FEATURE_RO_COMPAT: usize = 0x64;
pub(crate) const S_UUID: usize = 0x68;
pub(crate) const S_VOLUME_NAME: usize = 0x78;
pub(crate) const S_RESERVED_GDT_BLOCKS: usize = 0xCE;
pub(crate) const S_JOURNAL_INUM: usize = 0xE0;
pub(crate) const S_JOURNAL_DEV: usize = 0xE4;
pub(crate) const S_LAST_ORPHAN: usize = 0xE8;
pub(crate) const S_HASH_SEED: usize = 0xEC;
pub(crate) const S_DEF_HASH_VERSION: usize = 0xFC;
pub(crate) const S_JNL_BACKUP_TYPE: usize = 0xFD;
pub(crate) const S_DESC_SIZE: usize = 0xFE;
pub(crate) const S_MKFS_TIME: usize = 0x108;
pub(crate) const S_JNL_BLOCKS: usize = 0x10C;
pub(crate) const S_BLOCKS_HI: usize = 0x150;
pub(crate) const S_R_BLOCKS_HI: usize = 0x154;
pub(crate) const S_FREE_BLOCKS_HI: usize = 0x158;
pub(crate) const S_MIN_EXTRA_ISIZE: usize = 0x15C;
pub(crate) const S_WANT_EXTRA_ISIZE: usize = 0x15E;
pub(crate) const S_FLAGS: usize = 0x160;
pub(crate) const S_CHECKSUM_TYPE: usize = 0x175;
/// From `s_error_count` to the end of `s_last_error_func`: what errors were seen, when and where.
pub(crate) const S_ERROR_LOG: core::ops::Range<usize> = 0x194..0x200;
// s_orphan_file_inum, after s_encoding and s_encoding_flags (0x27C, 0x27E) in the documentation's table; it was
// 0x188 (s_snapshot_r_blocks_count) until ค5.7's Alpine image showed Linux keeps it here (inode 12 at 0x280)
pub(crate) const S_ORPHAN_FILE_INUM: usize = 0x280;
pub(crate) const S_BACKUP_BGS: usize = 0x24C;
pub(crate) const S_CHECKSUM_SEED: usize = 0x270;
pub(crate) const S_CHECKSUM: usize = 0x3FC;

pub(crate) mod feat {
    pub const COMPAT_HAS_JOURNAL: u32 = 0x4;
    pub const COMPAT_EXT_ATTR: u32 = 0x8;
    pub const COMPAT_RESIZE_INODE: u32 = 0x10;
    pub const COMPAT_DIR_INDEX: u32 = 0x20;
    pub const COMPAT_SPARSE_SUPER2: u32 = 0x200;
    pub const COMPAT_ORPHAN_FILE: u32 = 0x1000;

    pub const INCOMPAT_FILETYPE: u32 = 0x2;
    pub const INCOMPAT_RECOVER: u32 = 0x4;
    pub const INCOMPAT_EXTENTS: u32 = 0x40;
    pub const INCOMPAT_64BIT: u32 = 0x80;
    pub const INCOMPAT_FLEX_BG: u32 = 0x200;
    pub const INCOMPAT_CSUM_SEED: u32 = 0x2000;
    pub const INCOMPAT_LARGEDIR: u32 = 0x4000;

    pub const RO_SPARSE_SUPER: u32 = 0x1;
    pub const RO_LARGE_FILE: u32 = 0x2;
    pub const RO_HUGE_FILE: u32 = 0x8;
    pub const RO_GDT_CSUM: u32 = 0x10;
    pub const RO_DIR_NLINK: u32 = 0x20;
    pub const RO_EXTRA_ISIZE: u32 = 0x40;
    pub const RO_BIGALLOC: u32 = 0x200;
    pub const RO_METADATA_CSUM: u32 = 0x400;
    pub const RO_ORPHAN_PRESENT: u32 = 0x1000;
}

/// Magic number stored in the tail of each `orphan_file` block.
pub(crate) const ORPHAN_BLOCK_MAGIC: u32 = 0x0b10_ca04;

/// An orphan file block's checksum (its tail's last word): crc32c from the orphan file inode's seed (UUID, inode
/// number, generation) over the block's physical number (64 bits, little-endian) and the block without its 8-byte
/// tail. Measured on Alpine's mkfs.ext4 1.47.4 / Linux 6.18 image (ค5.7, every block of inode 12 agrees); until then
/// phai-ext4 summed the block without the number and with the magic, and refused Linux's orphan file.
pub(crate) fn orphan_block_csum(inode_seed: u32, pblk: u64, block: &[u8]) -> u32 {
    crc32c(crc32c(inode_seed, &pblk.to_le_bytes()), &block[..block.len() - 8])
}

/// The incompat features this crate implements: `filetype`, `needs_recovery`, `extent`, `64bit`,
/// `flex_bg`, `metadata_csum_seed`, `largedir`. Any other bit (`meta_bg`, `journal_dev`, `mmp`,
/// `ea_inode`, `dirdata`, `inline_data`, `encrypt`, `casefold`...) refuses the mount.
pub const SUPPORTED_INCOMPAT: u32 = feat::INCOMPAT_FILETYPE
    | feat::INCOMPAT_RECOVER
    | feat::INCOMPAT_EXTENTS
    | feat::INCOMPAT_64BIT
    | feat::INCOMPAT_FLEX_BG
    | feat::INCOMPAT_CSUM_SEED
    | feat::INCOMPAT_LARGEDIR;

/// The ro_compat features this crate keeps right when it writes: `sparse_super`, `large_file`,
/// `huge_file`, `uninit_bg` (gdt_csum), `dir_nlink`, `extra_isize`, `metadata_csum`, `orphan_present`.
/// Any other bit (`quota`, `bigalloc`, `project`, `verity`...) mounts read-only.
pub const WRITABLE_RO_COMPAT: u32 = feat::RO_SPARSE_SUPER
    | feat::RO_LARGE_FILE
    | feat::RO_HUGE_FILE
    | feat::RO_GDT_CSUM
    | feat::RO_DIR_NLINK
    | feat::RO_EXTRA_ISIZE
    | feat::RO_METADATA_CSUM
    | feat::RO_ORPHAN_PRESENT;

// Group descriptor fields.
pub(crate) const BG_BLOCK_BITMAP_LO: usize = 0x0;
pub(crate) const BG_INODE_BITMAP_LO: usize = 0x4;
pub(crate) const BG_INODE_TABLE_LO: usize = 0x8;
pub(crate) const BG_FREE_BLOCKS_LO: usize = 0xC;
pub(crate) const BG_FREE_INODES_LO: usize = 0xE;
pub(crate) const BG_USED_DIRS_LO: usize = 0x10;
pub(crate) const BG_FLAGS: usize = 0x12;
pub(crate) const BG_BLOCK_BITMAP_CSUM_LO: usize = 0x18;
pub(crate) const BG_INODE_BITMAP_CSUM_LO: usize = 0x1A;
pub(crate) const BG_ITABLE_UNUSED_LO: usize = 0x1C;
pub(crate) const BG_CHECKSUM: usize = 0x1E;
pub(crate) const BG_BLOCK_BITMAP_HI: usize = 0x20;
pub(crate) const BG_INODE_BITMAP_HI: usize = 0x24;
pub(crate) const BG_INODE_TABLE_HI: usize = 0x28;
pub(crate) const BG_FREE_BLOCKS_HI: usize = 0x2C;
pub(crate) const BG_FREE_INODES_HI: usize = 0x2E;
pub(crate) const BG_USED_DIRS_HI: usize = 0x30;
pub(crate) const BG_ITABLE_UNUSED_HI: usize = 0x32;
pub(crate) const BG_BLOCK_BITMAP_CSUM_HI: usize = 0x38;
pub(crate) const BG_INODE_BITMAP_CSUM_HI: usize = 0x3A;

pub(crate) const BG_INODE_UNINIT: u16 = 0x1;
pub(crate) const BG_BLOCK_UNINIT: u16 = 0x2;
pub(crate) const BG_INODE_ZEROED: u16 = 0x4;

/// The checksum kind of the group descriptors.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Csum {
    None,
    Gdt,
    Meta,
}

/// The geometry and features read from the superblock at mount. The fields that change (free counts,
/// state, times) are kept in the superblock's own block in the cache, never here.
#[derive(Clone, Debug)]
pub(crate) struct Super {
    pub bs: u32,
    pub blocks: u64,
    pub inodes: u32,
    pub first_data: u32,
    pub bpg: u32,
    pub ipg: u32,
    pub isz: u32,
    pub desc_size: u32,
    pub groups: u32,
    pub gdt_blocks: u32,
    pub reserved_gdt: u32,
    pub compat: u32,
    pub incompat: u32,
    pub ro_compat: u32,
    pub first_ino: u32,
    pub uuid: [u8; 16],
    pub seed: u32,
    pub csum: Csum,
    pub hash_seed: [u32; 4],
    pub def_hash: u8,
    pub unsigned_hash: bool,
    pub journal_ino: u32,
    pub last_orphan: u32,
    pub orphan_file_inum: u32,
    /// Someone who had the disk before found it broken, and nothing has repaired it since.
    pub errors: bool,
    /// Blocks kept for root, and who else may use them.
    pub r_blocks: u64,
    pub resuid: u32,
    pub resgid: u32,
    pub backup_bgs: [u32; 2],
    /// The block that holds the superblock and the offset inside it.
    pub sb_blk: u64,
    pub sb_off: usize,
}

impl Super {
    /// Reads and checks a superblock (1024 bytes). `dev_blocks_hint` is the device's size in bytes.
    pub fn parse(r: &[u8], dev_size: u64) -> Result<Super, Error> {
        if r.len() < 1024 || g16(r, S_MAGIC) != MAGIC {
            return Err(Error::Corrupt("no ext4 superblock"));
        }
        if g32(r, S_REV_LEVEL) < 1 {
            return Err(Error::Unsupported("revision 0 file system"));
        }
        let log = g32(r, S_LOG_BLOCK_SIZE);
        if log > 6 {
            return Err(Error::Corrupt("block size"));
        }
        let bs = 1024u32 << log;
        if g32(r, S_LOG_CLUSTER_SIZE) != log && g32(r, S_FEATURE_RO_COMPAT) & feat::RO_BIGALLOC == 0 {
            return Err(Error::Corrupt("cluster size without bigalloc"));
        }
        let incompat = g32(r, S_FEATURE_INCOMPAT);
        let ro_compat = g32(r, S_FEATURE_RO_COMPAT);
        let compat = g32(r, S_FEATURE_COMPAT);
        if incompat & !SUPPORTED_INCOMPAT != 0 {
            return Err(Error::Unsupported("an incompat feature this kernel does not implement"));
        }
        if ro_compat & feat::RO_BIGALLOC != 0 {
            return Err(Error::Unsupported("bigalloc"));
        }
        let meta = ro_compat & feat::RO_METADATA_CSUM != 0;
        if meta && g8(r, S_CHECKSUM_TYPE) != 1 {
            return Err(Error::Unsupported("a checksum type other than crc32c"));
        }
        if meta && crc32c(!0, &r[..S_CHECKSUM]) != g32(r, S_CHECKSUM) {
            return Err(Error::Corrupt("superblock checksum"));
        }
        let is64 = incompat & feat::INCOMPAT_64BIT != 0;
        let mut blocks = g32(r, S_BLOCKS_LO) as u64;
        if is64 {
            blocks |= (g32(r, S_BLOCKS_HI) as u64) << 32;
        }
        let first_data = g32(r, S_FIRST_DATA_BLOCK);
        if first_data != if bs == 1024 { 1 } else { 0 } {
            return Err(Error::Corrupt("first data block"));
        }
        if blocks <= first_data as u64 + 1 || blocks > dev_size / bs as u64 {
            return Err(Error::Corrupt("block count past the device"));
        }
        let bpg = g32(r, S_BLOCKS_PER_GROUP);
        let ipg = g32(r, S_INODES_PER_GROUP);
        if bpg == 0 || bpg > bs * 8 || bpg % 8 != 0 || g32(r, S_CLUSTERS_PER_GROUP) != bpg {
            return Err(Error::Corrupt("blocks per group"));
        }
        let isz = g16(r, S_INODE_SIZE) as u32;
        if isz < 128 || isz > bs || !isz.is_power_of_two() {
            return Err(Error::Corrupt("inode size"));
        }
        if ipg == 0 || ipg > bs * 8 || ipg % 8 != 0 || (ipg as u64 * isz as u64) % bs as u64 != 0 {
            return Err(Error::Corrupt("inodes per group"));
        }
        let groups64 = (blocks - first_data as u64).div_ceil(bpg as u64);
        if groups64 == 0 || groups64 > u32::MAX as u64 / ipg as u64 {
            return Err(Error::Corrupt("group count"));
        }
        let groups = groups64 as u32;
        let inodes = g32(r, S_INODES_COUNT);
        if inodes != groups * ipg {
            return Err(Error::Corrupt("inode count"));
        }
        let desc_size = if is64 { g16(r, S_DESC_SIZE) as u32 } else { 32 };
        if desc_size < 32 || (is64 && desc_size < 64) || desc_size > 1024 || !desc_size.is_power_of_two() {
            return Err(Error::Corrupt("descriptor size"));
        }
        let gdt_blocks = ((groups as u64 * desc_size as u64).div_ceil(bs as u64)) as u32;
        let reserved_gdt = if compat & feat::COMPAT_RESIZE_INODE != 0 { g16(r, S_RESERVED_GDT_BLOCKS) as u32 } else { 0 };
        if 1 + gdt_blocks as u64 + reserved_gdt as u64 >= bpg as u64 {
            return Err(Error::Corrupt("descriptor table larger than a group"));
        }
        let first_ino = g32(r, S_FIRST_INO);
        if first_ino < 11 || first_ino >= inodes {
            return Err(Error::Corrupt("first inode"));
        }
        let mut uuid = [0u8; 16];
        uuid.copy_from_slice(&r[S_UUID..S_UUID + 16]);
        let seed = if incompat & feat::INCOMPAT_CSUM_SEED != 0 { g32(r, S_CHECKSUM_SEED) } else { crc32c(!0, &uuid) };
        let csum = if meta {
            Csum::Meta
        } else if ro_compat & feat::RO_GDT_CSUM != 0 {
            Csum::Gdt
        } else {
            Csum::None
        };
        let mut hash_seed = [0u32; 4];
        for (i, h) in hash_seed.iter_mut().enumerate() {
            *h = g32(r, S_HASH_SEED + 4 * i);
        }
        let journal_ino = if compat & feat::COMPAT_HAS_JOURNAL != 0 { g32(r, S_JOURNAL_INUM) } else { 0 };
        if journal_ino != 0 && (journal_ino >= first_ino || journal_ino == 2) {
            return Err(Error::Corrupt("journal inode number"));
        }
        if compat & feat::COMPAT_HAS_JOURNAL != 0 && journal_ino == 0 {
            if g32(r, S_JOURNAL_DEV) != 0 {
                return Err(Error::Unsupported("an external journal"));
            }
            return Err(Error::Corrupt("journal inode number"));
        }
        // As Linux on this machine for most of its life. A block larger than a page would also make the lists of what one
        // block holds larger than the heap gives when memory is short (review L24).
        match bs {
            ..=4096 => {}
            8192 => return Err(Error::Unsupported("blocks of 8 KiB, 4 KiB is the most")),
            16384 => return Err(Error::Unsupported("blocks of 16 KiB, 4 KiB is the most")),
            32768 => return Err(Error::Unsupported("blocks of 32 KiB, 4 KiB is the most")),
            _ => return Err(Error::Unsupported("blocks of 64 KiB, 4 KiB is the most")),
        }
        let flags = g32(r, S_FLAGS);
        Ok(Super {
            bs,
            blocks,
            inodes,
            first_data,
            bpg,
            ipg,
            isz,
            desc_size,
            groups,
            gdt_blocks,
            reserved_gdt,
            compat,
            incompat,
            ro_compat,
            first_ino,
            uuid,
            seed,
            csum,
            hash_seed,
            def_hash: g8(r, S_DEF_HASH_VERSION),
            unsigned_hash: flags & 0x2 != 0,
            journal_ino,
            last_orphan: g32(r, S_LAST_ORPHAN),
            orphan_file_inum: g32(r, S_ORPHAN_FILE_INUM),
            errors: g16(r, S_STATE) & STATE_ERRORS != 0,
            r_blocks: g32(r, S_R_BLOCKS_LO) as u64 | if incompat & feat::INCOMPAT_64BIT != 0 { (g32(r, S_R_BLOCKS_HI) as u64) << 32 } else { 0 },
            resuid: g16(r, S_DEF_RESUID) as u32,
            resgid: g16(r, S_DEF_RESGID) as u32,
            backup_bgs: [g32(r, S_BACKUP_BGS), g32(r, S_BACKUP_BGS + 4)],
            sb_blk: 1024 / bs as u64,
            sb_off: (1024 % bs) as usize,
        })
    }

    /// Why a disk with this superblock is only read, if it is. Asked of the one the disk has and of the one a replay brings.
    pub fn read_only_reason(&self) -> Option<&'static str> {
        if self.errors {
            // Written on, what is broken takes sound files with it. A repair clears the mark.
            Some("the disk is marked as having errors")
        } else {
            self.unwritable()
        }
    }

    /// As [`Super::read_only_reason`], the mark aside, which a repair clears.
    pub fn unwritable(&self) -> Option<&'static str> {
        let orphan_file = self.compat & feat::COMPAT_ORPHAN_FILE != 0;
        if self.ro_compat & !WRITABLE_RO_COMPAT != 0 {
            Some("a ro_compat feature this kernel does not keep")
        } else if self.journal_ino == 0 {
            Some("no journal")
        } else if orphan_file && self.orphan_file_inum == 0 {
            Some("orphan_file feature enabled without an orphan file inode")
        } else if orphan_file && self.orphan_file_inum < self.first_ino {
            // The journal's blocks, or the root's, would be read and written as the orphan file's.
            Some("the orphan file's inode is one of the file system's own")
        } else {
            None
        }
    }

    /// The sizes and counts, which no transaction changes while a disk keeps its size: a replay that brings others is refused.
    pub fn geometry(&self) -> [u64; 10] {
        [
            self.bs as u64,
            self.blocks,
            self.first_data as u64,
            self.bpg as u64,
            self.ipg as u64,
            self.isz as u64,
            self.desc_size as u64,
            self.reserved_gdt as u64,
            self.first_ino as u64,
            self.journal_ino as u64,
        ]
    }

    pub fn is64(&self) -> bool {
        self.incompat & feat::INCOMPAT_64BIT != 0
    }
    pub fn meta_csum(&self) -> bool {
        self.csum == Csum::Meta
    }
    pub fn filetype(&self) -> bool {
        self.incompat & feat::INCOMPAT_FILETYPE != 0
    }
    pub fn group_start(&self, g: u32) -> u64 {
        self.first_data as u64 + g as u64 * self.bpg as u64
    }
    /// How many blocks group `g` holds (the last may be short).
    pub fn group_len(&self, g: u32) -> u32 {
        let s = self.group_start(g);
        core::cmp::min(self.bpg as u64, self.blocks.saturating_sub(s)) as u32
    }
    pub fn group_of(&self, blk: u64) -> u32 {
        ((blk.saturating_sub(self.first_data as u64)) / self.bpg as u64) as u32
    }
    /// Whether group `g` holds a copy of the superblock and the descriptor table.
    pub fn has_super(&self, g: u32) -> bool {
        if g == 0 {
            return true;
        }
        if self.compat & feat::COMPAT_SPARSE_SUPER2 != 0 {
            return g == self.backup_bgs[0] || g == self.backup_bgs[1];
        }
        if self.ro_compat & feat::RO_SPARSE_SUPER == 0 || g == 1 {
            return true;
        }
        for p in [3u32, 5, 7] {
            let mut x = p;
            while x < g {
                match x.checked_mul(p) {
                    Some(n) => x = n,
                    None => break,
                }
            }
            if x == g {
                return true;
            }
        }
        false
    }
    /// The block and offset of group `g`'s descriptor.
    pub fn gd_loc(&self, g: u32) -> (u64, usize) {
        let byte = g as u64 * self.desc_size as u64;
        (self.first_data as u64 + 1 + byte / self.bs as u64, (byte % self.bs as u64) as usize)
    }
    /// Blocks of one group's inode table.
    pub fn itable_blocks(&self) -> u32 {
        // At most 8 inodes a byte of the bitmap block, each at most a block: 2^19 fits, the product in bytes does not.
        (self.ipg as u64 * self.isz as u64 / self.bs as u64) as u32
    }
    /// The largest number of logical blocks a file may have.
    pub fn max_lblocks(&self) -> u64 {
        // Extents address 2^32 logical blocks; the last is kept free so an end never overflows.
        (1u64 << 32) - 1
    }
}

/// A group descriptor's fields, read from its bytes.
pub(crate) struct Gd<'a> {
    pub b: &'a [u8],
    pub big: bool,
}

impl Gd<'_> {
    fn hi32(&self, lo: usize, hi: usize) -> u64 {
        g32(self.b, lo) as u64 | if self.big { (g32(self.b, hi) as u64) << 32 } else { 0 }
    }
    fn hi16(&self, lo: usize, hi: usize) -> u32 {
        g16(self.b, lo) as u32 | if self.big { (g16(self.b, hi) as u32) << 16 } else { 0 }
    }
    pub fn block_bitmap(&self) -> u64 {
        self.hi32(BG_BLOCK_BITMAP_LO, BG_BLOCK_BITMAP_HI)
    }
    pub fn inode_bitmap(&self) -> u64 {
        self.hi32(BG_INODE_BITMAP_LO, BG_INODE_BITMAP_HI)
    }
    pub fn inode_table(&self) -> u64 {
        self.hi32(BG_INODE_TABLE_LO, BG_INODE_TABLE_HI)
    }
    pub fn free_blocks(&self) -> u32 {
        self.hi16(BG_FREE_BLOCKS_LO, BG_FREE_BLOCKS_HI)
    }
    pub fn free_inodes(&self) -> u32 {
        self.hi16(BG_FREE_INODES_LO, BG_FREE_INODES_HI)
    }
    pub fn used_dirs(&self) -> u32 {
        self.hi16(BG_USED_DIRS_LO, BG_USED_DIRS_HI)
    }
    pub fn itable_unused(&self) -> u32 {
        self.hi16(BG_ITABLE_UNUSED_LO, BG_ITABLE_UNUSED_HI)
    }
    pub fn flags(&self) -> u16 {
        g16(self.b, BG_FLAGS)
    }
}

fn put_hi16(b: &mut [u8], big: bool, lo: usize, hi: usize, v: u32) {
    p16(b, lo, v as u16);
    if big {
        p16(b, hi, (v >> 16) as u16);
    }
}
pub(crate) fn gd_set_free_blocks(b: &mut [u8], big: bool, v: u32) {
    put_hi16(b, big, BG_FREE_BLOCKS_LO, BG_FREE_BLOCKS_HI, v)
}
pub(crate) fn gd_set_free_inodes(b: &mut [u8], big: bool, v: u32) {
    put_hi16(b, big, BG_FREE_INODES_LO, BG_FREE_INODES_HI, v)
}
pub(crate) fn gd_set_used_dirs(b: &mut [u8], big: bool, v: u32) {
    put_hi16(b, big, BG_USED_DIRS_LO, BG_USED_DIRS_HI, v)
}
pub(crate) fn gd_set_itable_unused(b: &mut [u8], big: bool, v: u32) {
    put_hi16(b, big, BG_ITABLE_UNUSED_LO, BG_ITABLE_UNUSED_HI, v)
}
pub(crate) fn gd_set_bitmap_csums(b: &mut [u8], big: bool, block: u32, inode: u32) {
    put_hi16(b, big, BG_BLOCK_BITMAP_CSUM_LO, BG_BLOCK_BITMAP_CSUM_HI, block);
    put_hi16(b, big, BG_INODE_BITMAP_CSUM_LO, BG_INODE_BITMAP_CSUM_HI, inode);
}
pub(crate) fn gd_set_loc(b: &mut [u8], big: bool, bb: u64, ib: u64, it: u64) {
    p32(b, BG_BLOCK_BITMAP_LO, bb as u32);
    p32(b, BG_INODE_BITMAP_LO, ib as u32);
    p32(b, BG_INODE_TABLE_LO, it as u32);
    if big {
        p32(b, BG_BLOCK_BITMAP_HI, (bb >> 32) as u32);
        p32(b, BG_INODE_BITMAP_HI, (ib >> 32) as u32);
        p32(b, BG_INODE_TABLE_HI, (it >> 32) as u32);
    }
}

/// A group descriptor's checksum (`desc` is its `desc_size` bytes), or `None` without checksums.
pub(crate) fn gd_csum(sb: &Super, g: u32, desc: &[u8]) -> Option<u16> {
    match sb.csum {
        Csum::None => None,
        Csum::Meta => {
            let mut c = crc32c(sb.seed, &g.to_le_bytes());
            c = crc32c(c, &desc[..BG_CHECKSUM]);
            c = crc32c(c, &[0, 0]);
            c = crc32c(c, &desc[BG_CHECKSUM + 2..]);
            Some(c as u16)
        }
        Csum::Gdt => {
            let mut c = crc16(!0, &sb.uuid);
            c = crc16(c, &g.to_le_bytes());
            c = crc16(c, &desc[..BG_CHECKSUM]);
            if desc.len() > BG_CHECKSUM + 2 {
                c = crc16(c, &desc[BG_CHECKSUM + 2..]);
            }
            Some(c)
        }
    }
}

/// Sets a superblock's checksum (`raw` is its 1024 bytes) when the disk has metadata checksums.
pub(crate) fn sb_set_csum(sb: &Super, raw: &mut [u8]) {
    if sb.meta_csum() {
        let c = crc32c(!0, &raw[..S_CHECKSUM]);
        p32(raw, S_CHECKSUM, c);
    }
}
