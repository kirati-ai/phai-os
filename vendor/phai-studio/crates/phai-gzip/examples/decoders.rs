//! Decoding speed of every format, in MB/s of output:
//!   python testdata/make.py ../../docs bench DIR      (once: 10 MB of spreadsheet XML in each format)
//!   cargo run --release --offline -p phai-gzip --example decoders -- DIR
//! DIR holds xml10m.raw and xml10m.{gz,zz,br,q11.br,zst,l19.zst}; each is decoded whole and through
//! its reader in 64 KiB reads, the fastest of 5 runs, and checked against xml10m.raw.
use std::io::Read;
use std::time::Instant;

fn best<T>(n: usize, mut f: impl FnMut() -> T) -> (f64, T) {
    let mut out = None;
    let mut best = f64::MAX;
    for _ in 0..n {
        let t = Instant::now();
        let r = f();
        best = best.min(t.elapsed().as_secs_f64());
        out = Some(r);
    }
    (best, out.unwrap())
}

fn drain(mut r: impl Read) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let k = r.read(&mut buf).unwrap();
        if k == 0 {
            return out;
        }
        out.extend_from_slice(&buf[..k]);
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("the folder of the bench files");
    let raw = std::fs::read(format!("{dir}/xml10m.raw")).unwrap();
    let mb = raw.len() as f64 / 1e6;
    println!("{} bytes of XML", raw.len());
    // for comparison on the same machine at the same time: phai-gzip's own DEFLATE of it
    let own = phai_gzip::deflate(&raw);
    let (t, _) = best(5, || drain(phai_gzip::InflateReader::new(&own[..])));
    println!("{:15} {:>8} bytes  reader {:6.1} MB/s", "own deflate", own.len(), mb / t);
    type Whole = fn(&[u8]) -> Vec<u8>;
    type Stream = fn(&[u8]) -> Vec<u8>;
    let cases: [(&str, Whole, Stream); 6] = [
        ("xml10m.gz", |z| phai_gzip::gunzip(z, usize::MAX).unwrap(), |z| drain(phai_gzip::GzipReader::new(z))),
        ("xml10m.zz", |z| phai_gzip::unzlib(z, usize::MAX).unwrap(), |z| drain(phai_gzip::ZlibReader::new(z))),
        ("xml10m.br", |z| phai_gzip::unbrotli(z, usize::MAX).unwrap(), |z| drain(phai_gzip::BrotliReader::new(z))),
        ("xml10m.q11.br", |z| phai_gzip::unbrotli(z, usize::MAX).unwrap(), |z| drain(phai_gzip::BrotliReader::new(z))),
        ("xml10m.zst", |z| phai_gzip::unzstd(z, usize::MAX).unwrap(), |z| drain(phai_gzip::ZstdReader::new(z))),
        ("xml10m.l19.zst", |z| phai_gzip::unzstd(z, usize::MAX).unwrap(), |z| drain(phai_gzip::ZstdReader::new(z))),
    ];
    for (name, whole, stream) in cases {
        let z = std::fs::read(format!("{dir}/{name}")).unwrap();
        let (tw, a) = best(5, || whole(&z));
        let (ts, b) = best(5, || stream(&z));
        assert!(a == raw && b == raw, "{name} decodes to the XML");
        println!("{name:15} {:>8} bytes  whole {:6.1} MB/s  reader {:6.1} MB/s", z.len(), mb / tw, mb / ts);
    }
}
