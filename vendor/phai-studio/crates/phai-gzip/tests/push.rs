//! `PushDecoder`: the input pushed in pieces that end at any byte, as an event loop gets an HTTP
//! body. What comes out must be what the whole stream read at once gives, byte for byte and error
//! for error; nothing that can be decoded may be held back until the next piece; an empty body is
//! empty; padding after the end is ignored; codings one inside another are undone in order; a bomb
//! stops at the limit; the pieces waiting never pile up. The damage rounds are short by default;
//! PHAI_FUZZ_ROUNDS=N gives each file N rounds.

use phai_gzip::*;
use std::io::Read;

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/testdata/formats/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Everything `data` decodes to, pushed in pieces whose sizes go round `steps`; after each push,
/// pulled until the decoder needs more (and then nothing may be waiting in it).
fn pushed(codings: &[Coding], data: &[u8], steps: &[usize], limit: u64) -> Result<Vec<u8>, Error> {
    let mut d = PushDecoder::new(codings, limit);
    let mut out = Vec::new();
    let mut buf = vec![0u8; 3000];
    let mut at = 0;
    let mut k = 0;
    loop {
        match d.pull(&mut buf)? {
            Pulled::Data(n) => out.extend_from_slice(&buf[..n]),
            Pulled::End => return Ok(out),
            Pulled::NeedInput => {
                assert_eq!(d.waiting(), 0, "it asked for more with input still waiting");
                if at == data.len() {
                    d.finish();
                    continue;
                }
                let n = steps[k % steps.len()].min(data.len() - at);
                k += 1;
                d.push(&data[at..at + n]);
                at += n;
            }
        }
    }
}

/// The same read at once, through the blocking readers.
fn whole(codings: &[Coding], data: &[u8], limit: u64) -> Result<Vec<u8>, Error> {
    if data.is_empty() {
        return Ok(Vec::new());
    }
    let mut r: Box<dyn Read> = Box::new(data);
    for &c in codings.iter().rev() {
        r = decoder(c, r, limit);
    }
    let mut out = Vec::new();
    r.read_to_end(&mut out).map_err(|e| e.get_ref().and_then(|x| x.downcast_ref::<Error>()).cloned().unwrap_or(Error::Bad("io")))?;
    Ok(out)
}

const STEPS: [&[usize]; 7] = [&[1], &[2], &[3, 1, 4, 1, 5, 9, 2, 6], &[7, 13], &[64], &[1000, 1], &[1 << 16]];

fn every_way(codings: &[Coding], z: &[u8], want: &[u8], name: &str) {
    assert_eq!(whole(codings, z, u64::MAX).as_deref(), Ok(want), "{name}: read whole");
    for steps in STEPS {
        // a byte or two at a time is slow in a debug build: the small files take them, the cut
        // and damage tests take them for every format
        if (steps == [1] && z.len() > 8_000) || (steps == [2] && z.len() > 30_000) {
            continue;
        }
        let got = pushed(codings, z, steps, u64::MAX);
        assert!(got.as_deref() == Ok(want), "{name}: pushed in pieces of {steps:?}: {:?}", got.map(|g| g.len()));
    }
}

fn text() -> Vec<u8> {
    file("text.txt")
}

#[test]
fn every_format_pushed_in_pieces_of_every_size() {
    let t = text();
    let b = file("bin.dat");
    for (name, want) in [("text.q0.br", &t), ("text.q5.br", &t), ("text.q11.br", &t), ("text.q11w10.br", &t), ("text.q5w24.br", &t), ("bin.q2.br", &b), ("bin.q11.br", &b)] {
        every_way(&[Coding::Brotli], &file(name), want, name);
    }
    for (name, want) in [("text.l1.zst", &t), ("text.l19.zst", &t), ("text.plain.zst", &t), ("text.w10.zst", &t), ("bin.l3.zst", &b)] {
        every_way(&[Coding::Zstd], &file(name), want, name);
    }
    every_way(&[Coding::Zstd], &file("multi.zst"), &whole(&[Coding::Zstd], &file("multi.zst"), u64::MAX).unwrap(), "multi.zst");
    for (name, want) in [("text.l1.zz", &t), ("text.l9.zz", &t)] {
        every_way(&[Coding::Deflate], &file(name), want, name);
    }
    for level in [0, 1, 6, 9] {
        every_way(&[Coding::Gzip], &gzip_level(&t, level), &t, "gzip");
        every_way(&[Coding::Deflate], &zlib_level(&t, level), &t, "zlib");
        every_way(&[Coding::Deflate], &deflate_level(&b, level), &b, "raw deflate");
    }
}

fn gzip_level(data: &[u8], level: u32) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    out.extend(deflate_level(data, level));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

#[test]
fn a_gzip_header_with_every_field_split_anywhere() {
    let t = b"Phai \xe0\xb9\x84\xe0\xb8\x9c\xe0\xb9\x88 pushed".to_vec();
    let g = gzip(&t);
    // FEXTRA, FNAME, FCOMMENT and FHCRC, the name 3000 bytes long
    let mut h = vec![0x1f, 0x8b, 8, 4 | 8 | 16 | 2, 0, 0, 0, 0, 0, 3];
    h.extend_from_slice(&5u16.to_le_bytes());
    h.extend_from_slice(b"extra");
    h.extend(std::iter::repeat_n(b'n', 3000));
    h.push(0);
    h.extend_from_slice(b"a comment\0");
    let c = crc32(&h) as u16;
    h.extend_from_slice(&c.to_le_bytes());
    h.extend_from_slice(&g[10..]);
    every_way(&[Coding::Gzip], &h, &t, "gzip with every header field");
}

#[test]
fn members_padding_empty_bodies_and_codings_inside_codings() {
    let t = text();
    // two members joined, and zeros after the last (padding a server added)
    let mut two = gzip(&t[..1000]);
    two.extend(gzip(&t[1000..]));
    every_way(&[Coding::Gzip], &two, &t, "two members");
    let mut padded = gzip(&t);
    padded.extend_from_slice(&[0; 7]);
    every_way(&[Coding::Gzip], &padded, &t, "padding after the member");
    // an empty body (HEAD, 204, 304) is empty whatever the coding says
    for c in [Coding::Gzip, Coding::Deflate, Coding::Brotli, Coding::Zstd, Coding::Identity] {
        assert_eq!(pushed(&[c], &[], &[1], u64::MAX), Ok(vec![]), "{c:?}: an empty body");
    }
    // "Content-Encoding: br, gzip": brotli'd, then gzipped; undone gzip first
    let br = file("text.q5.br");
    every_way(&[Coding::Brotli, Coding::Gzip], &gzip(&br), &t, "br, gzip");
    // "gzip, identity, deflate"
    every_way(&[Coding::Gzip, Coding::Identity, Coding::Deflate], &zlib(&gzip(&t)), &t, "gzip, identity, deflate");
    // no coding: the bytes as they are
    every_way(&[], &t, &t, "identity");
    every_way(&[Coding::Identity], &t, &t, "identity");
}

/// A stream cut short is an error, the same as read whole; cut at every place in a small one.
#[test]
fn a_cut_stream_is_an_error_wherever_it_is_cut() {
    let t = &text()[..3000];
    for (c, z) in [(Coding::Gzip, gzip(t)), (Coding::Deflate, zlib(t)), (Coding::Brotli, file("empty.br")), (Coding::Zstd, file("empty.zst"))] {
        for cut in 1..z.len() {
            let w = whole(&[c], &z[..cut], u64::MAX);
            assert!(w.is_err(), "{c:?} cut at {cut} read whole");
            for steps in [&[1usize][..], &[5, 2]] {
                assert_eq!(pushed(&[c], &z[..cut], steps, u64::MAX), w, "{c:?} cut at {cut}, pieces {steps:?}");
            }
        }
    }
    for name in ["text.q11.br", "text.l19.zst"] {
        let z = file(name);
        let c = if name.ends_with(".br") { Coding::Brotli } else { Coding::Zstd };
        for cut in (1..z.len()).step_by(211) {
            assert_eq!(pushed(&[c], &z[..cut], &[13, 7], u64::MAX), whole(&[c], &z[..cut], u64::MAX), "{name} cut at {cut}");
        }
    }
}

/// What a piece makes decodable comes out before the next piece: a flushed block is not held
/// back (a server sending events, a page streaming its HTML).
#[test]
fn nothing_decodable_is_held_back() {
    // raw DEFLATE: a stored block that is not the last, as a flush leaves it, then the last
    let mut raw = Vec::new();
    for (i, part) in [&b"first event\n"[..], b"second event\n"].into_iter().enumerate() {
        raw.push(i as u8); // BFINAL, BTYPE 00
        raw.extend_from_slice(&(part.len() as u16).to_le_bytes());
        raw.extend_from_slice(&(!(part.len() as u16)).to_le_bytes());
        raw.extend_from_slice(part);
    }
    let first = 5 + 12;
    each_piece_comes_out(&[Coding::Deflate], &raw, &[(first, b"first event\n".len()), (raw.len(), 13)]);

    // gzip of a long text: its first blocks come out before the rest has come
    let t = text();
    let g = gzip(&t);
    let mut d = PushDecoder::new(&[Coding::Gzip], u64::MAX);
    d.push(&g[..g.len() / 2]);
    let early = pull_all(&mut d);
    assert!(early.len() > t.len() / 4 && t.starts_with(&early), "{} bytes out of half the stream", early.len());

    // Zstandard: raw blocks, each out as soon as it has come
    let mut z = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x00]; // magic; no checksum, no size, window 1 KiB
    let parts: [&[u8]; 2] = [b"block one ", b"block two"];
    let mut ends = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let last = (i == 1) as u32;
        let h = last | (p.len() as u32) << 3;
        z.extend_from_slice(&h.to_le_bytes()[..3]);
        z.extend_from_slice(p);
        ends.push((z.len(), p.len()));
    }
    each_piece_comes_out(&[Coding::Zstd], &z, &ends);

    // Brotli: uncompressed meta-blocks (9.2), then the empty last one
    let mut w = Bits::default();
    w.put(0, 1); // WBITS 16
    let mut ends = Vec::new();
    for p in [&b"meta one "[..], b"meta two"] {
        w.put(0, 1); // ISLAST 0
        w.put(0, 2); // four nibbles
        w.put(p.len() as u32 - 1, 16);
        w.put(1, 1); // ISUNCOMPRESSED
        w.align();
        w.bytes.extend_from_slice(p);
        w.n += 8 * p.len() as u32;
        ends.push((w.bytes.len(), p.len()));
    }
    w.put(1, 1);
    w.put(1, 1); // ISLAST, ISLASTEMPTY
    w.align();
    let n = w.bytes.len();
    ends.push((n, 0));
    each_piece_comes_out(&[Coding::Brotli], &w.bytes, &ends);
}

/// Pushes `z` up to each end in turn; after each, exactly `n` more bytes must have come out.
fn each_piece_comes_out(c: &[Coding], z: &[u8], ends: &[(usize, usize)]) {
    let mut d = PushDecoder::new(c, u64::MAX);
    let mut at = 0;
    for &(end, n) in ends {
        d.push(&z[at..end]);
        at = end;
        assert_eq!(pull_all(&mut d).len(), n, "{c:?}: the piece up to {end}");
    }
    d.finish();
    let mut buf = [0u8; 64];
    assert_eq!(d.pull(&mut buf), Ok(Pulled::End));
}

fn pull_all(d: &mut PushDecoder) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 4096];
    loop {
        match d.pull(&mut buf) {
            Ok(Pulled::Data(n)) => out.extend_from_slice(&buf[..n]),
            Ok(Pulled::NeedInput) | Ok(Pulled::End) => return out,
            Err(e) => panic!("{e}"),
        }
    }
}

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, bits: u32) {
        for i in 0..bits {
            if self.n.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let b = (v >> i) & 1;
            *self.bytes.last_mut().unwrap() |= (b as u8) << (self.n % 8);
            self.n += 1;
        }
    }
    fn align(&mut self) {
        self.n = self.n.div_ceil(8) * 8;
    }
}

#[test]
fn a_bomb_stops_at_the_limit_pushed_or_not() {
    for (c, name) in [(Coding::Brotli, "zeros64m.br"), (Coding::Zstd, "zeros64m.zst")] {
        let z = file(name);
        assert_eq!(pushed(&[c], &z, &[1000], 1 << 20), Err(Error::TooBig), "{name}");
    }
    let g = gzip(&vec![0u8; 4 << 20]);
    assert_eq!(pushed(&[Coding::Gzip], &g, &[333], 1 << 20), Err(Error::TooBig));
    // a gzip inside a gzip: each layer has the limit
    assert_eq!(pushed(&[Coding::Gzip, Coding::Gzip], &gzip(&g), &[333], 1 << 20), Err(Error::TooBig));
}

fn rounds() -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(40)
}

/// Damaged streams pushed in random pieces give what they give read whole: the same bytes or the
/// same error, never a panic or a hang.
#[test]
fn damaged_streams_pushed_give_what_they_give_read_whole() {
    let t = text();
    let cases: Vec<(Coding, Vec<u8>)> = vec![
        (Coding::Gzip, gzip(&t[..20_000])),
        (Coding::Deflate, zlib_level(&t[..20_000], 9)),
        (Coding::Brotli, file("text.q5.br")),
        (Coding::Brotli, file("bin.q2.br")),
        (Coding::Zstd, file("text.l3.zst")),
    ];
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for (c, z) in &cases {
        for _ in 0..rounds() {
            let mut d = z.clone();
            for _ in 0..1 + next() % 3 {
                let i = (next() % d.len() as u64) as usize;
                d[i] ^= 1 << (next() % 8);
            }
            let steps = [1 + (next() % 300) as usize, 1 + (next() % 5) as usize];
            assert_eq!(pushed(&[*c], &d, &steps, 1 << 22), whole(&[*c], &d, 1 << 22), "{c:?} damaged, pieces {steps:?}");
        }
    }
}

/// Random bytes, alone and after each format's magic, pushed in pieces: what read whole gives.
#[test]
fn random_bytes_pushed_give_what_they_give_read_whole() {
    let mut x: u64 = 777;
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
        for (c, magic) in [(Coding::Brotli, &[][..]), (Coding::Zstd, &[0x28, 0xb5, 0x2f, 0xfd][..]), (Coding::Deflate, &[0x78, 0x9c][..]), (Coding::Deflate, &[][..]), (Coding::Gzip, &[0x1f, 0x8b, 8][..])] {
            let mut z = magic.to_vec();
            z.extend_from_slice(&d);
            if z.is_empty() {
                continue;
            }
            assert_eq!(pushed(&[c], &z, &[1, 7], 1 << 20), whole(&[c], &z, 1 << 20), "{c:?} random {n}");
        }
    }
}
