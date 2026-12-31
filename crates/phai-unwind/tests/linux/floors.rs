//! What a panic must do, asked of a whole program: run it once linked with the system's unwinder and once with Phai's
//! (tools/libr.sh unwind), and the lines must be the same. `floors speed` measures instead.
use std::cell::RefCell;
use std::ffi::{c_int, c_void};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

thread_local! { static SEEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) }; }
struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        SEEN.with(|s| s.borrow_mut().push(self.0));
    }
}
fn seen() -> Vec<u32> {
    SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

#[inline(never)]
fn down(n: u32, keep: &mut u64) -> u64 {
    // registers a caller expects back: many values live across the call, and a drop on every floor
    let _d = D(n);
    let (a, b, c, d, e) = (*keep ^ 1, *keep ^ 2, *keep ^ 3, *keep ^ 4, *keep ^ 5);
    if n == 0 {
        panic!("the bottom, {keep}");
    }
    let r = down(n - 1, keep);
    a ^ b ^ c ^ d ^ e ^ r
}
#[inline(never)]
fn wide<const N: usize>(n: u32) -> usize {
    // a big frame of its own size (stack probes), nested in others
    let room = std::hint::black_box([n as u8; N]);
    let _d = D(N as u32);
    if n == 0 {
        std::panic::panic_any(String::from("from a wide floor"));
    }
    wide::<N>(n - 1) + room[N / 2] as usize
}
/// Catches, and shows that its own values are whole after it.
#[inline(never)]
fn holds(depth: u32) -> String {
    let (a, b, c) = (std::hint::black_box(11u64), std::hint::black_box(22u64), std::hint::black_box(33u64));
    let f = std::hint::black_box(2.5f64);
    let name = format!("n{depth}");
    let r = catch_unwind(AssertUnwindSafe(|| down(depth, &mut 7)));
    format!("{} {a} {b} {c} {f} {name} {:?}", r.is_err(), r.err().and_then(|e| e.downcast_ref::<String>().cloned()))
}

#[repr(C)]
struct Ctx([u8; 0]);
extern "C-unwind" {
    fn _Unwind_Backtrace(f: extern "C" fn(*mut Ctx, *mut c_void) -> c_int, w: *mut c_void) -> c_int;
    fn _Unwind_GetIP(c: *mut Ctx) -> usize;
    fn _Unwind_GetCFA(c: *mut Ctx) -> usize;
    fn _Unwind_FindEnclosingFunction(pc: *mut c_void) -> *mut c_void;
    fn _Unwind_ForcedUnwind(e: *mut Exc, stop: extern "C-unwind" fn(c_int, c_int, u64, *mut Exc, *mut Ctx, *mut c_void) -> c_int, w: *mut c_void) -> c_int;
}
#[repr(C, align(16))]
struct Exc([u64; 4]);
extern "C" fn count(c: *mut Ctx, w: *mut c_void) -> c_int {
    let v = unsafe { &mut *(w as *mut Vec<(usize, usize)>) };
    v.push(unsafe { (_Unwind_GetIP(c), _Unwind_GetCFA(c)) });
    if v.len() > 100_000 { 4 } else { 0 }
}
#[inline(never)]
fn walk(n: u32) -> (c_int, Vec<(usize, usize)>) {
    if n > 0 {
        let r = walk(n - 1);
        return std::hint::black_box(r);
    }
    let mut v = Vec::new();
    let r = unsafe { _Unwind_Backtrace(count, &mut v as *mut _ as *mut c_void) };
    (r, v)
}
extern "C-unwind" fn stop(_: c_int, a: c_int, _: u64, _: *mut Exc, _: *mut Ctx, w: *mut c_void) -> c_int {
    let n = unsafe { &mut *(w as *mut u32) };
    *n += 1;
    if a & 16 != 0 {
        // the end of the stack: this thread is done, as pthread_exit would have it
        println!("forced: end of the stack, dropped {:?}", seen());
        std::process::exit(0);
    }
    0
}
#[inline(never)]
fn forced(n: u32) {
    let _d = D(n);
    if n == 0 {
        // they outlive this floor, which goes with the others
        let (e, floors) = (Box::leak(Box::new(Exc([0; 4]))), Box::leak(Box::new(0u32)));
        let r = unsafe { _Unwind_ForcedUnwind(e, stop, floors as *mut _ as *mut c_void) };
        println!("forced came back {r}");
        return;
    }
    forced(n - 1);
    std::hint::black_box(n);
}

fn main() {
    let how = std::env::args().nth(1).unwrap_or_default();
    std::panic::set_hook(Box::new(|_| {}));
    match how.as_str() {
        "speed" => {
            for (depth, times) in [(0u32, 40_000u32), (10, 20_000), (100, 2_000)] {
                let t = std::time::Instant::now();
                for _ in 0..times {
                    let _ = catch_unwind(|| down(depth, &mut 7));
                    seen();
                }
                println!("{depth} floors: {} ns a panic", t.elapsed().as_nanos() / u128::from(times));
            }
            return;
        }
        "abort-in-drop" => {
            struct Bad;
            impl Drop for Bad {
                fn drop(&mut self) {
                    panic!("again");
                }
            }
            let _ = catch_unwind(|| {
                let _b = Bad;
                panic!("first");
            });
            println!("must not be seen");
            return;
        }
        "nobody" => {
            let _ = std::panic::take_hook();
            let _d = D(1);
            panic!("caught by nobody");
        }
        "forced" => {
            forced(5);
            return;
        }
        "trace" => {
            println!("{}", std::backtrace::Backtrace::force_capture().to_string().lines().count() > 6);
            return;
        }
        _ => {}
    }
    for n in [0, 1, 5] {
        println!("{} dropped {:?}", holds(n), seen());
    }
    println!("deep {} {}", holds(20_000).len(), seen().len());
    for r in [catch_unwind(|| wide::<100>(3)), catch_unwind(|| wide::<5000>(3)), catch_unwind(|| wide::<70_000>(3))] {
        println!("wide {:?} {:?}", r.err().and_then(|e| e.downcast_ref::<String>().cloned()), seen());
    }
    // caught, thrown on, caught again, inside a drop inside a panic
    struct Inside;
    impl Drop for Inside {
        fn drop(&mut self) {
            let r = catch_unwind(|| down(2, &mut 1));
            SEEN.with(|s| s.borrow_mut().push(if r.is_err() { 900 } else { 901 }));
        }
    }
    let r = catch_unwind(|| {
        let _i = Inside;
        let r = catch_unwind(|| down(3, &mut 1));
        resume_unwind(r.unwrap_err());
    });
    println!("again {} {:?}", r.is_err(), seen());
    let v = vec![3, 1, 2];
    let r = catch_unwind(AssertUnwindSafe(|| { let mut v: Vec<i32> = v.clone(); v.sort_by(|a, b| if *a == 2 { panic!("in sort") } else { a.cmp(b) }); v }));
    println!("through std {}", r.is_err());
    extern "C-unwind" fn c_side(f: fn()) {
        let _d = D(77);
        f();
    }
    println!("through C {} {:?}", catch_unwind(|| c_side(|| panic!("x"))).is_err(), seen());
    let hs: Vec<_> = (0..16u32).map(|i| std::thread::spawn(move || {
        let mut n = 0;
        for k in 0..500 {
            n += catch_unwind(|| down((i + k) % 20, &mut 3)).is_err() as u32;
            assert_eq!(seen().len() as u32, (i + k) % 20 + 1);
        }
        if i % 2 == 0 { panic!("thread {i}") }
        n
    })).collect();
    println!("threads {:?}", hs.into_iter().map(|h| h.join().map_err(|e| e.downcast_ref::<String>().cloned())).collect::<Vec<_>>());
    let (r, v) = walk(50);
    let start = unsafe { _Unwind_FindEnclosingFunction(v[10].0 as *mut c_void) } as usize;
    println!("walk {r} {} rising {} inside {}", v.len() > 52, v.windows(2).all(|w| w[0].1 < w[1].1), start > 0 && start < v[10].0 && v[10].0 - start < 4096);
    println!("done");
}
