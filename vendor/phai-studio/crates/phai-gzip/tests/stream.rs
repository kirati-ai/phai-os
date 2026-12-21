//! The compressor as a stream, in a little memory: input made as it is needed, compressed by a
//! `Deflater` as the reader pulls on it, inflated by an `InflateReader` and compared with the input
//! made again, never held whole. A counting allocator watches the peak. Past 4 GiB the places the
//! finder keeps (u32) wrap: `past_four_gigabytes` checks that this costs nothing but time:
//!   cargo test --release --offline -p phai-gzip --test stream -- --ignored

use phai_gzip::{Crc32, Deflater, InflateReader};
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let now = NOW.fetch_add(l.size(), SeqCst) + l.size();
        PEAK.fetch_max(now, SeqCst);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), SeqCst);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let now = if new >= l.size() { NOW.fetch_add(new - l.size(), SeqCst) + new - l.size() } else { NOW.fetch_sub(l.size() - new, SeqCst) - (l.size() - new) };
        PEAK.fetch_max(now, SeqCst);
        System.realloc(p, l, new)
    }
}

#[global_allocator]
static A: Counting = Counting;

const CHUNK: usize = 1 << 16;

/// The input: lines of text (Thai and English), the chunk's number written into every 4 KiB of it,
/// and every 37th chunk bytes of no pattern, so there are matches of every length and stored blocks.
struct Source {
    base: Vec<u8>,
}

impl Source {
    fn new() -> Source {
        let mut base = Vec::new();
        let mut i = 0u64;
        while base.len() < 4 * CHUNK {
            base.extend(format!("แถว {i}: ไผ่ Phai Office row {} value {}\n", i * 7 % 1000, i * i % 9973).bytes());
            i += 1;
        }
        Source { base }
    }

    fn chunk(&self, k: u64, out: &mut [u8; CHUNK]) {
        if k % 37 == 36 {
            let mut x = k.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            for b in out.iter_mut() {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                *b = x as u8;
            }
            return;
        }
        let from = (k as usize * 977) % (3 * CHUNK);
        out.copy_from_slice(&self.base[from..from + CHUNK]);
        for at in (0..CHUNK).step_by(4096) {
            out[at..at + 8].copy_from_slice(&k.to_le_bytes());
        }
    }
}

/// A `Read` of the compressed stream, made as it is read.
struct Compressing<'a> {
    src: &'a Source,
    next: u64,
    chunks: u64,
    d: Option<Deflater>,
    out: Vec<u8>,
    at: usize,
    chunk: Box<[u8; CHUNK]>,
    crc: Crc32,
    packed: u64,
}

impl Read for Compressing<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.at == self.out.len() {
            self.out.clear();
            self.at = 0;
            let Some(d) = self.d.as_mut() else { return Ok(0) };
            if self.next < self.chunks {
                self.src.chunk(self.next, &mut self.chunk);
                self.crc.update(&self.chunk[..]);
                d.write(&self.chunk[..], &mut self.out);
                self.next += 1;
            } else {
                self.d.take().unwrap().finish(&mut self.out);
            }
            self.packed += self.out.len() as u64;
        }
        let n = buf.len().min(self.out.len() - self.at);
        buf[..n].copy_from_slice(&self.out[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Streams `chunks` chunks through the compressor and back; (compressed size, peak heap).
fn through(chunks: u64, level: u32) -> (u64, usize) {
    let src = Source::new();
    let before = NOW.load(SeqCst);
    PEAK.store(before, SeqCst);
    let mut c = Compressing { src: &src, next: 0, chunks, d: Some(Deflater::new(level)), out: Vec::new(), at: 0, chunk: Box::new([0; CHUNK]), crc: Crc32::new(), packed: 0 };
    let mut r = InflateReader::new(&mut c);
    let mut want = Box::new([0u8; CHUNK]);
    let mut got = vec![0u8; CHUNK];
    let mut back = Crc32::new();
    for k in 0..chunks {
        r.read_exact(&mut got).unwrap_or_else(|e| panic!("chunk {k}: {e}"));
        src.chunk(k, &mut want);
        assert!(got[..] == want[..], "chunk {k} comes back as it went in");
        back.update(&got);
    }
    assert_eq!(r.read(&mut got).unwrap(), 0, "and nothing more");
    assert!(r.is_done());
    assert_eq!(r.total_out(), chunks * CHUNK as u64);
    let peak = PEAK.load(SeqCst) - before;
    drop(r);
    assert_eq!(back.value(), c.crc.value());
    (c.packed, peak)
}

#[test]
fn a_stream_in_a_little_memory() {
    for level in [1, 6] {
        let chunks = 1024; // 64 MiB
        let (packed, peak) = through(chunks, level);
        let total = chunks * CHUNK as u64;
        println!("level {level}: {total} bytes -> {packed}, peak {peak} bytes of heap");
        assert!(packed * 5 < total, "it shrinks: {packed} of {total}");
        assert!(peak < 3 << 20, "the compressor and the reader held {peak} bytes at their peak");
    }
}

#[test]
#[ignore = "4.3 GiB through the compressor and back: run in release"]
fn past_four_gigabytes() {
    let chunks = (4u64 << 30) / CHUNK as u64 + 5000; // 4 GiB and 312 MiB
    let t = std::time::Instant::now();
    let (packed, peak) = through(chunks, 6);
    println!("{} bytes -> {packed}, peak {peak} bytes of heap, {:?}", chunks * CHUNK as u64, t.elapsed());
    assert!(peak < 3 << 20);
}
