//! Signals (sigaction(2), signal(2); the kernel's own shape of `struct sigaction` is rt_sigaction(2)'s).
//!
//! # Safety
//! The names of POSIX: a set is 128 bytes, a `struct sigaction` is as musl lays it out (Rust's libc crate for this target).
use crate::sys::*;
use core::arch::naked_asm;

/// Where a handler returns to: rt_sigreturn(2).
#[unsafe(naked)]
pub extern "C" fn back() {
    naked_asm!("mov eax, 15", "syscall", "ud2")
}
/// `struct sigaction` as C on x86-64 Linux has it here: a set of 1,024 signals, of which the kernel knows 64.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Act {
    handler: usize,
    mask: [u64; 16],
    flags: c_int,
    restorer: usize,
}
const RESTORER: u64 = 0x0400_0000;

#[no_mangle]
pub unsafe extern "C" fn sigaction(s: c_int, new: *const Act, old: *mut Act) -> c_int {
    if !(1..65).contains(&s) || s == crate::thread::OURS {
        set_errno(EINVAL);
        return -1;
    }
    let (mut a, mut b) = ([0u64; 4], [0u64; 4]);
    if !new.is_null() {
        let n = &*new;
        a = [n.handler as u64, n.flags as u32 as u64 | RESTORER, back as *const () as usize as u64, n.mask[0]];
    }
    let r = c(k!(13, s, if new.is_null() { null() } else { a.as_ptr() }, b.as_mut_ptr(), 8));
    if r == 0 && !old.is_null() {
        let mut mask = [0; 16];
        mask[0] = b[3];
        old.write(Act { handler: b[0] as usize, mask, flags: (b[1] & !RESTORER) as c_int, restorer: 0 });
    }
    r as c_int
}
/// BSD's meaning, as on every Linux C library: it stays, and slow calls go on.
#[no_mangle]
pub unsafe extern "C" fn signal(s: c_int, h: usize) -> usize {
    let new = Act { handler: h, mask: [0; 16], flags: 0x1000_0000, restorer: 0 };
    let mut old = Act { handler: 0, ..new };
    if sigaction(s, &new, &mut old) < 0 { usize::MAX } else { old.handler }
}
#[no_mangle]
pub unsafe extern "C" fn sigemptyset(s: *mut [u64; 16]) -> c_int {
    *s = [0; 16];
    0
}
#[no_mangle]
pub unsafe extern "C" fn sigfillset(s: *mut [u64; 16]) -> c_int {
    *s = [!0; 16];
    0
}
unsafe fn bit(n: c_int) -> Option<u64> {
    if (1..65).contains(&n) {
        return Some(1 << (n - 1));
    }
    set_errno(EINVAL);
    None
}
#[no_mangle]
pub unsafe extern "C" fn sigaddset(s: *mut [u64; 16], n: c_int) -> c_int {
    let Some(b) = bit(n) else { return -1 };
    (*s)[0] |= b;
    0
}
#[no_mangle]
pub unsafe extern "C" fn sigdelset(s: *mut [u64; 16], n: c_int) -> c_int {
    let Some(b) = bit(n) else { return -1 };
    (*s)[0] &= !b;
    0
}
#[no_mangle]
pub unsafe extern "C" fn sigismember(s: *const [u64; 16], n: c_int) -> c_int {
    let Some(b) = bit(n) else { return -1 };
    c_int::from((*s)[0] & b != 0)
}
#[no_mangle]
pub unsafe extern "C" fn pthread_sigmask(how: c_int, new: *const u64, old: *mut [u64; 16]) -> c_int {
    let mut was = 0u64;
    // the signal the libc keeps is never held back
    let set = if new.is_null() { 0 } else { *new & !(1 << (crate::thread::OURS - 1)) };
    let r = k!(14, how, if new.is_null() { null() } else { &set as *const u64 }, &mut was as *mut u64, 8);
    if r == 0 && !old.is_null() {
        *old = [0; 16];
        (*old)[0] = was;
    }
    -r as c_int
}
#[no_mangle]
pub unsafe extern "C" fn sigprocmask(how: c_int, new: *const u64, old: *mut [u64; 16]) -> c_int {
    let r = pthread_sigmask(how, new, old);
    if r != 0 {
        set_errno(r);
        return -1;
    }
    0
}

/// Asked again when a handler ran meanwhile, as programs on musl have always had it.
#[no_mangle]
pub unsafe extern "C" fn sigtimedwait(set: P, info: P, t: P) -> c_int {
    loop {
        let r = k!(128, set, info, t, 8);
        if r != -4 {
            return c(r) as c_int;
        }
    }
}

/// raise(3): to this thread alone.
#[no_mangle]
pub unsafe extern "C" fn raise(s: c_int) -> c_int {
    c(k!(234, k!(39), k!(186), s)) as c_int
}
