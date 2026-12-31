//! Threads (clone(2), futex(2), set_tid_address(2)), their own store (Drepper, "ELF Handling For Thread-Local Storage", 3.4.6: variant II,
//! the blocks end where the thread's record begins), and the changes of identity every thread must take part in (nptl(7)).
//!
//! # Safety
//! The names of POSIX: a `pthread_t` is one that was given out here and neither joined nor detached yet. A `Tcb` is the thread's own, but
//! for its list links (behind `LIST`) and its atomics.
use crate::start::Phdr;
use crate::sys::*;
use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering::*};

const KEYS: usize = 128;
/// The signal kept for `everyone`. No program may take it (nptl(7) keeps the first two real-time signals so).
pub const OURS: c_int = 33;

/// A thread's record; `fs` points at it. The first word is its own address (psABI AMD64 3.4.6); the word at 40 is where
/// compilers look for the stack's canary.
#[repr(C)]
pub struct Tcb {
    me: *mut Tcb,
    dtv: usize,
    next: *mut Tcb,
    prev: *mut Tcb,
    pad: usize,
    pub canary: usize,
    pub errno: c_int,
    /// The thread's number; 0 once the kernel has let it go, and who joins it is woken.
    pub tid: AtomicI32,
    /// 0 to be joined, 1 nobody will, 2 it has ended.
    state: AtomicU32,
    pub shard: u32,
    map: usize,
    len: usize,
    stack: usize,
    stack_len: usize,
    guard: usize,
    run: Option<extern "C" fn(P) -> P>,
    arg: P,
    out: P,
    mask: u64,
    keys: [P; KEYS],
}

struct Store {
    image: usize,
    filled: usize,
    size: usize,
    align: usize,
}
static mut STORE: Store = Store { image: 0, filled: 0, size: 0, align: 1 };
/// Held while a thread is added, taken off, or all of them are asked something.
static LIST: Lock = Lock::new();
static mut FIRST: *mut Tcb = null_mut();
/// How many threads there are.
static COUNT: AtomicU32 = AtomicU32::new(1);
/// How many threads take their memory from each of the heap's shards; changed behind `LIST`. A new one goes where the fewest are, the
/// first of those: a server that makes a thread for each asker, one after another, then uses one shard over and over, not all of them.
static AT: [AtomicU32; crate::heap::SHARDS] = {
    let mut a = [const { AtomicU32::new(0) }; crate::heap::SHARDS];
    a[0] = AtomicU32::new(1);
    a
};
fn quietest() -> u32 {
    let mut best = (u32::MAX, 0);
    for (i, a) in AT.iter().enumerate() {
        let n = a.load(Relaxed);
        if n < best.0 {
            best = (n, i as u32);
        }
    }
    best.1
}
unsafe fn sits(t: *mut Tcb, more: bool) {
    if let Some(a) = AT.get((*t).shard as usize) {
        let n = a.load(Relaxed);
        a.store(if more { n + 1 } else { n.saturating_sub(1) }, Relaxed);
    }
}

#[inline(always)]
pub fn me() -> *mut Tcb {
    let p;
    // SAFETY: every thread's `fs` points at its record, whose first word is its address.
    unsafe { asm!("mov {}, fs:0", out(reg) p, options(nostack, readonly, preserves_flags)) };
    p
}

/// Bytes for the store and the record, wherever they begin.
unsafe fn room() -> usize {
    STORE.size + STORE.align.max(64) * 2 + core::mem::size_of::<Tcb>()
}
/// Makes a thread's store and record in the memory (all zero) from `at`.
unsafe fn dress(at: usize) -> *mut Tcb {
    let align = STORE.align.max(64);
    let t = (at + STORE.size + align - 1) & !(align - 1);
    // round(tlssize, align) below the record: "tlsoffset1 = round(tlssize1, align1)"
    let far = (STORE.size + STORE.align - 1) & !(STORE.align - 1);
    crate::mem::memcpy((t - far) as P, STORE.image as P, STORE.filled);
    let t = t as *mut Tcb;
    (*t).me = t;
    t
}

pub unsafe fn begin(tls: *const Phdr, base: usize) {
    if !tls.is_null() {
        let h = &*tls;
        STORE = Store { image: base.wrapping_add(h.vaddr), filled: h.filesz, size: h.memsz, align: h.align.max(1) };
    }
    let at = k!(9, 0, (room() + PAGE - 1) & !(PAGE - 1), 3, 0x22, -1isize, 0);
    if at < 0 {
        k!(231, 127);
    }
    let t = dress(at as usize);
    if k!(158, 0x1002, t) < 0 {
        k!(231, 127);
    }
    (*t).tid = AtomicI32::new(k!(186) as i32);
    let random = crate::start::getauxval(25) as *const usize;
    if !random.is_null() {
        (*t).canary = random.read_unaligned() & !0xff; // the lowest byte zero: a word written over it ends there
    }
    ((*t).next, (*t).prev) = (t, t);
    FIRST = t;
}

/// The mask of signals of this thread: all held back; what it was comes back.
pub unsafe fn hold_signals() -> u64 {
    let (all, mut was) = (!0u64, 0u64);
    k!(14, 0, &all as *const u64, &mut was as *mut u64, 8);
    was
}
pub unsafe fn let_signals(was: u64) {
    k!(14, 2, &was as *const u64, 0, 8);
}

/// The list taken with every signal held back; what the mask was comes back, for `out_of_list`. Never waits for the list with signals
/// held: whoever has it may be `everyone`, waiting for this thread to take a signal. And never has it with signals let in, not for a
/// moment: a handler that forks would wait for the very thread it interrupted.
pub unsafe fn into_list() -> u64 {
    let mut as_ = 1;
    loop {
        let was = hold_signals();
        if LIST.0.compare_exchange(0, as_, Acquire, Relaxed).is_ok() {
            return was;
        }
        let_signals(was);
        LIST.sleep();
        as_ = 2; // others may sleep for it still: whoever lets it go wakes the next
    }
}
pub unsafe fn out_of_list(was: u64) {
    LIST.free();
    let_signals(was);
}

#[unsafe(naked)]
unsafe extern "C" fn clone_(flags: usize, stack: usize, tid: *const AtomicI32, clear: *const AtomicI32, tls: *mut Tcb) -> isize {
    naked_asm!("mov r10, rcx", "mov eax, 56", "syscall", "test eax, eax", "jnz 2f", "xor ebp, ebp", "call {}", "ud2", "2:", "ret", sym child)
}
/// Gives back the stack it stands on, so it ends without one.
#[unsafe(naked)]
unsafe extern "C" fn vanish(map: usize, len: usize) -> ! {
    naked_asm!("mov eax, 11", "syscall", "xor edi, edi", "mov eax, 60", "syscall", "ud2")
}

unsafe extern "C" fn child() -> ! {
    let t = me();
    let_signals((*t).mask);
    if let Some(f) = (*t).run {
        (*t).out = f((*t).arg);
    }
    leave()
}

/// The end of this thread: its keys' values are given back (POSIX pthread_key_create: at most four rounds), then it goes.
unsafe fn leave() -> ! {
    let t = me();
    for _ in 0..4 {
        let mut any = false;
        for (slot, drop) in (*t).keys.iter_mut().zip(&DROPS) {
            let f = drop.load(Acquire);
            if !slot.is_null() && f > NONE {
                any = true;
                core::mem::transmute::<usize, extern "C" fn(P)>(f)(core::mem::replace(slot, null_mut()));
            }
        }
        if !any {
            break;
        }
    }
    into_list();
    if (*t).next == t {
        // the last thread: the process ends with it (pthread_exit)
        LIST.free();
        crate::start::exit(0);
    }
    (*(*t).prev).next = (*t).next;
    (*(*t).next).prev = (*t).prev;
    if FIRST == t {
        FIRST = (*t).next;
    }
    COUNT.fetch_sub(1, Relaxed);
    sits(t, false);
    LIST.free();
    if (*t).state.swap(2, AcqRel) == 1 && (*t).map != 0 {
        k!(218, 0); // the kernel must not write to a place that may be another thread's by then
        vanish((*t).map, (*t).len)
    }
    loop {
        k!(60, 0);
    }
}

#[repr(C)]
pub struct Attr {
    size: usize,
    guard: usize,
    addr: usize,
    detached: usize,
    rest: [usize; 3],
}
const STACK: usize = 256 * 1024;

#[no_mangle]
pub unsafe extern "C" fn pthread_create(out: *mut *mut Tcb, a: *const Attr, f: extern "C" fn(P) -> P, arg: P) -> c_int {
    let (size, guard, detached) = if a.is_null() { (STACK, PAGE, 0) } else { ((*a).size, (*a).guard, (*a).detached) };
    let up = |n: usize| n.checked_add(PAGE - 1).map(|n| n & !(PAGE - 1));
    let (Some(size), Some(guard)) = (up(size), up(guard)) else { return EINVAL };
    let own = (room() + PAGE - 1) & !(PAGE - 1);
    let Some(len) = size.checked_add(guard).and_then(|n| n.checked_add(own)) else { return EAGAIN };
    let map = k!(9, 0, len, 0, 0x4022 | 0x20000, -1isize, 0); // nobody's until opened; no swap promised; a stack
    if map < 0 {
        return EAGAIN;
    }
    let map = map as usize;
    if k!(10, map + guard, len - guard, 3) < 0 {
        k!(11, map, len);
        return EAGAIN;
    }
    let now = me();
    let t = dress(map + guard + size);
    (*t).canary = (*now).canary;
    ((*t).map, (*t).len, (*t).stack, (*t).stack_len, (*t).guard) = (map, len, map + guard, size, guard);
    ((*t).run, (*t).arg) = (Some(f), arg);
    (*t).state = AtomicU32::new(detached as u32 & 1);
    crate::heap::many();
    // No signal comes to the new thread before it stands, and none to this one while it holds the list.
    let was = into_list();
    (*t).mask = was;
    COUNT.fetch_add(1, Relaxed);
    (*t).shard = quietest();
    sits(t, true);
    // VM, FS, FILES, SIGHAND, THREAD, SYSVSEM, SETTLS, PARENT_SETTID, CHILD_CLEARTID
    let r = clone_(0x3d_0f00, map + guard + size, &(*t).tid, &(*t).tid, t);
    if r > 0 {
        ((*t).next, (*t).prev) = (now, (*now).prev);
        (*(*now).prev).next = t;
        (*now).prev = t;
    } else {
        COUNT.fetch_sub(1, Relaxed);
        sits(t, false);
    }
    out_of_list(was);
    if r < 0 {
        k!(11, map, len);
        return EAGAIN;
    }
    *out = t;
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_exit(v: P) -> ! {
    (*me()).out = v;
    leave()
}
unsafe fn collect(t: *mut Tcb) -> P {
    loop {
        let v = (*t).tid.load(Acquire);
        if v == 0 {
            break;
        }
        // not a private wait: the kernel's own wake at the end of a thread is not one
        k!(202, &(*t).tid as *const _, 0, v, 0);
    }
    let out = (*t).out;
    if (*t).map != 0 {
        k!(11, (*t).map, (*t).len);
    }
    out
}
#[no_mangle]
pub unsafe extern "C" fn pthread_join(t: *mut Tcb, out: *mut P) -> c_int {
    if t == me() {
        return 35; // EDEADLK
    }
    if (*t).state.load(Acquire) == 1 {
        return EINVAL;
    }
    let v = collect(t);
    if !out.is_null() {
        *out = v;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_detach(t: *mut Tcb) -> c_int {
    match (*t).state.compare_exchange(0, 1, AcqRel, Acquire) {
        Ok(_) => 0,
        Err(2) => {
            collect(t);
            0
        }
        Err(_) => EINVAL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn pthread_self() -> *mut Tcb {
    me()
}
/// pthread_setname_np(3): 15 bytes and the end.
#[no_mangle]
pub unsafe extern "C" fn pthread_setname_np(t: *mut Tcb, name: *const u8) -> c_int {
    let n = crate::mem::strlen(name as S);
    if n > 15 {
        return ERANGE;
    }
    if t == me() {
        return -k!(157, 15, name) as c_int;
    }
    let mut b = [0u8; 48];
    let mut w = crate::words::Put::new(b.as_mut_ptr(), b.len());
    w.put(b"/proc/self/task/");
    w.number((*t).tid.load(Relaxed) as usize);
    w.put(b"/comm");
    w.end();
    let f = k!(2, b.as_ptr(), 0x80001, 0);
    if f < 0 {
        return -f as c_int;
    }
    let r = k!(1, f, name, n);
    k!(3, f);
    if r < 0 { -r as c_int } else { 0 }
}

// ---- attributes
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_init(a: *mut Attr) -> c_int {
    a.write(Attr { size: STACK, guard: PAGE, addr: 0, detached: 0, rest: [0; 3] });
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_destroy(_: *mut Attr) -> c_int {
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_setstacksize(a: *mut Attr, n: usize) -> c_int {
    if n < 2048 || n > isize::MAX as usize / 4 {
        return EINVAL;
    }
    (*a).size = n;
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_setdetachstate(a: *mut Attr, v: c_int) -> c_int {
    if !(0..=1).contains(&v) {
        return EINVAL;
    }
    (*a).detached = v as usize;
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_getguardsize(a: *const Attr, out: *mut usize) -> c_int {
    *out = (*a).guard;
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_getstack(a: *const Attr, at: *mut usize, n: *mut usize) -> c_int {
    (*at, *n) = ((*a).addr, (*a).size);
    0
}
/// The first thread's stack grows by itself to what the limit of the moment allows (getrlimit(2), RLIMIT_STACK), counted from its top.
#[no_mangle]
pub unsafe extern "C" fn pthread_getattr_np(t: *mut Tcb, a: *mut Attr) -> c_int {
    pthread_attr_init(a);
    if (*t).map != 0 {
        ((*a).addr, (*a).size, (*a).guard) = ((*t).stack, (*t).stack_len, (*t).guard);
        return 0;
    }
    let mut limit = [0usize; 2];
    k!(97, 3, limit.as_mut_ptr());
    let top = crate::start::stack_top();
    let n = limit[0].clamp(PAGE, 1 << 30) & !(PAGE - 1); // "no limit": more than anyone walks
    ((*a).addr, (*a).size) = (top.saturating_sub(n), n);
    0
}

// ---- values of a thread's own by keys (POSIX pthread_key_create)
const NONE: usize = 1; // the key is taken, and nothing is to be called
static DROPS: [AtomicUsize; KEYS] = [const { AtomicUsize::new(0) }; KEYS];
#[no_mangle]
pub unsafe extern "C" fn pthread_key_create(out: *mut c_uint, f: usize) -> c_int {
    let f = if f == 0 { NONE } else { f };
    for (i, d) in DROPS.iter().enumerate() {
        if d.compare_exchange(0, f, AcqRel, Relaxed).is_ok() {
            *out = i as c_uint;
            return 0;
        }
    }
    EAGAIN
}
#[no_mangle]
pub unsafe extern "C" fn pthread_key_delete(i: c_uint) -> c_int {
    let Some(d) = DROPS.get(i as usize) else { return EINVAL };
    // whoever makes a key by this number next must find nothing under it in any thread
    let was = into_list();
    let mut t = FIRST;
    loop {
        if let Some(slot) = (*t).keys.get_mut(i as usize) {
            *slot = null_mut();
        }
        t = (*t).next;
        if t == FIRST {
            break;
        }
    }
    let had = d.swap(0, AcqRel);
    out_of_list(was);
    if had == 0 { EINVAL } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn pthread_setspecific(i: c_uint, v: *const c_void) -> c_int {
    match (*me()).keys.get_mut(i as usize) {
        Some(slot) => {
            *slot = v as P;
            0
        }
        None => EINVAL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn pthread_getspecific(i: c_uint) -> P {
    (*me()).keys.get(i as usize).copied().unwrap_or(null_mut())
}

// ---- fork
/// fork(2) of the calling thread alone. The heap and the list are held over it: in the child nobody else is there to let them go.
#[no_mangle]
pub unsafe extern "C" fn fork() -> c_int {
    let was = into_list();
    crate::heap::hold();
    let r = k!(57);
    crate::heap::free_all(r == 0);
    if r == 0 {
        let t = me();
        (*t).tid = AtomicI32::new(k!(186) as i32);
        ((*t).next, (*t).prev) = (t, t);
        FIRST = t;
        COUNT.store(1, Relaxed);
        AT.iter().for_each(|a| a.store(0, Relaxed));
        sits(me(), true);
    }
    out_of_list(was);
    c(r) as c_int
}

// ---- one identity for the whole process
/// What `everyone` is to do, and how it went.
struct Asked {
    call: AtomicUsize,
    a: [AtomicUsize; 3],
    left: AtomicU32,
    wrong: AtomicU32,
}
static ASKED: Asked = Asked { call: AtomicUsize::new(0), a: [const { AtomicUsize::new(0) }; 3], left: AtomicU32::new(0), wrong: AtomicU32::new(0) };

unsafe extern "C" fn answer(_: c_int, _: P, _: P) {
    let a = |i: usize| ASKED.a.get(i).map_or(0, |v| v.load(Relaxed));
    if raw(ASKED.call.load(Acquire), [a(0), a(1), a(2), 0, 0, 0]) < 0 {
        ASKED.wrong.store(1, Relaxed);
    }
    if ASKED.left.fetch_sub(1, AcqRel) == 1 {
        k!(202, &ASKED.left as *const _, 129, 1);
    }
}

/// The kernel gives each thread an identity of its own; POSIX gives one to the process (nptl(7), "NPTL and process credentials").
/// This thread goes first: when it may not, nothing is changed. When another then cannot, the process is of two minds about
/// what it may do, and is ended.
unsafe fn everyone(call: usize, a: [usize; 3]) -> c_int {
    let was = into_list();
    let r = raw(call, [a[0], a[1], a[2], 0, 0, 0]);
    if r >= 0 && COUNT.load(Relaxed) > 1 {
        for (to, v) in ASKED.a.iter().zip(a) {
            to.store(v, Relaxed);
        }
        ASKED.wrong.store(0, Relaxed);
        ASKED.left.store(COUNT.load(Relaxed) - 1, Relaxed);
        ASKED.call.store(call, Release);
        let act = [answer as *const () as usize as u64, 0x1400_0000 | 4, crate::signal::back as *const () as usize as u64, !0];
        k!(13, OURS, act.as_ptr(), 0, 8);
        let pid = k!(39);
        let now = me();
        let mut t = (*now).next;
        while t != now {
            let tid = (*t).tid.load(Relaxed);
            while k!(234, pid, tid, OURS) == -(EAGAIN as isize) {
                k!(24);
            }
            t = (*t).next;
        }
        loop {
            let left = ASKED.left.load(Acquire);
            if left == 0 {
                break;
            }
            k!(202, &ASKED.left as *const _, 128, left, 0);
        }
        if ASKED.wrong.load(Relaxed) != 0 {
            stop(b"phai-libr: a thread kept another identity than the process\n");
        }
    }
    out_of_list(was);
    c(r) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn setuid(u: c_uint) -> c_int {
    everyone(105, [u as usize, 0, 0])
}
#[no_mangle]
pub unsafe extern "C" fn setgid(g: c_uint) -> c_int {
    everyone(106, [g as usize, 0, 0])
}
#[no_mangle]
pub unsafe extern "C" fn setgroups(n: usize, v: *const c_uint) -> c_int {
    everyone(116, [n, v as usize, 0])
}
#[no_mangle]
pub unsafe extern "C" fn setreuid(r: c_uint, e: c_uint) -> c_int {
    everyone(113, [r as usize, e as usize, 0])
}
#[no_mangle]
pub unsafe extern "C" fn setregid(r: c_uint, e: c_uint) -> c_int {
    everyone(114, [r as usize, e as usize, 0])
}
#[no_mangle]
pub unsafe extern "C" fn setresuid(r: c_uint, e: c_uint, s: c_uint) -> c_int {
    everyone(117, [r as usize, e as usize, s as usize])
}
#[no_mangle]
pub unsafe extern "C" fn setresgid(r: c_uint, e: c_uint, s: c_uint) -> c_int {
    everyone(119, [r as usize, e as usize, s as usize])
}

#[no_mangle]
pub unsafe extern "C" fn gettid() -> c_int {
    k!(186) as c_int
}
/// The plain mutex, all of whose 40 bytes are 0 at first (PTHREAD_MUTEX_INITIALIZER): the only kind that can be made here, for there is no
/// `pthread_mutex_init`. Rust's std does not use it; a crate our programs take in does (getrandom, for a kernel older than ours).
#[no_mangle]
pub unsafe extern "C" fn pthread_mutex_lock(m: *mut Lock) -> c_int {
    (*m).hold();
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_mutex_unlock(m: *mut Lock) -> c_int {
    (*m).free();
    0
}
