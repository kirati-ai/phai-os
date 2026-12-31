//! AppImages made here, honest and not, looked into and laid in a box.

#[path = "made/image.rs"]
mod made;

use made::{appimage, shop, squash, It};
use phai_bundle::{look, place, place::Place, squash::Squash, unpack};
use std::io::Cursor;
use std::path::PathBuf;

struct Dir(PathBuf);
impl Dir {
    fn new(n: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("phai-bundle-image-{n}-{}", std::process::id()));
        let _ = place::remove(&p);
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn large() -> Vec<u8> {
    // two blocks that pack, one of zeros, one that does not pack, and an end
    let mut b: Vec<u8> = (0..8192u32).map(|i| (i / 64) as u8).collect();
    b.extend([0; 4096]);
    let mut x = 1u32;
    b.extend((0..5000).map(|_| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 24) as u8
    }));
    b
}

#[test]
fn a_whole_one() {
    let (l, d) = (large(), Dir::new("whole"));
    let b = appimage(&squash(shop(&l)));
    let a = look(&mut Cursor::new(&b)).unwrap();
    assert_eq!((&a.name[..], &a.version[..], &a.about[..], &a.arch[..]), ("org.raan", "1.2", "A shop", "amd64"));
    assert!(a.needs.contains(&"libc6".into()) && a.unpacked >= l.len() as u64);
    let at = d.0.join("box");
    let mut p = Place::new(&at, place::Limits::default()).unwrap();
    unpack(&mut Cursor::new(&b), &mut p).unwrap();
    p.done().unwrap();
    let read = |f: &str| std::fs::read(at.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
    assert!(read("opt/org.raan/usr/bin/raan") == l && read("opt/org.raan/usr/bin/sell") == l);
    assert_eq!(read("opt/org.raan/usr/share/nothing"), b"");
    assert!(at.join("opt/org.raan/usr/empty").is_dir());
    assert_eq!(read("usr/bin/org.raan"), b"#!/bin/sh\nexport APPDIR=/opt/org.raan\nexec /opt/org.raan/AppRun \"$@\"\n");
    let entry = String::from_utf8(read("usr/share/applications/org.raan.desktop")).unwrap();
    assert!(entry.contains("\nExec=/usr/bin/org.raan --sell %F\n") && entry.contains("Name[th]=ร้าน") && !entry.contains("TryExec"), "{entry}");
    assert!(read("usr/share/icons/hicolor/256x256/apps/raan.png").starts_with(b"\x89PNG"));
}

#[test]
fn folders_and_names_by_the_hundred() {
    let names: Vec<String> = (0..3000).map(|i| format!("a-name-long-enough-to-cross-blocks-{i:05}")).collect();
    let b = squash(names.iter().map(|n| (&n[..], It::File(0o644, 1, n.as_bytes()))).collect());
    let mut s = Squash::open(Cursor::new(&b), 0).unwrap();
    let root = s.root().unwrap().node;
    assert_eq!(s.list(&root).unwrap().into_iter().map(|e| e.0).collect::<Vec<_>>(), names);
    assert_eq!(s.weigh(5000).unwrap().1, 3000);
    assert!(s.weigh(2999).is_err());
    for n in [0, 1499, 2999] {
        assert_eq!(s.read(&names[n], 100).unwrap().unwrap(), names[n].as_bytes());
    }
    assert_eq!(s.read(&names[0], 5).unwrap(), None, "larger than asked for");
}

#[test]
fn links_within_the_image() {
    use It::*;
    let b = squash(vec![("a", Link("/d/../d/b")), ("d", Folder(vec![("b", Link("../../../f"))])), ("f", File(0o644, 1, b"here")), ("loop", Link("loop")), ("out", Link("../../etc/passwd"))]);
    let mut s = Squash::open(Cursor::new(&b), 0).unwrap();
    assert_eq!(s.read("a", 9).unwrap().unwrap(), b"here");
    for n in ["loop", "out", "f/x", "none", ""] {
        assert_eq!(s.read(n, 9).unwrap(), None, "{n}");
    }
}

#[test]
fn what_no_box_holds() {
    use It::*;
    let entry = made::ENTRY.as_bytes();
    let run = || ("AppRun", File(0o755, 1, b"x"));
    for (why, items) in [
        ("a device", vec![run(), ("dev", Device), ("x.desktop", File(0o644, 1, entry))]),
        ("no AppRun", vec![("x.desktop", File(0o644, 1, entry))]),
        ("no entry", vec![run()]),
        ("a name that goes up", vec![run(), ("..", File(0o644, 1, b"x")), ("x.desktop", File(0o644, 1, entry))]),
        ("a name with a slash", vec![run(), ("a/b", File(0o644, 1, b"x")), ("x.desktop", File(0o644, 1, entry))]),
    ] {
        let d = Dir::new("not");
        let b = appimage(&squash(items));
        let at = d.0.join("box");
        let mut p = Place::new(&at, place::Limits::default()).unwrap();
        assert!(unpack(&mut Cursor::new(&b), &mut p).is_err(), "{why}");
        drop(p);
        assert!(!at.exists(), "{why}");
    }
}

/// Cut at any place, and any byte of its tables another: an error or something read, never a panic, nor memory without end.
#[test]
fn damaged_anywhere() {
    let l = large();
    let mut b = appimage(&squash(shop(&l)));
    let whole = |b: &[u8]| {
        let _ = look(&mut Cursor::new(b));
        if let Ok(mut s) = Squash::open(Cursor::new(b), 138) {
            for f in ["AppRun", ".DirIcon", "usr/bin/raan", "usr/share/raan.desktop"] {
                let _ = s.read(f, 1 << 20);
            }
        }
    };
    for n in (0..b.len()).step_by(7) {
        assert!(look(&mut Cursor::new(&b[..n])).is_err());
    }
    let tables = 138 + 96..b.len();
    for i in (0..138 + 96).chain(tables.skip(l.len() / 2)) {
        for x in [0, 1, 0x7F, 0xFF] {
            let was = std::mem::replace(&mut b[i], x);
            whole(&b);
            b[i] = was;
        }
    }
}
