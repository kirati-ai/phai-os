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
    fn ReleaseCapture() -> BOOL;
    fn ScreenToClient(h: HWND, p: *mut [i32; 2]) -> BOOL;
    fn SetWindowTextW(h: HWND, s: *const u16) -> BOOL;
}
#[link(name = "gdi32")]
extern "system" {
    fn StretchDIBits(dc: isize, x: i32, y: i32, w: i32, h: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: *const c_void, info: *const BITMAPINFO, usage: u32, rop: u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_QUIT: u32 = 0x0012;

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
    Key(Key),
}

thread_local! {
    static EVENTS: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    static HIGH: RefCell<Option<u16>> = const { RefCell::new(None) };
}

fn note(e: Ev) {
    EVENTS.with(|q| q.borrow_mut().push(e));
}

fn lo(l: isize) -> i32 {
    (l & 0xFFFF) as u16 as i16 as i32
}
fn hi(l: isize) -> i32 {
    ((l >> 16) & 0xFFFF) as u16 as i16 as i32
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
    match m {
        WM_CLOSE => note(Ev::Close),
        WM_DESTROY => {}
        WM_SIZE => note(Ev::Size(lo(l), hi(l))),
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            unsafe {
                BeginPaint(h, &mut ps);
                EndPaint(h, &ps);
            }
            note(Ev::Paint);
        }
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => note(Ev::Move(lo(l), hi(l))),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            unsafe { SetCapture(h) };
            note(Ev::Move(lo(l), hi(l)));
            note(Ev::Button(button(m), true));
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            unsafe { ReleaseCapture() };
            note(Ev::Move(lo(l), hi(l)));
            note(Ev::Button(button(m), false));
        }
        WM_MOUSEWHEEL => {
            // the wheel's place is on the screen; a notch is 120, turned away from the person
            // (positive) to read what is above
            let mut p = [lo(l), hi(l)];
            unsafe { ScreenToClient(h, &mut p) };
            let notches = hi(w as isize) as f32 / 120.0;
            note(Ev::Wheel(p[0], p[1], -notches * 48.0));
        }
        WM_KEYDOWN => {
            if let Some(k) = key_of_vk(w) {
                note(Ev::Key(k));
            }
        }
        WM_CHAR => {
            if let Some(c) = HIGH.with(|hg| char_of(w as u16, &mut hg.borrow_mut())) {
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

/// Puts the canvas on the window.
fn blit(h: HWND, c: &Canvas) {
    let info = BITMAPINFO {
        size: 40,
        width: c.w as i32,
        // negative: the first row is the top one
        height: -(c.h as i32),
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
    unsafe {
        let dc = GetDC(h);
        // SRCCOPY, DIB_RGB_COLORS
        StretchDIBits(dc, 0, 0, c.w as i32, c.h as i32, 0, 0, c.w as i32, c.h as i32, c.px.as_ptr() as *const c_void, &info, 0, 0x00CC_0020);
        ReleaseDC(h, dc);
    }
}

/// Opens the window and runs until it is closed.
pub fn run(title: &str, app_id: &str, prog: &mut dyn Program) -> io::Result<()> {
    let [fw, fh] = prog.form().size;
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
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
        let t = wide(title);
        const CW_USEDEFAULT: i32 = i32::MIN;
        CreateWindowExW(0, class.as_ptr(), t.as_ptr(), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, 0, 0, inst, std::ptr::null_mut())
    };
    if hwnd == 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe { ShowWindow(hwnd, 1) };
    let mut canvas = Canvas::new(w as usize, h as usize);
    let mut look = phai_display::look(w as usize, h as usize);
    let mut springs = Springs::default();
    let mut stepped = Instant::now();
    let started = Instant::now();
    let mut ptr = (-1i32, -1i32);
    let mut dirty = true;
    let mut shown_title = String::new();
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
        let evs: Vec<Ev> = EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        for e in evs {
            let area = Rect::new(0, 0, w, h);
            let form = *prog.form();
            match e {
                Ev::Close => {
                    prog.closing();
                    unsafe { DestroyWindow(hwnd) };
                    return Ok(());
                }
                Ev::Size(cw, ch) => {
                    if cw > 0 && ch > 0 && (cw, ch) != (w, h) {
                        (w, h) = (cw, ch);
                        canvas = Canvas::new(w as usize, h as usize);
                        look = phai_display::look(w as usize, h as usize);
                    }
                    dirty = true;
                }
                Ev::Paint => dirty = true,
                Ev::Move(x, y) => {
                    if (x, y) != ptr {
                        ptr = (x, y);
                        dirty |= prog.pointer(Pointer::Move(x, y));
                    }
                }
                Ev::Button(b, down) => {
                    let mut s = Surface { c: &mut canvas, look: &mut look };
                    let left = b == phai_input::BTN_LEFT as u32;
                    if down && left && form.click_text(&mut s, area, prog.live_mut(), ptr.0, ptr.1) {
                        dirty = true;
                    } else if let (true, true, Some(c)) = (down, left, form.hit(area, prog.live(), ptr.0, ptr.1)) {
                        prog.clicked(c);
                        dirty = true;
                    } else {
                        dirty |= prog.pointer(if down { Pointer::Down(ptr.0, ptr.1, b) } else { Pointer::Up(ptr.0, ptr.1, b) });
                    }
                }
                Ev::Wheel(x, y, down) => dirty |= prog.pointer(Pointer::Wheel(x, y, 0.0, down)),
                Ev::Key(k) => {
                    // the text box with the keyboard first, then the program
                    let before = prog.live().focus.clone().and_then(|f| prog.live().edits.get(&f).map(|e| e.text.clone()));
                    let mut s = Surface { c: &mut canvas, look: &mut look };
                    let took = edit_key(k).is_some_and(|ek| form.type_key(&mut s, area, prog.live_mut(), ek));
                    if took {
                        let id = prog.live().focus.clone().unwrap_or_default();
                        if prog.live().edits.get(&id).map(|e| &e.text) != before.as_ref() {
                            prog.typed(&id);
                        }
                    } else {
                        prog.key(k);
                    }
                    dirty = true;
                }
            }
        }
        // the springs: what is under the pointer swells, what is not springs back
        let form = *prog.form();
        let area = Rect::new(0, 0, w, h);
        let on = form.hover_keys(area, prog.live(), ptr.0, ptr.1);
        for k in &on {
            springs.aim(k, 1.0);
        }
        springs.rest_all_but(&on);
        form.aim(prog.live(), &mut springs);
        let dt = stepped.elapsed().as_secs_f32().min(0.05);
        stepped = Instant::now();
        let phase = started.elapsed().as_secs_f32();
        let blink = prog.live().focus.is_some() && ((phase * 2.0).fract() < 0.6) != ((prog.live().phase * 2.0).fract() < 0.6);
        prog.live_mut().phase = phase;
        // every part asked each time (a busy program still needs its tick: Phai Browser loads in it)
        let (stepped_springs, busy, ticked) = (springs.step(dt), prog.busy(), prog.tick());
        if stepped_springs || busy || ticked || blink {
            dirty = true;
        }
        // the window's title: the program's own (a page's title), else the form's
        let t = prog.title().unwrap_or_else(|| prog.form().title.to_string());
        if t != shown_title && !t.is_empty() {
            shown_title = t;
            let wt = wide(&shown_title);
            unsafe { SetWindowTextW(hwnd, wt.as_ptr()) };
        }
        if dirty {
            render(&mut canvas, &mut look, prog, Some(&springs));
            blit(hwnd, &canvas);
            dirty = false;
        }
        // wait for input, or 16 ms (the springs and the program's own work go on)
        unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 16, 0x04FF) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
