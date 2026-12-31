//! Phai's FUSE (docs/link.md, "โฟลเดอร์ที่แชร์ผ่าน phai-link", ฉ2): a file system in user space,
//! spoken with the kernel through /dev/fuse from the protocol's specification (`proto`), with no
//! libfuse. What is served is given by paths ([`PathFs`]: "" is the mount's top, "a/b" below
//! it), as phai-link's shared folders are; [`Server`] turns the kernel's nodes into those paths and
//! back, one request at a time. `dev` opens /dev/fuse, mounts and serves (Linux only).
//!
//! What if:
//! - the kernel asks before INIT, or speaks another major version: EIO, or INIT answered with 7
//!   so the kernel asks again (its rule); an older major: EPROTO;
//! - a node the kernel no longer has, or never had: ENOENT, never a guess;
//! - a name that is not UTF-8 (phai-link's paths are): ENOENT to look up, EINVAL to make; a name
//!   over 255 bytes or a path over 4096: ENAMETOOLONG;
//! - a file renamed or removed while the kernel holds it: its node follows the rename (and every
//!   node below it); a removed one answers ENOENT, and a new file of that name gets a new node;
//! - a read or write larger than the far side takes at once: in pieces of [`Server::chunk`];
//! - thousands of nodes: they live until the kernel forgets them (FORGET counts), in maps, never
//!   a list searched for each request (a rename walks them once);
//! - RENAME2's flags (exchange, no-replace): EINVAL (not offered by the far side);
//! - an operation not written here: ENOSYS, which the kernel remembers for xattrs and access.

pub mod proto;
#[cfg(target_os = "linux")]
pub mod dev;

use proto::{Body, FileAttr};
use std::collections::HashMap;

pub const ENOENT: i32 = 2;
pub const EIO: i32 = 5;
pub const EPERM: i32 = 1;
pub const EINVAL: i32 = 22;
pub const ENOSYS: i32 = 38;
pub const ENAMETOOLONG: i32 = 36;
pub const EPROTO: i32 = 71;

/// What a file or folder is, as the far side says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attr {
    pub dir: bool,
    pub size: u64,
    /// Seconds since 1970.
    pub mtime: i64,
    /// Permission bits (0o7777).
    pub mode: u16,
}

/// The size of a file system, in blocks of `block` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub block: u32,
    pub blocks: u64,
    pub free: u64,
}

/// A file system by paths: "" is the top, "a/b" a path below it. Errors are Linux errnos.
pub trait PathFs {
    fn stat(&mut self, path: &str) -> Result<Attr, i32>;
    /// Entries from the `from`th (in a stable order), and whether more follow.
    fn list(&mut self, path: &str, from: u32) -> Result<(Vec<(String, Attr)>, bool), i32>;
    fn read(&mut self, path: &str, at: u64, len: u32) -> Result<Vec<u8>, i32>;
    fn write(&mut self, path: &str, at: u64, data: &[u8]) -> Result<u32, i32>;
    /// A new empty file (EEXIST if there is one).
    fn create(&mut self, path: &str, mode: u16) -> Result<(), i32>;
    fn mkdir(&mut self, path: &str, mode: u16) -> Result<(), i32>;
    fn unlink(&mut self, path: &str) -> Result<(), i32>;
    fn rmdir(&mut self, path: &str) -> Result<(), i32>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), i32>;
    fn truncate(&mut self, path: &str, size: u64) -> Result<(), i32>;
    fn touch(&mut self, path: &str, mtime: i64) -> Result<(), i32>;
    /// All that was written is where it stays when it answers Ok (fsync(2), syncfs(2), umount(2)).
    fn sync(&mut self) -> Result<(), i32> {
        Ok(())
    }
    /// How much there is and how much is free, where the far side can tell.
    fn room(&mut self) -> Option<Room> {
        None
    }
}

/// The kernel's nodes and the paths they stand for. Node 1 is the top and is never forgotten.
#[derive(Debug)]
pub struct Nodes {
    /// node -> (path, lookups); a removed one's path is None
    by_id: HashMap<u64, (Option<String>, u64)>,
    by_path: HashMap<String, u64>,
    next: u64,
}

impl Default for Nodes {
    fn default() -> Self {
        let mut by_id = HashMap::new();
        by_id.insert(1, (Some(String::new()), 1));
        let mut by_path = HashMap::new();
        by_path.insert(String::new(), 1);
        Nodes { by_id, by_path, next: 2 }
    }
}

impl Nodes {
    pub fn path(&self, id: u64) -> Option<&str> {
        self.by_id.get(&id).and_then(|(p, _)| p.as_deref())
    }

    /// The node for `path`, its lookups counted one more (the kernel holds it once more).
    pub fn found(&mut self, path: &str) -> u64 {
        if let Some(&id) = self.by_path.get(path) {
            if let Some(n) = self.by_id.get_mut(&id) {
                n.1 += 1;
            }
            return id;
        }
        let id = self.next;
        self.next += 1;
        self.by_id.insert(id, (Some(path.to_string()), 1));
        self.by_path.insert(path.to_string(), id);
        id
    }

    /// The kernel let go of `n` lookups of `id`.
    pub fn forget(&mut self, id: u64, n: u64) {
        if id == 1 {
            return;
        }
        let gone = match self.by_id.get_mut(&id) {
            Some(e) => {
                e.1 = e.1.saturating_sub(n);
                e.1 == 0
            }
            None => false,
        };
        if gone {
            if let Some((Some(p), _)) = self.by_id.remove(&id) {
                if self.by_path.get(&p) == Some(&id) {
                    self.by_path.remove(&p);
                }
            }
        }
    }

    /// `path` was removed: its node (if held) answers ENOENT from now on.
    pub fn removed(&mut self, path: &str) {
        if let Some(id) = self.by_path.remove(path) {
            if let Some(e) = self.by_id.get_mut(&id) {
                e.0 = None;
            }
        }
    }

    /// `from` is now `to`, with everything below it; whatever `to` was is gone.
    pub fn renamed(&mut self, from: &str, to: &str) {
        self.removed(to);
        let below = format!("{from}/");
        let moved: Vec<(String, u64)> = self.by_path.iter().filter(|(p, _)| *p == from || p.starts_with(&below)).map(|(p, &id)| (p.clone(), id)).collect();
        for (p, id) in moved {
            let new = format!("{to}{}", &p[from.len()..]);
            self.by_path.remove(&p);
            self.by_path.insert(new.clone(), id);
            if let Some(e) = self.by_id.get_mut(&id) {
                e.0 = Some(new);
            }
        }
    }

    /// How many nodes are held (the top included).
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// `name` under `parent`, or the errno that refuses it.
fn join(parent: &str, name: &[u8], making: bool) -> Result<String, i32> {
    if name.len() > 255 {
        return Err(ENAMETOOLONG);
    }
    let name = std::str::from_utf8(name).map_err(|_| if making { EINVAL } else { ENOENT })?;
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return Err(EINVAL);
    }
    let p = if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") };
    if p.len() > 4096 {
        return Err(ENAMETOOLONG);
    }
    Ok(p)
}

/// A number for a directory entry the kernel has not looked up (FNV-1a of its path).
fn ino_of(path: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h.max(2)
}

/// Serves a [`PathFs`] to the kernel: one message in, its answer out.
pub struct Server<F: PathFs> {
    pub fs: F,
    pub nodes: Nodes,
    /// Whose the files look (the mount's person).
    pub uid: u32,
    pub gid: u32,
    /// The most one read or write of the far side carries.
    pub chunk: u32,
    /// How long the kernel keeps what it was told, in seconds.
    pub valid: u64,
    /// The kernel said INIT.
    pub ready: bool,
    /// The kernel said DESTROY: serving ends.
    pub ended: bool,
}

impl<F: PathFs> Server<F> {
    pub fn new(fs: F, uid: u32, gid: u32, chunk: u32) -> Server<F> {
        Server { fs, nodes: Nodes::default(), uid, gid, chunk: chunk.max(4096), valid: 1, ready: false, ended: false }
    }

    fn file_attr(&self, id: u64, a: &Attr) -> FileAttr {
        let kind = if a.dir { proto::S_IFDIR } else { proto::S_IFREG };
        FileAttr { ino: id, size: if a.dir { 0 } else { a.size }, mtime: a.mtime, mode: kind | u32::from(a.mode & 0o7777), nlink: if a.dir { 2 } else { 1 }, uid: self.uid, gid: self.gid }
    }

    /// The node's path, or ENOENT.
    fn path(&self, id: u64) -> Result<String, i32> {
        self.nodes.path(id).map(str::to_string).ok_or(ENOENT)
    }

    /// The kernel's message `m` and its answer (None: no answer is given).
    pub fn handle(&mut self, m: &[u8]) -> Option<Vec<u8>> {
        let Some((h, body)) = proto::split(m) else {
            // nothing to answer to: the kernel never sends this
            return None;
        };
        if matches!(h.opcode, proto::FORGET | proto::BATCH_FORGET | proto::INTERRUPT | proto::NOTIFY_REPLY) {
            self.forget(h.opcode, h.nodeid, body);
            return None;
        }
        let r = if h.opcode == proto::INIT {
            self.init(body)
        } else if !self.ready {
            Err(EIO)
        } else {
            self.op(h.opcode, h.nodeid, body)
        };
        Some(match r {
            Ok(b) => proto::answer(h.unique, 0, &b),
            Err(e) => proto::answer(h.unique, e, &[]),
        })
    }

    fn forget(&mut self, opcode: u32, nodeid: u64, body: &[u8]) {
        let mut b = Body(body);
        match opcode {
            proto::FORGET => {
                if let Some(n) = b.u64() {
                    self.nodes.forget(nodeid, n);
                }
            }
            proto::BATCH_FORGET => {
                let Some(count) = b.u32() else { return };
                let _ = b.u32();
                for _ in 0..count {
                    let (Some(id), Some(n)) = (b.u64(), b.u64()) else { return };
                    self.nodes.forget(id, n);
                }
            }
            _ => {}
        }
    }

    fn init(&mut self, body: &[u8]) -> Result<Vec<u8>, i32> {
        let mut b = Body(body);
        let (major, minor, readahead, flags) = (b.u32().ok_or(EIO)?, b.u32().ok_or(EIO)?, b.u32().ok_or(EIO)?, b.u32().ok_or(EIO)?);
        if major < proto::MAJOR {
            return Err(EPROTO);
        }
        // a newer major: answered with ours, and the kernel asks again with it
        if major == proto::MAJOR {
            self.ready = true;
        }
        Ok(proto::init_out(minor.min(proto::MINOR), readahead, flags & proto::BIG_WRITES, self.chunk))
    }

    /// The node for `path`, looked up once more, and its entry.
    fn entry(&mut self, path: &str) -> Result<Vec<u8>, i32> {
        let a = self.fs.stat(path)?;
        let id = self.nodes.found(path);
        Ok(proto::entry_out(id, &self.file_attr(id, &a), self.valid))
    }

    fn op(&mut self, opcode: u32, nodeid: u64, body: &[u8]) -> Result<Vec<u8>, i32> {
        let mut b = Body(body);
        match opcode {
            proto::LOOKUP => {
                let p = join(&self.path(nodeid)?, b.name().ok_or(EINVAL)?, false)?;
                self.entry(&p)
            }
            proto::GETATTR => {
                let p = self.path(nodeid)?;
                let a = self.fs.stat(&p)?;
                Ok(proto::attr_out(&self.file_attr(nodeid, &a), self.valid))
            }
            proto::SETATTR => {
                let p = self.path(nodeid)?;
                let valid = b.u32().ok_or(EINVAL)?;
                b.skip(4 + 8).ok_or(EINVAL)?;
                let size = b.u64().ok_or(EINVAL)?;
                b.skip(8 + 8).ok_or(EINVAL)?;
                let mtime = b.u64().ok_or(EINVAL)? as i64;
                b.skip(8 + 4 + 4 + 4 + 4 + 4).ok_or(EINVAL)?;
                let (uid, gid) = (b.u32().ok_or(EINVAL)?, b.u32().ok_or(EINVAL)?);
                // the owner is the directory's to say: never another one here
                if (valid & proto::FATTR_UID != 0 && uid != self.uid) || (valid & proto::FATTR_GID != 0 && gid != self.gid) {
                    return Err(EPERM);
                }
                if valid & proto::FATTR_SIZE != 0 {
                    self.fs.truncate(&p, size)?;
                }
                if valid & proto::FATTR_MTIME_NOW != 0 {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                    self.fs.touch(&p, now)?;
                } else if valid & proto::FATTR_MTIME != 0 {
                    self.fs.touch(&p, mtime)?;
                }
                // FATTR_MODE: the rights are the directory's (its ACLs); a program's chmod is let be
                let a = self.fs.stat(&p)?;
                Ok(proto::attr_out(&self.file_attr(nodeid, &a), self.valid))
            }
            proto::OPEN | proto::OPENDIR => {
                self.path(nodeid)?;
                Ok(proto::open_out())
            }
            proto::READ => {
                let p = self.path(nodeid)?;
                b.skip(8).ok_or(EINVAL)?;
                let (mut at, size) = (b.u64().ok_or(EINVAL)?, b.u32().ok_or(EINVAL)?);
                let mut out = Vec::with_capacity(size as usize);
                while (out.len() as u32) < size {
                    let want = (size - out.len() as u32).min(self.chunk);
                    let got = self.fs.read(&p, at, want)?;
                    let n = got.len().min(want as usize);
                    out.extend_from_slice(&got[..n]);
                    at += n as u64;
                    if (n as u32) < want {
                        break;
                    }
                }
                Ok(out)
            }
            proto::WRITE => {
                let p = self.path(nodeid)?;
                b.skip(8).ok_or(EINVAL)?;
                let (at, size) = (b.u64().ok_or(EINVAL)?, b.u32().ok_or(EINVAL)?);
                b.skip(4 + 8 + 4 + 4).ok_or(EINVAL)?;
                let data = b.rest();
                let data = &data[..data.len().min(size as usize)];
                let mut done = 0usize;
                while done < data.len() {
                    let end = (done + self.chunk as usize).min(data.len());
                    let n = self.fs.write(&p, at + done as u64, &data[done..end])? as usize;
                    if n == 0 {
                        break;
                    }
                    done += n.min(end - done);
                }
                Ok(proto::write_out(done as u32))
            }
            proto::CREATE | proto::MKNOD => {
                let parent = self.path(nodeid)?;
                let (mode, open) = if opcode == proto::CREATE {
                    let (_flags, mode) = (b.u32().ok_or(EINVAL)?, b.u32().ok_or(EINVAL)?);
                    b.skip(8).ok_or(EINVAL)?;
                    (mode, true)
                } else {
                    let mode = b.u32().ok_or(EINVAL)?;
                    b.skip(12).ok_or(EINVAL)?;
                    (mode, false)
                };
                // only plain files: no devices, pipes or sockets on a shared folder
                if mode & 0o170000 != proto::S_IFREG && mode & 0o170000 != 0 {
                    return Err(EPERM);
                }
                let p = join(&parent, b.name().ok_or(EINVAL)?, true)?;
                self.fs.create(&p, (mode & 0o7777) as u16)?;
                let mut out = self.entry(&p)?;
                if open {
                    out.extend_from_slice(&proto::open_out());
                }
                Ok(out)
            }
            proto::MKDIR => {
                let parent = self.path(nodeid)?;
                let mode = b.u32().ok_or(EINVAL)?;
                b.skip(4).ok_or(EINVAL)?;
                let p = join(&parent, b.name().ok_or(EINVAL)?, true)?;
                self.fs.mkdir(&p, (mode & 0o7777) as u16)?;
                self.entry(&p)
            }
            proto::UNLINK | proto::RMDIR => {
                let p = join(&self.path(nodeid)?, b.name().ok_or(EINVAL)?, false)?;
                if opcode == proto::UNLINK {
                    self.fs.unlink(&p)?;
                } else {
                    self.fs.rmdir(&p)?;
                }
                self.nodes.removed(&p);
                Ok(vec![])
            }
            proto::RENAME | proto::RENAME2 => {
                let newdir = b.u64().ok_or(EINVAL)?;
                if opcode == proto::RENAME2 {
                    let flags = b.u32().ok_or(EINVAL)?;
                    b.skip(4).ok_or(EINVAL)?;
                    if flags != 0 {
                        return Err(EINVAL);
                    }
                }
                let from = join(&self.path(nodeid)?, b.name().ok_or(EINVAL)?, false)?;
                let to = join(&self.path(newdir)?, b.name().ok_or(EINVAL)?, true)?;
                self.fs.rename(&from, &to)?;
                self.nodes.renamed(&from, &to);
                Ok(vec![])
            }
            proto::READDIR => {
                let p = self.path(nodeid)?;
                b.skip(8).ok_or(EINVAL)?;
                let (offset, size) = (b.u64().ok_or(EINVAL)?, b.u32().ok_or(EINVAL)? as usize);
                self.readdir(nodeid, &p, offset, size)
            }
            proto::STATFS => {
                let r = self.fs.room().unwrap_or(Room { block: 4096, blocks: 1 << 28, free: 1 << 27 });
                Ok(proto::statfs_out(r.block, r.blocks, r.free))
            }
            proto::FSYNC | proto::FSYNCDIR => self.fs.sync().map(|()| vec![]),
            proto::RELEASE | proto::RELEASEDIR | proto::FLUSH => Ok(vec![]),
            proto::DESTROY => {
                self.ended = true;
                Ok(vec![])
            }
            // links, xattrs, locks, access (the far side checks): not here
            proto::READLINK => Err(EINVAL),
            proto::SYMLINK | proto::LINK => Err(EPERM),
            _ => Err(ENOSYS),
        }
    }

    /// Entries from the `offset`th ("." 0, ".." 1, the folder's from 2), as many as fit `size`.
    fn readdir(&mut self, nodeid: u64, path: &str, offset: u64, size: usize) -> Result<Vec<u8>, i32> {
        let mut out = Vec::new();
        let mut at = offset;
        for (i, name) in [(0u64, "."), (1, "..")] {
            if at == i {
                let ino = if i == 0 { nodeid } else { 1 };
                let room = size - out.len();
                match proto::put_dirent(&mut out, room, ino, i + 1, proto::DT_DIR, name.as_bytes()) {
                    Some(_) => at += 1,
                    None => return Ok(out),
                }
            }
        }
        loop {
            let from = u32::try_from(at - 2).map_err(|_| EINVAL)?;
            let (entries, more) = self.fs.list(path, from)?;
            if entries.is_empty() {
                return Ok(out);
            }
            for (name, a) in &entries {
                let full = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
                let kind = if a.dir { proto::DT_DIR } else { proto::DT_REG };
                let room = size - out.len();
                match proto::put_dirent(&mut out, room, ino_of(&full), at + 1, kind, name.as_bytes()) {
                    Some(_) => at += 1,
                    None => return Ok(out),
                }
            }
            if !more {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests;
