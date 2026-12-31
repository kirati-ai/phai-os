//! Packages of the RPM kind made here, honest and not, looked into and laid in a box.

use phai_bundle::{look, place, place::Place, rpm};
use std::io::Cursor;
use std::path::PathBuf;

/// Name, mode, bytes (or where a link goes), the file's number, how many names it has.
type Item<'a> = (&'a str, u32, &'a str, u32, u32);

fn header(tags: &[(u32, u32, u32, Vec<u8>)], padded: bool) -> Vec<u8> {
    let (mut index, mut store) = (vec![], vec![]);
    for (tag, kind, n, b) in tags {
        while *kind == 4 && store.len() % 4 != 0 {
            store.push(0);
        }
        for x in [*tag, *kind, store.len() as u32, *n] {
            index.extend(x.to_be_bytes());
        }
        store.extend(b);
    }
    let mut out = vec![0x8E, 0xAD, 0xE8, 1, 0, 0, 0, 0];
    out.extend((tags.len() as u32).to_be_bytes());
    out.extend((store.len() as u32).to_be_bytes());
    out.extend(index);
    out.extend(&store);
    while padded && out.len() % 8 != 0 {
        out.push(0);
    }
    out
}

fn words(w: &[&str]) -> Vec<u8> {
    w.iter().flat_map(|w| w.bytes().chain([0])).collect()
}

fn cpio(items: &[Item]) -> Vec<u8> {
    let mut out = vec![];
    for (name, mode, body, ino, links) in items.iter().chain([&("TRAILER!!!", 0, "", 0, 1)]) {
        out.extend(b"070701");
        for n in [*ino, *mode, 0, 0, *links, 0, body.len() as u32, 0, 0, 0, 0, name.len() as u32 + 1, 0] {
            out.extend(format!("{n:08x}").bytes());
        }
        out.extend(name.bytes().chain([0]));
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend(body.bytes());
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

fn package(items: &[Item]) -> Vec<u8> {
    let mut out = vec![0; 96];
    out[..5].copy_from_slice(&[0xED, 0xAB, 0xEE, 0xDB, 3]);
    out.extend(header(&[(1000, 7, 3, vec![1, 2, 3])], true));
    let flags: Vec<u8> = [0u32, 12, 8].iter().flat_map(|n| n.to_be_bytes()).collect();
    out.extend(header(&[
        (1000, 6, 1, words(&["raan"])), (1001, 6, 1, words(&["1.0"])), (1002, 6, 1, words(&["2.1"])), (1003, 4, 1, vec![0, 0, 0, 1]), (1004, 9, 1, words(&["a shop"])), (1009, 4, 1, 4096u32.to_be_bytes().into()),
        (1022, 6, 1, words(&["x86_64"])), (1024, 6, 1, words(&["systemctl enable raan"])), (1048, 4, 3, flags), (1049, 8, 3, words(&["/bin/sh", "libc.so.6(GLIBC_2.38)(64bit)", "data"])), (1050, 8, 3, words(&["", "2", "3"])),
        (1124, 6, 1, words(&["cpio"])),
    ], false));
    out.extend(phai_gzip::gzip(&cpio(items)));
    out
}

const FILE: u32 = 0o100644;
const FOLDER: u32 = 0o040755;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("phai-bundle-rpm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir(&d).unwrap();
        Dir(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn unpack(d: &Dir, b: &[u8], limits: place::Limits) -> Result<PathBuf, String> {
    let to = d.0.join("box");
    let mut p = Place::new(&to, limits).map_err(|e| e.to_string())?;
    phai_bundle::unpack(&mut Cursor::new(b), &mut p).and_then(|()| p.done()).map_err(|e| e.to_string())?;
    Ok(to)
}

#[test]
fn a_package_tells_of_itself() {
    let a = look(&mut Cursor::new(package(&[]))).unwrap();
    assert_eq!((&a.name[..], &a.version[..], &a.arch[..], &a.about[..], a.unpacked), ("raan", "1:1.0-2.1", "amd64", "a shop", 4096));
    assert_eq!(a.needs, ["/bin/sh", "libc.so.6[GLIBC_2.38][64bit] (>= 2)", "data (= 3)"]);
    assert_eq!(a.scripts.len(), 1);
}

#[test]
fn files_go_in_the_box() {
    let d = Dir::new("plain");
    // one file under two names: its bytes come with the last of them; and an empty one the same way
    let items: &[Item] = &[
        ("./usr/bin", FOLDER, "", 1, 2), ("./usr/bin/raan", 0o100755, "run", 2, 1), ("./usr/a", FILE, "", 3, 2), ("./usr/b", FILE, "both", 3, 2), ("./usr/e", FILE, "", 4, 2), ("./usr/f", FILE, "", 4, 2),
    ];
    let to = unpack(&d, &package(items), Default::default()).unwrap();
    for (f, b) in [("usr/bin/raan", "run"), ("usr/a", "both"), ("usr/b", "both"), ("usr/e", ""), ("usr/f", "")] {
        assert_eq!(std::fs::read(to.join(f)).unwrap(), b.as_bytes(), "{f}");
    }
}

#[test]
fn what_is_refused_leaves_nothing_behind() {
    let small = place::Limits { entries: 3, file: 5, total: 8, depth: 3 };
    let d = Dir::new("bad");
    let bad: &[(&str, &[Item])] = &[
        ("up", &[("../x", FILE, "x", 1, 1)]),
        ("up inside", &[("a/../../x", FILE, "x", 1, 1)]),
        ("no name", &[("./", FILE, "x", 1, 1)]),
        ("device", &[("dev", 0o060600, "", 1, 1)]),
        ("character device", &[("dev", 0o020600, "", 1, 1)]),
        ("pipe", &[("fifo", 0o010600, "", 1, 1)]),
        ("socket", &[("s", 0o140600, "", 1, 1)]),
        ("another name up", &[("../y", FILE, "", 1, 2), ("a", FILE, "x", 1, 2)]),
        ("another name up, of nothing", &[("../y", FILE, "", 1, 2), ("a", FILE, "", 1, 2)]),
        ("folder through a file", &[("a", FILE, "x", 1, 1), ("a/b", FILE, "x", 2, 1)]),
        ("too many", &[("a", FILE, "", 1, 1), ("b", FILE, "", 2, 1), ("c", FILE, "", 3, 1), ("d", FILE, "", 4, 1)]),
        ("too many names", &[("a", FILE, "", 1, 9), ("b", FILE, "", 2, 9), ("c", FILE, "", 3, 9), ("d", FILE, "", 4, 9)]),
        ("too large", &[("a", FILE, "123456", 1, 1)]),
        ("too large together", &[("a", FILE, "12345", 1, 1), ("b", FILE, "1234", 2, 1)]),
        ("too deep", &[("a/b/c/d/e", FILE, "", 1, 1)]),
    ];
    for (what, items) in bad {
        assert!(unpack(&d, &package(items), small).is_err(), "{what}");
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0, "{what}");
    }
    let long = "x".repeat(5000);
    assert!(unpack(&d, &package(&[("l", 0o120777, &long, 1, 1)]), Default::default()).is_err());
    let whole = package(&[("a", FILE, "12345", 1, 1)]);
    for n in 0..whole.len() - 8 {
        assert!(unpack(&d, &whole[..n], small).is_err(), "cut at {n} of {}", whole.len());
        let _ = rpm::look(&mut &whole[..n]);
    }
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0);
}

#[test]
fn a_changed_byte_never_ends_the_program() {
    let whole = package(&[("usr", FOLDER, "", 1, 2), ("usr/a", FILE, "12345", 2, 1)]);
    for i in 0..whole.len() {
        for x in [1, 0x80, 0xff] {
            let mut b = whole.clone();
            b[i] ^= x;
            let _ = rpm::look(&mut &b[..]);
        }
    }
    // a header that says it is larger than anything is, and one whose words lie outside it
    let mut b = whole.clone();
    b[96 + 8..96 + 16].fill(0xff);
    assert!(rpm::look(&mut &b[..]).is_err());
}
