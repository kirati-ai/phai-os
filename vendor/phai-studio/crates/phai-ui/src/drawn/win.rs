//! The program's window on Windows (Win32, from Microsoft's API reference: winuser.h, wingdi.h):
//! the same form, springs, text boxes, pointer and keys as on Phai Desktop, the canvas put on the
//! window with StretchDIBits (32-bit top-down DIB: the canvas's 0x00RRGGBB is B, G, R, X in
//! memory, as a DIB wants it). Keys come as WM_CHAR (Windows' own keyboard layouts, Thai
//! Kedmanee included) and WM_KEYDOWN for the keys that are not letters.

#![allow(non_snake_case, clippy::upper_case_acronyms)]

use super::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::time::Instant;

type HWND = isize;
type BOOL = i32;

#[repr(C)]
struct WNDCLASSEXW {
    size: u32,
    style: u32,
    proc_: unsafe extern "system" fn(HWND, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu: *const u16,
    class: *const u16,
    icon_small: isize,
}

#[repr(C)]
#[derive(Default)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: [i32; 2],
    private: u32,
}

#[repr(C)]
#[derive(Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct BITMAPINFO {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_ppm: i32,
    y_ppm: i32,
    clr_used: u32,
    clr_important: u32,
    colors: [u32; 1],
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: isize,
    erase: BOOL,
    rc: RECT,
    restore: BOOL,
    inc_update: BOOL,
    reserved: [u8; 32],
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(c: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: isize, inst: isize, param: *mut c_void) -> HWND;
    fn DefWindowProcW(h: HWND, m: u32, w: usize, l: isize) -> isize;
    fn PostMessageW(h: HWND, m: u32, w: usize, l: isize) -> BOOL;
    fn PeekMessageW(m: *mut MSG, h: HWND, min: u32, max: u32, remove: u32) -> BOOL;
    fn TranslateMessage(m: *const MSG) -> BOOL;
    fn DispatchMessageW(m: *const MSG) -> isize;
    fn MsgWaitForMultipleObjects(n: u32, handles: *const isize, all: BOOL, ms: u32, mask: u32) -> u32;
    fn ShowWindow(h: HWND, cmd: i32) -> BOOL;
    fn DestroyWindow(h: HWND) -> BOOL;
    fn GetDC(h: HWND) -> isize;
    fn ReleaseDC(h: HWND, dc: isize) -> i32;
    fn BeginPaint(h: HWND, ps: *mut PAINTSTRUCT) -> isize;
    fn EndPaint(h: HWND, ps: *const PAINTSTRUCT) -> BOOL;
    fn LoadCursorW(inst: isize, name: usize) -> isize;
    fn LoadIconW(inst: isize, name: usize) -> isize;
    fn AdjustWindowRectEx(r: *mut RECT, style: u32, menu: BOOL, ex: u32) -> BOOL;
    fn SetCapture(h: HWND) -> HWND;
    fn SetTimer(h: HWND, id: usize, ms: u32, f: *const c_void) -> usize;
    fn KillTimer(h: HWND, id: usize) -> BOOL;
    fn ReleaseCapture() -> BOOL;
    fn ScreenToClient(h: HWND, p: *mut [i32; 2]) -> BOOL;
    fn GetClientRect(h: HWND, r: *mut RECT) -> BOOL;
    fn SetWindowTextW(h: HWND, s: *const u16) -> BOOL;
    fn SetWindowPos(h: HWND, after: HWND, x: i32, y: i32, w: i32, cy: i32, flags: u32) -> BOOL;
    fn IsZoomed(h: HWND) -> BOOL;
    fn IsIconic(h: HWND) -> BOOL;
    fn GetSystemMetrics(i: i32) -> i32;
    fn TrackMouseEvent(t: *mut TRACKMOUSEEVENT) -> BOOL;
    fn SetCursor(c: isize) -> isize;
    fn SetProcessDpiAwarenessContext(ctx: isize) -> BOOL;
    fn GetDpiForWindow(h: HWND) -> u32;
    fn GetKeyState(vk: i32) -> i16;
    fn GetPointerType(id: u32, kind: *mut u32) -> BOOL;
    fn GetWindowRect(h: HWND, r: *mut RECT) -> BOOL;
    fn MonitorFromWindow(h: HWND, flags: u32) -> isize;
    fn GetMonitorInfoW(m: isize, info: *mut MONITORINFO) -> BOOL;
}

#[link(name = "imm32")]
extern "system" {
    fn ImmGetContext(h: HWND) -> isize;
    fn ImmReleaseContext(h: HWND, c: isize) -> BOOL;
    fn ImmSetCompositionWindow(c: isize, f: *const CompositionForm) -> BOOL;
    fn ImmSetCandidateWindow(c: isize, f: *const CandidateForm) -> BOOL;
    fn ImmGetCompositionStringW(c: isize, index: u32, buf: *mut u16, len: u32) -> i32;
    fn ImmNotifyIME(c: isize, action: u32, index: u32, value: u32) -> BOOL;
}

const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
const WM_IME_COMPOSITION: u32 = 0x010F;
const GCS_COMPSTR: isize = 0x0008;
const GCS_CURSORPOS: isize = 0x0080;
const GCS_RESULTSTR: isize = 0x0800;
const NI_COMPOSITIONSTR: u32 = 0x0015;
const CPS_COMPLETE: u32 = 0x0001;
const CPS_CANCEL: u32 = 0x0004;

/// One of an IME's strings (GCS_COMPSTR, GCS_RESULTSTR), read whole: none past what it says it has.
fn ime_string(c: isize, which: u32) -> String {
    unsafe {
        let n = ImmGetCompositionStringW(c, which, std::ptr::null_mut(), 0);
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (n as usize).div_ceil(2)];
        let got = ImmGetCompositionStringW(c, which, buf.as_mut_ptr(), (buf.len() * 2) as u32);
        buf.truncate((got.max(0) as usize / 2).min(buf.len()));
        String::from_utf16_lossy(&buf)
    }
}

/// A place counted in UTF-16 units (an IME's cursor) as a byte of `s`.
pub fn utf16_to_byte(s: &str, units: usize) -> usize {
    let mut n = 0;
    for (i, ch) in s.char_indices() {
        if n >= units {
            return i;
        }
        n += ch.len_utf16();
    }
    s.len()
}

/// The IME's words of this composition taken as they stand (a click elsewhere: what was composed is
/// typed where it was, before the click moves the keyboard), or dropped (`keep` false).
fn end_composing(h: HWND, keep: bool) {
    unsafe {
        let c = ImmGetContext(h);
        if c != 0 {
            ImmNotifyIME(c, NI_COMPOSITIONSTR, if keep { CPS_COMPLETE } else { CPS_CANCEL }, 0);
            ImmReleaseContext(h, c);
        }
    }
}

/// IMM's COMPOSITIONFORM: where the words being composed are shown.
#[repr(C)]
struct CompositionForm {
    style: u32,
    at: [i32; 2],
    area: [i32; 4],
}

/// IMM's CANDIDATEFORM: where the list of choices opens.
#[repr(C)]
struct CandidateForm {
    index: u32,
    style: u32,
    at: [i32; 2],
    area: [i32; 4],
}

#[repr(C)]
#[derive(Default)]
struct MONITORINFO {
    size: u32,
    monitor: RECT,
    work: RECT,
    flags: u32,
}

#[repr(C)]
struct TRACKMOUSEEVENT {
    size: u32,
    flags: u32,
    hwnd: HWND,
    hover_time: u32,
}
#[link(name = "gdi32")]
extern "system" {
    fn StretchDIBits(dc: isize, x: i32, y: i32, w: i32, h: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: *const c_void, info: *const BITMAPINFO, usage: u32, rop: u32) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn DragAcceptFiles(h: HWND, accept: BOOL);
    fn DragQueryFileW(drop: isize, i: u32, file: *mut u16, n: u32) -> u32;
    fn DragQueryPoint(drop: isize, p: *mut [i32; 2]) -> BOOL;
    fn DragFinish(drop: isize);
}

#[link(name = "user32")]
extern "system" {
    fn GetClassLongPtrW(h: HWND, index: i32) -> usize;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
}

/// Whether Windows is set to dark for apps (Settings > Personalisation > Colours: AppsUseLightTheme
/// 0), lifted from Studio's phai-ui `theme::windows_dark` without the windows crate. Not set (older
/// Windows): light.
/// Windows' high contrast colours while it is on (SPI_GETHIGHCONTRAST): the window's ground, its
/// words, and what is chosen (COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_HIGHLIGHT).
pub fn contrast_colours() -> Option<(phai_surface::Rgb, phai_surface::Rgb, phai_surface::Rgb)> {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, ini: u32) -> BOOL;
        fn GetSysColor(i: i32) -> u32;
    }
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    let mut hc = HighContrast { size: std::mem::size_of::<HighContrast>() as u32, flags: 0, scheme: std::ptr::null_mut() };
    // SPI_GETHIGHCONTRAST; HCF_HIGHCONTRASTON
    let ok = unsafe { SystemParametersInfoW(0x0042, hc.size, &mut hc as *mut HighContrast as *mut c_void, 0) } != 0;
    if !ok || hc.flags & 1 == 0 {
        return None;
    }
    let rgb = |i: i32| {
        let c = unsafe { GetSysColor(i) };
        ((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
    };
    Some((rgb(5), rgb(8), rgb(13)))
}

pub fn windows_dark() -> bool {
    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x10;
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide("AppsUseLightTheme");
    let mut v: u32 = 1;
    let mut size = 4u32;
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut v as *mut u32 as *mut c_void, &mut size) };
    ok == 0 && v == 0
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GlobalAlloc(flags: u32, bytes: usize) -> isize;
    fn GlobalLock(h: isize) -> *mut c_void;
    fn GlobalUnlock(h: isize) -> BOOL;
}

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(owner: HWND) -> BOOL;
    fn GetForegroundWindow() -> HWND;
    fn CloseClipboard() -> BOOL;
    fn EmptyClipboard() -> BOOL;
    fn GetClipboardData(format: u32) -> isize;
    fn SetClipboardData(format: u32, h: isize) -> isize;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalSize(h: isize) -> usize;
}

/// CF_UNICODETEXT.
const CF_TEXT16: u32 = 13;

/// The text on Windows' clipboard, if any.
pub fn clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(0) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_TEXT16);
        let mut out = None;
        if h != 0 {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

/// Puts `text` on Windows' clipboard.
pub fn set_clipboard_text(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(0) == 0 {
            return;
        }
        EmptyClipboard();
        // GMEM_MOVEABLE: the clipboard owns it from here
        let h = GlobalAlloc(0x0002, wide.len() * 2);
        if h != 0 {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                GlobalUnlock(h);
                SetClipboardData(CF_TEXT16, h);
            }
        }
        CloseClipboard();
    }
}

/// Puts `text` on Windows' clipboard with other forms of the same words beside it, each a
/// registered format by its name and its bytes ("HTML Format": CF_HTML, UTF-8 with its header;
/// "Rich Text Format"), so a program that reads one of them (Word) keeps the look.
pub fn set_clipboard(text: &str, formats: &[(&str, &[u8])]) {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the clipboard is opened and closed here; each block is allocated movable, filled while
    // locked, and handed to the clipboard, which owns it from then
    unsafe {
        if OpenClipboard(0) == 0 {
            return;
        }
        EmptyClipboard();
        let put = |format: u32, bytes: &[u8]| {
            let h = GlobalAlloc(0x0002, bytes.len().max(1));
            if h != 0 {
                let p = GlobalLock(h) as *mut u8;
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
                    GlobalUnlock(h);
                    SetClipboardData(format, h);
                }
            }
        };
        let bytes: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
        put(CF_TEXT16, &bytes);
        for (name, data) in formats {
            let n: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let f = RegisterClipboardFormatW(n.as_ptr());
            if f != 0 {
                // a zero at the end, as these formats are read as C strings
                let mut d = data.to_vec();
                d.push(0);
                put(f, &d);
            }
        }
        CloseClipboard();
    }
}

/// The bytes of a registered format on Windows' clipboard ("HTML Format", "Rich Text Format"), up
/// to the first zero; None when it is not there.
pub fn clipboard_format(name: &str) -> Option<Vec<u8>> {
    let n: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the block is read only while locked, within the size the clipboard reports
    unsafe {
        let f = RegisterClipboardFormatW(n.as_ptr());
        if f == 0 || OpenClipboard(0) == 0 {
            return None;
        }
        let h = GetClipboardData(f);
        let mut out = None;
        if h != 0 {
            let size = GlobalSize(h);
            let p = GlobalLock(h) as *const u8;
            if !p.is_null() {
                let all = std::slice::from_raw_parts(p, size);
                let end = all.iter().position(|&b| b == 0).unwrap_or(size);
                out = Some(all[..end].to_vec());
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

/// OPENFILENAMEW (commdlg.h).
#[repr(C)]
struct OPENFILENAMEW {
    size: u32,
    owner: HWND,
    instance: isize,
    filter: *const u16,
    custom_filter: *mut u16,
    max_cust_filter: u32,
    filter_index: u32,
    file: *mut u16,
    max_file: u32,
    file_title: *mut u16,
    max_file_title: u32,
    initial_dir: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    file_extension: u16,
    def_ext: *const u16,
    cust_data: isize,
    hook: isize,
    template_name: *const u16,
    reserved_ptr: isize,
    reserved: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(ofn: *mut OPENFILENAMEW) -> BOOL;
}

/// PRINTDLGW (commdlg.h); packed to 1 byte on 64-bit Windows? No: natural alignment on x64.
#[repr(C)]
struct PRINTDLGW {
    size: u32,
    owner: HWND,
    dev_mode: isize,
    dev_names: isize,
    dc: isize,
    flags: u32,
    from_page: u16,
    to_page: u16,
    min_page: u16,
    max_page: u16,
    copies: u16,
    instance: isize,
    cust_data: isize,
    print_hook: isize,
    setup_hook: isize,
    print_template: *const u16,
    setup_template: *const u16,
    print_template_h: isize,
    setup_template_h: isize,
}

#[repr(C)]
struct DOCINFOW {
    size: i32,
    doc_name: *const u16,
    output: *const u16,
    datatype: *const u16,
    kind: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn PrintDlgW(pd: *mut PRINTDLGW) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    fn StartDocW(dc: isize, di: *const DOCINFOW) -> i32;
    fn EndDoc(dc: isize) -> i32;
    fn StartPage(dc: isize) -> i32;
    fn EndPage(dc: isize) -> i32;
    fn DeleteDC(dc: isize) -> BOOL;
    fn GetDeviceCaps(dc: isize, index: i32) -> i32;
    fn SetStretchBltMode(dc: isize, mode: i32) -> i32;
}

/// Where a page's picture goes on paper `pw` x `ph` (device pixels): the paper's width less a
/// margin of 1/30 each side, its height in proportion.
pub fn on_paper(w: u32, h: u32, pw: i32, ph: i32) -> (i32, i32, i32, i32) {
    let m = pw / 30;
    let dw = pw - 2 * m;
    let dh = ((h as f64) * dw as f64 / (w.max(1) as f64)).round() as i32;
    (m, m, dw, dh.min(ph - 2 * m))
}

/// Prints `p` after the system's Print dialog (Microsoft Print to PDF makes a PDF). Nothing when
/// the person cancels.
fn print(owner: HWND, p: &Printout) {
    // PD_RETURNDC | PD_NOSELECTION: all the pages, or those from one to another ("Pages")
    let n = p.pages.len().clamp(1, u16::MAX as usize) as u16;
    let mut pd = PRINTDLGW { size: std::mem::size_of::<PRINTDLGW>() as u32, owner, dev_mode: 0, dev_names: 0, dc: 0, flags: 0x100 | 0x4, from_page: 1, to_page: n, min_page: 1, max_page: n, copies: 1, instance: 0, cust_data: 0, print_hook: 0, setup_hook: 0, print_template: std::ptr::null(), setup_template: std::ptr::null(), print_template_h: 0, setup_template_h: 0 };
    if unsafe { PrintDlgW(&mut pd) } == 0 || pd.dc == 0 {
        return;
    }
    let dc = pd.dc;
    let title = wide(if p.title.is_empty() { "Phai" } else { &p.title });
    let di = DOCINFOW { size: std::mem::size_of::<DOCINFOW>() as i32, doc_name: title.as_ptr(), output: std::ptr::null(), datatype: std::ptr::null(), kind: 0 };
    unsafe {
        // HORZRES, VERTRES: the printable area in device pixels
        let (pw, ph) = (GetDeviceCaps(dc, 8), GetDeviceCaps(dc, 10));
        SetStretchBltMode(dc, 4); // HALFTONE
        if StartDocW(dc, &di) > 0 {
            // PD_PAGENUMS: only the pages asked for
            let (first, last) = if pd.flags & 0x2 != 0 { (pd.from_page.max(1) as usize, pd.to_page.max(pd.from_page) as usize) } else { (1, p.pages.len()) };
            for (w, h, rgba) in p.pages.iter().skip(first - 1).take(last + 1 - first) {
                // B G R X, as a DIB wants it
                let bgr: Vec<u8> = rgba.chunks_exact(4).flat_map(|c| [c[2], c[1], c[0], 0]).collect();
                let info = BITMAPINFO { size: 40, width: *w as i32, height: -(*h as i32), planes: 1, bit_count: 32, compression: 0, size_image: 0, x_ppm: 0, y_ppm: 0, clr_used: 0, clr_important: 0, colors: [0] };
                let (x, y, dw, dh) = on_paper(*w, *h, pw, ph);
                StartPage(dc);
                StretchDIBits(dc, x, y, dw, dh, 0, 0, *w as i32, *h as i32, bgr.as_ptr() as *const c_void, &info, 0, 0x00CC_0020);
                EndPage(dc);
            }
            EndDoc(dc);
        }
        DeleteDC(dc);
    }
}

#[link(name = "winspool")]
extern "system" {
    fn EnumPrintersW(flags: u32, name: *const u16, level: u32, buf: *mut u8, size: u32, needed: *mut u32, returned: *mut u32) -> BOOL;
    fn GetDefaultPrinterW(buf: *mut u16, size: *mut u32) -> BOOL;
    fn OpenPrinterW(name: *const u16, printer: *mut isize, defaults: *const c_void) -> BOOL;
    fn ClosePrinter(printer: isize) -> BOOL;
    fn DocumentPropertiesW(owner: HWND, printer: isize, name: *const u16, out: *mut u8, input: *const u8, mode: u32) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateDCW(driver: *const u16, device: *const u16, port: *const u16, mode: *const u8) -> isize;
    fn ResetDCW(dc: isize, mode: *const u8) -> isize;
}

/// A string Windows wrote: UTF-16 up to its nul.
unsafe fn from_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *p.add(n) != 0 && n < 4096 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

/// The printers this machine prints to (its own and those connected), by name, and which is the
/// default (EnumPrintersW level 4, GetDefaultPrinterW).
pub fn printers() -> (Vec<String>, Option<String>) {
    let mut out = Vec::new();
    // PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS
    let flags = 0x2 | 0x4;
    let (mut needed, mut count) = (0u32, 0u32);
    unsafe {
        EnumPrintersW(flags, std::ptr::null(), 4, std::ptr::null_mut(), 0, &mut needed, &mut count);
        if needed > 0 && needed < 16 << 20 {
            // u64s: the records' pointers stay aligned
            let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
            if EnumPrintersW(flags, std::ptr::null(), 4, buf.as_mut_ptr() as *mut u8, needed, &mut needed, &mut count) != 0 {
                // PRINTER_INFO_4W: pPrinterName, pServerName, Attributes
                let rec = std::mem::size_of::<usize>() * 2 + 8;
                let base = buf.as_ptr() as *const u8;
                for i in 0..count.min(4096) as usize {
                    let name = *(base.add(i * rec) as *const *const u16);
                    let n = from_wide(name);
                    if !n.is_empty() {
                        out.push(n);
                    }
                }
            }
        }
        let mut size = 0u32;
        GetDefaultPrinterW(std::ptr::null_mut(), &mut size);
        let default = if size > 0 && size < 4096 {
            let mut b = vec![0u16; size as usize];
            (GetDefaultPrinterW(b.as_mut_ptr(), &mut size) != 0).then(|| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]))
        } else {
            None
        };
        (out, default)
    }
}

/// A printer as the spooler tells of it (EnumPrintersW level 2): its name, whether it can print
/// now, what it says in Thai (พร้อม, ออฟไลน์, หยุดชั่วคราว, มีปัญหา) and how many jobs wait.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrinterState {
    pub name: String,
    pub ready: bool,
    pub words: String,
    pub jobs: u32,
}

/// What a printer's Attributes and Status (PRINTER_INFO_2W) say: ready, and the words for it.
pub fn printer_words(attributes: u32, status: u32, jobs: u32) -> (bool, String) {
    // PRINTER_ATTRIBUTE_WORK_OFFLINE; PRINTER_STATUS_OFFLINE, PAUSED, and the troubles (error,
    // paper jam, out, problem, no toner, the person needed, a door open, server unknown)
    let (ready, words) = if attributes & 0x400 != 0 || status & 0x80 != 0 {
        (false, "ออฟไลน์")
    } else if status & 0x1 != 0 {
        (false, "หยุดชั่วคราว")
    } else if status & (0x2 | 0x8 | 0x10 | 0x40 | 0x4_0000 | 0x10_0000 | 0x40_0000 | 0x80_0000) != 0 {
        (false, "มีปัญหา")
    } else {
        (true, "พร้อม")
    };
    if jobs > 0 {
        (ready, format!("{words} · {jobs} งานรอ"))
    } else {
        (ready, words.to_string())
    }
}

/// Every printer with its state now (level 2 asks a shared printer's server: a server that does
/// not answer is slow, so this is asked when the print page opens, not at every frame).
pub fn printer_states() -> Vec<PrinterState> {
    let mut out = Vec::new();
    let flags = 0x2 | 0x4;
    let (mut needed, mut count) = (0u32, 0u32);
    unsafe {
        EnumPrintersW(flags, std::ptr::null(), 2, std::ptr::null_mut(), 0, &mut needed, &mut count);
        if needed == 0 || needed >= 64 << 20 {
            return out;
        }
        let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
        if EnumPrintersW(flags, std::ptr::null(), 2, buf.as_mut_ptr() as *mut u8, needed, &mut needed, &mut count) == 0 {
            return out;
        }
        // PRINTER_INFO_2W: thirteen pointers (pPrinterName the second), then Attributes, Priority,
        // DefaultPriority, StartTime, UntilTime, Status, cJobs, AveragePPM
        let ptr = std::mem::size_of::<usize>();
        let rec = 13 * ptr + 8 * 4;
        let base = buf.as_ptr() as *const u8;
        let at = |i: usize, k: usize| *(base.add(i * rec + 13 * ptr + 4 * k) as *const u32);
        for i in 0..count.min(4096) as usize {
            let name = from_wide(*(base.add(i * rec + ptr) as *const *const u16));
            if name.is_empty() {
                continue;
            }
            let (attributes, status, jobs) = (at(i, 0), at(i, 5), at(i, 6));
            let (ready, words) = printer_words(attributes, status, jobs);
            out.push(PrinterState { name, ready, words, jobs });
        }
    }
    out
}

/// The printer's own settings window (its driver's: paper, trays, quality), started from `mode`
/// when given (a DEVMODEW this asked before); the settings chosen, or None when cancelled or the
/// printer cannot be opened. `owner`: the window it belongs to (0: the one in front).
pub fn printer_properties(printer: &str, owner: isize, mode: Option<&[u8]>) -> Option<Vec<u8>> {
    let name = wide(printer);
    let mut handle = 0isize;
    unsafe {
        if OpenPrinterW(name.as_ptr(), &mut handle, std::ptr::null()) == 0 {
            return None;
        }
        let owner = if owner == 0 { GetForegroundWindow() } else { owner };
        let size = DocumentPropertiesW(0, handle, name.as_ptr(), std::ptr::null_mut(), std::ptr::null(), 0);
        let mut out = vec![0u8; size.max(0) as usize + 64];
        let given = mode.filter(|m| m.len() >= 96 && m.len() <= out.len());
        // DM_IN_PROMPT | DM_OUT_BUFFER (| DM_IN_BUFFER): the driver's window, its answer written
        let flags = 4 | 2 | if given.is_some() { 8 } else { 0 };
        let input = given.map(|m| {
            let mut v = m.to_vec();
            v.resize(out.len(), 0);
            v
        });
        let ok = size > 0 && DocumentPropertiesW(owner, handle, name.as_ptr(), out.as_mut_ptr(), input.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null()), flags) == 1;
        ClosePrinter(handle);
        ok.then_some(out)
    }
}

/// What a DEVMODEW sets: the way round (Some(true) landscape), the paper, copies, sides (1-3) and
/// whether copies are collated, where its fields say they are set.
pub fn mode_settings(mode: &[u8]) -> (Option<bool>, Option<i16>, Option<u32>, Option<u8>, Option<bool>) {
    if mode.len() < 102 {
        return (None, None, None, None, None);
    }
    let fields = u32::from_le_bytes([mode[72], mode[73], mode[74], mode[75]]);
    let i16_at = |o: usize| i16::from_le_bytes([mode[o], mode[o + 1]]);
    (
        (fields & 0x1 != 0).then(|| i16_at(76) == 2),
        (fields & 0x2 != 0).then(|| i16_at(78)),
        (fields & 0x100 != 0).then(|| i16_at(86).max(1) as u32),
        (fields & 0x1000 != 0).then(|| i16_at(94).clamp(1, 3) as u8),
        (fields & 0x8000 != 0).then(|| i16_at(100) == 1),
    )
}

/// A print job: to which printer, under what name, how many copies (each whole, collated), one
/// or two sides (1 one side, 2 flipped on the long edge, 3 on the short), the paper's way (None:
/// the printer's own) and size (a DMPAPER number), and for a printer that writes a file
/// (Microsoft Print to PDF) the file, so no window asks for it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrintJob {
    pub printer: String,
    pub title: String,
    pub copies: u32,
    pub duplex: u8,
    pub landscape: Option<bool>,
    pub paper: Option<i16>,
    pub output: Option<std::path::PathBuf>,
    /// The pages' pictures' dots per inch: each is printed at its own size on the paper (0: made
    /// to fill the printable width).
    pub dpi: u32,
    /// Each page's own way round and paper, by its place among the pages (a document whose
    /// sections differ: a landscape Letter page among portrait A4 ones), where `landscape` and
    /// `paper` leave it to the page; a page with none: the job's.
    pub each: Vec<(Option<bool>, Option<i16>)>,
    /// The printer's own settings from its window ([`printer_properties`]), the job's start (what
    /// the job says is set over it).
    pub mode: Option<Vec<u8>>,
}

/// Prints `count` pages through the Windows spooler, each drawn when it is needed by `page(i)`
/// (width, height, R G B A at the job's dpi; only one page is kept at a time, so a long document
/// costs what one page does), each at its own size from the paper's corner (the printer's
/// unprintable margin taken off, so a page's margins land where they are). How many
/// sheets went to the spooler, or why none.
pub fn print_pages(job: &PrintJob, count: usize, page: &mut dyn FnMut(usize) -> Option<(u32, u32, Vec<u8>)>) -> Result<usize, String> {
    let name = wide(&job.printer);
    let mut handle = 0isize;
    unsafe {
        if OpenPrinterW(name.as_ptr(), &mut handle, std::ptr::null()) == 0 {
            return Err(format!("เปิดเครื่องพิมพ์ «{}» ไม่ได้", job.printer));
        }
        // the printer's settings (DEVMODEW), changed where the job says
        let size = DocumentPropertiesW(0, handle, name.as_ptr(), std::ptr::null_mut(), std::ptr::null(), 0);
        let mut mode = vec![0u8; size.max(0) as usize + 64];
        let got = size > 0 && DocumentPropertiesW(0, handle, name.as_ptr(), mode.as_mut_ptr(), std::ptr::null(), 2) >= 0;
        // the settings from the printer's own window, when they are of this driver's size
        if let Some(own) = job.mode.as_ref().filter(|m| got && m.len() >= 96 && m.len() <= mode.len()) {
            mode[..own.len()].copy_from_slice(own);
        }
        if got && mode.len() >= 96 {
            // dmFields at 72; dmOrientation 76, dmPaperSize 78, dmCopies 86, dmDuplex 94
            set_mode(&mut mode, job.landscape, job.paper);
            let mut fields = u32::from_le_bytes([mode[72], mode[73], mode[74], mode[75]]);
            if job.duplex > 0 {
                mode[94..96].copy_from_slice(&(job.duplex.clamp(1, 3) as i16).to_le_bytes());
                fields |= 0x1000;
            }
            mode[72..76].copy_from_slice(&fields.to_le_bytes());
            // DM_IN_BUFFER | DM_OUT_BUFFER: the driver checks what was changed
            let copy = mode.clone();
            DocumentPropertiesW(0, handle, name.as_ptr(), mode.as_mut_ptr(), copy.as_ptr(), 2 | 8);
        }
        ClosePrinter(handle);
        let driver = wide("WINSPOOL");
        let dc = CreateDCW(driver.as_ptr(), name.as_ptr(), std::ptr::null(), if got { mode.as_ptr() } else { std::ptr::null() });
        if dc == 0 {
            return Err(format!("เครื่องพิมพ์ «{}» ไม่รับงาน", job.printer));
        }
        let title = wide(if job.title.is_empty() { "Phai" } else { &job.title });
        let output = job.output.as_ref().map(|o| wide(&o.to_string_lossy()));
        let di = DOCINFOW { size: std::mem::size_of::<DOCINFOW>() as i32, doc_name: title.as_ptr(), output: output.as_ref().map(|o| o.as_ptr()).unwrap_or(std::ptr::null()), datatype: std::ptr::null(), kind: 0 };
        let (mut pw, mut ph) = (GetDeviceCaps(dc, 8), GetDeviceCaps(dc, 10));
        SetStretchBltMode(dc, 4);
        if StartDocW(dc, &di) <= 0 {
            DeleteDC(dc);
            return Err("เริ่มงานพิมพ์ไม่ได้".into());
        }
        let mut sheets = 0;
        // the paper in force: the job's, until a page asks for its own (ResetDC between pages)
        let mut now = (job.landscape, job.paper);
        for _ in 0..job.copies.clamp(1, 999) {
            for i in 0..count {
                let Some((w, h, rgba)) = page(i) else { continue };
                if rgba.len() < (w * h * 4) as usize {
                    continue;
                }
                let want = job.each.get(i).map(|&(l, p)| (l.or(job.landscape), p.or(job.paper))).unwrap_or((job.landscape, job.paper));
                if got && want != now {
                    set_mode(&mut mode, want.0, want.1);
                    if ResetDCW(dc, mode.as_ptr()) != 0 {
                        (pw, ph) = (GetDeviceCaps(dc, 8), GetDeviceCaps(dc, 10));
                    }
                    now = want;
                }
                let bgr: Vec<u8> = rgba.chunks_exact(4).flat_map(|c| [c[2], c[1], c[0], 0]).collect();
                let info = BITMAPINFO { size: 40, width: w as i32, height: -(h as i32), planes: 1, bit_count: 32, compression: 0, size_image: 0, x_ppm: 0, y_ppm: 0, clr_used: 0, clr_important: 0, colors: [0] };
                // LOGPIXELSX/Y 88/90, PHYSICALOFFSETX/Y 112/113
                let (dx, dy) = (GetDeviceCaps(dc, 88).max(1), GetDeviceCaps(dc, 90).max(1));
                let (ox, oy) = (GetDeviceCaps(dc, 112), GetDeviceCaps(dc, 113));
                let (x, y, dw, dh) = if job.dpi > 0 {
                    let k = |v: u32, d: i32| (v as f64 * d as f64 / job.dpi as f64).round() as i32;
                    (-ox, -oy, k(w, dx), k(h, dy))
                } else {
                    let (x, y, dw, dh) = on_paper(w, h, pw, ph);
                    (x, y, dw, dh)
                };
                StartPage(dc);
                StretchDIBits(dc, x, y, dw, dh, 0, 0, w as i32, h as i32, bgr.as_ptr() as *const c_void, &info, 0, 0x00CC_0020);
                EndPage(dc);
                sheets += 1;
            }
        }
        EndDoc(dc);
        DeleteDC(dc);
        Ok(sheets)
    }
}

/// A DEVMODEW changed to the paper's way round (dmOrientation at 76: 1 portrait, 2 landscape) and
/// size (dmPaperSize at 78), each marked in dmFields (72) as set; None leaves it as it is.
fn set_mode(mode: &mut [u8], landscape: Option<bool>, paper: Option<i16>) {
    if mode.len() < 96 {
        return;
    }
    let mut fields = u32::from_le_bytes([mode[72], mode[73], mode[74], mode[75]]);
    if let Some(l) = landscape {
        mode[76..78].copy_from_slice(&(if l { 2i16 } else { 1 }).to_le_bytes());
        fields |= 0x1;
    }
    if let Some(p) = paper {
        mode[78..80].copy_from_slice(&p.to_le_bytes());
        fields |= 0x2;
    }
    mode[72..76].copy_from_slice(&fields.to_le_bytes());
}

/// The paths in GetOpenFileNameW's answer: one path, or (many chosen) the folder then each name,
/// each ending in a nul, the whole ending in two.
pub fn picked_paths(buf: &[u16]) -> Vec<std::path::PathBuf> {
    let parts: Vec<String> = buf.split(|c| *c == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect();
    match parts.as_slice() {
        [] => Vec::new(),
        [one] => vec![std::path::PathBuf::from(one)],
        [dir, names @ ..] => names.iter().map(|n| std::path::Path::new(dir).join(n)).collect(),
    }
}

/// The system's Open dialog (commdlg): the files chosen, none when cancelled.
fn pick_files(owner: HWND, many: bool, dir: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut buf = vec![0u16; 32 * 1024];
    // the folder to open in, as the picker wants it: UTF-16 ending in a nought (kept alive past the call)
    let dir_w: Option<Vec<u16>> = dir.map(|d| d.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect());
    // the program's types first (pick_kinds_later), ทุกไฟล์ last
    let filter: Vec<u16> = pick_filter(&take_pick_kinds()).encode_utf16().collect();
    // OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_ALLOWMULTISELECT
    let flags = 0x0008_0000 | 0x0000_1000 | 0x0000_0008 | if many { 0x0000_0200 } else { 0 };
    let mut ofn = OPENFILENAMEW {
        size: std::mem::size_of::<OPENFILENAMEW>() as u32,
        owner,
        instance: 0,
        filter: filter.as_ptr(),
        custom_filter: std::ptr::null_mut(),
        max_cust_filter: 0,
        filter_index: 1,
        file: buf.as_mut_ptr(),
        max_file: buf.len() as u32,
        file_title: std::ptr::null_mut(),
        max_file_title: 0,
        initial_dir: dir_w.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
        title: std::ptr::null(),
        flags,
        file_offset: 0,
        file_extension: 0,
        def_ext: std::ptr::null(),
        cust_data: 0,
        hook: 0,
        template_name: std::ptr::null(),
        reserved_ptr: 0,
        reserved: 0,
        flags_ex: 0,
    };
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return Vec::new();
    }
    picked_paths(&buf)
}

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const WM_TIMER: u32 = 0x0113;
const WM_ENTERSIZEMOVE: u32 = 0x0231;
const WM_EXITSIZEMOVE: u32 = 0x0232;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_SYSCHAR: u32 = 0x0106;
const WM_KILLFOCUS: u32 = 0x0008;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_SETFOCUS: u32 = 0x0007;
const WM_QUERYENDSESSION: u32 = 0x0011;
const WM_ENDSESSION: u32 = 0x0016;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
const WM_POINTERUPDATE: u32 = 0x0245;
const WM_POINTERDOWN: u32 = 0x0246;
const WM_POINTERUP: u32 = 0x0247;
const WM_POINTERCAPTURECHANGED: u32 = 0x024C;
const PT_TOUCH: u32 = 2;
const PT_PEN: u32 = 3;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const WM_APPCOMMAND: u32 = 0x0319;
/// Shift+F10 or the keyboard's menu key (Windows makes both this, with -1 for where): the right
/// button's menu from the keyboard ([`crate::drawn::context_key`]).
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_DROPFILES: u32 = 0x0233;
const WM_NCMOUSEMOVE: u32 = 0x00A0;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_NCLBUTTONUP: u32 = 0x00A2;
const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
/// WM_NCHITTEST's answer over the maximise button: Windows 11 shows Snap layouts there.
const HTMAXBUTTON: isize = 9;
const WM_QUIT: u32 = 0x0012;
const WM_NCCALCSIZE: u32 = 0x0083;
const WM_NCHITTEST: u32 = 0x0084;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_SETCURSOR: u32 = 0x0020;
const WM_DPICHANGED: u32 = 0x02E0;
const WM_SETTINGCHANGE: u32 = 0x001A;

/// Windows' own pointer for a CSS shape (IDC_* in winuser.h); shapes Windows has none of take
/// the nearest (grab: the hand; zoom, copy, alias: the arrow).
pub fn idc(c: Cursor) -> usize {
    use Cursor::*;
    match c {
        None => 0,
        Default | ContextMenu | Alias | Copy | ZoomIn | ZoomOut => 32512, // IDC_ARROW
        Text | VerticalText => 32513,                                    // IDC_IBEAM
        Wait => 32514,                                                   // IDC_WAIT
        Crosshair | Cell => 32515,                                       // IDC_CROSS
        NwseResize | NwResize | SeResize => 32642,                       // IDC_SIZENWSE
        NeswResize | NeResize | SwResize => 32643,                       // IDC_SIZENESW
        EwResize | EResize | WResize | ColResize => 32644,               // IDC_SIZEWE
        NsResize | NResize | SResize | RowResize => 32645,               // IDC_SIZENS
        Move | AllScroll | Grabbing => 32646,                            // IDC_SIZEALL
        NotAllowed | NoDrop => 32648,                                    // IDC_NO
        Pointer | Grab => 32649,                                         // IDC_HAND
        Progress => 32650,                                               // IDC_APPSTARTING
        Help => 32651,                                                   // IDC_HELP
    }
}

/// What the window was told, kept for the loop (the window procedure only notes it down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ev {
    Close,
    Size(i32, i32),
    Paint,
    Move(i32, i32),
    /// evdev's button code (as Phai Desktop's), down or up.
    Button(u32, bool),
    /// Scrolled, in pixels, down positive.
    Wheel(i32, i32, f32),
    /// Scrolled across (a tilted wheel, two fingers sideways on a touchpad), in pixels, right positive.
    WheelAcross(i32, i32, f32),
    /// A command of the system's ([`crate::drawn::AppCommand`]: the mouse's side buttons...).
    Command(crate::drawn::AppCommand),
    /// Two fingers drawn apart (steps positive) or together about (x, y): zoom, as Ctrl with the wheel.
    Zoom(i32, i32, i32),
    /// Files dropped at (x, y): their names wait in DROPPED (an event is copied, a list is not).
    Dropped(i32, i32),
    /// Words or a link dropped from another program at (x, y), device pixels.
    DroppedWords(i32, i32),
    /// A notification of the program's was clicked.
    NoteClicked,
    /// Something was copied (WM_CLIPBOARDUPDATE).
    Copied,
    /// The words an IME is composing changed ([`COMPOSED`]).
    Composing,
    /// The computer woke from sleep.
    Woke,
    /// Another copy of the program handed over (`sys::single_instance`).
    Another,
    /// A pen at (x, y), device pixels.
    Pen(i32, i32, crate::sys::Pen),
    Key(Key),
    /// Alt alone or with a key ([`crate::drawn::alt_key`]).
    Alt(Alt),
    /// Where the next letter's key is on the keyboard ([`crate::drawn::key_place`]), said just before it.
    Place(Option<char>),
    /// The window moved to a screen of another scale: its DPI (96 is 100 %).
    Dpi(u32),
    /// Windows' settings changed (text size, theme... they come in bursts, mostly unrelated).
    Settings,
    /// Shift+F10 or the menu key: the right button's menu where the keyboard is.
    ContextKey,
}

/// A settings message asks for a redraw only when the program follows the desktop's text size and
/// that size is now another one; many messages in a row cost one cheap read each and one redraw.
fn text_size_changed(followed: bool, before: Option<f32>, now: Option<f32>) -> bool {
    followed && now.is_some() && now != before
}

/// A frameless window's own buttons: (minimize, maximize, close) in a window `w` device pixels
/// wide, at the window's scale.
pub fn window_buttons(w: i32) -> [Rect; 3] {
    let s = scale();
    let bw = (WINDOW_BUTTONS as f32 / 3.0 * s).round() as i32;
    let bh = (34.0 * s).round() as i32;
    [Rect::new(w - 3 * bw, 0, bw, bh), Rect::new(w - 2 * bw, 0, bw, bh), Rect::new(w - bw, 0, bw, bh)]
}

/// Makes the window's painter (the form's units, drawn sharp at `scale`) and gives it to `f`.
fn with_painter<R>(c: &mut Canvas, look: &mut phai_display::shell::Look, scale: f32, f: impl FnOnce(&mut dyn Painter) -> R) -> R {
    let mut sf = Surface { c, look };
    let mut s = Scaled { inner: &mut sf, scale };
    f(&mut s)
}

/// What Windows is told is at (x, y) in a frameless window `w` x `h` (WM_NCHITTEST): its edges
/// to resize (unless maximized), its own buttons and the program's drag areas.
pub fn frame_hit(x: i32, y: i32, w: i32, h: i32, maximized: bool, drag: &[Rect]) -> isize {
    const E: i32 = 6;
    if !maximized {
        let (l, r, t, b) = (x < E, x >= w - E, y < E, y >= h - E);
        match (l, r, t, b) {
            (true, _, true, _) => return 13,  // HTTOPLEFT
            (_, true, true, _) => return 14,  // HTTOPRIGHT
            (true, _, _, true) => return 16,  // HTBOTTOMLEFT
            (_, true, _, true) => return 17,  // HTBOTTOMRIGHT
            (true, _, _, _) => return 10,     // HTLEFT
            (_, true, _, _) => return 11,     // HTRIGHT
            (_, _, true, _) => return 12,     // HTTOP
            (_, _, _, true) => return 15,     // HTBOTTOM
            _ => {}
        }
    }
    let [_, max, _] = window_buttons(w);
    if max.contains(x, y) {
        // Windows 11's Snap layouts open over it; its presses come back as WM_NCLBUTTON*
        return HTMAXBUTTON;
    }
    if window_buttons(w).iter().any(|r| r.contains(x, y)) {
        return 1; // HTCLIENT: phai-app's own buttons
    }
    if drag.iter().any(|r| r.contains(x, y)) {
        return 2; // HTCAPTION
    }
    1
}

thread_local! {
    static FRAMELESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DRAG: RefCell<Vec<Rect>> = const { RefCell::new(Vec::new()) };
    /// The files of the last drop, for Ev::Dropped.
    static DROPPED: RefCell<Vec<std::path::PathBuf>> = const { RefCell::new(Vec::new()) };
    /// The words of the last drop, for Ev::DroppedWords.
    static DROPPED_WORDS: RefCell<String> = const { RefCell::new(String::new()) };
    static EVENTS: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    /// Fingers on a touch screen, made into clicks, scrolls and zooms (touch.rs).
    static TOUCH: RefCell<Option<crate::drawn::touch::Touch>> = const { RefCell::new(None) };
    static HIGH: RefCell<Option<u16>> = const { RefCell::new(None) };
    /// The pointer's shape over the window's inside now (an IDC_*; 0: none).
    static SHAPE: std::cell::Cell<usize> = const { std::cell::Cell::new(32512) };
    /// Alt went down and nothing else since: its release is Alt alone.
    static ALT_ALONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The place of the key last pressed, for the letter it types next (WM_CHAR).
    static PLACE_DOWN: std::cell::Cell<Option<char>> = const { std::cell::Cell::new(None) };
    /// Windows holds the window in its own loop (moved by its title bar, resized by an edge,
    /// WM_ENTERSIZEMOVE to WM_EXITSIZEMOVE): `run`'s loop waits inside DispatchMessageW meanwhile.
    static SIZE_MOVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// One turn of `run`'s loop (the events taken, the springs stepped, drawn when anything
    /// changed), for the window procedure to take while Windows holds the window; None outside `run`.
    static STEP: std::cell::Cell<Option<*mut dyn FnMut() -> Option<io::Result<()>>>> = const { std::cell::Cell::new(None) };
    /// The step is running: a message it causes itself (SetWindowPos sends WM_SIZE) never runs it again inside.
    /// The text box with the keyboard, in the window's pixels (x, y, width, height): an IME's
    /// words and choices open at it (Chinese, Japanese, Korean; Thai is typed without one).
    static IME_AT: std::cell::Cell<Option<[i32; 4]>> = const { std::cell::Cell::new(None) };
    /// The IME composes in our own box (its words drawn there, underlined), not in its window.
    static INLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The words an IME is composing now and its caret in them (a byte); empty: none.
    static COMPOSED: RefCell<(String, usize)> = const { RefCell::new((String::new(), 0)) };
    static IN_STEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What a step taken while Windows held the window ended the program with, for `run` to give.
    static ENDED: RefCell<Option<io::Result<()>>> = const { RefCell::new(None) };
}

/// The timer that turns `run`'s loop while Windows holds the window (as the loop's own 16 ms wait).
const STEP_TIMER: usize = 0x5048; // "PH"

/// Takes one turn of `run`'s loop from the window procedure, while Windows holds the window: the
/// window drawn at its new size as an edge is dragged, the springs and the program's ticks going on as
/// it is moved. Never inside a turn already running, never once the program has ended.
/// A turn of `run`'s loop now, whatever Windows is doing (the session ending: the program saves
/// before the process is ended), unless one is already turning.
fn step_now() {
    if IN_STEP.with(|s| s.get()) {
        return;
    }
    let Some(step) = STEP.with(|s| s.get()) else { return };
    IN_STEP.with(|s| s.set(true));
    // SAFETY: as in `step_held`
    let ended = unsafe { (*step)() };
    IN_STEP.with(|s| s.set(false));
    if let Some(e) = ended {
        STEP.with(|s| s.set(None));
        ENDED.with(|d| *d.borrow_mut() = Some(e));
    }
}

/// An IME starts composing: its words over the text box with the keyboard, its choices under it.
fn place_ime(h: HWND) {
    let Some([x, y, _, hgt]) = IME_AT.with(|a| a.get()) else { return };
    unsafe {
        let c = ImmGetContext(h);
        if c == 0 {
            return;
        }
        let comp = CompositionForm { style: 0x0002, at: [x + 4, y + 2], area: [0; 4] }; // CFS_POINT
        ImmSetCompositionWindow(c, &comp);
        // CFS_EXCLUDE: the choices never cover the box
        let cand = CandidateForm { index: 0, style: 0x0080, at: [x, y + hgt], area: [x, y, x + 1, y + hgt] };
        ImmSetCandidateWindow(c, &cand);
        ImmReleaseContext(h, c);
    }
}

fn step_held() {
    if !SIZE_MOVE.with(|m| m.get()) || IN_STEP.with(|s| s.get()) {
        return;
    }
    let Some(step) = STEP.with(|s| s.get()) else { return };
    IN_STEP.with(|s| s.set(true));
    // SAFETY: STEP is set only by `run` for the life of its loop, to a closure that lives on its
    // stack; `run` is inside DispatchMessageW now (not inside the closure: IN_STEP), so nothing else
    // holds it
    let ended = unsafe { (*step)() };
    IN_STEP.with(|s| s.set(false));
    if let Some(e) = ended {
        STEP.with(|s| s.set(None));
        ENDED.with(|d| *d.borrow_mut() = Some(e));
    }
}

/// Shows shape `idc` (0: no pointer).
fn show_shape(idc: usize) {
    unsafe { SetCursor(if idc == 0 { 0 } else { LoadCursorW(0, idc) }) };
}

/// The key a WM_KEYDOWN is with Ctrl held: a letter (lower case), a digit, `=`, `-`, `[`, `]`, `.`, `,`,
/// `;` (Excel's Ctrl+; today's date, Ctrl+Shift+; the time) or a space (by the key's place, whatever the keyboard's language: Ctrl+] in Thai too, as Office takes
/// it; Ctrl+Shift+. is Office's Ctrl+Shift+>).
pub fn ctrl_key(vk: usize, shift: bool) -> Option<Key> {
    let c = match vk {
        0x41..=0x5A => (vk as u8 + 32) as char,
        0x30..=0x39 => vk as u8 as char,
        0xBB | 0x6B => '=', // VK_OEM_PLUS, VK_ADD
        0xBD | 0x6D => '-', // VK_OEM_MINUS, VK_SUBTRACT
        0xDB => '[',        // VK_OEM_4
        0xDD => ']',        // VK_OEM_6
        0xBE => '.',        // VK_OEM_PERIOD
        0xBC => ',',        // VK_OEM_COMMA
        0xBA => ';',        // VK_OEM_1: Excel's Ctrl+; and Ctrl+Shift+; (ตารางไผ่ 2026-12-11)
        0x20 => ' ',        // VK_SPACE
        0x09 => '\t',       // VK_TAB: Ctrl+Tab and Ctrl+Shift+Tab (a browser's next and last tab)
        _ => return None,
    };
    Some(Key::Ctrl(c, shift))
}

fn note(e: Ev) {
    EVENTS.with(|q| q.borrow_mut().push(e));
}

/// What the fingers did, as the window's own events (in device pixels, as the mouse's).
fn touch_gestures(gs: Vec<crate::drawn::touch::Gesture>) {
    use crate::drawn::touch::Gesture as G;
    for g in gs {
        note(match g {
            G::Move(x, y) => Ev::Move(x, y),
            G::Button(b, down) => Ev::Button(b, down),
            G::Scroll(x, y, across, down) => {
                if across != 0.0 {
                    note(Ev::WheelAcross(x, y, across));
                }
                if down == 0.0 {
                    continue;
                }
                Ev::Wheel(x, y, down)
            }
            G::Zoom(x, y, n) => Ev::Zoom(x, y, n),
        });
    }
}

/// Each turn of the loop: a fling's next step, a finger held long enough to be a right click.
fn touch_frame() {
    let gs = TOUCH.with(|t| t.borrow_mut().as_mut().filter(|t| t.busy()).map(|t| t.frame(std::time::Instant::now())));
    if let Some(gs) = gs {
        touch_gestures(gs);
    }
}

/// A key pressed for the person (a text box's menu row): taken in the loop's next turn, as if
/// typed, the clipboard with it.
pub fn key_later(k: Key) {
    note(Ev::Key(k));
}

fn lo(l: isize) -> i32 {
    (l & 0xFFFF) as u16 as i16 as i32
}
fn hi(l: isize) -> i32 {
    ((l >> 16) & 0xFFFF) as u16 as i16 as i32
}

/// A key with Alt held (WM_SYSKEYDOWN, or WM_KEYDOWN with Ctrl and Alt): [`Alt::With`] the key by
/// its virtual-key code where it is named (arrows, F-keys) and else by its place (`scan`, the scan code:
/// the US layout's letter there, so Alt+H is Alt+H with Thai typed). None for Alt, Shift and Ctrl
/// themselves, and for keys that are neither.
pub fn alt_chord(vk: usize, scan: u16, ctrl: bool, shift: bool) -> Option<Alt> {
    if matches!(vk, 0x10..=0x12 | 0xA0..=0xA5) {
        return None;
    }
    let plain = if (0x70..=0x7B).contains(&vk) {
        Key::F((vk - 0x6F) as u8)
    } else if let Some(k) = key_of_vk(vk) {
        k
    } else {
        Key::Char(phai_input::US.char(scan, false)?)
    };
    Alt::with(plain, ctrl, shift)
}

/// The place (the US layout's letter, lower case) of a key by its scan code, for [`crate::drawn::key_place`].
pub fn place_of_scan(scan: u16) -> Option<char> {
    phai_input::US.char(scan, false)
}

/// The key a WM_KEYDOWN's virtual-key code is, for the keys that are not typed letters.
pub fn key_of_vk(vk: usize) -> Option<Key> {
    Some(match vk {
        0x0D => Key::Enter,
        0x08 => Key::Backspace,
        0x2E => Key::Delete,
        0x1B => Key::Escape,
        0x09 => Key::Tab,
        0x25 => Key::Left,
        0x26 => Key::Up,
        0x27 => Key::Right,
        0x28 => Key::Down,
        0x24 => Key::Home,
        0x23 => Key::End,
        0x21 => Key::PageUp,
        0x22 => Key::PageDown,
        _ => return None,
    })
}

/// A WM_CHAR's UTF-16 unit as a typed letter (a pair of surrogates makes one; control characters
/// are not letters: they came as WM_KEYDOWN).
pub fn char_of(unit: u16, high: &mut Option<u16>) -> Option<char> {
    match unit {
        0xD800..=0xDBFF => {
            *high = Some(unit);
            None
        }
        0xDC00..=0xDFFF => high.take().and_then(|h| char::decode_utf16([h, unit]).next()?.ok()),
        u if u < 0x20 || u == 0x7F => None,
        u => char::from_u32(u as u32),
    }
}

unsafe extern "system" fn proc_(h: HWND, m: u32, w: usize, l: isize) -> isize {
    let frameless = FRAMELESS.with(|f| f.get());
    match m {
        // no title bar: the whole window is the program's (when maximized, Windows puts the
        // frame beyond the screen's edge: kept inside)
        WM_NCCALCSIZE if frameless && w != 0 => {
            if unsafe { IsZoomed(h) } != 0 {
                let r = l as *mut RECT;
                unsafe {
                    let fx = GetSystemMetrics(32) + GetSystemMetrics(92); // SM_CXFRAME + SM_CXPADDEDBORDER
                    let fy = GetSystemMetrics(33) + GetSystemMetrics(92);
                    (*r).left += fx;
                    (*r).right -= fx;
                    (*r).top += fy;
                    (*r).bottom -= fy;
                }
            }
            return 0;
        }
        WM_NCHITTEST if frameless => {
            let mut p = [lo(l), hi(l)];
            let mut rc = RECT::default();
            unsafe {
                ScreenToClient(h, &mut p);
                GetClientRect(h, &mut rc);
            }
            let maxed = unsafe { IsZoomed(h) } != 0;
            return DRAG.with(|d| frame_hit(p[0], p[1], rc.right, rc.bottom, maxed, &d.borrow()));
        }
        WM_MOUSELEAVE => note(Ev::Move(-1, -1)),
        // over the maximise button (HTMAXBUTTON, for Snap layouts) the pointer is Windows'
        // non-client one: told as on the inside, so the button lights and a click works as before;
        // Windows draws nothing of its own there
        WM_NCMOUSEMOVE if frameless => {
            if w as isize == HTMAXBUTTON {
                // TME_LEAVE | TME_NONCLIENT: told when it leaves the button
                let mut t = TRACKMOUSEEVENT { size: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: 0x2 | 0x10, hwnd: h, hover_time: 0 };
                unsafe { TrackMouseEvent(&mut t) };
                let mut p = [lo(l), hi(l)];
                unsafe { ScreenToClient(h, &mut p) };
                note(Ev::Move(p[0], p[1]));
                return 0;
            }
            return unsafe { DefWindowProcW(h, m, w, l) };
        }
        WM_NCMOUSELEAVE if frameless => note(Ev::Move(-1, -1)),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONUP | WM_NCLBUTTONDBLCLK if frameless && w as isize == HTMAXBUTTON => {
            let mut p = [lo(l), hi(l)];
            unsafe { ScreenToClient(h, &mut p) };
            note(Ev::Move(p[0], p[1]));
            // a double click is a press (its up comes after); the button acts as it is let go
            note(Ev::Button(phai_input::BTN_LEFT as u32, m != WM_NCLBUTTONUP));
            return 0;
        }
        // files dragged from File Explorer and let go (only when the program takes files)
        WM_DROPFILES => {
            let drop = w as isize;
            let n = unsafe { DragQueryFileW(drop, 0xFFFF_FFFF, std::ptr::null_mut(), 0) };
            let mut files = Vec::new();
            for i in 0..n.min(1000) {
                let len = unsafe { DragQueryFileW(drop, i, std::ptr::null_mut(), 0) };
                let mut buf = vec![0u16; len as usize + 1];
                let got = unsafe { DragQueryFileW(drop, i, buf.as_mut_ptr(), buf.len() as u32) };
                buf.truncate(got as usize);
                use std::os::windows::ffi::OsStringExt;
                files.push(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf)));
            }
            let mut p = [0i32; 2];
            unsafe {
                DragQueryPoint(drop, &mut p);
                DragFinish(drop);
            }
            if !files.is_empty() {
                DROPPED.with(|d| *d.borrow_mut() = files);
                note(Ev::Dropped(p[0], p[1]));
            }
        }
        // to a screen of another scale: the size Windows suggests, then drawn at the new scale
        WM_DPICHANGED => {
            let r = l as *const RECT;
            unsafe { SetWindowPos(h, 0, (*r).left, (*r).top, (*r).right - (*r).left, (*r).bottom - (*r).top, 0x0004 | 0x0010) };
            note(Ev::Dpi((w & 0xFFFF) as u32));
        }
        WM_SETTINGCHANGE => note(Ev::Settings),
        // the window's inside: the shape the form or the program wants there (the edges keep
        // Windows' own resize shapes)
        WM_SETCURSOR if lo(l) == 1 => {
            show_shape(SHAPE.with(|s| s.get()));
            return 1;
        }
        WM_CLOSE => note(Ev::Close),
        // Windows signs out, restarts or shuts down: yes; then the program is told it closes and
        // saves now, in a turn of its own, before Windows ends the process
        WM_QUERYENDSESSION => return 1,
        WM_ENDSESSION => {
            if w != 0 {
                note(Ev::Close);
                step_now();
            }
            return 0;
        }
        // the keyboard back: the caret and the chosen rows drawn in focus again
        WM_SETFOCUS => note(Ev::Paint),
        // a screen taken away (a laptop off its dock): the window brought back onto one
        WM_DISPLAYCHANGE => unsafe {
            if MonitorFromWindow(h, 0) == 0 {
                SetWindowPos(h, 0, 40, 40, 0, 0, 0x0001 | 0x0004); // SWP_NOSIZE | SWP_NOZORDER
            }
        },
        // an IME composes: in the text box with the keyboard, drawn there as the words will stand
        // (Windows' own window over it only when no box of ours has the keyboard: a program's own
        // drawing that takes letters)
        WM_IME_STARTCOMPOSITION => {
            place_ime(h);
            let inline = IME_AT.with(|a| a.get()).is_some();
            INLINE.with(|i| i.set(inline));
            if !inline {
                return unsafe { DefWindowProcW(h, m, w, l) };
            }
        }
        WM_IME_COMPOSITION if INLINE.with(|i| i.get()) => unsafe {
            let c = ImmGetContext(h);
            if c != 0 {
                // the words given first (typed, as any letter), then what is being composed after them
                if l & GCS_RESULTSTR != 0 {
                    for ch in ime_string(c, GCS_RESULTSTR as u32).chars().filter(|ch| !ch.is_control()) {
                        note(Ev::Key(Key::Char(ch)));
                    }
                }
                if l & GCS_COMPSTR != 0 {
                    let words = ime_string(c, GCS_COMPSTR as u32);
                    let at = if l & GCS_CURSORPOS != 0 { ImmGetCompositionStringW(c, GCS_CURSORPOS as u32, std::ptr::null_mut(), 0).max(0) as usize } else { words.encode_utf16().count() };
                    let at = utf16_to_byte(&words, at);
                    COMPOSED.with(|c| *c.borrow_mut() = (words, at));
                    note(Ev::Composing);
                } else if l & GCS_RESULTSTR != 0 || l == 0 {
                    COMPOSED.with(|c| *c.borrow_mut() = (String::new(), 0));
                    note(Ev::Composing);
                }
                ImmReleaseContext(h, c);
            }
            place_ime(h);
        },
        WM_IME_ENDCOMPOSITION if INLINE.with(|i| i.get()) => {
            INLINE.with(|i| i.set(false));
            COMPOSED.with(|c| *c.borrow_mut() = (String::new(), 0));
            note(Ev::Composing);
        }
        // the tray icon of a notification goes with the window, and the clipboard's word of it
        WM_DESTROY => {
            crate::drag::stop_taking_drops(windows::Win32::Foundation::HWND(h as *mut _));
            crate::drawn::taskbar::remove_tray(h);
            crate::sys::listen_to_clipboard(h, false);
        }
        crate::sys::WM_CLIPBOARDUPDATE => note(Ev::Copied),
        crate::sys::WM_POWERBROADCAST if w == crate::sys::PBT_APMRESUMEAUTOMATIC => note(Ev::Woke),
        crate::sys::WM_ANOTHER => note(Ev::Another),
        // a notification clicked: the window to the front, the program told
        m if m == crate::drawn::taskbar::TRAY_MESSAGE => {
            if (l as u32 & 0xFFFF) == crate::drawn::taskbar::BALLOON_CLICKED {
                crate::drawn::taskbar::bring_forward(h);
                note(Ev::NoteClicked);
            }
        }
        WM_SIZE => {
            note(Ev::Size(lo(l), hi(l)));
            // an edge dragged: drawn at the new size now, not when the button is let go
            step_held();
        }
        // Windows' own loop for moving and resizing: `run`'s loop is turned by a timer meanwhile
        WM_ENTERSIZEMOVE => {
            SIZE_MOVE.with(|m| m.set(true));
            unsafe { SetTimer(h, STEP_TIMER, 16, std::ptr::null()) };
        }
        WM_EXITSIZEMOVE => {
            SIZE_MOVE.with(|m| m.set(false));
            unsafe { KillTimer(h, STEP_TIMER) };
        }
        WM_TIMER if w == STEP_TIMER => step_held(),
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            unsafe {
                BeginPaint(h, &mut ps);
                EndPaint(h, &ps);
            }
            note(Ev::Paint);
        }
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            // told when the pointer leaves, so nothing stays lit
            let mut t = TRACKMOUSEEVENT { size: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: 2, hwnd: h, hover_time: 0 };
            unsafe { TrackMouseEvent(&mut t) };
            note(Ev::Move(lo(l), hi(l)));
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            ALT_ALONE.with(|a| a.set(false));
            // words being composed are typed where they are before the click moves the keyboard
            if INLINE.with(|i| i.get()) {
                end_composing(h, true);
            }
            unsafe { SetCapture(h) };
            note(Ev::Move(lo(l), hi(l)));
            note(Ev::Button(button(m), true));
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            unsafe { ReleaseCapture() };
            note(Ev::Move(lo(l), hi(l)));
            note(Ev::Button(button(m), false));
        }
        // a finger on a touch screen (a pen and the mouse go on to Windows, which makes them mouse
        // messages): taken here, so Windows makes no mouse messages of it
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
            let id = (w & 0xFFFF) as u32;
            let mut kind = 0u32;
            if unsafe { GetPointerType(id, &mut kind) } == 0 || kind != PT_TOUCH {
                // a pen: its pressure, tilt and end told first, then Windows makes the mouse of it
                if kind == PT_PEN && m != WM_POINTERCAPTURECHANGED {
                    if let Some(pen) = crate::sys::pen_of_pointer(id) {
                        let mut p = [lo(l), hi(l)];
                        unsafe { ScreenToClient(h, &mut p) };
                        note(Ev::Pen(p[0], p[1], pen));
                    }
                }
                return unsafe { DefWindowProcW(h, m, w, l) };
            }
            let mut p = [lo(l), hi(l)];
            unsafe { ScreenToClient(h, &mut p) };
            let (x, y) = (p[0] as f32, p[1] as f32);
            let cancelled = (w >> 16) & 0x8000 != 0 || m == WM_POINTERCAPTURECHANGED;
            let now = std::time::Instant::now();
            ALT_ALONE.with(|a| a.set(false));
            let gestures = TOUCH.with(|t| {
                let mut t = t.borrow_mut();
                let t = t.get_or_insert_with(|| crate::drawn::touch::Touch::new(scale()));
                t.set_scale(scale());
                match m {
                    WM_POINTERDOWN => t.down(id, x, y, now),
                    WM_POINTERUPDATE => t.moved(id, x, y, now),
                    _ => t.up(id, x, y, now, cancelled),
                }
            });
            touch_gestures(gestures);
            return 0;
        }
        WM_MOUSEWHEEL => {
            // the wheel's place is on the screen; a notch is 120, turned away from the person
            // (positive) to read what is above
            let mut p = [lo(l), hi(l)];
            unsafe { ScreenToClient(h, &mut p) };
            let notches = hi(w as isize) as f32 / 120.0;
            note(Ev::Wheel(p[0], p[1], -notches * 48.0));
        }
        WM_MOUSEHWHEEL => {
            // tilted (or two fingers sideways): 120 a notch, to the right positive
            let mut p = [lo(l), hi(l)];
            unsafe { ScreenToClient(h, &mut p) };
            let notches = hi(w as isize) as f32 / 120.0;
            note(Ev::WheelAcross(p[0], p[1], notches * 48.0));
        }
        // the mouse's side buttons (Windows' own WM_XBUTTONUP makes them this) and a keyboard's
        // browser keys: taken as done; any other command goes on to Windows (volume, media...)
        WM_CONTEXTMENU if l == -1 => {
            note(Ev::ContextKey);
            return 0;
        }
        WM_APPCOMMAND => match crate::drawn::AppCommand::from_windows(((l >> 16) as u32) & 0x0FFF) {
            Some(c) => {
                note(Ev::Command(c));
                return 1;
            }
            None => return unsafe { DefWindowProcW(h, m, w, l) },
        },
        // Alt's keys: Alt with a key comes as [`Alt::With`] (Alt+F4, Alt+Tab, Alt+Space and Alt+Esc
        // stay Windows'), F10 as F10, Alt pressed and let go alone as [`Alt::Alone`] (Word's KeyTips);
        // none of them opens the system's menu mode
        WM_SYSKEYDOWN => {
            let scan = ((l >> 16) & 0xFF) as u16;
            let repeat = (l >> 30) & 1 != 0;
            let shift = unsafe { GetKeyState(0x10) } < 0;
            let alt = unsafe { GetKeyState(0x12) } < 0;
            if w == 0x12 {
                if !repeat {
                    ALT_ALONE.with(|a| a.set(true));
                }
                return 0;
            }
            ALT_ALONE.with(|a| a.set(false));
            // Shift+F10: the right button's menu where the keyboard is, as the menu key ([`crate::drawn::context_key`])
            if !alt && w == 0x79 && shift {
                note(Ev::ContextKey);
                return 0;
            }
            if !alt && w == 0x79 {
                note(Ev::Key(Key::F(10)));
                return 0;
            }
            // Windows' own: close, switch, the window's menu
            if matches!(w, 0x73 | 0x09 | 0x20 | 0x1B) {
                return unsafe { DefWindowProcW(h, m, w, l) };
            }
            if let Some(a) = alt_chord(w, scan, false, shift) {
                note(Ev::Alt(a));
                return 0;
            }
            return unsafe { DefWindowProcW(h, m, w, l) };
        }
        WM_SYSKEYUP | WM_KEYUP if w == 0x12 => {
            if ALT_ALONE.with(|a| a.replace(false)) {
                note(Ev::Alt(Alt::Alone));
            }
            return 0;
        }
        // Alt+letter's character: taken (Windows would ring for a menu it has not); Alt+Space opens the
        // window's menu as ever
        WM_SYSCHAR if w != 0x20 => return 0,
        WM_KILLFOCUS => {
            ALT_ALONE.with(|a| a.set(false));
            return unsafe { DefWindowProcW(h, m, w, l) };
        }
        WM_KEYDOWN => {
            ALT_ALONE.with(|a| a.set(false));
            let ctrl = unsafe { GetKeyState(0x11) } < 0;
            let shift = unsafe { GetKeyState(0x10) } < 0;
            let alt = unsafe { GetKeyState(0x12) } < 0;
            let scan = ((l >> 16) & 0xFF) as u16;
            PLACE_DOWN.with(|p| p.set(place_of_scan(scan)));
            // Ctrl and Alt together come here, not as WM_SYSKEYDOWN
            if let (true, true, Some(a)) = (ctrl, alt, alt_chord(w, scan, ctrl, shift)) {
                note(Ev::Alt(a));
            } else if let (true, Some(k)) = (ctrl, ctrl_key(w, shift)) {
                note(Ev::Key(k));
            } else if (0x70..=0x7B).contains(&w) {
                // with Ctrl held: Ctrl+F2 (Outlook's categories), never a plain F2
                let n = (w - 0x6F) as u8;
                note(Ev::Key(if ctrl { Key::CtrlF(n, shift) } else { Key::F(n) }));
            } else if let Some(k) = key_of_vk(w) {
                note(Ev::Key(if k == Key::Tab && shift { Key::BackTab } else { k }));
            }
        }
        // Ctrl+Space was told as Key::Ctrl(' '): its space is not typed as well (AltGr, Ctrl with Alt,
        // types what its layout gives)
        WM_CHAR if w == 0x20 && unsafe { GetKeyState(0x11) } < 0 && unsafe { GetKeyState(0x12) } >= 0 => {}
        WM_CHAR => {
            if let Some(c) = HIGH.with(|hg| char_of(w as u16, &mut hg.borrow_mut())) {
                note(Ev::Place(PLACE_DOWN.with(|p| p.get())));
                note(Ev::Key(Key::Char(c)));
            }
        }
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    0
}

fn button(m: u32) -> u32 {
    match m {
        WM_RBUTTONDOWN | WM_RBUTTONUP => phai_input::BTN_RIGHT as u32,
        WM_MBUTTONDOWN | WM_MBUTTONUP => phai_input::BTN_MIDDLE as u32,
        _ => phai_input::BTN_LEFT as u32,
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// How many times a second the screen shows a new picture (60, 120, 144...): Windows' VREFRESH
/// of the screen; 60 when it does not say.
pub fn refresh_rate() -> u32 {
    #[link(name = "gdi32")]
    extern "system" {
        fn GetDeviceCaps(dc: isize, index: i32) -> i32;
    }
    unsafe {
        let dc = GetDC(0);
        // VREFRESH
        let hz = GetDeviceCaps(dc, 116);
        ReleaseDC(0, dc);
        if hz > 1 { hz as u32 } else { 60 }
    }
}

/// Where the program's window is on its screen (see [`super::screen_place`]): the monitor it is
/// most on, that monitor's work area (without the taskbar) and the window with its frame, in the
/// screen's own pixels. None before the window opens or when Windows does not say.
pub fn screen_place() -> Option<super::ScreenPlace> {
    let h = window();
    if h == 0 {
        return None;
    }
    let rect = |r: RECT| Rect { x: r.left, y: r.top, w: (r.right - r.left).max(0), h: (r.bottom - r.top).max(0) };
    let mut w = RECT::default();
    let mut mi = MONITORINFO { size: std::mem::size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
    // MONITOR_DEFAULTTONEAREST: a window off every screen still gets the nearest one
    unsafe {
        if GetWindowRect(h, &mut w) == 0 || GetMonitorInfoW(MonitorFromWindow(h, 2), &mut mi) == 0 {
            return None;
        }
    }
    Some(super::ScreenPlace { screen: rect(mi.monitor), work: rect(mi.work), window: rect(w) })
}

/// The program's window (0 before it opens).
pub fn window() -> HWND {
    WOKEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// The window's big icon (its class's, the program's first icon resource).
pub fn window_icon(h: HWND) -> isize {
    if h == 0 {
        return 0;
    }
    unsafe { GetClassLongPtrW(h, -14) as isize } // GCLP_HICON
}

/// The open window, for [`wake`] (any thread may wake it).
static WOKEN: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Wakes the window's loop now, from any thread, instead of at its next 16 ms: the program's
/// tick runs at once (a browser's engine has a frame ready). A message to the window
/// (WM_APP), which ends the loop's wait.
pub fn wake() {
    let h = WOKEN.load(std::sync::atomic::Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h, 0x8000, 0, 0) };
    }
}

/// Puts the canvas on the window.
fn blit(h: HWND, c: &Canvas) {
    blit_parts(h, c, &[CRect::new(0, 0, c.w as i32, c.h as i32)]);
}

/// Puts the parts `rects` (device pixels) of the canvas on the window: what a frame drew again.
/// Each part is given to Windows as a picture of its own rows (its first row the top one, the
/// canvas's width the stride), so no row is counted from the bottom.
fn blit_parts(h: HWND, c: &Canvas, rects: &[CRect]) {
    let full = CRect::new(0, 0, c.w as i32, c.h as i32);
    unsafe {
        let dc = GetDC(h);
        for r in rects.iter().map(|r| r.intersect(&full)).filter(|r| !r.is_empty()) {
            let info = BITMAPINFO {
                size: 40,
                width: c.w as i32,
                // negative: the first row is the top one
                height: -r.h,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_ppm: 0,
                y_ppm: 0,
                clr_used: 0,
                clr_important: 0,
                colors: [0],
            };
            let rows = c.px.as_ptr().add(r.y as usize * c.w);
            // SRCCOPY, DIB_RGB_COLORS
            StretchDIBits(dc, r.x, r.y, r.w, r.h, r.x, 0, r.w, r.h, rows as *const c_void, &info, 0, 0x00CC_0020);
        }
        ReleaseDC(h, dc);
    }
}

/// A frameless window's buttons, drawn over its top-right corner: minimize, maximize (or
/// restore), close; lit under the pointer, close in Windows' red.
#[cfg(test)]
fn draw_window_buttons(c: &mut Canvas, ptr: (i32, i32), maximized: bool) {
    let w = c.w as i32;
    let mut look = phai_display::look(1, 1);
    draw_window_buttons_in(&mut Surface { c, look: &mut look }, w, ptr, maximized, &Theme::PHAI)
}

/// The same in theme `t`'s colours, through `c` (device pixels) on a window `w` pixels wide: the
/// window's buffer walks them as it walks the form.
fn draw_window_buttons_in(c: &mut dyn Painter, w: i32, ptr: (i32, i32), maximized: bool, t: &Theme) {
    let ink = if t.glass { rgba(225, 240, 232, 255) } else { Theme::solid(t.text) };
    let px = |c: &mut dyn Painter, x: i32, y: i32| c.fill(Rect::new(x, y, 1, 1), ink);
    // the marks' sizes at the window's scale (10 units: 15 pixels at 150 %), lines one pixel
    let u = |v: i32| (v as f32 * scale()).round() as i32;
    for (i, r) in window_buttons(w).iter().enumerate() {
        if r.contains(ptr.0, ptr.1) {
            let light = if i == 2 { rgba(232, 17, 35, 255) } else if t.glass { rgba(255, 255, 255, 28) } else { t.lit(40) };
            c.fill(Rect::new(r.x, r.y, r.w, r.h), light);
        }
        let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
        let (m, n) = (u(5), u(10));
        match i {
            0 => c.fill(Rect::new(cx - m, cy, n, 1), ink),
            1 if maximized => {
                // two windows, one behind the other
                for (ox, oy, s) in [(-u(3), -u(1), u(8)), (-u(1), -u(3), u(8))] {
                    let (x0, y0) = (cx + ox, cy + oy);
                    c.fill(Rect::new(x0, y0, s, 1), ink);
                    c.fill(Rect::new(x0, y0 + s - 1, s, 1), ink);
                    c.fill(Rect::new(x0, y0, 1, s), ink);
                    c.fill(Rect::new(x0 + s - 1, y0, 1, s), ink);
                }
            }
            1 => {
                c.fill(Rect::new(cx - m, cy - m, n, 1), ink);
                c.fill(Rect::new(cx - m, cy - m + n - 1, n, 1), ink);
                c.fill(Rect::new(cx - m, cy - m, 1, n), ink);
                c.fill(Rect::new(cx - m + n - 1, cy - m, 1, n), ink);
            }
            _ => {
                for k in 0..n {
                    px(c, cx - m + k, cy - m + k);
                    px(c, cx - m + n - 1 - k, cy - m + k);
                }
            }
        }
    }
}

/// How the window is first shown: SW_SHOWMAXIMIZED (3) for a form that opens maximized, else
/// SW_SHOWNORMAL (1).
fn show_command(maximized: bool) -> i32 {
    if maximized { 3 } else { 1 }
}

/// A frameless window's edge: a line one pixel wide round it, so it stands apart from the windows
/// behind (the owner, 2026-12-04: "ขีดเส้นขอบของโปรแกรมหน่อย"); none when maximized or full screen.
pub fn draw_edge(c: &mut Canvas, t: &Theme) {
    let (w, h) = (c.w as i32, c.h as i32);
    let mut look = phai_display::look(1, 1);
    edge_in(&mut Surface { c, look: &mut look }, w, h, t);
}

/// The same through `p` (device pixels) on a window `w` x `h`.
fn edge_in(p: &mut dyn Painter, w: i32, h: i32, t: &Theme) {
    // Phai Studio's edge (phai_surface::edge), so a form looks the same wherever it runs
    phai_surface::edge(p, Rect::new(0, 0, w, h), t);
}

/// Opens the window and runs until it is closed.
pub fn run(title: &str, app_id: &str, prog: &mut dyn Program) -> io::Result<()> {
    // drawn at the screen's own resolution (sharp at 125 %, 150 %), not stretched by Windows:
    // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
    unsafe { SetProcessDpiAwarenessContext(-4) };
    let [fw, fh] = crate::drawn::first_size(prog);
    // w, h: the window in the form's units; pw, ph: in device pixels
    let (mut w, mut h) = (fw.max(1), fh.max(1));
    let class = wide(&format!("Phai.{app_id}"));
    let hwnd = unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSEXW {
            size: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            proc_,
            cls_extra: 0,
            wnd_extra: 0,
            instance: inst,
            // the program's own icon (resource 1), when its build put one in (else Windows' own)
            icon: LoadIconW(inst, 1),
            cursor: LoadCursorW(0, 32512), // IDC_ARROW
            background: 0,
            menu: std::ptr::null(),
            class: class.as_ptr(),
            icon_small: LoadIconW(inst, 1),
        };
        RegisterClassExW(&wc);
        FRAMELESS.with(|f| f.set(prog.frameless()));
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        if !prog.frameless() {
            AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
        }
        let t = wide(title);
        const CW_USEDEFAULT: i32 = i32::MIN;
        // a dialog over its owner: owned by it (above it, minimized with it), in the middle of it
        let owner = prog.owner();
        let mut at = (CW_USEDEFAULT, CW_USEDEFAULT);
        let mut o = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if owner != 0 && GetWindowRect(owner, &mut o) != 0 {
            at = (o.left + ((o.right - o.left) - (r.right - r.left)) / 2, o.top + ((o.bottom - o.top) - (r.bottom - r.top)) / 3);
        }
        CreateWindowExW(0, class.as_ptr(), t.as_ptr(), WS_OVERLAPPEDWINDOW, at.0, at.1, r.right - r.left, r.bottom - r.top, owner, 0, inst, std::ptr::null_mut())
    };
    if hwnd == 0 {
        return Err(io::Error::last_os_error());
    }
    // the screen's scale: the window made that much bigger, so the form is its designed size to the eye
    let mut sc = (unsafe { GetDpiForWindow(hwnd) }.max(96) as f32) / 96.0;
    set_scale(sc);
    let (mut pw, mut ph) = ((w as f32 * sc).round() as i32, (h as f32 * sc).round() as i32);
    unsafe {
        let mut r = RECT { left: 0, top: 0, right: pw, bottom: ph };
        if !prog.frameless() {
            AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
        }
        // SWP_NOMOVE | SWP_NOZORDER, and the frame worked out again (WM_NCCALCSIZE)
        SetWindowPos(hwnd, 0, 0, 0, r.right - r.left, r.bottom - r.top, 0x0020 | 0x0002 | 0x0004);
    }
    // SW_SHOWMAXIMIZED when the form says so (the size set above is the one it is restored to), else SW_SHOWNORMAL
    unsafe { ShowWindow(hwnd, show_command(prog.maximized())) };
    // what other programs drop: files (as WM_DROPFILES did) and words, by Windows' OLE drop; files
    // by WM_DROPFILES when Windows will not
    let takes = crate::drag::Takes { files: prog.takes_files(), words: prog.takes_words() };
    if takes.files || takes.words {
        let h = windows::Win32::Foundation::HWND(hwnd as *mut _);
        let ole = crate::drag::take_drops(h, takes, |d, x, y| match d {
            crate::drag::Dropped::Files(files) if !files.is_empty() => {
                DROPPED.with(|d| *d.borrow_mut() = files);
                note(Ev::Dropped(x, y));
            }
            crate::drag::Dropped::Words(w) => {
                DROPPED_WORDS.with(|d| *d.borrow_mut() = w);
                note(Ev::DroppedWords(x, y));
            }
            _ => {}
        });
        if !ole && takes.files {
            unsafe { DragAcceptFiles(hwnd, 1) };
        }
    }
    // told when anything is copied anywhere (Program::clipboard_changed)
    crate::sys::listen_to_clipboard(hwnd, true);
    // Windows' light or dark, to tell the program when it changes
    let mut dark = windows_dark();
    // Windows' high contrast: the form in its colours while it is on
    let mut contrast = crate::drawn::system_contrast();
    let mut before_contrast: crate::drawn::BeforeContrast = None;
    crate::drawn::follow_contrast(prog.live_mut(), contrast, &mut before_contrast);
    // the window woken from other threads: this one while it is open, the one before when it closes (a dialog's)
    struct Woken(isize, isize);
    impl Drop for Woken {
        fn drop(&mut self) {
            let _ = WOKEN.compare_exchange(self.1, self.0, std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let _woken = Woken(WOKEN.swap(hwnd, std::sync::atomic::Ordering::Relaxed), hwnd);
    prog.opened(hwnd);
    // one copy at a time when the program asked (sys::single_instance): the others heard here
    crate::sys::listen_for_others(hwnd);
    let mut canvas = Canvas::new(pw as usize, ph as usize);
    let mut look = crate::drawn::new_look();
    // only what changed is drawn again and put on the window (buffer.rs)
    let mut buffer = Buffer::new();
    // the pointer in device pixels too (the window's own buttons are measured so)
    let mut ptr_dev = (-1i32, -1i32);
    let mut springs = Springs::default();
    // animations as the person set them (off: the springs jump, nothing swings)
    let mut motion = crate::sys::motion_on();
    let mut stepped = Instant::now();
    let started = Instant::now();
    let mut ptr = (-1i32, -1i32);
    let mut dirty = true;
    let mut shown_title = String::new();
    // full screen: where the window was before, to go back to
    let mut before_full: Option<RECT> = None;
    // the text box the IME's words are being composed in
    let mut composing_in: Option<String> = None;
    // one turn of the loop: the events taken, the springs stepped, drawn when anything changed;
    // Some when the program has ended. The window procedure takes it too while Windows holds the
    // window (moved, resized: [`step_held`]), when this loop waits inside DispatchMessageW
    let mut step = || -> Option<io::Result<()>> {
        touch_frame();
        // where an IME opens: the text box with the keyboard (in the window's pixels)
        let at = prog.live().focus.as_deref().filter(|id| prog.live().edits.contains_key(*id)).and_then(|id| prog.form().rect_live(Rect::new(0, 0, w, h), prog.live(), id));
        IME_AT.with(|a| a.set(at.map(|r| [(r.x as f32 * sc) as i32, (r.y as f32 * sc) as i32, (r.w as f32 * sc) as i32, (r.h as f32 * sc) as i32])));
        // the keyboard moved by the program (not a click) while words were composed: dropped, never
        // typed into another box
        if prog.live().composing.is_some() && prog.live().focus != composing_in {
            prog.live_mut().composing = None;
            end_composing(hwnd, false);
            dirty = true;
        }
        let evs: Vec<Ev> = EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        for e in evs {
            let area = Rect::new(0, 0, w, h);
            // Shift and Ctrl as held with the key (Shift+← chooses, Ctrl+← goes a word: edit_key)
            if matches!(e, Ev::Key(_)) {
                // SAFETY: GetKeyState reads this thread's keyboard state; it takes a key code only
                set_mods(unsafe { GetKeyState(0x10) } < 0, unsafe { GetKeyState(0x11) } < 0);
            }
            // Ctrl with a function key: the program's own first, else the plain key as before
            let e = match e {
                Ev::Key(k @ Key::CtrlF(..)) => match ctrl_f_or_plain(prog, k) {
                    Some(k) => Ev::Key(k),
                    None => {
                        dirty = true;
                        continue;
                    }
                },
                e => e,
            };
            // a window under one of its program's dialogs: no clicks, wheels or keys (moved, sized, closed still)
            if prog.inert() && matches!(e, Ev::Button(_, true) | Ev::Wheel(..) | Ev::WheelAcross(..) | Ev::Zoom(..) | Ev::Key(_) | Ev::Alt(_) | Ev::Pen(..) | Ev::Dropped(..) | Ev::DroppedWords(..) | Ev::ContextKey | Ev::Command(_)) {
                continue;
            }
            match e {
                Ev::Close => {
                    prog.closing();
                    unsafe { DestroyWindow(hwnd) };
                    return Some(Ok(()));
                }
                Ev::Size(cw, ch) => {
                    if cw > 0 && ch > 0 && (cw, ch) != (pw, ph) {
                        (pw, ph) = (cw, ch);
                        (w, h) = ((cw as f32 / sc).round() as i32, (ch as f32 / sc).round() as i32);
                        canvas = Canvas::new(pw as usize, ph as usize);
                        // the look kept: its fonts and caches stay (crate::drawn::new_look)
                        crate::drawn::resized(&mut look);
                    }
                    dirty = true;
                }
                Ev::Dpi(dpi) => {
                    sc = dpi.max(96) as f32 / 96.0;
                    set_scale(sc);
                    (w, h) = ((pw as f32 / sc).round() as i32, (ph as f32 / sc).round() as i32);
                    dirty = true;
                }
                Ev::Zoom(x, y, n) => {
                    // as Ctrl with the wheel turned away (larger) or toward: Ctrl counts as held
                    // meanwhile ([`crate::drawn::mods`]), for a program that reads it itself
                    let (shift, ctrl) = crate::drawn::mods();
                    set_mods(shift, true);
                    dirty |= with_painter(&mut canvas, &mut look, sc, |s| crate::drawn::wheel_with(prog, s, area, (x as f32 / sc) as i32, (y as f32 / sc) as i32, 0.0, -(n as f32) * 48.0, true));
                    set_mods(shift, ctrl);
                }
                Ev::WheelAcross(x, y, across) => {
                    let ctrl = unsafe { GetKeyState(0x11) } < 0;
                    dirty |= with_painter(&mut canvas, &mut look, sc, |s| crate::drawn::wheel_with(prog, s, area, (x as f32 / sc) as i32, (y as f32 / sc) as i32, across / sc, 0.0, ctrl));
                }
                Ev::Command(c) => dirty |= prog.app_command(c),
                Ev::NoteClicked => dirty |= prog.notification_clicked(),
                Ev::ContextKey => dirty |= crate::drawn::context_key(prog, area),
                Ev::Copied => dirty |= prog.clipboard_changed(),
                Ev::Composing => {
                    let now = COMPOSED.with(|c| c.borrow().clone());
                    let now = (!now.0.is_empty()).then_some(now);
                    if prog.live().composing != now {
                        prog.live_mut().composing = now;
                        composing_in = prog.live().focus.clone();
                        dirty = true;
                    }
                }
                Ev::Woke => dirty |= prog.woke(),
                Ev::Pen(x, y, pen) => dirty |= prog.pen((x as f32 / sc) as i32, (y as f32 / sc) as i32, pen),
                Ev::Another => {
                    for args in crate::sys::others() {
                        dirty |= prog.another_instance(args);
                    }
                }
                Ev::DroppedWords(x, y) => {
                    let words = DROPPED_WORDS.with(|d| std::mem::take(&mut *d.borrow_mut()));
                    dirty |= prog.words_dropped((x as f32 / sc) as i32, (y as f32 / sc) as i32, words);
                }
                Ev::Dropped(x, y) => {
                    let files = DROPPED.with(|d| std::mem::take(&mut *d.borrow_mut()));
                    dirty |= prog.files_dropped((x as f32 / sc) as i32, (y as f32 / sc) as i32, files);
                }
                Ev::Settings => {
                    if phai_surface::desktop::followed() {
                        let before = phai_surface::desktop::points();
                        let now = phai_surface::desktop::follow();
                        dirty |= text_size_changed(true, before, now);
                    }
                    motion = crate::sys::motion_on();
                    contrast = crate::drawn::system_contrast();
                    // the settings come in bursts, mostly not this: the program hears only a change
                    let now = windows_dark();
                    if now != dark {
                        dark = now;
                        dirty |= prog.system_dark(now);
                    }
                }
                // uncovered: Windows has lost what was there, so all of it is put back
                Ev::Paint => {
                    buffer.invalidate();
                    dirty = true;
                }
                Ev::Move(dx, dy) => {
                    // the program is told in the form's units
                    let (x, y) = if dx < 0 { (-1, -1) } else { ((dx as f32 / sc) as i32, (dy as f32 / sc) as i32) };
                    if (dx, dy) != ptr_dev {
                        // over a frameless window's own buttons: drawn again as one lights or goes out
                        if prog.frameless() {
                            let on = |p: (i32, i32)| window_buttons(pw).iter().position(|r| r.contains(p.0, p.1));
                            dirty |= on(ptr_dev) != on((dx, dy));
                        }
                        ptr_dev = (dx, dy);
                    }
                    if (x, y) != ptr {
                        ptr = (x, y);
                        dirty |= with_painter(&mut canvas, &mut look, sc, |s| crate::drawn::moved_with(prog, s, area, x, y));
                    }
                }
                Ev::Button(b, down) => {
                    if prog.frameless() && b == phai_input::BTN_LEFT as u32 {
                        if let Some(i) = window_buttons(pw).iter().position(|r| r.contains(ptr_dev.0, ptr_dev.1)) {
                            if !down {
                                match i {
                                    0 => unsafe { ShowWindow(hwnd, 6) }, // SW_MINIMIZE
                                    1 => unsafe { ShowWindow(hwnd, if IsZoomed(hwnd) != 0 { 9 } else { 3 }) }, // SW_RESTORE, SW_MAXIMIZE
                                    _ => {
                                        prog.closing();
                                        unsafe { DestroyWindow(hwnd) };
                                        return Some(Ok(()));
                                    }
                                };
                            }
                            continue;
                        }
                    }
                    set_mods(unsafe { GetKeyState(0x10) } < 0, unsafe { GetKeyState(0x11) } < 0);
                    dirty |= with_painter(&mut canvas, &mut look, sc, |s| press(prog, s, area, ptr.0, ptr.1, b, down));
                }
                Ev::Wheel(x, y, down) => {
                    let ctrl = unsafe { GetKeyState(0x11) } < 0;
                    dirty |= with_painter(&mut canvas, &mut look, sc, |s| crate::drawn::wheel_with(prog, s, area, (x as f32 / sc) as i32, (y as f32 / sc) as i32, 0.0, down / sc, ctrl));
                }
                Ev::Place(p) => set_key_place(p),
                Ev::Alt(a) => {
                    set_mods(unsafe { GetKeyState(0x10) } < 0, unsafe { GetKeyState(0x11) } < 0);
                    dirty |= with_painter(&mut canvas, &mut look, sc, |s| alt_key(prog, s, area, a));
                }
                Ev::Key(k) if {
                    set_mods(unsafe { GetKeyState(0x10) } < 0, unsafe { GetKeyState(0x11) } < 0);
                    with_painter(&mut canvas, &mut look, sc, |s| keytip_key(prog, s, area, k) || dialog_key(prog, s, k))
                } => dirty = true,
                Ev::Key(k) if menu_key_in(prog, area, k) => dirty = true,
                Ev::Key(k) => {
                    // the form first (Tab, the clipboard, the text box, list or document with the
                    // keyboard), then the program
                    let took = with_painter(&mut canvas, &mut look, sc, |s| form_key(prog, s, area, k, Some((&clipboard_text, &set_clipboard_text))));
                    if !took && !menu_shortcut(prog, k) {
                        with_painter(&mut canvas, &mut look, sc, |s| prog.key_with(s, area, k));
                    }
                    dirty = true;
                }
            }
        }
        // the system's contrast kept on (the program may have set its own theme this turn)
        if crate::drawn::follow_contrast(prog.live_mut(), contrast, &mut before_contrast) {
            buffer.invalidate();
            dirty = true;
        }
        // the springs: what is under the pointer swells, what is not springs back
        let form = *prog.form();
        let area = Rect::new(0, 0, w, h);
        let mut on = form.hover_keys(area, prog.live(), ptr.0, ptr.1);
        on.extend(with_painter(&mut canvas, &mut look, sc, |s| dialog_hover(prog, s, area, ptr.0, ptr.1)));
        on.extend(with_painter(&mut canvas, &mut look, sc, |s| form.chip_hover_keys(s, area, prog.live(), ptr.0, ptr.1)));
        for k in &on {
            springs.aim(k, 1.0);
        }
        springs.rest_all_but(&on);
        form.aim(prog.live(), &mut springs);
        let dt = stepped.elapsed().as_secs_f32().min(0.05);
        stepped = Instant::now();
        // the pointer resting on an open menu's scroll arrow: its rows go by
        dirty |= menu_rest(prog, area, ptr.0, ptr.1, dt);
        let phase = started.elapsed().as_secs_f32();
        let blink = prog.live().focus.is_some() && ((phase * 2.0).fract() < 0.6) != ((prog.live().phase * 2.0).fract() < 0.6);
        prog.live_mut().phase = phase;
        // every part asked each time (a busy program still needs its tick: Phai Browser loads in it)
        let (stepped_springs, busy, ticked) = (if motion { springs.step(dt) } else { springs.jump() }, prog.busy(), prog.tick());
        // a document scrolling by itself (the wheel pressed over it): it goes on
        let docs = form.doc_auto_step(area, prog.live_mut(), dt) | ribbon_tip_step(prog, area);
        if stepped_springs || busy || ticked || blink || docs {
            dirty = true;
        }
        // the window's title: the program's own (a page's title), else the form's
        let t = prog.title().unwrap_or_else(|| prog.form().title.to_string());
        if t != shown_title && !t.is_empty() {
            shown_title = t;
            let wt = wide(&shown_title);
            unsafe { SetWindowTextW(hwnd, wt.as_ptr()) };
        }
        if prog.frameless() {
            // the program's drag areas in device pixels, as Windows asks (WM_NCHITTEST)
            let d: Vec<Rect> = prog.drag_rects(area).into_iter().map(|r| Rect::new((r.x as f32 * sc) as i32, (r.y as f32 * sc) as i32, (r.w as f32 * sc).ceil() as i32, (r.h as f32 * sc).ceil() as i32)).collect();
            DRAG.with(|r| *r.borrow_mut() = d);
        }
        // the pointer's shape where it is: shown now when it changes (Windows asks again as it moves)
        if ptr.0 >= 0 {
            let on_buttons = prog.frameless() && window_buttons(pw).iter().any(|r| r.contains(ptr_dev.0, ptr_dev.1));
            let shape = if on_buttons { 32512 } else { idc(cursor_at(prog, area, ptr.0, ptr.1)) };
            if SHAPE.with(|s| s.replace(shape)) != shape {
                show_shape(shape);
            }
        }
        // words the program copies itself (a คัดลอก button)
        if let Some(words) = prog.clipboard_out() {
            set_clipboard_text(&words);
        }
        // what the program asks of its window
        while let Some(o) = prog.order() {
            match o {
                Order::Minimize => unsafe {
                    ShowWindow(hwnd, 6);
                },
                Order::Print => {
                    if let Some(p) = take_printout() {
                        print(hwnd, &p);
                    }
                }
                Order::PickFiles { many } => {
                    let paths = pick_files(hwnd, many, None);
                    prog.files_chosen(paths);
                }
                Order::PickFilesIn { many, at } => {
                    let dir = at.path().filter(|d| d.is_dir());
                    let paths = pick_files(hwnd, many, dir.as_deref());
                    prog.files_chosen(paths);
                }
                Order::Close => {
                    prog.closing();
                    unsafe { DestroyWindow(hwnd) };
                    return Some(Ok(()));
                }
                Order::Fullscreen => unsafe {
                    if let Some(r) = before_full.take() {
                        SetWindowPos(hwnd, 0, r.left, r.top, r.right - r.left, r.bottom - r.top, 0x0020 | 0x0004);
                    } else {
                        let mut r = RECT::default();
                        GetWindowRect(hwnd, &mut r);
                        before_full = Some(r);
                        if IsZoomed(hwnd) != 0 {
                            ShowWindow(hwnd, 9);
                        }
                        let mut mi = MONITORINFO { size: std::mem::size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
                        GetMonitorInfoW(MonitorFromWindow(hwnd, 2), &mut mi);
                        let m = &mi.monitor;
                        // HWND_TOP, the whole monitor (SWP_FRAMECHANGED | SWP_NOZORDER)
                        SetWindowPos(hwnd, 0, m.left, m.top, m.right - m.left, m.bottom - m.top, 0x0020 | 0x0004);
                    }
                },
            }
            dirty = true;
        }
        // minimized: nothing is seen, so nothing is drawn (the program's tick goes on: a page still
        // loads); kept dirty, it is drawn whole when shown again (Windows sends WM_PAINT then)
        if dirty && unsafe { IsIconic(hwnd) } != 0 {
            return None;
        }
        if dirty {
            // the window's own buttons and edge over the form, walked and drawn with it
            let (frameless, theme) = (prog.frameless(), prog.live().theme);
            let maxed = frameless && unsafe { IsZoomed(hwnd) } != 0;
            let edged = frameless && !maxed && before_full.is_none();
            let (cw, ch) = (canvas.w as i32, canvas.h as i32);
            let damage = buffer.render(&mut canvas, &mut look, prog, Some(&springs), sc, &mut |p| {
                if frameless {
                    draw_window_buttons_in(p, cw, ptr_dev, maxed, &theme);
                    if edged {
                        edge_in(p, cw, ch, &theme);
                    }
                }
            });
            // the program shows it itself (with the graphics card), else it is put on the window:
            // what changed, or all of it while Windows holds the window (moved, resized); the
            // program is asked every time (what it draws with the card may have changed alone)
            if !prog.present_part(&canvas.px, canvas.w, canvas.h, &damage) && !damage.is_empty() {
                if SIZE_MOVE.with(|m| m.get()) {
                    blit(hwnd, &canvas);
                } else {
                    blit_parts(hwnd, &canvas, &damage.rects);
                }
            }
            dirty = false;
        }
        None
    };
    // SAFETY: the pointer is taken away (Unset, on every way out of `run`) before `step` is dropped
    let step_ptr: *mut (dyn FnMut() -> Option<io::Result<()>> + '_) = &mut step;
    STEP.with(|s| s.set(Some(unsafe { std::mem::transmute::<*mut (dyn FnMut() -> Option<io::Result<()>> + '_), *mut (dyn FnMut() -> Option<io::Result<()>> + 'static)>(step_ptr) })));
    struct Unset;
    impl Drop for Unset {
        fn drop(&mut self) {
            STEP.with(|s| s.set(None));
            SIZE_MOVE.with(|m| m.set(false));
        }
    }
    let _unset = Unset;
    loop {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, 0, 0, 0, 1) } != 0 {
            if msg.message == WM_QUIT {
                return Ok(());
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        // a turn taken while Windows held the window ended the program
        if let Some(e) = ENDED.with(|d| d.borrow_mut().take()) {
            return e;
        }
        // SAFETY: as above; not inside a held turn (this is `run`'s own loop, outside DispatchMessageW).
        // IN_STEP while it runs: a window it opens (the files to pick, the printer's) turns messages
        // itself, and a held turn must not start inside this one
        let turn = std::time::Instant::now();
        IN_STEP.with(|s| s.set(true));
        let ended = unsafe { (*step_ptr)() };
        IN_STEP.with(|s| s.set(false));
        if let Some(e) = ended {
            return e;
        }
        // wait for input, or what is left of 16 ms since this turn began (the springs and the
        // program's own work go on at 60 a second: a turn that took 12 ms waits 4, not 16)
        let left = 16u32.saturating_sub(turn.elapsed().as_millis() as u32).max(1);
        unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, left, 0x04FF) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "gdi32")]
    extern "system" {
        fn GetPixel(dc: isize, x: i32, y: i32) -> u32;
    }

    /// Parts of the canvas put on a window land where they are and leave the rest as it was
    /// (each part a top-down picture of its own rows); and how long it takes, whole and in part
    /// (a window 2000 x 1130 on the screen, as ใบไผ่ at 150 %: `-- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn parts_of_the_canvas_are_put_where_they_are() {
        let (w, h) = (2000usize, 1130usize);
        let class = wide("STATIC");
        let hwnd = unsafe { CreateWindowExW(0x8, class.as_ptr(), class.as_ptr(), 0x8000_0000 | 0x1000_0000, 0, 0, w as i32, h as i32, 0, 0, 0, std::ptr::null_mut()) };
        assert!(hwnd != 0);
        let pump = || {
            let mut msg = MSG::default();
            for _ in 0..20 {
                while unsafe { PeekMessageW(&mut msg, 0, 0, 0, 1) } != 0 {
                    unsafe { DispatchMessageW(&msg) };
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        pump();
        let mut c = Canvas::new(w, h);
        c.px.fill(0xFFFF_0000);
        blit(hwnd, &c);
        pump();
        let parts = [CRect::new(352, 64, 224, 64), CRect::new(64, 96, 192, 64), CRect::new(900, 400, 300, 130)];
        for r in &parts {
            c.fill(*r, 0xFF00_FF00);
        }
        blit_parts(hwnd, &c, &parts);
        pump();
        let at = |x: i32, y: i32| unsafe {
            let dc = GetDC(hwnd);
            let p = GetPixel(dc, x, y);
            ReleaseDC(hwnd, dc);
            // COLORREF: 0x00BBGGRR
            p
        };
        assert_eq!(at(5, 5), 0x0000_00FF, "red where nothing was put again");
        for r in &parts {
            assert_eq!(at(r.x, r.y), 0x0000_FF00, "the part's top left: green");
            assert_eq!(at(r.right() - 1, r.bottom() - 1), 0x0000_FF00, "its bottom right");
            assert_eq!(at(r.x - 1, r.y), 0x0000_00FF, "beside it: red still");
            assert_eq!(at(r.x, r.bottom()), 0x0000_00FF, "below it: red still");
        }
        let n = 60;
        let t = Instant::now();
        for _ in 0..n {
            blit(hwnd, &c);
        }
        let whole = t.elapsed() / n;
        let t = Instant::now();
        for _ in 0..n {
            blit_parts(hwnd, &c, &parts[..2]);
        }
        eprintln!("put on the window: whole {whole:?}, two parts (ribbon buttons) {:?}", t.elapsed() / n);
        unsafe { DestroyWindow(hwnd) };
    }

    /// A real window: minimized, nothing is drawn though the program is busy (its tick goes on);
    /// shown again, drawn at once; the computer waking from sleep reaches the program.
    #[test]
    fn minimized_draws_nothing_and_a_wake_reaches_the_program() {
        use crate::drawn::{Order, Program};
        use phai_surface::{Control, Form, Live};
        static FORM: Form<'static> = Form { name: "M", title: "minimized test", size: [300, 200], controls: &[] };
        #[derive(Default)]
        struct P {
            live: Live,
            hwnd: isize,
            turn: u32,
            frames: u32,
            frames_hidden: u32,
            frames_after: u32,
            woke: u32,
            stage: u8,
            id: String,
            again: Vec<Vec<String>>,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                &FORM
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn opened(&mut self, w: isize) {
                self.hwnd = w;
            }
            fn busy(&self) -> bool {
                true
            }
            fn tick(&mut self) -> bool {
                self.turn += 1;
                let h = self.hwnd;
                match self.turn {
                    10 => {
                        unsafe { ShowWindow(h, 6) }; // SW_MINIMIZE
                        self.stage = 1;
                    }
                    40 => unsafe {
                        SendMessageW(h, crate::sys::WM_POWERBROADCAST, crate::sys::PBT_APMRESUMEAUTOMATIC, 0);
                    },
                    50 => {
                        unsafe { ShowWindow(h, 9) }; // SW_RESTORE
                        self.stage = 2;
                    }
                    // the program started again: this copy hears it
                    55 => assert!(!crate::sys::single_instance(&self.id, &["อีกครั้ง".to_string()])),
                    _ => {}
                }
                true
            }
            fn present_part(&mut self, _f: &[u32], _w: usize, _h: usize, _d: &crate::drawn::Damage) -> bool {
                match self.stage {
                    0 => self.frames += 1,
                    1 => self.frames_hidden += 1,
                    _ => self.frames_after += 1,
                }
                false
            }
            fn woke(&mut self) -> bool {
                self.woke += 1;
                true
            }
            fn another_instance(&mut self, args: Vec<String>) -> bool {
                self.again.push(args);
                true
            }
            fn order(&mut self) -> Option<Order> {
                (self.turn >= 60 && self.stage == 2).then(|| {
                    self.stage = 3;
                    Order::Close
                })
            }
        }
        #[link(name = "user32")]
        extern "system" {
            fn SendMessageW(h: HWND, m: u32, w: usize, l: isize) -> isize;
        }
        let _turn = crate::sys::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut p = P { id: format!("phai.test.minimized.{}", std::process::id()), ..P::default() };
        assert!(crate::sys::single_instance(&p.id, &[]));
        run("minimized test", "phai.test.minimized", &mut p).unwrap();
        assert!(p.frames > 0, "drawn while shown");
        assert_eq!(p.frames_hidden, 0, "minimized: nothing drawn ({} turns)", 50 - 10);
        assert!(p.frames_after > 0, "shown again: drawn");
        assert_eq!(p.woke, 1, "the wake reached the program");
        assert_eq!(p.again, vec![vec!["อีกครั้ง".to_string()]], "a second copy's arguments reached the first");
        assert!(crate::sys::double_click_time().as_millis() >= 100);
    }

    /// A pen pressed on a drawn form: the program hears how hard, how it leans, where (a pen
    /// Windows makes for the test; the real pointer moves).
    #[test]
    #[ignore = "a pen on the screen: moves the pointer, needs the window in front"]
    fn a_pen_on_a_drawn_form_says_how_hard() {
        use crate::drawn::{Order, Program};
        use phai_surface::{Control, Form, Live};
        static FORM: Form<'static> = Form { name: "P", title: "pen test", size: [400, 300], controls: &[] };
        #[derive(Default)]
        struct P {
            live: Live,
            hwnd: isize,
            turn: u32,
            pens: Vec<(i32, i32, crate::sys::Pen)>,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                &FORM
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn opened(&mut self, w: isize) {
                self.hwnd = w;
            }
            fn tick(&mut self) -> bool {
                self.turn += 1;
                if self.turn == 10 {
                    let mut p = [100, 80];
                    #[link(name = "user32")]
                    extern "system" {
                        fn ClientToScreen(h: HWND, p: *mut [i32; 2]) -> BOOL;
                        fn SetForegroundWindow(h: HWND) -> BOOL;
                    }
                    unsafe {
                        SetForegroundWindow(self.hwnd);
                        ClientToScreen(self.hwnd, &mut p);
                    }
                    assert!(crate::sys::press_a_pen(p[0], p[1], 256, false, &mut || std::thread::sleep(std::time::Duration::from_millis(20))));
                }
                false
            }
            fn pen(&mut self, x: i32, y: i32, pen: crate::sys::Pen) -> bool {
                self.pens.push((x, y, pen));
                false
            }
            fn order(&mut self) -> Option<Order> {
                (self.turn == 40).then_some(Order::Close)
            }
        }
        let _turn = crate::sys::ONE_PEN.lock().unwrap_or_else(|e| e.into_inner());
        let mut p = P::default();
        run("pen test", "phai.test.pen", &mut p).unwrap();
        let sc = scale();
        let touching: Vec<_> = p.pens.iter().filter(|(_, _, pen)| pen.touching).collect();
        assert!(!touching.is_empty(), "heard the pen: {:?}", p.pens);
        let (x, y, pen) = touching[0];
        assert_eq!(pen.pressure, Some(0.25), "{:?}", p.pens);
        assert_eq!(pen.tilt, Some((-30, 20)));
        // Windows' synthetic pen does not carry the eraser end (it comes back without it and
        // without pressure): the eraser is read in sys::tests::a_pen_is_read from Windows' bytes
        assert!(!pen.eraser);
        // pressed at 100, 80 device pixels: the form's units are those over the screen's scale
        let (fx, fy) = ((100.0 / sc) as i32, (80.0 / sc) as i32);
        assert!((x - fx).abs() <= 1 && (y - fy).abs() <= 1, "where: {x},{y}, not {fx},{fy}");
    }

    /// Japanese through Windows' own IME (Microsoft IME, which must be added in Windows' languages):
    /// the words being composed stand in the box with the keyboard, not yet the program's; given,
    /// they are typed there; a click in another box types them where they were first. The IME is
    /// told its words directly (no keys pressed, the window not brought forward: what the person
    /// types meanwhile is theirs); the input language is put back after.
    #[test]
    #[ignore = "needs Windows' Japanese IME; switches the input language for a moment"]
    fn japanese_is_composed_in_the_box() {
        use crate::drawn::{Order, Program};
        use phai_surface::{Control, Form, Kind, Live, LEFT, TOP};
        static FORM: Form<'static> = Form {
            name: "J",
            title: "IME test",
            size: [400, 200],
            controls: &[
                Control { kind: Kind::Edit, id: "a", text: "", bounds: [10, 10, 380, 40], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Edit, id: "b", text: "", bounds: [10, 100, 380, 40], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            ],
        };
        #[link(name = "imm32")]
        extern "system" {
            fn ImmSetOpenStatus(c: isize, open: BOOL) -> BOOL;
            fn ImmSetCompositionStringW(c: isize, index: u32, comp: *const u16, comp_len: u32, read: *const u16, read_len: u32) -> BOOL;
        }
        #[link(name = "user32")]
        extern "system" {
            fn LoadKeyboardLayoutW(id: *const u16, flags: u32) -> isize;
            fn ActivateKeyboardLayout(hkl: isize, flags: u32) -> isize;
            fn GetKeyboardLayout(thread: u32) -> isize;
            fn SendMessageW(h: HWND, m: u32, w: usize, l: isize) -> isize;
        }
        fn compose(h: HWND, words: &str) {
            let w: Vec<u16> = words.encode_utf16().collect();
            unsafe {
                let c = ImmGetContext(h);
                ImmSetOpenStatus(c, 1);
                ImmSetCompositionStringW(c, 0x0009, w.as_ptr(), (w.len() * 2) as u32, std::ptr::null(), 0); // SCS_SETSTR
                ImmReleaseContext(h, c);
            }
        }
        #[derive(Default)]
        struct P {
            live: Live,
            hwnd: isize,
            turn: u32,
            before: isize,
            /// (turn, what was composing, box a, box b)
            seen: Vec<(u32, Option<(String, usize)>, String, String)>,
        }
        impl Program for P {
            fn form(&self) -> &Form<'static> {
                &FORM
            }
            fn live(&self) -> &Live {
                &self.live
            }
            fn live_mut(&mut self) -> &mut Live {
                &mut self.live
            }
            fn clicked(&mut self, _c: &Control<'static>) {}
            fn opened(&mut self, w: isize) {
                self.hwnd = w;
                self.live.focus = Some("a".into());
            }
            fn tick(&mut self) -> bool {
                self.turn += 1;
                let h = self.hwnd;
                let text = |id: &str| self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default();
                self.seen.push((self.turn, self.live.composing.clone(), text("a"), text("b")));
                match self.turn {
                    5 => unsafe {
                        self.before = GetKeyboardLayout(0);
                        let id: Vec<u16> = "00000411\0".encode_utf16().collect();
                        ActivateKeyboardLayout(LoadKeyboardLayoutW(id.as_ptr(), 0), 0);
                    },
                    10 => compose(h, "にほん"),
                    20 => end_composing(h, true),
                    30 => compose(h, "かな"),
                    // a click in the other box: what was composed is typed in the first
                    31 => unsafe {
                        let at = (((10 + 120) as f32 * scale()) as isize) << 16 | (50.0 * scale()) as isize;
                        SendMessageW(h, WM_LBUTTONDOWN, 1, at);
                        SendMessageW(h, WM_LBUTTONUP, 0, at);
                    },
                    50 => compose(h, "すし"),
                    60 => end_composing(h, true),
                    70 => unsafe {
                        ActivateKeyboardLayout(self.before, 0);
                    },
                    _ => {}
                }
                true
            }
            fn order(&mut self) -> Option<Order> {
                (self.turn == 80).then_some(Order::Close)
            }
        }
        let mut p = P::default();
        let r = run("IME test", "phai.test.ime", &mut p);
        unsafe { ActivateKeyboardLayout(p.before, 0) };
        r.unwrap();
        let at = |t: u32| p.seen.iter().find(|s| s.0 == t).cloned().unwrap();
        // composing: in the box, the program's words without them yet (the IME may give them at once:
        // seen at least once across the three)
        let composing: Vec<_> = p.seen.iter().filter_map(|s| s.1.clone().map(|c| (c, s.2.clone(), s.3.clone()))).collect();
        assert!(!composing.is_empty(), "never composing in the box: {:?}", p.seen);
        for ((words, caret), a, b) in &composing {
            assert!(["にほん", "かな", "すし"].contains(&words.as_str()) && *caret == words.len(), "{words} {caret}");
            assert!(!a.ends_with(words.as_str()) && !b.ends_with(words.as_str()), "not the program's yet: {a} {b}");
        }
        assert_eq!((at(25).2.as_str(), at(25).3.as_str()), ("にほん", ""), "given: typed");
        assert_eq!((at(45).2.as_str(), at(45).3.as_str()), ("にほんかな", ""), "a click elsewhere: typed where they were");
        assert_eq!((at(65).2.as_str(), at(65).3.as_str()), ("にほんかな", "すし"), "then composed in the box clicked");
        assert_eq!(at(75).1, None);
        assert_eq!(unsafe { GetKeyboardLayout(0) }, p.before, "the input language put back");
    }

    /// A turn of the loop is taken from the window procedure only while Windows holds the window,
    /// never inside a turn already running, and a turn that ends the program ends it once.
    #[test]
    fn a_turn_is_taken_while_windows_holds_the_window_and_only_then() {
        let (turns, end_on) = (std::cell::Cell::new(0), std::cell::Cell::new(usize::MAX));
        let mut step = || -> Option<io::Result<()>> {
            turns.set(turns.get() + 1);
            (turns.get() >= end_on.get()).then_some(Ok(()))
        };
        let ptr: *mut (dyn FnMut() -> Option<io::Result<()>> + '_) = &mut step;
        STEP.with(|s| s.set(Some(unsafe { std::mem::transmute::<*mut (dyn FnMut() -> Option<io::Result<()>> + '_), *mut (dyn FnMut() -> Option<io::Result<()>> + 'static)>(ptr) })));
        step_held();
        assert_eq!(turns.get(), 0, "not held: run's own loop turns it");
        SIZE_MOVE.with(|m| m.set(true));
        step_held();
        step_held();
        assert_eq!(turns.get(), 2, "held: a turn each WM_TIMER and WM_SIZE");
        IN_STEP.with(|s| s.set(true));
        step_held();
        assert_eq!(turns.get(), 2, "never inside a turn running");
        IN_STEP.with(|s| s.set(false));
        end_on.set(3);
        step_held();
        assert!(ENDED.with(|d| d.borrow_mut().take()).is_some_and(|e| e.is_ok()), "the end kept for run");
        step_held();
        assert_eq!(turns.get(), 3, "nothing turned after the end");
        assert!(STEP.with(|s| s.get()).is_none());
        SIZE_MOVE.with(|m| m.set(false));
    }

    #[test]
    fn a_frameless_window_is_moved_resized_and_closed_as_one_with_a_title_bar() {
        let drag = [Rect::new(300, 0, 600, 42)];
        assert_eq!(frame_hit(2, 2, 1100, 720, false, &drag), 13, "the top-left corner resizes");
        assert_eq!(frame_hit(500, 718, 1100, 720, false, &drag), 15, "the bottom edge");
        assert_eq!(frame_hit(1098, 300, 1100, 720, false, &drag), 11, "the right edge");
        assert_eq!(frame_hit(500, 20, 1100, 720, false, &drag), 2, "the empty top row moves it");
        assert_eq!(frame_hit(100, 20, 1100, 720, false, &drag), 1, "a tab is the program's");
        let [min, max, close] = window_buttons(1100);
        assert_eq!((min.x, max.x, close.x, close.right()), (962, 1008, 1054, 1100));
        assert_eq!(frame_hit(close.x + 20, 15, 1100, 720, false, &drag), 1, "its buttons are phai-app's");
        assert_eq!(frame_hit(max.x + 20, 15, 1100, 720, false, &drag), HTMAXBUTTON, "the maximise button opens Snap layouts");
        assert_eq!(frame_hit(min.x + 20, 15, 1100, 720, true, &drag), 1, "the minimise button stays phai-app's");
        assert_eq!(frame_hit(2, 2, 1100, 720, true, &drag), 1, "maximized: no edges to resize");
        assert_eq!((show_command(true), show_command(false)), (3, 1), "a form that opens maximized is shown so");
        // batch 1 of Windows' functions: Ctrl+Tab is a key; the side buttons' commands are known
        assert_eq!(ctrl_key(0x09, false), Some(Key::Ctrl('\t', false)), "Ctrl+Tab");
        assert_eq!(ctrl_key(0x09, true), Some(Key::Ctrl('\t', true)), "Ctrl+Shift+Tab");
        assert_eq!(crate::drawn::AppCommand::from_windows(1), Some(crate::drawn::AppCommand::Back), "XBUTTON1");
        assert_eq!(crate::drawn::AppCommand::from_windows(2), Some(crate::drawn::AppCommand::Forward), "XBUTTON2");
        assert_eq!(crate::drawn::AppCommand::from_windows(7), Some(crate::drawn::AppCommand::Home));
        assert_eq!(crate::drawn::AppCommand::from_windows(8), None, "volume and the rest stay Windows'");
    }

    #[test]
    fn the_close_button_lights_red_under_the_pointer() {
        let mut c = Canvas::new(1100, 60);
        let [min, _, close] = window_buttons(1100);
        draw_window_buttons(&mut c, (close.x + 5, close.y + 5), false);
        let at = |c: &Canvas, x: i32, y: i32| c.px[(y as usize) * c.w + x as usize];
        let red = at(&c, close.x + 3, close.y + 3);
        assert!((red >> 16 & 0xff) > 200 && (red >> 8 & 0xff) < 40, "Windows' red: {red:08x}");
        assert_eq!(at(&c, min.x + 3, min.y + 3) & 0xffffff, 0, "the others dark");
        let mut c = Canvas::new(1100, 60);
        draw_window_buttons(&mut c, (-1, -1), false);
        assert_eq!(at(&c, close.x + 3, close.y + 3) & 0xffffff, 0, "nothing lit with the pointer away");
        assert!((at(&c, close.x + close.w / 2 - 5, close.y + close.h / 2 - 5) >> 16 & 0xff) > 200, "the x drawn");
    }

    #[test]
    fn a_frameless_window_has_an_edge() {
        let mut c = Canvas::new(300, 200);
        c.fill(CRect::new(0, 0, 300, 200), Theme::solid((255, 255, 255)));
        draw_edge(&mut c, &Theme::LIGHT);
        let at = |c: &Canvas, x: usize, y: usize| c.px[y * c.w + x] & 0xffffff;
        for (x, y) in [(0, 100), (299, 100), (150, 0), (150, 199)] {
            assert!(at(&c, x, y) < 0xe0e0e0, "a line at ({x}, {y}): {:06x}", at(&c, x, y));
        }
        assert_eq!(at(&c, 1, 100), 0xffffff, "one pixel wide");
    }

    #[test]
    fn a_page_fills_the_paper_s_width() {
        // A4 at 600 dpi: 4960 x 7016; a page 1100 x 1555 fills the width less the margins
        let (x, y, w, h) = on_paper(1100, 1555, 4960, 7016);
        assert_eq!((x, y), (165, 165));
        assert_eq!(w, 4960 - 330);
        assert!(h <= 7016 - 330 && h > 6000, "{h}");
    }

    #[test]
    fn the_open_dialog_s_answer_is_read() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let mut one = w("C:\\a\\b.txt");
        one.extend([0, 0]);
        assert_eq!(picked_paths(&one), vec![std::path::PathBuf::from("C:\\a\\b.txt")]);
        let mut many = w("C:\\a");
        many.push(0);
        many.extend(w("x.png"));
        many.push(0);
        many.extend(w("y.png"));
        many.extend([0, 0]);
        assert_eq!(picked_paths(&many), vec![std::path::Path::new("C:\\a").join("x.png"), std::path::Path::new("C:\\a").join("y.png")]);
        assert!(picked_paths(&[0, 0]).is_empty(), "cancelled");
    }

    #[test]
    fn a_settings_burst_redraws_only_when_the_followed_text_size_changed() {
        assert!(text_size_changed(true, Some(9.0), Some(12.0)), "bigger text: redraw");
        assert!(!text_size_changed(true, Some(9.0), Some(9.0)), "an unrelated setting: no redraw");
        assert!(!text_size_changed(true, Some(9.0), None), "unreadable: keep what is drawn");
        assert!(!text_size_changed(false, None, Some(12.0)), "a program that never followed stays as it is");
    }

    #[test]
    fn shortcuts_and_pointer_shapes() {
        assert_eq!(ctrl_key(0x54, false), Some(Key::Ctrl('t', false)), "Ctrl+T");
        assert_eq!(ctrl_key(0x4E, true), Some(Key::Ctrl('n', true)), "Ctrl+Shift+N");
        assert_eq!(ctrl_key(0xBB, false), Some(Key::Ctrl('=', false)), "Ctrl+= zooms in");
        assert_eq!(ctrl_key(0x30, false), Some(Key::Ctrl('0', false)));
        assert_eq!(ctrl_key(0xDD, false), Some(Key::Ctrl(']', false)), "Ctrl+] grows the letters");
        assert_eq!(ctrl_key(0xDB, false), Some(Key::Ctrl('[', false)));
        assert_eq!(ctrl_key(0xBE, true), Some(Key::Ctrl('.', true)), "Ctrl+Shift+> (Office)");
        assert_eq!(ctrl_key(0xBC, true), Some(Key::Ctrl(',', true)));
        assert_eq!(ctrl_key(0x20, false), Some(Key::Ctrl(' ', false)), "Ctrl+Space");
        assert_eq!(ctrl_key(0xBA, false), Some(Key::Ctrl(';', false)), "Ctrl+; (Excel: today's date)");
        assert_eq!(ctrl_key(0xBA, true), Some(Key::Ctrl(';', true)), "Ctrl+Shift+; (Excel: the time)");
        assert_eq!(ctrl_key(0x70, false), None);
        assert_eq!(idc(Cursor::Pointer), 32649, "a link: the hand");
        assert_eq!(idc(Cursor::Text), 32513, "text: the I-beam");
        assert_eq!(idc(Cursor::Default), 32512);
        assert_eq!(idc(Cursor::None), 0);
        for c in Cursor::ALL {
            assert!(c == Cursor::None || idc(c) >= 32512, "{} has a shape", c.css());
        }
    }

    #[test]
    fn alt_with_a_key_by_its_place_whatever_the_language() {
        // H's key (scan 0x23) is Alt+H with Thai typed too; Ctrl+Alt+1 (scan 2); Alt+Shift+Up by its vk
        assert_eq!(alt_chord(0x48, 0x23, false, false), Some(Alt::With(Key::Char('h'), false, false)));
        assert_eq!(alt_chord(0x31, 0x02, true, false), Some(Alt::With(Key::Char('1'), true, false)));
        assert_eq!(alt_chord(0x26, 0x48, false, true), Some(Alt::With(Key::Up, false, true)));
        assert_eq!(alt_chord(0x73, 0x3E, false, false), Some(Alt::With(Key::F(4), false, false)));
        assert_eq!(alt_chord(0x10, 0x2A, false, true), None, "Shift itself");
        assert_eq!(alt_chord(0x12, 0x38, false, false), None, "Alt itself");
        assert_eq!(alt_words(alt_chord(0x31, 0x02, true, false).unwrap()).as_deref(), Some("Ctrl+Alt+1"));
        assert_eq!(alt_words(alt_chord(0x26, 0x48, false, true).unwrap()).as_deref(), Some("Alt+Shift+Up"));
        assert_eq!(alt_words(alt_chord(0x4D, 0x32, true, false).unwrap()).as_deref(), Some("Ctrl+Alt+M"));
        assert_eq!(place_of_scan(0x20), Some('d'), "ก's key");
    }

    #[test]
    fn keys_and_letters_from_windows() {
        assert_eq!(key_of_vk(0x0D), Some(Key::Enter));
        assert_eq!(key_of_vk(0x25), Some(Key::Left));
        assert_eq!(key_of_vk(0x41), None, "A comes as WM_CHAR");
        let mut high = None;
        assert_eq!(char_of('ไ' as u16, &mut high), Some('ไ'), "Thai from Windows' Kedmanee");
        assert_eq!(char_of(0x0D, &mut high), None, "Enter is a key, not a letter");
        // 😀 U+1F600 comes as two units
        assert_eq!(char_of(0xD83D, &mut high), None);
        assert_eq!(char_of(0xDE00, &mut high), Some('😀'));
        assert_eq!((lo(0x0050_0020), hi(0x0050_0020)), (0x20, 0x50));
        assert_eq!(hi(0xFF88_0000u32 as i32 as isize), -120, "a wheel notch toward the person");
    }

    /// A printer's state in Thai, from what the spooler says; a DEVMODE's settings read back, only
    /// those its fields set; and the printers listed with a state (Microsoft Print to PDF is on
    /// every Windows; nothing is printed).
    #[test]
    fn printers_their_state_and_their_settings() {
        assert_eq!(printer_words(0, 0, 0), (true, "พร้อม".to_string()));
        assert_eq!(printer_words(0x400, 0, 0), (false, "ออฟไลน์".to_string()), "worked offline");
        assert_eq!(printer_words(0, 0x80, 2), (false, "ออฟไลน์ · 2 งานรอ".to_string()));
        assert_eq!(printer_words(0, 0x1, 0).1, "หยุดชั่วคราว");
        assert_eq!(printer_words(0, 0x10, 0).1, "มีปัญหา", "out of paper");
        let mut m = vec![0u8; 220];
        assert_eq!(mode_settings(&m), (None, None, None, None, None));
        assert_eq!(mode_settings(&m[..50]), (None, None, None, None, None), "too short: nothing read");
        set_mode(&mut m, Some(true), Some(9));
        m[86..88].copy_from_slice(&3i16.to_le_bytes());
        m[94..96].copy_from_slice(&2i16.to_le_bytes());
        m[100..102].copy_from_slice(&0i16.to_le_bytes());
        let f = u32::from_le_bytes([m[72], m[73], m[74], m[75]]) | 0x100 | 0x1000 | 0x8000;
        m[72..76].copy_from_slice(&f.to_le_bytes());
        assert_eq!(mode_settings(&m), (Some(true), Some(9), Some(3), Some(2), Some(false)));
        let states = printer_states();
        let (names, _) = printers();
        assert_eq!(states.len(), names.len());
        assert!(states.iter().all(|s| !s.words.is_empty()));
    }
}
