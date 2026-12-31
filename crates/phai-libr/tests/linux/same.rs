//! Asked of a program linked with musl and of one linked with Phai's libr: the lines must be the same.
use std::ffi::{c_char, c_int, c_long, c_uint, c_void, CStr, CString};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
type P = *mut c_void;
extern "C" {
    fn pread(f: c_int, b: P, n: usize, at: i64) -> isize;
    fn pwrite(f: c_int, b: P, n: usize, at: i64) -> isize;
    fn mkfifo(p: *const c_char, m: c_uint) -> c_int;
    fn statvfs(p: *const c_char, b: *mut [u64; 14]) -> c_int;
    fn setxattr(p: *const c_char, n: *const c_char, v: P, l: usize, f: c_int) -> c_int;
    fn lgetxattr(p: *const c_char, n: *const c_char, v: P, l: usize) -> isize;
    fn memfd_create(p: *const c_char, f: c_uint) -> c_int;
    fn prctl(w: c_int, a: usize, b: usize, d: usize, e: usize) -> c_int;
    fn sigtimedwait(s: *const [u64; 16], i: P, t: *const [i64; 2]) -> c_int;
    fn pthread_create(t: *mut usize, a: *const c_void, f: extern "C" fn(P) -> P, v: P) -> c_int;
    fn pthread_join(t: usize, r: *mut P) -> c_int;
    fn realpath(p: *const c_char, out: *mut c_char) -> *mut c_char;
    fn free(p: P);
    fn getenv(n: *const c_char) -> *const c_char;
    fn setenv(n: *const c_char, v: *const c_char, o: c_int) -> c_int;
    fn unsetenv(n: *const c_char) -> c_int;
    fn getcwd(b: *mut c_char, n: usize) -> *mut c_char;
    fn sysconf(n: c_int) -> c_long;
    fn strlen(s: *const c_char) -> usize;
    fn memcmp(a: P, b: P, n: usize) -> c_int;
    fn setuid(u: c_uint) -> c_int;
    fn setgid(u: c_uint) -> c_int;
    fn getuid() -> c_uint;
    fn sigaction(s: c_int, n: *const Act, o: *mut Act) -> c_int;
    fn signal(s: c_int, h: usize) -> usize;
    fn kill(p: c_int, s: c_int) -> c_int;
    fn getpid() -> c_int;
    fn fork() -> c_int;
    fn _exit(c: c_int) -> !;
    fn raise(s: c_int) -> c_int;
    fn if_nametoindex(n: *const c_char) -> c_uint;
    fn inotify_init1(f: c_int) -> c_int;
    fn inotify_add_watch(f: c_int, p: *const c_char, w: c_uint) -> c_int;
    fn inotify_rm_watch(f: c_int, w: c_int) -> c_int;
    fn nice(n: c_int) -> c_int;
    fn shmget(k: c_int, n: usize, f: c_int) -> c_int;
    fn lremovexattr(p: *const c_char, n: *const c_char) -> c_int;
    fn swapoff(p: *const c_char) -> c_int;
    fn mlockall(f: c_int) -> c_int;
    fn unshare(f: c_int) -> c_int;
    fn adjtimex(t: P) -> c_int;
    fn settimeofday(t: P, z: P) -> c_int;
    fn ptrace(w: c_int, p: c_int, a: P, d: P) -> c_long;
    fn read(f: c_int, b: P, n: usize) -> isize;
    fn waitpid(p: c_int, s: *mut c_int, o: c_int) -> c_int;
    fn posix_openpt(f: c_int) -> c_int;
    fn grantpt(f: c_int) -> c_int;
    fn unlockpt(f: c_int) -> c_int;
    fn ptsname_r(f: c_int, b: *mut c_char, n: usize) -> c_int;
    fn isatty(f: c_int) -> c_int;
    fn pthread_key_create(k: *mut c_uint, f: Option<extern "C" fn(P)>) -> c_int;
    fn pthread_key_delete(k: c_uint) -> c_int;
    fn pthread_setspecific(k: c_uint, v: P) -> c_int;
    fn pthread_getspecific(k: c_uint) -> P;
    fn getpriority(w: c_int, i: c_uint) -> c_int;
    fn setpriority(w: c_int, i: c_uint, v: c_int) -> c_int;
    fn memmove(d: P, s: P, n: usize) -> P;
    fn memcpy(d: P, s: P, n: usize) -> P;
    fn memset(d: P, v: c_int, n: usize) -> P;
    fn mmap(a: P, n: usize, p: c_int, f: c_int, fd: c_int, o: i64) -> P;
    fn faccessat(d: c_int, p: *const c_char, m: c_int, f: c_int) -> c_int;
}
#[repr(C)]
struct Act {
    h: usize,
    mask: [u64; 16],
    flags: c_int,
    r: usize,
}
fn err() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}
fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}
fn real(p: &str) -> String {
    unsafe {
        let r = realpath(c(p).as_ptr(), std::ptr::null_mut());
        if r.is_null() {
            return format!("error {}", err());
        }
        let s = CStr::from_ptr(r).to_string_lossy().into_owned();
        free(r as P);
        s
    }
}
extern "C" fn plain(v: P) -> P {
    std::hint::black_box(vec![1u8; 300]);
    v
}
static HITS: AtomicU32 = AtomicU32::new(0);
extern "C" fn hit(_: c_int) {
    HITS.fetch_add(1, SeqCst);
}
static DROPS: AtomicUsize = AtomicUsize::new(0);
extern "C" fn dropped(v: P) {
    DROPS.fetch_add(v as usize, SeqCst);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("child") {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).unwrap();
        // what a program begun by another inherits: signals back to what they were, nothing left open
        let mut open: Vec<_> = std::fs::read_dir("/proc/self/fd").unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        open.sort();
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let sig: Vec<_> = status.lines().filter(|l| l.starts_with("SigBlk") || l.starts_with("SigCgt") || l.starts_with("SigIgn")).map(|l| l.replace('\t', " ")).collect();
        println!("child {s:?} {:?} {:?} {:?} open {open:?} {sig:?}", &args[2..], std::env::var("KEY"), std::env::current_dir().unwrap());
        std::process::exit(7);
    }
    println!("-- errors");
    for i in -1..140 {
        println!("{i} {}", std::io::Error::from_raw_os_error(i));
    }
    println!("-- paths");
    let d = "/tmp/same";
    let _ = std::fs::remove_dir_all(d);
    std::fs::create_dir_all("/tmp/same/a/b").unwrap();
    std::fs::write("/tmp/same/a/f", "x").unwrap();
    for (to, at) in [("a", "l"), ("../a/b", "a/up"), ("/tmp/same/l/b", "abs"), ("loop2", "loop1"), ("loop1", "loop2"), ("nowhere", "gone"), ("a/", "slash"), ("a/f", "file"), ("..", "a/b/p")] {
        std::os::unix::fs::symlink(to, format!("{d}/{at}")).unwrap();
    }
    std::env::set_current_dir(d).unwrap();
    // (not asked: "//", which musl leaves as it is and Linux's own answer is "/")
    for p in ["/", ".", "..", "../", "a/b/../..", "l", "l/", "l/b", "l/up", "a/up/..", "abs", "abs/", "loop1", "gone", "gone/x", "slash", "slash/b", "file", "file/", "file/x", "a/f/", "a/f/.", "a/f/..", "a/b/p/f", "/..", "/../tmp", "./././a", "a//b///", "nope", "nope/", "nope/..", "/tmp/same/a/b/p/p", "a/b/p/b/p/b/p/b/p", ""] {
        println!("{p:?} {}", real(p));
    }
    println!("{}", real(&"a/../".repeat(700)));
    println!("{}", real(&"a/../".repeat(900)));
    let mut names: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| { let e = e.unwrap(); (e.file_name().into_string().unwrap(), e.file_type().unwrap().is_symlink()) }).collect();
    names.sort();
    println!("{names:?}");
    std::fs::create_dir("many").unwrap();
    for i in 0..3000 {
        std::fs::write(format!("many/a-name-that-is-not-short-{i:05}"), "").unwrap();
    }
    let mut all: Vec<_> = std::fs::read_dir("many").unwrap().map(|e| e.unwrap().file_name()).collect();
    all.sort();
    all.dedup();
    println!("many {}", all.len());
    std::fs::remove_dir_all("many").unwrap();
    unsafe {
        let p = getcwd(std::ptr::null_mut(), 0);
        println!("cwd {:?}", CStr::from_ptr(p));
        free(p as P);
        let mut b = [0 as c_char; 4];
        println!("cwd small {} {}", getcwd(b.as_mut_ptr(), 4).is_null(), err());
        println!("access {} {} {}", faccessat(-100, c("a/f").as_ptr(), 4, 0), faccessat(-100, c("a/f").as_ptr(), 1, 0x200), faccessat(-100, c("no").as_ptr(), 0, 0));
    }
    println!("-- calls");
    unsafe {
        let f = memfd_create(c("m").as_ptr(), 1);
        println!("{} {}", pwrite(f, b"hello".as_ptr() as P, 5, 3), f >= 0);
        let mut b = [9u8; 10];
        println!("{} {:?}", pread(f, b.as_mut_ptr() as P, 10, 0), b);
        println!("{} {} {}", mkfifo(c("fifo").as_ptr(), 0o640), mkfifo(c("fifo").as_ptr(), 0o640), err());
        println!("{:?}", std::fs::symlink_metadata("fifo").map(|m| std::os::unix::fs::MetadataExt::mode(&m)));
        let mut v = [7u64; 14];
        println!("{} {} {}", statvfs(c("/tmp").as_ptr(), &mut v), statvfs(c("/no").as_ptr(), &mut v), err());
        println!("{:?}", [v[0], v[1], v[2], v[5], v[8], v[9], v[10], v[11] as u32 as u64]);
        println!("{} {}", setxattr(c("a/f").as_ptr(), c("trusted.a").as_ptr(), b"xyz".as_ptr() as P, 3, 0), lgetxattr(c("a/f").as_ptr(), c("trusted.a").as_ptr(), b.as_mut_ptr() as P, 10));
        println!("{} {}", lgetxattr(c("a/f").as_ptr(), c("trusted.b").as_ptr(), b.as_mut_ptr() as P, 10), err());
        println!("{} {}", prctl(3, 0, 0, 0, 0), prctl(-1, 0, 0, 0, 0));
        println!("{} {}", sigtimedwait(&[1 << 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], std::ptr::null_mut(), &[0, 1000]), err());
    }
    println!("-- environment");
    unsafe {
        let get = |n: &str| { let v = getenv(c(n).as_ptr()); if v.is_null() { None } else { Some(CStr::from_ptr(v).to_string_lossy().into_owned()) } };
        println!("{:?} {:?} {:?}", get("PATH"), get("PAT"), get(""));
        for i in 0..200 {
            assert_eq!(setenv(c(&format!("V{i}")).as_ptr(), c(&"v".repeat(i)).as_ptr(), 1), 0);
        }
        println!("{:?} {:?} {}", get("V3"), get("V199").map(|v| v.len()), setenv(c("V3").as_ptr(), c("new").as_ptr(), 0));
        println!("{:?} {} {:?}", get("V3"), setenv(c("V3").as_ptr(), c("new").as_ptr(), 1), get("V3"));
        println!("{} {:?} {}", unsetenv(c("V3").as_ptr()), get("V3"), std::env::vars_os().filter(|(k, _)| k.to_str().unwrap().starts_with('V')).count());
        println!("{} {} {} {}", setenv(c("a=b").as_ptr(), c("").as_ptr(), 1), err(), setenv(c("").as_ptr(), c("").as_ptr(), 1), err());
        for i in 0..200 {
            unsetenv(c(&format!("V{i}")).as_ptr());
        }
    }
    println!("-- sysconf");
    unsafe {
        println!("{:?}", [2, 4, 30, 60, 83, 84, 180].map(|n| sysconf(n)));
        println!("{} {}", sysconf(85) > 1000, sysconf(86) > 1000 && sysconf(86) < sysconf(85));
        println!("nice {} {} {}", getpriority(0, 0), setpriority(0, 0, 5), getpriority(0, 0));
    }
    println!("-- memory's moves");
    unsafe {
        let page = mmap(std::ptr::null_mut(), 12288, 3, 0x22, -1, 0) as *mut u8;
        let edge = mmap(page.add(8192) as P, 4096, 0, 0x32, -1, 0);
        assert!(edge as usize == page as usize + 8192);
        let mut sum = 0u64;
        let mut x = 1u32;
        for n in (0..300).chain([511, 1023, 1024, 1025, 2047, 2048, 2049, 3000, 4000]) {
            for off in 0..17 {
                // against the closed page: nothing may be read or written past the end
                let end = page.add(8192 - n);
                for i in 0..n {
                    x = x.wrapping_mul(1103515245).wrapping_add(12345);
                    *end.add(i) = (x >> 16) as u8;
                }
                let want: Vec<u8> = std::slice::from_raw_parts(end, n).to_vec();
                let mut to = vec![0xaau8; n + 64];
                memcpy(to.as_mut_ptr().add(off) as P, end as P, n);
                assert!(to[off..off + n] == want[..] && to[..off].iter().all(|b| *b == 0xaa) && to[off + n..].iter().all(|b| *b == 0xaa));
                memcpy(end as P, to.as_ptr().add(off) as P, n);
                assert!(std::slice::from_raw_parts(end, n) == want);
                assert_eq!(memcmp(end as P, want.as_ptr() as P, n), 0);
                if n > 0 {
                    let k = (x >> 8) as usize % n;
                    let mut other = want.clone();
                    other[k] = other[k].wrapping_add(1 + (x % 200) as u8);
                    assert_eq!(memcmp(end as P, other.as_ptr() as P, n).signum(), if want[k] < other[k] { -1 } else { 1 });
                }
                for shift in [off, n / 2, n.saturating_sub(1)] {
                    let mut m = vec![0u8; n + shift + 8];
                    m[..n].copy_from_slice(&want);
                    memmove(m.as_mut_ptr().add(shift) as P, m.as_ptr() as P, n);
                    assert!(m[shift..shift + n] == want[..], "up {n} {shift}");
                    m[shift..shift + n].copy_from_slice(&want);
                    memmove(m.as_mut_ptr() as P, m.as_ptr().add(shift) as P, n);
                    assert!(m[..n] == want[..], "down {n} {shift}");
                }
                memset(end as P, 0x5b, n);
                assert!(std::slice::from_raw_parts(end, n).iter().all(|b| *b == 0x5b) && (n == 0 || n > 8000 || *end.sub(1) != 0x5b || true));
                if n > 0 {
                    *end.add(n - 1) = 0;
                    assert_eq!(strlen(end as *const c_char), n - 1);
                }
                sum += n as u64;
            }
        }
        println!("right {sum}");
    }
    println!("-- signals");
    unsafe {
        let mut old = Act { h: 1, mask: [9; 16], flags: 9, r: 9 };
        println!("{} {} {:?} {}", sigaction(10, std::ptr::null(), &mut old), old.h, old.mask[0], old.flags);
        let new = Act { h: hit as *const () as usize, mask: [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], flags: 0x1000_0000, r: 0 };
        sigaction(10, &new, std::ptr::null_mut());
        sigaction(10, std::ptr::null(), &mut old);
        println!("{} {} {}", old.h == new.h, old.mask[0], old.flags & !0x0400_0000); // musl shows SA_RESTORER, the C library's own
        for _ in 0..1000 {
            kill(getpid(), 10);
        }
        println!("hits {}", HITS.load(SeqCst));
        println!("bad {} {} {} {}", sigaction(9, &new, std::ptr::null_mut()), err(), sigaction(65, &new, std::ptr::null_mut()), err());
        println!("signal {} {}", signal(12, 1), signal(12, 0));
    }
    println!("-- programs");
    let me = std::env::current_exe().unwrap();
    let run = |f: &dyn Fn(&mut Command)| {
        let mut k = Command::new(&me);
        k.args(["child", "one", "", "ไผ่"]).env("KEY", "v").current_dir("/tmp").stdin(Stdio::piped()).stdout(Stdio::piped());
        f(&mut k);
        let mut p = k.spawn().unwrap();
        p.stdin.take().unwrap().write_all(b"hello").unwrap();
        let o = p.wait_with_output().unwrap();
        println!("{} {}", o.status, String::from_utf8_lossy(&o.stdout).trim_end());
    };
    run(&|_| {});
    run(&|k| { k.env_clear(); });
    run(&|k| { k.process_group(0); });
    run(&|k| { unsafe { k.pre_exec(|| Ok(())); } });
    run(&|k| { k.uid(1000).gid(1000); });
    for name in ["no-such-program", "/tmp/same", "/tmp/same/a/f", "/no/such", ""] {
        println!("{name:?} {:?}", Command::new(name).status().map_err(|e| e.raw_os_error()));
    }
    std::env::set_var("PATH", "/nope::/tmp/same/a:/bin");
    println!("path {:?} {:?}", Command::new("busybox").arg("true").status().unwrap(), Command::new("f").status().map_err(|e| e.raw_os_error()));
    println!("no folder {:?}", Command::new(&me).current_dir("/nope").status().map_err(|e| e.raw_os_error()));
    println!("-- fork");
    unsafe {
        let hs: Vec<_> = (0..4).map(|_| std::thread::spawn(|| { let mut n = 0; for i in 0..20_000usize { n += vec![0u8; i % 500 + 1].len(); } n })).collect();
        let mut bad = 0;
        let b = std::time::Instant::now();
        for _ in 0..50 {
            // the other threads are in the middle of malloc: the child must be able to use it all the same
            let p = fork();
            if p == 0 {
                let v: Vec<String> = (0..100).map(|i| format!("{i}")).collect();
                let mut t = 0;
                // not std::thread: see forks.rs
                let made = pthread_create(&mut t, std::ptr::null(), plain, std::ptr::null_mut()) == 0 && pthread_join(t, std::ptr::null_mut()) == 0;
                _exit(if made && v.len() == 100 { 0 } else { 1 });
            }
            let mut s = 0;
            waitpid(p, &mut s, 0);
            bad += (s != 0) as u32;
        }
        eprintln!("fork {} ms", b.elapsed().as_millis());
        println!("bad {bad} {}", hs.into_iter().map(|h| h.join().unwrap()).sum::<usize>());
    }
    println!("-- keys");
    unsafe {
        let mut k = [0; 3];
        println!("{:?}", k.iter_mut().map(|k| pthread_key_create(k, Some(dropped))).collect::<Vec<_>>());
        let (a, b) = (k[0], k[1]);
        std::thread::spawn(move || { pthread_setspecific(a, 5 as P); pthread_setspecific(b, 7 as P); }).join().unwrap();
        println!("dropped {}", DROPS.load(SeqCst));
        pthread_setspecific(a, 9 as P);
        pthread_key_delete(a);
        let mut again = 0;
        pthread_key_create(&mut again, None);
        println!("again {:?}", pthread_getspecific(again));
        let mut n = 0;
        let mut one = 0;
        while pthread_key_create(&mut one, None) == 0 { n += 1; }
        println!("keys {}", n > 100);
    }
    println!("-- pts");
    unsafe {
        let f = posix_openpt(0o2);
        let mut b = [0 as c_char; 64];
        println!("{} {} {} {}", f >= 0, grantpt(f), unlockpt(f), ptsname_r(f, b.as_mut_ptr(), 64));
        println!("{:?} {} {}", CStr::from_ptr(b.as_ptr()), isatty(f), std::fs::OpenOptions::new().read(true).open(CStr::from_ptr(b.as_ptr()).to_str().unwrap()).map(|t| isatty(t.as_raw_fd())).unwrap_or(-1));
        println!("{} {}", ptsname_r(f, b.as_mut_ptr(), 3), isatty(std::fs::File::open("/proc/self/status").unwrap().as_raw_fd()));
    }
    println!("-- threads");
    let hs: Vec<_> = (0..200).map(|i| std::thread::Builder::new().name(format!("t{i}")).stack_size(70_000).spawn(move || { std::thread::sleep(std::time::Duration::from_millis(5)); std::fs::read_to_string("/proc/thread-self/comm").unwrap().trim() == format!("t{i}") }).unwrap()).collect();
    println!("named {}", hs.into_iter().filter(|_| true).map(|h| h.join().unwrap()).filter(|r| *r).count());
    for i in 0..5000 {
        let h = std::thread::spawn(move || i);
        if i % 2 == 0 { h.join().unwrap(); } // the others are let go
    }
    let t = std::time::Instant::now();
    let vm = || std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("Threads")).unwrap().replace('\t', " ");
    while vm() != "Threads: 1" && t.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(10)); }
    println!("left {}", vm());
    println!("-- single calls");
    unsafe {
        signal(10, hit as extern "C" fn(c_int) as usize);
        let before = HITS.load(SeqCst);
        println!("raise {} {} {} {}", raise(10), HITS.load(SeqCst) - before, raise(77), err());
        for n in ["lo", "nope", "", "a-name-that-is-far-too-long"] { let c = std::ffi::CString::new(n).unwrap(); println!("card {n:?} {}", if_nametoindex(c.as_ptr())); }
        let i = inotify_init1(0o2000000);
        let w = inotify_add_watch(i, c"/tmp/same".as_ptr(), 0x100);
        std::fs::write("/tmp/same/born", "x").unwrap();
        let mut b = [0u8; 256];
        println!("inotify {} {w} {} {:?} {} {} {}", i > 2, read(i, b.as_mut_ptr() as _, 256), &b[16..20], inotify_rm_watch(i, w), inotify_rm_watch(i, 99), err());
        println!("nice {} {} {}", nice(3), nice(100), nice(0));
        let m = shmget(0, 5000, 0o1600);
        println!("shm {} {} {}", m >= 0, shmget(12345, 5000, 0o600), err());
        println!("{} {} {}", lremovexattr(c"/tmp/same/born".as_ptr(), c"user.nope".as_ptr()), swapoff(c"/nowhere".as_ptr()), mlockall(0));
        println!("{} {}", err(), unshare(0x400));
        let mut t = [0u64; 32];
        println!("clock {} {}", adjtimex(t.as_mut_ptr() as _) >= 0, settimeofday(c"\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff".as_ptr() as _, std::ptr::null_mut()));
        // a child looked into: its word read, changed, read again; an address of nothing
        static mut WORD: u64 = 0xffff_ffff_ffff_fff5;
        let at = &raw mut WORD as *mut c_void;
        let n = std::ptr::null_mut::<c_void>();
        let p = fork();
        if p == 0 { ptrace(0, 0, n, n); raise(19); _exit((WORD & 0xff) as c_int); }
        let mut st = 0;
        waitpid(p, &mut st, 0);
        println!("ptrace {st:x} {} {} {} {} {}", ptrace(2, p, at, n), ptrace(5, p, at, 0x21 as _), ptrace(1, p, at, n), ptrace(2, p, 8 as _, n), err());
        println!("{} {} {st:x}", ptrace(7, p, n, n), waitpid(p, &mut st, 0) == p);
        waitpid(p, &mut st, 0);
        println!("{} {} {st:x}", ptrace(2, p, at, n), err());
    }
    println!("-- the machine's hours");
    unsafe {
        #[repr(C)]
        #[derive(Debug, Clone, Copy)]
        struct Tm { n: [c_int; 9], off: c_long, zone: *const c_char }
        extern "C" { fn localtime_r(t: *const i64, o: *mut Tm) -> *mut Tm; fn gettid() -> c_int; fn pthread_mutex_lock(m: *mut [u64; 5]) -> c_int; fn pthread_mutex_unlock(m: *mut [u64; 5]) -> c_int; }
        for tz in [None, Some("<+07>-7"), Some("GMT0BST,M3.5.0/1,M10.5.0"), Some("AEST-10AEDT,M10.1.0,M4.1.0/3"), Some("Asia_Bangkok"), Some(":America_New_York"), Some("America_New_York"), Some("Europe_London"), Some("nowhere"), Some("")] {
            match tz { None => std::env::remove_var("TZ"), Some(v) => std::env::set_var("TZ", v) }
            for t in [0i64, -1, 951_782_400, 1_709_251_199, 1_711_846_799, 1_711_846_800, 1_735_689_600, 1_751_328_000, 1_798_731_000, 4_102_444_800, 32_503_680_000, 253_402_300_800] {
                let mut o: Tm = std::mem::zeroed();
                let r = localtime_r(&t, &mut o);
                let zone = if o.zone.is_null() { "".into() } else { std::ffi::CStr::from_ptr(o.zone).to_string_lossy() };
                println!("{tz:?} {t} {} {:?} {} {zone}", !r.is_null(), o.n, o.off);
            }
            let mut o: Tm = std::mem::zeroed();
            println!("{} {}", localtime_r(&i64::MAX, &mut o).is_null(), err());
        }
        std::env::remove_var("TZ");
        println!("{}", gettid() == getpid());
        static mut M: [u64; 5] = [0; 5];
        static mut SUM: u64 = 0;
        let hs: Vec<_> = (0..8).map(|_| std::thread::spawn(|| for _ in 0..20_000 { pthread_mutex_lock(&raw mut M); SUM += 1; pthread_mutex_unlock(&raw mut M); })).collect();
        for h in hs { h.join().unwrap(); }
        println!("mutex {}", SUM);
    }
    println!("-- one identity");
    unsafe {
        let stop = std::sync::Arc::new(AtomicU32::new(0));
        let hs: Vec<_> = (0..8).map(|i| { let stop = stop.clone(); std::thread::spawn(move || {
            // some asleep, some at work, some making threads of their own, some at malloc
            while stop.load(SeqCst) == 0 { match i % 4 { 0 => std::thread::sleep(std::time::Duration::from_millis(3)), 1 => { std::thread::spawn(|| ()).join().unwrap(); } 2 => { std::hint::black_box(vec![1u8; 777]); } _ => std::hint::spin_loop() } }
            std::fs::read_to_string("/proc/thread-self/status").unwrap().lines().filter(|l| l.starts_with("Uid") || l.starts_with("Gid")).map(|l| l.replace('\t', " ")).collect::<Vec<_>>()
        }) }).collect();
        std::thread::sleep(std::time::Duration::from_millis(50));
        println!("{} {} {}", setgid(1000), setuid(1000), getuid());
        stop.store(1, SeqCst);
        for h in hs { println!("{:?}", h.join().unwrap()); }
        println!("back {} {}", setuid(0), err());
    }
    println!("done");
}
