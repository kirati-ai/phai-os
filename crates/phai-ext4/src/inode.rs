//! Inodes (ext4 documentation, "Index Nodes"): the record kept as its bytes, so fields this crate does
//! not use (extended attributes in the extra space, project ids, versions) are carried unchanged.

use alloc::vec::Vec;

use crate::bytes::*;
use crate::crc::crc32c;
use crate::fs::Time;

pub(crate) const I_MODE: usize = 0x0;
pub(crate) const I_UID: usize = 0x2;
pub(crate) const I_SIZE_LO: usize = 0x4;
pub(crate) const I_ATIME: usize = 0x8;
pub(crate) const I_CTIME: usize = 0xC;
pub(crate) const I_MTIME: usize = 0x10;
pub(crate) const I_DTIME: usize = 0x14;
pub(crate) const I_GID: usize = 0x18;
pub(crate) const I_LINKS: usize = 0x1A;
pub(crate) const I_BLOCKS_LO: usize = 0x1C;
pub(crate) const I_FLAGS: usize = 0x20;
pub(crate) const I_BLOCK: usize = 0x28;
pub(crate) const I_GENERATION: usize = 0x64;
pub(crate) const I_FILE_ACL_LO: usize = 0x68;
pub(crate) const I_SIZE_HIGH: usize = 0x6C;
pub(crate) const I_BLOCKS_HI: usize = 0x74;
pub(crate) const I_FILE_ACL_HI: usize = 0x76;
pub(crate) const I_UID_HI: usize = 0x78;
pub(crate) const I_GID_HI: usize = 0x7A;
pub(crate) const I_CSUM_LO: usize = 0x7C;
pub(crate) const I_EXTRA_ISIZE: usize = 0x80;
pub(crate) const I_CSUM_HI: usize = 0x82;
pub(crate) const I_CTIME_EXTRA: usize = 0x84;
pub(crate) const I_MTIME_EXTRA: usize = 0x88;
pub(crate) const I_ATIME_EXTRA: usize = 0x8C;
pub(crate) const I_CRTIME: usize = 0x90;
pub(crate) const I_CRTIME_EXTRA: usize = 0x94;

pub(crate) const FL_INDEX: u32 = 0x1000;
pub(crate) const FL_HUGE_FILE: u32 = 0x4_0000;
pub(crate) const FL_EXTENTS: u32 = 0x8_0000;
pub(crate) const FL_EA_INODE: u32 = 0x20_0000;
pub(crate) const FL_INLINE_DATA: u32 = 0x1000_0000;

pub(crate) const S_IFMT: u16 = 0o170000;
pub(crate) const S_IFSOCK: u16 = 0o140000;
pub(crate) const S_IFLNK: u16 = 0o120000;
pub(crate) const S_IFREG: u16 = 0o100000;
pub(crate) const S_IFBLK: u16 = 0o060000;
pub(crate) const S_IFDIR: u16 = 0o040000;
pub(crate) const S_IFCHR: u16 = 0o020000;
pub(crate) const S_IFIFO: u16 = 0o010000;

/// An inode's bytes (the disk's inode size) and its number.
#[derive(Clone)]
pub(crate) struct Inode<B = Vec<u8>> {
    pub ino: u32,
    pub raw: B,
}

/// What is read of an inode, from a copy of its bytes or from those the cache holds ([`crate::Fs`]'s `live_view`).
impl<B: AsRef<[u8]>> Inode<B> {
    pub fn mode(&self) -> u16 {
        g16(self.raw.as_ref(), I_MODE)
    }
    pub fn fmt(&self) -> u16 {
        self.mode() & S_IFMT
    }
    pub fn is_dir(&self) -> bool {
        self.fmt() == S_IFDIR
    }
    pub fn is_reg(&self) -> bool {
        self.fmt() == S_IFREG
    }
    pub fn is_lnk(&self) -> bool {
        self.fmt() == S_IFLNK
    }
    pub fn uid(&self) -> u32 {
        g16(self.raw.as_ref(), I_UID) as u32 | (g16(self.raw.as_ref(), I_UID_HI) as u32) << 16
    }
    pub fn gid(&self) -> u32 {
        g16(self.raw.as_ref(), I_GID) as u32 | (g16(self.raw.as_ref(), I_GID_HI) as u32) << 16
    }
    pub fn size(&self) -> u64 {
        g32(self.raw.as_ref(), I_SIZE_LO) as u64 | (g32(self.raw.as_ref(), I_SIZE_HIGH) as u64) << 32
    }
    pub fn links(&self) -> u16 {
        g16(self.raw.as_ref(), I_LINKS)
    }
    pub fn flags(&self) -> u32 {
        g32(self.raw.as_ref(), I_FLAGS)
    }
    pub fn generation(&self) -> u32 {
        g32(self.raw.as_ref(), I_GENERATION)
    }
    pub fn file_acl(&self) -> u64 {
        g32(self.raw.as_ref(), I_FILE_ACL_LO) as u64 | (g16(self.raw.as_ref(), I_FILE_ACL_HI) as u64) << 32
    }
    /// i_blocks counted in 512-byte sectors (whatever unit the inode keeps them in).
    pub fn sectors(&self, bs: u32) -> u64 {
        let n = g32(self.raw.as_ref(), I_BLOCKS_LO) as u64 | (g16(self.raw.as_ref(), I_BLOCKS_HI) as u64) << 32;
        if self.flags() & FL_HUGE_FILE != 0 { n * (bs as u64 / 512) } else { n }
    }
    pub fn i_block(&self) -> &[u8] {
        &self.raw.as_ref()[I_BLOCK..I_BLOCK + 60]
    }
    fn extra(&self) -> usize {
        if self.raw.as_ref().len() > 128 { g16(self.raw.as_ref(), I_EXTRA_ISIZE) as usize } else { 0 }
    }
    /// Whether the extra field ending at `end` (an offset) is present.
    fn has(&self, end: usize) -> bool {
        self.raw.as_ref().len() > 128 && 128 + self.extra() >= end && end <= self.raw.as_ref().len()
    }
    fn time(&self, base: usize, extra: usize) -> Time {
        let lo = g32(self.raw.as_ref(), base) as i32 as i64;
        if self.has(extra + 4) {
            let e = g32(self.raw.as_ref(), extra);
            Time { sec: lo + (((e & 3) as i64) << 32), nsec: e >> 2 }
        } else {
            Time { sec: lo, nsec: 0 }
        }
    }
    pub fn atime(&self) -> Time {
        self.time(I_ATIME, I_ATIME_EXTRA)
    }
    pub fn mtime(&self) -> Time {
        self.time(I_MTIME, I_MTIME_EXTRA)
    }
    pub fn ctime(&self) -> Time {
        self.time(I_CTIME, I_CTIME_EXTRA)
    }
    pub fn crtime(&self) -> Time {
        if self.has(I_CRTIME + 4) { self.time(I_CRTIME, I_CRTIME_EXTRA) } else { Time::default() }
    }
    pub fn dtime(&self) -> u32 {
        g32(self.raw.as_ref(), I_DTIME)
    }
    /// The seed the checksums of this inode's blocks start from.
    pub fn csum_seed(&self, fs_seed: u32) -> u32 {
        let c = crc32c(fs_seed, &self.ino.to_le_bytes());
        crc32c(c, &self.generation().to_le_bytes())
    }

    fn csum_value(&self, fs_seed: u32) -> u32 {
        let mut c = self.csum_seed(fs_seed);
        let hi = self.has(I_CSUM_HI + 2);
        c = crc32c(c, &self.raw.as_ref()[..I_CSUM_LO]);
        c = crc32c(c, &[0, 0]);
        if self.raw.as_ref().len() <= 128 {
            return crc32c(c, &self.raw.as_ref()[I_CSUM_LO + 2..]);
        }
        c = crc32c(c, &self.raw.as_ref()[I_CSUM_LO + 2..I_CSUM_HI]);
        if hi {
            c = crc32c(c, &[0, 0]);
            crc32c(c, &self.raw.as_ref()[I_CSUM_HI + 2..])
        } else {
            crc32c(c, &self.raw.as_ref()[I_CSUM_HI..])
        }
    }

    pub fn csum_ok(&self, fs_seed: u32) -> bool {
        let c = self.csum_value(fs_seed);
        let lo = g16(self.raw.as_ref(), I_CSUM_LO) as u32;
        if self.has(I_CSUM_HI + 2) {
            lo | (g16(self.raw.as_ref(), I_CSUM_HI) as u32) << 16 == c
        } else {
            lo == c & 0xffff
        }
    }

    /// The device number of a character or block device.
    pub fn rdev(&self) -> (u32, u32) {
        let b = self.i_block();
        let old = g32(b, 0);
        if old != 0 {
            return ((old >> 8) & 0xff, old & 0xff);
        }
        let new = g32(b, 4);
        ((new & 0xfff00) >> 8, (new & 0xff) | ((new >> 12) & 0xfff00))
    }
}

impl Inode {
    pub fn set_uid(&mut self, v: u32) {
        p16(&mut self.raw, I_UID, v as u16);
        p16(&mut self.raw, I_UID_HI, (v >> 16) as u16);
    }
    pub fn set_gid(&mut self, v: u32) {
        p16(&mut self.raw, I_GID, v as u16);
        p16(&mut self.raw, I_GID_HI, (v >> 16) as u16);
    }
    pub fn set_size(&mut self, v: u64) {
        p32(&mut self.raw, I_SIZE_LO, v as u32);
        p32(&mut self.raw, I_SIZE_HIGH, (v >> 32) as u32);
    }
    pub fn set_links(&mut self, v: u16) {
        p16(&mut self.raw, I_LINKS, v)
    }
    pub fn set_flags(&mut self, v: u32) {
        p32(&mut self.raw, I_FLAGS, v)
    }
    pub fn set_file_acl(&mut self, v: u64) {
        p32(&mut self.raw, I_FILE_ACL_LO, v as u32);
        p16(&mut self.raw, I_FILE_ACL_HI, (v >> 32) as u16);
    }
    pub fn set_sectors(&mut self, sectors: u64, bs: u32) {
        let n = if self.flags() & FL_HUGE_FILE != 0 { sectors / (bs as u64 / 512) } else { sectors };
        p32(&mut self.raw, I_BLOCKS_LO, n as u32);
        p16(&mut self.raw, I_BLOCKS_HI, (n >> 32) as u16);
    }
    pub fn add_blocks(&mut self, blocks: u64, bs: u32) {
        let s = self.sectors(bs).saturating_add(blocks * (bs as u64 / 512));
        self.set_sectors(s, bs);
    }
    pub fn sub_blocks(&mut self, blocks: u64, bs: u32) {
        let s = self.sectors(bs).saturating_sub(blocks * (bs as u64 / 512));
        self.set_sectors(s, bs);
    }
    pub fn i_block_mut(&mut self) -> &mut [u8] {
        &mut self.raw[I_BLOCK..I_BLOCK + 60]
    }
    fn set_time(&mut self, base: usize, extra: usize, t: Time) {
        // Anyone may ask for any time for a file of theirs (utimensat(2)); it becomes the nearest the inode can hold, as in
        // Linux. A sum past an i64 would stop the kernel.
        let wide = self.has(extra + 4);
        let most = i32::MAX as i64 + if wide { 3 << 32 } else { 0 };
        let t = Time { sec: t.sec.clamp(i32::MIN as i64, most), nsec: t.nsec };
        let lo = t.sec as i32;
        p32(&mut self.raw, base, lo as u32);
        if wide {
            let epoch = ((t.sec - lo as i64) >> 32) as u32 & 3;
            p32(&mut self.raw, extra, epoch | (t.nsec.min(999_999_999) << 2));
        }
    }
    pub fn set_atime(&mut self, t: Time) {
        self.set_time(I_ATIME, I_ATIME_EXTRA, t)
    }
    pub fn set_mtime(&mut self, t: Time) {
        self.set_time(I_MTIME, I_MTIME_EXTRA, t)
    }
    pub fn set_ctime(&mut self, t: Time) {
        self.set_time(I_CTIME, I_CTIME_EXTRA, t)
    }
    pub fn set_crtime(&mut self, t: Time) {
        if self.has(I_CRTIME + 4) {
            self.set_time(I_CRTIME, I_CRTIME_EXTRA, t)
        }
    }
    pub fn set_dtime(&mut self, sec: u32) {
        p32(&mut self.raw, I_DTIME, sec)
    }

    pub fn set_csum(&mut self, fs_seed: u32) {
        let c = self.csum_value(fs_seed);
        p16(&mut self.raw, I_CSUM_LO, c as u16);
        if self.has(I_CSUM_HI + 2) {
            p16(&mut self.raw, I_CSUM_HI, (c >> 16) as u16);
        }
    }

    pub fn set_rdev(&mut self, major: u32, minor: u32) {
        let b = self.i_block_mut();
        b.fill(0);
        if major < 256 && minor < 256 {
            p32(b, 0, major << 8 | minor);
        } else {
            p32(b, 4, (minor & 0xff) | ((major & 0xfff) << 8) | ((minor & !0xff) << 12));
        }
    }
}
