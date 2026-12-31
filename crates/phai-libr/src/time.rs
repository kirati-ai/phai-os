//! Clocks (clock_gettime(2), clock_nanosleep(2)): read through the page of code the kernel lends every program (vdso(7)), without a call.
//!
//! # Safety
//! The names of POSIX: `t` is a `struct timespec`. `begin` is given the kernel's own AT_SYSINFO_EHDR, and trusts that image.
use crate::sys::*;
use core::sync::atomic::{AtomicUsize, Ordering::*};

static GET: AtomicUsize = AtomicUsize::new(0);

/// Finds `__vdso_clock_gettime` in the small shared library at `at` (gABI: "Dynamic Section", "Symbol Table", "Hash Table").
/// It is the kernel's own, so it is trusted to be whole; one written otherwise than expected is left alone, and the call is used.
pub unsafe fn begin(at: usize) {
    if at == 0 {
        return;
    }
    let u16_at = |p: usize| *(p as *const u16) as usize;
    let u32_at = |p: usize| *(p as *const u32) as usize;
    let u64_at = |p: usize| *(p as *const usize);
    let (heads, size, num) = (at + u64_at(at + 32), u16_at(at + 54), u16_at(at + 56));
    let (mut base, mut dynamic) = (None, 0);
    for i in 0..num {
        let h = &*((heads + i * size) as *const crate::start::Phdr);
        if h.kind == 1 && base.is_none() {
            base = Some((at + h.offset).wrapping_sub(h.vaddr));
        }
        if h.kind == 2 {
            dynamic = at + h.offset;
        }
    }
    let Some(base) = base else { return };
    if dynamic == 0 {
        return;
    }
    let (mut names, mut symbols, mut hash) = (0, 0, 0);
    let mut d = dynamic as *const usize;
    while *d != 0 {
        let v = base.wrapping_add(*d.add(1));
        match *d {
            5 => names = v,
            6 => symbols = v,
            4 => hash = v,
            _ => {}
        }
        d = d.add(2);
    }
    if names == 0 || symbols == 0 {
        return;
    }
    // The number of symbols is the hash table's second word. A vdso with only GNU's table: the names lie right after the symbols.
    let count = if hash != 0 { u32_at(hash + 4) } else if names > symbols { (names - symbols) / 24 } else { 0 };
    let want = c"__vdso_clock_gettime".to_bytes_with_nul();
    for i in 0..count {
        let s = symbols + i * 24;
        let kind = *((s + 4) as *const u8);
        if kind & 15 == 2 && u16_at(s + 6) != 0 && crate::mem::memcmp((names + u32_at(s)) as P, want.as_ptr() as P, want.len()) == 0 {
            GET.store(base.wrapping_add(u64_at(s + 8)), Relaxed);
            return;
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn clock_gettime(which: c_int, t: P) -> c_int {
    let f = GET.load(Relaxed);
    if f != 0 {
        // SAFETY: vdso(7): the same arguments and answer as the call.
        let r = core::mem::transmute::<usize, extern "C" fn(c_int, P) -> c_int>(f)(which, t);
        if r == 0 {
            return 0;
        }
    }
    c(k!(228, which, t)) as c_int
}
/// It answers the error itself, and errno stays (POSIX).
#[no_mangle]
pub unsafe extern "C" fn clock_nanosleep(which: c_int, fl: c_int, want: P, left: P) -> c_int {
    -(k!(230, which, fl, want, left) as c_int)
}
#[no_mangle]
pub unsafe extern "C" fn nanosleep(want: P, left: P) -> c_int {
    c(k!(35, want, left)) as c_int
}

// ---- the machine's own hours: localtime_r (POSIX.1-2024; tzfile(5), tzset(3))

/// `struct tm` of 64-bit Linux.
#[repr(C)]
pub struct Tm {
    sec: c_int,
    min: c_int,
    hour: c_int,
    mday: c_int,
    mon: c_int,
    year: c_int,
    wday: c_int,
    yday: c_int,
    isdst: c_int,
    gmtoff: c_long,
    zone: S,
}
/// What TZ said when the zone was read, the zone's file, and the names of a rule with their 0 (for `tm_zone`).
struct Kept {
    of: [u8; 256],
    n: usize,
    file: [u8; 65536],
    len: usize,
    names: [[u8; 32]; 2],
}
static ZONE: Lock = Lock::new();
static mut KEPT: Kept = Kept { of: [0; 256], n: usize::MAX, file: [0; 65536], len: 0, names: [[0; 32]; 2] };

unsafe fn read_zone(k: &mut Kept, folder: &[u8], name: &[u8]) {
    let mut path = [0u8; 320];
    k.len = 0;
    // not out of the folder of zones by "..", and with room for the 0
    if name.is_empty() || folder.len() + name.len() >= path.len() || name.windows(2).any(|w| matches!(w, b"..")) {
        return;
    }
    for (p, c) in path.iter_mut().zip(folder.iter().chain(name)) {
        *p = *c;
    }
    let f = k!(257, -100isize, path.as_ptr(), 0o2004000); // O_RDONLY, O_CLOEXEC, O_NONBLOCK: a pipe there does not hold us
    if f < 0 {
        return;
    }
    while let Some(room) = k.file.get_mut(k.len..).filter(|r| !r.is_empty()) {
        match k!(0, f, room.as_mut_ptr(), room.len()) {
            -4 => {}
            r if r > 0 => k.len += r as usize,
            _ => break,
        }
    }
    k!(3, f);
}

#[no_mangle]
pub unsafe extern "C" fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm {
    let t = *t;
    ZONE.hold();
    let k = &mut *(&raw mut KEPT);
    let tz = crate::words::getenv(c"TZ".as_ptr() as _);
    let tz: Option<&[u8]> = if tz.is_null() { None } else { Some(core::slice::from_raw_parts(tz, crate::mem::strlen(tz as S))) };
    // read again only when TZ says something else (tzset(3))
    let now = tz.map_or(usize::MAX - 1, |v| v.len().min(256));
    if k.n != now || tz.is_some_and(|v| v.iter().zip(&k.of).any(|(a, b)| a != b)) {
        k.n = now;
        for (p, c) in k.of.iter_mut().zip(tz.unwrap_or(&[])) {
            *p = *c;
        }
        match tz {
            None => read_zone(k, b"/etc/", b"localtime"),
            Some([b':', v @ ..] | v) => match v {
                [b'/', ..] => read_zone(k, b"", v),
                _ => read_zone(k, b"/usr/share/zoneinfo/", v),
            },
        }
    }
    let utc = crate::zone::Zone { offset: 0, daylight: false, name: b"UTC", ended: false };
    let z = tz.and_then(|v| crate::zone::rule(v, t)).or_else(|| crate::zone::at(k.file.get(..k.len)?, t)).unwrap_or(utc);
    let mut name = z.name.as_ptr();
    if !z.ended {
        let slot = if z.daylight { &mut k.names[1] } else { &mut k.names[0] };
        for (p, c) in slot.iter_mut().zip(z.name.iter().take(31).chain(&[0])) {
            *p = *c;
        }
        name = slot.as_ptr();
    }
    let (offset, daylight) = (z.offset as i64, z.daylight);
    ZONE.free();
    let date = t.checked_add(offset).and_then(|l| {
        let d = l.div_euclid(86400);
        crate::zone::civil(d).filter(|(y, ..)| c_int::try_from(y - 1900).is_ok()).map(|c| (l.rem_euclid(86400) as c_int, d, c))
    });
    let Some((s, d, (y, m, day))) = date else {
        set_errno(75); // EOVERFLOW
        return null_mut();
    };
    out.write(Tm {
        sec: s % 60,
        min: s / 60 % 60,
        hour: s / 3600,
        mday: day as c_int,
        mon: m as c_int - 1,
        year: (y - 1900) as c_int,
        wday: (d + 4).rem_euclid(7) as c_int,
        yday: (d - crate::zone::days(y, 1, 1)) as c_int,
        isdst: daylight as c_int,
        gmtoff: offset,
        zone: name as S,
    });
    out
}
