//! Folders read one name at a time (getdents64(2), readdir(3)), and a path without its links (POSIX realpath).
//!
//! # Safety
//! The names of POSIX: a `*const u8` is a string with a zero at its end, a buffer is as long as is said beside it, a `Dir` is one that
//! `opendir` gave and `closedir` has not taken.
use crate::calls::{close, open};
use crate::sys::*;

const ROOM: usize = 32 * 1024;
#[repr(C)]
pub struct Dir {
    f: c_int,
    at: usize,
    n: usize,
    b: [u64; ROOM / 8],
}
#[no_mangle]
pub unsafe extern "C" fn opendir(p: S) -> *mut Dir {
    let f = open(p, 0x9_0000, 0); // O_DIRECTORY, O_CLOEXEC
    if f < 0 {
        return null_mut();
    }
    let d = fdopendir(f);
    if d.is_null() {
        close(f);
        set_errno(ENOMEM);
    }
    d
}
#[no_mangle]
pub unsafe extern "C" fn fdopendir(f: c_int) -> *mut Dir {
    let d = crate::heap::malloc(core::mem::size_of::<Dir>()) as *mut Dir;
    if !d.is_null() {
        ((*d).f, (*d).at, (*d).n) = (f, 0, 0);
    }
    d
}
/// `struct dirent` is the kernel's `linux_dirent64`: number, offset, length of the record at 16, kind at 18, the name at 19.
#[no_mangle]
pub unsafe extern "C" fn readdir(d: *mut Dir) -> P {
    if (*d).at >= (*d).n {
        let r = k!(217, (*d).f, &raw mut (*d).b, ROOM);
        if r <= 0 {
            // a folder taken away while it is read has simply no more names
            if r < 0 && r != -(ENOENT as isize) {
                set_errno(-r as c_int);
            }
            return null_mut();
        }
        ((*d).n, (*d).at) = (r as usize, 0);
    }
    let e = ((&raw const (*d).b) as usize + (*d).at) as *const u16;
    (*d).at += (*e.add(8)).max(1) as usize;
    e as P
}
#[no_mangle]
pub unsafe extern "C" fn rewinddir(d: *mut Dir) {
    k!(8, (*d).f, 0, 0);
    ((*d).at, (*d).n) = (0, 0);
}
#[no_mangle]
pub unsafe extern "C" fn closedir(d: *mut Dir) -> c_int {
    let r = close((*d).f);
    crate::heap::free(d as P);
    r
}
#[no_mangle]
pub unsafe extern "C" fn dirfd(d: *mut Dir) -> c_int {
    (*d).f
}

const PATH: usize = 4096;
/// realpath(3): name by name, each link put in the place of its name, at most 40 of them (path_resolution(7)).
#[no_mangle]
pub unsafe extern "C" fn realpath(p: *const u8, out: *mut u8) -> *mut u8 {
    if p.is_null() {
        set_errno(EINVAL);
        return null_mut();
    }
    let n = crate::mem::strlen(p as S);
    if n == 0 || n >= PATH {
        set_errno(if n == 0 { ENOENT } else { ENAMETOOLONG });
        return null_mut();
    }
    // What is still to be walked stands at the end of `todo`; what was walked, without links, in `done`.
    let mut todo = [0u8; PATH];
    let mut done = [0u8; PATH];
    let mut at = PATH - 1 - n;
    crate::mem::memcpy(todo.as_mut_ptr().add(at) as P, p as P, n);
    let mut len = 0;
    if *p != b'/' {
        let r = c(k!(79, done.as_mut_ptr(), PATH));
        if r < 0 {
            return null_mut();
        }
        len = r as usize - 1;
        if done.first() != Some(&b'/') {
            set_errno(ENOENT); // the folder one stands in lies outside the root
            return null_mut();
        }
        if len == 1 {
            len = 0;
        }
    }
    let mut links = 0;
    let fail = |e: c_int| {
        set_errno(e);
        null_mut()
    };
    loop {
        while todo.get(at) == Some(&b'/') {
            at += 1;
        }
        let rest = todo.get(at..PATH - 1).unwrap_or(&[]);
        let name = rest.split(|b| *b == b'/').next().unwrap_or(&[]);
        if name.is_empty() {
            break;
        }
        let folder = name.len() < rest.len(); // something, be it only a slash, follows
        let n = name.len();
        if name == b"." || name == b".." {
            if n == 2 {
                while len > 0 && done.get(len - 1) != Some(&b'/') {
                    len -= 1;
                }
                len = len.saturating_sub(1);
            }
            at += n;
            continue;
        }
        if len + n + 2 > PATH {
            return fail(ENAMETOOLONG);
        }
        let d = done.as_mut_ptr();
        *d.add(len) = b'/';
        crate::mem::memcpy(d.add(len + 1) as P, name.as_ptr() as P, n);
        *d.add(len + 1 + n) = 0;
        at += n;
        let mut link = [0u8; PATH];
        let r = k!(89, d, link.as_mut_ptr(), PATH);
        if r == -(EINVAL as isize) {
            // no link. It is there; whether it is a folder is asked when something follows it.
            if folder {
                let r = k!(21, slash(d, len + 1 + n), 0);
                *d.add(len + 1 + n) = 0;
                if r < 0 && r != -(EACCES as isize) {
                    return fail(-r as c_int);
                }
            }
            len += 1 + n;
            continue;
        }
        if r < 0 {
            return fail(-r as c_int);
        }
        links += 1;
        let r = r as usize;
        if links > 40 {
            return fail(ELOOP);
        }
        if r == 0 {
            return fail(ENOENT);
        }
        if r + 1 > at || r >= PATH {
            return fail(ENAMETOOLONG);
        }
        // the link's words before what is left; the slash that follows is still there
        at -= r;
        crate::mem::memcpy(todo.as_mut_ptr().add(at) as P, link.as_ptr() as P, r);
        if link.first() == Some(&b'/') {
            len = 0;
        }
    }
    if len == 0 {
        len = 1;
        *done.as_mut_ptr() = b'/';
    }
    *done.as_mut_ptr().add(len) = 0;
    let to = if out.is_null() { crate::heap::malloc(len + 1) as *mut u8 } else { out };
    if !to.is_null() {
        crate::mem::memcpy(to as P, done.as_ptr() as P, len + 1);
    }
    to
}
/// The path with a slash at its end: the kernel then answers ENOTDIR where it is no folder.
unsafe fn slash(d: *mut u8, n: usize) -> *mut u8 {
    if n + 2 <= PATH {
        *d.add(n) = b'/';
        *d.add(n + 1) = 0;
    }
    d
}
#[no_mangle]
pub unsafe extern "C" fn getcwd(b: *mut u8, n: usize) -> *mut u8 {
    let mut own = [0u8; PATH];
    let (to, room) = if b.is_null() { (own.as_mut_ptr(), PATH) } else { (b, n) };
    if !b.is_null() && n == 0 {
        set_errno(EINVAL);
        return null_mut();
    }
    let r = c(k!(79, to, room));
    if r < 0 {
        return null_mut();
    }
    if *to != b'/' {
        set_errno(ENOENT);
        return null_mut();
    }
    if !b.is_null() {
        return b;
    }
    let p = crate::heap::malloc(r as usize) as *mut u8;
    if !p.is_null() {
        crate::mem::memcpy(p as P, own.as_ptr() as P, r as usize);
    }
    p
}
