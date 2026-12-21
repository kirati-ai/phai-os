//! `PushEncoder`: gzip, zlib and raw DEFLATE written from pieces pushed one by one (a page's
//! `CompressionStream`), read back by phai-gzip's own strict decoder (the format the stream says and
//! nothing after it) and by the one-shot readers; pieces of every size give a stream that decodes
//! to the whole; text, random bytes, runs, empty input and empty pieces; the bytes do not depend on
//! how the input was cut (for inputs the Deflater gathers the same blocks for).

use phai_gzip::{gunzip, inflate, unzlib, PushDecoder, PushEncoder, Pulled, StreamFormat};

const TEXT: &[u8] = include_bytes!("../testdata/formats/text.txt");
const FORMATS: [StreamFormat; 3] = [StreamFormat::Gzip, StreamFormat::Zlib, StreamFormat::DeflateRaw];

fn encode(format: StreamFormat, data: &[u8], step: usize, level: u32) -> Vec<u8> {
    let mut e = PushEncoder::new(format, level).unwrap();
    let mut out = Vec::new();
    for piece in data.chunks(step.max(1)) {
        e.push(piece, &mut out);
        e.push(&[], &mut out);
    }
    e.finish(&mut out);
    out
}

/// Decoded by the strict decoder in pieces of 7, which must end exactly at the stream's end.
fn decode(format: StreamFormat, packed: &[u8]) -> Vec<u8> {
    let mut d = PushDecoder::strict(format, u64::MAX);
    for p in packed.chunks(7) {
        d.push(p);
    }
    d.finish();
    let (mut out, mut buf) = (Vec::new(), [0u8; 4096]);
    loop {
        match d.pull(&mut buf).unwrap() {
            Pulled::Data(n) => out.extend_from_slice(&buf[..n]),
            Pulled::End => break,
            Pulled::NeedInput => panic!("{format:?}: cut"),
        }
    }
    assert!(!d.trailing(), "{format:?}: bytes after the end");
    out
}

fn one_shot(format: StreamFormat, packed: &[u8]) -> Vec<u8> {
    match format {
        StreamFormat::Gzip => gunzip(packed, usize::MAX).unwrap(),
        StreamFormat::Zlib => unzlib(packed, usize::MAX).unwrap(),
        _ => inflate(packed, usize::MAX).unwrap().0,
    }
}

fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    let mut x = 0x1234_5678_9abc_def1u64;
    let random: Vec<u8> = (0..100_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
    let big: Vec<u8> = TEXT.iter().copied().cycle().take(600_000).collect();
    vec![
        ("empty", Vec::new()),
        ("one byte", vec![b'a']),
        ("text", TEXT.to_vec()),
        ("a run", vec![0u8; 100_000]),
        ("random", random),
        ("text over the Deflater's buffer", big),
    ]
}

#[test]
fn every_format_decodes_to_the_input() {
    for format in FORMATS {
        for (name, data) in inputs() {
            // level 9 on the short inputs only (its long chains are slow in a debug build)
            let levels: &[u32] = if data.len() < 100_000 { &[0, 1, 6, 9] } else { &[0, 1, 6] };
            for &level in levels {
                let packed = encode(format, &data, 65536, level);
                assert!(decode(format, &packed) == data, "{format:?} {name} level {level}");
                assert!(one_shot(format, &packed) == data, "{format:?} {name} level {level} one-shot");
            }
        }
    }
}

#[test]
fn pieces_of_every_size() {
    let data = &TEXT[..TEXT.len().min(20_000)];
    for format in FORMATS {
        let whole = encode(format, data, data.len(), 6);
        for step in (1..=40).chain([100, 1000, 4096, 9999]) {
            let packed = encode(format, data, step, 6);
            assert!(decode(format, &packed) == data, "{format:?} in pieces of {step}");
            assert_eq!(packed, whole, "{format:?}: the bytes depend on the pieces ({step})");
        }
    }
}

#[test]
fn the_headers_and_trailers() {
    let g = encode(StreamFormat::Gzip, b"abc", 1, 6);
    assert_eq!(&g[..4], &[0x1f, 0x8b, 8, 0]);
    assert_eq!(&g[g.len() - 4..], &3u32.to_le_bytes());
    let z = encode(StreamFormat::Zlib, b"abc", 1, 6);
    assert_eq!(z[0], 0x78);
    assert_eq!((u16::from(z[0]) << 8 | u16::from(z[1])) % 31, 0);
    assert_eq!(&z[z.len() - 4..], &phai_gzip::adler32(b"abc").to_be_bytes());
    assert!(PushEncoder::new(StreamFormat::Brotli, 6).is_ok());
}

#[test]
fn the_bytes_of_the_one_shot() {
    // the streaming encoder gives what deflate(), zlib() and gzip() give for the whole at once
    for (name, data) in inputs() {
        assert!(encode(StreamFormat::DeflateRaw, &data, 65536, 6) == phai_gzip::deflate(&data), "{name} raw");
        assert!(encode(StreamFormat::Zlib, &data, 65536, 6) == phai_gzip::zlib(&data), "{name} zlib");
        let (g, one) = (encode(StreamFormat::Gzip, &data, 65536, 6), phai_gzip::gzip(&data));
        // the one-shot gzip() says OS 3 (Unix); the stream says 255 (unknown), as it cannot know
        assert!(g[..9] == one[..9] && g[10..] == one[10..], "{name} gzip");
    }
}
