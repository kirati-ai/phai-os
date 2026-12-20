//! ext4, built on `phai_ext4::mkfs` (4 KiB blocks, extents, journal in inode 8,
//! group descriptors checked by CRC-16 `uninit_bg`, 32-bit block numbers).

use crate::{now, random16, size, Device};
use std::io::{self, SeekFrom};

pub const BLOCK: u64 = 4096;
pub const BLOCKS_PER_GROUP: u64 = 32768;
pub const INODE_SIZE: u64 = 256;

/// CRC-16 (polynomial 0x8005, least significant bit first: 0xA001), for group descriptors under
/// uninit_bg ("Block Group Descriptors": bg_checksum), from `phai_crypto::crc`.
pub use phai_crypto::crc::crc16_update as crc16;

/// Groups with a copy of the super block (sparse_super): 0, 1, and powers of 3, 5 and 7.
pub fn has_super(g: u64) -> bool {
    phai_ext4::mkfs::has_super(g)
}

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

impl From<phai_ext4::mkfs::Layout> for Layout {
    fn from(l: phai_ext4::mkfs::Layout) -> Self {
        Layout {
            blocks: l.blocks,
            groups: l.groups,
            inodes_per_group: l.inodes_per_group,
            gdt_blocks: l.gdt_blocks,
            itable_blocks: l.itable_blocks,
            journal_blocks: l.journal_blocks,
            journal_start: l.journal_start,
            root_block: l.root_block,
            lost_found_block: l.lost_found_block,
        }
    }
}

fn mkfs_opts(o: &Options) -> phai_ext4::mkfs::MkfsOptions {
    phai_ext4::mkfs::MkfsOptions {
        block_size: BLOCK as u32,
        uuid: o.uuid,
        label: o.label.as_bytes().to_vec(),
        metadata_csum: false,
        bit64: false,
        inode_ratio: 16384,
        journal_blocks: None,
        time: now(),
        hash_seed: random16(),
        signed_hash: true,
        hash_version: 1,
        orphan_file: false,
        largedir: false,
    }
}

impl Layout {
    pub fn plan(bytes: u64) -> io::Result<Layout> {
        if bytes < 16 << 20 {
            return Err(io::Error::other("too small for ext4 (at least 16 MiB)"));
        }
        let o = phai_ext4::mkfs::MkfsOptions {
            block_size: BLOCK as u32,
            metadata_csum: false,
            bit64: false,
            ..Default::default()
        };
        phai_ext4::mkfs::Layout::plan(bytes, &o)
            .map(Layout::from)
            .map_err(|e| io::Error::other(format!("{e:?}")))
    }

    pub fn group_start(&self, g: u64) -> u64 {
        g * BLOCKS_PER_GROUP
    }

    pub fn group_blocks(&self, g: u64) -> u64 {
        (self.blocks - self.group_start(g)).min(BLOCKS_PER_GROUP)
    }

    /// (block bitmap, inode bitmap, inode table) for group `g`.
    pub fn group_meta(&self, g: u64) -> (u64, u64, u64) {
        let start = self.group_start(g);
        let head = if has_super(g) { 1 + self.gdt_blocks } else { 0 };
        let bb = start + head;
        (bb, bb + 1, bb + 2)
    }
}

struct Ext4Dev<'a> {
    inner: &'a mut dyn Device,
    size: u64,
    last_err: Option<io::Error>,
}

impl Ext4Dev<'_> {
    fn map_err(&mut self, e: io::Error) -> phai_ext4::IoError {
        self.last_err = Some(e);
        phai_ext4::IoError
    }
}

impl phai_ext4::BlockDevice for Ext4Dev<'_> {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<(), phai_ext4::IoError> {
        self.inner.seek(SeekFrom::Start(off)).map_err(|e| self.map_err(e))?;
        self.inner.read_exact(buf).map_err(|e| self.map_err(e))
    }
    fn write_at(&mut self, off: u64, data: &[u8]) -> Result<(), phai_ext4::IoError> {
        self.inner.seek(SeekFrom::Start(off)).map_err(|e| self.map_err(e))?;
        self.inner.write_all(data).map_err(|e| self.map_err(e))
    }
    fn flush(&mut self) -> Result<(), phai_ext4::IoError> {
        self.inner.flush().map_err(|e| self.map_err(e))
    }
}

/// Makes an ext4 file system on the whole of `d` using `phai_ext4::mkfs`.
pub fn make(d: &mut dyn Device, o: &Options) -> io::Result<Layout> {
    let bytes = size(d)?;
    if bytes < 16 << 20 {
        return Err(io::Error::other("too small for ext4 (at least 16 MiB)"));
    }
    let mut dev = Ext4Dev { inner: d, size: bytes, last_err: None };
    let opts = mkfs_opts(o);
    match phai_ext4::mkfs::make(&mut dev, &opts) {
        Ok(l) => Ok(Layout::from(l)),
        Err(e) => Err(dev.last_err.take().unwrap_or_else(|| io::Error::other(format!("{e:?}")))),
    }
}
