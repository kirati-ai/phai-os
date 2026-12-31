//! The call into the kernel (psABI AMD64, A.2.1; syscall(2)) and errno.
//!
//! # Safety
//! The kernel's calls: what goes in is what the call's page in man-pages section 2 asks for; the callers in this crate are its names.
use core::arch::asm;
pub use core::ffi::{c_char, c_int, c_long, c_uint, c_void};
pub use core::ptr::{null, null_mut};
pub type P = *mut c_void;
pub type S = *const c_char;

#[inline(always)]
pub unsafe fn raw(n: usize, a: [usize; 6]) -> isize {
    let r;
    asm!("syscall", inlateout("rax") n as isize => r, in("rdi") a[0], in("rsi") a[1], in("rdx") a[2], in("r10") a[3], in("r8") a[4], in("r9") a[5], lateout("rcx") _, lateout("r11") _, options(nostack));
    r
}

/// `k!(number, arguments...)`: the kernel's own answer, an error as `-errno`.
macro_rules! k {
    ($n:expr) => { $crate::sys::raw($n, [0; 6]) };
    ($n:expr, $a:expr) => { $crate::sys::raw($n, [$a as usize, 0, 0, 0, 0, 0]) };
    ($n:expr, $a:expr, $b:expr) => { $crate::sys::raw($n, [$a as usize, $b as usize, 0, 0, 0, 0]) };
    ($n:expr, $a:expr, $b:expr, $c:expr) => { $crate::sys::raw($n, [$a as usize, $b as usize, $c as usize, 0, 0, 0]) };
    ($n:expr, $a:expr, $b:expr, $c:expr, $d:expr) => { $crate::sys::raw($n, [$a as usize, $b as usize, $c as usize, $d as usize, 0, 0]) };
    ($n:expr, $a:expr, $b:expr, $c:expr, $d:expr, $e:expr) => { $crate::sys::raw($n, [$a as usize, $b as usize, $c as usize, $d as usize, $e as usize, 0]) };
    ($n:expr, $a:expr, $b:expr, $c:expr, $d:expr, $e:expr, $f:expr) => { $crate::sys::raw($n, [$a as usize, $b as usize, $c as usize, $d as usize, $e as usize, $f as usize]) };
}

pub const ENOENT: c_int = 2;
pub const ENOMEM: c_int = 12;
pub const EACCES: c_int = 13;
pub const ENOTDIR: c_int = 20;
pub const EINVAL: c_int = 22;
pub const ENOTTY: c_int = 25;
pub const ERANGE: c_int = 34;
pub const EAGAIN: c_int = 11;
pub const ENAMETOOLONG: c_int = 36;
pub const ELOOP: c_int = 40;
pub const PAGE: usize = 4096;

pub unsafe fn set_errno(n: c_int) {
    (*crate::thread::me()).errno = n;
}
/// The kernel's answer as C has it: -1, and errno.
pub unsafe fn c(r: isize) -> isize {
    if (-4095..0).contains(&r) {
        set_errno(-r as c_int);
        -1
    } else {
        r
    }
}
/// The end, with a word why, when the program's memory can no longer be trusted. No memory is asked for, no handler is waited for.
#[cold]
pub unsafe fn stop(why: &[u8]) -> ! {
    k!(1, 2, why.as_ptr(), why.len());
    crate::start::abort()
}

/// A lock of one word (futex(2)): 0 free, 1 held, 2 held and waited for.
pub struct Lock(pub core::sync::atomic::AtomicU32);
impl Lock {
    pub const fn new() -> Self {
        Lock(core::sync::atomic::AtomicU32::new(0))
    }
    #[inline]
    pub fn hold(&self) {
        use core::sync::atomic::Ordering::*;
        if self.0.compare_exchange(0, 1, Acquire, Relaxed).is_err() {
            self.wait();
        }
    }
    #[cold]
    fn wait(&self) {
        use core::sync::atomic::Ordering::*;
        // held only for a few steps: look a little before sleeping
        for _ in 0..100 {
            if self.0.load(Relaxed) == 0 && self.0.compare_exchange(0, 1, Acquire, Relaxed).is_ok() {
                return;
            }
            core::hint::spin_loop();
        }
        while self.0.swap(2, Acquire) != 0 {
            // SAFETY: waits on our own word.
            unsafe { k!(202, &self.0 as *const _, 128, 2, 0) };
        }
    }
    /// Until it is let go, or a little after; not taken.
    pub fn sleep(&self) {
        use core::sync::atomic::Ordering::*;
        if self.0.load(Relaxed) == 2 || self.0.compare_exchange(1, 2, Relaxed, Relaxed).is_ok() {
            // SAFETY: waits on our own word.
            unsafe { k!(202, &self.0 as *const _, 128, 2, 0) };
        }
    }
    #[inline]
    pub fn free(&self) {
        use core::sync::atomic::Ordering::*;
        if self.0.swap(0, Release) == 2 {
            // SAFETY: wakes one waiter of our own word.
            unsafe { k!(202, &self.0 as *const _, 129, 1) };
        }
    }
    /// In the child of a fork: whoever held it is not here.
    pub fn renew(&self) {
        self.0.store(0, core::sync::atomic::Ordering::Relaxed);
    }
}

#[no_mangle]
pub unsafe extern "C" fn __errno_location() -> *mut c_int {
    &mut (*crate::thread::me()).errno
}
#[no_mangle]
pub unsafe extern "C" fn syscall(n: c_long, a: usize, b: usize, c_: usize, d: usize, e: usize, f: usize) -> c_long {
    c(raw(n as usize, [a, b, c_, d, e, f])) as c_long
}
