//! The FUSE wire format (the kernel's `include/uapi/linux/fuse.h`, protocol 7, and
//! Documentation/filesystems/fuse.rst): what the kernel writes to /dev/fuse and what is written
//! back. Every number is in the machine's own byte order; Phai runs on little-endian machines
//! only (x86_64, aarch64), so it is little-endian here.
//!
//! A request: [`InHeader`] (40 bytes), then the operation's own struct, then names (each ended by
//! a NUL) or data. An answer: [`OUT_HEADER`] (16 bytes: length, minus the errno or 0, the
//! request's `unique`), then the answer's struct. FORGET, BATCH_FORGET and INTERRUPT are never
//! answered.
//!
//! What if: a message shorter than its header or than its length says, a struct cut short, a
//! name with no NUL (refused: [`Body`] never reads past the end); extensions after the body
//! (`total_extlen`, only sent when asked for: cut off before reading).

pub const LOOKUP: u32 = 1;
pub const FORGET: u32 = 2;
pub const GETATTR: u32 = 3;
pub const SETATTR: u32 = 4;
pub const READLINK: u32 = 5;
pub const SYMLINK: u32 = 6;
pub const MKNOD: u32 = 8;
pub const MKDIR: u32 = 9;
pub const UNLINK: u32 = 10;
pub const RMDIR: u32 = 11;
pub const RENAME: u32 = 12;
pub const LINK: u32 = 13;
pub const OPEN: u32 = 14;
pub const READ: u32 = 15;
pub const WRITE: u32 = 16;
pub const STATFS: u32 = 17;
pub const RELEASE: u32 = 18;
pub const FSYNC: u32 = 20;
pub const SETXATTR: u32 = 21;
pub const GETXATTR: u32 = 22;
pub const LISTXATTR: u32 = 23;
pub const REMOVEXATTR: u32 = 24;
pub const FLUSH: u32 = 25;
pub const INIT: u32 = 26;
pub const OPENDIR: u32 = 27;
pub const READDIR: u32 = 28;
pub const RELEASEDIR: u32 = 29;
pub const FSYNCDIR: u32 = 30;
pub const ACCESS: u32 = 34;
pub const CREATE: u32 = 35;
pub const INTERRUPT: u32 = 36;
pub const DESTROY: u32 = 38;
pub const NOTIFY_REPLY: u32 = 41;
pub const BATCH_FORGET: u32 = 42;
pub const RENAME2: u32 = 45;

/// The protocol spoken: 7.31 (the structs below are their full size from 7.23 on).
pub const MAJOR: u32 = 7;
pub const MINOR: u32 = 31;

/// INIT's flags taken when the kernel offers them: writes larger than a page.
pub const BIG_WRITES: u32 = 1 << 5;

/// SETATTR's `valid` bits.
pub const FATTR_MODE: u32 = 1;
pub const FATTR_UID: u32 = 2;
pub const FATTR_GID: u32 = 4;
pub const FATTR_SIZE: u32 = 8;
pub const FATTR_MTIME: u32 = 32;
pub const FATTR_MTIME_NOW: u32 = 256;

pub const IN_HEADER: usize = 40;
pub const OUT_HEADER: usize = 16;
/// fuse_attr
pub const ATTR_SIZE: usize = 88;
/// fuse_entry_out
pub const ENTRY_OUT: usize = 40 + ATTR_SIZE;
/// fuse_attr_out
pub const ATTR_OUT: usize = 16 + ATTR_SIZE;
/// fuse_init_out (7.23 on)
pub const INIT_OUT: usize = 64;
/// fuse_kstatfs inside fuse_statfs_out
pub const STATFS_OUT: usize = 80;

/// S_IFDIR, S_IFREG; DT_DIR, DT_REG.
pub const S_IFDIR: u32 = 0o040000;
pub const S_IFREG: u32 = 0o100000;
pub const DT_DIR: u32 = 4;
pub const DT_REG: u32 = 8;

/// fuse_in_header
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InHeader {
    pub len: u32,
    pub opcode: u32,
    pub unique: u64,
    pub nodeid: u64,
    pub uid: u32,
    pub gid: u32,
    pub pid: u32,
    /// Extensions after the body, in 8-byte units.
    pub total_extlen: u16,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// The header and the body of one message from the kernel; None when it is shorter than it says.
pub fn split(m: &[u8]) -> Option<(InHeader, &[u8])> {
    if m.len() < IN_HEADER {
        return None;
    }
    let h = InHeader { len: u32_at(m, 0), opcode: u32_at(m, 4), unique: u64_at(m, 8), nodeid: u64_at(m, 16), uid: u32_at(m, 24), gid: u32_at(m, 28), pid: u32_at(m, 32), total_extlen: u16_at(m, 36) };
    let len = h.len as usize;
    if len < IN_HEADER || len > m.len() {
        return None;
    }
    let end = len.checked_sub(h.total_extlen as usize * 8).filter(|&e| e >= IN_HEADER)?;
    Some((h, &m[IN_HEADER..end]))
}

/// Reads a request's body, never past its end.
pub struct Body<'a>(pub &'a [u8]);

impl<'a> Body<'a> {
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    pub fn u32(&mut self) -> Option<u32> {
        self.bytes(4).map(|b| u32_at(b, 0))
    }
    pub fn u64(&mut self) -> Option<u64> {
        self.bytes(8).map(|b| u64_at(b, 0))
    }
    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.bytes(n).map(|_| ())
    }
    /// A name ended by a NUL.
    pub fn name(&mut self) -> Option<&'a [u8]> {
        let n = self.0.iter().position(|&b| b == 0)?;
        let s = &self.0[..n];
        self.0 = &self.0[n + 1..];
        Some(s)
    }
    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }
}

/// An answer: the header with `error` (0, or minus an errno) and the body.
pub fn answer(unique: u64, error: i32, body: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(OUT_HEADER + body.len());
    o.extend_from_slice(&((OUT_HEADER + body.len()) as u32).to_le_bytes());
    o.extend_from_slice(&(-error.saturating_abs()).to_le_bytes());
    o.extend_from_slice(&unique.to_le_bytes());
    o.extend_from_slice(body);
    o
}

/// What fuse_attr says of a file or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileAttr {
    pub ino: u64,
    pub size: u64,
    /// Seconds since 1970.
    pub mtime: i64,
    /// The type and permission bits (S_IFDIR | 0o755).
    pub mode: u32,
    pub nlink: u32,
    pub uid: u32,
    pub gid: u32,
}

/// fuse_attr (88 bytes).
pub fn put_attr(o: &mut Vec<u8>, a: &FileAttr) {
    let t = a.mtime as u64;
    for v in [a.ino, a.size, a.size.div_ceil(512), t, t, t] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    // atimensec, mtimensec, ctimensec, mode, nlink, uid, gid, rdev, blksize, flags
    for v in [0, 0, 0, a.mode, a.nlink, a.uid, a.gid, 0, 4096, 0u32] {
        o.extend_from_slice(&v.to_le_bytes());
    }
}

/// fuse_entry_out (128 bytes): the node, kept `valid` seconds by the kernel.
pub fn entry_out(nodeid: u64, a: &FileAttr, valid: u64) -> Vec<u8> {
    let mut o = Vec::with_capacity(ENTRY_OUT);
    for v in [nodeid, 0, valid, valid] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    o.extend_from_slice(&[0; 8]);
    put_attr(&mut o, a);
    o
}

/// fuse_attr_out (104 bytes).
pub fn attr_out(a: &FileAttr, valid: u64) -> Vec<u8> {
    let mut o = Vec::with_capacity(ATTR_OUT);
    o.extend_from_slice(&valid.to_le_bytes());
    o.extend_from_slice(&[0; 8]);
    put_attr(&mut o, a);
    o
}

/// fuse_open_out (16 bytes): handle 0, no flags (the page cache is dropped at each open, so what
/// another machine wrote is read).
pub fn open_out() -> Vec<u8> {
    vec![0; 16]
}

/// fuse_write_out (8 bytes).
pub fn write_out(n: u32) -> Vec<u8> {
    let mut o = n.to_le_bytes().to_vec();
    o.extend_from_slice(&[0; 4]);
    o
}

/// fuse_statfs_out (80 bytes).
pub fn statfs_out(block: u32, blocks: u64, free: u64) -> Vec<u8> {
    let mut o = Vec::with_capacity(STATFS_OUT);
    // blocks, bfree, bavail, files, ffree
    for v in [blocks, free, free, 0, 0] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    // bsize, namelen, frsize, padding, spare[6]
    for v in [block, 255, block, 0, 0, 0, 0, 0, 0, 0] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    o
}

/// fuse_init_out (64 bytes).
pub fn init_out(minor: u32, max_readahead: u32, flags: u32, max_write: u32) -> Vec<u8> {
    let mut o = Vec::with_capacity(INIT_OUT);
    for v in [MAJOR, minor, max_readahead, flags] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    // max_background, congestion_threshold
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(&12u16.to_le_bytes());
    o.extend_from_slice(&max_write.to_le_bytes());
    // time_gran: whole seconds
    o.extend_from_slice(&1_000_000_000u32.to_le_bytes());
    // max_pages, map_alignment, flags2, max_stack_depth, unused[6]
    o.extend_from_slice(&[0; 4]);
    o.extend_from_slice(&[0; 8]);
    o.extend_from_slice(&[0; 24]);
    o
}

/// A fuse_dirent in `o` if it fits in `room` more bytes: its length padded to 8, or None.
pub fn put_dirent(o: &mut Vec<u8>, room: usize, ino: u64, next: u64, kind: u32, name: &[u8]) -> Option<usize> {
    let len = (24 + name.len()).next_multiple_of(8);
    if len > room {
        return None;
    }
    o.extend_from_slice(&ino.to_le_bytes());
    o.extend_from_slice(&next.to_le_bytes());
    o.extend_from_slice(&(name.len() as u32).to_le_bytes());
    o.extend_from_slice(&kind.to_le_bytes());
    o.extend_from_slice(name);
    o.resize(o.len() + len - 24 - name.len(), 0);
    Some(len)
}
