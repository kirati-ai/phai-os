//! The kernel's messages built by hand from linux/fuse.h's structs, and what is answered.

use super::*;
use crate::proto::*;

/// A file system in memory; a listing comes 3 entries a page, as a far side's pages would.
#[derive(Default)]
struct Mem {
    files: std::collections::BTreeMap<String, (Attr, Vec<u8>)>,
    reads: usize,
    writes: usize,
}

impl Mem {
    fn with(paths: &[(&str, &[u8])], dirs: &[&str]) -> Mem {
        let mut m = Mem::default();
        m.files.insert(String::new(), (Attr { dir: true, mode: 0o755, ..Default::default() }, vec![]));
        for d in dirs {
            m.files.insert(d.to_string(), (Attr { dir: true, mode: 0o755, mtime: 100, ..Default::default() }, vec![]));
        }
        for (p, data) in paths {
            m.files.insert(p.to_string(), (Attr { dir: false, size: data.len() as u64, mtime: 1_800_000_000, mode: 0o644 }, data.to_vec()));
        }
        m
    }
    fn parent_ok(&self, p: &str) -> Result<(), i32> {
        let parent = p.rsplit_once('/').map(|x| x.0).unwrap_or("");
        match self.files.get(parent) {
            Some((a, _)) if a.dir => Ok(()),
            _ => Err(ENOENT),
        }
    }
}

impl PathFs for Mem {
    fn stat(&mut self, path: &str) -> Result<Attr, i32> {
        self.files.get(path).map(|f| f.0).ok_or(ENOENT)
    }
    fn list(&mut self, path: &str, from: u32) -> Result<(Vec<(String, Attr)>, bool), i32> {
        let below = if path.is_empty() { String::new() } else { format!("{path}/") };
        let all: Vec<(String, Attr)> = self.files.iter().filter(|(p, _)| !p.is_empty() && p.starts_with(&below) && !p[below.len()..].contains('/')).map(|(p, f)| (p[below.len()..].to_string(), f.0)).collect();
        let page: Vec<_> = all.iter().skip(from as usize).take(3).cloned().collect();
        Ok((page, (from as usize + 3) < all.len()))
    }
    fn read(&mut self, path: &str, at: u64, len: u32) -> Result<Vec<u8>, i32> {
        self.reads += 1;
        let d = &self.files.get(path).ok_or(ENOENT)?.1;
        let a = (at as usize).min(d.len());
        Ok(d[a..(a + len as usize).min(d.len())].to_vec())
    }
    fn write(&mut self, path: &str, at: u64, data: &[u8]) -> Result<u32, i32> {
        self.writes += 1;
        let f = self.files.get_mut(path).ok_or(ENOENT)?;
        let end = at as usize + data.len();
        if f.1.len() < end {
            f.1.resize(end, 0);
        }
        f.1[at as usize..end].copy_from_slice(data);
        f.0.size = f.1.len() as u64;
        Ok(data.len() as u32)
    }
    fn create(&mut self, path: &str, mode: u16) -> Result<(), i32> {
        self.parent_ok(path)?;
        if self.files.contains_key(path) {
            return Err(17);
        }
        self.files.insert(path.into(), (Attr { mode, ..Default::default() }, vec![]));
        Ok(())
    }
    fn mkdir(&mut self, path: &str, mode: u16) -> Result<(), i32> {
        self.parent_ok(path)?;
        self.files.insert(path.into(), (Attr { dir: true, mode, ..Default::default() }, vec![]));
        Ok(())
    }
    fn unlink(&mut self, path: &str) -> Result<(), i32> {
        self.files.remove(path).map(|_| ()).ok_or(ENOENT)
    }
    fn rmdir(&mut self, path: &str) -> Result<(), i32> {
        self.files.remove(path).map(|_| ()).ok_or(ENOENT)
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), i32> {
        let moved: Vec<String> = self.files.keys().filter(|p| *p == from || p.starts_with(&format!("{from}/"))).cloned().collect();
        if moved.is_empty() {
            return Err(ENOENT);
        }
        for p in moved {
            let f = self.files.remove(&p).unwrap();
            self.files.insert(format!("{to}{}", &p[from.len()..]), f);
        }
        Ok(())
    }
    fn truncate(&mut self, path: &str, size: u64) -> Result<(), i32> {
        let f = self.files.get_mut(path).ok_or(ENOENT)?;
        f.1.resize(size as usize, 0);
        f.0.size = size;
        Ok(())
    }
    fn touch(&mut self, path: &str, mtime: i64) -> Result<(), i32> {
        self.files.get_mut(path).ok_or(ENOENT)?.0.mtime = mtime;
        Ok(())
    }
}

/// A kernel message: fuse_in_header, then `body`.
fn msg(opcode: u32, unique: u64, nodeid: u64, body: &[u8]) -> Vec<u8> {
    let mut m = Vec::new();
    m.extend_from_slice(&((IN_HEADER + body.len()) as u32).to_le_bytes());
    m.extend_from_slice(&opcode.to_le_bytes());
    m.extend_from_slice(&unique.to_le_bytes());
    m.extend_from_slice(&nodeid.to_le_bytes());
    // uid, gid, pid, total_extlen, padding
    m.extend_from_slice(&1000u32.to_le_bytes());
    m.extend_from_slice(&1000u32.to_le_bytes());
    m.extend_from_slice(&42u32.to_le_bytes());
    m.extend_from_slice(&[0; 4]);
    m.extend_from_slice(body);
    m
}

fn words(v: &[u64]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}
fn w32(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}
fn name(n: &str) -> Vec<u8> {
    let mut b = n.as_bytes().to_vec();
    b.push(0);
    b
}

/// (error, body) of an answer, checking its header.
fn out(a: &[u8], unique: u64) -> (i32, Vec<u8>) {
    assert_eq!(u32::from_le_bytes(a[0..4].try_into().unwrap()) as usize, a.len(), "the length is the whole answer");
    assert_eq!(u64::from_le_bytes(a[8..16].try_into().unwrap()), unique);
    (i32::from_le_bytes(a[4..8].try_into().unwrap()), a[OUT_HEADER..].to_vec())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// fuse_init_in: major 7, minor 44 (Linux 6.18), readahead 128 KiB, BIG_WRITES and more offered.
fn init(s: &mut Server<Mem>) {
    let a = s.handle(&msg(INIT, 1, 0, &w32(&[7, 44, 131072, 0xffff_ffff, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]))).unwrap();
    let (e, b) = out(&a, 1);
    assert_eq!(e, 0);
    assert_eq!(b.len(), INIT_OUT);
    assert_eq!((u32_at(&b, 0), u32_at(&b, 4), u32_at(&b, 8), u32_at(&b, 12)), (7, 31, 131072, BIG_WRITES), "7.31, only what is taken");
    assert_eq!(u32_at(&b, 20), s.chunk, "max_write");
    assert_eq!(u32_at(&b, 24), 1_000_000_000, "time in whole seconds");
}

fn server(m: Mem) -> Server<Mem> {
    let mut s = Server::new(m, 1000, 1000, 4096);
    init(&mut s);
    s
}

/// LOOKUP of `n` under `parent`: (node, fuse_attr bytes).
fn lookup(s: &mut Server<Mem>, parent: u64, n: &str) -> Result<(u64, Vec<u8>), i32> {
    let (e, b) = out(&s.handle(&msg(LOOKUP, 9, parent, &name(n))).unwrap(), 9);
    if e != 0 {
        return Err(-e);
    }
    assert_eq!(b.len(), ENTRY_OUT);
    Ok((u64_at(&b, 0), b[40..].to_vec()))
}

#[test]
fn the_structs_are_their_size() {
    let a = FileAttr::default();
    assert_eq!(entry_out(2, &a, 1).len(), 128);
    assert_eq!(attr_out(&a, 1).len(), 104);
    assert_eq!(init_out(31, 0, 0, 4096).len(), 64);
    assert_eq!(statfs_out(4096, 1, 1).len(), 80);
    assert_eq!(open_out().len(), 16);
    assert_eq!(write_out(5).len(), 8);
    let mut o = vec![];
    assert_eq!(put_dirent(&mut o, 100, 1, 2, DT_REG, b"abc"), Some(32), "24 + 3, padded to 8");
    assert_eq!(o.len(), 32);
    assert_eq!(put_dirent(&mut o, 31, 1, 2, DT_REG, b"abc"), None, "no room: nothing written");
    assert_eq!(o.len(), 32);
    assert_eq!(answer(7, 2, &[]), [16, 0, 0, 0, 0xfe, 0xff, 0xff, 0xff, 7, 0, 0, 0, 0, 0, 0, 0], "minus ENOENT");
}

#[test]
fn messages_cut_short_or_with_extensions() {
    let m = msg(GETATTR, 3, 1, &[0; 16]);
    assert!(split(&m[..39]).is_none(), "shorter than the header");
    let mut long = m.clone();
    long[0] = 200;
    assert!(split(&long).is_none(), "longer than what was read");
    let mut ext = msg(GETATTR, 3, 1, &[0; 24]);
    ext[36] = 1;
    assert_eq!(split(&ext).unwrap().1.len(), 16, "an 8-byte extension cut off");
    ext[36] = 9;
    assert!(split(&ext).is_none(), "extensions longer than the message");
    let mut s = Server::new(Mem::with(&[], &[]), 1, 1, 4096);
    assert!(s.handle(&m[..20]).is_none());
}

#[test]
fn init_first_and_by_version() {
    let mut s = Server::new(Mem::with(&[], &[]), 1, 1, 4096);
    assert_eq!(out(&s.handle(&msg(GETATTR, 2, 1, &[0; 16])).unwrap(), 2).0, -EIO, "nothing before INIT");
    assert_eq!(out(&s.handle(&msg(INIT, 3, 0, &w32(&[6, 0, 0, 0]))).unwrap(), 3).0, -EPROTO);
    let (e, b) = out(&s.handle(&msg(INIT, 4, 0, &w32(&[8, 0, 0, 0]))).unwrap(), 4);
    assert_eq!((e, u32_at(&b, 0), s.ready), (0, 7, false), "a newer major: ours said, the kernel asks again");
    let (_, b) = out(&s.handle(&msg(INIT, 5, 0, &w32(&[7, 12, 0, 0]))).unwrap(), 5);
    assert_eq!((u32_at(&b, 4), s.ready), (12, true), "an older minor: the kernel's");
    assert_eq!(out(&s.handle(&msg(INIT, 6, 0, &w32(&[7]))).unwrap(), 6).0, -EIO, "cut short");
}

#[test]
fn looking_up_and_attributes() {
    let mut s = server(Mem::with(&[("งาน/สรุป.txt", b"hello")], &["งาน"]));
    let (dir, a) = lookup(&mut s, 1, "งาน").unwrap();
    assert!(dir >= 2);
    assert_eq!(u32_at(&a, 60) & 0o170000, S_IFDIR, "mode");
    let (file, a) = lookup(&mut s, dir, "สรุป.txt").unwrap();
    assert_eq!((u64_at(&a, 0), u64_at(&a, 8), u64_at(&a, 32)), (file, 5, 1_800_000_000), "ino, size, mtime");
    assert_eq!((u32_at(&a, 60), u32_at(&a, 64), u32_at(&a, 68), u32_at(&a, 72)), (S_IFREG | 0o644, 1, 1000, 1000), "mode, nlink, the person's");
    assert_eq!(lookup(&mut s, dir, "สรุป.txt").unwrap().0, file, "the same node again");
    assert_eq!(lookup(&mut s, dir, "ไม่มี").unwrap_err(), ENOENT);
    assert_eq!(lookup(&mut s, 999, "x").unwrap_err(), ENOENT, "a node never given");
    let (e, b) = out(&s.handle(&msg(GETATTR, 4, file, &[0; 16])).unwrap(), 4);
    assert_eq!((e, b.len(), u64_at(&b, 16 + 8)), (0, ATTR_OUT, 5));
    // a name that is not UTF-8, or too long
    let (e, _) = out(&s.handle(&msg(LOOKUP, 5, 1, &[0xff, 0xfe, 0])).unwrap(), 5);
    assert_eq!(e, -ENOENT);
    let (e, _) = out(&s.handle(&msg(LOOKUP, 6, 1, &name(&"ก".repeat(90)))).unwrap(), 6);
    assert_eq!(e, -ENAMETOOLONG, "270 bytes");
    let (e, _) = out(&s.handle(&msg(LOOKUP, 7, 1, b"no-nul")).unwrap(), 7);
    assert_eq!(e, -EINVAL);
}

#[test]
fn reading_and_writing_in_pieces() {
    let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let mut s = server(Mem::with(&[("a.bin", &data)], &[]));
    let (f, _) = lookup(&mut s, 1, "a.bin").unwrap();
    // fuse_read_in: fh, offset, size, read_flags, lock_owner, flags, padding
    let mut r = words(&[0, 500]);
    r.extend(w32(&[9000, 0]));
    r.extend(words(&[0]));
    r.extend(w32(&[0, 0]));
    let (e, b) = out(&s.handle(&msg(READ, 10, f, &r)).unwrap(), 10);
    assert_eq!((e, b.as_slice()), (0, &data[500..9500]));
    assert_eq!(s.fs.reads, 3, "4096-byte pieces");
    // past the end: what there is
    let mut r = words(&[0, 9990]);
    r.extend(w32(&[4096, 0]));
    r.extend(words(&[0]));
    r.extend(w32(&[0, 0]));
    assert_eq!(out(&s.handle(&msg(READ, 11, f, &r)).unwrap(), 11).1, &data[9990..]);
    // fuse_write_in, then the data
    let new: Vec<u8> = (0..10_000u32).map(|i| (i % 7) as u8).collect();
    let mut w = words(&[0, 100]);
    w.extend(w32(&[new.len() as u32, 0]));
    w.extend(words(&[0]));
    w.extend(w32(&[0, 0]));
    w.extend(&new);
    let (e, b) = out(&s.handle(&msg(WRITE, 12, f, &w)).unwrap(), 12);
    assert_eq!((e, u32_at(&b, 0)), (0, 10_000));
    assert_eq!(s.fs.writes, 3);
    assert_eq!(&s.fs.files["a.bin"].1[100..10_100], new.as_slice());
    assert_eq!(s.fs.files["a.bin"].1.len(), 10_100);
}

/// Every name of a folder, READDIR after READDIR from where the last one ended, `size` each.
fn names(s: &mut Server<Mem>, node: u64, size: u32) -> Vec<String> {
    let (mut offset, mut all) = (0u64, vec![]);
    for unique in 100.. {
        let mut r = words(&[0, offset]);
        r.extend(w32(&[size, 0]));
        r.extend(words(&[0]));
        r.extend(w32(&[0, 0]));
        let (e, b) = out(&s.handle(&msg(READDIR, unique, node, &r)).unwrap(), unique);
        assert_eq!(e, 0);
        assert!(b.len() <= size as usize);
        if b.is_empty() {
            return all;
        }
        let mut at = 0;
        while at < b.len() {
            let n = u32_at(&b, at + 16) as usize;
            all.push(String::from_utf8(b[at + 24..at + 24 + n].to_vec()).unwrap());
            offset = u64_at(&b, at + 8);
            at += (24 + n).next_multiple_of(8);
        }
    }
    unreachable!()
}

#[test]
fn listing_a_folder_in_pages() {
    let files: Vec<(String, Vec<u8>)> = (0..7).map(|i| (format!("d/ไฟล์{i}"), vec![])).collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, d)| (p.as_str(), d.as_slice())).collect();
    let mut s = server(Mem::with(&refs, &["d", "d/sub"]));
    let (d, _) = lookup(&mut s, 1, "d").unwrap();
    let want: Vec<String> = [".", ".."].iter().map(|x| x.to_string()).chain(["sub".to_string()]).chain((0..7).map(|i| format!("ไฟล์{i}"))).collect();
    let mut sorted = want.clone();
    sorted.sort();
    for size in [4096, 64, 40] {
        let mut got = names(&mut s, d, size);
        got.sort();
        assert_eq!(got, sorted, "{size}-byte answers: each name once");
    }
    assert_eq!(names(&mut s, 1, 4096), [".", "..", "d"], "the top");
}

#[test]
fn making_removing_renaming() {
    let mut s = server(Mem::with(&[("d/x/f", b"1")], &["d", "d/x"]));
    let (d, _) = lookup(&mut s, 1, "d").unwrap();
    let (x, _) = lookup(&mut s, d, "x").unwrap();
    let (f, _) = lookup(&mut s, x, "f").unwrap();
    // fuse_create_in: flags, mode, umask, open_flags, then the name
    let mut c = w32(&[0o100001, S_IFREG | 0o600, 0o022, 0]);
    c.extend(name("ใหม่.txt"));
    let (e, b) = out(&s.handle(&msg(CREATE, 20, d, &c)).unwrap(), 20);
    assert_eq!((e, b.len()), (0, ENTRY_OUT + 16), "entry and open");
    assert_eq!(s.fs.files["d/ใหม่.txt"].0.mode, 0o600);
    let (e, _) = out(&s.handle(&msg(CREATE, 21, d, &c)).unwrap(), 21);
    assert_eq!(e, -17, "EEXIST from the far side");
    // fuse_mknod_in: a pipe is refused, a plain file made
    let mut m = w32(&[0o010644, 0, 0, 0]);
    m.extend(name("pipe"));
    assert_eq!(out(&s.handle(&msg(MKNOD, 22, d, &m)).unwrap(), 22).0, -EPERM);
    let mut m = w32(&[S_IFREG | 0o644, 0, 0, 0]);
    m.extend(name("plain"));
    assert_eq!(out(&s.handle(&msg(MKNOD, 23, d, &m)).unwrap(), 23).0, 0);
    // fuse_mkdir_in: mode, umask
    let mut k = w32(&[0o755, 0o022]);
    k.extend(name("โฟลเดอร์"));
    let (e, b) = out(&s.handle(&msg(MKDIR, 24, d, &k)).unwrap(), 24);
    assert_eq!((e, u32_at(&b, 40 + 60) & 0o170000), (0, S_IFDIR));
    // rename d/x to d/y: the nodes below follow
    let mut r = words(&[d]);
    r.extend(name("x"));
    r.extend(name("y"));
    assert_eq!(out(&s.handle(&msg(RENAME, 25, d, &r)).unwrap(), 25).0, 0);
    assert_eq!(s.nodes.path(x), Some("d/y"));
    assert_eq!(s.nodes.path(f), Some("d/y/f"));
    assert_eq!(out(&s.handle(&msg(GETATTR, 26, f, &[0; 16])).unwrap(), 26).0, 0, "still there through its node");
    // RENAME2 with flags (exchange): refused; without: as RENAME
    let mut r2 = words(&[d]);
    r2.extend(w32(&[2, 0]));
    r2.extend(name("y"));
    r2.extend(name("z"));
    assert_eq!(out(&s.handle(&msg(RENAME2, 27, d, &r2)).unwrap(), 27).0, -EINVAL);
    // unlink: the node answers ENOENT; a new file of that name is a new node
    assert_eq!(out(&s.handle(&msg(UNLINK, 28, x, &name("f"))).unwrap(), 28).0, 0);
    assert_eq!(out(&s.handle(&msg(GETATTR, 29, f, &[0; 16])).unwrap(), 29).0, -ENOENT);
    let mut c = w32(&[0, S_IFREG | 0o644, 0, 0]);
    c.extend(name("f"));
    out(&s.handle(&msg(CREATE, 30, x, &c)).unwrap(), 30);
    assert_ne!(lookup(&mut s, x, "f").unwrap().0, f);
    assert_eq!(out(&s.handle(&msg(RMDIR, 31, d, &name("โฟลเดอร์"))).unwrap(), 31).0, 0);
    assert!(!s.fs.files.contains_key("d/โฟลเดอร์"));
}

#[test]
fn set_attributes() {
    let mut s = server(Mem::with(&[("f", b"0123456789")], &[]));
    let (f, _) = lookup(&mut s, 1, "f").unwrap();
    // fuse_setattr_in: valid, padding, fh, size, lock_owner, atime, mtime, ctime, 3 nsec, mode,
    // unused4, uid, gid, unused5
    let set = |valid: u32, size: u64, mtime: u64, uid: u32| {
        let mut b = w32(&[valid, 0]);
        b.extend(words(&[0, size, 0, 0, mtime, 0]));
        b.extend(w32(&[0, 0, 0, 0o600, 0, uid, 1000, 0]));
        assert_eq!(b.len(), 88);
        b
    };
    let (e, b) = out(&s.handle(&msg(SETATTR, 40, f, &set(FATTR_SIZE | FATTR_MTIME, 4, 1_700_000_000, 0))).unwrap(), 40);
    assert_eq!((e, u64_at(&b, 16 + 8), u64_at(&b, 16 + 32)), (0, 4, 1_700_000_000));
    assert_eq!(s.fs.files["f"].1, b"0123");
    assert_eq!(out(&s.handle(&msg(SETATTR, 41, f, &set(FATTR_UID, 0, 0, 0))).unwrap(), 41).0, -EPERM, "another owner");
    assert_eq!(out(&s.handle(&msg(SETATTR, 42, f, &set(FATTR_UID | FATTR_MODE, 0, 0, 1000))).unwrap(), 42).0, 0, "the same owner, a mode: let be");
    assert_eq!(out(&s.handle(&msg(SETATTR, 43, f, &[0; 20])).unwrap(), 43).0, -EINVAL, "cut short");
}

#[test]
fn forgetting_and_many_nodes() {
    let names: Vec<String> = (0..10_000).map(|i| format!("f{i}")).collect();
    let paths: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    let mut s = server(Mem::with(&paths, &[]));
    let ids: Vec<u64> = names.iter().map(|n| lookup(&mut s, 1, n).unwrap().0).collect();
    lookup(&mut s, 1, "f0").unwrap();
    assert_eq!(s.nodes.len(), 10_001);
    // FORGET f0 once: still held; BATCH_FORGET all once: gone; none is answered
    assert!(s.handle(&msg(FORGET, 50, ids[0], &words(&[1]))).is_none());
    assert!(s.nodes.path(ids[0]).is_some());
    let mut bf = w32(&[ids.len() as u32 + 1, 0]);
    for &id in &ids {
        bf.extend(words(&[id, 1]));
    }
    bf.extend(words(&[1, 5]));
    assert!(s.handle(&msg(BATCH_FORGET, 51, 0, &bf)).is_none());
    assert_eq!(s.nodes.len(), 1, "only the top, which is never forgotten");
    assert!(s.handle(&msg(BATCH_FORGET, 52, 0, &w32(&[1000, 0]))).is_none(), "a count larger than what came");
    assert!(s.handle(&msg(INTERRUPT, 53, 0, &words(&[7]))).is_none());
}

#[test]
fn what_is_not_done_here() {
    let mut s = server(Mem::with(&[], &[]));
    assert_eq!(out(&s.handle(&msg(GETXATTR, 60, 1, &[0; 8])).unwrap(), 60).0, -ENOSYS);
    assert_eq!(out(&s.handle(&msg(ACCESS, 61, 1, &[0; 8])).unwrap(), 61).0, -ENOSYS);
    assert_eq!(out(&s.handle(&msg(SYMLINK, 62, 1, b"a\0b\0")).unwrap(), 62).0, -EPERM);
    assert_eq!(out(&s.handle(&msg(4096, 63, 1, &[])).unwrap(), 63).0, -ENOSYS);
    let (e, b) = out(&s.handle(&msg(STATFS, 64, 1, &[])).unwrap(), 64);
    assert_eq!((e, b.len()), (0, STATFS_OUT));
    assert_eq!(out(&s.handle(&msg(DESTROY, 65, 1, &[])).unwrap(), 65).0, 0);
    assert!(s.ended);
}
