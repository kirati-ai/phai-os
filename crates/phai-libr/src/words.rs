//! Words: a buffer written without asking for memory, the words of errors (errno(3), POSIX.1-2024 XSH 2.3), the environment (environ(7)),
//! sysconf(3).
//!
//! # Safety
//! The names of POSIX: a string has a zero at its end; the environment is changed by one thread at a time (POSIX says so of `setenv`, and
//! Rust's std holds a lock).
use crate::sys::*;

/// Writes into a buffer of the caller's, and remembers when it did not fit.
pub struct Put {
    at: *mut u8,
    room: usize,
    n: usize,
}
impl Put {
    /// # Safety: `room` bytes at `at` are the caller's to write.
    pub unsafe fn new(at: *mut u8, room: usize) -> Self {
        Put { at, room, n: 0 }
    }
    pub unsafe fn put(&mut self, b: &[u8]) {
        for &x in b {
            if self.n < self.room {
                *self.at.add(self.n) = x;
            }
            self.n += 1;
        }
    }
    pub unsafe fn number(&mut self, mut v: usize) {
        // the figures from the last to the first, at the end of the room for the longest
        let mut b = [0u8; 20];
        let mut first = 20;
        for (i, x) in b.iter_mut().enumerate().rev() {
            *x = b'0' + (v % 10) as u8;
            first = i;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.put(b.get(first..).unwrap_or(&[]));
    }
    /// The zero at the end; whether all of it fitted.
    pub unsafe fn end(&mut self) -> bool {
        self.put(&[0]);
        if self.n > self.room && self.room > 0 {
            *self.at.add(self.room - 1) = 0;
        }
        self.n <= self.room
    }
}

/// The words of errors 0 to 131, one after another: one string, so there is no table of pointers to be mended at the start.
/// They are the ones programs on Alpine have always printed (musl's, MIT: see NOTICE), because scripts read them.
static ERRORS: &[u8] = b"No error information|Operation not permitted|No such file or directory|No such process|Interrupted system call|I/O error|No such device or address|\
Argument list too long|Exec format error|Bad file descriptor|No child process|Resource temporarily unavailable|Out of memory|Permission denied|\
Bad address|Block device required|Resource busy|File exists|Cross-device link|No such device|Not a directory|Is a directory|Invalid argument|\
Too many open files in system|No file descriptors available|Not a tty|Text file busy|File too large|No space left on device|Invalid seek|\
Read-only file system|Too many links|\
Broken pipe|Domain error|Result not representable|Resource deadlock would occur|Filename too long|No locks available|\
Function not implemented|Directory not empty|Symbolic link loop||No message of desired type|Identifier removed|||||||||||||||||Device not a stream|\
No data available|Device timeout|Out of streams resources||||Link has been severed||||Protocol error|Multihop attempted||Bad message|\
Value too large for data type||File descriptor in bad state|||||||Illegal byte sequence||||Not a socket|Destination address required|\
Message too large|Protocol wrong type for socket|Protocol not available|Protocol not supported|Socket type not supported|Not supported|\
Protocol family not supported|Address family not supported by protocol|Address in use|Address not available|Network is down|Network unreachable|\
Connection reset by network|Connection aborted|Connection reset by peer|No buffer space available|Socket is connected|Socket not connected|\
Cannot send after socket shutdown||Operation timed out|Connection refused|Host is down|Host is unreachable|Operation already in progress|\
Operation in progress|Stale file handle|||||Remote I/O error|Quota exceeded|No medium found|Wrong medium type|Operation canceled|Required key not available|\
Key has expired|Key has been revoked|Key was rejected by service|Previous owner died|State not recoverable";

fn error(n: c_int) -> &'static [u8] {
    let word = usize::try_from(n).ok().and_then(|n| ERRORS.split(|b| *b == b'|').nth(n));
    word.filter(|w| !w.is_empty()).unwrap_or(b"No error information")
}
#[no_mangle]
pub unsafe extern "C" fn __xpg_strerror_r(n: c_int, b: *mut u8, l: usize) -> c_int {
    if l == 0 {
        return ERANGE;
    }
    let mut w = Put::new(b, l);
    w.put(error(n));
    if w.end() { 0 } else { ERANGE }
}
/// The same under its other name.
#[no_mangle]
pub unsafe extern "C" fn strerror_r(n: c_int, b: *mut u8, l: usize) -> c_int {
    __xpg_strerror_r(n, b, l)
}

// ---- the environment
unsafe fn find(name: *const u8) -> Option<(*mut *mut c_char, *mut u8)> {
    let n = crate::mem::strlen(name as S);
    let mut at = crate::start::environ;
    if at.is_null() || n == 0 {
        return None;
    }
    while !(*at).is_null() {
        let v = *at as *mut u8;
        let mut i = 0;
        while i < n && *v.add(i) == *name.add(i) {
            i += 1;
        }
        if i == n && *v.add(n) == b'=' {
            return Some((at, v.add(n + 1)));
        }
        at = at.add(1);
    }
    None
}
#[no_mangle]
pub unsafe extern "C" fn getenv(name: *const u8) -> *mut u8 {
    find(name).map_or(null_mut(), |(_, v)| v)
}
/// The list `setenv` made last, to grow it; one the program put in its place itself is copied from, never freed.
static mut LIST: *mut *mut c_char = null_mut();
#[no_mangle]
pub unsafe extern "C" fn setenv(name: *const u8, value: *const u8, over: c_int) -> c_int {
    let n = if name.is_null() { 0 } else { crate::mem::strlen(name as S) };
    if n == 0 || (0..n).any(|i| *name.add(i) == b'=') {
        set_errno(EINVAL);
        return -1;
    }
    let was = find(name);
    if was.is_some() && over == 0 {
        return 0;
    }
    let l = crate::mem::strlen(value as S);
    let word = crate::heap::malloc(n + l + 2) as *mut u8;
    if word.is_null() {
        return -1;
    }
    crate::mem::memcpy(word as P, name as P, n);
    *word.add(n) = b'=';
    crate::mem::memcpy(word.add(n + 1) as P, value as P, l + 1);
    // the old word is not freed: getenv may have given it to somebody
    if let Some((at, _)) = was {
        *at = word as *mut c_char;
        return 0;
    }
    let mut count = 0;
    while !crate::start::environ.is_null() && !(*crate::start::environ.add(count)).is_null() {
        count += 1;
    }
    let ours = if LIST == crate::start::environ { LIST } else { null_mut() };
    let list = crate::heap::realloc(ours as P, (count + 2) * 8) as *mut *mut c_char;
    if list.is_null() {
        crate::heap::free(word as P);
        return -1;
    }
    if ours.is_null() && count > 0 {
        crate::mem::memcpy(list as P, crate::start::environ as P, count * 8);
    }
    *list.add(count) = word as *mut c_char;
    *list.add(count + 1) = null_mut();
    LIST = list;
    crate::start::environ = list;
    0
}
#[no_mangle]
pub unsafe extern "C" fn unsetenv(name: *const u8) -> c_int {
    let n = if name.is_null() { 0 } else { crate::mem::strlen(name as S) };
    if n == 0 || (0..n).any(|i| *name.add(i) == b'=') {
        set_errno(EINVAL);
        return -1;
    }
    while let Some((mut at, _)) = find(name) {
        while !(*at).is_null() {
            *at = *at.add(1);
            at = at.add(1);
        }
    }
    0
}

/// sysconf(3): what is asked by Rust's std and by our programs; -1 with errno as it was is "no limit, or not known".
#[no_mangle]
pub unsafe extern "C" fn sysconf(name: c_int) -> c_long {
    let limit = |which: usize| {
        let mut v = [0usize; 2];
        k!(97, which, v.as_mut_ptr());
        v[0] as c_long // no limit is all ones: -1
    };
    match name {
        0 => 131_072,              // _SC_ARG_MAX, what execve(2) promises
        1 => limit(6),             // _SC_CHILD_MAX
        2 => 100,                  // _SC_CLK_TCK
        3 => 32,                   // _SC_NGROUPS_MAX
        4 => limit(7),             // _SC_OPEN_MAX
        30 => PAGE as c_long,      // _SC_PAGESIZE
        60 => 1024,                // _SC_IOV_MAX
        75 => 2048,                // _SC_THREAD_STACK_MIN
        83 | 84 => {
            let mut set = [0u64; 128];
            let r = k!(204, 0, core::mem::size_of_val(&set), set.as_mut_ptr());
            if r <= 0 { 1 } else { set.iter().map(|x| c_long::from(x.count_ones())).sum() }
        }
        85 | 86 => {
            // struct sysinfo: uptime, 3 loads, total, free, shared, buffers, total swap, free swap, procs (u16) and pad, total and free high, unit (u32)
            let mut i = [0u64; 14];
            k!(99, i.as_mut_ptr());
            let unit = (i[13] as u32).max(1) as u64;
            (if name == 85 { i[4] } else { i[5] + i[7] } * unit / PAGE as u64) as c_long
        }
        69 | 70 => 1024, // _SC_GETGR_R_SIZE_MAX, _SC_GETPW_R_SIZE_MAX
        180 => 255,      // _SC_HOST_NAME_MAX
        _ => {
            set_errno(EINVAL);
            -1
        }
    }
}
