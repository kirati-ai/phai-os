//! A gigabyte of output through the streaming reader in a little memory: a counting allocator
//! watches the peak. One test only in this file, so nothing else allocates beside it.

use phai_gzip::{Error, InflateReader};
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

/// Bits written low first; the fixed codes of RFC 1951 3.2.6 for the few symbols needed.
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, n: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    fn code(&mut self, code: u32, len: u32) {
        self.put(code.reverse_bits() >> (32 - len), len);
    }
    fn literal(&mut self, byte: u8) {
        if byte < 144 {
            self.code(0x30 + byte as u32, 8)
        } else {
            self.code(0x190 + byte as u32 - 144, 9)
        }
    }
}

/// A fixed block: 'z' three times, then `matches` copies of 258 bytes at distance 1 (code 285, no
/// extra bits, distance code 0), then 'y' three times; also how many bytes that makes.
fn bomb(matches: usize) -> (Vec<u8>, u64) {
    let mut b = Bits { out: vec![], acc: 0, n: 0 };
    b.put(1, 1);
    b.put(1, 2);
    for _ in 0..3 {
        b.literal(b'z');
    }
    for _ in 0..matches {
        b.code(0xc0 + 285 - 280, 8);
        b.code(0, 5);
    }
    for _ in 0..3 {
        b.literal(b'y');
    }
    b.code(0, 7); // end of block
    b.put(0, 7);
    (b.out, 3 + 258 * matches as u64 + 3)
}

#[test]
fn a_gigabyte_of_output_in_a_little_memory() {
    let matches = ((1u64 << 30) - 6) / 258 + 1; // a little over 1 GiB out
    let (z, total) = bomb(matches as usize);
    assert!(total >= 1 << 30);
    assert!(z.len() < 8 << 20, "the bomb is {} bytes", z.len());

    let before = NOW.load(SeqCst);
    PEAK.store(before, SeqCst);
    let mut r = InflateReader::new(&z[..]);
    let mut buf = vec![0u8; 1 << 16];
    let zs = vec![b'z'; 1 << 16];
    let (mut got, mut bad) = (0u64, false);
    loop {
        let n = r.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        // 'z' z z, then 'z' to the 'y' x 3 at the very end
        let from = got;
        got += n as u64;
        let tail = (total - 3).max(from);
        if got <= tail {
            bad |= buf[..n] != zs[..n];
        } else {
            for (k, &b) in buf[..n].iter().enumerate() {
                let want = if from + k as u64 >= tail { b'y' } else { b'z' };
                bad |= b != want;
            }
        }
    }
    let used = PEAK.load(SeqCst) - before;
    assert_eq!(got, total);
    assert!(!bad, "the bytes are the bomb's");
    assert!(r.is_done());
    assert!(used < 1 << 20, "the reader held {used} bytes at its peak for {total} bytes of output");
    println!("{total} bytes out, peak {used} bytes of heap beyond the input");

    // the limit stops it at once, in the same little memory
    PEAK.store(NOW.load(SeqCst), SeqCst);
    let before = NOW.load(SeqCst);
    let mut r = InflateReader::with_limit(&z[..], 10 << 20);
    let e = loop {
        match r.read(&mut buf) {
            Ok(0) => panic!("the limit did not stop it"),
            Ok(_) => {}
            Err(e) => break e,
        }
    };
    assert_eq!(e.get_ref().unwrap().downcast_ref::<Error>(), Some(&Error::TooBig));
    assert!(r.total_out() <= 10 << 20);
    assert!(PEAK.load(SeqCst) - before < 1 << 20);
}
