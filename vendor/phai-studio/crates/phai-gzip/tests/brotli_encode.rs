//! The Brotli encoder (`BrotliEncoder`, `PushEncoder` with `StreamFormat::Brotli`): every quality's
//! output read back by phai-gzip's strict decoder (the stream ends exactly where it says) and by
//! `unbrotli`; text, random bytes, runs, empty input, one byte, input longer than the window and
//! a meta-block; pieces of every size give the same bytes as the whole at once; stored meta-blocks
//! for what does not shrink; far distances, the distance ring's short codes, the code lengths'
//! repeats (alphabets with long runs of unused symbols).

use phai_gzip::{brotli_level, unbrotli, BrotliEncoder, PushDecoder, PushEncoder, Pulled, StreamFormat};

const TEXT: &[u8] = include_bytes!("../testdata/formats/text.txt");

fn encode(data: &[u8], step: usize, quality: u32) -> Vec<u8> {
    let mut e = PushEncoder::new(StreamFormat::Brotli, quality).unwrap();
    let mut out = Vec::new();
    for piece in data.chunks(step.max(1)) {
        e.push(piece, &mut out);
        e.push(&[], &mut out);
    }
    e.finish(&mut out);
    out
}

/// Decoded by the strict decoder in pieces of 7, which must end exactly at the stream's end.
fn decode(packed: &[u8]) -> Vec<u8> {
    let mut d = PushDecoder::strict(StreamFormat::Brotli, u64::MAX);
    for p in packed.chunks(7) {
        d.push(p);
    }
    d.finish();
    let (mut out, mut buf) = (Vec::new(), [0u8; 4096]);
    loop {
        match d.pull(&mut buf).unwrap() {
            Pulled::Data(n) => out.extend_from_slice(&buf[..n]),
            Pulled::End => break,
            Pulled::NeedInput => panic!("cut"),
        }
    }
    assert!(!d.trailing(), "bytes after the end");
    out
}

fn random(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}

fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    let big: Vec<u8> = TEXT.iter().copied().cycle().take(700_000).collect();
    // text with far repeats: a random block, 1 MiB of text, the block again (a distance over 2^20)
    let mut far = random(5000, 7);
    far.extend(TEXT.iter().copied().cycle().take(1 << 20));
    far.extend_from_within(..5000);
    // repeats at the ring's distances and near them (the short codes 4-15)
    let mut ring = Vec::new();
    for i in 0..3000u32 {
        ring.extend_from_slice(format!("<td>{}</td><td>{}</td>", i % 17, i % 5).as_bytes());
    }
    // a few symbols far apart in the alphabet: long runs of zero lengths in the codes
    let sparse: Vec<u8> = random(20_000, 9).iter().map(|&b| [0u8, 77, 200, 255][(b & 3) as usize]).collect();
    vec![
        ("empty", Vec::new()),
        ("one byte", vec![b'a']),
        ("seven bytes", b"abcabca".to_vec()),
        ("text", TEXT.to_vec()),
        ("a run", vec![0u8; 100_000]),
        ("random", random(100_000, 0x1234_5678_9abc_def1)),
        ("text over a meta-block", big),
        ("far", far),
        ("ring", ring),
        ("sparse", sparse),
    ]
}

#[test]
fn every_quality_decodes_to_the_input() {
    for (name, data) in inputs() {
        for quality in [0, 1, 4, 5, 6, 11] {
            let packed = encode(&data, 65536, quality);
            assert!(decode(&packed) == data, "{name} quality {quality}");
            assert!(unbrotli(&packed, usize::MAX).unwrap() == data, "{name} quality {quality} one-shot");
        }
    }
}

#[test]
fn pieces_of_every_size() {
    let data = &TEXT[..TEXT.len().min(20_000)];
    for quality in [1, 5] {
        let whole = encode(data, data.len(), quality);
        for step in (1..=40).chain([100, 1000, 4096, 9999]) {
            let packed = encode(data, step, quality);
            assert_eq!(packed, whole, "quality {quality}: the bytes depend on the pieces ({step})");
        }
        assert!(decode(&whole) == data);
        assert!(brotli_level(data, quality) == whole);
    }
}

#[test]
fn what_does_not_shrink_is_stored() {
    let data = random(300_000, 3);
    let packed = encode(&data, 4096, 5);
    // a stored meta-block costs a few bytes of header for each 256 KiB
    assert!(packed.len() < data.len() + 16, "{} for {}", packed.len(), data.len());
    assert!(decode(&packed) == data);
}

#[test]
fn text_shrinks() {
    let packed = encode(TEXT, 65536, 5);
    assert!(packed.len() * 2 < TEXT.len(), "{} for {}", packed.len(), TEXT.len());
    let run = encode(&[b'x'; 100_000], 65536, 1);
    assert!(run.len() < 100, "{}", run.len());
}

#[test]
fn the_empty_stream() {
    // WBITS 22 (1, then 5 in three bits), ISLAST, ISLASTEMPTY: one byte
    assert_eq!(encode(b"", 1, 5), vec![0x3b]);
}

#[test]
fn small_windows_many_meta_blocks() {
    // a 64 KiB window: meta-blocks of 64 KiB, the input dropped behind the window, distances up to
    // the window's end, the window's bits (9.1) of every size
    let mut far = random(30_000, 11);
    far.extend(TEXT.iter().copied().cycle().take(500_000));
    let len = far.len();
    far.extend_from_within(len - 65_000..len - 60_000);
    for lgwin in [10, 12, 15, 16, 17, 18, 24] {
        for quality in [1, 5] {
            let mut e = BrotliEncoder::with_window(quality, lgwin);
            let mut out = Vec::new();
            for p in far.chunks(7777) {
                e.write(p, &mut out);
            }
            e.finish(&mut out);
            assert!(decode(&out) == far, "window 2^{lgwin} quality {quality}");
        }
    }
}
