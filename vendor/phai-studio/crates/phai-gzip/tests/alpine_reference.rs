//! gzip against the reference program both ways: files busybox's gzip made (`-1` and `-9`) read by phai-gzip, and
//! files phai-gzip made read by busybox's gunzip (2026-12-21, on Phai Server's CD in QEMU: Alpine 3.24.4, BusyBox
//! v1.37.0; phai-os's session, `testdata/alpine/`).
//!
//! - `NAME.1.gz`, `NAME.9.gz`: `gzip -1 -c < NAME`, `gzip -9 -c < NAME` by busybox, for six inputs: `text` (readelf's
//!   text, 343,733 bytes), `binary` (the CD's /lib/ld-musl-x86_64.so.1, 670,312 bytes; `-9` only, to keep the folder
//!   small), `empty`, `one` (one byte), `zeros` (1 MiB), `random` (128 KiB from the kernel). `originals.txt`: each
//!   input's SHA-256 and length as busybox's `sha256sum` and `stat` gave them.
//! - `ours.txt`: what phai-gzip writes for each input at levels 0, 1, 6 and 9 (`PushEncoder`, and `gzip()`), the
//!   SHA-256 of those bytes, and busybox's word on them: `gunzip -t` passed and `gunzip -c | sha256sum` gave the
//!   input's SHA-256 back. The bytes were taken to the VM by `PHAI_GZIP_OUT=DIR`; a change to the encoder changes
//!   them and fails here until busybox has read them again.

use phai_gzip::{gunzip, gzip, GzipReader, PushEncoder, StreamFormat};
use std::io::Read;

fn dir() -> String {
    format!("{}/testdata/alpine", env!("CARGO_MANIFEST_DIR"))
}

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/{name}", dir())).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// SHA-256 (FIPS 180-4, 6.2), only to compare with busybox's `sha256sum`.
fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
        0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
        0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
        0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for t in 0..16 {
            w[t] = u32::from_be_bytes([block[4 * t], block[4 * t + 1], block[4 * t + 2], block[4 * t + 3]]);
        }
        for t in 16..64 {
            let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
            let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
            w[t] = w[t - 16].wrapping_add(s0).wrapping_add(w[t - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for t in 0..64 {
            let t1 = hh
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[t])
                .wrapping_add(w[t]);
            let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22)).wrapping_add((a & b) ^ (a & c) ^ (b & c));
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[test]
fn sha256_itself() {
    assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

/// (name, SHA-256, length) of each input, as busybox gave them.
fn originals() -> Vec<(String, String, usize)> {
    String::from_utf8(file("originals.txt"))
        .unwrap()
        .lines()
        .map(|l| {
            let w: Vec<&str> = l.split(' ').collect();
            (w[2].to_string(), w[0].to_string(), w[1].parse().unwrap())
        })
        .collect()
}

/// An input, from busybox's `-9` file (checked against busybox's hash).
fn input(name: &str) -> Vec<u8> {
    gunzip(&file(&format!("{name}.9.gz")), 1 << 24).unwrap()
}

#[test]
fn what_busybox_gzip_writes() {
    for (name, sha, len) in originals() {
        for level in [1, 9] {
            let gz_name = format!("{name}.{level}.gz");
            let Ok(gz) = std::fs::read(format!("{}/{gz_name}", dir())) else {
                assert_eq!((name.as_str(), level), ("binary", 1), "only binary.1.gz is left out");
                continue;
            };
            let whole = gunzip(&gz, 1 << 24).unwrap_or_else(|e| panic!("{gz_name}: {e:?}"));
            assert_eq!((whole.len(), sha256(&whole)), (len, sha.clone()), "{gz_name}");
            // as a stream, in pieces of odd sizes
            for piece in [1usize, 7, 4096] {
                let mut r = GzipReader::new(&gz[..]);
                let mut out = Vec::new();
                let mut buf = vec![0u8; piece];
                loop {
                    let n = r.read(&mut buf).unwrap_or_else(|e| panic!("{gz_name} in pieces of {piece}: {e}"));
                    if n == 0 {
                        break;
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                assert_eq!(sha256(&out), sha, "{gz_name} in pieces of {piece}");
            }
        }
    }
}

/// What phai-gzip writes for an input: `gzip()` and `PushEncoder` at levels 0, 1, 6, 9.
fn ours(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut v = vec![("gzip".to_string(), gzip(data))];
    for level in [0, 1, 6, 9] {
        let mut e = PushEncoder::new(StreamFormat::Gzip, level).unwrap();
        let mut out = Vec::new();
        // fed in uneven pieces, as a server's stream is
        for c in data.chunks(10_007) {
            e.push(c, &mut out);
        }
        e.finish(&mut out);
        v.push((format!("level{level}"), out));
    }
    v
}

#[test]
fn what_phai_gzip_writes_busybox_reads() {
    let out_dir = std::env::var_os("PHAI_GZIP_OUT");
    let mut lines = Vec::new();
    for (name, sha, _) in originals() {
        let data = input(&name);
        assert_eq!(sha256(&data), sha);
        for (how, gz) in ours(&data) {
            assert_eq!(sha256(&gunzip(&gz, 1 << 24).unwrap()), sha, "{name} {how}: our own reader");
            if let Some(d) = &out_dir {
                std::fs::write(std::path::Path::new(d).join(format!("{name}.{how}.gz")), &gz).unwrap();
            }
            lines.push(format!("{name}.{how}.gz {}\n", sha256(&gz)));
        }
    }
    if out_dir.is_some() {
        return;
    }
    // ours.txt: "FILE SHA256 busybox: gunzip -t 0, sha256 of gunzip -c matches", one line a file
    let accepted = String::from_utf8(file("ours.txt")).unwrap();
    let mut want = String::new();
    for l in accepted.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        assert_eq!(&w[2..], ["busybox:", "t=0", "same"], "{l}");
        want.push_str(&format!("{} {}\n", w[0], w[1]));
    }
    lines.sort();
    assert_eq!(lines.concat(), want, "phai-gzip now writes other bytes than busybox read: take them to busybox again");
}
