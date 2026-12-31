//! Packages made here, honest and not, into a box. What stands on links runs on Linux only (Windows has none to give).

use phai_bundle::{deb, known, place, place::Place};
use phai_tar::{Header, Kind, Writer};
use std::io::Cursor;
use std::path::PathBuf;

type Item<'a> = (&'a str, Kind, u32, &'a str);

fn tar(items: &[Item]) -> Vec<u8> {
    let mut w = Writer::new(vec![]);
    for &(name, kind, mode, what) in items {
        let mut h = Header::new(name, kind);
        h.mode = mode;
        let data = if kind == Kind::File { what.as_bytes() } else { &[] };
        h.size = data.len() as u64;
        if kind != Kind::File {
            h.link = what.into();
        }
        w.member(&h, data).unwrap();
    }
    w.finish().unwrap()
}

fn ar(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = b"!<arch>\n".to_vec();
    for (name, data) in parts {
        out.extend(format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 100644, data.len()).bytes());
        out.extend(*data);
        if data.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
    out
}

const CONTROL: &str = "Package: raan\nVersion: 1.0-2\nArchitecture: amd64\nMaintainer: A <a@example.org>\nInstalled-Size: 12\nPre-Depends: libc6 (>= 2.34)\nDepends: liba (>= 1),\n libb | libc\nDescription: a shop\n More words.\n";

fn package(files: &[Item]) -> Vec<u8> {
    let control = tar(&[("./", Kind::Directory, 0o755, ""), ("./control", Kind::File, 0o644, CONTROL), ("./postinst", Kind::File, 0o755, "#!/bin/sh\nsystemctl enable raan\ncurl http://x\n")]);
    ar(&[("debian-binary", b"2.0\n"), ("control.tar", &control), ("data.tar", &tar(files))])
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("phai-bundle-{name}-{}", std::process::id()));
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

fn unpack(d: &Dir, packages: &[Vec<u8>], limits: place::Limits) -> Result<PathBuf, String> {
    let to = d.0.join("box");
    let mut p = Place::new(&to, limits).map_err(|e| e.to_string())?;
    for b in packages {
        deb::unpack(&mut Cursor::new(b), &mut p).map_err(|e| e.to_string())?;
    }
    p.choose().and_then(|_| p.done()).map_err(|e| e.to_string())?;
    Ok(to)
}

#[test]
fn a_package_tells_of_itself() {
    let a = deb::look(&mut Cursor::new(package(&[]))).unwrap();
    assert_eq!((&a.name[..], &a.version[..], &a.arch[..], a.unpacked), ("raan", "1.0-2", "amd64", 12 << 10));
    assert_eq!(a.needs, ["libc6 (>= 2.34)", "liba (>= 1)", "libb | libc"]);
    assert_eq!(a.about, "a shop\nMore words.");
    assert_eq!(a.scripts, [("postinst".to_string(), vec!["services", "the network"])]);
}

#[test]
fn files_go_in_the_box_and_the_box_goes_away() {
    let d = Dir::new("plain");
    let to = unpack(&d, &[package(&[("./", Kind::Directory, 0o755, ""), ("./usr/bin/", Kind::Directory, 0o755, ""), ("./usr/bin/raan", Kind::File, 0o4755, "run"), ("./usr/bin/raan2", Kind::HardLink, 0o755, "./usr/bin/raan")])], Default::default()).unwrap();
    assert_eq!(std::fs::read(to.join("usr/bin/raan2")).unwrap(), b"run");
    assert!(place::remove(&d.0).is_err());
    assert!(place::remove(&to.join("usr")).is_err());
    assert!(Place::new(&to, Default::default()).is_err());
    place::remove(&to).unwrap();
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0);
}

#[test]
fn what_is_refused_leaves_nothing_behind() {
    let small = place::Limits { entries: 3, file: 5, total: 8, depth: 3 };
    let d = Dir::new("bad");
    let bad: &[(&str, &[Item])] = &[
        ("up", &[("../x", Kind::File, 0o644, "x")]),
        ("up inside", &[("a/../../x", Kind::File, 0o644, "x")]),
        ("no name", &[("./", Kind::File, 0o644, "x")]),
        ("device", &[("dev", Kind::Other(b'3'), 0o644, "")]),
        ("pipe", &[("fifo", Kind::Other(b'6'), 0o644, "")]),
        ("hard link to nothing", &[("a", Kind::HardLink, 0o644, "etc/passwd")]),
        ("hard link out", &[("a", Kind::HardLink, 0o644, "../../etc/passwd")]),
        ("hard link to itself", &[("a", Kind::File, 0o644, "x"), ("a", Kind::HardLink, 0o644, "a")]),
        ("file over a folder", &[("a/b", Kind::File, 0o644, "x"), ("a", Kind::File, 0o644, "x")]),
        ("folder through a file", &[("a", Kind::File, 0o644, "x"), ("a/b", Kind::File, 0o644, "x")]),
        ("too many", &[("a", Kind::File, 0o644, ""), ("b", Kind::File, 0o644, ""), ("c", Kind::File, 0o644, ""), ("d", Kind::File, 0o644, "")]),
        ("too large", &[("a", Kind::File, 0o644, "123456")]),
        ("too large together", &[("a", Kind::File, 0o644, "12345"), ("b", Kind::File, 0o644, "1234")]),
        ("too deep", &[("a/b/c/d/e", Kind::File, 0o644, "")]),
    ];
    for (what, files) in bad {
        assert!(unpack(&d, &[package(files)], small).is_err(), "{what}");
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0, "{what}");
    }
    let whole = package(&[("a", Kind::File, 0o644, "12345")]);
    for n in 0..whole.len() - 1024 {
        assert!(unpack(&d, &[whole[..n].to_vec()], small).is_err(), "cut at {n}");
        let _ = deb::look(&mut Cursor::new(&whole[..n]));
    }
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0);
}

#[test]
fn others_are_known_by_name() {
    assert!(known(b"!<arch>\ndebian").is_ok());
    assert!(known(b"\xED\xAB\xEE\xDB\x03").is_ok());
    assert!(known(b"\x7fELF\x02\x01\x01\0AI\x02\0").is_ok());
    // the first form of AppImage is known for one, to be told apart by its own reader; a program that is none is not
    assert!(known(b"\x7fELF\x02\x01\x01\0AI\x01\0").is_ok());
    assert!(known(b"\x7fELF\x02\x01\x01\0\0\0\0\0").is_err());
    assert!(known(b"PK").is_err());
}

#[cfg(unix)]
mod links {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn links_are_followed_inside_the_box_only() {
        let d = Dir::new("links");
        std::fs::create_dir(d.0.join("out")).unwrap();
        let out = d.0.join("out").display().to_string();
        let base = package(&[("./usr/lib/", Kind::Directory, 0o755, ""), ("./lib", Kind::Symlink, 0o777, "usr/lib"), ("./etc/", Kind::Directory, 0o755, ""), ("./usr/share/raan/conf", Kind::Symlink, 0o777, "/etc/raan.conf")]);
        let program = package(&[
            ("./lib/", Kind::Directory, 0o755, ""),
            ("./lib/a.so", Kind::File, 0o6777, "lib"),
            ("./etc/raan.conf", Kind::File, 0o644, "conf"),
            // Out by the whole path, by many `..`, and by two links whose words are each honest.
            ("./one", Kind::Symlink, 0o777, &out),
            ("./one/x", Kind::File, 0o644, "1"),
            ("./two", Kind::Symlink, 0o777, "../../../../../../../../.."),
            ("./two/y", Kind::File, 0o644, "2"),
            ("./a/b/", Kind::Directory, 0o755, ""),
            ("./up", Kind::Symlink, 0o777, "a/b/../.."),
            ("./three", Kind::Symlink, 0o777, "up/../out"),
            ("./three/z", Kind::File, 0o644, "3"),
            // A link where a file is to be written: the link goes, what it named stays.
            ("./etc/four", Kind::Symlink, 0o777, "raan.conf"),
            ("./etc/four", Kind::File, 0o644, "4"),
        ]);
        let to = unpack(&d, &[base, program], Default::default()).unwrap();
        assert_eq!(std::fs::read_dir(d.0.join("out")).unwrap().count(), 0);
        let read = |p: &str| std::fs::read_to_string(to.join(p)).unwrap();
        assert!(to.join("lib").symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!((read("usr/lib/a.so"), read("usr/share/raan/conf"), read("y"), read("out/z"), read("etc/raan.conf"), read("etc/four")), ("lib".into(), "conf".into(), "2".into(), "3".into(), "conf".into(), "4".into()));
        assert_eq!(read(&format!("{out}/x")[1..]), "1");
        assert_eq!(to.join("usr/lib/a.so").metadata().unwrap().permissions().mode() & 0o7777, 0o755);
        place::remove(&to).unwrap();
    }

    #[test]
    fn rings_and_links_to_links_are_refused() {
        let d = Dir::new("ring");
        for files in [
            &[("a", Kind::Symlink, 0o777, "b"), ("b", Kind::Symlink, 0o777, "a"), ("a/x", Kind::File, 0o644, "")][..],
            &[("a", Kind::Symlink, 0o777, "/etc/passwd"), ("b", Kind::HardLink, 0o644, "a")],
        ] {
            assert!(unpack(&d, &[package(files)], Default::default()).is_err());
            assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0);
        }
        // A box's mark that is a link, or a box that is one, is not taken away.
        std::fs::create_dir(d.0.join("real")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", d.0.join("real").join(place::MARK)).unwrap();
        assert!(place::remove(&d.0.join("real")).is_err());
    }
}

/// The links update-alternatives(1) would have made are made; none over what a package brought, and none out of the box by a folder that is a link.
#[test]
fn names_that_packages_share_are_there() {
    let d = Dir::new("choice");
    let b = "usr/lib/x86_64-linux-gnu";
    let deep = format!("./{b}/blas/libblas.so.3");
    let to = unpack(&d, &[package(&[(&deep, Kind::File, 0o644, "blas"), ("./usr/bin/mawk", Kind::File, 0o755, "m"), ("./usr/bin/gawk", Kind::File, 0o755, "g")])], Default::default()).unwrap();
    let at = to.join(b).join("libblas.so.3");
    #[cfg(unix)]
    assert_eq!((std::fs::read(&at).unwrap(), std::fs::read(to.join("usr/bin/awk")).unwrap()), (b"blas".to_vec(), b"g".to_vec()));
    assert!(at.symlink_metadata().is_ok() && to.join(b).join("liblapack.so.3").symlink_metadata().is_err());
    place::remove(&to).unwrap();
    let to = unpack(&d, &[package(&[("./usr/bin/awk", Kind::File, 0o755, "own"), ("./usr/bin/mawk", Kind::File, 0o755, "m")])], Default::default()).unwrap();
    assert_eq!(std::fs::read(to.join("usr/bin/awk")).unwrap(), b"own");
}
