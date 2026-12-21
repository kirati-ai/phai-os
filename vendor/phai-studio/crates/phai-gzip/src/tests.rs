use super::*;

/// The inputs of testdata/ (made by Python's gzip module, zlib underneath, as the reference).
fn text() -> Vec<u8> {
    (0..2000).map(|i| format!("บรรทัด {i}: ไผ่ Phai Server อัปเดต {}\n", i * i % 97)).collect::<String>().into_bytes()
}

fn random() -> Vec<u8> {
    let mut x: u64 = 1;
    (0..5000)
        .map(|_| {
            x = (x * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;
            (x >> 16) as u8
        })
        .collect()
}

fn testdata(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)).unwrap()
}

#[test]
fn reads_what_zlib_writes() {
    // level 9 and 1 use dynamic Huffman blocks, level 0 stored ones
    for (file, want) in [("text-9.gz", text()), ("text-1.gz", text()), ("text-0.gz", text()[..20000].to_vec()), ("random-9.gz", random()), ("empty-6.gz", vec![])] {
        assert_eq!(gunzip(&testdata(file), 1 << 24).unwrap(), want, "{file}");
    }
    assert_eq!(gunzip(&testdata("two-members.gz"), 1 << 20).unwrap(), b"first part, second part");
}

#[test]
fn what_it_writes_reads_back() {
    for data in [text(), random(), vec![], vec![7; 100_000], b"abcabcabcabcabcabcabc".to_vec(), (0..=255u8).collect()] {
        let z = gzip(&data);
        assert_eq!(gunzip(&z, 1 << 24).unwrap(), data);
    }
    let t = text();
    let z = gzip(&t);
    assert!(z.len() * 5 < t.len(), "repeated text gets at least 5 times smaller: {} of {}", z.len(), t.len());
    assert_eq!(gzip(&t), z, "the same input, the same file");
    // PHAI_GZIP_OUT=DIR writes the files out, for other programs (gzip -t, Python) to read
    if let Ok(dir) = std::env::var("PHAI_GZIP_OUT") {
        std::fs::write(std::path::Path::new(&dir).join("text.gz"), &z).unwrap();
        std::fs::write(std::path::Path::new(&dir).join("random.gz"), gzip(&random())).unwrap();
        if let Ok(f) = std::env::var("PHAI_GZIP_FILE") {
            std::fs::write(std::path::Path::new(&dir).join("file.gz"), gzip(&std::fs::read(f).unwrap())).unwrap();
        }
    }
}

#[test]
fn bad_data_is_refused() {
    let mut z = gzip(&text());
    let n = z.len();
    z[n - 6] ^= 1; // the CRC
    assert_eq!(gunzip(&z, 1 << 24), Err(Error::Check("CRC-32")));
    let z = gzip(&text());
    assert_eq!(gunzip(&z[..z.len() - 20], 1 << 24), Err(Error::Short));
    assert!(matches!(gunzip(b"PK\x03\x04 is a zip file, not gzip", 100), Err(Error::Bad(_))));
    assert_eq!(gunzip(&gzip(&[0; 10_000]), 9_999), Err(Error::TooBig), "the limit stops a bomb");
    assert_eq!(inflate(&[0b111], 10), Err(Error::Bad("block type 3")));
    // a stored block whose length and complement differ
    assert!(matches!(inflate(&[1, 5, 0, 0, 0], 10), Err(Error::Bad(_))));
    // a distance before the start: fixed block, the match code 257, distance code 0 with nothing written
    let mut w = Writer { out: vec![], bit: 0, bits: 0 };
    w.put(1, 1);
    w.put(1, 2);
    w.literal(257);
    w.code(0, 5);
    assert_eq!(inflate(&w.finish(), 100), Err(Error::Bad("a distance before the start")));
}

#[test]
fn checksums() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926, "the check value of the CRC-32 catalogue");
    assert_eq!(crc32(b""), 0);
}

// ---- the streaming reader, the levels, damage ----

use std::io::Read;

fn lcg(seed: u64) -> impl FnMut() -> u64 {
    let mut x = seed;
    move || {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        x >> 33
    }
}

/// Samples of every kind: text, random, one byte, a short period, runs, and a mix.
fn samples(n: usize) -> Vec<(&'static str, Vec<u8>)> {
    let mut r = lcg(n as u64 + 1);
    let text: Vec<u8> = text().into_iter().cycle().take(n).collect();
    let random: Vec<u8> = (0..n).map(|_| r() as u8).collect();
    let zeros = vec![0u8; n];
    let period: Vec<u8> = (0..n).map(|i| b"abc"[i % 3]).collect();
    let mix: Vec<u8> = (0..n).map(|i| if (i / 700) % 2 == 0 { r() as u8 } else { b"phai"[i % 4] }).collect();
    vec![("text", text), ("random", random), ("zeros", zeros), ("period", period), ("mix", mix)]
}

/// Reads a reader to the end in pieces of `step` bytes.
fn drain<R: Read>(mut r: R, step: usize) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; step];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&buf[..n]);
    }
}

/// A source that gives one byte at a time.
struct Trickle<'a>(&'a [u8]);

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.0.is_empty() || buf.is_empty() {
            return Ok(0);
        }
        buf[0] = self.0[0];
        self.0 = &self.0[1..];
        Ok(1)
    }
}

/// Every stream kind: stored (level 0), fixed (levels 1-9), dynamic (zlib's, testdata/), and
/// several blocks (stored, then fixed, then stored).
fn streams() -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut v = vec![];
    for (name, d) in samples(5000) {
        for level in [0, 1, 6, 9] {
            v.push((format!("{name}-{level}"), deflate_level(&d, level), d.clone()));
        }
    }
    for (file, want) in [("text-9.gz", text()), ("text-1.gz", text()), ("random-9.gz", random())] {
        let z = testdata(file);
        assert_eq!(z[3], 0, "no name or extra in the header of {file}");
        v.push((file.to_string(), z[10..z.len() - 8].to_vec(), want));
    }
    // three blocks by hand: stored "abc", fixed "de", stored "f" (last)
    let mut w = Writer { out: vec![], bit: 0, bits: 0 };
    w.put(0, 1);
    w.put(0, 2);
    w.finish_byte();
    w.out.extend_from_slice(&[3, 0, 0xfc, 0xff, b'a', b'b', b'c']);
    w.put(0, 1);
    w.put(1, 2);
    w.literal(b'd' as u32);
    w.literal(b'e' as u32);
    w.literal(256);
    w.put(1, 1);
    w.put(0, 2);
    w.finish_byte();
    w.out.extend_from_slice(&[1, 0, 0xfe, 0xff, b'f']);
    v.push(("three-blocks".into(), w.finish(), b"abcdef".to_vec()));
    v
}

impl Writer {
    /// Pads to a byte boundary (the zero bits before a stored block's length).
    fn finish_byte(&mut self) {
        while !self.bits.is_multiple_of(8) {
            self.put(0, 1);
        }
        while self.bits > 0 {
            self.out.push(self.bit as u8);
            self.bit >>= 8;
            self.bits = self.bits.saturating_sub(8);
        }
    }
}

#[test]
fn every_level_round_trips_at_every_size() {
    let sizes = [0, 1, 2, 3, 4, 5, 257, 258, 259, 1000, 32767, 32768, 32769, 65535, 65536, 65537, 70_000];
    for n in sizes {
        for (name, d) in samples(n) {
            for level in 0..=10 {
                let z = deflate_level(&d, level);
                let (back, used) = inflate(&z, usize::MAX).unwrap();
                assert!(back == d, "{name} n={n} level={level}");
                assert_eq!(used, z.len(), "the stream is used whole: {name} n={n} level={level}");
                // each block is at most its stored size: 5 bytes for each piece of 65535, each block of at least
                // 16384 symbols, and one byte to the next byte
                assert!(z.len() <= stored_bound(d.len()), "never more than stored: {name} n={n} level={level}: {} of {}", z.len(), d.len());
            }
        }
    }
}

#[test]
fn the_levels_are_ordered_and_text_shrinks() {
    let t: Vec<u8> = text().into_iter().cycle().take(300_000).collect();
    let sizes: Vec<usize> = (0..=9).map(|l| deflate_level(&t, l).len()).collect();
    assert!(sizes[1] < t.len() / 5, "{sizes:?}");
    assert!(sizes[9] <= sizes[1], "a higher level is not larger: {sizes:?}");
    assert_eq!(deflate(&t), deflate_level(&t, 6));
    assert!(sizes[6] < sizes[1], "{sizes:?}");
    // incompressible data is stored, not grown by 12 per cent
    let r = &samples(200_000)[1].1;
    assert!(deflate(r).len() <= stored_bound(r.len()), "{}", deflate(r).len());
}

/// The most a stream of `n` bytes may take: each block at most its stored size (5 bytes for each
/// piece of 65535, each block at least 16384 symbols, so bytes), and the last byte.
fn stored_bound(n: usize) -> usize {
    n + 5 * (n / 65535 + n / 16384 + 2) + 1
}

#[test]
fn block_kinds_are_what_they_say() {
    let kind = |z: &[u8]| (z[0] >> 1) & 3;
    assert_eq!(kind(&deflate_level(&text(), 0)), 0, "stored");
    assert_eq!(kind(&deflate_level(b"abc", 6)), 1, "fixed: a few symbols");
    assert_eq!(kind(&deflate_level(b"", 6)), 1, "fixed: nothing, the end only");
    assert_eq!(kind(&deflate_level(&text(), 6)), 2, "dynamic: text");
    assert_eq!(kind(&deflate_level(&random(), 6)), 0, "stored: random");
    assert_eq!(kind(&testdata("text-9.gz")[10..]), 2, "dynamic");
}

#[test]
fn the_reader_gives_what_inflate_gives_in_every_way_of_reading() {
    for (name, z, want) in streams() {
        assert_eq!(inflate(&z, usize::MAX).map(|x| x.0), Ok(want.clone()), "{name}");
        for step in [1, 3, 100, 4096, 1 << 20] {
            assert_eq!(drain(InflateReader::new(&z[..]), step).unwrap(), want, "{name} step {step}");
        }
        // the source gives a byte at a time
        assert_eq!(drain(InflateReader::new(Trickle(&z)), 7).unwrap(), want, "{name} trickle");
        // what follows the stream is not used, and bytes_used says where the stream ended
        let mut longer = z.clone();
        longer.extend_from_slice(b"TRAILING");
        let (back, used) = inflate(&longer, usize::MAX).unwrap();
        assert_eq!((back, used), (want.clone(), z.len()), "{name}");
        let mut r = InflateReader::new(&longer[..]);
        assert_eq!(drain(&mut r, 999).unwrap(), want);
        assert!(r.is_done());
        assert_eq!(r.bytes_used(), z.len() as u64, "{name}");
        assert_eq!(r.total_out(), want.len() as u64);
    }
}

#[test]
fn big_outputs_pass_through_the_window() {
    // far more than the output buffer, long distances, many blocks of one stream
    let mut r = lcg(5);
    let mut d = Vec::new();
    while d.len() < 1_000_000 {
        let chunk: Vec<u8> = (0..(r() % 40_000) as usize).map(|_| r() as u8).collect();
        d.extend_from_slice(&chunk);
        if d.len() > 30_000 {
            let from = (r() as usize) % (d.len() - 20_000).min(32_000);
            let at = d.len() - 1 - from;
            let piece = d[at.saturating_sub(5000)..at].to_vec();
            d.extend_from_slice(&piece);
        }
    }
    for level in [0, 1, 6, 9] {
        let z = deflate_level(&d, level);
        assert!(drain(InflateReader::new(&z[..]), 70_001).unwrap() == d, "level {level}");
    }
}

#[test]
fn every_truncation_is_an_error_and_never_a_panic() {
    for (name, z, _) in streams() {
        for cut in 0..z.len() {
            assert!(inflate(&z[..cut], 1 << 20).is_err(), "{name} cut at {cut}");
            // (each reader has its buffers: every cut near the ends, one in 9 between)
            if cut < 40 || cut + 40 > z.len() || cut.is_multiple_of(9) {
                assert!(drain(InflateReader::new(&z[..cut]), 64).is_err(), "{name} reader cut at {cut}");
            }
        }
    }
}

#[test]
fn damage_never_panics_and_both_readers_agree() {
    let mut r = lcg(99);
    for (name, z, _) in streams() {
        for _ in 0..300 {
            let mut d = z.clone();
            for _ in 0..1 + r() % 3 {
                let at = r() as usize % d.len().max(1);
                if let Some(b) = d.get_mut(at) {
                    *b ^= 1 << (r() % 8);
                }
            }
            if r().is_multiple_of(8) {
                d.truncate(r() as usize % (d.len() + 1));
            }
            let a = inflate(&d, 1 << 22);
            let b = drain(InflateReader::with_limit(&d[..], 1 << 22), 333);
            match (a, b) {
                (Ok((x, _)), Ok(y)) => assert!(x == y, "{name}"),
                (Err(_), Err(_)) => {}
                (a, b) => panic!("{name}: inflate {:?} but the reader {:?}", a.map(|x| x.0.len()), b.map(|x| x.len())),
            }
        }
    }
    // pure noise, short and long
    for n in [0, 1, 2, 5, 40, 1000, 30_000] {
        for _ in 0..100 {
            let d: Vec<u8> = (0..n).map(|_| r() as u8).collect();
            let _ = inflate(&d, 1 << 20);
            let _ = drain(InflateReader::new(&d[..]), 100);
        }
    }
}

#[test]
fn the_limit_is_exact_for_every_block_kind() {
    for (name, z, want) in streams() {
        let n = want.len();
        assert_eq!(inflate(&z, n).unwrap().0, want, "{name}");
        assert_eq!(drain(InflateReader::with_limit(&z[..], n as u64), 50).unwrap(), want, "{name}");
        if n > 0 {
            assert_eq!(inflate(&z, n - 1), Err(Error::TooBig), "{name}");
            let e = drain(InflateReader::with_limit(&z[..], n as u64 - 1), 50).unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
            assert_eq!(e.get_ref().unwrap().downcast_ref::<Error>(), Some(&Error::TooBig), "{name}");
        }
    }
}

#[test]
fn the_reader_keeps_a_distance_before_the_start_an_error_and_a_source_error_comes_through() {
    let mut w = Writer { out: vec![], bit: 0, bits: 0 };
    w.put(1, 1);
    w.put(1, 2);
    w.literal(b'x' as u32);
    w.literal(257);
    w.code(1, 5); // distance 2 with one byte written
    let z = w.finish();
    let mut r = InflateReader::new(&z[..]);
    let mut buf = [0u8; 10];
    let e = loop {
        match r.read(&mut buf) {
            Ok(n) => assert!(n > 0, "it ended without the error"),
            Err(e) => break e,
        }
    };
    assert_eq!(e.get_ref().unwrap().downcast_ref::<Error>(), Some(&Error::Bad("a distance before the start")));
    assert!(r.read(&mut buf).is_err(), "it stays failed");

    struct Broken(usize);
    impl Read for Broken {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "disk gone"));
            }
            let n = self.0.min(buf.len()).min(3);
            buf[..n].fill(0xff);
            self.0 -= n;
            Ok(n)
        }
    }
    let e = drain(InflateReader::new(Broken(2)), 10).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
}

#[test]
fn the_crc_is_the_bitwise_one() {
    fn slow(bytes: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in bytes {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let mut r = lcg(3);
    let d: Vec<u8> = (0..300).map(|_| r() as u8).collect();
    for start in 0..9 {
        for end in start..d.len() {
            assert_eq!(crc32(&d[start..end]), slow(&d[start..end]), "{start}..{end}");
        }
    }
}

// ---- the compressor's blocks: code lengths, their run lengths, streaming ----

/// The total length of an unlimited Huffman code for these counts: the sum of every merge.
fn huffman_total(freq: &[u32]) -> u64 {
    use std::cmp::Reverse;
    let mut heap: std::collections::BinaryHeap<Reverse<u64>> = freq.iter().filter(|&&f| f > 0).map(|&f| Reverse(f as u64)).collect();
    let mut total = 0;
    while heap.len() > 1 {
        let (Reverse(a), Reverse(b)) = (heap.pop().unwrap(), heap.pop().unwrap());
        total += a + b;
        heap.push(Reverse(a + b));
    }
    total
}

/// Kraft's sum times 2^15: 2^15 when the code is complete.
fn kraft(lens: &[u8]) -> u64 {
    lens.iter().filter(|&&l| l > 0).map(|&l| 1u64 << (15 - l)).sum()
}

#[test]
fn code_lengths_are_limited_complete_and_as_short_as_huffman_when_the_limit_allows() {
    let mut r = lcg(11);
    for case in 0..3000 {
        let n = [2, 3, 19, 30, 286][case % 5];
        let freq: Vec<u32> = (0..n)
            .map(|_| match r() % 4 {
                0 => 0,
                1 => 1 + (r() % 3) as u32,
                2 => 1 + (r() % 1000) as u32,
                _ => 1 + (r() % 100_000) as u32,
            })
            .collect();
        for limit in [7u32, 15] {
            let mut lens = vec![0u8; n];
            if (limit == 7 && n > 128) || n < 2 {
                continue;
            }
            code_lengths(&freq, limit, &mut lens);
            let used = freq.iter().filter(|&&f| f > 0).count();
            assert!(lens.iter().all(|&l| l as u32 <= limit), "{freq:?} {lens:?}");
            assert_eq!(kraft(&lens), 1 << 15, "complete: {freq:?} {lens:?}");
            if used >= 2 {
                for (f, l) in freq.iter().zip(&lens) {
                    assert_eq!(*f > 0, *l > 0, "a length for each symbol counted, and only for those");
                }
                let total: u64 = freq.iter().zip(&lens).map(|(&f, &l)| f as u64 * l as u64).sum();
                let huff = huffman_total(&freq);
                let deepest = *lens.iter().max().unwrap() as u32;
                assert!(total >= huff, "never shorter than Huffman");
                if deepest < limit {
                    assert_eq!(total, huff, "the limit not reached: as short as Huffman: {freq:?}");
                }
            } else {
                assert_eq!(lens.iter().filter(|&&l| l == 1).count(), 2, "one symbol: two codes of 1 bit");
            }
        }
    }
    // counts that grow like Fibonacci's numbers make a Huffman code 29 deep: limited to 15 / 7
    let mut fib = vec![1u32, 1];
    while fib.len() < 30 {
        let k = fib.len();
        fib.push(fib[k - 1] + fib[k - 2]);
    }
    for limit in [15, 7] {
        let mut lens = vec![0u8; 30];
        code_lengths(&fib, limit, &mut lens);
        assert_eq!(*lens.iter().max().unwrap() as u32, limit);
        assert_eq!(kraft(&lens), 1 << 15);
        // longer codes for rarer symbols
        assert!(lens.windows(2).all(|w| w[0] >= w[1]), "{lens:?}");
    }
    // nothing counted: two codes of 1 bit (a complete code to write)
    let mut lens = [0u8; 30];
    code_lengths(&[0; 30], 15, &mut lens);
    assert_eq!(&lens[..3], &[1, 1, 0]);
}

#[test]
fn run_lengths_give_the_lengths_back() {
    let mut r = lcg(12);
    let mut out = Vec::new();
    for case in 0..5000 {
        let n = 1 + (r() % 320) as usize;
        let mut lens = Vec::with_capacity(n);
        while lens.len() < n {
            let v = if r().is_multiple_of(3) { 0 } else { (r() % 16) as u8 };
            let run = [1, 2, 3, 4, 6, 7, 10, 11, 12, 138, 139, 150, 300][(r() % 13) as usize];
            lens.extend(std::iter::repeat_n(v, run.min(n - lens.len())));
        }
        if case == 0 {
            lens = vec![0; 316];
        }
        run_lengths(&lens, &mut out);
        let mut back: Vec<u8> = Vec::new();
        for &(sym, x) in &out {
            match sym {
                0..=15 => back.push(sym),
                16 => {
                    assert!((0..4).contains(&x));
                    let v = *back.last().expect("16 never comes first");
                    back.extend(std::iter::repeat_n(v, 3 + x as usize));
                }
                17 => {
                    assert!(x < 8);
                    back.extend(std::iter::repeat_n(0, 3 + x as usize));
                }
                18 => {
                    assert!(x < 128);
                    back.extend(std::iter::repeat_n(0, 11 + x as usize));
                }
                _ => panic!("symbol {sym}"),
            }
        }
        assert_eq!(back, lens);
    }
}

/// Inputs of 32 KiB or more, of every kind, several blocks long.
fn long_inputs() -> Vec<(&'static str, Vec<u8>)> {
    let mut v = samples(700_000);
    let mut r = lcg(13);
    // a little of everything: text, runs, random, a long period, Thai
    let mut mix = Vec::new();
    while mix.len() < 1_500_000 {
        match r() % 5 {
            0 => mix.extend((0..r() % 30_000).map(|_| r() as u8)),
            1 => mix.extend(std::iter::repeat_n(r() as u8, (r() % 70_000) as usize)),
            2 => mix.extend(text().iter().take((r() % 60_000) as usize)),
            3 => mix.extend((0..r() % 90_000).map(|i| (i % 1531) as u8)),
            _ => mix.extend("ไผ่ไทย ภาษาไทย อัปเดต ".repeat((r() % 900) as usize).bytes()),
        }
    }
    v.push(("everything", mix));
    v.push(("just over the window", text().into_iter().cycle().take(32_768).collect()));
    v
}

#[test]
fn the_stream_gives_the_bytes_of_the_whole_in_any_pieces() {
    let mut r = lcg(14);
    for (name, d) in long_inputs() {
        for level in [0, 1, 4, 6, 9] {
            let whole = deflate_level(&d, level);
            assert!(inflate(&whole, usize::MAX).unwrap().0 == d, "{name} level {level}");
            for step in [1usize, 7, 4096, 65_539, 1 << 20, 0] {
                if step == 1 && (level > 1 || d.len() > 800_000) {
                    continue;
                }
                let mut z = Vec::new();
                let mut s = Deflater::new(level);
                let mut at = 0;
                while at < d.len() {
                    // 0: pieces of every size
                    let k = if step == 0 { 1 + (r() % 200_000) as usize } else { step }.min(d.len() - at);
                    s.write(&d[at..at + k], &mut z);
                    at += k;
                }
                assert_eq!(s.total_in(), d.len() as u64);
                s.finish(&mut z);
                assert!(z == whole, "{name} level {level} in pieces of {step}: {} and {} bytes", z.len(), whole.len());
            }
        }
    }
    // a stream of nothing, of a little, and short ones: the same bytes as the whole at once too
    let short: Vec<u8> = (0..20_000u32).map(|i| (i * 7 % 251) as u8 ^ (i >> 9) as u8).collect();
    for d in [&b""[..], b"x", b"abcabcabcabc", &short[..], &short[..1000]] {
        for level in [0, 1, 6, 9] {
            for step in [1usize, 333, 1 << 20] {
                let mut z = Vec::new();
                let mut s = Deflater::new(level);
                for p in d.chunks(step) {
                    s.write(p, &mut z);
                }
                s.finish(&mut z);
                assert_eq!(inflate(&z, 1 << 20).unwrap().0, d);
                assert!(z == deflate_level(d, level), "{} bytes, level {level}, pieces of {step}", d.len());
            }
        }
    }
}

#[test]
fn every_kind_of_block_round_trips_through_both_readers() {
    for (name, d) in long_inputs() {
        for level in 0..=9 {
            let z = deflate_level(&d, level);
            let kinds = block_kinds(&z, d.len());
            assert!(drain(InflateReader::new(&z[..]), 65_536).unwrap() == d, "{name} level {level}");
            assert!(z.len() <= stored_bound(d.len()), "{name} level {level}");
            if name == "everything" && level > 0 {
                assert!(kinds[0] > 0 && kinds[2] > 0, "{name} level {level}: stored and dynamic blocks: {kinds:?}");
            }
        }
    }
}

/// How many blocks of each kind (stored, fixed, dynamic) a stream has, as the reader saw them.
fn block_kinds(z: &[u8], n: usize) -> [usize; 3] {
    let mut r = InflateReader::new(z);
    assert_eq!(drain(&mut r, 1 << 16).unwrap().len(), n);
    r.kinds
}

#[test]
fn the_crc_in_pieces_is_the_crc_of_the_whole() {
    let d = &samples(100_000)[4].1;
    let mut c = Crc32::new();
    let mut at = 0;
    let mut r = lcg(15);
    while at < d.len() {
        let k = ((r() % 5000) as usize).min(d.len() - at);
        c.update(&d[at..at + k]);
        at += k;
    }
    assert_eq!(c.value(), crc32(d));
    assert_eq!(Crc32::new().value(), 0);
}

#[test]
fn the_brotli_dictionary_is_rfc_7932s() {
    // Appendix A: 122,784 bytes (SHA-256 20e42eb1...35c70 when it was taken from the RFC's text)
    let d = &crate::brotli::DICTIONARY[..];
    assert_eq!(d.len(), 122_784);
    assert_eq!(crate::brotli::DOFFSET[25] as usize, d.len(), "the words of every length fill it exactly");
    assert_eq!(crc32(d), 0x5136_cb04);
    assert_eq!(&d[..16], b"timedownlifeleft");
}

#[test]
fn the_word_transforms_are_appendix_bs() {
    use crate::brotli::transform_for_tests as t;
    assert_eq!(t(b"time", 0), b"time");
    assert_eq!(t(b"time", 1), b"time ");
    assert_eq!(t(b"time", 3), b"ime"); // omit first 1
    assert_eq!(t(b"time", 4), b"Time "); // upper first, " "
    assert_eq!(t(b"time", 5), b"time the ");
    assert_eq!(t(b"time", 12), b"tim"); // omit last 1
    assert_eq!(t(b"time", 44), b"TIME"); // upper all
    assert_eq!(t(b"time", 9), b"Time");
    // omitting more than the word leaves only the prefix and suffix
    assert_eq!(t(b"time", 54), b""); // omit first 9
    // the simple upper case of two- and three-byte characters (Appendix B's ToUpperCase)
    assert_eq!(t("é".as_bytes(), 44), [0xc3, 0xa9 ^ 32]);
    assert_eq!(t("ไผ่".as_bytes(), 44), [0xe0, 0xb9, 0x84 ^ 5, 0xe0, 0xb8, 0x9c ^ 5, 0xe0, 0xb9, 0x88 ^ 5]);
    // a character cut short at the word's end changes nothing past it
    assert_eq!(t(&[b'a', 0xe0, 0xb9], 44), [b'A', 0xe0, 0xb9]);
}

#[test]
fn blocks_of_literals_two_at_a_time() {
    // data that does not match itself and whose codes are of many lengths (3 to 13 bits): long
    // blocks of literals, decoded two at a time once a block has enough of them; every length of
    // limit around the end, and pieces of every size, give the same bytes
    let mut next = lcg(21);
    let mut data = Vec::new();
    while data.len() < 300_000 {
        // a skewed alphabet: symbol k about half as often as k - 1
        let x = next() as u32;
        data.push((x | 0x8000_0000).trailing_zeros() as u8 * 7 + (x >> 24 & 3) as u8);
    }
    let z = deflate_level(&data, 6);
    for limit in [data.len(), data.len() + 1, data.len() + 5000] {
        assert!(inflate(&z, limit).unwrap().0 == data, "limit {limit}");
    }
    for short in [1, 2, 3, 1000] {
        assert_eq!(inflate(&z, data.len() - short), Err(Error::TooBig), "{short} short");
        let mut r = InflateReader::with_limit(&z[..], (data.len() - short) as u64);
        assert!(r.read_to_end(&mut Vec::new()).is_err(), "{short} short, reader");
    }
    for step in [1, 7, 4096, 70_000] {
        let (mut r, mut out, mut buf) = (InflateReader::new(&z[..]), Vec::new(), vec![0u8; step]);
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        assert!(out == data, "pieces of {step}");
    }
}

#[test]
fn inflate_into_one_buffer_keeps_its_limit_and_its_bytes() {
    // inflate() decodes straight into the buffer it gives back: as the reader does, at every size
    // around its steps (64 KiB reserved at least, 256 KiB cleared at a time, then doubling), for
    // output far past 64 times the input, and with the limit just met and just missed
    let mut next = lcg(7);
    let mut mixed = Vec::new();
    while mixed.len() < 700_000 {
        let run = (next() % 300) as usize;
        let b = next() as u8;
        if next().is_multiple_of(2) {
            mixed.extend(std::iter::repeat_n(b, run));
        } else {
            mixed.extend((0..run).map(|_| next() as u8));
        }
    }
    let zeros = vec![0u8; 3 << 20];
    for data in [&mixed[..], &zeros[..], &mixed[..65_000], &mixed[..262_400], &mixed[..1]] {
        let z = deflate(data);
        let mut want = Vec::new();
        InflateReader::new(&z[..]).read_to_end(&mut want).unwrap();
        assert_eq!(want, data);
        let (got, used) = inflate(&z, data.len()).unwrap();
        assert!(got == data && used == z.len(), "{} bytes", data.len());
        assert_eq!(inflate(&z, data.len() + 1000).unwrap().0, data);
        if !data.is_empty() {
            assert_eq!(inflate(&z, data.len() - 1), Err(Error::TooBig));
        }
    }
}

#[test]
fn short_patterns_in_long_runs_copy_right() {
    // pixels of 2 to 7 bytes repeated (PNG rows): matches at distances under 8, longer than 16,
    // at every place in the buffer, through inflate() and the reader read a little at a time
    let mut next = lcg(11);
    let mut data = Vec::new();
    while data.len() < 400_000 {
        let d = 2 + (next() % 6) as usize;
        let pat: Vec<u8> = (0..d).map(|_| next() as u8).collect();
        let n = 17 + (next() % 400) as usize;
        data.extend((0..n).map(|i| pat[i % d]));
        data.extend((0..(next() % 5)).map(|_| next() as u8));
    }
    for level in [1, 6, 9] {
        let z = deflate_level(&data, level);
        assert_eq!(inflate(&z, data.len()).unwrap().0, data);
        assert_eq!(drain(InflateReader::new(&z[..]), 1000).unwrap(), data);
    }
}
