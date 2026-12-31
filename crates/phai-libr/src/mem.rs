//! memcpy and its like (ISO C17 7.24; POSIX.1-2024). SSE2, which every x86-64 has (psABI AMD64, 1.1); long pieces by the processor's own
//! `rep movsb`/`rep stosb` (Intel's Optimization Manual, "Enhanced REP MOVSB and STOSB").
//!
//! # Safety
//! The names of ISO C 7.26: `n` bytes at each pointer are the caller's to read, or to write; only `memmove`'s may lie over one another.
use crate::sys::*;
use core::arch::asm;
use core::arch::x86_64::*;

/// From here on the processor's own copying is the faster.
const LONG: usize = 2048;

#[inline(always)]
unsafe fn get(p: *const u8) -> __m128i {
    _mm_loadu_si128(p as *const __m128i)
}
#[inline(always)]
unsafe fn put(p: *mut u8, v: __m128i) {
    _mm_storeu_si128(p as *mut __m128i, v)
}
macro_rules! ends {
    ($t:ty, $d:expr, $s:expr, $n:expr) => {{
        let last = $n - core::mem::size_of::<$t>();
        let (a, b) = (($s as *const $t).read_unaligned(), ($s.add(last) as *const $t).read_unaligned());
        ($d as *mut $t).write_unaligned(a);
        ($d.add(last) as *mut $t).write_unaligned(b);
    }};
}

/// Everything is read before anything is written: right for pieces that overlap too.
#[inline(always)]
unsafe fn few(d: *mut u8, s: *const u8, n: usize) {
    match n {
        0 => {}
        1 => *d = *s,
        2..=3 => ends!(u16, d, s, n),
        4..=7 => ends!(u32, d, s, n),
        8..=15 => ends!(u64, d, s, n),
        16..=32 => {
            let (a, b) = (get(s), get(s.add(n - 16)));
            put(d, a);
            put(d.add(n - 16), b);
        }
        33..=64 => {
            let (a, b, x, y) = (get(s), get(s.add(16)), get(s.add(n - 32)), get(s.add(n - 16)));
            put(d, a);
            put(d.add(16), b);
            put(d.add(n - 32), x);
            put(d.add(n - 16), y);
        }
        _ => {
            let (a, b, e, f) = (get(s), get(s.add(16)), get(s.add(32)), get(s.add(48)));
            let (w, x, y, z) = (get(s.add(n - 64)), get(s.add(n - 48)), get(s.add(n - 32)), get(s.add(n - 16)));
            put(d, a);
            put(d.add(16), b);
            put(d.add(32), e);
            put(d.add(48), f);
            put(d.add(n - 64), w);
            put(d.add(n - 48), x);
            put(d.add(n - 32), y);
            put(d.add(n - 16), z);
        }
    }
}

/// From the front, for n > 128. Right too where `d` lies below `s`, however near: the end is read before it can be written over.
unsafe fn forward(d: *mut u8, s: *const u8, n: usize) {
    let (w, x, y, z) = (get(s.add(n - 64)), get(s.add(n - 48)), get(s.add(n - 32)), get(s.add(n - 16)));
    let mut i = 0;
    while i < n - 64 {
        let (a, b, e, f) = (get(s.add(i)), get(s.add(i + 16)), get(s.add(i + 32)), get(s.add(i + 48)));
        put(d.add(i), a);
        put(d.add(i + 16), b);
        put(d.add(i + 32), e);
        put(d.add(i + 48), f);
        i += 64;
    }
    put(d.add(n - 64), w);
    put(d.add(n - 48), x);
    put(d.add(n - 32), y);
    put(d.add(n - 16), z);
}
unsafe fn backward(d: *mut u8, s: *const u8, n: usize) {
    let (w, x, y, z) = (get(s), get(s.add(16)), get(s.add(32)), get(s.add(48)));
    let mut i = n;
    while i > 64 {
        let (a, b, e, f) = (get(s.add(i - 16)), get(s.add(i - 32)), get(s.add(i - 48)), get(s.add(i - 64)));
        put(d.add(i - 16), a);
        put(d.add(i - 32), b);
        put(d.add(i - 48), e);
        put(d.add(i - 64), f);
        i -= 64;
    }
    put(d, w);
    put(d.add(16), x);
    put(d.add(32), y);
    put(d.add(48), z);
}

#[no_mangle]
pub unsafe extern "C" fn memcpy(d: P, s: *const c_void, n: usize) -> P {
    let (to, from) = (d as *mut u8, s as *const u8);
    if n <= 128 {
        few(to, from, n);
    } else if n >= LONG {
        asm!("rep movsb", inout("rcx") n => _, inout("rdi") to => _, inout("rsi") from => _, options(nostack, preserves_flags));
    } else {
        forward(to, from, n);
    }
    d
}
#[no_mangle]
pub unsafe extern "C" fn memmove(d: P, s: *const c_void, n: usize) -> P {
    let (to, from) = (d as *mut u8, s as *const u8);
    if n <= 128 {
        few(to, from, n);
    } else if (to as usize).wrapping_sub(from as usize) >= n {
        // `rep movsb` onto a piece just below is right, but slow byte by byte: only where they lie apart
        if n >= LONG && (from as usize).wrapping_sub(to as usize) >= n {
            return memcpy(d, s, n);
        }
        forward(to, from, n);
    } else if to as usize != from as usize {
        backward(to, from, n);
    }
    d
}
#[no_mangle]
pub unsafe extern "C" fn memset(d: P, v: c_int, n: usize) -> P {
    let p = d as *mut u8;
    let w = (v as u8 as u64).wrapping_mul(0x0101_0101_0101_0101);
    match n {
        0 => {}
        1 => *p = v as u8,
        2..=3 => {
            (p as *mut u16).write_unaligned(w as u16);
            (p.add(n - 2) as *mut u16).write_unaligned(w as u16);
        }
        4..=7 => {
            (p as *mut u32).write_unaligned(w as u32);
            (p.add(n - 4) as *mut u32).write_unaligned(w as u32);
        }
        8..=15 => {
            (p as *mut u64).write_unaligned(w);
            (p.add(n - 8) as *mut u64).write_unaligned(w);
        }
        16..=1023 => {
            let v = _mm_set1_epi64x(w as i64);
            let mut i = 0;
            while i + 16 < n {
                put(p.add(i), v);
                i += 16;
            }
            put(p.add(n - 16), v);
        }
        _ => asm!("rep stosb", inout("rcx") n => _, inout("rdi") p => _, in("al") v as u8, options(nostack, preserves_flags)),
    }
    d
}
#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> c_int {
    let (a, b) = (a as *const u8, b as *const u8);
    let mut i = 0;
    while i + 16 <= n {
        let same = _mm_movemask_epi8(_mm_cmpeq_epi8(get(a.add(i)), get(b.add(i)))) as u32;
        if same != 0xffff {
            i += (!same).trailing_zeros() as usize;
            return c_int::from(*a.add(i)) - c_int::from(*b.add(i));
        }
        i += 16;
    }
    while i < n {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y {
            return c_int::from(x) - c_int::from(y);
        }
        i += 1;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const c_void, b: *const c_void, n: usize) -> c_int {
    memcmp(a, b, n)
}
/// Read by whole pieces of 16 that begin on 16: never over the edge of a page the word does not reach.
#[no_mangle]
pub unsafe extern "C" fn strlen(s: S) -> usize {
    let mut at = (s as usize & !15) as *const __m128i;
    let zero = _mm_setzero_si128();
    let mut found = (_mm_movemask_epi8(_mm_cmpeq_epi8(_mm_load_si128(at), zero)) as u32) >> (s as usize & 15) << (s as usize & 15);
    while found == 0 {
        at = at.add(1);
        found = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_load_si128(at), zero)) as u32;
    }
    at as usize + found.trailing_zeros() as usize - s as usize
}
