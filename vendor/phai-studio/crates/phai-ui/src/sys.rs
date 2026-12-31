//! What the system gives every Phai program, whatever its forms are (Win32 or drawn), on Windows and on
//! Linux: one name for each, from the list in docs/events.md. What a system cannot give yet says so
//! (`false`), never pretends.

/// Keeps the screen on and the computer awake while `on` (a video, slides, a long copy), as the
/// system's own players do; `false` lets it sleep as set again. Windows: SetThreadExecutionState
/// (ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED), for the thread that asks - the
/// window's. Linux: Wayland's idle-inhibit for the program's window, which the window's loop asks for
/// (drawn/mod.rs) and which holds while the window can be seen; `false` with a compositor that has none.
pub fn keep_awake(on: bool) -> bool {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetThreadExecutionState(flags: u32) -> u32;
        }
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        let flags = if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
        unsafe { SetThreadExecutionState(flags) != 0 }
    }
    #[cfg(not(windows))]
    {
        use std::sync::atomic::Ordering;
        AWAKE.store(on, Ordering::Relaxed);
        CAN_KEEP_AWAKE.load(Ordering::Relaxed)
    }
}

/// What [`keep_awake`] was last told, for the window's loop.
#[cfg(not(windows))]
pub(crate) static AWAKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The compositor has zwp_idle_inhibit_manager_v1.
#[cfg(not(windows))]
pub(crate) static CAN_KEEP_AWAKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the desktop takes a film's pictures as the decoder makes them ([`crate::drawn::film::Film`]); known once the window is open.
/// Windows: not yet, `false`.
pub fn shows_films() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        SHOWS_FILMS.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The compositor said wl_shm.format.nv12, and has subsurfaces and viewports.
#[cfg(not(windows))]
pub(crate) static SHOWS_FILMS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Window `hwnd` (Windows' HWND as a number) told whenever anything is copied anywhere
/// (`on`), or no longer: Windows' AddClipboardFormatListener, then WM_CLIPBOARDUPDATE (0x031D) to
/// the window - a "Paste" button made usable at once. True when the system did it; Linux (Wayland's
/// data device): not yet, `false`.
pub fn listen_to_clipboard(hwnd: isize, on: bool) -> bool {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn AddClipboardFormatListener(hwnd: isize) -> i32;
            fn RemoveClipboardFormatListener(hwnd: isize) -> i32;
        }
        unsafe { (if on { AddClipboardFormatListener(hwnd) } else { RemoveClipboardFormatListener(hwnd) }) != 0 }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, on);
        false
    }
}

/// Windows' message to a window that [`listen_to_clipboard`]s: something was copied.
pub const WM_CLIPBOARDUPDATE: u32 = 0x031D;

/// One copy of the program at a time (a browser, a mail program): call before the window opens.
/// True: this is the first - go on; a drawn form's window then hears the others itself
/// (`Program::another_instance`), a Win32 form calls [`listen_for_others`] with its window. False:
/// the first is running and has been given `args` and brought to the front - this copy ends.
/// `app_id` names the program (as `drawn::run`'s). If the first does not answer within 2 s (hung,
/// or still starting), true: better two than none. Linux (xdg-activation): not yet, always true.
pub fn single_instance(app_id: &str, args: &[String]) -> bool {
    #[cfg(windows)]
    {
        one::first_or_hand(app_id, args)
    }
    #[cfg(not(windows))]
    {
        let _ = (app_id, args);
        true
    }
}

/// The first copy's window (Windows' HWND as a number) told of the others: brought to the front
/// (restored when minimized), their arguments kept for [`others`], and the message
/// [`WM_ANOTHER`] posted to it. Only after [`single_instance`] said true; false otherwise.
pub fn listen_for_others(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        one::listen(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

/// The arguments each later copy gave, oldest first, taken (at most the last 64 are kept).
pub fn others() -> Vec<Vec<String>> {
    std::mem::take(&mut *OTHERS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Posted to the window of [`listen_for_others`] when another copy has handed over.
pub const WM_ANOTHER: u32 = 0x8000 + 0x50;

static OTHERS: std::sync::Mutex<Vec<Vec<String>>> = std::sync::Mutex::new(Vec::new());

/// Tests that press a pen on the screen take turns for all of their run (each one's window could lie
/// over the other's spot).
/// Tests that put things on the person's clipboard take turns.
#[cfg(all(test, windows))]
pub(crate) static ONE_CLIPBOARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(test, windows))]
pub(crate) static ONE_PEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Tests of one copy at a time take turns: the first copy's name is one for the whole process.
#[cfg(all(test, windows))]
pub(crate) static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Arguments as WM_COPYDATA carries them: UTF-8, each ended by a NUL.
#[cfg_attr(not(windows), allow(dead_code))]
fn pack_args(args: &[String]) -> Vec<u8> {
    let mut b = Vec::new();
    for a in args {
        b.extend(a.replace('\0', "").as_bytes());
        b.push(0);
    }
    b
}

#[cfg_attr(not(windows), allow(dead_code))]
fn unpack_args(b: &[u8]) -> Vec<String> {
    if b.is_empty() {
        return Vec::new();
    }
    let b = b.strip_suffix(&[0]).unwrap_or(b);
    b.split(|&c| c == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect()
}

#[cfg(windows)]
mod one {
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Mutex;

    /// The first copy's name (its mutex's and its listening window's), once it is the first.
    static NAME: Mutex<Option<Vec<u16>>> = Mutex::new(None);
    static MAIN: AtomicIsize = AtomicIsize::new(0);
    /// WM_COPYDATA's mark of ours ("PHAI").
    const MARK: usize = 0x5048_4149;
    /// More than this is not arguments.
    const MOST: usize = 1 << 20;

    #[repr(C)]
    struct CopyData {
        mark: usize,
        n: u32,
        data: *const u8,
    }
    #[repr(C)]
    struct WndClass {
        size: u32,
        style: u32,
        proc_: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
        cls: i32,
        wnd: i32,
        inst: isize,
        icon: isize,
        cursor: isize,
        bg: isize,
        menu: *const u16,
        name: *const u16,
        small: isize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attr: *const std::ffi::c_void, own: i32, name: *const u16) -> isize;
        fn GetLastError() -> u32;
        fn GetModuleHandleW(name: *const u16) -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowExW(parent: isize, after: isize, class: *const u16, title: *const u16) -> isize;
        fn SendMessageTimeoutW(h: isize, m: u32, w: usize, l: isize, flags: u32, ms: u32, out: *mut usize) -> isize;
        fn GetWindowThreadProcessId(h: isize, pid: *mut u32) -> u32;
        fn AllowSetForegroundWindow(pid: u32) -> i32;
        fn RegisterClassExW(c: *const WndClass) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, inst: isize, p: *mut std::ffi::c_void) -> isize;
        fn DefWindowProcW(h: isize, m: u32, w: usize, l: isize) -> isize;
        fn IsIconic(h: isize) -> i32;
        fn ShowWindow(h: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(h: isize) -> i32;
        fn PostMessageW(h: isize, m: u32, w: usize, l: isize) -> i32;
    }
    const HWND_MESSAGE: isize = -3;
    const WM_COPYDATA: u32 = 0x004A;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn class() -> Vec<u16> {
        wide("PhaiOneInstance")
    }

    pub fn first_or_hand(app_id: &str, args: &[String]) -> bool {
        // a mutex name has no backslash; the same for every user's own session (Local\)
        let id: String = app_id.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
        let name = wide(&format!("Local\\phai-one-{id}"));
        let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let another = h != 0 && unsafe { GetLastError() } == 183; // ERROR_ALREADY_EXISTS
        if h == 0 {
            return true;
        }
        if !another {
            // kept open while the program runs: Windows closes it when the process ends
            *NAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(name);
            return true;
        }
        let data = super::pack_args(args);
        if data.len() > MOST {
            return true;
        }
        let (cls, title) = (class(), name);
        for _ in 0..40 {
            let w = unsafe { FindWindowExW(HWND_MESSAGE, 0, cls.as_ptr(), title.as_ptr()) };
            if w != 0 {
                let mut pid = 0;
                unsafe {
                    GetWindowThreadProcessId(w, &mut pid);
                    // this copy was started by the person: it may let the first come forward
                    AllowSetForegroundWindow(pid);
                }
                let cd = CopyData { mark: MARK, n: data.len() as u32, data: data.as_ptr() };
                let mut answer = 0usize;
                // SMTO_ABORTIFHUNG
                let sent = unsafe { SendMessageTimeoutW(w, WM_COPYDATA, 0, &cd as *const CopyData as isize, 0x0002, 2000, &mut answer) };
                return !(sent != 0 && answer == 1);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        true
    }

    pub fn listen(main: isize) -> bool {
        let Some(name) = NAME.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
        MAIN.store(main, Ordering::SeqCst);
        let cls = class();
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let wc = WndClass { size: std::mem::size_of::<WndClass>() as u32, style: 0, proc_: proc_, cls: 0, wnd: 0, inst, icon: 0, cursor: 0, bg: 0, menu: std::ptr::null(), name: cls.as_ptr(), small: 0 };
            // a second call finds it registered: fine
            RegisterClassExW(&wc);
            CreateWindowExW(0, cls.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, 0, inst, std::ptr::null_mut()) != 0
        }
    }

    unsafe extern "system" fn proc_(h: isize, m: u32, w: usize, l: isize) -> isize {
        if m == WM_COPYDATA && l != 0 {
            let cd = unsafe { &*(l as *const CopyData) };
            if cd.mark != MARK || cd.n as usize > MOST || (cd.n > 0 && cd.data.is_null()) {
                return 0;
            }
            let bytes = if cd.n == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(cd.data, cd.n as usize) } };
            {
                let mut o = super::OTHERS.lock().unwrap_or_else(|e| e.into_inner());
                // a burst of launches keeps only the last 64: nothing grows without end
                if o.len() >= 64 {
                    o.remove(0);
                }
                o.push(super::unpack_args(bytes));
            }
            let main = MAIN.load(Ordering::SeqCst);
            if main != 0 {
                unsafe {
                    if IsIconic(main) != 0 {
                        ShowWindow(main, 9); // SW_RESTORE
                    }
                    SetForegroundWindow(main);
                    PostMessageW(main, super::WM_ANOTHER, 0, 0);
                }
            }
            return 1;
        }
        unsafe { DefWindowProcW(h, m, w, l) }
    }
}

/// A pen on a tablet or a pen screen, as it is now: how hard it presses, how it leans, which
/// end touches. Windows also makes mouse messages of a pen, so a program that knows nothing of
/// pens still works; one that draws reads this beside the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pen {
    /// 0 (not touching) to 1 (as hard as it goes); None when the pen cannot tell.
    pub pressure: Option<f32>,
    /// Leaning left (-) or right (+), and away (-) or towards the person (+), -90 to 90 degrees;
    /// None when the pen cannot tell.
    pub tilt: Option<(i32, i32)>,
    /// The eraser end touches (or the pen is turned over).
    pub eraser: bool,
    /// The button on its side is held.
    pub barrel: bool,
    /// Touching the screen, not only over it.
    pub touching: bool,
}

/// Windows' pointer `id` read as a pen (GetPointerPenInfo); None when it is not a pen.
#[cfg(windows)]
pub fn pen_of_pointer(id: u32) -> Option<Pen> {
    #[link(name = "user32")]
    extern "system" {
        fn GetPointerPenInfo(id: u32, info: *mut u8) -> i32;
    }
    // POINTER_PEN_INFO: 120 bytes, 8-aligned
    let mut buf = [0u64; 15];
    let got = unsafe { GetPointerPenInfo(id, buf.as_mut_ptr() as *mut u8) };
    if got == 0 {
        return None;
    }
    let bytes: Vec<u8> = buf.iter().flat_map(|v| v.to_le_bytes()).collect();
    pen_from_info(&bytes)
}

/// POINTER_PEN_INFO's bytes read: the pointer's flags at 12 (INCONTACT 0x4), the pen's flags at 96
/// (BARREL 1, INVERTED 2, ERASER 4), its mask at 100 (PRESSURE 1, TILT_X 4, TILT_Y 8), pressure
/// (0-1024) at 104, tilt x and y at 112 and 116. Short or odd values are taken as unknown.
pub fn pen_from_info(b: &[u8]) -> Option<Pen> {
    if b.len() < 120 {
        return None;
    }
    let u = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (pointer_flags, pen_flags, mask) = (u(12), u(96), u(100));
    let pressure = (mask & 1 != 0).then(|| (u(104).min(1024) as f32) / 1024.0);
    let tilt = (mask & 0xC != 0).then(|| ((u(112) as i32).clamp(-90, 90), (u(116) as i32).clamp(-90, 90)));
    Some(Pen { pressure, tilt, eraser: pen_flags & 0x6 != 0, barrel: pen_flags & 1 != 0, touching: pointer_flags & 0x4 != 0 })
}

/// A pen Windows makes for a test (CreateSyntheticPointerDevice, Windows 10 1809 and later):
/// pressed at (`x`, `y`) on the screen with `pressure` (0-1024), leaning (-30, 20), then lifted.
/// The real pointer moves there. False when Windows cannot make one. `eraser`: Windows takes it
/// but gives the window neither the eraser nor the pressure back (tried 2026-12-13, Windows 11).
#[cfg(all(windows, test))]
pub(crate) fn press_a_pen(x: i32, y: i32, pressure: u32, eraser: bool, between: &mut dyn FnMut()) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn CreateSyntheticPointerDevice(kind: u32, most: u32, feedback: u32) -> isize;
        fn InjectSyntheticPointerInput(dev: isize, info: *const u8, n: u32) -> i32;
        fn DestroySyntheticPointerDevice(dev: isize);
    }
    let dev = unsafe { CreateSyntheticPointerDevice(3, 1, 1) }; // PT_PEN, one, POINTER_FEEDBACK_DEFAULT
    if dev == 0 {
        return false;
    }
    // POINTER_TYPE_INFO: its type, then POINTER_PEN_INFO at 8 (152 bytes in all)
    let send = |flags: u32, pressure: u32| {
        let mut b = [0u64; 19];
        let p = b.as_mut_ptr() as *mut u8;
        let put = |i: usize, v: u32| unsafe { std::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), p.add(8 + i), 4) };
        unsafe { std::ptr::copy_nonoverlapping(3u32.to_le_bytes().as_ptr(), p, 4) };
        put(0, 3); // pointerType PT_PEN
        put(12, flags);
        put(32, x as u32);
        put(36, y as u32);
        // the eraser end: the pen turned over (INVERTED) and its eraser touching (ERASER)
        put(96, if eraser { 0x2 | 0x4 } else { 0 });
        put(100, 0x1 | 0x4 | 0x8);
        put(104, pressure);
        put(112, (-30i32) as u32);
        put(116, 20);
        unsafe { InjectSyntheticPointerInput(dev, p, 1) != 0 }
    };
    // INRANGE 0x2, INCONTACT 0x4, FIRSTBUTTON 0x10, DOWN 0x10000, UPDATE 0x20000, UP 0x40000
    let mut ok = send(0x2 | 0x20000, 0);
    between();
    ok &= send(0x2 | 0x4 | 0x10 | 0x10000, pressure);
    between();
    ok &= send(0x2 | 0x4 | 0x10 | 0x20000, pressure);
    between();
    ok &= send(0x2 | 0x40000, 0);
    between();
    unsafe { DestroySyntheticPointerDevice(dev) };
    ok
}

/// A picture: `w` x `h`, four bytes a pixel (red, green, blue, how opaque), rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// The picture on the clipboard, if it holds one (Windows' CF_DIB, which Windows also makes from
/// any other picture a program put there - a screenshot, a browser's copied image). Linux: not
/// yet, None.
pub fn clipboard_picture() -> Option<Picture> {
    #[cfg(windows)]
    {
        use win_clip::*;
        unsafe {
            if OpenClipboard(0) == 0 {
                return None;
            }
            let h = GetClipboardData(8); // CF_DIB
            let mut out = None;
            if h != 0 {
                let p = GlobalLock(h) as *const u8;
                if !p.is_null() {
                    out = dib_to_picture(std::slice::from_raw_parts(p, GlobalSize(h)));
                    GlobalUnlock(h);
                }
            }
            CloseClipboard();
            out
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Puts `pic` on the clipboard, for Ctrl+V in any program that takes pictures (CF_DIB, 32 bits a
/// pixel). False when it is not a picture (no pixels, or its bytes not w x h x 4) or the clipboard
/// is held by another program. Linux: not yet, false.
pub fn set_clipboard_picture(pic: &Picture) -> bool {
    #[cfg(windows)]
    {
        use win_clip::*;
        let Some(dib) = picture_to_dib(pic) else { return false };
        unsafe {
            if OpenClipboard(0) == 0 {
                return false;
            }
            EmptyClipboard();
            let h = GlobalAlloc(0x0002, dib.len());
            let p = if h != 0 { GlobalLock(h) as *mut u8 } else { std::ptr::null_mut() };
            let ok = !p.is_null() && {
                std::ptr::copy_nonoverlapping(dib.as_ptr(), p, dib.len());
                GlobalUnlock(h);
                SetClipboardData(8, h) != 0
            };
            CloseClipboard();
            ok
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pic;
        false
    }
}

/// A picture as a DIB (BITMAPINFOHEADER, 32 bits a pixel BGRA, rows from the bottom).
pub fn picture_to_dib(pic: &Picture) -> Option<Vec<u8>> {
    let n = pic.w.checked_mul(pic.h)?.checked_mul(4)?;
    if pic.w == 0 || pic.h == 0 || pic.rgba.len() != n || pic.w > i32::MAX as usize || pic.h > i32::MAX as usize {
        return None;
    }
    let mut d = Vec::with_capacity(40 + n);
    d.extend(40u32.to_le_bytes());
    d.extend((pic.w as i32).to_le_bytes());
    d.extend((pic.h as i32).to_le_bytes());
    d.extend(1u16.to_le_bytes());
    d.extend(32u16.to_le_bytes());
    d.extend([0u8; 4]); // BI_RGB
    d.extend((n as u32).to_le_bytes());
    d.extend([0u8; 16]);
    for row in pic.rgba.chunks_exact(pic.w * 4).rev() {
        for p in row.chunks_exact(4) {
            d.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    Some(d)
}

/// A DIB read (BITMAPINFOHEADER or its V4/V5: 24 or 32 bits a pixel, BI_RGB or BI_BITFIELDS, rows
/// from the bottom or the top). None for what it cannot be (palettes, compressed, short of its own
/// pixels, sizes past 2^28 pixels). 32 bits with no pixel opaque at all is taken as opaque (most
/// programs leave that byte 0).
pub fn dib_to_picture(d: &[u8]) -> Option<Picture> {
    let u32_at = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let head = u32_at(0)? as usize;
    if head < 40 || head > d.len() {
        return None;
    }
    let w = u32_at(4)? as i32;
    let raw_h = u32_at(8)? as i32;
    let bits = u16::from_le_bytes([d[14], d[15]]);
    let compression = u32_at(16)?;
    let (w, h, top_down) = (w.unsigned_abs() as usize, raw_h.unsigned_abs() as usize, raw_h < 0);
    if w == 0 || h == 0 || w.checked_mul(h)? > 1 << 28 || !matches!(bits, 24 | 32) {
        return None;
    }
    // where each colour lives in a pixel: BI_RGB's own, or BI_BITFIELDS' masks (after a plain
    // header, or inside a V4/V5 one)
    let (masks, after) = match compression {
        0 => ([0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, if bits == 32 { 0xFF00_0000 } else { 0 }], head),
        3 if bits == 32 => {
            let at = 40;
            let m = [u32_at(at)?, u32_at(at + 4)?, u32_at(at + 8)?, if head >= 56 { u32_at(at + 12)? } else { 0 }];
            (m, if head == 40 { 52 } else { head })
        }
        _ => return None,
    };
    let row = (w * bits as usize / 8).div_ceil(4) * 4;
    let pixels = d.get(after..after.checked_add(row.checked_mul(h)?)?)?;
    let take = |v: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 255;
        }
        let shift = mask.trailing_zeros();
        let width = (mask >> shift).count_ones().min(8);
        (((v & mask) >> shift) << (8 - width)) as u8
    };
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let src = if top_down { y } else { h - 1 - y };
        let line = &pixels[src * row..src * row + row];
        for x in 0..w {
            let v = if bits == 32 {
                u32::from_le_bytes([line[x * 4], line[x * 4 + 1], line[x * 4 + 2], line[x * 4 + 3]])
            } else {
                u32::from_le_bytes([line[x * 3], line[x * 3 + 1], line[x * 3 + 2], 0])
            };
            rgba.extend([take(v, masks[0]), take(v, masks[1]), take(v, masks[2]), take(v, masks[3])]);
        }
    }
    if masks[3] != 0 && rgba.chunks_exact(4).all(|p| p[3] == 0) {
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
    }
    Some(Picture { w, h, rgba })
}

/// Files on the clipboard (copied or cut in File Explorer, or by [`set_clipboard_files`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFiles {
    pub files: Vec<std::path::PathBuf>,
    /// Cut, not copied: pasting moves them (Explorer's "Preferred DropEffect" says move).
    pub cut: bool,
}

/// The files on the clipboard, if it holds files (Windows' CF_HDROP; C#'s
/// `Clipboard.GetFileDropList()`). Linux (Wayland's data device, text/uri-list): not yet, None.
pub fn clipboard_files() -> Option<ClipboardFiles> {
    #[cfg(windows)]
    {
        use win_clip::*;
        unsafe {
            if OpenClipboard(0) == 0 {
                return None;
            }
            let h = GetClipboardData(CF_HDROP);
            let mut files = Vec::new();
            if h != 0 {
                let n = DragQueryFileW(h, 0xFFFF_FFFF, std::ptr::null_mut(), 0);
                for i in 0..n {
                    let len = DragQueryFileW(h, i, std::ptr::null_mut(), 0);
                    let mut buf = vec![0u16; len as usize + 1];
                    let got = DragQueryFileW(h, i, buf.as_mut_ptr(), buf.len() as u32);
                    buf.truncate(got as usize);
                    use std::os::windows::ffi::OsStringExt;
                    files.push(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf)));
                }
            }
            let mut cut = false;
            let effect = GetClipboardData(drop_effect());
            if effect != 0 {
                let p = GlobalLock(effect) as *const u32;
                if !p.is_null() && GlobalSize(effect) >= 4 {
                    cut = *p & 2 != 0; // DROPEFFECT_MOVE
                }
                if !p.is_null() {
                    GlobalUnlock(effect);
                }
            }
            CloseClipboard();
            (h != 0).then_some(ClipboardFiles { files, cut })
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Puts `files` on the clipboard, for Ctrl+V in File Explorer or any program that takes files
/// (CF_HDROP, and "Preferred DropEffect": move when `cut`, else copy; C#'s
/// `Clipboard.SetFileDropList`). False and the clipboard left alone when there are none, a path
/// cannot be one (a NUL in it), or the clipboard is held by another program. Linux: not yet, false.
pub fn set_clipboard_files(files: &[std::path::PathBuf], cut: bool) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use win_clip::*;
        if files.is_empty() {
            return false;
        }
        // DROPFILES (offset of the names 20, a point, not non-client, wide), then each name and a
        // NUL, and a NUL after the last
        let mut words: Vec<u16> = Vec::new();
        for f in files {
            let w: Vec<u16> = f.as_os_str().encode_wide().collect();
            if w.is_empty() || w.contains(&0) {
                return false;
            }
            words.extend(w);
            words.push(0);
        }
        words.push(0);
        let mut bytes = Vec::with_capacity(20 + words.len() * 2);
        for v in [20u32, 0, 0, 0, 1] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        let effect = (if cut { 2u32 } else { 1u32 }).to_le_bytes();
        unsafe {
            if OpenClipboard(0) == 0 {
                return false;
            }
            EmptyClipboard();
            let mut ok = true;
            for (format, data) in [(CF_HDROP, &bytes[..]), (drop_effect(), &effect[..])] {
                // GMEM_MOVEABLE: the clipboard owns it once set
                let h = GlobalAlloc(0x0002, data.len());
                let p = if h != 0 { GlobalLock(h) as *mut u8 } else { std::ptr::null_mut() };
                if p.is_null() {
                    ok = false;
                    continue;
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                GlobalUnlock(h);
                ok &= SetClipboardData(format, h) != 0;
            }
            CloseClipboard();
            ok
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (files, cut);
        false
    }
}

#[cfg(windows)]
mod win_clip {
    pub const CF_HDROP: u32 = 15;
    /// Explorer's format that says whether files on the clipboard were cut or copied.
    pub fn drop_effect() -> u32 {
        let name: Vec<u16> = "Preferred DropEffect".encode_utf16().chain([0]).collect();
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }
    #[link(name = "user32")]
    extern "system" {
        pub fn OpenClipboard(h: isize) -> i32;
        pub fn CloseClipboard() -> i32;
        pub fn EmptyClipboard() -> i32;
        pub fn GetClipboardData(format: u32) -> isize;
        pub fn SetClipboardData(format: u32, h: isize) -> isize;
        pub fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GlobalAlloc(flags: u32, n: usize) -> isize;
        pub fn GlobalLock(h: isize) -> *mut std::ffi::c_void;
        pub fn GlobalUnlock(h: isize) -> i32;
        pub fn GlobalSize(h: isize) -> usize;
    }
    #[link(name = "shell32")]
    extern "system" {
        pub fn DragQueryFileW(drop: isize, i: u32, buf: *mut u16, n: u32) -> u32;
    }
}

/// Whether the system shows animations: false when the person turned them off (Windows: Settings >
/// Accessibility > Visual effects > Animation effects, SPI_GETCLIENTAREAANIMATION) - then what
/// springs or slides goes straight to where it ends. Asked again when the settings change. Linux
/// (the desktop portal's reduce-motion): not yet, `true`.
pub fn motion_on() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn SystemParametersInfoW(action: u32, param: u32, pv: *mut std::ffi::c_void, ini: u32) -> i32;
        }
        const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
        let mut on: i32 = 1;
        // a system that cannot say: animations on, as Windows' own default
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as *mut _, 0) };
        on != 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// How soon a second click must follow the first to be a double click, as the person set it
/// (Windows: GetDoubleClickTime, 200 to 900 ms in its settings). Linux: 450 ms (GNOME's and KDE's
/// own 400-500).
pub fn double_click_time() -> std::time::Duration {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn GetDoubleClickTime() -> u32;
        }
        // kept to what a person can do: never 0 (no double clicks), never seconds
        let ms = unsafe { GetDoubleClickTime() }.clamp(100, 5000);
        std::time::Duration::from_millis(ms as u64)
    }
    #[cfg(not(windows))]
    {
        std::time::Duration::from_millis(450)
    }
}

/// Windows' message when the power changes, and its word that the computer woke from sleep by itself
/// or by a person (PBT_APMRESUMEAUTOMATIC: sent on every wake).
pub const WM_POWERBROADCAST: u32 = 0x0218;
pub const PBT_APMRESUMEAUTOMATIC: usize = 0x12;

/// A command the system gives a program, whatever pressed it: the mouse's side buttons (back and
/// forward, Windows sends them as these), a keyboard's browser keys. Phai Browser's batch 1 of
/// Windows' functions (the owner, 2026-12-10: "function ต่างๆ บน windows ... ตอบรับหมดไหม").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    Back,
    Forward,
    Refresh,
    Stop,
    Search,
    Favorites,
    Home,
    /// A keyboard's media keys: for what plays in the program (a page's video or song).
    PlayPause,
    Play,
    Pause,
    MediaStop,
    NextTrack,
    PreviousTrack,
}

impl AppCommand {
    /// Windows' APPCOMMAND_BROWSER_* number (1 to 7) as a command; None for any other.
    pub fn from_windows(n: u32) -> Option<AppCommand> {
        use AppCommand::*;
        Some(match n {
            1 => Back,
            2 => Forward,
            3 => Refresh,
            4 => Stop,
            5 => Search,
            6 => Favorites,
            7 => Home,
            11 => NextTrack,
            12 => PreviousTrack,
            13 => MediaStop,
            14 => PlayPause,
            46 => Play,
            47 => Pause,
            _ => return None,
        })
    }

    /// Linux's evdev code (linux/input-event-codes.h) as a command, whether a mouse button
    /// (BTN_SIDE, BTN_EXTRA, BTN_BACK, BTN_FORWARD) or a key (KEY_BACK, KEY_PLAYPAUSE...); None for
    /// any other, so it goes on as a button or a key. The same names as Windows' (events.md).
    pub fn from_evdev(code: u32) -> Option<AppCommand> {
        use AppCommand::*;
        Some(match code {
            0x113 | 0x116 | 158 => Back, // BTN_SIDE, BTN_BACK, KEY_BACK
            0x114 | 0x115 | 159 => Forward, // BTN_EXTRA, BTN_FORWARD, KEY_FORWARD
            173 => Refresh,
            128 => Stop,
            217 => Search,
            156 => Favorites, // KEY_BOOKMARKS
            172 => Home,      // KEY_HOMEPAGE
            164 => PlayPause,
            200 => Play,  // KEY_PLAYCD
            201 => Pause, // KEY_PAUSECD
            166 => MediaStop, // KEY_STOPCD
            163 => NextTrack,
            165 => PreviousTrack,
            _ => return None,
        })
    }
}

/// A key held down, said again as the system is set (Wayland's wl_keyboard.repeat_info: so many a
/// second after a wait; Windows repeats by itself). The window's loop asks [`KeyRepeat::due`] each
/// turn; a key let go, another pressed or the window's focus lost ends it. Shift, Ctrl, Alt, the
/// logo keys and the locks never repeat, nor a key that is a command ([`AppCommand::from_evdev`]).
/// A loop that was held up (a slow draw) hears one repeat, not the backlog.
#[derive(Debug, Clone)]
pub struct KeyRepeat {
    every: Option<std::time::Duration>,
    delay: std::time::Duration,
    held: Option<(u32, u32, std::time::Instant)>,
}

impl Default for KeyRepeat {
    /// Until the system says: 25 a second after 600 ms (Wayland's own example values).
    fn default() -> Self {
        KeyRepeat { every: Some(std::time::Duration::from_millis(40)), delay: std::time::Duration::from_millis(600), held: None }
    }
}

impl KeyRepeat {
    /// wl_keyboard.repeat_info: `rate` a second (0 or less: no repeating), after `delay` ms.
    pub fn set(&mut self, rate: i32, delay: i32) {
        self.every = (rate > 0).then(|| std::time::Duration::from_micros(1_000_000 / rate.min(1000) as u64));
        self.delay = std::time::Duration::from_millis(delay.clamp(0, 10_000) as u64);
        if self.every.is_none() {
            self.held = None;
        }
    }
    /// Key `code` went down (its event's `serial`, said again with each repeat).
    pub fn down(&mut self, code: u32, serial: u32, now: std::time::Instant) {
        let modifier = matches!(code, 29 | 42 | 54 | 56 | 58 | 69 | 70 | 97 | 100 | 125 | 126);
        self.held = (self.every.is_some() && !modifier && AppCommand::from_evdev(code).is_none()).then(|| (code, serial, now + self.delay));
    }
    /// Key `code` let go: the repeat ends if it was that key's.
    pub fn up(&mut self, code: u32) {
        if self.held.is_some_and(|(c, ..)| c == code) {
            self.held = None;
        }
    }
    /// The window lost the keyboard: nothing goes on repeating.
    pub fn stop(&mut self) {
        self.held = None;
    }
    /// The key to say again now (its code and serial), if one is due.
    pub fn due(&mut self, now: std::time::Instant) -> Option<(u32, u32)> {
        let (code, serial, next) = self.held?;
        let every = self.every?;
        if now < next {
            return None;
        }
        // behind by more than a step: start counting again from now
        let after = if now.duration_since(next) > every { now + every } else { next + every };
        self.held = Some((code, serial, after));
        Some((code, serial))
    }
    /// How long until the next repeat (so a waiting loop wakes for it).
    pub fn wait(&self, now: std::time::Instant) -> Option<std::time::Duration> {
        self.held.map(|(_, _, next)| next.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    /// Linux's side and media buttons are the same commands as Windows'; any other code is none.
    #[test]
    fn linux_side_and_media_buttons_are_commands() {
        use super::AppCommand::*;
        let f = super::AppCommand::from_evdev;
        assert_eq!(f(0x113), Some(Back), "BTN_SIDE");
        assert_eq!(f(0x114), Some(Forward), "BTN_EXTRA");
        assert_eq!(f(164), Some(PlayPause));
        assert_eq!(f(163), Some(NextTrack));
        assert_eq!(f(165), Some(PreviousTrack));
        assert_eq!(f(166), Some(MediaStop));
        assert_eq!(f(0x110), None, "the left button stays a button");
        assert_eq!(f(30), None, "A stays a key");
        assert_eq!(f(115), None, "volume stays the system's");
    }

    /// A held key: nothing before the wait, then once each step; let go, another key, focus lost or
    /// rate 0 end it; Shift and media keys never repeat; a held-up loop hears one, not the backlog.
    #[test]
    fn a_held_key_repeats_as_the_system_says() {
        use std::time::{Duration, Instant};
        let ms = Duration::from_millis;
        let t = Instant::now();
        let mut r = super::KeyRepeat::default();
        r.set(30, 400);
        r.down(14, 7, t); // Backspace
        assert_eq!(r.due(t + ms(399)), None, "not before the wait");
        assert_eq!(r.due(t + ms(400)), Some((14, 7)), "with its own serial");
        assert_eq!(r.due(t + ms(410)), None, "one step is 33 ms");
        assert_eq!(r.due(t + ms(434)), Some((14, 7)));
        assert_eq!(r.due(t + ms(5000)), Some((14, 7)), "after a stall: one");
        assert_eq!(r.due(t + ms(5001)), None, "not the backlog");
        r.up(30);
        assert!(r.due(t + ms(6000)).is_some(), "another key let go does not end it");
        r.up(14);
        assert_eq!(r.due(t + ms(7000)), None, "let go");
        r.down(14, 8, t);
        r.down(30, 9, t);
        assert_eq!(r.due(t + ms(400)), Some((30, 9)), "the last key pressed is the one");
        r.stop();
        assert_eq!(r.due(t + ms(800)), None, "focus lost");
        for code in [42, 29, 56, 125, 58, 164, 0x113] {
            r.down(code, 1, t);
            assert_eq!(r.due(t + ms(1000)), None, "{code} never repeats");
        }
        r.set(0, 400);
        r.down(14, 1, t);
        assert_eq!(r.due(t + ms(1000)), None, "rate 0: no repeating");
        assert_eq!(r.wait(t), None);
        r.set(1_000_000, -5);
        r.down(14, 1, t);
        assert_eq!(r.due(t), Some((14, 1)), "odd values held to sense");
    }

    #[test]
    fn keep_awake_on_and_off() {
        #[cfg(windows)]
        {
            assert!(super::keep_awake(true));
            assert!(super::keep_awake(false));
            assert!(super::keep_awake(false), "off twice is still off");
        }
        #[cfg(not(windows))]
        assert!(!super::keep_awake(true), "says it cannot yet");
    }

    /// Pictures through a DIB as Windows has them: 32 bits back and forth whole; 24 bits with its
    /// rows padded; rows from the top; BI_BITFIELDS; no alpha at all taken as opaque; what is not
    /// a picture (short, a palette, a size of no pixels or too many) is none.
    #[test]
    fn pictures_as_windows_keeps_them() {
        use super::{dib_to_picture, picture_to_dib, Picture};
        let pic = Picture { w: 3, h: 2, rgba: (0..24).map(|i| (i * 10) as u8).collect() };
        assert_eq!(dib_to_picture(&picture_to_dib(&pic).unwrap()), Some(pic.clone()));
        let head = |w: i32, h: i32, bits: u16, comp: u32| {
            let mut d = Vec::new();
            d.extend(40u32.to_le_bytes());
            d.extend(w.to_le_bytes());
            d.extend(h.to_le_bytes());
            d.extend(1u16.to_le_bytes());
            d.extend(bits.to_le_bytes());
            d.extend(comp.to_le_bytes());
            d.extend([0u8; 20]);
            d
        };
        // 24 bits, 1 x 2, bottom row first, each row padded to 4 bytes: red at the top, blue below
        let mut d = head(1, 2, 24, 0);
        d.extend([255, 0, 0, 0, 0, 0, 255, 0]);
        assert_eq!(dib_to_picture(&d).unwrap().rgba, vec![255, 0, 0, 255, 0, 0, 255, 255]);
        // the same from the top
        let mut d = head(1, -2, 24, 0);
        d.extend([255, 0, 0, 0, 0, 0, 255, 0]);
        assert_eq!(dib_to_picture(&d).unwrap().rgba, vec![0, 0, 255, 255, 255, 0, 0, 255]);
        // 32 bits, the alpha byte left 0 by the program: opaque
        let mut d = head(1, 1, 32, 0);
        d.extend([10, 20, 30, 0]);
        assert_eq!(dib_to_picture(&d).unwrap().rgba, vec![30, 20, 10, 255]);
        // BI_BITFIELDS, its masks after the header (RGB 5-6-5 would need 16 bits: 32 bits, R and B swapped)
        let mut d = head(1, 1, 32, 3);
        d.extend(0x0000_00FFu32.to_le_bytes());
        d.extend(0x0000_FF00u32.to_le_bytes());
        d.extend(0x00FF_0000u32.to_le_bytes());
        d.extend([10, 20, 30, 0]);
        assert_eq!(dib_to_picture(&d).unwrap().rgba, vec![10, 20, 30, 255]);
        let mut d = head(2, 2, 32, 0);
        d.extend([0u8; 12]);
        assert!(dib_to_picture(&d).is_none(), "short of its pixels");
        assert!(dib_to_picture(&head(1, 1, 8, 0)).is_none(), "a palette");
        assert!(dib_to_picture(&head(0, 1, 32, 0)).is_none());
        assert!(dib_to_picture(&head(1 << 20, 1 << 20, 32, 0)).is_none(), "too many pixels");
        assert!(dib_to_picture(&[1, 2, 3]).is_none());
        assert!(picture_to_dib(&Picture { w: 2, h: 2, rgba: vec![0; 15] }).is_none());
    }

    /// A picture put on Windows' clipboard reads back the same (the person's words put back after).
    #[cfg(windows)]
    #[test]
    fn a_picture_on_the_clipboard() {
        let _turn = super::ONE_CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        let before = crate::grid::clipboard_words();
        let pic = super::Picture { w: 4, h: 3, rgba: (0..48).map(|i| (i * 5) as u8).map(|v| v | 1).collect() };
        assert!((0..20).any(|_| super::set_clipboard_picture(&pic) || { std::thread::sleep(std::time::Duration::from_millis(50)); false }));
        assert_eq!(super::clipboard_picture(), Some(pic));
        crate::grid::put_on_clipboard(&before.unwrap_or_default());
    }

    /// A pen's bytes as Windows gives them: pressed half, leaning, eraser, side button; a pen
    /// that cannot tell pressure or tilt says so; wild numbers kept in range.
    #[test]
    fn a_pen_is_read() {
        let mut b = vec![0u8; 120];
        let put = |b: &mut Vec<u8>, i: usize, v: u32| b[i..i + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut b, 12, 0x4);
        put(&mut b, 96, 0x4 | 0x1);
        put(&mut b, 100, 0x1 | 0x4 | 0x8);
        put(&mut b, 104, 512);
        put(&mut b, 112, (-30i32) as u32);
        put(&mut b, 116, 45);
        let p = super::pen_from_info(&b).unwrap();
        assert_eq!(p, super::Pen { pressure: Some(0.5), tilt: Some((-30, 45)), eraser: true, barrel: true, touching: true });
        put(&mut b, 100, 0);
        put(&mut b, 96, 0);
        put(&mut b, 12, 0);
        assert_eq!(super::pen_from_info(&b).unwrap(), super::Pen::default(), "hovering, cannot tell");
        put(&mut b, 100, 0xD);
        put(&mut b, 104, 99999);
        put(&mut b, 112, 500);
        let p = super::pen_from_info(&b).unwrap();
        assert_eq!((p.pressure, p.tilt), (Some(1.0), Some((90, 45))));
        assert!(super::pen_from_info(&b[..100]).is_none());
    }

    /// The first copy hears a second: its arguments (Thai, spaces, empty) kept, in order; the
    /// second is told to end. Arguments packed and read back whole.
    #[cfg(windows)]
    #[test]
    fn a_second_copy_hands_over_to_the_first() {
        let _turn = super::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let id = format!("phai.test.one.{}", std::process::id());
        assert!(super::single_instance(&id, &[]), "the first");
        assert!(super::listen_for_others(0), "listening (no window to bring forward in a test)");
        let args = vec!["--open".to_string(), r"C:\งาน\ไฟล์ ใหม่.txt".to_string(), String::new()];
        assert!(!super::single_instance(&id, &args), "the second: handed over, ends");
        assert!(!super::single_instance(&id, &[]), "a third");
        assert_eq!(super::others(), vec![args.clone(), vec![]]);
        assert!(super::others().is_empty(), "taken");
        assert_eq!(super::unpack_args(&super::pack_args(&args)), args);
        assert_eq!(super::unpack_args(&super::pack_args(&[String::new()])), [String::new()], "one empty argument stays one");
    }

    /// Files put on the clipboard read back, copied or cut, Thai names and spaces whole; nothing
    /// to put changes nothing. The person's words on the clipboard are put back after.
    #[cfg(windows)]
    #[test]
    fn files_on_the_clipboard() {
        use std::path::PathBuf;
        let _turn = super::ONE_CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        let before = crate::grid::clipboard_words();
        let files = vec![PathBuf::from(r"C:\งาน\รายงาน ปี 2569.docx"), PathBuf::from(r"D:\a b\c.txt")];
        // another program may hold the clipboard a moment: tried again
        let put = |cut| (0..20).any(|_| super::set_clipboard_files(&files, cut) || { std::thread::sleep(std::time::Duration::from_millis(50)); false });
        assert!(put(false));
        assert_eq!(super::clipboard_files(), Some(super::ClipboardFiles { files: files.clone(), cut: false }));
        assert!(put(true));
        assert_eq!(super::clipboard_files().map(|c| c.cut), Some(true));
        assert!(!super::set_clipboard_files(&[], false), "none: nothing put");
        assert!(!super::set_clipboard_files(&[PathBuf::from("a\0b")], false), "a NUL: not a path");
        assert_eq!(super::clipboard_files().map(|c| c.files.len()), Some(2), "left alone");
        crate::grid::put_on_clipboard(&before.unwrap_or_default());
        assert_eq!(super::clipboard_files(), None, "words: no files");
    }
}

/// The computer's local date and time now, on every system: Windows' GetLocalTime; Linux the clock in UTC moved by
/// the zone the computer is in ([`local_offset`]). Phai DB Studio's and phai_ui::os's own until 2026-12-16.
pub fn local_now() -> crate::convert::DateTime {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            millis: u16,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(t: *mut SystemTime);
        }
        let mut t = SystemTime::default();
        // SAFETY: GetLocalTime fills the struct it is given (SYSTEMTIME's layout).
        unsafe { GetLocalTime(&mut t) };
        crate::convert::DateTime {
            year: t.year as i32,
            month: t.month as u32,
            day: t.day as u32,
            hour: t.hour as u32,
            minute: t.minute as u32,
            second: t.second as u32,
            millisecond: t.millis as u32,
        }
    }
    #[cfg(not(windows))]
    {
        let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let secs = d.as_secs() as i64;
        date_time(secs + zone_offset_at(secs), d.subsec_millis())
    }
}

/// Seconds the computer's zone is ahead of UTC now, summer time included (Bangkok: 25,200). Windows:
/// GetTimeZoneInformation (the bias and the standard or daylight bias in force); Linux: the zone file
/// (`TZ` naming one, else /etc/localtime); 0 (UTC) when the computer has none.
pub fn local_offset() -> i32 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct ZoneInfo {
            bias: i32,
            standard_name: [u16; 32],
            standard_date: [u16; 8],
            standard_bias: i32,
            daylight_name: [u16; 32],
            daylight_date: [u16; 8],
            daylight_bias: i32,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetTimeZoneInformation(z: *mut ZoneInfo) -> u32;
        }
        let mut z = ZoneInfo { bias: 0, standard_name: [0; 32], standard_date: [0; 8], standard_bias: 0, daylight_name: [0; 32], daylight_date: [0; 8], daylight_bias: 0 };
        // SAFETY: GetTimeZoneInformation fills the struct it is given (TIME_ZONE_INFORMATION's layout).
        let which = unsafe { GetTimeZoneInformation(&mut z) };
        let extra = match which {
            2 => z.daylight_bias, // TIME_ZONE_ID_DAYLIGHT
            1 => z.standard_bias, // TIME_ZONE_ID_STANDARD
            _ => 0,
        };
        -(z.bias + extra) * 60
    }
    #[cfg(not(windows))]
    {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        zone_offset_at(secs) as i32
    }
}

/// The system's own short sound for "done" (Windows: MessageBeep(MB_OK)). Linux: no sound yet (a sound
/// of Phai Desktop's own, docs/events.md), `false`.
pub fn beep() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBeep(kind: u32) -> i32;
        }
        // SAFETY: MessageBeep takes a number and plays a sound.
        unsafe { MessageBeep(0) != 0 } // MB_OK
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// `secs` (seconds since 1970 in the zone wanted) as a date and time.
pub fn date_time(secs: i64, millis: u32) -> crate::convert::DateTime {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400) as u32;
    let (year, month, day) = civil(days);
    crate::convert::DateTime { year, month, day, hour: rest / 3600, minute: rest / 60 % 60, second: rest % 60, millisecond: millis }
}

/// Days since 1970-01-01 as (year, month, day) - the proleptic Gregorian calendar.
fn civil(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    (year, month, day)
}

/// Seconds the computer's zone (`TZ` naming a file, else /etc/localtime) is ahead of UTC at `secs`; 0 without one.
#[cfg_attr(windows, allow(dead_code))]
fn zone_offset_at(secs: i64) -> i64 {
    let file = match std::env::var("TZ") {
        Ok(tz) if tz.starts_with('/') => std::path::PathBuf::from(tz),
        Ok(tz) if !tz.is_empty() && !tz.contains("..") => std::path::PathBuf::from("/usr/share/zoneinfo").join(tz.trim_start_matches(':')),
        _ => std::path::PathBuf::from("/etc/localtime"),
    };
    std::fs::read(file).ok().and_then(|b| tzif_offset(&b, secs)).unwrap_or(0)
}

/// The offset a TZif file (RFC 8536) gives at `secs`: the last change at or before it, else the
/// first kind of time. Version 2 and later: the 64-bit part; version 1: the 32-bit one.
pub fn tzif_offset(b: &[u8], secs: i64) -> Option<i64> {
    let counts = |at: usize| -> Option<[usize; 6]> {
        if b.get(at..at + 4)? != b"TZif" {
            return None;
        }
        let mut n = [0usize; 6];
        for (k, v) in n.iter_mut().enumerate() {
            let p = at + 20 + 4 * k;
            *v = u32::from_be_bytes(b.get(p..p + 4)?.try_into().ok()?) as usize;
        }
        Some(n) // isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt
    };
    let n1 = counts(0)?;
    let size = |n: [usize; 6], t: usize| n[3] * t + n[3] + n[4] * 6 + n[5] + n[2] * (t + 4) + n[1] + n[0];
    let (at, n, t) = if b[4] >= b'2' {
        let second = 44 + size(n1, 4);
        (second, counts(second)?, 8)
    } else {
        (0, n1, 4)
    };
    let times = at + 44;
    let idx = times + n[3] * t;
    let types = idx + n[3];
    let when = |i: usize| -> Option<i64> {
        let p = times + i * t;
        Some(if t == 8 { i64::from_be_bytes(b.get(p..p + 8)?.try_into().ok()?) } else { i32::from_be_bytes(b.get(p..p + 4)?.try_into().ok()?) as i64 })
    };
    let mut kind = 0usize;
    for i in 0..n[3] {
        if when(i)? > secs {
            break;
        }
        kind = *b.get(idx + i)? as usize;
    }
    let p = types + kind * 6;
    Some(i32::from_be_bytes(b.get(p..p + 4)?.try_into().ok()?) as i64)
}

#[cfg(test)]
mod time_tests {
    use super::*;

    /// The local time and the zone agree with each other and with the clock: now's date is a real one, the offset
    /// within a day, and local = UTC + offset (to the minute, the two read a moment apart).
    #[test]
    fn the_local_time_is_utc_moved_by_the_zone() {
        let off = local_offset();
        assert!((-14 * 3600..=14 * 3600).contains(&off), "{off}");
        let clock = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let before = clock();
        let now = local_now();
        let after = clock();
        let minute = |d: &crate::convert::DateTime| (d.year, d.month, d.day, d.hour, d.minute);
        assert!((1..=12).contains(&now.month) && (1..=31).contains(&now.day) && now.hour < 24);
        // read between two readings of the clock: the same minute as one of them (a minute or a month may turn between)
        let (a, b) = (date_time(before + off as i64, 0), date_time(after + off as i64, 0));
        assert!(minute(&now) == minute(&a) || minute(&now) == minute(&b), "{now:?} {a:?} {b:?}");
    }

    #[test]
    fn dates_from_seconds() {
        let d = date_time(0, 0);
        assert_eq!((d.year, d.month, d.day, d.hour), (1970, 1, 1, 0));
        // 2026-12-08 11:30:15 UTC, and leap day 2024-02-29
        let d = date_time(1_796_729_415, 5);
        assert_eq!((d.year, d.month, d.day, d.hour, d.minute, d.second, d.millisecond), (2026, 12, 8, 11, 30, 15, 5));
        let d = date_time(1_709_164_800, 0);
        assert_eq!((d.year, d.month, d.day), (2024, 2, 29));
        let d = date_time(-1, 0);
        assert_eq!((d.year, d.month, d.day, d.hour, d.minute, d.second), (1969, 12, 31, 23, 59, 59));
    }

    /// A TZif file as a zone writes it: Bangkok (one kind, +7 h) and a zone with a change.
    #[test]
    fn a_zone_file_gives_its_offset() {
        fn tzif(version: u8, changes: &[(i64, u8)], kinds: &[i32]) -> Vec<u8> {
            let head = |t: usize| {
                let mut h = b"TZif".to_vec();
                h.push(version);
                h.extend([0u8; 15]);
                for n in [0, 0, 0, changes.len(), kinds.len(), 4] {
                    h.extend((n as u32).to_be_bytes());
                }
                let mut body = Vec::new();
                for (w, _) in changes {
                    if t == 8 { body.extend(w.to_be_bytes()) } else { body.extend((*w as i32).to_be_bytes()) }
                }
                body.extend(changes.iter().map(|c| c.1));
                for k in kinds {
                    body.extend(k.to_be_bytes());
                    body.extend([0u8, 0]);
                }
                body.extend(b"ABC\0");
                h.extend(body);
                h
            };
            let mut f = head(4);
            if version >= b'2' {
                f.extend(head(8));
                f.extend(b"\n<+07>-7\n");
            }
            f
        }
        let bkk = tzif(b'2', &[], &[25_200]);
        assert_eq!(tzif_offset(&bkk, 1_796_729_415), Some(25_200));
        let changing = tzif(b'2', &[(1_000, 1)], &[3_600, 7_200]);
        assert_eq!(tzif_offset(&changing, 999), Some(3_600));
        assert_eq!(tzif_offset(&changing, 1_000), Some(7_200));
        let old = tzif(0, &[(1_000, 1)], &[3_600, 7_200]);
        assert_eq!(tzif_offset(&old, 5_000), Some(7_200));
        assert_eq!(tzif_offset(b"not a zone", 0), None);
        assert_eq!(tzif_offset(&bkk[..30], 0), None, "cut short: none, not a panic");
        assert_eq!(tzif_offset(b"TZi", 0), None, "shorter than a head: none, not a panic");
    }
}
