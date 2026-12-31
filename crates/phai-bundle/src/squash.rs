//! SquashFS 4.0, read without mounting it: what an AppImage carries its files in. Written from "Squashfs Binary Format" (Z. Dremann, D. Oberhollenzer), whose
//! chapters are named here. Packed by zlib, xz or zstd; LZ4, LZO and LZMA 1 are told of by name and not read.
//!
//! What if the image is hostile: every place it names is checked against its own length, every size against a limit before memory is taken for it, a block unpacks to no
//! more than a block, folders within themselves end at `Limits::depth`, and all that is laid down counts in the box's own limits.

use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::rc::Rc;

use crate::place::Place;
use crate::xz::{XzReader, DICTIONARY};
use crate::BundleError;
use phai_tar::Kind;

/// Bytes of a metadata block (2.2).
const META: usize = 8192;
/// Metadata blocks kept unpacked: 16 MiB of them.
const KEPT: usize = 2048;
/// The most of fragments' blocks, and of names in one folder.
const PIECES: u32 = 1 << 20;
const NAMES: usize = 200_000;
const NONE: u32 = u32::MAX;

fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn n(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |n, x| n << 8 | u64::from(*x))
}

/// Where in the metadata: the block's place in the file, and the byte in it once unpacked.
#[derive(Debug, Clone, Copy)]
struct At(u64, usize);

pub struct Squash<R> {
    from: R,
    /// Where the image begins in the file, and its length.
    at: u64,
    size: u64,
    block: u32,
    how: u16,
    inodes: u64,
    folders: u64,
    root: u64,
    pub made: u32,
    pieces: Vec<(u64, u32)>,
    /// Metadata blocks already unpacked, and where the next of each is.
    meta: HashMap<u64, (Rc<[u8]>, u64)>,
    /// The fragments' block looked at last: small files lie side by side in it.
    piece: Option<(u32, Rc<[u8]>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Folder { block: u32, offset: u16, size: u32 },
    File { start: u64, size: u64, tail: Option<(u32, u32)>, blocks: Vec<u32> },
    Link(String),
    /// A device, a pipe or a socket, by the format's number.
    Other(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inode {
    pub mode: u16,
    pub number: u32,
    pub links: u32,
    pub node: Node,
}

impl<R: Read + Seek> Squash<R> {
    /// The image that begins at byte `at` of the file (3, "The Superblock").
    pub fn open(mut from: R, at: u64) -> io::Result<Squash<R>> {
        let whole = from.seek(SeekFrom::End(0))?.saturating_sub(at);
        from.seek(SeekFrom::Start(at))?;
        let mut b = [0; 96];
        from.read_exact(&mut b)?;
        if &b[..4] != b"hsqs" || n(&b[28..30]) != 4 || n(&b[30..32]) != 0 {
            return Err(bad("squashfs: not version 4.0"));
        }
        let (block, log, how, size) = (n(&b[12..16]) as u32, n(&b[22..24]), n(&b[20..22]) as u16, n(&b[40..48]));
        if !(12..=20).contains(&log) || block != 1 << log {
            return Err(bad("squashfs: a size of blocks that cannot be"));
        }
        if size > whole {
            return Err(bad("squashfs: cut short"));
        }
        match how {
            1 | 4 | 6 => {}
            2 => return Err(bad("squashfs: packed by LZMA 1, which is not read")),
            3 => return Err(bad("squashfs: packed by LZO, which is not read")),
            5 => return Err(bad("squashfs: packed by LZ4, which is not read")),
            _ => return Err(bad("squashfs: packed in a way not known")),
        }
        let mut s = Squash { from, at, size, block, how, inodes: n(&b[64..72]), folders: n(&b[72..80]), root: n(&b[32..40]), made: n(&b[8..12]) as u32, pieces: vec![], meta: HashMap::new(), piece: None };
        let count = n(&b[16..20]) as u32;
        if count > PIECES {
            return Err(bad("squashfs: more fragments than allowed"));
        }
        // 7, "Fragment Table": 512 of them in each metadata block, whose places are a plain list (2.3)
        let places = s.bytes(n(&b[80..88]), if count == 0 { 0 } else { count.div_ceil(512) as usize * 8 })?;
        for (i, p) in places.chunks_exact(8).enumerate() {
            let left = (count as usize - i * 512).min(512);
            let t = s.take(&mut At(n(p), 0), left * 16)?;
            s.pieces.extend(t.chunks_exact(16).map(|e| (n(&e[..8]), n(&e[8..12]) as u32)));
        }
        Ok(s)
    }

    /// `count` bytes of the image as they lie there.
    fn bytes(&mut self, at: u64, count: usize) -> io::Result<Vec<u8>> {
        if count == 0 {
            return Ok(vec![]);
        }
        if at.checked_add(count as u64).is_none_or(|e| e > self.size) {
            return Err(bad("squashfs: a place outside it"));
        }
        self.from.seek(SeekFrom::Start(self.at + at))?;
        let mut b = vec![0; count];
        self.from.read_exact(&mut b)?;
        Ok(b)
    }

    fn unpack(&self, b: &[u8], most: usize) -> io::Result<Vec<u8>> {
        let limit = most as u64 + 1;
        let r: Box<dyn Read + '_> = match self.how {
            1 => Box::new(phai_gzip::ZlibReader::with_limit(b, limit)),
            4 => Box::new(XzReader::new(b, DICTIONARY, limit)),
            _ => Box::new(phai_gzip::ZstdReader::new(b)),
        };
        let mut out = vec![];
        r.take(limit).read_to_end(&mut out)?;
        if out.len() > most { Err(bad("squashfs: a block larger than a block")) } else { Ok(out) }
    }

    /// A metadata block, unpacked, and where the one after it begins.
    fn block(&mut self, at: u64) -> io::Result<(Rc<[u8]>, u64)> {
        if let Some(b) = self.meta.get(&at) {
            return Ok(b.clone());
        }
        let head = n(&self.bytes(at, 2)?) as usize;
        let long = head & 0x7FFF;
        if long == 0 || long > META {
            return Err(bad("squashfs: a metadata block's size"));
        }
        let b = self.bytes(at + 2, long)?;
        let b = if head & 0x8000 != 0 { b } else { self.unpack(&b, META)? };
        if self.meta.len() >= KEPT {
            self.meta.clear();
        }
        let b = (Rc::from(b), at + 2 + long as u64);
        self.meta.insert(at, b.clone());
        Ok(b)
    }

    /// The next `count` bytes of the metadata, across its blocks.
    fn take(&mut self, at: &mut At, count: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(count);
        while out.len() < count {
            let (b, next) = self.block(at.0)?;
            let have = b.get(at.1..).ok_or_else(|| bad("squashfs: a place past a block's end"))?;
            if have.is_empty() {
                // only a whole block is followed by another of the same table
                if b.len() < META {
                    return Err(bad("squashfs: the metadata ends too soon"));
                }
                *at = At(next, 0);
                continue;
            }
            let k = have.len().min(count - out.len());
            out.extend_from_slice(&have[..k]);
            at.1 += k;
        }
        Ok(out)
    }

    pub fn root(&mut self) -> io::Result<Inode> {
        self.inode(self.root)
    }

    /// The inode a reference points to (5, "Inode Table").
    pub fn inode(&mut self, to: u64) -> io::Result<Inode> {
        let mut at = At(self.inodes.checked_add(to >> 16).ok_or_else(|| bad("squashfs: a place outside it"))?, (to & 0xFFFF) as usize);
        let h = self.take(&mut at, 16)?;
        let (kind, mode, number) = (n(&h[..2]) as u16, n(&h[2..4]) as u16 & 0o7777, n(&h[12..16]) as u32);
        let mut links = 1;
        let node = match kind {
            1 => {
                let b = self.take(&mut at, 16)?;
                Node::Folder { block: n(&b[..4]) as u32, size: n(&b[8..10]) as u32, offset: n(&b[10..12]) as u16 }
            }
            8 => {
                let b = self.take(&mut at, 24)?;
                Node::Folder { size: n(&b[4..8]) as u32, block: n(&b[8..12]) as u32, offset: n(&b[18..20]) as u16 }
            }
            2 | 9 => {
                let (start, size, piece, offset);
                if kind == 2 {
                    let b = self.take(&mut at, 16)?;
                    (start, piece, offset, size) = (n(&b[..4]), n(&b[4..8]) as u32, n(&b[8..12]) as u32, n(&b[12..16]));
                } else {
                    let b = self.take(&mut at, 40)?;
                    (start, size, links, piece, offset) = (n(&b[..8]), n(&b[8..16]), n(&b[24..28]) as u32, n(&b[28..32]) as u32, n(&b[32..36]) as u32);
                }
                let one = u64::from(self.block);
                let count = if piece == NONE { size.div_ceil(one) } else { size / one };
                // 4 bytes for each block, in metadata that is there: more than the image can hold is a lie
                if count > self.size.max(1 << 20) {
                    return Err(bad("squashfs: a file larger than can be"));
                }
                let mut blocks = vec![];
                let mut left = count as usize;
                while left > 0 {
                    let k = left.min(META / 4);
                    blocks.extend(self.take(&mut at, k * 4)?.chunks_exact(4).map(|b| n(b) as u32));
                    left -= k;
                }
                Node::File { start, size, tail: (piece != NONE && size % one != 0).then_some((piece, offset)), blocks }
            }
            3 | 10 => {
                let b = self.take(&mut at, 8)?;
                links = n(&b[..4]) as u32;
                let long = n(&b[4..8]) as usize;
                if long == 0 || long > 4096 {
                    return Err(bad("squashfs: a link's length"));
                }
                Node::Link(String::from_utf8(self.take(&mut at, long)?).map_err(|_| bad("squashfs: a link that is not UTF-8"))?)
            }
            4..=7 | 11..=14 => Node::Other(kind),
            _ => return Err(bad("squashfs: a kind of file not known")),
        };
        Ok(Inode { mode, number, links, node })
    }

    /// A folder's names, each with its inode's reference (6, "Directory Table").
    pub fn list(&mut self, folder: &Node) -> io::Result<Vec<(String, u64)>> {
        let Node::Folder { block, offset, size } = *folder else { return Err(bad("squashfs: not a folder")) };
        let mut at = At(self.folders.saturating_add(u64::from(block)), usize::from(offset));
        // the size counts "." and ".." as three bytes
        let (mut left, mut all) = ((size as usize).saturating_sub(3), vec![]);
        let mut take = |s: &mut Squash<R>, k: usize| {
            left = left.checked_sub(k).ok_or_else(|| bad("squashfs: a folder's list ends too soon"))?;
            s.take(&mut at, k).map(|b| (b, left))
        };
        let mut more = size > 3;
        while more {
            let (h, _) = take(self, 12)?;
            let (count, start) = (n(&h[..4]), n(&h[4..8]));
            if count > 255 {
                return Err(bad("squashfs: a folder's list"));
            }
            for _ in 0..=count {
                let (e, _) = take(self, 8)?;
                let long = n(&e[6..8]) as usize + 1;
                if long > 256 {
                    return Err(bad("squashfs: a name's length"));
                }
                let (name, left) = take(self, long)?;
                more = left > 0;
                let name = String::from_utf8(name).map_err(|_| bad("squashfs: a name that is not UTF-8"))?;
                if name == "." || name == ".." || name.contains(['/', '\0']) {
                    return Err(bad("squashfs: a name that is no name"));
                }
                if all.len() == NAMES {
                    return Err(bad("squashfs: more files in a folder than allowed"));
                }
                all.push((name, start << 16 | n(&e[..2])));
            }
        }
        Ok(all)
    }

    /// A file's bytes, as they are asked for.
    pub fn file<'a>(&'a mut self, node: &'a Node) -> io::Result<File<'a, R>> {
        let Node::File { start, size, tail, blocks } = node else { return Err(bad("squashfs: not a file")) };
        Ok(File { s: self, at: *start, left: *size, tail: *tail, blocks, now: Rc::from([]), used: 0 })
    }

    /// The whole of a fragments' block.
    fn piece(&mut self, which: u32) -> io::Result<Rc<[u8]>> {
        if let Some((_, b)) = self.piece.as_ref().filter(|p| p.0 == which) {
            return Ok(b.clone());
        }
        let (at, size) = *self.pieces.get(which as usize).ok_or_else(|| bad("squashfs: a fragment that is not there"))?;
        let b: Rc<[u8]> = self.data(at, size)?.into();
        self.piece = Some((which, b.clone()));
        Ok(b)
    }

    /// A data block (4): bit 24 of its size says it is not packed.
    fn data(&mut self, at: u64, size: u32) -> io::Result<Vec<u8>> {
        let long = size & 0xFF_FFFF;
        if long > self.block || size >> 25 != 0 {
            return Err(bad("squashfs: a block's size"));
        }
        let b = self.bytes(at, long as usize)?;
        if size & 1 << 24 != 0 { Ok(b) } else { self.unpack(&b, self.block as usize) }
    }

    /// What is at `path`, links followed within the image; None when nothing is.
    pub fn find(&mut self, path: &str) -> io::Result<Option<Inode>> {
        let (mut parts, mut hops) = (path.rsplit('/').map(str::to_owned).collect::<Vec<_>>(), 0);
        let mut way = vec![self.root()?];
        while let Some(p) = parts.pop() {
            match &p[..] {
                "" | "." => continue,
                ".." => {
                    if way.len() > 1 {
                        way.pop();
                    }
                    continue;
                }
                _ => {}
            }
            let here = &way[way.len() - 1].node;
            if !matches!(here, Node::Folder { .. }) {
                return Ok(None);
            }
            let here = here.clone();
            let Some((_, to)) = self.list(&here)?.into_iter().find(|e| e.0 == p) else { return Ok(None) };
            let i = self.inode(to)?;
            if let Node::Link(l) = &i.node {
                hops += 1;
                if hops > 16 {
                    return Ok(None);
                }
                if l.starts_with('/') {
                    way.truncate(1);
                }
                parts.extend(l.rsplit('/').map(str::to_owned));
                continue;
            }
            way.push(i);
        }
        Ok(way.pop())
    }

    /// A small file by its path.
    pub fn read(&mut self, path: &str, most: u64) -> io::Result<Option<Vec<u8>>> {
        let Some(Inode { node: node @ Node::File { size, .. }, .. }) = self.find(path)? else { return Ok(None) };
        if size > most {
            return Ok(None);
        }
        let mut b = vec![];
        self.file(&node)?.read_to_end(&mut b)?;
        Ok(Some(b))
    }

    /// Bytes of all its files, and how many things there are; no more than `most` things are looked at.
    pub fn weigh(&mut self, most: usize) -> io::Result<(u64, usize)> {
        let (mut bytes, mut count, mut next) = (0u64, 0, vec![(self.root()?.node, 0)]);
        while let Some((f, depth)) = next.pop() {
            for (_, to) in self.list(&f)? {
                count += 1;
                if count > most || depth > 40 {
                    return Err(bad("squashfs: more files than allowed"));
                }
                match self.inode(to)?.node {
                    Node::File { size, .. } => bytes = bytes.saturating_add(size),
                    f @ Node::Folder { .. } => next.push((f, depth + 1)),
                    _ => {}
                }
            }
        }
        Ok((bytes, count))
    }

    /// All of it into the box, under `under`.
    pub fn lay(&mut self, under: &str, into: &mut Place) -> Result<(), BundleError> {
        let root = self.root()?;
        into.entry(Kind::Directory, under, "", 0o755, 0, &mut io::empty())?;
        self.folder(&root.node, under, 0, &mut HashMap::new(), into)
    }

    fn folder(&mut self, folder: &Node, under: &str, depth: usize, met: &mut HashMap<u32, String>, into: &mut Place) -> Result<(), BundleError> {
        if depth > into.limits.depth {
            return Err(BundleError::Limit("the folders' depth"));
        }
        for (name, to) in self.list(folder)? {
            let (i, name) = (self.inode(to)?, format!("{under}/{name}"));
            let mode = u32::from(i.mode);
            match &i.node {
                Node::Folder { .. } => {
                    into.entry(Kind::Directory, &name, "", mode, 0, &mut io::empty())?;
                    self.folder(&i.node, &name, depth + 1, met, into)?;
                }
                Node::File { size, .. } => {
                    if let Some(first) = met.get(&i.number) {
                        into.entry(Kind::HardLink, &name, first, mode, 0, &mut io::empty())?;
                        continue;
                    }
                    into.entry(Kind::File, &name, "", mode, *size, &mut self.file(&i.node)?)?;
                    if i.links > 1 {
                        met.insert(i.number, name);
                    }
                }
                Node::Link(l) => into.entry(Kind::Symlink, &name, l, mode, 0, &mut io::empty())?,
                Node::Other(k) => into.entry(Kind::Other(*k as u8 + b'0'), &name, "", mode, 0, &mut io::empty())?,
            }
        }
        Ok(())
    }
}

pub struct File<'a, R> {
    s: &'a mut Squash<R>,
    /// Where its next block lies.
    at: u64,
    /// Bytes not yet unpacked.
    left: u64,
    tail: Option<(u32, u32)>,
    blocks: &'a [u32],
    now: Rc<[u8]>,
    used: usize,
}

impl<R: Read + Seek> Read for File<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.used == self.now.len() {
            if self.left == 0 {
                return Ok(0);
            }
            let want = self.left.min(u64::from(self.s.block)) as usize;
            self.now = match self.blocks.split_first() {
                Some((size, more)) => {
                    // a size of nothing is a block of zeros, and what a block lacks is zeros too
                    let mut b = if *size == 0 { vec![] } else { self.s.data(self.at, *size)? };
                    if b.len() > want {
                        return Err(bad("squashfs: a file longer than it says"));
                    }
                    b.resize(want, 0);
                    self.at = self.at.saturating_add(u64::from(size & 0xFF_FFFF));
                    self.blocks = more;
                    b.into()
                }
                None => {
                    let (which, offset) = self.tail.take().ok_or_else(|| bad("squashfs: a file without its end"))?;
                    let b = self.s.piece(which)?;
                    let from = offset as usize;
                    from.checked_add(want).and_then(|to| b.get(from..to)).ok_or_else(|| bad("squashfs: a fragment too short"))?.into()
                }
            };
            self.left -= want as u64;
            self.used = 0;
        }
        let k = out.len().min(self.now.len() - self.used);
        out[..k].copy_from_slice(&self.now[self.used..self.used + k]);
        self.used += k;
        Ok(k)
    }
}
