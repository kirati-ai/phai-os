//! Another program begun (POSIX.1-2024 posix_spawnp; execvp(3); clone(2) with CLONE_VM and CLONE_VFORK: the child borrows this
//! process's memory until it is the other program, so a large program starts another as fast as a small one).
//!
//! # Safety
//! The names of POSIX: a string has a zero at its end, a list of strings a null; `Steps` and `Attr` were begun by their `_init` and lie in
//! room at least as large as musl's (80 and 336 bytes). `child` and all it calls run in memory borrowed from the parent, which sleeps.
use crate::sys::*;

/// execvp(3): a name without a slash is looked for in PATH. EACCES is told only when nothing better was found.
unsafe fn exec(f: *const u8, v: *const S, env: *const *mut c_char) -> c_int {
    let n = crate::mem::strlen(f as S);
    if n == 0 {
        return ENOENT;
    }
    if (0..n).any(|i| *f.add(i) == b'/') {
        return -k!(59, f, v, env) as c_int;
    }
    if n > 255 {
        return ENAMETOOLONG;
    }
    let mut p = crate::words::getenv(c"PATH".as_ptr() as *const u8) as *const u8;
    if p.is_null() {
        p = c"/usr/local/bin:/bin:/usr/bin".as_ptr() as *const u8;
    }
    let mut b = [0u8; 4096 + 256];
    let mut refused = false;
    loop {
        let mut l = 0;
        while *p.add(l) != 0 && *p.add(l) != b':' {
            l += 1;
        }
        if l < 4096 {
            let to = b.as_mut_ptr();
            crate::mem::memcpy(to as P, p as P, l);
            // an empty place in PATH is the folder one stands in
            let mut at = l;
            if l > 0 {
                *to.add(l) = b'/';
                at += 1;
            }
            crate::mem::memcpy(to.add(at) as P, f as P, n + 1);
            let r = -k!(59, to, v, env) as c_int;
            match r {
                ENOENT | ENOTDIR => {}
                EACCES => refused = true,
                r => return r,
            }
        }
        if *p.add(l) == 0 {
            return if refused { EACCES } else { ENOENT };
        }
        p = p.add(l + 1);
    }
}
#[no_mangle]
pub unsafe extern "C" fn execvp(f: *const u8, v: *const S) -> c_int {
    set_errno(exec(f, v, crate::start::environ));
    -1
}
#[no_mangle]
pub unsafe extern "C" fn execv(f: S, v: *const S) -> c_int {
    c(k!(59, f, v, crate::start::environ)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn execve(f: S, v: *const S, env: *const *mut c_char) -> c_int {
    c(k!(59, f, v, env)) as c_int
}

/// One thing to do in the child before the program begins; the path of a chdir lies right after it. `posix_spawn_file_actions_t` has room for 80 bytes; we use two words.
struct Step {
    next: *mut Step,
    what: u8, // 0 dup2, 1 close, 2 chdir, 3 fchdir
    a: c_int,
    b: c_int,
}
#[repr(C)]
pub struct Steps {
    first: *mut Step,
    last: *mut Step,
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawn_file_actions_init(s: *mut Steps) -> c_int {
    s.write(Steps { first: null_mut(), last: null_mut() });
    0
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawn_file_actions_destroy(s: *mut Steps) -> c_int {
    let mut at = (*s).first;
    while !at.is_null() {
        let next = (*at).next;
        crate::heap::free(at as P);
        at = next;
    }
    posix_spawn_file_actions_init(s)
}
unsafe fn step(s: *mut Steps, what: u8, a: c_int, b: c_int, path: *const u8) -> c_int {
    let len = if path.is_null() { 0 } else { crate::mem::strlen(path as S) + 1 };
    let new = crate::heap::malloc(core::mem::size_of::<Step>() + len) as *mut Step;
    if new.is_null() {
        return ENOMEM;
    }
    new.write(Step { next: null_mut(), what, a, b });
    crate::mem::memcpy(new.add(1) as P, path as P, len);
    if (*s).last.is_null() {
        (*s).first = new;
    } else {
        (*(*s).last).next = new;
    }
    (*s).last = new;
    0
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawn_file_actions_adddup2(s: *mut Steps, a: c_int, b: c_int) -> c_int {
    if a < 0 || b < 0 {
        return 9; // EBADF
    }
    step(s, 0, a, b, null())
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawn_file_actions_addclose(s: *mut Steps, a: c_int) -> c_int {
    if a < 0 {
        return 9;
    }
    step(s, 1, a, 0, null())
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawn_file_actions_addchdir_np(s: *mut Steps, p: *const u8) -> c_int {
    step(s, 2, 0, 0, p)
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawn_file_actions_addfchdir_np(s: *mut Steps, f: c_int) -> c_int {
    step(s, 3, f, 0, null())
}

/// `posix_spawnattr_t` has room for 336 bytes.
#[repr(C)]
pub struct Attr {
    flags: i16,
    group: c_int,
    default: [u64; 16],
    mask: [u64; 16],
}
const RESETIDS: i16 = 1;
const SETPGROUP: i16 = 2;
const SETSIGDEF: i16 = 4;
const SETSIGMASK: i16 = 8;
const SETSID: i16 = 128;
#[no_mangle]
pub unsafe extern "C" fn posix_spawnattr_init(a: *mut Attr) -> c_int {
    a.write(Attr { flags: 0, group: 0, default: [0; 16], mask: [0; 16] });
    0
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawnattr_destroy(_: *mut Attr) -> c_int {
    0
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawnattr_setflags(a: *mut Attr, f: i16) -> c_int {
    // scheduling is not taken: refused, not passed over
    if f & !(RESETIDS | SETPGROUP | SETSIGDEF | SETSIGMASK | SETSID) != 0 {
        return EINVAL;
    }
    (*a).flags = f;
    0
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawnattr_setpgroup(a: *mut Attr, g: c_int) -> c_int {
    (*a).group = g;
    0
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawnattr_setsigdefault(a: *mut Attr, s: *const [u64; 16]) -> c_int {
    (*a).default = *s;
    0
}
#[no_mangle]
pub unsafe extern "C" fn posix_spawnattr_setsigmask(a: *mut Attr, s: *const [u64; 16]) -> c_int {
    (*a).mask = *s;
    0
}

struct Work {
    file: *const u8,
    steps: *const Steps,
    attr: *const Attr,
    v: *const S,
    env: *const *mut c_char,
    mask: u64,
    wrong: c_int,
}

/// In the child, on its own stack but in this process's memory: nothing is written but `work.wrong`, and no memory is asked for.
unsafe extern "C" fn child(work: *mut Work) -> ! {
    let w = &mut *work;
    (*work).wrong = prepare(w);
    k!(231, 127);
    loop {
        k!(60, 127);
    }
}
unsafe fn prepare(w: &Work) -> c_int {
    macro_rules! go {
        ($r:expr) => {{
            let r = $r;
            if r < 0 {
                return -r as c_int;
            }
        }};
    }
    let none = Attr { flags: 0, group: 0, default: [0; 16], mask: [w.mask; 16] };
    let a = if w.attr.is_null() { &none } else { &*w.attr };
    // A handler of ours must never run in borrowed memory: every signal that has one goes back to what it was at the start.
    for s in 1..65 {
        let mut had = [0u64; 4];
        if k!(13, s, 0, had.as_mut_ptr(), 8) < 0 {
            continue;
        }
        let wanted = a.flags & SETSIGDEF != 0 && a.default[0] >> (s - 1) & 1 == 1;
        if had[0] > 1 || (wanted && had[0] == 1) {
            let new = [0u64; 4];
            k!(13, s, new.as_ptr(), 0, 8);
        }
    }
    if a.flags & SETSID != 0 {
        go!(k!(112));
    }
    if a.flags & SETPGROUP != 0 {
        go!(k!(109, 0, a.group));
    }
    if a.flags & RESETIDS != 0 {
        go!(k!(106, k!(104)));
        go!(k!(105, k!(102)));
    }
    if !w.steps.is_null() {
        let mut at = (*w.steps).first;
        while !at.is_null() {
            let s = &*at;
            match s.what {
                0 if s.a == s.b => {
                    // POSIX.1-2024: the same number means "leave it open in the new program"
                    let fl = k!(72, s.a, 1);
                    go!(fl);
                    go!(k!(72, s.a, 2, fl & !1));
                }
                0 => go!(k!(33, s.a, s.b)),
                1 => {
                    k!(3, s.a);
                }
                2 => go!(k!(80, at.add(1))),
                _ => go!(k!(81, s.a)),
            }
            at = s.next;
        }
    }
    let mask = if a.flags & SETSIGMASK != 0 { a.mask[0] } else { w.mask };
    k!(14, 2, &mask as *const u64, 0, 8);
    exec(w.file, w.v, w.env)
}

#[unsafe(naked)]
unsafe extern "C" fn borrow(flags: usize, stack: usize, work: *mut Work) -> isize {
    // clone(flags, stack, 0, 0, 0); the child begins on the other stack with `work` as its argument
    core::arch::naked_asm!(
        "mov r9, rdx",
        "xor edx, edx",
        "xor r10d, r10d",
        "xor r8d, r8d",
        "mov eax, 56",
        "syscall",
        "test eax, eax",
        "jnz 2f",
        "xor ebp, ebp",
        "mov rdi, r9",
        "call {}",
        "ud2",
        "2:",
        "ret",
        sym child,
    )
}

#[no_mangle]
pub unsafe extern "C" fn posix_spawnp(pid: *mut c_int, file: *const u8, steps: *const Steps, attr: *const Attr, v: *const S, env: *const *mut c_char) -> c_int {
    const STACK: usize = 64 * 1024;
    let map = k!(9, 0, STACK + PAGE, 3, 0x2_0022, -1isize, 0);
    if map < 0 {
        return ENOMEM;
    }
    k!(10, map, PAGE, 0);
    // Signals wait until the child is a program of its own, and no thread changes who the process is meanwhile.
    let mask = crate::thread::into_list();
    let mut w = Work { file, steps, attr, v, env, mask, wrong: 0 };
    let work = &raw mut w;
    let r = borrow(0x4111, map as usize + STACK + PAGE, work); // CLONE_VM, CLONE_VFORK, SIGCHLD
    // the child has written it, through memory the compiler does not see
    let wrong = work.read_volatile().wrong;
    k!(11, map, STACK + PAGE);
    let r = if r < 0 {
        -r as c_int
    } else if wrong != 0 {
        k!(61, r, 0, 0, 0);
        wrong
    } else {
        if !pid.is_null() {
            *pid = r as c_int;
        }
        0
    };
    crate::thread::out_of_list(mask);
    r
}
