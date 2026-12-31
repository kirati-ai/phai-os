//! `.xz` against what liblzma wrote (testdata/make.py), and against damage.

use phai_bundle::xz::{XzReader, DICTIONARY};
use std::io::Read;

fn text(n: usize) -> Vec<u8> {
    let (mut x, mut out) = (1u64, vec![]);
    while out.len() < n {
        x = (x * 1103515245 + 12345) & 0x7FFF_FFFF;
        if x >> 12 & 3 != 0 {
            out.extend(format!("line {} of phai {}\n", x >> 16 & 63, x >> 20 & 7).into_bytes());
        } else {
            out.push((x >> 16) as u8);
        }
    }
    out.truncate(n);
    out
}

fn noise() -> Vec<u8> {
    (0..70_001u64).map(|i| (i * i * 2654435761 >> 13 ^ i * 40503 >> 3) as u8).collect()
}

fn read(b: &[u8], dictionary: usize, most: u64) -> std::io::Result<Vec<u8>> {
    let mut out = vec![];
    XzReader::new(b, dictionary, most).read_to_end(&mut out).map(|_| out)
}

const FILES: [&[u8]; 6] = [
    include_bytes!("../testdata/crc64.xz"),
    include_bytes!("../testdata/crc32-small.xz"),
    include_bytes!("../testdata/sha256-shape.xz"),
    include_bytes!("../testdata/none-lp.xz"),
    include_bytes!("../testdata/mixed.xz"),
    include_bytes!("../testdata/empty.xz"),
];

#[test]
fn what_the_reference_wrote_is_read() {
    let whole = text(300_000);
    for (i, f) in FILES[..4].iter().enumerate() {
        assert!(read(f, DICTIONARY, 300_000).unwrap() == whole, "{i}");
    }
    let mixed = [&noise()[..], &whole[..50_000], &noise()[..9], &whole[..50_000]].concat();
    assert!(read(FILES[4], DICTIONARY, 1 << 20).unwrap() == mixed);
    assert_eq!(read(FILES[5], DICTIONARY, 0).unwrap(), b"");
}

#[test]
fn limits_hold() {
    assert!(read(FILES[0], DICTIONARY, 299_999).is_err());
    assert!(read(FILES[0], (1 << 20) - 1, 300_000).is_err());
}

#[test]
fn a_file_cut_or_changed_is_never_taken_for_whole() {
    let whole = text(300_000);
    for f in [FILES[1], FILES[2]] {
        for n in (0..f.len()).step_by(f.len() / 60 + 1).chain(f.len() - 40..f.len()) {
            assert!(read(&f[..n], DICTIONARY, 1 << 20).is_err(), "cut at {n}");
        }
        for n in (0..f.len()).step_by(f.len() / 60 + 1).chain(f.len() - 40..f.len()) {
            let mut g = f.to_vec();
            g[n] ^= 1 << (n % 8);
            assert!(read(&g, DICTIONARY, 1 << 20).is_err(), "changed at {n}");
        }
        assert!(read(&[f, &b"x"[..]].concat(), DICTIONARY, 1 << 20).is_err());
    }
    // Without a check nothing tells of a change, but nothing may break either, nor give more than allowed.
    for n in (0..FILES[3].len()).step_by(FILES[3].len() / 100 + 1) {
        let mut g = FILES[3].to_vec();
        g[n] ^= 0x55;
        if let Ok(out) = read(&g, DICTIONARY, 1 << 20) {
            assert!(out.len() == whole.len());
        }
    }
}
