//! `PushDecoder::strict` against the Web Platform Tests' compression/ cases, as a page's
//! `DecompressionStream` meets them (compression/decompression-corrupt-input.any.js, -extra-input,
//! -empty-input, resources/decompression-input.js: their inputs and the results they expect), so
//! the decoder Phai Browser's DecompressionStream uses is checked without a browser. A result is
//! "error" when the stream fails, is cut, or has input after its end; "success" when it gives
//! exactly "expected output"; "corrupt" otherwise.

use phai_gzip::{PushDecoder, Pulled, StreamFormat};

const DEFLATE: &[u8] = &[120, 156, 75, 173, 40, 72, 77, 46, 73, 77, 81, 200, 47, 45, 41, 40, 45, 1, 0, 48, 173, 6, 36];
const GZIP: &[u8] = &[31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 75, 173, 40, 72, 77, 46, 73, 77, 81, 200, 47, 45, 41, 40, 45, 1, 0, 176, 1, 57, 179, 15, 0, 0, 0];
const RAW: &[u8] = &[0x4b, 0xad, 0x28, 0x48, 0x4d, 0x2e, 0x49, 0x4d, 0x51, 0xc8, 0x2f, 0x2d, 0x29, 0x28, 0x2d, 0x01, 0x00];
const BROTLI: &[u8] = &[0x21, 0x38, 0x00, 0x04, 0x65, 0x78, 0x70, 0x65, 0x63, 0x74, 0x65, 0x64, 0x20, 0x6F, 0x75, 0x74, 0x70, 0x75, 0x74, 0x03];
const EXPECTED: &[u8] = b"expected output";

/// One write of `input`, then close, as the tests' tryDecompress does.
fn try_decompress(input: &[u8], format: StreamFormat) -> &'static str {
    let mut d = PushDecoder::strict(format, 1 << 20);
    d.push(input);
    let (mut out, mut buf, mut finished) = (Vec::new(), [0u8; 64], false);
    loop {
        match d.pull(&mut buf) {
            Ok(Pulled::Data(n)) => out.extend_from_slice(&buf[..n]),
            Ok(Pulled::NeedInput) if !finished => {
                d.finish();
                finished = true;
            }
            Ok(Pulled::NeedInput) => return "error",
            Ok(Pulled::End) => break,
            Err(_) => return "error",
        }
    }
    if d.trailing() {
        return "error";
    }
    if out == EXPECTED { "success" } else { "corrupt" }
}

fn corrupt(input: &[u8], offset: isize, length: usize, value: u8) -> Vec<u8> {
    let mut v = input.to_vec();
    let at = if offset < 0 { (input.len() as isize + offset) as usize } else { offset as usize };
    v[at..at + length].fill(value);
    v
}

#[test]
fn unchanged_truncated_and_trailing_junk() {
    for (format, base) in [(StreamFormat::Zlib, DEFLATE), (StreamFormat::Gzip, GZIP), (StreamFormat::DeflateRaw, RAW), (StreamFormat::Brotli, BROTLI)] {
        assert_eq!(try_decompress(base, format), "success", "{format:?} unchanged");
        assert_eq!(try_decompress(&base[..base.len() - 1], format), "error", "{format:?} truncated");
        assert_eq!(try_decompress(&[base, &[0]].concat(), format), "error", "{format:?} trailing junk");
    }
}

/// A field changed: the format, the input, where (from the end when below 0), how many bytes, the
/// value written there, and the result the test expects.
type Case = (StreamFormat, &'static [u8], isize, usize, u8, &'static str);

#[test]
fn corrupt_fields() {
    let cases: &[Case] = &[
        (StreamFormat::Zlib, DEFLATE, 0, 1, 0, "error"),
        (StreamFormat::Zlib, DEFLATE, 1, 1, 218, "success"),
        (StreamFormat::Zlib, DEFLATE, 1, 1, 1, "success"),
        (StreamFormat::Zlib, DEFLATE, 1, 1, 94, "success"),
        (StreamFormat::Zlib, DEFLATE, 1, 1, 157, "error"),
        (StreamFormat::Zlib, DEFLATE, 18, 1, 4, "success"),
        (StreamFormat::Zlib, DEFLATE, 18, 1, 5, "error"),
        (StreamFormat::Zlib, DEFLATE, -4, 4, 255, "error"),
        (StreamFormat::Gzip, GZIP, 0, 2, 255, "error"),
        (StreamFormat::Gzip, GZIP, 2, 1, 0, "error"),
        (StreamFormat::Gzip, GZIP, 3, 1, 1, "success"),
        (StreamFormat::Gzip, GZIP, 3, 1, 2, "error"),
        (StreamFormat::Gzip, GZIP, 4, 4, 255, "success"),
        (StreamFormat::Gzip, GZIP, 8, 1, 255, "success"),
        (StreamFormat::Gzip, GZIP, 9, 1, 128, "success"),
        (StreamFormat::Gzip, GZIP, 26, 1, 3, "error"),
        (StreamFormat::Gzip, GZIP, 26, 1, 4, "success"),
        (StreamFormat::Gzip, GZIP, -8, 4, 0, "error"),
        (StreamFormat::Gzip, GZIP, -4, 4, 1, "error"),
    ];
    for &(format, base, offset, length, value, want) in cases {
        let got = try_decompress(&corrupt(base, offset, length, value), format);
        assert_eq!(got, want, "{format:?} at {offset} = {value}");
    }
}

#[test]
fn a_preset_dictionary_is_an_error() {
    let input = [0x78, 0xbb, 0x74, 0xee, 0x09, 0x59, 0x2b, 0xc1, 0x2e, 0x0c, 0x00, 0x74, 0xee, 0x09, 0x59];
    assert_eq!(try_decompress(&input, StreamFormat::Zlib), "error");
}

#[test]
fn split_into_pieces_of_every_size() {
    // decompression-split-chunk.any.js: pieces of 1 to 16
    for (format, base) in [(StreamFormat::Zlib, DEFLATE), (StreamFormat::Gzip, GZIP), (StreamFormat::DeflateRaw, RAW), (StreamFormat::Brotli, BROTLI)] {
        for step in 1..=16 {
            let mut d = PushDecoder::strict(format, 1 << 20);
            for piece in base.chunks(step) {
                d.push(piece);
            }
            d.finish();
            let (mut out, mut buf) = (Vec::new(), [0u8; 7]);
            while let Pulled::Data(n) = d.pull(&mut buf).unwrap() {
                out.extend_from_slice(&buf[..n]);
            }
            assert!(d.is_end() && !d.trailing() && out == EXPECTED, "{format:?} in pieces of {step}");
        }
    }
}
