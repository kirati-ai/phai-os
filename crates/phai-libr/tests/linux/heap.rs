//! Phai's malloc: right under hard use, and memory misused ends the program with its word. `heap` runs all; `heap NAME` one misuse.
use std::ffi::c_void;
use std::sync::{mpsc, Arc, Barrier};
type P = *mut c_void;
mod c {
    use super::P;
    extern "C" {
        pub fn malloc(n: usize) -> P;
        pub fn calloc(a: usize, b: usize) -> P;
        pub fn realloc(p: P, n: usize) -> P;
        pub fn free(p: P);
        pub fn posix_memalign(o: *mut P, a: usize, n: usize) -> i32;
        pub fn malloc_usable_size(p: P) -> usize;
    }
}
// The compiler knows these names and would take a misuse away before it happens: they are called where it cannot see whom it calls.
macro_rules! unseen {
    ($($n:ident($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => {$(
        #[inline(always)]
        unsafe fn $n($($a: $t),*) $(-> $r)? {
            std::hint::black_box(c::$n as unsafe extern "C" fn($($t),*) $(-> $r)?)($($a),*)
        }
    )*};
}
unseen! {
    malloc(n: usize) -> P;
    calloc(a: usize, b: usize) -> P;
    realloc(p: P, n: usize) -> P;
    free(p: P);
    posix_memalign(o: *mut P, a: usize, n: usize) -> i32;
    malloc_usable_size(p: P) -> usize;
}
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize
    }
    /// Sizes as programs have them: most small, some large, a few very.
    fn size(&mut self) -> usize {
        let r = self.next();
        match r % 100 { 0 => r / 100 % 3_000_000, 1..=4 => r / 100 % 200_000, 5..=20 => r / 100 % 9_000, _ => r / 100 % 300 }
    }
}
/// Every byte of a piece says whose it is; a piece given out twice, or one that lost bytes, is seen.
fn mark(p: P, n: usize) -> u8 {
    (p as usize >> 4) as u8 ^ n as u8 | 1
}
unsafe fn fill(p: P, n: usize) {
    std::ptr::write_bytes(p as *mut u8, mark(p, n), n);
}
unsafe fn whole(p: P, n: usize, v: u8) {
    let b = std::slice::from_raw_parts(p as *const u8, n);
    assert!(b.iter().all(|x| *x == v), "a piece of {n} was changed");
}
unsafe fn work(seed: u64, rounds: usize, give: Option<&mpsc::Sender<(usize, usize)>>, take: Option<&mpsc::Receiver<(usize, usize)>>) {
    let mut d = Dice(seed);
    let mut held: Vec<(P, usize)> = Vec::new();
    for _ in 0..rounds {
        let r = d.next() % 100;
        if r < 45 || held.is_empty() {
            let n = d.size();
            let p = match r % 4 {
                0 => { let p = calloc(n.max(1), 1); assert!(!p.is_null()); whole(p, n, 0); p }
                1 => { let a = 16usize << (d.next() % 10); let mut p = std::ptr::null_mut(); assert_eq!(posix_memalign(&mut p, a, n), 0); assert_eq!(p as usize % a, 0); p }
                _ => malloc(n),
            };
            assert!(!p.is_null() && p as usize % 16 == 0 && malloc_usable_size(p) >= n);
            fill(p, n);
            held.push((p, n));
        } else {
            let i = d.next() % held.len();
            let (p, n) = held[i];
            whole(p, n, mark(p, n));
            if r < 60 {
                let to = if d.next() % 2 == 0 { d.size() } else { n + n / 2 + 1 };
                let v = mark(p, n);
                let q = realloc(p, to);
                assert!(!q.is_null() || to == 0);
                whole(q, n.min(to), v);
                fill(q, to);
                held[i] = (q, to);
            } else {
                held.swap_remove(i);
                match give {
                    // freed by another thread than asked for it
                    Some(g) if r > 80 => g.send((p as usize, n)).unwrap(),
                    _ => free(p),
                }
            }
        }
        if held.len() > 2000 { for (p, n) in held.drain(..1500) { whole(p, n, mark(p, n)); free(p); } }
        if let Some(t) = take { while let Ok((p, n)) = t.try_recv() { whole(p as P, n, mark(p as P, n)); free(p as P); } }
    }
    for (p, n) in held { whole(p, n, mark(p, n)); free(p); }
}
fn rss() -> usize {
    std::fs::read_to_string("/proc/self/statm").unwrap().split(' ').nth(1).unwrap().parse::<usize>().unwrap() * 4
}

fn main() {
    let what = std::env::args().nth(1).unwrap_or_default();
    unsafe {
        let bytes = |p: P| p as *mut u8;
        match what.as_str() {
            "" => {}
            "twice" => { let p = malloc(40); free(p); free(p); }
            "twice-later" => { let p = malloc(40); free(p); for _ in 0..5 { free(malloc(40)); } free(p); }
            "twice-large" => { let p = malloc(300_000); free(p); free(p); }
            "twice-middle" => { let p = malloc(20_000); free(p); free(p); }
            "over-small" => { let p = malloc(24); *bytes(p).add(24) ^= 1; free(p); }
            "over-exact" => { let p = malloc(1000); let n = malloc_usable_size(p); *bytes(p).add(n) ^= 0x40; free(p); }
            "over-middle" => { let p = malloc(100_000); let n = malloc_usable_size(p); *bytes(p).add(n) ^= 1; free(p); }
            "over-large" => { let p = malloc(300_000); bytes(p).add((300_000 + 4095) & !4095).write_volatile(1); }
            "over-large-near" => { let p = malloc(300_000); let end = (300_000 + 4095) & !4095; *bytes(p).add(end - 4) ^= 1; free(p); }
            "after" => { let p = malloc(100); free(p); *bytes(p).add(8) = 7; for _ in 0..10_000 { free(malloc(100)); } }
            "after-large" => { let p = malloc(300_000); free(p); bytes(p).write_volatile(7); }
            "inside" => { let p = malloc(100); free(bytes(p).add(16) as P); }
            "stack" => { let x = [0u64; 4]; free(x.as_ptr() as P); }
            "wild" => free(0x1234_5670 as P),
            "run-on" => { let p = malloc(64); let mut i = 0; loop { bytes(p).add(i).write_volatile(1); i += 1; } }
            "table" => { let mut m = Vec::new(); for _ in 0..100 { m.push(malloc(500_000)); } free((m[3] as usize + 4096) as P); }
            "speed" => {
                for (name, lo, hi, live, rounds) in [("one of 40", 40, 41, 1, 1_000_000usize), ("8 to 300", 8, 300, 1000, 1_000_000), ("to 9,000", 8, 9000, 500, 500_000), ("20,000 to 120,000", 20_000, 120_000, 50, 30_000), ("200,000 to 2,000,000", 200_000, 2_000_000, 8, 3_000)] {
                    for threads in [1, 4] {
                        let at = Arc::new(Barrier::new(threads));
                        let hs: Vec<_> = (0..threads).map(|t| { let at = at.clone(); std::thread::spawn(move || {
                            let mut d = Dice(t as u64 + 9); let mut held = vec![0usize; live]; at.wait(); let b = std::time::Instant::now();
                            for _ in 0..rounds { let r = d.next(); let i = r % live; free(held[i] as P); let p = malloc(lo + (r >> 20) % (hi - lo)); *(p as *mut u8) = 1; held[i] = p as usize; }
                            let e = b.elapsed(); for p in held { free(p as P); } e.as_nanos() as usize / rounds }) }).collect();
                        let n: Vec<_> = hs.into_iter().map(|h| h.join().unwrap()).collect();
                        println!("{name}, {threads} threads: {} ns", n.iter().sum::<usize>() / n.len());
                    }
                }
                let mut v: Vec<u8> = Vec::new(); let b = std::time::Instant::now(); for i in 0..200_000_000u32 { v.push(i as u8); } println!("a Vec to 200 MB: {} ms", b.elapsed().as_millis());
                return;
            }
            _ => panic!("no such misuse"),
        }
        if !what.is_empty() {
            println!("NOT SEEN: {what}");
            return;
        }
        for n in [0usize, 1, 7, 8, 9, 24, 25, 120, 121, 248, 4088, 4089, 8184, 8185, 131_064, 131_065, 131_072, 1 << 20] {
            let p = malloc(n);
            assert!(malloc_usable_size(p) >= n);
            fill(p, n);
            free(p);
        }
        assert!(malloc(usize::MAX).is_null() && malloc(isize::MAX as usize).is_null() && malloc(1 << 46).is_null() && calloc(1 << 33, 1 << 33).is_null());
        let p = malloc(500_000);
        fill(p, 500_000);
        assert!(realloc(p, 1 << 46).is_null());
        whole(p, 500_000, mark(p, 500_000));
        free(p);
        let (mut p, mut n) = (malloc(1), 1usize);
        *bytes(p) = 1;
        while n < 100_000_000 { let to = n * 3 / 2 + 1; p = realloc(p, to); for i in [0, n / 2, n - 1] { assert_eq!(*bytes(p).add(i), 1); } std::ptr::write_bytes(bytes(p).add(n), 1, to - n); n = to; }
        while n > 1 { n /= 3; n = n.max(1); p = realloc(p, n); assert!(*bytes(p) == 1 && *bytes(p).add(n - 1) == 1); }
        free(p);
        println!("sizes right");
        for a in 3..22 {
            for n in [0usize, 1, 100, 5000, 70_000, 300_000] {
                let mut p = std::ptr::null_mut();
                assert_eq!(posix_memalign(&mut p, 1 << a, n), 0);
                assert_eq!(p as usize % (1 << a), 0);
                fill(p, n);
                let p = realloc(p, n * 2 + 1);
                fill(p, n * 2 + 1);
                free(p);
            }
        }
        println!("alignments right");
        work(1, 100_000, None, None);
        println!("one thread right");
        let b = std::time::Instant::now();
        let (mut gives, mut takes): (Vec<_>, Vec<_>) = (0..12).map(|_| mpsc::channel()).unzip();
        takes.rotate_left(1);
        let hs: Vec<_> = gives.drain(..).zip(takes.drain(..)).enumerate().map(|(i, (g, t))| std::thread::spawn(move || { work(i as u64 * 7 + 3, 12_000, Some(&g), Some(&t)); drop(g); for (p, n) in t { whole(p as P, n, mark(p as P, n)); free(p as P); } })).collect();
        for h in hs { h.join().unwrap(); }
        println!("12 threads right");
        eprintln!("{} ms", b.elapsed().as_millis());
        // what is given back goes back: a hundred rounds of 60 MB do not grow
        let round = || { let v: Vec<P> = (0..60_000).map(|i| { let n = 100 + i % 1800; let p = malloc(n); fill(p, n); p }).collect(); let top = rss(); for p in v { free(p); } top };
        round();
        let (mut top, after) = (0, rss());
        for _ in 0..30 { top = round(); }
        println!("given back {}", rss() < after + 4000 && rss() < 40_000);
        println!("top {top} kB, after {} kB", rss());
        println!("done");
    }
}
