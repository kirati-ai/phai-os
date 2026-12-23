//! Damage of every kind, made by writing it as a program would that was wrong: with the checksums right, so that nothing but
//! the look finds it. Each is mended, or told and left with not a byte written.
extern crate std;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use alloc::{format, vec};
use std::println;

use crate::bytes::*;
use crate::extent::{Ext, root_bytes};
use crate::fs::*;
use crate::inode::*;
use crate::layout::*;
use crate::mkfs::{MkfsOptions, make};
use crate::*;

const MEMORY: usize = CHECK_MEMORY_LEAST;
type Tree = Vec<(Vec<u8>, FileType, u64, Vec<u8>)>;

fn opts() -> MountOptions {
    MountOptions { time: Time::new(1_800_000_000, 0), ..MountOptions::default() }
}

/// The kinds of disk: 1 KiB blocks in three groups with checksums and an orphan file, and without either; 4 KiB in one group.
fn kinds() -> [(&'static str, MkfsOptions); 3] {
    let o = MkfsOptions { inode_ratio: 8192, journal_blocks: Some(1024), ..MkfsOptions::default() };
    [
        ("csum1k", MkfsOptions { block_size: 1024, orphan_file: true, ..o.clone() }),
        ("plain1k", MkfsOptions { block_size: 1024, metadata_csum: false, bit64: false, ..o.clone() }),
        ("csum4k", o),
    ]
}

fn named<D: BlockDevice>(fs: &mut Fs<D>, path: &str) -> u32 {
    path.split('/').fold(ROOT_INO, |d, n| fs.lookup(d, n.as_bytes()).unwrap())
}

/// A disk with files, links, directories in each other, a hashed one, attributes in a block that two files share, a file in
/// many pieces.
fn disk(o: &MkfsOptions) -> MemDevice {
    let mut d = MemDevice::new(18 << 20);
    make(&mut d, o).unwrap();
    let mut fs = Fs::mount(d, opts()).unwrap();
    let a = fs.mkdir(ROOT_INO, b"a", 0o755, 0, 0).unwrap();
    let b = fs.mkdir(a, b"b", 0o755, 0, 0).unwrap();
    fs.mkdir(b, b"c", 0o755, 0, 0).unwrap();
    fs.mkdir(a, b"empty", 0o755, 0, 0).unwrap();
    let f = fs.create(b, b"f", 0o644, 0, 0).unwrap();
    fs.write(f, 0, &[7; 9000]).unwrap();
    fs.link(ROOT_INO, b"f-again", f).unwrap();
    fs.link(a, b"f-more", f).unwrap();
    let h = fs.mkdir(ROOT_INO, b"h", 0o755, 0, 0).unwrap();
    for k in 0..200 {
        let i = fs.create(h, format!("a rather long name, number {k}").as_bytes(), 0o644, 0, 0).unwrap();
        fs.write(i, 0, format!("{k}").as_bytes()).unwrap();
    }
    fs.mkdir(h, b"in", 0o755, 0, 0).unwrap();
    // Too large to be held whole in the memory these tests give.
    let l = fs.mkdir(ROOT_INO, b"large", 0o755, 0, 0).unwrap();
    for k in 0..400 {
        fs.link(l, format!("{k}{}", "-".repeat(200)).as_bytes(), f).unwrap();
    }
    assert!(fs.is_hashed(h).unwrap_or(false) || o.block_size == 4096);
    fs.make_hashed(h).unwrap();
    let p = fs.create(ROOT_INO, b"pieces", 0o644, 0, 0).unwrap();
    let q = fs.create(ROOT_INO, b"others", 0o644, 0, 0).unwrap();
    for k in 0..30u64 {
        for (i, v) in [(p, 1u8), (q, 2)] {
            fs.write(i, 2 * k * o.block_size as u64, &vec![v; o.block_size as usize]).unwrap();
        }
    }
    fs.symlink(ROOT_INO, b"to", &[b'x'; 200], 0, 0).unwrap();
    // One attribute too large for the inode, the same in a directory and what is made in it.
    let value: Vec<u8> = (0..400u32).map(|k| (k * k) as u8).collect();
    let xattrs = &[Xattr { index: 2, name: b"", value: &value }];
    let s = fs.make(ROOT_INO, b"s", NewInode { xattrs, ..NewInode::of(FileType::Directory) }).unwrap();
    for n in [&b"x1"[..], b"x2"] {
        fs.make(s, n, NewInode { xattrs, ..NewInode::of(FileType::Regular) }).unwrap();
    }
    fs.unmount().unwrap()
}

/// Changes the disk as it lies, sealed as any change is; then marks it.
fn hurt(d: &MemDevice, f: &dyn Fn(&mut Fs<MemDevice>) -> Result<()>) -> MemDevice {
    let mut fs = Fs::open_for(d.clone(), opts(), Open::Mend).unwrap();
    assert_eq!(fs.ro_reason, None);
    fs.op(|fs| f(fs)).unwrap();
    let sb = fs.sb_mut().unwrap();
    let was = g16(sb, S_STATE);
    p16(sb, S_STATE, was | STATE_ERRORS);
    fs.unmount().unwrap()
}
fn bytes(d: &mut MemDevice) -> Vec<u8> {
    let mut v = vec![0; d.size() as usize];
    d.read_at(0, &mut v).unwrap();
    v
}
fn repair<D: BlockDevice>(d: &mut D) -> Result<Repaired> {
    Fs::repair(d, opts(), MEMORY, &mut |_| {})
}
fn tree(d: &MemDevice) -> Tree {
    Fs::mount(d.clone(), MountOptions { read_only: true, ..opts() }).unwrap().snapshot().unwrap()
}

/// No orphan is left for a mount to finish: `e2fsck -fn` calls a disk with one not clean.
fn nobody_waits(name: &str, d: &MemDevice) {
    let mut fs = Fs::open_for(d.clone(), opts(), Open::Look).unwrap();
    let sb = fs.sb_bytes().unwrap();
    assert_eq!((g32(sb, S_LAST_ORPHAN), g32(sb, S_FEATURE_RO_COMPAT) & feat::RO_ORPHAN_PRESENT), (0, 0), "{name}: orphans wait");
    if fs.uses_orphan_file() {
        let of = fs.read_inode(fs.sb.orphan_file_inum).unwrap();
        let p = fs.dir_pblk(&of, 0).unwrap();
        let b = fs.meta(p).unwrap();
        assert!(b[..b.len() - 8].iter().all(|&x| x == 0), "{name}: orphans wait in the file");
    }
}

/// With `PHAI_REPAIR_OUT=DIR`: the disk as a file there, `.img` once repaired and `.hurt` before.
fn keep(name: &str, what: &str, d: &mut MemDevice) {
    if let Ok(dir) = std::env::var("PHAI_REPAIR_OUT") {
        std::fs::write(format!("{dir}/{}.{what}", name.replace([' ', ':', '/', '\''], "-")), bytes(d)).unwrap();
    }
}

/// Repaired: nothing wrong, no mark, every file as it was, and the disk is written on again. [`keep`] keeps it for
/// `e2fsck -fn`, the independent checker.
fn whole(name: &str, d: &mut MemDevice, files: &Tree) {
    keep(name, "img", d);
    assert!(tree(d) == *files, "{name}: the files are not what they were");
    nobody_waits(name, d);
    let mut fs = Fs::mount(&mut *d, opts()).unwrap();
    assert_eq!(fs.read_only_reason(), None, "{name}");
    let r = fs.check().unwrap();
    assert!(r.is_clean(), "{name}: {:#?}", r.problems);
    let i = fs.create(ROOT_INO, b"after", 0o644, 0, 0).unwrap();
    fs.write(i, 0, &[9; 5000]).unwrap();
    fs.unlink(ROOT_INO, b"after").unwrap();
    fs.sync().unwrap();
    assert!(fs.check().unwrap().is_clean(), "{name}: after a change");
}

type Hurt = (&'static str, &'static dyn Fn(&mut Fs<MemDevice>) -> Result<()>);

fn with_inode(fs: &mut Fs<MemDevice>, path: &str, f: impl Fn(&mut Inode)) -> Result<()> {
    let ino = named(fs, path);
    let mut i = fs.read_inode(ino)?;
    f(&mut i);
    fs.write_inode(&mut i)
}
fn first_block(fs: &mut Fs<MemDevice>, path: &str) -> u64 {
    let ino = named(fs, path);
    let i = fs.read_inode(ino).unwrap();
    fs.dir_pblk(&i, 0).unwrap()
}
fn bit(fs: &mut Fs<MemDevice>, inode: bool, n: u64, on: bool) -> Result<()> {
    let (g, k) = if inode {
        ((n as u32 - 1) / fs.sb.ipg, (n as u32 - 1) % fs.sb.ipg)
    } else {
        let g = fs.sb.group_of(n);
        (g, (n - fs.sb.group_start(g)) as u32)
    };
    let b = if inode { fs.inode_bitmap(g)? } else { fs.block_bitmap(g)? };
    fs.gd_mut(g)?;
    let b = fs.meta_mut(b)?;
    if on { set_bit(b, k as usize) } else { clear_bit(b, k as usize) }
    Ok(())
}
/// Where the record of `name` is in the first block of directory `dir`.
fn record(fs: &mut Fs<MemDevice>, dir: &str, name: &[u8]) -> (Inode, u64, usize) {
    let ino = if dir.is_empty() { ROOT_INO } else { named(fs, dir) };
    let i = fs.read_inode(ino).unwrap();
    let p = fs.dir_pblk(&i, 0).unwrap();
    let b = fs.meta(p).unwrap().to_vec();
    let limit = fs.dir_limit(&i, 0, &b).unwrap().unwrap();
    let recs = crate::dir::records(&b, limit, true, fs.sb.inodes).unwrap();
    let r = recs.iter().find(|r| r.ino != 0 && &b[r.off + 8..r.off + 8 + r.name_len] == name).unwrap();
    (i, p, r.off)
}
fn patch(fs: &mut Fs<MemDevice>, dir: &str, name: &[u8], ino: Option<u32>, ft: Option<u8>) -> Result<()> {
    let (i, p, off) = record(fs, dir, name);
    let b = fs.meta_mut(p)?;
    if let Some(x) = ino {
        p32(b, off, x);
    }
    if let Some(x) = ft {
        p8(b, off + 7, x);
    }
    if fs.sb.meta_csum() {
        if i.flags() & FL_INDEX != 0 {
            return fs.dx_reseal_root(&i);
        }
        let seed = i.csum_seed(fs.sb.seed);
        crate::dir::seal_block(fs.meta_mut(p)?, seed);
    }
    Ok(())
}
/// Takes a file's name away and nothing else, and its links when `gone`.
fn nameless(fs: &mut Fs<MemDevice>, gone: bool) -> Result<u32> {
    let mut d = fs.read_inode(ROOT_INO)?;
    let (ino, _) = fs.dir_remove(&mut d, b"others")?;
    fs.write_inode(&mut d)?;
    if gone {
        let mut i = fs.read_inode(ino)?;
        i.set_links(0);
        fs.write_inode(&mut i)?;
    }
    Ok(ino)
}
fn orphan_file_block(fs: &mut Fs<MemDevice>, f: impl Fn(&mut [u8]), seal: bool) -> Result<()> {
    if !fs.uses_orphan_file() {
        p32(fs.sb_mut()?, S_LAST_ORPHAN, 77_777);
        return Ok(());
    }
    let of = fs.read_inode(fs.sb.orphan_file_inum)?;
    let p = fs.dir_pblk(&of, 0)?;
    let mut b = fs.meta(p)?.to_vec();
    f(&mut b);
    if seal {
        fs.orphan_block_seal(&mut b, &of, p);
    }
    fs.meta_mut(p)?.copy_from_slice(&b);
    Ok(())
}

/// Gives one of the file system's own inodes blocks by the old map: `direct`, and one of numbers, `more`.
fn own_blocks(fs: &mut Fs<MemDevice>, ino: u32, direct: &[u32], more: u32) -> Result<()> {
    let (blk, off) = fs.inode_loc(ino)?;
    // Never written, it has no checksum yet.
    fs.meta_mut(blk)?[off..off + 128].fill(0);
    let len = fs.sb.isz as usize;
    let mut i = Inode { ino, raw: fs.meta(blk)?[off..off + len].to_vec() };
    for (k, b) in direct.iter().enumerate() {
        p32(i.i_block_mut(), k * 4, *b);
    }
    p32(i.i_block_mut(), 48, more);
    fs.write_inode(&mut i)
}

/// What a repair mends.
const MENDED: &[Hurt] = &[
    ("nothing but the mark", &|_| Ok(())),
    ("free blocks in the super block", &|fs| { p32(fs.sb_mut()?, S_FREE_BLOCKS_LO, 5); Ok(()) }),
    ("free inodes in the super block", &|fs| { p32(fs.sb_mut()?, S_FREE_INODES, 0); Ok(()) }),
    ("a group's counts", &|fs| {
        let big = fs.sb.desc_size >= 64;
        let d = fs.gd_mut(0)?;
        gd_set_free_blocks(d, big, 3);
        gd_set_free_inodes(d, big, 1);
        gd_set_used_dirs(d, big, 100);
        Ok(())
    }),
    ("counts past what a group has", &|fs| {
        let big = fs.sb.desc_size >= 64;
        gd_set_free_blocks(fs.gd_mut(0)?, big, 60_000);
        Ok(())
    }),
    ("an inode past the used part of its table", &|fs| {
        let (big, ipg) = (fs.sb.desc_size >= 64, fs.sb.ipg);
        gd_set_itable_unused(fs.gd_mut(0)?, big, ipg - 20);
        Ok(())
    }),
    ("blocks nobody has", &|fs| {
        let last = fs.sb.blocks - 9;
        (0..8).try_for_each(|k| bit(fs, false, last + k, true))
    }),
    ("a file's blocks free in the bitmap", &|fs| {
        let p = first_block(fs, "a/b/f");
        bit(fs, false, p, false)
    }),
    ("the file system's own blocks free in the bitmap", &|fs| {
        let b = fs.gd(0)?.it;
        bit(fs, false, b, false)?;
        bit(fs, false, fs.sb.sb_blk.max(1), false)
    }),
    ("the journal free in the bitmap", &|fs| {
        let (&s, _) = fs.journal_blocks.iter().next().unwrap();
        bit(fs, false, s + 5, false)
    }),
    ("a file free in the bitmap", &|fs| {
        let i = named(fs, "a/b/f");
        bit(fs, true, i as u64, false)
    }),
    ("the journal's inode free in the bitmap", &|fs| bit(fs, true, 8, false)),
    ("an inode nobody has in the bitmap", &|fs| {
        let i = fs.sb.ipg as u64 - 3;
        bit(fs, true, i, true)
    }),
    ("the padding of the bitmaps", &|fs| {
        let ib = fs.inode_bitmap(0)?;
        let last = fs.sb.groups - 1;
        let bb = fs.block_bitmap(last)?;
        for g in [0, last] {
            fs.gd_mut(g)?;
        }
        for b in [ib, bb] {
            *fs.meta_mut(b)?.last_mut().unwrap() = 0;
        }
        Ok(())
    }),
    ("a file's count of blocks", &|fs| with_inode(fs, "pieces", |i| i.set_sectors(2, 1024))),
    ("a file's links", &|fs| with_inode(fs, "a/b/f", |i| i.set_links(1))),
    ("a directory's links", &|fs| with_inode(fs, "a", |i| i.set_links(9))),
    ("the root's links", &|fs| {
        let mut i = fs.read_inode(ROOT_INO)?;
        i.set_links(2);
        fs.write_inode(&mut i)
    }),
    ("a time of deletion on a file that is there", &|fs| with_inode(fs, "a/b/f", |i| i.set_dtime(1_700_000_000))),
    ("the kind in a name", &|fs| patch(fs, "a/b", b"f", None, Some(2)).and_then(|()| patch(fs, "a", b"b", None, Some(0)))),
    ("a directory that is not itself", &|fs| {
        // Without checksums another directory there would be a guess.
        let i = if fs.sb.meta_csum() { ROOT_INO } else { named(fs, "a/b/f") };
        patch(fs, "a/b", b".", Some(i), None)
    }),
    ("bad blocks, free in the bitmap", &|fs| {
        let last = fs.sb.blocks as u32 - 1;
        own_blocks(fs, 1, &[last, last - 3], last - 7)?;
        let b = fs.cache.zeroed(last as u64 - 7)?;
        p32(b, 0, last - 20);
        p32(b, 40, last - 21);
        Ok(())
    }),
    ("a directory in another than it says", &|fs| patch(fs, "a/b/c", b"..", Some(ROOT_INO), None)),
    ("a hashed directory in another than it says", &|fs| {
        let a = named(fs, "a");
        patch(fs, "h", b"..", Some(a), None)
    }),
    ("the root in another", &|fs| {
        let a = named(fs, "a");
        patch(fs, "", b"..", Some(a), None)
    }),
    ("how many share an attribute block", &|fs| {
        let i = named(fs, "s/x1");
        let blk = fs.read_inode(i)?.file_acl();
        let mut b = fs.xattr_block(blk)?;
        assert_eq!(g32(&b, 4), 3);
        p32(&mut b, 4, 9);
        fs.xattr_block_set(blk, b)
    }),
    ("the root of a hash index", &|fs| {
        let p = first_block(fs, "h");
        fs.meta_mut(p)?[0x1E] = 9;
        Ok(())
    }),
    ("the order of a hash index", &|fs| {
        let p = first_block(fs, "h");
        let b = fs.meta_mut(p)?;
        let (x, y) = (g32(b, 0x24), g32(b, 0x2C));
        p32(b, 0x24, y);
        p32(b, 0x2C, x);
        Ok(())
    }),
    ("the checksum of a hash index", &|fs| {
        let p = first_block(fs, "h");
        let b = fs.meta_mut(p)?;
        let h = g32(b, 0x28);
        // Without checksums: a hash that is not the leaf's.
        p32(b, 0x28, h + 2);
        Ok(())
    }),
    ("a hash index with little room for names", &|fs| {
        let p = first_block(fs, "large");
        fs.meta_mut(p)?[0x1E] = 9;
        Ok(())
    }),
    ("an orphan's list that leads nowhere", &|fs| orphan_file_block(fs, |b| p32(b, 0, 77_777), true)),
    ("orphans whose list is broken", &|fs| {
        let ino = nameless(fs, true)?;
        orphan_file_block(fs, |b| { p32(b, 0, ino); p32(b, 8, 3); b[b.len() - 8] = 0 }, false)
    }),
    ("an orphan on no list", &|fs| nameless(fs, true).map(|_| ())),
    ("the list of an orphan that is a directory", &|fs| {
        let c = named(fs, "a/empty");
        if !fs.uses_orphan_file() {
            // It ends in itself.
            p32(fs.sb_mut()?, S_LAST_ORPHAN, c);
            let mut i = fs.read_inode(c)?;
            i.set_dtime(c);
            return fs.write_inode(&mut i);
        }
        orphan_file_block(fs, |b| { p32(b, 4, c); p32(b, 40, c) }, true)
    }),
];

/// Files that the damage itself lost: what was removed on purpose.
fn files_after(name: &str, mut files: Tree) -> Tree {
    if name.starts_with("orphans whose") || name.starts_with("an orphan on no") {
        files.retain(|f| f.0 != b"/others");
    }
    files
}

#[test]
fn what_can_be_reckoned_is_mended() {
    for (kind, o) in kinds() {
        let clean = disk(&o);
        let files = tree(&clean);
        for (name, f) in MENDED {
            let name = &format!("{kind}: {name}");
            let mut d = hurt(&clean, f);
            keep(name, "hurt", &mut d);
            let r = Fs::mount(d.clone(), opts());
            assert!(r.is_err() || !r.unwrap().rw, "{name}: marked, and written on");
            let r = repair(&mut d).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert!(r.is_whole(), "{name}: {r:#?}");
            assert_eq!(r.found.is_clean(), name.ends_with("mark"), "{name}");
            if name.contains("bad blocks") {
                let mut fs = Fs::open_for(d.clone(), opts(), Open::Look).unwrap();
                for k in [1, 4, 8, 21, 22] {
                    let b = fs.sb.blocks - k;
                    let g = fs.sb.group_of(b);
                    let (bb, at) = (fs.block_bitmap(g).unwrap(), (b - fs.sb.group_start(g)) as usize);
                    assert!(get_bit(fs.meta(bb).unwrap(), at), "{name}: {k} from the end");
                }
            }
            whole(name, &mut d, &files_after(name.split_once(": ").unwrap().1, files.clone()));
        }
    }
}

/// What a repair would have to guess at.
const LEFT: &[Hurt] = &[
    ("a block two files have", &|fs| {
        let p = first_block(fs, "a/b/f");
        with_inode(fs, "s/x1", |i| {
            root_bytes(i.i_block_mut(), &[Ext { l: 0, len: 1, p, unwritten: false }]);
            i.add_blocks(1, 1024);
        })
    }),
    ("a file with the journal's blocks", &|fs| {
        let (&p, _) = fs.journal_blocks.iter().next().unwrap();
        with_inode(fs, "s/x1", |i| root_bytes(i.i_block_mut(), &[Ext { l: 0, len: 1, p, unwritten: false }]))
    }),
    ("extents that are none", &|fs| with_inode(fs, "a/b/f", |i| i.i_block_mut()[0] = 0)),
    ("a file from before extents", &|fs| with_inode(fs, "a/b/f", |i| i.set_flags(i.flags() & !FL_EXTENTS))),
    ("a long link from before extents", &|fs| with_inode(fs, "to", |i| i.set_flags(i.flags() & !FL_EXTENTS))),
    ("a name for a free inode", &|fs| {
        let i = named(fs, "a/b/f");
        let mut n = fs.read_inode(i)?;
        n.raw[I_MODE..I_MODE + 2].fill(0);
        fs.write_inode(&mut n)
    }),
    ("a name for a file that was deleted", &|fs| with_inode(fs, "a/b/f", |i| i.set_links(0))),
    ("a name for the journal", &|fs| patch(fs, "a/b", b"f", Some(8), None)),
    ("a file without a name", &|fs| nameless(fs, false).map(|_| ())),
    ("a directory with two names", &|fs| {
        let c = named(fs, "a/b/c");
        patch(fs, "a", b"empty", Some(c), None)
    }),
    ("directories in each other", &|fs| {
        // a holds b, and b's c is a: the root's a is put on c instead.
        let (a, c) = (named(fs, "a"), named(fs, "a/b/c"));
        patch(fs, "", b"a", Some(c), None)?;
        patch(fs, "a/b", b"c", Some(a), None)
    }),
    ("a directory without its beginning", &|fs| {
        let (i, p, _) = record(fs, "a/b", b"f");
        let b = fs.meta_mut(p)?;
        b[8] = b'x';
        if fs.sb.meta_csum() {
            let seed = i.csum_seed(fs.sb.seed);
            crate::dir::seal_block(fs.meta_mut(p)?, seed);
        }
        Ok(())
    }),
    ("the first block of another directory", &|fs| {
        // All its names are files' second ones, and what was there was empty: only `.` tells of it.
        let b = first_block(fs, "s");
        let b = fs.meta(b)?.to_vec();
        let p = first_block(fs, "a/empty");
        fs.meta_mut(p)?.copy_from_slice(&b);
        Ok(())
    }),
    ("blocks of an inode nobody knows", &|fs| own_blocks(fs, 5, &[fs.sb.blocks as u32 - 1], 0)),
    ("a bad block outside the disk", &|fs| own_blocks(fs, 1, &[fs.sb.blocks as u32], 0)),
    ("a bad block that is a file's", &|fs| {
        let p = first_block(fs, "a/b/f");
        own_blocks(fs, 1, &[p as u32], 0)
    }),
    ("bad blocks' numbers in themselves", &|fs| {
        let p = fs.sb.blocks as u32 - 1;
        own_blocks(fs, 1, &[], p)?;
        p32(fs.cache.zeroed(p as u64)?, 0, p);
        Ok(())
    }),
    ("a name twice", &|fs| {
        let (i, p, off) = record(fs, "a", b"b");
        let b = fs.meta_mut(p)?;
        // The name after it, `empty`, becomes `b` too.
        let last = off + g16(b, off + 4) as usize;
        p8(b, last + 6, 1);
        b[last + 8] = b'b';
        if fs.sb.meta_csum() {
            let seed = i.csum_seed(fs.sb.seed);
            crate::dir::seal_block(fs.meta_mut(p)?, seed);
        }
        Ok(())
    }),
    ("attributes that are none", &|fs| {
        let i = named(fs, "s/x1");
        let blk = fs.read_inode(i)?.file_acl();
        let mut b = fs.xattr_block(blk)?;
        b[32 + 12] ^= 1;
        fs.xattr_block_set(blk, b)
    }),
    ("more blocks than there are", &|fs| {
        let half = fs.sb.blocks as u32 / 2;
        let e = move |k| Ext { l: k * half, len: half, p: half as u64, unwritten: false };
        with_inode(fs, "s/x1", |i| root_bytes(i.i_block_mut(), &[e(0), e(1), e(2), e(3)]))
    }),
];

#[test]
fn what_would_be_a_guess_is_told_and_left() {
    for (kind, o) in kinds() {
        let clean = disk(&o);
        for (name, f) in LEFT {
            // With something wrong that could be mended: nothing is written all the same.
            let mut d = hurt(&clean, &|fs| f(fs).and_then(|()| { p32(fs.sb_mut()?, S_FREE_INODES, 0); Ok(()) }));
            let before = bytes(&mut d);
            let r = repair(&mut d).unwrap_or_else(|e| panic!("{kind}: {name}: {e:?}"));
            assert!(r.found.beyond > 0 && r.left.is_none() && r.refused.is_none(), "{kind}: {name}: {r:#?}");
            assert!(bytes(&mut d) == before, "{kind}: {name}: the disk was written");
            assert!(!Fs::mount(d, opts()).unwrap().rw);
        }
    }
}

/// Bytes wrong under a checksum.
#[test]
fn a_checksum_is_mended_only_over_what_is_known_from_elsewhere() {
    let clean = disk(&kinds()[0].1);
    let files = tree(&clean);
    let mut fs = Fs::mount(clean.clone(), MountOptions { read_only: true, ..opts() }).unwrap();
    let bs = fs.sb.bs as u64;
    let gd = |g: u32, at: usize, fs: &Fs<MemDevice>| { let (b, o) = fs.sb.gd_loc(g); b * bs + (o + at) as u64 };
    let f = named(&mut fs, "a/b/f");
    let (iblk, ioff) = fs.inode_loc(f).unwrap();
    let dir = first_block(&mut fs, "a/b");
    let gi = fs.gd(0).unwrap();
    let cases = [
        ("a descriptor's checksum", gd(0, BG_CHECKSUM, &fs), true),
        ("a descriptor's flags", gd(1, BG_FLAGS, &fs), true),
        ("a descriptor's counts", gd(2, BG_FREE_BLOCKS_LO + 1, &fs), true),
        ("a block bitmap", gi.bb * bs + 1000, true),
        ("an inode bitmap", gi.ib * bs + 9, true),
        ("a bitmap's checksum", gd(0, BG_INODE_BITMAP_CSUM_LO, &fs), true),
        ("an inode", iblk * bs + ioff as u64 + 0x10, false),
        ("a directory", dir * bs + 50, false),
        ("where a descriptor's bitmap is", gd(1, BG_BLOCK_BITMAP_LO, &fs), false),
    ];
    for (name, at, mends) in cases {
        for flip in [0x01, 0x40, 0xff] {
            let mut d = clean.clone();
            let mut b = [0];
            d.read_at(at, &mut b).unwrap();
            d.write_at(at, &[b[0] ^ flip]).unwrap();
            let before = bytes(&mut d);
            match repair(&mut d) {
                Ok(r) if mends => {
                    assert!(r.is_whole(), "{name}: {r:#?}");
                    whole(name, &mut d, &files);
                }
                Ok(r) => assert!(r.found.beyond > 0 && r.left.is_none(), "{name}: {r:#?}"),
                Err(e) => assert!(!mends, "{name} {flip}: {e:?}"),
            }
            assert!(mends || bytes(&mut d) == before, "{name}: written");
        }
    }
}

/// Many things wrong at once are mended in one repair.
fn hurt_much(clean: &MemDevice) -> MemDevice {
    let of = |n: &str| MENDED.iter().find(|h| h.0 == n).unwrap().1;
    let names = [
        "free blocks in the super block",
        "a group's counts",
        "blocks nobody has",
        "a file's blocks free in the bitmap",
        "a file free in the bitmap",
        "a file's count of blocks",
        "a file's links",
        "a directory's links",
        "a directory in another than it says",
        "a hashed directory in another than it says",
        "the kind in a name",
        "how many share an attribute block",
        "the order of a hash index",
        "orphans whose list is broken",
        "bad blocks, free in the bitmap",
    ];
    hurt(clean, &|fs| names.iter().try_for_each(|n| of(n)(fs)))
}

/// Keeps every write, and where it was flushed.
struct Log {
    d: MemDevice,
    log: Vec<Option<(u64, Vec<u8>)>>,
}
impl BlockDevice for Log {
    fn size(&self) -> u64 {
        self.d.size()
    }
    fn read_at(&mut self, off: u64, b: &mut [u8]) -> core::result::Result<(), IoError> {
        self.d.read_at(off, b)
    }
    fn write_at(&mut self, off: u64, b: &[u8]) -> core::result::Result<(), IoError> {
        self.log.push(Some((off, b.to_vec())));
        self.d.write_at(off, b)
    }
    fn flush(&mut self) -> core::result::Result<(), IoError> {
        self.log.push(None);
        Ok(())
    }
}

/// The power goes at every write of a repair, and of what was not flushed any part is there: the disk is still marked or whole,
/// nothing in it became a guess, and a repair begun again ends it with every file as it was.
#[test]
fn a_power_cut_at_any_write_leaves_it_no_worse() {
    for (kind, o) in kinds() {
        let clean = disk(&o);
        let hurt = hurt_much(&clean);
        let files = files_after("an orphan on no list", tree(&clean));
        let mut l = Log { d: hurt.clone(), log: Vec::new() };
        let r = repair(&mut l).unwrap();
        assert!(r.is_whole(), "{kind}: {r:#?}");
        whole(&format!("{kind}: all at once"), &mut l.d, &files);
        println!("{kind}: {} found, {} writes and flushes", r.found.mendable, l.log.len());
        let mut x = 0x9E37_79B9u64;
        let mut durable = hurt.clone();
        let mut open: Vec<&(u64, Vec<u8>)> = Vec::new();
        let mut cuts = 0;
        let mut seen = BTreeMap::new();
        for e in &l.log {
            // All of the last ones, none of them is the cut before; and a part of them, any.
            for part in 0..2 {
                let mut d = durable.clone();
                for w in &open {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    if part == 0 || x & 1 == 0 {
                        d.write_at(w.0, &w.1).unwrap();
                    }
                }
                let marked = Fs::mount(d.clone(), opts()).unwrap().read_only_reason();
                *seen.entry(marked).or_insert(0) += 1;
                let r = repair(&mut d).unwrap();
                assert!(r.is_whole(), "{kind}: cut {cuts}: {r:#?}");
                assert!(marked.is_some() || r.found.is_clean(), "{kind}: cut {cuts}: broken and not marked: {:#?}", r.found.problems);
                assert!(tree(&d) == files, "{kind}: cut {cuts}: the files are not what they were");
                cuts += 1;
            }
            match e {
                Some(w) => open.push(w),
                None => open.drain(..).for_each(|w| durable.write_at(w.0, &w.1).unwrap()),
            }
        }
        println!("{kind}: {cuts} cuts, {seen:?}");
    }
}

/// Whole but for the mark, with a deleted file and one being cut short on the list as they should be: both are finished. And a
/// link, a directory and a hashed one on it, which nothing cuts short, only leave it.
#[test]
fn a_repair_leaves_no_orphan_waiting() {
    for (kind, o) in kinds() {
        let clean = disk(&o);
        for more in [false, true] {
            let mut d = hurt(&clean, &|fs| {
                let gone = nameless(fs, true)?;
                with_inode(fs, "pieces", |i| i.set_size(10))?;
                let mut all = vec![gone, named(fs, "pieces")];
                if more {
                    all.extend(["to", "a/empty", "h"].map(|n| named(fs, n)));
                }
                if fs.uses_orphan_file() {
                    let sb = fs.sb_mut()?;
                    let ro = g32(sb, S_FEATURE_RO_COMPAT) | feat::RO_ORPHAN_PRESENT;
                    p32(sb, S_FEATURE_RO_COMPAT, ro);
                    return orphan_file_block(fs, |b| all.iter().enumerate().for_each(|(k, &i)| p32(b, k * 12, i)), true);
                }
                p32(fs.sb_mut()?, S_LAST_ORPHAN, all[0]);
                for (k, &ino) in all.iter().enumerate() {
                    let mut i = fs.read_inode(ino)?;
                    i.set_dtime(all.get(k + 1).copied().unwrap_or(0));
                    fs.write_inode(&mut i)?;
                }
                Ok(())
            });
            let name = format!("{kind}: orphans on the list{}", if more { ", and others" } else { "" });
            keep(&name, "hurt", &mut d);
            let r = repair(&mut d).unwrap();
            assert!(r.is_whole(), "{name}: {r:#?}");
            assert_eq!(r.found.is_clean(), !more, "{name}: {:#?}", r.found.problems);
            keep(&name, "img", &mut d);
            nobody_waits(&name, &d);
            let mut fs = Fs::mount(d, opts()).unwrap();
            assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (None, 0), "{name}");
            assert!(fs.lookup(ROOT_INO, b"others").is_err());
            let p = named(&mut fs, "pieces");
            let i = fs.read_inode(p).unwrap();
            assert!(i.size() == 10 && !fs.blocks_past_end(&i).unwrap(), "{name}");
            for n in ["to", "a/empty", "h/in"] {
                named(&mut fs, n);
            }
            assert!(fs.check().unwrap().is_clean(), "{name}");
        }
    }
}

/// Nothing is given back on a disk whose mending failed (review L59).
#[test]
fn no_orphan_is_finished_when_the_mending_failed() {
    for (kind, o) in kinds() {
        let mut d = hurt(&disk(&o), &|fs| {
            let gone = nameless(fs, true)?;
            with_inode(fs, "a/b/f", |i| i.set_links(9))?;
            if fs.uses_orphan_file() {
                let sb = fs.sb_mut()?;
                let ro = g32(sb, S_FEATURE_RO_COMPAT) | feat::RO_ORPHAN_PRESENT;
                p32(sb, S_FEATURE_RO_COMPAT, ro);
                return orphan_file_block(fs, |b| p32(b, 0, gone), true);
            }
            p32(fs.sb_mut()?, S_LAST_ORPHAN, gone);
            Ok(())
        });
        crate::check::MENDS_FAIL.set(true);
        let r = repair(&mut d);
        crate::check::MENDS_FAIL.set(false);
        assert!(r.is_ok(), "{kind}: {r:?}");
        let mut fs = Fs::open_for(d.clone(), opts(), Open::Look).unwrap();
        let sb = fs.sb_bytes().unwrap();
        assert!(g32(sb, S_LAST_ORPHAN) != 0 || g32(sb, S_FEATURE_RO_COMPAT) & feat::RO_ORPHAN_PRESENT != 0, "{kind}: finished");
        drop(fs);
        assert!(repair(&mut d).unwrap().is_whole(), "{kind}");
        nobody_waits(kind, &d);
    }
}

/// Two files were being cut short when the power went, and what names them is broken: it stays so until both are cut, for a repair
/// that is cut off too.
#[test]
fn files_cut_short_are_found_after_any_cut() {
    for (kind, o) in kinds() {
        let hurt = hurt(&disk(&o), &|fs| {
            for f in ["pieces", "a/b/f"] {
                with_inode(fs, f, |i| i.set_size(10))?;
            }
            let (p, f) = (named(fs, "pieces"), named(fs, "a/b/f"));
            if !fs.uses_orphan_file() {
                // The first is on it, and leads nowhere.
                with_inode(fs, "pieces", |i| i.set_dtime(77_777))?;
                p32(fs.sb_mut()?, S_LAST_ORPHAN, p);
                return Ok(());
            }
            orphan_file_block(fs, |b| { p32(b, 0, p); p32(b, 8, 77_777); p32(b, 16, f + 70_000) }, true)
        });
        let mut l = Log { d: hurt.clone(), log: Vec::new() };
        assert!(repair(&mut l).unwrap().is_whole(), "{kind}");
        let mut d = hurt;
        let mut cuts = 0;
        for e in l.log.iter().map(Some).chain([None]) {
            let mut c = d.clone();
            let r = repair(&mut c).unwrap();
            assert!(r.is_whole(), "{kind}: cut {cuts}: {r:#?}");
            // A mount finishes the one that is still an orphan.
            let mut fs = Fs::mount(c, opts()).unwrap();
            for f in ["pieces", "a/b/f"] {
                let ino = named(&mut fs, f);
                let i = fs.read_inode(ino).unwrap();
                assert!(!fs.blocks_past_end(&i).unwrap(), "{kind}: cut {cuts}: {f}");
            }
            cuts += 1;
            if let Some(Some((at, b))) = e {
                d.write_at(*at, b).unwrap();
            }
        }
        println!("{kind}: {cuts} cuts");
    }
}

/// The marks: of the journal alone, of both, and with a journal that still has to be replayed.
#[test]
fn the_marks_go_only_from_a_whole_disk() {
    for (kind, o) in kinds() {
        let clean = disk(&o);
        let mut fs = Fs::mount(clean.clone(), opts()).unwrap();
        let g = fs.create(ROOT_INO, b"last", 0o644, 0, 0).unwrap();
        fs.write(g, 0, b"in the journal").unwrap();
        fs.sync().unwrap();
        let j = fs.journal.as_mut().unwrap();
        j.give_up();
        j.stop(&mut fs.dev).unwrap();
        let sb = fs.sb_mut().unwrap();
        sb[S_ERROR_LOG].fill(7);
        fs.write_dirty_home().unwrap();
        let mut d = fs.into_device();
        let files = tree(&d);
        assert_eq!(Fs::mount(d.clone(), opts()).unwrap().read_only_reason(), Some("the journal is marked as having errors"));
        let mut marked = Fs::mount(clean.clone(), opts()).unwrap();
        marked.create(ROOT_INO, b"lost", 0o644, 0, 0).unwrap();
        marked.sync().unwrap();
        assert!(marked.mark_errors());
        let mut m = marked.into_device();
        let after = tree(&m);
        for (what, d, files) in [("journal", &mut d, files), ("marked in use", &mut m, after)] {
            let r = repair(d).unwrap();
            assert!(r.is_whole() && r.found.is_clean(), "{kind}: {what}: {r:#?}");
            let mut sb = [0; 1024];
            d.read_at(1024, &mut sb).unwrap();
            assert!(sb[S_ERROR_LOG].iter().all(|&b| b == 0) && g16(&sb, S_STATE) == 1);
            whole(&format!("{kind}: {what}"), d, &files);
        }
    }
}

#[test]
fn a_disk_nobody_may_write_is_only_looked_at() {
    let mut d = hurt(&disk(&kinds()[1].1), &|fs| {
        let sb = fs.sb_mut()?;
        let ro = g32(sb, S_FEATURE_RO_COMPAT);
        p32(sb, S_FEATURE_RO_COMPAT, ro | 0x100);
        p32(sb, S_FREE_INODES, 0);
        Ok(())
    });
    let before = bytes(&mut d);
    let r = repair(&mut d).unwrap();
    assert_eq!((r.refused, r.found.mendable, r.left.is_none()), (Some("a ro_compat feature this kernel does not keep"), 1, true));
    assert_eq!(Fs::repair(&mut d, opts(), CHECK_MEMORY_LEAST - 1, &mut |_| {}).map(|_| ()), Err(Error::NoMemory));
    assert!(bytes(&mut d) == before);
}

/// Bytes changed anywhere: a repair ends, writes nothing or leaves a whole disk.
#[test]
fn any_disk_is_repaired_or_left() {
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
    let (mut mended, mut left, mut refused) = (0, 0, 0);
    for (kind, o) in kinds() {
        let clean = hurt_much(&disk(&o));
        // Where the disk holds something, the journal's inside apart.
        let mut fs = Fs::open_for(clean.clone(), opts(), Open::Look).unwrap();
        let bs = fs.sb.bs as u64;
        let mut places: Vec<u64> = (0..fs.sb.blocks)
            .filter(|&b| !fs.in_journal(b) && fs.meta(b).is_ok_and(|b| b.iter().any(|&x| x != 0)))
            .collect();
        places.extend(fs.journal_blocks.keys());
        for round in 0..rounds {
            let mut d = clean.clone();
            for _ in 0..1 + next(4) {
                let at = places[next(places.len() as u64) as usize] * bs + next(bs) / [1, 16][next(2) as usize];
                d.write_at(at, &[[0, 1, 0xff, next(256) as u8][next(4) as usize]]).unwrap();
            }
            let before = bytes(&mut d);
            match repair(&mut d) {
                Ok(r) if r.is_whole() => {
                    mended += 1;
                    let mut fs = Fs::mount(d, opts()).unwrap();
                    assert_eq!(fs.read_only_reason(), None, "{kind} {round}");
                    assert!(fs.check().unwrap().is_clean(), "{kind} {round}");
                    fs.snapshot().unwrap();
                }
                Ok(r) if r.left.is_none() => {
                    left += 1;
                    assert!(bytes(&mut d) == before, "{kind} {round}: written");
                }
                Ok(r) => {
                    println!("{kind} {round}: not whole after mending: {r:#?}");
                    panic!("{kind} {round}: what was sure was not");
                }
                Err(_) => {
                    refused += 1;
                    assert!(bytes(&mut d) == before, "{kind} {round}: written, then an error");
                }
            }
        }
    }
    println!("{mended} mended, {left} left, {refused} refused");
}
