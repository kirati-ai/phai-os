//! The window is a ring of the stream's own window: streams with a window far smaller than their
//! data (Brotli lgwin 10, Zstandard 1 KiB) wrap it many times. Every way of reading them must give
//! the same bytes: the output taken 1, 2, 3, 7... bytes at a time (each read may wrap the ring at
//! a different place), the input given in pieces, and pushed in pieces of every size.

use phai_gzip::{BrotliReader, Coding, PushDecoder, Pulled, ZstdReader};
use std::io::Read;

const TEXT: &[u8] = include_bytes!("../testdata/formats/text.txt");
const BR_W10: &[u8] = include_bytes!("../testdata/formats/text.q11w10.br");
const ZST_W10: &[u8] = include_bytes!("../testdata/formats/text.w10.zst");

/// A source giving `step` bytes a read.
struct Pieces<'a>(&'a [u8], usize);
impl Read for Pieces<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(self.1).min(self.0.len());
        buf[..n].copy_from_slice(&self.0[..n]);
        self.0 = &self.0[n..];
        Ok(n)
    }
}

fn drain(mut r: impl Read, out_step: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; out_step];
    loop {
        let n = r.read(&mut buf).unwrap();
        if n == 0 {
            return out;
        }
        out.extend_from_slice(&buf[..n]);
    }
}

#[test]
fn a_small_window_wraps_the_same_however_it_is_read() {
    for out_step in [1, 2, 3, 7, 16, 17, 100, 1009, 4096, 70000] {
        for in_step in [1, 5, 64, 1 << 20] {
            if out_step < 7 && in_step < 64 {
                continue; // the slowest pairs add nothing the others do not
            }
            let b = drain(BrotliReader::new(Pieces(BR_W10, in_step)), out_step);
            assert!(b == TEXT, "brotli, out {out_step}, in {in_step}");
            let z = drain(ZstdReader::new(Pieces(ZST_W10, in_step)), out_step);
            assert!(z == TEXT, "zstd, out {out_step}, in {in_step}");
        }
    }
}

#[test]
fn a_small_window_pushed_in_pieces_of_every_size() {
    for (coding, packed) in [(Coding::Brotli, BR_W10), (Coding::Zstd, ZST_W10)] {
        for step in (1..=40).chain([97, 1000, packed.len()]) {
            for out_step in [13, 8192] {
                let mut d = PushDecoder::new(&[coding], 1 << 20);
                let (mut out, mut buf, mut at) = (Vec::new(), vec![0u8; out_step], 0);
                loop {
                    match d.pull(&mut buf).unwrap() {
                        Pulled::Data(n) => out.extend_from_slice(&buf[..n]),
                        Pulled::End => break,
                        Pulled::NeedInput if at == packed.len() => d.finish(),
                        Pulled::NeedInput => {
                            let e = (at + step).min(packed.len());
                            d.push(&packed[at..e]);
                            at = e;
                        }
                    }
                }
                assert!(out == TEXT, "{coding:?} pushed in pieces of {step}, out {out_step}");
            }
        }
    }
}
