//! From the kernel's first jump to `main`, and the end (psABI AMD64 3.4; gABI "Dynamic Section", "Program Header"; getauxval(3)).
//!
//! A Rust program for musl is a static one that may lie anywhere (static-pie), so it moves itself: every pointer written in its
//! data is mended by the distance the kernel chose. Until that is done nothing here may use a table of pointers.
//!
//! # Safety
//! What is read here before `main` is what the kernel and the linker wrote (the System V ABI's process stack, the ELF program headers of
//! this very file); nothing else runs yet. The other names are POSIX's.
use crate::sys::*;
use core::arch::naked_asm;

#[repr(C)]
pub struct Phdr {
    pub kind: u32,
    pub flags: u32,
    pub offset: usize,
    pub vaddr: usize,
    pub paddr: usize,
    pub filesz: usize,
    pub memsz: usize,
    pub align: usize,
}
const DYNAMIC: u32 = 2;
const PHDR: u32 = 6;
const TLS: u32 = 7;
const RELRO: u32 = 0x6474_e552;

#[no_mangle]
pub static mut environ: *mut *mut c_char = null_mut();
static mut AUX: *const usize = null();
static mut BASE: usize = 0;
static mut TOP: usize = 0;
/// The random words the kernel gave (AT_RANDOM); the heap's secrets are drawn from the kernel itself.
static mut ENDING: Ending = Ending { first: 0, count: 0 };
struct Ending {
    first: usize,
    count: usize,
}

extern "C" {
    fn main(n: c_int, v: *const S, e: *const *mut c_char) -> c_int;
}

#[unsafe(naked)]
#[no_mangle]
pub unsafe extern "C" fn _start() -> ! {
    // "the user code should mark the deepest stack frame by setting the frame pointer to zero"
    naked_asm!("xor ebp, ebp", "mov rdi, rsp", "and rsp, -16", "call {}", "ud2", sym first)
}

unsafe fn aux(a: *const usize, kind: usize) -> usize {
    let mut a = a;
    while *a != 0 {
        if *a == kind {
            return *a.add(1);
        }
        a = a.add(2);
    }
    0
}

unsafe extern "C" fn first(sp: *const usize) -> ! {
    let n = *sp;
    let v = sp.add(1);
    let env = v.add(n + 1);
    let mut a = env;
    while *a != 0 {
        a = a.add(1);
    }
    let a = a.add(1);
    let (ph, num, size) = (aux(a, 3), aux(a, 5), aux(a, 4));
    let head = |i: usize| &*((ph + i * size) as *const Phdr);
    let (mut base, mut dynamic) = (0, 0);
    let mut i = 0;
    while i < num {
        let h = head(i);
        if h.kind == PHDR {
            base = ph.wrapping_sub(h.vaddr);
        }
        if h.kind == DYNAMIC {
            dynamic = h.vaddr;
        }
        i += 1;
    }
    let ending = if dynamic != 0 { relocate(base, base.wrapping_add(dynamic) as *const usize) } else { Ending { first: 0, count: 0 } };
    // the compiler may not carry anything read before over this line
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    second(sp, env, a, base, ending)
}

/// The relative relocations (gABI: DT_RELA, DT_RELR), and where the program's own beginnings and endings lie.
#[inline(always)]
unsafe fn relocate(base: usize, mut d: *const usize) -> Ending {
    let (mut rela, mut rela_n, mut relr, mut relr_n, mut fini, mut fini_n) = (0, 0, 0, 0, 0, 0);
    while *d != 0 {
        let v = *d.add(1);
        // compared one by one: a `match` may become a table of pointers, and those are not mended yet
        if *d == 7 {
            rela = base.wrapping_add(v);
        } else if *d == 8 {
            rela_n = v / 24;
        } else if *d == 36 {
            relr = base.wrapping_add(v);
        } else if *d == 35 {
            relr_n = v / 8;
        } else if *d == 26 {
            fini = base.wrapping_add(v);
        } else if *d == 28 {
            fini_n = v / 8;
        }
        d = d.add(2);
    }
    let mut i = 0;
    while i < rela_n {
        let r = (rela + i * 24) as *const usize;
        // R_X86_64_RELATIVE: B + A. A static program has no other: nothing is looked up by name.
        if *r.add(1) as u32 == 8 {
            *(base.wrapping_add(*r) as *mut usize) = base.wrapping_add(*r.add(2));
        }
        i += 1;
    }
    // an even word is a place; an odd one says which of the next 63 are places too
    let (mut i, mut at) = (0, 0usize);
    while i < relr_n {
        let w = *(relr as *const usize).add(i);
        if w & 1 == 0 {
            at = base.wrapping_add(w);
            *(at as *mut usize) = (*(at as *mut usize)).wrapping_add(base);
            at += 8;
        } else {
            let mut k = 0;
            while k < 63 {
                if w >> (k + 1) & 1 == 1 {
                    let p = (at + k * 8) as *mut usize;
                    *p = (*p).wrapping_add(base);
                }
                k += 1;
            }
            at += 63 * 8;
        }
        i += 1;
    }
    Ending { first: fini, count: fini_n }
}

#[inline(never)]
unsafe fn second(sp: *const usize, env: *const usize, a: *const usize, base: usize, ending: Ending) -> ! {
    environ = env as *mut *mut c_char;
    AUX = a;
    BASE = base;
    ENDING = ending;
    // the kernel writes the program's name last, at the very top of the stack
    let name = getauxval(31);
    TOP = if name != 0 { (name + crate::mem::strlen(name as S) + PAGE) & !(PAGE - 1) } else { (sp as usize + PAGE) & !(PAGE - 1) };
    let mut tls = null();
    for h in heads() {
        if h.kind == TLS {
            tls = h as *const Phdr;
        }
    }
    crate::thread::begin(tls, base);
    for h in heads() {
        if h.kind == RELRO {
            // what was mended is read only from here on
            let from = base.wrapping_add(h.vaddr) & !(PAGE - 1);
            let to = base.wrapping_add(h.vaddr + h.memsz) & !(PAGE - 1);
            if to > from && k!(10, from, to - from, 1) < 0 {
                stop(b"phai-libr: the program's own tables cannot be closed\n");
            }
        }
    }
    crate::heap::begin();
    crate::time::begin(getauxval(33));
    let (n, v) = (*sp as c_int, sp.add(1) as *const S);
    // gABI: DT_INIT_ARRAY. Given the arguments as C libraries on Linux do.
    let (mut init, mut count) = (0, 0);
    for h in heads() {
        if h.kind == DYNAMIC {
            let mut d = base.wrapping_add(h.vaddr) as *const usize;
            while *d != 0 {
                if *d == 25 {
                    init = base.wrapping_add(*d.add(1));
                }
                if *d == 27 {
                    count = *d.add(1) / 8;
                }
                d = d.add(2);
            }
        }
    }
    for i in 0..count {
        let f = *(init as *const usize).add(i);
        if f != 0 && f != usize::MAX {
            core::mem::transmute::<usize, extern "C" fn(c_int, *const S, *const *mut c_char)>(f)(n, v, environ);
        }
    }
    exit(main(n, v, environ))
}

pub unsafe fn heads() -> impl Iterator<Item = &'static Phdr> {
    let (at, num, size) = (getauxval(3), getauxval(5), getauxval(4));
    (0..num).map(move |i| &*((at + i * size) as *const Phdr))
}

/// The end of the first thread's stack (its highest address).
pub unsafe fn stack_top() -> usize {
    TOP
}

#[no_mangle]
pub unsafe extern "C" fn getauxval(kind: usize) -> usize {
    aux(AUX, kind)
}

#[repr(C)]
pub struct Info {
    base: usize,
    name: S,
    heads: usize,
    num: u16,
    adds: u64,
    subs: u64,
    tls_module: usize,
    tls: usize,
}
/// dl_iterate_phdr(3): a static program is one piece.
#[no_mangle]
pub unsafe extern "C" fn dl_iterate_phdr(f: extern "C" fn(*const Info, usize, P) -> c_int, data: P) -> c_int {
    let i = Info { base: BASE, name: c"".as_ptr(), heads: getauxval(3), num: getauxval(5) as u16, adds: 1, subs: 0, tls_module: 0, tls: 0 };
    f(&i, core::mem::size_of::<Info>(), data)
}

/// exit(3): the program's endings (gABI: DT_FINI_ARRAY, last first), then the whole process. Two threads that end it at once end it once.
#[no_mangle]
pub unsafe extern "C" fn exit(code: c_int) -> ! {
    static ONCE: Lock = Lock::new();
    ONCE.hold();
    for i in (0..ENDING.count).rev() {
        let f = *(ENDING.first as *const usize).add(i);
        if f != 0 && f != usize::MAX {
            core::mem::transmute::<usize, extern "C" fn()>(f)();
        }
    }
    _exit(code)
}
#[no_mangle]
pub unsafe extern "C" fn _exit(code: c_int) -> ! {
    loop {
        k!(231, code);
    }
}
/// abort(3): SIGABRT, and the end even where a handler came back from it or it was held back.
#[no_mangle]
pub unsafe extern "C" fn abort() -> ! {
    let (pid, tid) = (k!(39), k!(186));
    k!(234, pid, tid, 6);
    let default = [0u64; 4];
    k!(13, 6, default.as_ptr(), 0, 8);
    k!(234, pid, tid, 6);
    let only = 1u64 << 5;
    k!(14, 1, &only as *const u64, 0, 8);
    loop {
        k!(231, 134);
    }
}
