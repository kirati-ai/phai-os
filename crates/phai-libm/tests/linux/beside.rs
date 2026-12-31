//! Phai's numbers beside musl's, in the trial's machine: linked with musl, ours as a crate of Rust (tools/libm-try.sh).
//!   beside f32 [EVERY]   every EVERY-th f32 there is through each function of one f32 (the exact ones 8 times as close)
//!   beside f64 [N]       N numbers of eight kinds through each function of f64, and the f32 ones of two and three
//!   beside speed         ns a call
//!   beside truth NAME    2,000 numbers with ours and musl's answer, for tests/truth.py to say who is nearer
//! The f32 functions of one and two are held against musl's f64 answer rounded once. fma against the processor's own instruction.
//! What must be exact (rounding, sqrt, fma, fmod) must be the same to the last bit; the rest within 1 unit of musl's,
//! sinh, cosh and tanh within 2: both sides are up to 1.2 units from the true value there, to either side (`truth`).
#![allow(dead_code, clippy::all)]
use phai_libm as ours;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

type D1 = (&'static str, bool, fn(f64) -> f64, fn(f64) -> f64);
type F1 = (&'static str, bool, fn(f32) -> f32, fn(f32) -> f32);
type D2 = (&'static str, bool, fn(f64, f64) -> f64, fn(f64, f64) -> f64);
type F2 = (&'static str, bool, fn(f32, f32) -> f32, fn(f32, f32) -> f32);
macro_rules! one {
    ($($n:ident $f:ident $e:expr;)*) => {
        mod c { extern "C" { $(pub fn $n(x: f64) -> f64; pub fn $f(x: f32) -> f32;)* } }
        const D1S: &[D1] = &[$((stringify!($n), $e, |x| ours::$n(x), |x| unsafe { c::$n(x) })),*];
        const F1S: &[F1] = &[$((stringify!($f), $e, |x| ours::$f(x), |x| unsafe { c::$n(x as f64) as f32 })),*];
        const FAST: &[fn(f32) -> f32] = &[$(|x| unsafe { c::$f(x) }),*];
    };
}
macro_rules! two {
    ($($n:ident $f:ident $e:expr;)*) => {
        mod d {
            extern "C" {
                $(pub fn $n(x: f64, y: f64) -> f64; pub fn $f(x: f32, y: f32) -> f32;)*
            }
        }
        const D2S: &[D2] = &[$((stringify!($n), $e, |x, y| ours::$n(x, y), |x, y| unsafe { d::$n(x, y) })),*];
        const F2S: &[F2] = &[$((stringify!($f), $e, |x, y| ours::$f(x, y), |x, y| unsafe { d::$n(x as f64, y as f64) as f32 })),*];
    };
}
one! { sin sinf false; cos cosf false; tan tanf false; asin asinf false; acos acosf false; atan atanf false; sinh sinhf false; cosh coshf false;
 tanh tanhf false; acosh acoshf false; asinh asinhf false; atanh atanhf false; exp expf false; exp2 exp2f false; expm1 expm1f false; log logf false; log2 log2f false; log10 log10f false; log1p log1pf false;
 cbrt cbrtf false; floor floorf true; ceil ceilf true; trunc truncf true; round roundf true; rint rintf true; sqrt sqrtf true; }
two! { atan2 atan2f false; pow powf false; fmod fmodf true; hypot hypotf false; }

/// The instruction of the processor (musl's `fma` loses the sign of a product too small to be a number).
#[target_feature(enable = "fma")]
unsafe fn cpu(x: f64, y: f64, z: f64) -> f64 {
    use std::arch::x86_64::*;
    _mm_cvtsd_f64(_mm_fmadd_sd(_mm_set_sd(x), _mm_set_sd(y), _mm_set_sd(z)))
}
#[target_feature(enable = "fma")]
unsafe fn cpuf(x: f32, y: f32, z: f32) -> f32 {
    use std::arch::x86_64::*;
    _mm_cvtss_f32(_mm_fmadd_ss(_mm_set_ss(x), _mm_set_ss(y), _mm_set_ss(z)))
}

/// How many numbers of the kind lie between the two; a wrong NaN or a zero of the wrong sign is as far as can be.
fn units(a: f64, b: f64) -> u64 {
    if a.is_nan() && b.is_nan() {
        return 0;
    }
    if a.is_nan() != b.is_nan() || (a == 0.0 && b == 0.0 && a.to_bits() != b.to_bits()) {
        return u64::MAX;
    }
    let o = |x: f64| if x < 0.0 { -(x.abs().to_bits() as i64) } else { x.abs().to_bits() as i64 };
    o(a).abs_diff(o(b))
}
fn unitsf(a: f32, b: f32) -> u64 {
    if a.is_nan() && b.is_nan() {
        return 0;
    }
    if a.is_nan() != b.is_nan() || (a == 0.0 && b == 0.0 && a.to_bits() != b.to_bits()) {
        return u64::MAX;
    }
    let o = |x: f32| if x < 0.0 { -(x.abs().to_bits() as i64) } else { x.abs().to_bits() as i64 };
    o(a).abs_diff(o(b))
}

/// What it must be: musl's, but for acosh below 1, which has none (C17 7.12.5.1: a domain error; F.10.2.1: a NaN) and where musl gives a number.
fn std(name: &str, x: f64, m: f64) -> f64 {
    if name.starts_with("acosh") && x < 1.0 { f64::NAN } else { m }
}

#[derive(Default)]
struct Seen {
    differ: AtomicU64,
    most: AtomicU64,
    at: [AtomicU64; 3],
}
impl Seen {
    fn see(&self, u: u64, at: [u64; 3]) {
        if u == 0 {
            return;
        }
        self.differ.fetch_add(1, Relaxed);
        if u > self.most.fetch_max(u, Relaxed) {
            for i in 0..3 {
                self.at[i].store(at[i], Relaxed);
            }
        }
    }
    /// True when it is as it must be.
    fn say(&self, name: &str, exact: bool, n: u64) -> bool {
        let (d, m) = (self.differ.load(Relaxed), self.most.load(Relaxed));
        let ok = m <= if exact { 0 } else if name.ends_with('h') { 2 } else { 1 };
        let at: Vec<String> = self.at.iter().map(|a| format!("{:x}", a.load(Relaxed))).collect();
        let at = if d > 0 { format!(", at {}", at.join(" ")) } else { String::new() };
        println!("{} {name}: {n} numbers, {d} differ, most {m}{at}", if ok { "ok " } else { "BAD" });
        ok
    }
}

const T: u64 = 4;
fn each(f: impl Fn(u64) + Sync) {
    std::thread::scope(|s| {
        for t in 0..T {
            let f = &f;
            s.spawn(move || f(t));
        }
    });
}

/// SplitMix64.
struct R(u64);
impl R {
    fn n(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58476d1ce4e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d049bb133111eb);
        z ^ z >> 31
    }
    fn unit(&mut self) -> f64 {
        (self.n() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn f(&mut self, i: u64) -> f64 {
        const S: [f64; 24] = [
            0.0, -0.0, 0.5, -0.5, 1.0, -1.0, 1.5, 2.5, -2.5, 2.0, 3.0, -3.0, 0.49999999999999994, -0.49999999999999994, 4503599627370497.0,
            -9007199254740991.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, f64::MAX, f64::MIN_POSITIVE, 5e-324, 709.782712893384, -745.1332191019411,
        ];
        let b = self.n();
        let sign = if b & 1 == 1 { -1.0 } else { 1.0 };
        match i % 8 {
            0 | 1 => f64::from_bits(b),
            2 => sign * self.unit() * 40.0,
            3 => sign * self.unit() * 760.0,
            // beside the multiples of a quarter turn
            4 => f64::from_bits(((self.n() % 1_000_000 + 1) as f64 * std::f64::consts::FRAC_PI_2).to_bits() + b % 5 - 2),
            5 => 1.0 + sign * self.unit() * 2f64.powi(-((b >> 8) as i32 & 63)),
            // halves, wholes, wholes and a little
            6 => sign * (self.n() >> 10) as f64 * 2f64.powi(-((b >> 8) as i32 % 56)),
            _ if b % 64 < 24 => S[(b % 64) as usize],
            _ => f64::from_bits(b & 0x801f_ffff_ffff_ffff),
        }
    }
    fn g(&mut self, i: u64) -> f32 {
        if i % 8 < 2 {
            f32::from_bits(self.n() as u32)
        } else {
            self.f(i) as f32
        }
    }
}

fn every_f32(n: u64) -> bool {
    let mut good = true;
    for (name, exact, o, m) in F1S {
        let every = if *exact { n.div_ceil(8) | 1 } else { n | 1 };
        let s = Seen::default();
        each(|t| {
            let mut i = t * every;
            while i < 1 << 32 {
                let x = f32::from_bits(i as u32);
                s.see(unitsf(o(x), std(name, x as f64, m(x) as f64) as f32), [i, 0, 0]);
                i += every * T;
            }
        });
        good &= s.say(name, *exact, (1u64 << 32) / every);
    }
    good
}

fn many_f64(n: u64) -> bool {
    let mut good = true;
    for (name, exact, o, m) in D1S {
        let s = Seen::default();
        each(|t| {
            let mut r = R(t + 1);
            for i in 0..n / T {
                let x = r.f(i);
                s.see(units(o(x), std(name, x, m(x))), [x.to_bits(), 0, 0]);
            }
        });
        good &= s.say(name, *exact, n);
    }
    for (name, exact, o, m) in D2S {
        let s = Seen::default();
        each(|t| {
            let mut r = R(t + 9);
            for i in 0..n / T {
                let (x, y) = (r.f(i), r.f(i / 8));
                s.see(units(o(x, y), m(x, y)), [x.to_bits(), y.to_bits(), 0]);
            }
        });
        good &= s.say(name, *exact, n);
    }
    for (name, exact, o, m) in F2S {
        let s = Seen::default();
        each(|t| {
            let mut r = R(t + 19);
            for i in 0..n / T {
                let (x, y) = (r.g(i), r.g(i / 8));
                s.see(unitsf(o(x, y), m(x, y)), [x.to_bits() as u64, y.to_bits() as u64, 0]);
            }
        });
        good &= s.say(name, *exact, n);
    }
    // The third is beside the product, or half a unit of the answer away from it, where a second rounding shows.
    let (s, g) = (Seen::default(), Seen::default());
    each(|t| {
        let mut r = R(t + 29);
        for i in 0..n / T {
            let (x, y) = (r.f(i), r.f(i / 8));
            let p = x * y;
            let z = match i / 64 % 4 {
                0 => r.f(i / 3),
                1 => -p,
                2 => -p * (1.0 + (r.n() % 9) as f64 * f64::EPSILON),
                _ => p * 2f64.powi((r.n() % 120) as i32 - 60),
            };
            s.see(units(ours::fma(x, y, z), unsafe { cpu(x, y, z) }), [x.to_bits(), y.to_bits(), z.to_bits()]);
            let (x, y) = (r.g(i), r.g(i / 8));
            let p = x * y;
            let z = match i / 64 % 4 {
                0 => r.g(i / 3),
                1 => -p,
                2 => p * 2f32.powi(24 + (r.n() % 4) as i32),
                _ => p * 2f32.powi((r.n() % 60) as i32 - 30),
            };
            g.see(unitsf(ours::fmaf(x, y, z), unsafe { cpuf(x, y, z) }), [x.to_bits() as u64, y.to_bits() as u64, z.to_bits() as u64]);
        }
    });
    let a = s.say("fma", true, n);
    let b = g.say("fmaf", true, n);
    good && a && b
}

fn speed() {
    let mut r = R(5);
    let v: Vec<(f64, f64)> = (0..4096).map(|_| (r.unit() * 20.0 + 0.01, r.unit() * 5.0)).collect();
    let time = |f: &dyn Fn(f64, f64) -> f64| {
        let mut best = f64::MAX;
        for _ in 0..7 {
            let t = std::time::Instant::now();
            let mut s = 0.0;
            for _ in 0..50 {
                for &(x, y) in &v {
                    s += f(x, y);
                }
            }
            std::hint::black_box(s);
            best = best.min(t.elapsed().as_nanos() as f64 / (50 * 4096) as f64);
        }
        best
    };
    // asin, acos and atanh want -1 to 1
    let k = |n: &str| if n.starts_with('a') && !n.starts_with("acosh") && !n.starts_with("asinh") { 0.049 } else { 1.0 };
    for (n, _, o, m) in D1S {
        let k = k(n);
        println!("{n}: musl {:.1} ours {:.1} ns", time(&|x, _| m(x * k)), time(&|x, _| o(x * k)));
    }
    for (n, _, o, m) in D2S {
        println!("{n}: musl {:.1} ours {:.1} ns", time(&|x, y| m(x, y)), time(&|x, y| o(x, y)));
    }
    for ((n, _, o, _), m) in F1S.iter().zip(FAST) {
        let k = k(n);
        println!("{n}: musl {:.1} ours {:.1} ns", time(&|x, _| m((x * k) as f32) as f64), time(&|x, _| o((x * k) as f32) as f64));
    }
}

fn truth(name: &str) {
    let mut r = R(77);
    if let Some((_, _, o, m)) = D1S.iter().find(|f| f.0 == name) {
        for i in 0..2000 {
            let x = r.f(2 + i % 4);
            println!("T {name} {:016x} 0 {:016x} {:016x}", x.to_bits(), o(x).to_bits(), m(x).to_bits());
        }
    }
    if let Some((_, _, o, m)) = D2S.iter().find(|f| f.0 == name) {
        for i in 0..2000 {
            // pow: beside 1 with great powers, and any number with small ones
            let x = if i % 2 == 0 { 1.0 + (r.unit() - 0.5) * 2f64.powi(-20) } else { r.unit() * 100.0 };
            let y = (r.unit() - 0.5) * if i % 2 == 0 { 2f64.powi(33) } else { 200.0 };
            println!("T {name} {:016x} {:016x} {:016x} {:016x}", x.to_bits(), y.to_bits(), o(x, y).to_bits(), m(x, y).to_bits());
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |d: u64| a.get(2).and_then(|x| x.parse().ok()).unwrap_or(d);
    let good = match a.get(1).map(|s| s.as_str()) {
        Some("f32") => every_f32(n(97)),
        Some("f64") => many_f64(n(8_000_000)),
        Some("truth") => return a[2..].iter().for_each(|n| truth(n)),
        _ => return speed(),
    };
    println!("{}", if good { "ALL AS IT MUST BE" } else { "NOT ALL" });
}
