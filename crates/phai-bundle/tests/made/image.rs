// A SquashFS and an AppImage made here (zlib, blocks of 4 KiB), for the tests and for phai-fuzz.

use std::collections::HashMap;

pub const BLOCK: usize = 4096;

#[allow(dead_code)]
pub enum It<'a> {
    /// Mode, how many names it has, its bytes.
    File(u16, u32, &'a [u8]),
    Link(&'a str),
    Folder(Vec<(&'a str, It<'a>)>),
    /// Another name of the file called so before it.
    Again(&'a str),
    Device,
}

#[derive(Default)]
struct Meta {
    out: Vec<u8>,
    now: Vec<u8>,
}

fn packed(b: &[u8]) -> (Vec<u8>, bool) {
    let z = phai_gzip::zlib(b);
    if z.len() < b.len() { (z, true) } else { (b.to_vec(), false) }
}

impl Meta {
    fn at(&self) -> (u32, u16) {
        (self.out.len() as u32, self.now.len() as u16)
    }

    fn add(&mut self, b: &[u8]) {
        for x in b {
            self.now.push(*x);
            if self.now.len() == 8192 {
                self.flush();
            }
        }
    }

    fn flush(&mut self) {
        if !self.now.is_empty() {
            let (b, small) = packed(&self.now);
            self.out.extend((b.len() as u16 | if small { 0 } else { 0x8000 }).to_le_bytes());
            self.out.extend(b);
            self.now.clear();
        }
    }
}

#[derive(Default)]
struct Maker {
    data: Vec<u8>,
    inodes: Meta,
    folders: Meta,
    piece: Vec<u8>,
    pieces: Vec<(u64, u32)>,
    number: u32,
    named: HashMap<String, ((u32, u16), u32)>,
}

impl Maker {
    fn put(&mut self, b: &[u8]) -> (u64, u32) {
        let at = 96 + self.data.len() as u64;
        let (b, small) = packed(b);
        self.data.extend(&b);
        (at, b.len() as u32 | if small { 0 } else { 1 << 24 })
    }

    fn end_piece(&mut self) {
        if !self.piece.is_empty() {
            let b = std::mem::take(&mut self.piece);
            let p = self.put(&b);
            self.pieces.push(p);
        }
    }

    fn head(&mut self, kind: u16, mode: u16) -> ((u32, u16), u32) {
        self.number += 1;
        let at = self.inodes.at();
        let mut h = vec![];
        for x in [kind, mode, 0, 0] {
            h.extend(x.to_le_bytes());
        }
        h.extend(0u32.to_le_bytes());
        h.extend(self.number.to_le_bytes());
        self.inodes.add(&h);
        (at, self.number)
    }

    fn words(&mut self, w: &[u32]) {
        self.inodes.add(&w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
    }

    fn item(&mut self, name: &str, it: &It) -> ((u32, u16), u32, u16) {
        match it {
            It::File(mode, links, b) => {
                let (mut sizes, mut start) = (vec![], 0);
                for c in b.chunks_exact(BLOCK) {
                    if c.iter().all(|x| *x == 0) {
                        sizes.push(0);
                        continue;
                    }
                    let (at, size) = self.put(c);
                    if sizes.iter().all(|s| *s == 0) {
                        start = at;
                    }
                    sizes.push(size);
                }
                let tail = &b[b.len() / BLOCK * BLOCK..];
                let (mut which, mut offset) = (u32::MAX, 0);
                if !tail.is_empty() {
                    if self.piece.len() + tail.len() > BLOCK {
                        self.end_piece();
                    }
                    (which, offset) = (self.pieces.len() as u32, self.piece.len() as u32);
                    self.piece.extend(tail);
                }
                let (at, number) = self.head(if *links > 1 { 9 } else { 2 }, *mode);
                if *links > 1 {
                    self.words(&[start as u32, 0, b.len() as u32, 0, 0, 0, *links, which, offset, u32::MAX]);
                } else {
                    self.words(&[start as u32, which, offset, b.len() as u32]);
                }
                self.words(&sizes);
                self.named.insert(name.into(), (at, number));
                (at, number, 2)
            }
            It::Again(n) => {
                let (at, number) = self.named[*n];
                (at, number, 2)
            }
            It::Link(to) => {
                let (at, number) = self.head(3, 0o777);
                self.words(&[1, to.len() as u32]);
                self.inodes.add(to.as_bytes());
                (at, number, 3)
            }
            It::Device => {
                let (at, number) = self.head(5, 0o666);
                self.words(&[1, 0x103]);
                (at, number, 5)
            }
            It::Folder(items) => {
                let all: Vec<_> = items.iter().map(|(n, i)| (*n, self.item(n, i))).collect();
                let (from, mut size, mut i) = (self.folders.at(), 3, 0);
                while i < all.len() {
                    let block = all[i].1 .0 .0;
                    let run = all[i..].iter().take(256).take_while(|e| e.1 .0 .0 == block).count();
                    let base = all[i].1 .1;
                    let mut l: Vec<u8> = [run as u32 - 1, block, base].iter().flat_map(|x| x.to_le_bytes()).collect();
                    for (name, ((_, offset), number, kind)) in &all[i..i + run] {
                        for x in [*offset, number.wrapping_sub(base) as u16, *kind, name.len() as u16 - 1] {
                            l.extend(x.to_le_bytes());
                        }
                        l.extend(name.bytes());
                    }
                    size += l.len();
                    self.folders.add(&l);
                    i += run;
                }
                let (at, number) = self.head(if size > 0xFFFF { 8 } else { 1 }, 0o755);
                if size > 0xFFFF {
                    self.words(&[2, size as u32, from.0, 0, u32::from(from.1) << 16, u32::MAX]);
                } else {
                    self.words(&[from.0, 2, size as u32 | u32::from(from.1) << 16, 0]);
                }
                (at, number, 1)
            }
        }
    }
}

pub fn squash(items: Vec<(&str, It)>) -> Vec<u8> {
    let mut m = Maker::default();
    let ((block, offset), _, _) = m.item("", &It::Folder(items));
    m.end_piece();
    m.inodes.flush();
    m.folders.flush();
    let mut out = vec![0; 96];
    out.extend(&m.data);
    let inodes = out.len() as u64;
    out.extend(&m.inodes.out);
    let folders = out.len() as u64;
    out.extend(&m.folders.out);
    let mut table = Meta::default();
    let mut places = vec![];
    for (i, (at, size)) in m.pieces.iter().enumerate() {
        if i % 512 == 0 {
            places.push(out.len() as u64 + table.out.len() as u64);
        }
        table.add(&at.to_le_bytes());
        table.add(&u64::from(*size).to_le_bytes());
    }
    table.flush();
    out.extend(&table.out);
    let pieces = if m.pieces.is_empty() { u64::MAX } else { out.len() as u64 };
    out.extend(places.iter().flat_map(|p| p.to_le_bytes()));
    let size = out.len() as u64;
    let mut h: Vec<u8> = vec![];
    for x in [0x7371_7368, m.number, 1_798_588_800, BLOCK as u32, m.pieces.len() as u32] {
        h.extend(x.to_le_bytes());
    }
    for x in [1u16, 12, 0, 1, 4, 0] {
        h.extend(x.to_le_bytes());
    }
    for x in [u64::from(block) << 16 | u64::from(offset), size, u64::MAX, u64::MAX, inodes, folders, pieces, u64::MAX] {
        h.extend(x.to_le_bytes());
    }
    out[..96].copy_from_slice(&h);
    out
}

/// The image behind a program of nothing but its header and one section.
pub fn appimage(squash: &[u8]) -> Vec<u8> {
    let mut out = vec![0; 128];
    out[..11].copy_from_slice(b"\x7FELF\x02\x01\x01\0AI\x02");
    out[18] = 62;
    (out[40], out[58], out[60]) = (64, 64, 1);
    (out[68], out[88], out[96]) = (1, 128, 10);
    out.extend([7; 10]);
    out.extend(squash);
    out
}

pub const ENTRY: &str = "[Desktop Entry]\nType=Application\nName=Raan\nName[th]=ร้าน\nExec=raan --sell %F\nTryExec=raan\nIcon=raan\nComment=A shop\nCategories=Office;\nX-AppImage-Version=1.2\n";

pub fn shop(large: &[u8]) -> Vec<(&'static str, It<'_>)> {
    use It::*;
    vec![
        (".DirIcon", Link("raan.png")),
        ("AppRun", File(0o755, 1, b"#!/bin/sh\nexec \"$APPDIR/usr/bin/raan\" \"$@\"\n")),
        ("org.Raan.desktop", Link("usr/share/raan.desktop")),
        ("raan.png", File(0o644, 1, b"\x89PNG\r\n\x1a\nx")),
        ("usr", Folder(vec![
            ("bin", Folder(vec![("raan", File(0o755, 2, large)), ("sell", Again("raan"))])),
            ("empty", Folder(vec![])),
            ("share", Folder(vec![("nothing", File(0o600, 1, b"")), ("raan.desktop", File(0o644, 1, ENTRY.as_bytes()))])),
        ])),
    ]
}
