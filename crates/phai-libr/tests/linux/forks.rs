//! fork while other threads are at malloc, the child making a thread of its own: `forks SECONDS`. One that stands still for 4 s is told
//! of, with what each of its threads is at.
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};
extern "C" { fn fork() -> i32; fn _exit(c: i32) -> !; fn waitpid(p: i32, s: *mut i32, o: i32) -> i32; fn kill(p: i32, s: i32) -> i32; }
extern "C" { fn pthread_create(t: *mut usize, a: *const u8, f: extern "C" fn(*mut u8) -> *mut u8, v: *mut u8) -> i32; fn pthread_join(t: usize, r: *mut *mut u8) -> i32; }
extern "C" fn half(v: *mut u8) -> *mut u8 { std::hint::black_box(vec![1u8; 300]); (v as usize / 2) as *mut u8 }
/// A thread made and waited for by libc's own names: Rust's std has locks of its own, which a child gets as they were at the fork
/// (held, when a thread of the parent was just ending), so `std::thread` in such a child may stand still for ever, on any system.
fn thread_of(n: usize) -> usize { unsafe { let (mut t, mut r) = (0, std::ptr::null_mut()); assert_eq!(pthread_create(&mut t, std::ptr::null(), half, (n * 2) as *mut u8), 0); assert_eq!(pthread_join(t, &mut r), 0); r as usize } }
static STOP: AtomicU32 = AtomicU32::new(0);
fn tasks(p: i32) {
    let Ok(d) = std::fs::read_dir(format!("/proc/{p}/task")) else { println!("  {p}: gone"); return };
    for t in d.flatten() {
        let r = |n: &str| std::fs::read_to_string(t.path().join(n)).unwrap_or_default();
        let st = r("stat"); let v: Vec<&str> = st.rsplit(')').next().unwrap_or("").split(' ').collect();
        println!("  {p}/{} {} utime {} stime {} syscall {} wchan {}", t.file_name().to_string_lossy(), v.get(1).unwrap_or(&"?"), v.get(12).unwrap_or(&"?"), v.get(13).unwrap_or(&"?"), r("syscall").trim(), r("wchan"));
    }
}
/// As `same` does it: threads that end while the parent forks, and a waitpid that sleeps. A thread watches.
fn asleep(long: u64) {
    static ROUND: AtomicUsize = AtomicUsize::new(0);
    static AT: AtomicUsize = AtomicUsize::new(0);
    std::thread::spawn(|| { let mut last = 0; loop { std::thread::sleep(Duration::from_secs(4)); let r = ROUND.load(SeqCst); if r == last { let me = std::process::id() as i32;
        println!("round {r}: stands still at {} (0 fork, 1 waitpid, 2 join)", AT.load(SeqCst)); tasks(me);
        for d in std::fs::read_dir("/proc").unwrap().flatten() { if let Ok(p) = d.file_name().to_string_lossy().parse::<i32>() { let st = std::fs::read_to_string(format!("/proc/{p}/stat")).unwrap_or_default(); if st.rsplit(')').next().unwrap_or("").split(' ').nth(2) == Some(&me.to_string()) { println!(" child:"); tasks(p); std::thread::sleep(Duration::from_millis(500)); tasks(p); } } }
        std::process::exit(3) } last = r; } });
    let b = Instant::now(); let mut forks = 0; let mut bad = 0;
    while b.elapsed().as_secs() < long {
        let hs: Vec<_> = (0..4).map(|k| std::thread::spawn(move || { let mut n = 0; for i in 0..(2000 + k * 1500usize) { n += vec![0u8; i % 500 + 1].len(); } n })).collect();
        for _ in 0..12 {
            AT.store(0, SeqCst);
            let p = unsafe { fork() };
            if p == 0 { let v: Vec<String> = (0..100).map(|i| format!("{i}")).collect(); let t = thread_of(v.len()); unsafe { _exit(if t == 100 { 0 } else { 1 }) } }
            AT.store(1, SeqCst);
            let mut s = 0; unsafe { waitpid(p, &mut s, 0) }; forks += 1; if s != 0 { bad += 1; }
            ROUND.fetch_add(1, SeqCst);
        }
        AT.store(2, SeqCst);
        for h in hs { h.join().unwrap(); }
    }
    println!("forks {forks} bad {bad}");
}
/// A handler that forks (POSIX: fork may be called there), while its thread and others make threads and end: `forks SECONDS signals`.
fn signals(long: u64) {
    extern "C" { fn signal(s: i32, h: extern "C" fn(i32)) -> usize; fn syscall(n: i64, a: usize, b: usize, c: usize) -> i64; }
    static MADE: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn forks(_: i32) { unsafe { let p = fork(); if p == 0 { _exit(0) } if p > 0 { let mut s = 0; while waitpid(p, &mut s, 0) != p {} MADE.fetch_add(1, SeqCst); } } }
    extern "C" fn nothing(v: *mut u8) -> *mut u8 { v }
    unsafe { signal(10, forks) };
    static AT: AtomicUsize = AtomicUsize::new(0);
    let ids: Vec<usize> = (0..3).map(|_| { let (s, r) = std::sync::mpsc::channel(); std::thread::spawn(move || { s.send(unsafe { syscall(186, 0, 0, 0) } as usize).unwrap(); while STOP.load(SeqCst) == 0 { unsafe { let mut t = 0; if pthread_create(&mut t, std::ptr::null(), nothing, std::ptr::null_mut()) == 0 { pthread_join(t, std::ptr::null_mut()); AT.fetch_add(1, SeqCst); } } } }); r.recv().unwrap() }).collect();
    let b = Instant::now(); let (mut last, mut since) = (0, Instant::now());
    while b.elapsed().as_secs() < long {
        for t in &ids { unsafe { syscall(234, std::process::id() as usize, *t, 10) }; }
        std::thread::sleep(Duration::from_micros(300));
        let n = AT.load(SeqCst);
        if n != last { (last, since) = (n, Instant::now()); } else if since.elapsed().as_secs() >= 4 { println!("stands still after {n} threads, {} forks", MADE.load(SeqCst)); tasks(std::process::id() as i32); std::process::exit(3); }
    }
    println!("threads {} with {} forks in handlers", AT.load(SeqCst), if MADE.load(SeqCst) > 100 { "over 100" } else { "too few" });
    std::process::exit(0);
}
fn main() {
    if std::env::args().nth(2).as_deref() == Some("signals") { return signals(std::env::args().nth(1).unwrap().parse().unwrap()); }
    if std::env::args().nth(2).as_deref() == Some("asleep") { return asleep(std::env::args().nth(1).unwrap().parse().unwrap()); }
    let a: Vec<String> = std::env::args().collect();
    let long: u64 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let (threads, thread_in_child) = (a.get(2).and_then(|s| s.parse().ok()).unwrap_or(4), a.get(3).map(|s| s != "bare").unwrap_or(true));
    let hs: Vec<_> = (0..threads).map(|_| std::thread::spawn(|| { let mut n = 0; while STOP.load(Relaxed) == 0 { for i in 0..500usize { n += vec![0u8; i % 500 + 1].len(); } } n })).collect();
    let b = Instant::now(); let mut n = 0; let mut bad = 0; let mut worst = 0;
    static IN: AtomicUsize = AtomicUsize::new(0);
    static ROUND: AtomicUsize = AtomicUsize::new(0);
    // whoever stands still inside fork itself is seen by this one
    std::thread::spawn(|| { let mut last = 0; loop { std::thread::sleep(Duration::from_secs(5)); let r = ROUND.load(SeqCst); if r == last && IN.load(SeqCst) == 1 { println!("the parent stands inside fork, round {r}"); tasks(std::process::id() as i32); std::process::exit(3); } last = r; } });
    while b.elapsed().as_secs() < long {
        IN.store(1, SeqCst); ROUND.fetch_add(1, SeqCst);
        let p = unsafe { fork() };
        if p == 0 {
            let v: Vec<String> = (0..100).map(|i| format!("{i}")).collect();
            let t = if thread_in_child { thread_of(v.len()) } else { v.len() };
            unsafe { _exit(if t == 100 { 0 } else { 1 }) }
        }
        IN.store(0, SeqCst);
        if p < 0 { println!("fork: {}", std::io::Error::last_os_error()); bad += 1; continue; }
        n += 1;
        let (at, mut s) = (Instant::now(), 0);
        loop {
            let r = unsafe { waitpid(p, &mut s, 1) };
            if r == p { if s != 0 { println!("round {n}: child ended {s:#x}"); bad += 1; } break; }
            if at.elapsed() > Duration::from_secs(4) {
                println!("round {n}: the child stands still"); tasks(p); std::thread::sleep(Duration::from_millis(500)); tasks(p); println!(" the parent:"); tasks(std::process::id() as i32);
                bad += 1; unsafe { kill(p, 9); waitpid(p, &mut s, 0); } break;
            }
            if at.elapsed() > Duration::from_millis(1) { std::thread::sleep(Duration::from_micros(200)); } else { std::hint::spin_loop(); }
        }
        worst = worst.max(at.elapsed().as_millis());
        if bad > 3 { break; }
    }
    STOP.store(1, SeqCst); for h in hs { h.join().unwrap(); }
    println!("forks {n} bad {bad} slowest {worst} ms");
}
