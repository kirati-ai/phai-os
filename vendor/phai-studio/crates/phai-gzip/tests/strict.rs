//! `PushDecoder::strict`: the Compression Streams Standard's `DecompressionStream`. One stream of
//! one format; pieces of every size give the whole; empty input is cut; input after the end is
//! `trailing` (after the output before it); the formats are not mixed up.

use phai_gzip::{PushDecoder, Pulled, StreamFormat};

const TEXT: &[u8] = include_bytes!("../testdata/formats/text.txt");
const BR: &[u8] = include_bytes!("../testdata/formats/text.q5.br");

/// Pushes `packed` in pieces of `step` (what is left of it once the end has been pulled goes in
/// after, as a page writes on), then `extra`: the output, how it ended, and `trailing`.
fn run(format: StreamFormat, packed: &[u8], step: usize, extra: &[u8]) -> (Vec<u8>, Result<(), phai_gzip::Error>, bool) {
    let mut d = PushDecoder::strict(format, 1 << 24);
    let (mut out, mut buf, mut at) = (Vec::new(), [0u8; 4096], 0);
    let r = loop {
        match d.pull(&mut buf) {
            Ok(Pulled::Data(n)) => out.extend_from_slice(&buf[..n]),
            Ok(Pulled::End) => {
                d.push(&packed[at..]);
                d.push(extra);
                break Ok(());
            }
            Ok(Pulled::NeedInput) if at == packed.len() => d.finish(),
            Ok(Pulled::NeedInput) => {
                let e = (at + step).min(packed.len());
                d.push(&packed[at..e]);
                at = e;
            }
            Err(e) => break Err(e),
        }
    };
    (out, r, d.trailing())
}

fn streams() -> Vec<(StreamFormat, Vec<u8>)> {
    vec![
        (StreamFormat::Gzip, phai_gzip::gzip(TEXT)),
        (StreamFormat::Zlib, phai_gzip::zlib(TEXT)),
        (StreamFormat::DeflateRaw, phai_gzip::deflate(TEXT)),
        (StreamFormat::Brotli, BR.to_vec()),
    ]
}

#[test]
fn every_format_in_pieces_of_every_size() {
    for (format, packed) in streams() {
        for step in (1..=24).chain([100, 4096, packed.len()]) {
            let (out, r, trailing) = run(format, &packed, step, &[]);
            assert!(r.is_ok() && out == TEXT && !trailing, "{format:?} in pieces of {step}: {r:?}");
        }
    }
}

#[test]
fn input_after_the_end_is_trailing_after_the_output() {
    for (format, packed) in streams() {
        // in the same piece as the end, in a piece of its own before the end is pulled, and after
        let mut joined = packed.clone();
        joined.push(0);
        for step in [1, 7, joined.len()] {
            let (out, r, trailing) = run(format, &joined, step, &[]);
            assert!(r.is_ok() && out == TEXT && trailing, "{format:?} pad in pieces of {step}: {r:?}");
        }
        let (out, r, trailing) = run(format, &packed, packed.len(), b"x");
        assert!(r.is_ok() && out == TEXT && trailing, "{format:?} pushed after the end");
        // a second gzip member is input after the end too
        if format == StreamFormat::Gzip {
            let two = [packed.clone(), packed.clone()].concat();
            let (out, r, trailing) = run(format, &two, 1000, &[]);
            assert!(r.is_ok() && out == TEXT && trailing, "two members");
        }
    }
}

#[test]
fn empty_and_cut_input_are_errors() {
    for (format, packed) in streams() {
        let (_, r, _) = run(format, &[], 1, &[]);
        assert!(r.is_err(), "{format:?} empty");
        for cut in [1, packed.len() / 2, packed.len() - 1] {
            let (_, r, _) = run(format, &packed[..cut], 5, &[]);
            assert!(r.is_err(), "{format:?} cut at {cut}");
        }
    }
}

#[test]
fn the_formats_are_not_mixed_up() {
    // "deflate" is zlib only: raw DEFLATE is refused; "deflate-raw" does not read a zlib stream as
    // its data; "gzip" takes nothing else
    let (out, r, _) = run(StreamFormat::Zlib, &phai_gzip::deflate(TEXT), 1000, &[]);
    assert!(r.is_err() || out != TEXT, "zlib given raw");
    let (out, r, _) = run(StreamFormat::DeflateRaw, &phai_gzip::zlib(TEXT), 1000, &[]);
    assert!(r.is_err() || out != TEXT, "raw given zlib");
    let (_, r, _) = run(StreamFormat::Gzip, &phai_gzip::zlib(TEXT), 1000, &[]);
    assert!(r.is_err(), "gzip given zlib");
}

#[test]
fn the_web_platform_tests_vectors() {
    // compression/decompression-empty-input.any.js: streams of nothing
    for (format, packed) in [
        (StreamFormat::Gzip, &[31u8, 139, 8, 0, 0, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]),
        (StreamFormat::Zlib, &[120, 156, 3, 0, 0, 0, 0, 1][..]),
        (StreamFormat::DeflateRaw, &[1, 0, 0, 255, 255][..]),
    ] {
        let (out, r, trailing) = run(format, packed, packed.len(), &[]);
        assert!(r.is_ok() && out.is_empty() && !trailing, "{format:?}: {r:?}");
    }
}

#[test]
fn random_and_mangled_input_never_panics() {
    // bytes of no format and valid streams with bytes changed, in random pieces: an error, a cut
    // stream or an end, never a panic or a hang (`PHAI_FUZZ_ROUNDS` for more)
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let streams = streams();
    for round in 0..rounds {
        let (format, ref good) = streams[round % streams.len()];
        let mut input = if round % 3 == 0 {
            (0..rnd() % 300).map(|_| rnd() as u8).collect::<Vec<u8>>()
        } else {
            good[..good.len().min(2000)].to_vec()
        };
        for _ in 0..1 + rnd() % 4 {
            if !input.is_empty() {
                let i = (rnd() as usize) % input.len();
                input[i] = rnd() as u8;
            }
        }
        let step = 1 + (rnd() as usize) % 64;
        let (_, _, _) = run(format, &input, step, &[]);
    }
}
