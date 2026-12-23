//! Review L24: a machine short of memory gives no piece above 64 KiB. Nothing a disk makes long may need one, and memory
//! refused within a change leaves the change undone.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;
use std::alloc::Layout;
use std::cell::Cell;

thread_local! {
    static MOST: Cell<usize> = const { Cell::new(usize::MAX) };
}
pub fn ask(l: Layout, wanted: bool) -> bool {
    !wanted || l.size() <= MOST.try_with(|m| m.get()).unwrap_or(usize::MAX)
}
/// `f` with no piece above `most` bytes given.
fn at_most<R>(most: usize, f: impl FnOnce() -> R) -> R {
    MOST.set(most);
    let r = f();
    MOST.set(usize::MAX);
    r
}
const LARGE: usize = 65536;
/// Less than a full page of a list, more than anything else asks for on a disk of 1 KiB blocks.
const SHORT: usize = 4079;

fn plain(block_size: u32, journal: u64) -> MkfsOptions {
    MkfsOptions { block_size, metadata_csum: false, bit64: false, journal_blocks: Some(journal), ..MkfsOptions::default() }
}

/// A file with `n` blocks, each an extent of its own (every other block a hole).
fn scattered<D: BlockDevice>(fs: &mut Fs<D>, name: &[u8], n: u64, bs: u64) -> u32 {
    let f = fs.create(ROOT_INO, name, 0o644, 0, 0).unwrap();
    for k in 0..n {
        fs.write(f, 2 * k * bs, &k.to_le_bytes()).unwrap();
    }
    f
}
fn holds<D: BlockDevice>(fs: &mut Fs<D>, f: u32, n: u64, bs: u64) {
    let mut b = [0; 8];
    for k in 0..n {
        assert_eq!(fs.read(f, 2 * k * bs, &mut b), Ok(8));
        assert_eq!(u64::from_le_bytes(b), k);
    }
}

#[test]
fn a_file_in_thousands_of_pieces() {
    let mut fs = mount(fresh(128 << 20, &opts4k()));
    at_most(LARGE, || {
        let f = scattered(&mut fs, b"pieces", 6000, 4096);
        fs.sync().unwrap();
        holds(&mut fs, f, 6000, 4096);
        // Cut to its first thousand, then gone: 5,000 runs freed in one change.
        fs.truncate(f, 2000 * 4096).unwrap();
        fs.sync().unwrap();
        holds(&mut fs, f, 1000, 4096);
        fs.unlink(ROOT_INO, b"pieces").unwrap();
        fs.sync().unwrap();
    });
    assert_clean(&mut fs);
}

#[test]
fn a_write_of_one_mebibyte() {
    let mut fs = mount(fresh(64 << 20, &opts4k()));
    let d = data(5, 1 << 20);
    let mut b = vec![0; (1 << 20) + 9000];
    let f = fs.create(ROOT_INO, b"one", 0o644, 0, 0).unwrap();
    // From within a block, over its end and past the file's: what no write named is zeros.
    for at in [5000, 0, 8192] {
        at_most(LARGE, || {
            fs.truncate(f, 0).unwrap();
            fs.sync().unwrap();
            assert_eq!(fs.write(f, at, &d), Ok(1 << 20));
        });
        let n = fs.read(f, 0, &mut b).unwrap();
        assert_eq!(n, at as usize + (1 << 20));
        assert!(b[..at as usize].iter().all(|&x| x == 0) && b[at as usize..n] == d[..]);
        // The rest of the last block is zeros on the disk too.
        fs.truncate(f, n as u64 + 100).unwrap();
        assert_eq!(fs.read(f, n as u64, &mut b), Ok(100));
        assert!(b[..100].iter().all(|&x| x == 0));
    }
    fs.sync().unwrap();
    assert_clean(&mut fs);
}

/// A disk with memory of its own.
struct Apart(MemDevice);
fn apart<R>(f: impl FnOnce() -> R) -> R {
    let was = MOST.replace(usize::MAX);
    let r = f();
    MOST.set(was);
    r
}
impl BlockDevice for Apart {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&mut self, off: u64, b: &mut [u8]) -> std::result::Result<(), IoError> {
        apart(|| self.0.read_at(off, b))
    }
    fn write_at(&mut self, off: u64, b: &[u8]) -> std::result::Result<(), IoError> {
        apart(|| self.0.write_at(off, b))
    }
    fn flush(&mut self) -> std::result::Result<(), IoError> {
        self.0.flush()
    }
}

/// Memory refused in the middle of a change: it is made in smaller steps, or the file is there whole.
#[test]
fn a_change_refused_is_a_change_not_made() {
    let o = MkfsOptions { inode_ratio: 4096, ..opts1k() };
    let mut fs = Fs::mount(Apart(fresh(32 << 20, &o)), MountOptions { time: T0, ..MountOptions::default() }).unwrap();
    let f = scattered(&mut fs, b"kept", 500, 1024);
    fs.create(ROOT_INO, b"other", 0o644, 0, 0).unwrap();
    fs.sync().unwrap();
    let free = fs.counts().unwrap().free;
    // Refused where the file's pieces are listed: a few at a time.
    at_most(SHORT, || fs.truncate(f, 300 * 1024)).unwrap();
    fs.sync().unwrap();
    holds(&mut fs, f, 150, 1024);
    assert!(fs.counts().unwrap().free >= free + 350);
    assert_clean(&mut fs);
    let g = scattered(&mut fs, b"gone", 500, 1024);
    fs.sync().unwrap();
    let free = fs.counts().unwrap().free;
    at_most(SHORT, || fs.unlink(ROOT_INO, b"gone")).unwrap();
    at_most(SHORT, || fs.unlink(ROOT_INO, b"other")).unwrap();
    fs.sync().unwrap();
    assert!(fs.counts().unwrap().free >= free + 500 && fs.stat(g).is_err());
    holds(&mut fs, f, 150, 1024);
    assert_clean(&mut fs);
    fs.unlink(ROOT_INO, b"kept").unwrap();
    let mut fs = mount(fs.unmount().unwrap().0);
    assert_eq!(fs.lookup(ROOT_INO, b"kept"), Err(Error::NotFound));
    assert_clean(&mut fs);
}

/// More than 2,730 blocks changed in one transaction: its commit makes no list of them.
#[test]
fn a_large_transaction() {
    let o = MkfsOptions { inode_ratio: 4096, journal_blocks: Some(16384), ..opts4k() };
    let mut fs = mount(fresh(512 << 20, &o));
    at_most(LARGE, || {
        for k in 0..3500 {
            fs.mkdir(ROOT_INO, format!("d{k}").as_bytes(), 0o755, 0, 0).unwrap();
        }
        fs.sync().unwrap();
        // Their blocks were journaled, so each going needs a revoke record.
        for k in 0..3500 {
            fs.rmdir(ROOT_INO, format!("d{k}").as_bytes()).unwrap();
        }
        fs.sync().unwrap();
    });
    assert_clean(&mut fs);
}

/// Thousands of small transactions: the clean blocks' queue holds each block many times before it is made again.
#[test]
fn thousands_of_transactions() {
    let mut fs = mount(fresh(64 << 20, &opts1k()));
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    at_most(LARGE, || {
        for k in 0..9000u64 {
            fs.truncate(f, k).unwrap();
            fs.sync().unwrap();
        }
    });
    assert_clean(&mut fs);
}

#[test]
fn a_disk_of_many_groups() {
    // 8 MiB each. The descriptors' list took 24 bytes a group, the inodes' four.
    let groups = 17_000u64;
    let o = MkfsOptions { inode_ratio: 1 << 20, ..plain(1024, 4096) };
    let d = fresh(groups << 23, &o);
    at_most(LARGE, || {
        let mut fs = mount(d);
        fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
        fs.sync().unwrap();
    });
}

/// Unlinked while open, the machine stops, and the mount after has no memory for the list of its blocks: it frees fewer at a
/// time, and finishes (review L25; before that no mount ever did).
#[test]
fn an_orphan_is_finished_with_little_memory() {
    let o = MkfsOptions { inode_ratio: 4096, ..opts1k() };
    let mut fs = mount(fresh(32 << 20, &o));
    let f = scattered(&mut fs, b"gone", 500, 1024);
    fs.open_ref(f).unwrap();
    fs.unlink(ROOT_INO, b"gone").unwrap();
    let mut img = img_bytes(&mut fs.unmount().unwrap());
    // The log once used, so that the disk of this test asks for no memory of its own while it is written.
    let g = geo(&img);
    img[(g.jstart as usize + 1) * g.bs..(g.jstart + g.jlen) as usize * g.bs].fill(0xFF);
    let mut d = mem_from(&img);
    let opts = || MountOptions { time: T0, ..MountOptions::default() };
    let fs = at_most(4095, || Fs::mount(&mut d, opts())).unwrap();
    assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (None, 1));
    drop(fs);
    assert_clean(&mut mount(d));
}

/// Of blocks larger than a page, what one block names is a list too large: not mounted, not made.
#[test]
fn blocks_larger_than_a_page_are_refused() {
    assert!(phai_ext4::mkfs::make(&mut MemDevice::new(64 << 20), &plain(8192, 1024)).is_err());
    let mut img = img_bytes(&mut fresh(8 << 20, &plain(4096, 1024)));
    img.resize(16 << 20, 0);
    pl32(&mut img, 1024 + 0x18, 3);
    pl32(&mut img, 1024 + 0x1C, 3);
    let r = Fs::mount(mem_from(&img), MountOptions { time: T0, ..MountOptions::default() }).map(|_| ());
    assert!(matches!(r, Err(Error::Unsupported("blocks of 8 KiB, 4 KiB is the most"))), "{r:?}");
}

// ---- crafted disks ---------------------------------------------------------------------------------

/// Where inode `ino` (of the first group) lies in the image.
fn inode_at(img: &[u8], ino: u32) -> usize {
    let isz = l16(img, 1024 + 0x58) as usize;
    geo(img).jino_off - 7 * isz + (ino as usize - 1) * isz
}
fn first_extent(img: &[u8], at: usize) -> (u64, u64) {
    assert_eq!((l16(img, at + 0x28), l16(img, at + 0x2E)), (0xF30A, 0), "a root with its extents in it");
    (l32(img, at + 0x28 + 20) as u64, l16(img, at + 0x28 + 16) as u64)
}
/// Gives the inode at `at` a tree that names its `n` blocks from `p` one by one, in the blocks from `tree` on.
fn one_by_one(img: &mut [u8], at: usize, p: u64, n: u64, tree: u64) {
    let bs = geo(img).bs;
    let cap = (bs - 12) / 12;
    let head = |img: &mut [u8], o: usize, n: usize, max: usize, depth: u16| {
        img[o..o + 12].fill(0);
        for (k, v) in [0xF30A, n as u16, max as u16, depth].into_iter().enumerate() {
            pl16(img, o + 2 * k, v);
        }
    };
    let leaves = (n as usize).div_ceil(cap);
    assert!(leaves <= cap);
    for leaf in 0..leaves {
        let o = (tree as usize + 1 + leaf) * bs;
        let from = leaf * cap;
        let count = cap.min(n as usize - from);
        head(img, o, count, cap, 0);
        for k in 0..count {
            let e = o + 12 + 12 * k;
            pl32(img, e, (from + k) as u32);
            pl32(img, e + 4, 1);
            pl32(img, e + 8, p as u32 + (from + k) as u32);
        }
        let i = tree as usize * bs + 12 + 12 * leaf;
        img[i..i + 12].fill(0);
        pl32(img, i, from as u32);
        pl32(img, i + 4, (tree as usize + 1 + leaf) as u32);
    }
    head(img, tree as usize * bs, leaves, cap, 1);
    head(img, at + 0x28, 1, 4, 2);
    img[at + 0x34..at + 0x40].fill(0);
    pl32(img, at + 0x38, tree as u32);
}

/// A disk whose journal of 4,200 blocks is in 4,200 pieces.
fn journal_in_pieces(bs: u32) -> Vec<u8> {
    let mut fs = mount(fresh(if bs == 1024 { 8 << 20 } else { 64 << 20 }, &plain(bs, 4200)));
    // Its tree's blocks are a file's, so the bitmap calls them used.
    let f = fs.create(ROOT_INO, b"tree", 0o644, 0, 0).unwrap();
    fs.write(f, 0, &vec![1; 60 * bs as usize]).unwrap();
    let mut img = img_bytes(&mut fs.unmount().unwrap());
    let g = geo(&img);
    let (tree, n) = first_extent(&img, inode_at(&img, f));
    assert!(n >= 60 && g.jlen == 4200);
    one_by_one(&mut img, g.jino_off, g.jstart, g.jlen, tree);
    img
}

#[test]
fn a_journal_in_thousands_of_pieces() {
    for bs in [1024, 4096] {
        let img = journal_in_pieces(bs);
        let d = mem_from(&img);
        at_most(LARGE, || {
            let mut fs = mount(d);
            assert_eq!(fs.read_only_reason(), None);
            fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
            fs.sync().unwrap();
            fs.lookup(ROOT_INO, b"d").unwrap();
        });
    }
    // With less memory than its list takes, it is not mounted.
    let d = mem_from(&journal_in_pieces(1024));
    let r = at_most(SHORT, || Fs::mount(d, MountOptions { time: T0, ..MountOptions::default() }).map(|_| ()));
    assert_eq!(r, Err(Error::NoMemory));
}

#[test]
fn a_directory_in_thousands_of_pieces() {
    let (n, bs) = (4200u64, 1024usize);
    let mut fs = mount(fresh(32 << 20, &MkfsOptions { journal_blocks: Some(1024), ..plain(1024, 1024) }));
    // Its blocks written as a file's: each one empty record, but for `.` and `..` in the first and a name in the last.
    let mut b = vec![0; n as usize * bs];
    for k in 0..n as usize {
        pl16(&mut b, k * bs + 4, bs as u16);
    }
    let f = fs.create(ROOT_INO, b"dir", 0o644, 0, 0).unwrap();
    let rec = |b: &mut [u8], o: usize, ino: u32, len: usize, name: &[u8], ft: u8| {
        pl32(b, o, ino);
        pl16(b, o + 4, len as u16);
        (b[o + 6], b[o + 7]) = (name.len() as u8, ft);
        b[o + 8..o + 8 + name.len()].copy_from_slice(name);
    };
    rec(&mut b, 0, f, 12, b".", 2);
    rec(&mut b, 12, ROOT_INO, bs - 12, b"..", 2);
    rec(&mut b, (n as usize - 1) * bs, f, bs, b"last", 1);
    fs.write(f, 0, &b).unwrap();
    let t = fs.create(ROOT_INO, b"tree", 0o644, 0, 0).unwrap();
    fs.write(t, 0, &vec![1; 60 * bs]).unwrap();
    let mut img = img_bytes(&mut fs.unmount().unwrap());
    let (at, tree) = (inode_at(&img, f), first_extent(&img, inode_at(&img, t)));
    let (p, len) = first_extent(&img, at);
    assert!(len == n && tree.1 >= 60, "{len} {}", tree.1);
    one_by_one(&mut img, at, p, n, tree.0);
    pl16(&mut img, at, 0o040755);
    pl16(&mut img, at + 0x1A, 2);
    let d = mem_from(&img);
    at_most(LARGE, || {
        let mut fs = mount(d);
        assert_eq!(fs.lookup(f, b"last"), Ok(f));
        assert_eq!(fs.lookup(f, b"none"), Err(Error::NotFound));
    });
}

/// One transaction of 3,000 copies to replay.
#[test]
fn a_replay_of_a_large_transaction() {
    let mut img = img_bytes(&mut fresh(64 << 20, &plain(4096, 4200)));
    let last = img.len() as u64 / 4096;
    let copies = (0..3000).map(|k| (last - 3000 + k, vec![k as u8; 4096])).collect();
    write_log(&mut img, &[Txn { copies, revokes: vec![] }]);
    let d = mem_from(&img);
    let fs = at_most(LARGE, || mount(d));
    assert_eq!(fs.replayed_blocks(), 3000);
    let img = img_bytes(&mut fs.unmount().unwrap());
    assert!((0..3000).all(|k| img[(last as usize - 3000 + k) * 4096] == k as u8));
}
