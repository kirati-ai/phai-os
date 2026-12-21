//! RFC 7932 7.1, the UTF8 context mode: a literal whose second byte back is the lead of a
//! two-byte UTF-8 character (C0-DF) takes Lut1's 0, as after a continuation byte; only the leads
//! of three and four bytes (E0-FF) take 2. The vector: Russian and Arabic words (leads D0, D1, D8,
//! D9) with ASCII between, packed by the brotli crate at quality 5, which models literals by their
//! context. phai-gzip took D0-DF as 2 and wrote other letters (found by phai-browser's
//! tools/ch35-compare against brotli-decompressor, 2026-12-18).

use std::io::Read;

const PACKED: &[u8] = include_bytes!("../testdata/formats/utf8ctx.q5.br");
const TEXT: &[u8] = include_bytes!("../testdata/formats/utf8ctx.txt");

#[test]
fn utf8_context_after_a_two_byte_lead() {
    assert_eq!(phai_gzip::unbrotli(PACKED, 1 << 20).unwrap(), TEXT);
}

/// The same through the stream reader, the body coming 7 bytes at a time.
#[test]
fn utf8_context_through_the_stream_reader() {
    struct Pieces<'a>(&'a [u8]);
    impl Read for Pieces<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(7).min(self.0.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }
    let mut out = Vec::new();
    phai_gzip::BrotliReader::new(Pieces(PACKED)).read_to_end(&mut out).unwrap();
    assert_eq!(out, TEXT);
}

/// The same pushed into `PushDecoder` in pieces of every size from 1 to 64 bytes, and whole.
#[test]
fn utf8_context_pushed_in_pieces_of_every_size() {
    use phai_gzip::{Coding, PushDecoder, Pulled};
    for step in (1..=64).chain([PACKED.len()]) {
        let mut d = PushDecoder::new(&[Coding::Brotli], 1 << 20);
        let (mut out, mut buf, mut at) = (Vec::new(), [0u8; 777], 0);
        loop {
            match d.pull(&mut buf).unwrap_or_else(|e| panic!("pieces of {step}: {e} after {} bytes", out.len())) {
                Pulled::Data(n) => out.extend_from_slice(&buf[..n]),
                Pulled::End => break,
                Pulled::NeedInput if at == PACKED.len() => d.finish(),
                Pulled::NeedInput => {
                    let e = (at + step).min(PACKED.len());
                    d.push(&PACKED[at..e]);
                    at = e;
                }
            }
        }
        assert!(out == TEXT, "pieces of {step}");
    }
}
