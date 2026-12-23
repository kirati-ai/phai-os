//! Shared by the tests: a fresh disk made by phai-ext4's own mkfs, a device that records every write
//! (to cut the power anywhere), and a deterministic xorshift generator.
#![allow(dead_code)]

use phai_ext4::mkfs::{MkfsOptions, make};
use phai_ext4::*;

pub const T0: Time = Time::new(1_766_188_800, 0);

pub fn opts4k() -> MkfsOptions {
    MkfsOptions::default()
}

pub fn opts1k() -> MkfsOptions {
    MkfsOptions { block_size: 1024, metadata_csum: false, bit64: false, ..MkfsOptions::default() }
}

pub fn fresh(size: u64, o: &MkfsOptions) -> MemDevice {
    let mut d = MemDevice::new(size);
    make(&mut d, o).expect("mkfs");
    d
}

pub fn mount<D: BlockDevice>(d: D) -> Fs<D> {
    Fs::mount(d, MountOptions { time: T0, ..MountOptions::default() }).expect("mount")
}

pub fn mount_ro<D: BlockDevice>(d: D) -> Fs<D> {
    Fs::mount(d, MountOptions { time: T0, read_only: true, ..MountOptions::default() }).expect("mount ro")
}

pub fn assert_clean<D: BlockDevice>(fs: &mut Fs<D>) {
    let r = fs.check().expect("check");
    assert!(r.is_clean(), "problems: {:#?}", r.problems);
}

/// One event the device saw.
#[derive(Clone)]
pub enum Ev {
    W(u64, Vec<u8>),
    Flush,
}

/// A device that keeps a log of what was written.
pub struct Rec {
    pub inner: MemDevice,
    pub log: Vec<Ev>,
}

impl BlockDevice for Rec {
    fn size(&self) -> u64 {
        self.inner.size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> core::result::Result<(), IoError> {
        self.inner.read_at(off, buf)
    }
    fn write_at(&mut self, off: u64, data: &[u8]) -> core::result::Result<(), IoError> {
        self.log.push(Ev::W(off, data.to_vec()));
        self.inner.write_at(off, data)
    }
    fn flush(&mut self) -> core::result::Result<(), IoError> {
        self.log.push(Ev::Flush);
        Ok(())
    }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
    pub fn chance(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

pub fn rounds(default: usize) -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

/// `f` for each of `items`, on four threads; the answers in the items' order. What is random is drawn before, by one
/// generator in one order, so the cases are the same whatever thread takes them. A panic in `f` fails the test.
pub fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut got: Vec<(usize, R)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(x) = items.get(i) else { return mine };
                        mine.push((i, f(i, x)));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("a case failed (its message is above)")).collect()
    });
    got.sort_by_key(|g| g.0);
    got.into_iter().map(|g| g.1).collect()
}

pub fn data(seed: u64, n: usize) -> Vec<u8> {
    let mut r = Rng(seed | 1);
    (0..n).map(|_| r.next() as u8).collect()
}

// ---- Disks for the hostile tests (lifted from the item 161 / 172 reviewer's probe) ----------------

pub fn img_bytes(d: &mut MemDevice) -> Vec<u8> {
    let mut v = vec![0u8; d.size() as usize];
    d.read_at(0, &mut v).unwrap();
    v
}

pub fn mem_from(bytes: &[u8]) -> MemDevice {
    let mut dev = MemDevice::new(bytes.len() as u64);
    dev.write_at(0, bytes).unwrap();
    dev
}

/// Populates a disk with every kind of structure.
pub fn populate<D: BlockDevice>(fs: &mut Fs<D>) {
    let d = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
    let f = fs.create(d, b"f", 0o644, 0, 0).unwrap();
    fs.write(f, 0, &vec![0xAB; 16384]).unwrap();
    let h = fs.mkdir(ROOT_INO, b"h", 0o755, 0, 0).unwrap();
    for k in 0..300 {
        fs.create(h, format!("entry-{k}").as_bytes(), 0o644, 0, 0).unwrap();
    }
    fs.make_hashed(h).unwrap();
    let a = fs.create(ROOT_INO, b"frag", 0o644, 0, 0).unwrap();
    let b = fs.create(ROOT_INO, b"frag2", 0o644, 0, 0).unwrap();
    let bs = fs.block_size() as u64;
    for k in 0..40u64 {
        fs.write(a, k * 2 * bs, &vec![0xAB; bs as usize]).unwrap();
        fs.write(b, k * bs, &vec![0xAB; bs as usize]).unwrap();
    }
    fs.symlink(ROOT_INO, b"fast", b"/x/y", 0, 0).unwrap();
    fs.symlink(ROOT_INO, b"slow", &vec![b'z'; 200], 0, 0).unwrap();
    fs.symlink(ROOT_INO, b"l1", b"l2", 0, 0).unwrap();
    fs.symlink(ROOT_INO, b"l2", b"l1", 0, 0).unwrap();
}

pub fn base_clean(o: &MkfsOptions, size: u64) -> MemDevice {
    let mut dev = fresh(size, o);
    {
        let mut fs = mount(&mut dev);
        populate(&mut fs);
        fs.sync().unwrap();
        fs.unmount().unwrap();
    }
    dev
}

/// A disk whose journal holds committed transactions not yet written home.
pub fn base_pending(o: &MkfsOptions, size: u64) -> MemDevice {
    let mut rec = Rec { inner: fresh(size, o), log: Vec::new() };
    let start = rec.inner.clone();
    {
        let mut fs = mount(&mut rec);
        populate(&mut fs);
        fs.sync().unwrap();
        let x = fs.create(ROOT_INO, b"late", 0o644, 0, 0).unwrap();
        fs.write(x, 0, b"late").unwrap();
        fs.sync().unwrap();
    }
    let fl: Vec<usize> = rec.log.iter().enumerate().filter(|(_, e)| matches!(e, Ev::Flush)).map(|(i, _)| i).collect();
    let cut = fl[fl.len() - 2] + 1;
    let mut img = start;
    for e in &rec.log[..cut] {
        if let Ev::W(off, data) = e {
            img.write_at(*off, data).unwrap();
        }
    }
    img
}


/// The six disks the reviewer's fuzz started from: (name, bytes).
pub fn fuzz_bases() -> Vec<(&'static str, Vec<u8>)> {
    let o4 = MkfsOptions { inode_ratio: 8192, journal_blocks: Some(1024), ..opts4k() };
    let o4n = MkfsOptions { metadata_csum: false, inode_ratio: 8192, journal_blocks: Some(1024), ..opts4k() };
    let o1 = MkfsOptions { inode_ratio: 8192, journal_blocks: Some(1024), ..opts1k() };
    let mut v = Vec::new();
    for (name, mut d) in [
        ("csum4k", base_clean(&o4, 8 << 20)),
        ("plain4k", base_clean(&o4n, 8 << 20)),
        ("1k", base_clean(&o1, 6 << 20)),
        ("pend4k", base_pending(&o4, 8 << 20)),
        ("pendplain", base_pending(&o4n, 8 << 20)),
        ("pend1k", base_pending(&o1, 6 << 20)),
    ] {
        v.push((name, img_bytes(&mut d)));
    }
    v
}

/// Lists, looks up, stats, reads and readlinks what a mount shows, then checks it.
pub fn exercise<D: BlockDevice>(fs: &mut Fs<D>) {
    let mut q = vec![ROOT_INO];
    let mut seen = 0;
    let mut buf = vec![0u8; 65536];
    while let Some(d) = q.pop() {
        seen += 1;
        if seen > 64 {
            break;
        }
        if let Ok(ents) = fs.list(d) {
            for e in ents.iter().take(400) {
                if e.name == b"." || e.name == b".." {
                    continue;
                }
                let _ = fs.lookup(d, &e.name);
                if let Ok(st) = fs.stat(e.ino) {
                    match st.kind {
                        FileType::Directory => q.push(e.ino),
                        FileType::Symlink => {
                            let _ = fs.readlink(e.ino);
                        }
                        _ => {
                            let _ = fs.read(e.ino, 0, &mut buf);
                            let _ = fs.read(e.ino, st.size.saturating_sub(10), &mut buf[..100]);
                        }
                    }
                }
            }
        }
    }
    let _ = fs.check();
}

/// Records the highest byte written.
pub struct Guard {
    pub inner: MemDevice,
    pub limit: u64,
    pub bad: bool,
}
impl BlockDevice for Guard {
    fn size(&self) -> u64 {
        self.inner.size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> core::result::Result<(), IoError> {
        self.inner.read_at(off, buf)
    }
    fn write_at(&mut self, off: u64, data: &[u8]) -> core::result::Result<(), IoError> {
        if off + data.len() as u64 > self.limit {
            self.bad = true;
        }
        self.inner.write_at(off, data)
    }
    fn flush(&mut self) -> core::result::Result<(), IoError> {
        Ok(())
    }
}


// ---- Journals written by hand (item 180) ----------------------------------------------------

use phai_ext4::crc::crc32c;

pub const JMAGIC: u32 = 0xC03B_3998;

pub fn b32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}
pub fn pb32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}
pub fn l16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
pub fn l32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub fn pl16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn pl32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// Where things are on a small disk (one group's worth of metadata is enough for these tests).
pub struct Geo {
    pub bs: usize,
    pub first_data: usize,
    /// Byte offset of the journal inode in the image.
    pub jino_off: usize,
    /// The journal's first block and length (one extent, as mkfs makes it).
    pub jstart: u64,
    pub jlen: u64,
    /// The block bitmap of group 0.
    pub bitmap: u64,
}

pub fn geo(img: &[u8]) -> Geo {
    let sb = &img[1024..2048];
    let bs = 1024usize << l32(sb, 0x18);
    let first_data = l32(sb, 0x14) as usize;
    let isz = l16(sb, 0x58) as usize;
    let jino = l32(sb, 0xE0) as usize;
    let gd = (first_data + 1) * bs;
    let bitmap = l32(img, gd) as u64;
    let it = l32(img, gd + 8) as usize;
    let jino_off = it * bs + (jino - 1) * isz;
    let ext = jino_off + 0x28 + 12;
    let jlen = l16(img, ext + 4) as u64;
    let jstart = l32(img, ext + 8) as u64 | (l16(img, ext + 6) as u64) << 32;
    Geo { bs, first_data, jino_off, jstart, jlen, bitmap }
}

/// A journal transaction to write: copies (home, bytes) and revoked blocks.
pub struct Txn {
    pub copies: Vec<(u64, Vec<u8>)>,
    pub revokes: Vec<u64>,
}

/// Writes `txns` into the journal of a clean image, from its first log block, and marks it as needing
/// recovery (`s_start`), as jbd2 leaves it when the power goes after the commit blocks.
pub fn write_log(img: &mut [u8], txns: &[Txn]) {
    let g = geo(img);
    let bs = g.bs;
    let js = g.jstart as usize * bs;
    let inc = b32(img, js + 0x28);
    let csum = inc & 0x10 != 0;
    let is64 = inc & 0x2 != 0;
    let first = b32(img, js + 0x14);
    let seq0 = b32(img, js + 0x18);
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&img[js + 0x30..js + 0x40]);
    let seed = crc32c(!0, &uuid);
    let tail = if csum { 4 } else { 0 };
    let ts = if csum { 16 } else if is64 { 12 } else { 8 };
    let seal = |b: &mut [u8]| {
        if csum {
            let n = b.len() - 4;
            pb32(b, n, 0);
            let c = crc32c(seed, b);
            pb32(b, n, c);
        }
    };
    let mut l = first as u64;
    let put = |img: &mut [u8], l: &mut u64, b: &[u8]| {
        assert!(*l < g.jlen, "the test's transactions do not fit the journal");
        let o = (g.jstart + *l) as usize * bs;
        img[o..o + bs].copy_from_slice(b);
        *l += 1;
    };
    let mut seq = seq0;
    for t in txns {
        let space = bs - 12 - tail;
        let mut i = 0;
        while i < t.copies.len() {
            let mut d = vec![0u8; bs];
            pb32(&mut d, 0, JMAGIC);
            pb32(&mut d, 4, 1);
            pb32(&mut d, 8, seq);
            let s = i;
            // How many tags fit: the first carries the 16-byte UUID.
            let mut used = 0;
            let mut e = i;
            while e < t.copies.len() && used + ts + if e == s { 16 } else { 0 } <= space {
                used += ts + if e == s { 16 } else { 0 };
                e += 1;
            }
            let mut o = 12;
            for k in s..e {
                let (home, data) = &t.copies[k];
                let mut flags = if k == s { 0 } else { 2 };
                if b32(data, 0) == JMAGIC {
                    flags |= 1; // escaped: the log holds it with its first four bytes zero
                }
                if k + 1 == e {
                    flags |= 8;
                }
                pb32(&mut d, o, *home as u32);
                if ts == 16 {
                    pb32(&mut d, o + 4, flags);
                    pb32(&mut d, o + 8, (*home >> 32) as u32);
                    let mut esc = data.clone();
                    if b32(&esc, 0) == JMAGIC {
                        esc[..4].fill(0);
                    }
                    pb32(&mut d, o + 12, crc32c(crc32c(seed, &seq.to_be_bytes()), &esc));
                } else {
                    d[o + 6] = (flags >> 8) as u8;
                    d[o + 7] = flags as u8;
                    if ts == 12 {
                        pb32(&mut d, o + 8, (*home >> 32) as u32);
                    }
                }
                o += ts;
                if k == s {
                    d[o..o + 16].copy_from_slice(&uuid);
                    o += 16;
                }
            }
            i = e;
            seal(&mut d);
            put(img, &mut l, &d);
            for (_, data) in &t.copies[s..i] {
                let mut b = data.clone();
                if b32(&b, 0) == JMAGIC {
                    b[..4].fill(0);
                }
                put(img, &mut l, &b);
            }
        }
        let rsz = if is64 { 8 } else { 4 };
        let per = (bs - 16 - tail) / rsz;
        for chunk in t.revokes.chunks(per) {
            let mut b = vec![0u8; bs];
            pb32(&mut b, 0, JMAGIC);
            pb32(&mut b, 4, 5);
            pb32(&mut b, 8, seq);
            pb32(&mut b, 12, (16 + chunk.len() * rsz) as u32);
            for (k, &r) in chunk.iter().enumerate() {
                if is64 {
                    b[16 + 8 * k..24 + 8 * k].copy_from_slice(&r.to_be_bytes());
                } else {
                    pb32(&mut b, 16 + 4 * k, r as u32);
                }
            }
            seal(&mut b);
            put(img, &mut l, &b);
        }
        let mut c = vec![0u8; bs];
        pb32(&mut c, 0, JMAGIC);
        pb32(&mut c, 4, 2);
        pb32(&mut c, 8, seq);
        if csum {
            let v = crc32c(seed, &c);
            pb32(&mut c, 0x10, v);
        }
        put(img, &mut l, &c);
        seq = seq.wrapping_add(1);
    }
    // The block after the last commit must not continue the log.
    if l < g.jlen {
        let o = (g.jstart + l) as usize * bs;
        img[o..o + bs].fill(0);
    }
    pb32(img, js + 0x1C, first);
    if csum {
        pb32(img, js + 0xFC, 0);
        let c = crc32c(!0, &img[js..js + 1024]);
        pb32(img, js + 0xFC, c);
    }
}

