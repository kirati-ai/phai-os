//! Step ม1's two lines of "done": a million threads made and ended with the memory no larger, and other addresses at every start.
//! `million N`; `million where` writes where its code, data, heap, stack, a thread's stack and the kernel's page of code lie.
use std::time::Instant;
fn kb(what: &str) -> usize {
    std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with(what)).and_then(|l| l.split_whitespace().nth(1)).and_then(|n| n.parse().ok()).unwrap_or(0)
}
fn main() {
    let a = std::env::args().nth(1).unwrap_or_default();
    if a == "where" {
        static DATA: u8 = 1;
        let (x, b, big) = (0u8, Box::new(1u8), vec![0u8; 1 << 20]);
        let t = std::thread::spawn(|| { let y = 0u8; std::hint::black_box(&y) as *const u8 as usize }).join().unwrap();
        println!("{:x} {:x} {:x} {:x} {:x} {:x}", main as *const () as usize, std::hint::black_box(&DATA) as *const u8 as usize, &*b as *const u8 as usize, std::hint::black_box(&x) as *const u8 as usize, big.as_ptr() as usize, t);
        return;
    }
    let n: usize = a.parse().unwrap_or(1_000_000);
    for i in 0..1000 { std::thread::spawn(move || i).join().unwrap(); }
    let (at, r, v) = (Instant::now(), kb("VmRSS"), kb("VmSize"));
    let mut sum = 0usize;
    for i in 0..n / 8 {
        // eight at a time, so that they end beside one another; of every eighth lot nobody waits for them
        let hs: Vec<_> = (0..8).map(|k| std::thread::spawn(move || vec![1u8; k + i % 100].len())).collect();
        if i % 8 != 7 { for h in hs { sum += h.join().unwrap(); } }
    }
    let t = at.elapsed();
    std::thread::sleep(std::time::Duration::from_millis(200));
    println!("{} threads, {} ns each, sum {sum}; memory {r} kB before, {} kB after; address space {v} kB before, {} kB after; left {}", n / 8 * 8, t.as_nanos() / n as u128, kb("VmRSS"), kb("VmSize"), kb("Threads"));
}
