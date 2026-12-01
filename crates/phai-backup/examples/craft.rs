//! Bad backups for server/tools/backup-test.sh (milestone ก4): each breaks one rule of
//! docs/backup-format.md section 3, so `phai restore` must refuse it and write nothing.
//!
//!   craft OUTDIR GOOD.tar
//!
//! writes OUTDIR/dotdot.tar, absolute.tar, outside.tar, through-link.tar, control.tar and
//! flipped.tar (GOOD.tar with one bit of its largest file's data changed).

use phai_backup::{manifest_text, Listed, INFO, MANIFEST};
use phai_crypto::{hex, Sha256};
use phai_tar::{Header, Kind, Reader, Writer};
use std::io::Read;
use std::path::Path;

fn write(dir: &Path, name: &str, members: &[(&str, Kind, &[u8], &str)]) {
    let mut w = Writer::new(Vec::new());
    let mut h = Header::new(INFO, Kind::File);
    h.mode = 0o600;
    w.member(&h, b"format = 1\nmade = 2026-12-02T00:00:00Z\nhost = bad\nphai = 0.1.0\nsources = etc root home srv var/lib/phai\n").unwrap();
    let mut listed = vec![];
    for (path, kind, data, link) in members {
        let mut h = Header::new(path.as_bytes(), *kind);
        h.link = link.as_bytes().to_vec();
        if *kind == Kind::File {
            w.member(&h, data).unwrap();
            listed.push(Listed { sha256: hex(&Sha256::digest(data)), size: data.len() as u64, path: path.to_string() });
        } else {
            w.header(&h).unwrap();
        }
    }
    w.member(&Header::new(MANIFEST, Kind::File), manifest_text(&listed).as_bytes()).unwrap();
    std::fs::write(dir.join(name), w.finish().unwrap()).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, good] = args.as_slice() else {
        eprintln!("usage: craft OUTDIR GOOD.tar");
        std::process::exit(2);
    };
    let out = Path::new(out);
    std::fs::create_dir_all(out).unwrap();
    let key: &[u8] = b"ssh-ed25519 AAAA... not yours\n";
    write(out, "dotdot.tar", &[("srv/../root/.ssh/authorized_keys", Kind::File, key, "")]);
    write(out, "absolute.tar", &[("/root/.ssh/authorized_keys", Kind::File, key, "")]);
    write(out, "outside.tar", &[("usr/local/bin/phaid", Kind::File, b"#!/bin/sh\n", "")]);
    write(out, "through-link.tar", &[("srv/l", Kind::Symlink, b"", "/root/.ssh"), ("srv/l/authorized_keys", Kind::File, key, "")]);
    write(out, "control.tar", &[("srv/a\nb", Kind::File, b"x", "")]);

    // The largest file's data, one bit changed: where it is follows from the sizes (ustar).
    let mut bytes = std::fs::read(good).unwrap();
    let mut r = Reader::new(bytes.as_slice());
    let (mut pos, mut best) = (0u64, (0u64, 0u64));
    while let Some(h) = r.next_header().unwrap() {
        let mut sink = vec![];
        r.read_to_end(&mut sink).unwrap();
        if h.kind == Kind::File && h.size > best.1 && h.path != MANIFEST.as_bytes() {
            best = (pos + 512, h.size);
        }
        pos += 512 + h.size.div_ceil(512) * 512;
    }
    let at = (best.0 + best.1 / 2) as usize;
    bytes[at] ^= 0x01;
    std::fs::write(out.join("flipped.tar"), bytes).unwrap();
    println!("crafted 6 bad backups in {} (flipped byte at {at} of a {}-byte file)", out.display(), best.1);
}
