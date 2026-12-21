//! 64 MiB of output from a few kilobytes of Brotli and of Zstandard, read through the readers in
//! a little memory: a counting allocator watches the peak. One test only in this file, so nothing
//! else allocates beside it.

use phai_gzip::{BrotliReader, ZstdReader};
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

fn count<R: Read>(mut r: R) -> u64 {
    let mut buf = vec![0u8; 1 << 16];
    let mut n = 0u64;
    loop {
        let k = r.read(&mut buf).unwrap();
        if k == 0 {
            return n;
        }
        assert!(buf[..k].iter().all(|&b| b == 0));
        n += k as u64;
    }
}

#[test]
fn sixty_four_megabytes_in_a_little_memory() {
    for name in ["zeros64m.br", "zeros64m.zst"] {
        let z = std::fs::read(format!("{}/testdata/formats/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let before = NOW.load(SeqCst);
        PEAK.store(before, SeqCst);
        let n = if name.ends_with("br") { count(BrotliReader::new(&z[..])) } else { count(ZstdReader::new(&z[..])) };
        let used = PEAK.load(SeqCst) - before;
        println!("{name}: {} bytes -> {n}, peak {used} bytes of heap", z.len());
        assert_eq!(n, 64 << 20);
        // the window (4 MiB for brotli -q 1, 2 MiB for zstd -3) twice over, and the buffers
        assert!(used < 10 << 20, "{name}: {used} bytes at the peak");
    }
}
