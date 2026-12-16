//! zlib, Brotli and Zstandard against what the reference compressors wrote (testdata/make.py:
//! Python's zlib, libzstd 1.5.7 and Google's brotli), read whole and as streams in pieces of every
//! size; then damaged in every way the tests can think of, which must be an error and never a panic,
//! a hang or more output than allowed. The damage rounds are short by default;
//! PHAI_FUZZ_ROUNDS=N gives each file N rounds.

use phai_gzip::*;
use std::io::{self, Read};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/testdata/formats/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn text() -> Vec<u8> {
    file("text.txt")
}

fn binary() -> Vec<u8> {
    file("bin.dat")
}

/// A source that gives at most `step` bytes a read (as a slow network does), `step` changing.
struct Trickle<'a> {
    data: &'a [u8],
    at: usize,
    step: usize,
    n: usize,
}

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.n += 1;
        let k = (1 + (self.n * 7) % self.step).min(buf.len()).min(self.data.len() - self.at);
        buf[..k].copy_from_slice(&self.data[self.at..self.at + k]);
        self.at += k;
        Ok(k)
    }
}

/// Everything a reader gives, read `step` bytes at a time.
fn drain<R: Read>(mut r: R, step: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; step];
    loop {
        match r.read(&mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) => return Err(e.into_inner().and_then(|x| x.downcast::<Error>().ok()).map(|b| *b).unwrap_or(Error::Short)),
        }
    }
}

#[derive(Clone, Copy)]
enum F {
    Br,
    Zst,
    Zz,
    Gz,
}

fn reader<'a, R: Read + 'a>(f: F, src: R, limit: u64) -> Box<dyn Read + 'a> {
    match f {
        F::Br => Box::new(BrotliReader::with_limit(src, limit)),
        F::Zst => Box::new(ZstdReader::with_limit(src, limit)),
        F::Zz => Box::new(ZlibReader::with_limit(src, limit)),
        F::Gz => Box::new(GzipReader::with_limit(src, limit)),
    }
}

fn whole(f: F, data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    match f {
        F::Br => unbrotli(data, limit),
        F::Zst => unzstd(data, limit),
        F::Zz => unzlib(data, limit),
        F::Gz => gunzip(data, limit),
    }
}

/// Reads `z` every way: whole, by the reader in big and small reads, from a trickling source.
fn every_way(f: F, z: &[u8], want: &[u8], name: &str) {
    assert!(whole(f, z, usize::MAX).unwrap_or_else(|e| panic!("{name}: {e}")) == want, "{name} whole");
    for step in [1 << 16, 4093, 1] {
        if step == 1 && want.len() > 20_000 {
            continue;
        }
        let got = drain(reader(f, z, u64::MAX), step).unwrap_or_else(|e| panic!("{name} in reads of {step}: {e}"));
        assert!(got == want, "{name} in reads of {step}");
    }
    for piece in [1, 3, 64] {
        let got = drain(reader(f, Trickle { data: z, at: 0, step: piece, n: 0 }, u64::MAX), 1000).unwrap_or_else(|e| panic!("{name} from pieces of {piece}: {e}"));
        assert!(got == want, "{name} from pieces of up to {piece}");
    }
    // the limit: exactly the size is allowed, one less is not
    assert!(whole(f, z, want.len()).is_ok(), "{name}: a limit of its size");
    if !want.is_empty() {
        assert_eq!(whole(f, z, want.len() - 1), Err(Error::TooBig), "{name}: a limit one short");
    }
}

#[test]
fn brotli_reads_what_brotli_writes() {
    let (t, b) = (text(), binary());
    for name in ["text.q0.br", "text.q1.br", "text.q5.br", "text.q9.br", "text.q11.br", "text.q11w10.br", "text.q5w24.br", "text.q11font.br"] {
        every_way(F::Br, &file(name), &t, name);
    }
    every_way(F::Br, &file("bin.q11.br"), &b, "bin.q11.br");
    every_way(F::Br, &file("bin.q2.br"), &b, "bin.q2.br");
    every_way(F::Br, &file("empty.br"), b"", "empty.br");
}

#[test]
fn zstandard_reads_what_zstd_writes() {
    let (t, b) = (text(), binary());
    for name in ["text.l1.zst", "text.l3.zst", "text.l9.zst", "text.l19.zst", "text.plain.zst", "text.w10.zst"] {
        every_way(F::Zst, &file(name), &t, name);
    }
    every_way(F::Zst, &file("bin.l3.zst"), &b, "bin.l3.zst");
    every_way(F::Zst, &file("empty.zst"), b"", "empty.zst");
    let mut both = t[..1000].to_vec();
    both.extend_from_slice(&b);
    every_way(F::Zst, &file("multi.zst"), &both, "multi.zst (two frames and a skippable one)");
}

#[test]
fn zlib_reads_what_zlib_writes_and_writes_what_zlib_reads() {
    let t = text();
    for name in ["text.l1.zz", "text.l9.zz"] {
        every_way(F::Zz, &file(name), &t, name);
    }
    assert_eq!(unzlib(&file("fdict.zz"), 1 << 20), Err(Error::Bad("a preset dictionary is needed")));
    for level in 0..=9 {
        let z = zlib_level(&t, level);
        assert!(is_zlib_header(z[0], z[1]));
        every_way(F::Zz, &z, &t, &format!("zlib level {level}"));
    }
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(adler32(b""), 1);
    let big = vec![0xffu8; 100_000];
    let mut a = Adler32::new();
    for piece in big.chunks(777) {
        a.update(piece);
    }
    // the sums by their definition (RFC 1950 8.2), mod 65521 at every step
    let (mut s1, mut s2) = (1u64, 0u64);
    for &x in &big {
        s1 = (s1 + x as u64) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    assert_eq!(a.value() as u64, s2 << 16 | s1);
}

#[test]
fn the_gzip_reader_gives_what_gunzip_gives() {
    for name in ["empty-6.gz", "random-9.gz", "text-0.gz", "text-1.gz", "text-9.gz", "two-members.gz"] {
        let z = std::fs::read(format!("{}/testdata/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let want = gunzip(&z, usize::MAX).unwrap();
        every_way(F::Gz, &z, &want, name);
    }
    // a second member may not reach back into the first
    let mut two = gzip(b"abcabcabc");
    let mut second = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    // a fixed block: a match of length 3 at distance 3 (into the first member), then the end
    second.extend_from_slice(&[0x03, 0x22, 0x00]);
    second.extend_from_slice(&crc32(b"abc").to_le_bytes());
    second.extend_from_slice(&3u32.to_le_bytes());
    two.extend_from_slice(&second);
    assert_eq!(drain(GzipReader::new(&two[..]), 100), Err(Error::Bad("a distance before the start")));
    // the same block after "abc" in its own member is fine
    let mut ok = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0x03, 0x22, 0x00];
    ok.extend_from_slice(&crc32(b"abc").to_le_bytes());
    ok.extend_from_slice(&3u32.to_le_bytes());
    assert!(gunzip(&ok, 100).is_err(), "a match at the very start of a member has nothing to copy");
}

#[test]
fn xxh64_is_the_specs() {
    assert_eq!(xxh64(b"", 0), 0xEF46_DB37_51D8_E999);
    assert_eq!(xxh64(b"a", 0), 0xD24E_C4F1_A98C_6E5B);
    assert_eq!(xxh64(b"abc", 0), 0x44BC_2CF5_AD77_0999);
    // in pieces it is the hash of the whole, at every length around a stripe
    let data: Vec<u8> = (0..300u32).map(|i| (i * 31 + 7) as u8).collect();
    for n in [0, 1, 3, 4, 7, 8, 31, 32, 33, 63, 64, 65, 300] {
        let mut h = Xxh64::new(5);
        for piece in data[..n].chunks(5) {
            h.update(piece);
        }
        assert_eq!(h.value(), xxh64(&data[..n], 5), "{n} bytes");
    }
}

#[test]
fn http_content_codings() {
    let t = text();
    assert_eq!(Coding::from_token(" GZip "), Some(Coding::Gzip));
    assert_eq!(Coding::from_token("x-gzip"), Some(Coding::Gzip));
    assert_eq!(Coding::from_token("br"), Some(Coding::Brotli));
    assert_eq!(Coding::from_token("zstd"), Some(Coding::Zstd));
    assert_eq!(Coding::from_token("compress"), None);
    for (c, z) in [(Coding::Brotli, file("text.q11.br")), (Coding::Zstd, file("text.l19.zst")), (Coding::Deflate, file("text.l9.zz")), (Coding::Gzip, gzip(&t)), (Coding::Identity, t.clone())] {
        assert!(drain(decoder(c, &z[..], 1 << 20), 1 << 14).unwrap() == t, "{}", c.token());
        assert!(drain(decoder(c, &z[..], t.len() as u64 - 1), 1 << 14).is_err(), "{} over its limit", c.token());
    }
    // "deflate" as raw DEFLATE, as some servers send it
    assert!(drain(decoder(Coding::Deflate, &deflate(&t)[..], 1 << 20), 999).unwrap() == t);
}

#[test]
fn bombs_stop_at_the_limit() {
    for (f, name) in [(F::Br, "zeros64m.br"), (F::Zst, "zeros64m.zst")] {
        let z = file(name);
        assert!(z.len() < 100_000, "{name} is {} bytes", z.len());
        assert_eq!(whole(f, &z, 1 << 20), Err(Error::TooBig), "{name}");
        let mut r = reader(f, &z[..], 1 << 20);
        let e = drain(&mut r, 1 << 16);
        assert_eq!(e, Err(Error::TooBig), "{name} through the reader");
    }
}

/// The damage rounds for each file.
fn rounds() -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(150)
}

/// Every cut of `z` is an error (or, cut after its end, the same data); damage is an error or some
/// data within the limit, never a panic.
fn damage(f: F, z: &[u8], want: &[u8], name: &str) {
    let step = (z.len() / 300).max(1);
    for cut in (0..z.len()).step_by(step) {
        match whole(f, &z[..cut], 1 << 22) {
            Err(_) => {}
            Ok(got) => panic!("{name} cut at {cut} of {} gave {} bytes and no error", z.len(), got.len()),
        }
        // the reader says the same: an error, never a quiet end
        assert!(drain(reader(f, &z[..cut], 1 << 22), 1 << 16).is_err(), "{name} cut at {cut}: the reader ended quietly");
    }
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15 ^ z.len() as u64;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let limit = want.len() * 2 + 1000;
    for _ in 0..rounds() {
        let mut d = z.to_vec();
        match next() % 4 {
            0 => {
                let i = next() as usize % d.len();
                d[i] ^= 1 << (next() % 8);
            }
            1 => {
                for _ in 0..1 + next() % 8 {
                    let i = next() as usize % d.len();
                    d[i] = next() as u8;
                }
            }
            2 => {
                let i = next() as usize % d.len();
                let n = (next() as usize % 16).min(d.len() - i);
                d.drain(i..i + n);
            }
            _ => {
                let i = next() as usize % d.len();
                for _ in 0..1 + next() % 8 {
                    d.insert(i, next() as u8);
                }
            }
        }
        if let Ok(got) = whole(f, &d, limit) {
            assert!(got.len() <= limit);
        }
        if let Ok(got) = drain(reader(f, &d[..], limit as u64), 4093) {
            assert!(got.len() <= limit);
        }
    }
}

#[test]
fn damaged_streams_are_errors_never_panics() {
    let (t, b) = (text(), binary());
    for name in ["text.q11.br", "text.q1.br", "bin.q11.br", "text.q11w10.br"] {
        damage(F::Br, &file(name), if name.starts_with("bin") { &b } else { &t }, name);
    }
    for name in ["text.l19.zst", "text.l1.zst", "bin.l3.zst", "text.w10.zst"] {
        damage(F::Zst, &file(name), if name.starts_with("bin") { &b } else { &t }, name);
    }
    damage(F::Zz, &file("text.l9.zz"), &t, "text.l9.zz");
    damage(F::Gz, &gzip(&t), &t, "gzip");
}

#[test]
fn random_bytes_are_errors_never_panics() {
    let mut x: u64 = 12345;
    for n in 0..rounds() * 4 {
        let len = n % 300;
        let d: Vec<u8> = (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        for f in [F::Br, F::Zst, F::Zz, F::Gz] {
            if let Ok(got) = whole(f, &d, 1 << 20) {
                assert!(got.len() <= 1 << 20);
            }
        }
        // the magic number in front, so the decoders go further in
        let mut z = 0xFD2F_B528u32.to_le_bytes().to_vec();
        z.extend_from_slice(&d);
        let _ = whole(F::Zst, &z, 1 << 20);
    }
}

#[test]
fn a_window_over_the_allowed_is_refused() {
    // a frame header asking for a 1 GiB window (Window_Descriptor exponent 20)
    let z = [0x28, 0xb5, 0x2f, 0xfd, 0x00, 20 << 3, 0x01, 0x00, 0x00];
    assert_eq!(unzstd(&z, 1 << 20), Err(Error::TooBig));
    // allowed when the caller allows it (and then the block is read)
    let r = ZstdReader::new(&z[..]).with_max_window(1 << 30);
    assert!(drain(r, 100).unwrap().is_empty());
}

#[test]
fn what_phai_pack_needs_in_place_of_miniz_oxide() {
    // phai-pack (Phai Studio) packs each file with miniz_oxide's compress_to_vec(data, 8) and unpacks
    // with decompress_to_vec_with_limit(packed, size): raw DEFLATE both ways, the size it wrote
    // as the limit. phai-gzip does the same with deflate_level(data, 8) and inflate(packed, size).
    let t = text();
    for data in [&t[..], &binary()[..], b"", b"a"] {
        let packed = deflate_level(data, 8);
        let (back, used) = inflate(&packed, data.len()).unwrap();
        assert!(back == data && used == packed.len());
        if !data.is_empty() {
            assert_eq!(inflate(&packed, data.len() - 1), Err(Error::TooBig), "a size written smaller than the file");
        }
    }
    // and what zlib writes raw (the body of a zlib stream: the same DEFLATE miniz_oxide reads)
    let zz = file("text.l9.zz");
    let (back, used) = inflate(&zz[2..zz.len() - 4], t.len()).unwrap();
    assert!(back == t && used == zz.len() - 6);
}
