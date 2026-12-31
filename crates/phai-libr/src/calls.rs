//! Names that are one call of the kernel's (man-pages, section 2), or a small step beside one.
//!
//! # Safety
//! The names of POSIX and of man-pages section 2: a pointer is to what that page says, as long as it says, and the kernel looks at every one
//! of them itself (EFAULT), so a wrong one spoils no memory of this library's.
use crate::sys::*;

macro_rules! calls {
    ($($n:ident $nr:literal ($($a:ident: $t:ty),*) -> $r:ty;)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $n($($a: $t),*) -> $r { c(k!($nr $(, $a)*)) as $r }
    )* }
}
calls! {
    read 0(f: c_int, b: P, n: usize) -> isize; write 1(f: c_int, b: P, n: usize) -> isize; open 2(p: S, fl: c_int, m: c_uint) -> c_int;
    close 3(f: c_int) -> c_int; stat 4(p: S, b: P) -> c_int; fstat 5(f: c_int, b: P) -> c_int; lstat 6(p: S, b: P) -> c_int;
    poll 7(p: P, n: usize, t: c_int) -> c_int; lseek 8(f: c_int, o: i64, w: c_int) -> i64;
    mprotect 10(a: P, n: usize, p: c_int) -> c_int; munmap 11(a: P, n: usize) -> c_int; ioctl 16(f: c_int, r: c_uint, a: usize) -> c_int;
    readv 19(f: c_int, v: P, n: c_int) -> isize; writev 20(f: c_int, v: P, n: c_int) -> isize; sched_yield 24() -> c_int;
    madvise 28(a: P, n: usize, w: c_int) -> c_int; dup 32(f: c_int) -> c_int; dup2 33(f: c_int, t: c_int) -> c_int; pause 34() -> c_int;
    sendfile 40(o: c_int, i: c_int, at: P, n: usize) -> isize;
    socket 41(a: c_int, b: c_int, d: c_int) -> c_int; connect 42(f: c_int, a: P, n: c_uint) -> c_int;
    sendmsg 46(f: c_int, m: P, fl: c_int) -> isize; recvmsg 47(f: c_int, m: P, fl: c_int) -> isize; shutdown 48(f: c_int, h: c_int) -> c_int;
    bind 49(f: c_int, a: P, n: c_uint) -> c_int; listen 50(f: c_int, n: c_int) -> c_int; getsockname 51(f: c_int, a: P, n: P) -> c_int;
    getpeername 52(f: c_int, a: P, n: P) -> c_int; socketpair 53(a: c_int, b: c_int, d: c_int, v: P) -> c_int;
    setsockopt 54(f: c_int, l: c_int, o: c_int, v: P, n: c_uint) -> c_int; getsockopt 55(f: c_int, l: c_int, o: c_int, v: P, n: P) -> c_int;
    kill 62(p: c_int, s: c_int) -> c_int; uname 63(b: P) -> c_int; fcntl 72(f: c_int, w: c_int, a: usize) -> c_int; flock 73(f: c_int, w: c_int) -> c_int;
    fsync 74(f: c_int) -> c_int; fdatasync 75(f: c_int) -> c_int; ftruncate 77(f: c_int, n: i64) -> c_int;
    chdir 80(p: S) -> c_int; fchdir 81(f: c_int) -> c_int; rename 82(a: S, b: S) -> c_int; mkdir 83(p: S, m: c_uint) -> c_int; rmdir 84(p: S) -> c_int;
    link 86(a: S, b: S) -> c_int; unlink 87(p: S) -> c_int; symlink 88(a: S, b: S) -> c_int; readlink 89(p: S, b: P, n: usize) -> isize;
    chmod 90(p: S, m: c_uint) -> c_int; fchmod 91(f: c_int, m: c_uint) -> c_int; chown 92(p: S, u: c_uint, g: c_uint) -> c_int;
    fchown 93(f: c_int, u: c_uint, g: c_uint) -> c_int; lchown 94(p: S, u: c_uint, g: c_uint) -> c_int; umask 95(m: c_uint) -> c_uint;
    getrlimit 97(w: c_int, b: P) -> c_int; getuid 102() -> c_uint; klogctl 103(w: c_int, b: P, n: c_int) -> c_int; getgid 104() -> c_uint;
    geteuid 107() -> c_uint; getegid 108() -> c_uint; setpgid 109(p: c_int, g: c_int) -> c_int; getppid 110() -> c_int; setsid 112() -> c_int;
    getgroups 115(n: c_int, v: P) -> c_int; getpgid 121(p: c_int) -> c_int; sigaltstack 131(a: P, b: P) -> c_int; statfs 137(p: S, b: P) -> c_int;
    fstatfs 138(f: c_int, b: P) -> c_int; setpriority 141(w: c_int, i: c_uint, v: c_int) -> c_int; setrlimit 160(w: c_int, b: P) -> c_int;
    chroot 161(p: S) -> c_int; mount 165(a: S, b: S, t: S, fl: usize, d: P) -> c_int; umount2 166(p: S, fl: c_int) -> c_int;
    sethostname 170(p: S, n: usize) -> c_int; fsetxattr 190(f: c_int, n: S, v: P, l: usize, fl: c_int) -> c_int;
    fgetxattr 193(f: c_int, n: S, v: P, l: usize) -> isize; flistxattr 196(f: c_int, b: P, l: usize) -> isize;
    clock_settime 227(w: c_int, t: P) -> c_int; utimes 235(p: S, t: P) -> c_int;
    openat 257(d: c_int, p: S, fl: c_int, m: c_uint) -> c_int; mkdirat 258(d: c_int, p: S, m: c_uint) -> c_int;
    mknodat 259(d: c_int, p: S, m: c_uint, n: u64) -> c_int; fchownat 260(d: c_int, p: S, u: c_uint, g: c_uint, fl: c_int) -> c_int;
    fstatat 262(d: c_int, p: S, b: P, fl: c_int) -> c_int; unlinkat 263(d: c_int, p: S, fl: c_int) -> c_int;
    renameat 264(a: c_int, p: S, b: c_int, q: S) -> c_int; linkat 265(a: c_int, p: S, b: c_int, q: S, fl: c_int) -> c_int;
    symlinkat 266(p: S, d: c_int, q: S) -> c_int; readlinkat 267(d: c_int, p: S, b: P, n: usize) -> isize;
    splice 275(a: c_int, x: P, b: c_int, y: P, n: usize, fl: c_uint) -> isize; utimensat 280(d: c_int, p: S, t: P, fl: c_int) -> c_int;
    accept4 288(f: c_int, a: P, n: P, fl: c_int) -> c_int; pipe2 293(v: P, fl: c_int) -> c_int; syncfs 306(f: c_int) -> c_int;
    getrandom 318(b: P, n: usize, fl: c_uint) -> isize;
    pread 17(f: c_int, b: P, n: usize, at: i64) -> isize; pwrite 18(f: c_int, b: P, n: usize, at: i64) -> isize;
    shmat 30(i: c_int, a: P, fl: c_int) -> P; shmctl 31(i: c_int, w: c_int, b: P) -> c_int; shmdt 67(a: P) -> c_int;
    accept 43(f: c_int, a: P, n: P) -> c_int; capset 126(h: P, d: P) -> c_int; swapon 167(p: S, fl: c_int) -> c_int;
    prctl 157(w: c_int, a: usize, b: usize, d: usize, e: usize) -> c_int; memfd_create 319(p: S, fl: c_uint) -> c_int;
    setxattr 188(p: S, n: S, v: P, l: usize, fl: c_int) -> c_int; lsetxattr 189(p: S, n: S, v: P, l: usize, fl: c_int) -> c_int;
    getxattr 191(p: S, n: S, v: P, l: usize) -> isize; lgetxattr 192(p: S, n: S, v: P, l: usize) -> isize;
    shmget 29(k: c_int, n: usize, fl: c_int) -> c_int; mlockall 151(fl: c_int) -> c_int; adjtimex 159(t: P) -> c_int;
    settimeofday 164(t: P, z: P) -> c_int; swapoff 168(p: S) -> c_int; lremovexattr 198(p: S, n: S) -> c_int;
    inotify_add_watch 254(f: c_int, p: S, w: c_uint) -> c_int; inotify_rm_watch 255(f: c_int, w: c_int) -> c_int;
    unshare 272(fl: c_int) -> c_int; inotify_init1 294(fl: c_int) -> c_int;
}

/// ptrace(2): the C name's PEEKs give the word itself, the kernel's put it where the last argument says.
#[no_mangle]
pub unsafe extern "C" fn ptrace(what: c_int, p: c_int, a: P, d: P) -> c_long {
    let mut word = 0usize;
    let peek = matches!(what, 1..=3);
    let r = c(k!(101, what, p, a, if peek { &raw mut word as P } else { d }));
    if peek && r >= 0 { word as c_long } else { r as c_long }
}
/// nice(3): the kernel has it 20 the other way round, and EPERM where setpriority(2) says EACCES.
#[no_mangle]
pub unsafe extern "C" fn nice(more: c_int) -> c_int {
    let to = (20 - k!(140, 0, 0) as c_int).saturating_add(more).clamp(-20, 19);
    match k!(141, 0, 0, to) {
        -13 => c(-1) as c_int,
        0 => to,
        r => c(r) as c_int,
    }
}

#[no_mangle]
pub unsafe extern "C" fn mmap(a: P, n: usize, p: c_int, fl: c_int, f: c_int, o: i64) -> P {
    // more than half the address space is an error of the caller's, and no pointer into it could be told from an error
    if n > isize::MAX as usize {
        set_errno(ENOMEM);
        return usize::MAX as P;
    }
    c(k!(9, a, n, p, fl, f, o)) as P
}
#[no_mangle]
pub unsafe extern "C" fn mkfifo(p: S, m: c_uint) -> c_int {
    c(k!(133, p, m & 0o7777 | 0o1_0000, 0)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn reboot(w: c_int) -> c_int {
    c(k!(169, 0xfee1_deadu32, 672_274_793, w)) as c_int
}
/// `struct statvfs` from the kernel's `struct statfs` (statfs(2), statvfs(3)).
#[no_mangle]
pub unsafe extern "C" fn statvfs(p: S, out: *mut u64) -> c_int {
    let mut s = [0u64; 15];
    let r = c(k!(137, p, s.as_mut_ptr())) as c_int;
    if r == 0 {
        // type, block, blocks, free, free to all, files, free files, id, longest name, fragment, flags
        let [kind, block, blocks, free, avail, files, ffree, id, name, fragment, flags, ..] = s;
        // 11 words, then the type and room kept for later
        (out as *mut [u64; 14]).write([block, if fragment != 0 { fragment } else { block }, blocks, free, avail, files, ffree, ffree, id as i32 as u64, flags, name, kind as u32 as u64, 0, 0]);
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn sync() {
    k!(162);
}
#[no_mangle]
pub unsafe extern "C" fn getpid() -> c_int {
    k!(39) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn send(f: c_int, b: P, n: usize, fl: c_int) -> isize {
    c(k!(44, f, b, n, fl, 0, 0))
}
#[no_mangle]
pub unsafe extern "C" fn sendto(f: c_int, b: P, n: usize, fl: c_int, a: P, l: c_uint) -> isize {
    c(k!(44, f, b, n, fl, a, l))
}
#[no_mangle]
pub unsafe extern "C" fn recv(f: c_int, b: P, n: usize, fl: c_int) -> isize {
    c(k!(45, f, b, n, fl, 0, 0))
}
#[no_mangle]
pub unsafe extern "C" fn recvfrom(f: c_int, b: P, n: usize, fl: c_int, a: P, l: P) -> isize {
    c(k!(45, f, b, n, fl, a, l))
}
#[no_mangle]
pub unsafe extern "C" fn waitpid(p: c_int, s: P, o: c_int) -> c_int {
    c(k!(61, p, s, o, 0)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn waitid(t: c_int, i: c_uint, s: P, o: c_int) -> c_int {
    c(k!(247, t, i, s, o, 0)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn futimens(f: c_int, t: P) -> c_int {
    c(k!(280, f, 0, t, 0)) as c_int
}
/// The kernel answers 20 less the priority, so that no answer is an error (getpriority(2), "C library/kernel differences").
#[no_mangle]
pub unsafe extern "C" fn getpriority(w: c_int, i: c_uint) -> c_int {
    let r = k!(140, w, i);
    if r < 0 { c(r) as c_int } else { 20 - r as c_int }
}
/// The kernel answers how many bytes it wrote; what lies after them is cleared here.
#[no_mangle]
pub unsafe extern "C" fn sched_getaffinity(p: c_int, n: usize, set: *mut u8) -> c_int {
    let r = c(k!(204, p, n, set));
    if r < 0 {
        return -1;
    }
    crate::mem::memset(set.add(r as usize) as P, 0, n.saturating_sub(r as usize));
    0
}
/// faccessat(2): the call has no flags; faccessat2 has.
#[no_mangle]
pub unsafe extern "C" fn faccessat(d: c_int, p: S, m: c_int, fl: c_int) -> c_int {
    c(if fl == 0 { k!(269, d, p, m) } else { k!(439, d, p, m, fl) }) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn access(p: S, m: c_int) -> c_int {
    c(k!(21, p, m)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn isatty(f: c_int) -> c_int {
    let mut size = [0u16; 4];
    let r = k!(16, f, 0x5413, size.as_mut_ptr()); // TIOCGWINSZ
    if r == 0 {
        return 1;
    }
    c(if r == -9 { r } else { -ENOTTY as isize });
    0
}

// ---- pseudoterminals: pts(4), ioctl_tty(2)
#[no_mangle]
pub unsafe extern "C" fn posix_openpt(fl: c_int) -> c_int {
    open(c"/dev/ptmx".as_ptr(), fl, 0)
}
/// Nothing to grant: devpts gives the other side to who opened this one.
#[no_mangle]
pub unsafe extern "C" fn grantpt(_: c_int) -> c_int {
    0
}
#[no_mangle]
pub unsafe extern "C" fn unlockpt(f: c_int) -> c_int {
    let no: c_int = 0;
    c(k!(16, f, 0x4004_5431, &no as *const c_int)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn ptsname_r(f: c_int, b: *mut u8, l: usize) -> c_int {
    let mut n: c_uint = 0;
    let r = k!(16, f, 0x8004_5430u32, &mut n as *mut c_uint);
    if r < 0 {
        set_errno(-r as c_int);
        return -r as c_int;
    }
    let mut w = crate::words::Put::new(b, l);
    w.put(b"/dev/pts/");
    w.number(n as usize);
    if !w.end() {
        set_errno(ERANGE);
        return ERANGE;
    }
    0
}
