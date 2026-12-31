//! `_Unwind_*` of the running program (Itanium C++ ABI: Exception Handling, Level I) on x86-64 Linux.
//!
//! # Safety
//! Level I's own contract: an `Exception` is one the caller made and nobody has deleted; `r` are the registers of the frame that called,
//! kept by the entry a few bytes above, which is why its stack may be walked.
#![allow(non_snake_case, improper_ctypes, improper_ctypes_definitions, clippy::missing_safety_doc)]
use crate::frame::{cfa, up, Regs, Stack};
use crate::table::{find, Entry, Mem, Row, Wrong, REGS, SP};
use core::arch::{asm, naked_asm};
use core::ffi::{c_char, c_int, c_void};

// 1.2.1 Reason codes
const NO_REASON: c_int = 0;
const FATAL_2: c_int = 2;
const FATAL_1: c_int = 3;
const END: c_int = 5;
const HANDLER_FOUND: c_int = 6;
const INSTALL: c_int = 7;
const GO_ON: c_int = 8;
// 1.6.2 Actions
const SEARCH: c_int = 1;
const CLEANUP: c_int = 2;
const HANDLER: c_int = 4;
const FORCED: c_int = 8;
const LAST: c_int = 16; // the end of the stack, told to a stop function

type Personality = extern "C" fn(c_int, c_int, u64, *mut Exception, *mut Context) -> c_int;
type Stop = extern "C" fn(c_int, c_int, u64, *mut Exception, *mut Context, *mut c_void) -> c_int;
type Trace = extern "C" fn(*mut Context, *mut c_void) -> c_int;

/// 1.2.2. What the language throws begins with this. The two last words are the unwinder's:
/// where it is to land (0 until the first phase is over), or the stop function and its word.
#[repr(C, align(16))]
pub struct Exception {
    class: u64,
    cleanup: Option<extern "C" fn(c_int, *mut Exception)>,
    stop: usize,
    word: usize,
}

/// 1.2.3. A function on the stack, as the personality routine asks about it.
pub struct Context {
    regs: Regs,
    entry: Entry,
    row: Row,
    cfa: u64,
}

// ---- the program's own pieces (dl_iterate_phdr(3), elf(5))

#[repr(C)]
#[derive(Clone, Copy)]
struct Phdr {
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    paddr: u64,
    filesz: u64,
    memsz: u64,
    align: u64,
}
#[repr(C)]
struct Info {
    base: usize,
    name: *const c_char,
    phdr: *const Phdr,
    num: u16,
}
extern "C" {
    fn dl_iterate_phdr(f: extern "C" fn(*const Info, usize, *mut Image) -> c_int, data: *mut Image) -> c_int;
}
const LOAD: u32 = 1;
const EH_FRAME: u32 = 0x6474_e550;

/// The program or library an address lies in.
#[derive(Clone, Copy)]
struct Image {
    pc: usize,
    base: usize,
    phdr: *const Phdr,
    num: usize,
    hdr: usize,
}

impl Image {
    fn of(pc: usize) -> Option<Image> {
        let mut i = Image { pc, base: 0, phdr: core::ptr::null(), num: 0, hdr: 0 };
        // SAFETY: `look` is given this Image alone, and only while the call lasts.
        let found = unsafe { dl_iterate_phdr(look, &mut i) };
        (found != 0).then_some(i)
    }
    fn heads(&self) -> impl Iterator<Item = &Phdr> {
        // SAFETY: the program headers the kernel (or the loader) gave: `num` of them, there as long as the image is.
        (0..self.num).map(|i| unsafe { &*self.phdr.add(i) })
    }
    fn runs(&self, pc: usize) -> bool {
        self.heads().any(|h| h.kind == LOAD && h.flags & 1 != 0 && pc.wrapping_sub(self.base.wrapping_add(h.vaddr as usize)) < h.memsz as usize)
    }
}

extern "C" fn look(info: *const Info, _: usize, out: *mut Image) -> c_int {
    // SAFETY: dl_iterate_phdr(3) gives a whole Info, and `out` is the Image `of` holds.
    let (info, out) = unsafe { (&*info, &mut *out) };
    let mut i = Image { pc: out.pc, base: info.base, phdr: info.phdr, num: usize::from(info.num), hdr: 0 };
    if i.phdr.is_null() || !i.runs(i.pc) {
        return 0;
    }
    let Some(h) = i.heads().find(|h| h.kind == EH_FRAME) else { return 0 };
    i.hdr = i.base.wrapping_add(h.vaddr as usize);
    *out = i;
    1
}

impl Mem for Image {
    fn piece(&self, at: usize) -> Option<&[u8]> {
        for h in self.heads().filter(|h| h.kind == LOAD && h.flags & 4 != 0) {
            let far = at.wrapping_sub(self.base.wrapping_add(h.vaddr as usize));
            if far < h.filesz as usize {
                // SAFETY: inside a readable segment of the image, to the end of what the file filled.
                return Some(unsafe { core::slice::from_raw_parts(at as *const u8, h.filesz as usize - far) });
            }
        }
        None
    }
}

struct Live;
impl Stack for Live {
    fn load(&self, at: usize, size: usize) -> Option<u64> {
        if at < 4096 || at > 0x7fff_ffff_ffff - 8 {
            return None;
        }
        // SAFETY: the frame tables say this function's caller's registers were saved here; `up` holds it inside the frame.
        unsafe {
            Some(match size {
                1 => u64::from((at as *const u8).read_unaligned()),
                2 => u64::from((at as *const u16).read_unaligned()),
                4 => u64::from((at as *const u32).read_unaligned()),
                _ => (at as *const u64).read_unaligned(),
            })
        }
    }
}

/// The function `regs` stands in. `last`: the image of the floor below, most often this one's too.
fn read(regs: Regs, last: &mut Option<Image>) -> Result<(Context, Image), Wrong> {
    let pc = regs.place();
    let image = match *last {
        Some(i) if i.runs(pc) => i,
        _ => Image::of(pc).ok_or(Wrong::NotCovered)?,
    };
    *last = Some(image);
    let entry = find(image.hdr, pc, &image)?;
    let row = entry.row(pc, &image)?;
    let cfa = cfa(&row, &regs, &image, &Live)?;
    Ok((Context { regs, entry, row, cfa }, image))
}

/// The two phases (1.3). `target`: the handler's frame, once the first phase has found it. Comes back only when something is wrong.
fn clean(exc: *mut Exception, mut regs: Regs, target: u64) -> c_int {
    // SAFETY: `exc` is the exception the caller threw; it stays until it is caught.
    let class = unsafe { (*exc).class };
    let mut last = None;
    loop {
        let Ok((mut c, image)) = read(regs, &mut last) else { return FATAL_2 };
        let here = c.cfa == target;
        if c.cfa > target && !c.entry.signal && !regs.exact {
            return FATAL_2; // past where it was to land: phase 2 did not find what phase 1 did
        }
        if c.entry.personality != 0 {
            let what = CLEANUP | if here { HANDLER } else { 0 };
            match call(c.entry.personality)(1, what, class, exc, &mut c) {
                GO_ON if !here => {}
                INSTALL => return land(&c, &image),
                _ => return FATAL_2,
            }
        } else if here {
            return FATAL_2;
        }
        match up(&c.entry, &c.row, &regs, &image, &Live) {
            Ok(Some(next)) => regs = next,
            _ => return FATAL_2,
        }
    }
}

fn forced(exc: *mut Exception, mut regs: Regs) -> c_int {
    // SAFETY: as in `clean`; `stop` was written by `_Unwind_ForcedUnwind` from a function pointer.
    let (class, stop, word) = unsafe { ((*exc).class, core::mem::transmute::<usize, Stop>((*exc).stop), (*exc).word as *mut c_void) };
    let mut last = None;
    loop {
        let Ok((mut c, image)) = read(regs, &mut last) else { return FATAL_2 };
        if stop(1, FORCED | CLEANUP, class, exc, &mut c, word) != NO_REASON {
            return FATAL_2;
        }
        if c.entry.personality != 0 {
            match call(c.entry.personality)(1, FORCED | CLEANUP, class, exc, &mut c) {
                GO_ON => {}
                INSTALL => return land(&c, &image),
                _ => return FATAL_2,
            }
        }
        match up(&c.entry, &c.row, &regs, &image, &Live) {
            Ok(Some(next)) => regs = next,
            Ok(None) => {
                // "with a NULL stack pointer in the context"
                c.cfa = 0;
                c.regs.r[SP] = 0;
                stop(1, FORCED | CLEANUP | LAST, class, exc, &mut c, word);
                return END;
            }
            Err(_) => return FATAL_2,
        }
    }
}

fn call(at: usize) -> Personality {
    // SAFETY: the address the compiler wrote in the frame table for this function's language.
    unsafe { core::mem::transmute(at) }
}

/// Goes on at the landing pad the personality routine chose; its registers were set in the context.
fn land(c: &Context, image: &Image) -> c_int {
    // Only into code of the same program: an address made up by a broken table is not jumped to.
    if !image.runs(c.regs.ip) {
        return FATAL_2;
    }
    let mut r = c.regs.r;
    r[SP] = r[SP].wrapping_add(c.row.args);
    // SAFETY: the registers of a function still on the stack, above all that runs now.
    unsafe { put_back(&r, c.regs.ip) }
}

/// The callee-saved registers, the two a landing pad is given (rax, rdx) and the stack pointer; then there.
#[unsafe(naked)]
unsafe extern "C" fn put_back(regs: *const [u64; REGS], ip: usize) -> ! {
    naked_asm!(
        "mov rax, [rdi]",
        "mov rdx, [rdi + 8]",
        "mov rbx, [rdi + 24]",
        "mov rbp, [rdi + 48]",
        "mov r12, [rdi + 96]",
        "mov r13, [rdi + 104]",
        "mov r14, [rdi + 112]",
        "mov r15, [rdi + 120]",
        "mov rsp, [rdi + 56]",
        "jmp rsi",
    )
}

/// A call whose caller's registers are wanted: they are written on the stack as `[u64; REGS]`, and the Rust side is given them
/// in the argument register named. It may come back.
macro_rules! with_registers {
    ($($name:ident($($a:ident: $t:ty),*) => $to:ident, $reg:literal;)*) => { $(
        #[unsafe(naked)]
        #[cfg_attr(phai_exports, no_mangle)]
        pub unsafe extern "C" fn $name($($a: $t),*) -> c_int {
            naked_asm!(
                "sub rsp, 136",
                "mov qword ptr [rsp], 0",
                "mov qword ptr [rsp + 8], 0",
                "mov qword ptr [rsp + 16], 0",
                "mov [rsp + 24], rbx",
                "mov qword ptr [rsp + 32], 0",
                "mov qword ptr [rsp + 40], 0",
                "mov [rsp + 48], rbp",
                "lea rax, [rsp + 144]",
                "mov [rsp + 56], rax",
                "mov qword ptr [rsp + 64], 0",
                "mov qword ptr [rsp + 72], 0",
                "mov qword ptr [rsp + 80], 0",
                "mov qword ptr [rsp + 88], 0",
                "mov [rsp + 96], r12",
                "mov [rsp + 104], r13",
                "mov [rsp + 112], r14",
                "mov [rsp + 120], r15",
                "mov rax, [rsp + 136]",
                "mov [rsp + 128], rax",
                concat!("mov ", $reg, ", rsp"),
                "call {}",
                "add rsp, 136",
                "ret",
                sym $to,
            )
        }
    )* };
}

with_registers! {
    _Unwind_RaiseException(exc: *mut Exception) => raise, "rsi";
    _Unwind_Resume(exc: *mut Exception) => resume, "rsi";
    _Unwind_Resume_or_Rethrow(exc: *mut Exception) => rethrow, "rsi";
    _Unwind_ForcedUnwind(exc: *mut Exception, stop: Stop, word: *mut c_void) => force, "rcx";
    _Unwind_Backtrace(f: Trace, word: *mut c_void) => trace, "rdx";
}

fn taken(r: &[u64; REGS]) -> Regs {
    Regs { r: *r, ip: r[16] as usize, exact: false }
}

unsafe extern "C" fn raise(exc: *mut Exception, r: &[u64; REGS]) -> c_int {
    (*exc).stop = 0;
    (*exc).word = 0;
    let begin = taken(r);
    let mut regs = begin;
    // the first phase: who catches it? Nothing is changed.
    let mut last = None;
    loop {
        let (mut c, image) = match read(regs, &mut last) {
            Ok(v) => v,
            Err(Wrong::NotCovered) => return END,
            Err(Wrong::Bad) => return FATAL_1,
        };
        if c.entry.personality != 0 {
            match call(c.entry.personality)(1, SEARCH, (*exc).class, exc, &mut c) {
                GO_ON => {}
                HANDLER_FOUND => {
                    (*exc).word = c.cfa as usize;
                    return clean(exc, begin, c.cfa);
                }
                _ => return FATAL_1,
            }
        }
        match up(&c.entry, &c.row, &regs, &image, &Live) {
            Ok(Some(next)) => regs = next,
            Ok(None) => return END,
            Err(_) => return FATAL_1,
        }
    }
}

/// Called by a landing pad that cleaned up and does not catch. "_Unwind_Resume will never return."
unsafe extern "C" fn resume(exc: *mut Exception, r: &[u64; REGS]) -> c_int {
    if (*exc).stop != 0 {
        forced(exc, taken(r));
    } else {
        clean(exc, taken(r), (*exc).word as u64);
    }
    end()
}

unsafe extern "C" fn rethrow(exc: *mut Exception, r: &[u64; REGS]) -> c_int {
    if (*exc).stop != 0 {
        forced(exc, taken(r))
    } else {
        raise(exc, r)
    }
}

unsafe extern "C" fn force(exc: *mut Exception, stop: Stop, word: *mut c_void, r: &[u64; REGS]) -> c_int {
    (*exc).stop = stop as usize;
    (*exc).word = word as usize;
    forced(exc, taken(r))
}

/// Not in the Itanium ABI's text; LSB Core 5.0, 11.8 "_Unwind_Backtrace".
unsafe extern "C" fn trace(f: Trace, word: *mut c_void, r: &[u64; REGS]) -> c_int {
    let mut regs = taken(r);
    let mut last = None;
    loop {
        let (mut c, image) = match read(regs, &mut last) {
            Ok(v) => v,
            Err(Wrong::NotCovered) => return END,
            Err(Wrong::Bad) => return FATAL_1,
        };
        if f(&mut c, word) != NO_REASON {
            return FATAL_1;
        }
        match up(&c.entry, &c.row, &regs, &image, &Live) {
            Ok(Some(next)) => regs = next,
            Ok(None) => return END,
            Err(_) => return FATAL_1,
        }
    }
}

/// The program can go nowhere from here: SIGABRT, as abort(3) does, and if it is caught, the end all the same.
pub fn end() -> ! {
    // SAFETY: getpid(2), gettid(2), tgkill(2), exit_group(2) touch no memory.
    unsafe {
        let call = |n: usize, a: usize, b: usize, c: usize| -> usize {
            let r;
            asm!("syscall", inlateout("rax") n => r, in("rdi") a, in("rsi") b, in("rdx") c, lateout("rcx") _, lateout("r11") _, options(nostack));
            r
        };
        let (pid, tid) = (call(39, 0, 0, 0), call(186, 0, 0, 0));
        call(234, pid, tid, 6);
        loop {
            call(231, 134, 0, 0);
        }
    }
}

// ---- 1.4, 1.5 and LSB Core 5.0's few beside them

macro_rules! exports {
    ($($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),*) $(-> $r:ty)? $b:block)*) => { $(
        $(#[$m])*
        /// # Safety
        /// The pointers are those the unwinder or the language gave.
        #[cfg_attr(phai_exports, no_mangle)]
        pub unsafe extern "C" fn $name($($a: $t),*) $(-> $r)? $b
    )* };
}

exports! {
    fn _Unwind_DeleteException(exc: *mut Exception) {
        if let Some(f) = (*exc).cleanup {
            f(1, exc); // _URC_FOREIGN_EXCEPTION_CAUGHT
        }
    }
    fn _Unwind_GetGR(c: *mut Context, n: c_int) -> usize {
        (*c).regs.r.get(n as usize).copied().unwrap_or(0) as usize
    }
    fn _Unwind_SetGR(c: *mut Context, n: c_int, v: usize) {
        if let Some(r) = (*c).regs.r.get_mut(n as usize) {
            *r = v as u64;
        }
    }
    fn _Unwind_GetIP(c: *mut Context) -> usize {
        (*c).regs.ip
    }
    /// `before`: whether the address is the instruction itself, not the one after a call.
    fn _Unwind_GetIPInfo(c: *mut Context, before: *mut c_int) -> usize {
        *before = c_int::from((*c).regs.exact);
        (*c).regs.ip
    }
    fn _Unwind_SetIP(c: *mut Context, v: usize) {
        (*c).regs.ip = v;
    }
    fn _Unwind_GetCFA(c: *mut Context) -> usize {
        // "the value of the stack pointer" of this frame, as GCC's and LLVM's give it to a backtrace
        (*c).regs.r[SP] as usize
    }
    fn _Unwind_GetLanguageSpecificData(c: *mut Context) -> usize {
        (*c).entry.lsda
    }
    fn _Unwind_GetRegionStart(c: *mut Context) -> usize {
        (*c).entry.start
    }
    /// Pointers counted from the text or the data segment are used on no 64-bit Linux.
    fn _Unwind_GetTextRelBase(_c: *mut Context) -> usize {
        0
    }
    fn _Unwind_GetDataRelBase(_c: *mut Context) -> usize {
        0
    }
    fn _Unwind_FindEnclosingFunction(pc: *mut c_void) -> *mut c_void {
        let pc = (pc as usize).wrapping_sub(1);
        match Image::of(pc).and_then(|i| find(i.hdr, pc, &i).ok()) {
            Some(e) => e.start as *mut c_void,
            None => core::ptr::null_mut(),
        }
    }
}
