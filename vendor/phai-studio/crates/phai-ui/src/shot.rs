//! Photographs a window to PNG - how it really looks, rounded corners and all. Bugs in how a
//! window looks do not show in code (PhaiDesk's lesson): every window is checked by its picture.

use std::path::Path;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging as wm;

/// The window's pixels, RGBA top row first, with its size.
pub fn capture(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    const PW_RENDERFULLCONTENT: u32 = 2;
    // PW_RENDERFULLCONTENT takes what the screen shows, rounded corners and all - but for some
    // windows (a ListView in Details, a window with a context menu, seen in the guide's demos) it
    // hands back the frame with a black inside. Then the window is copied off the screen, brought
    // to the front first; and if even that fails, it is asked to draw itself (flag 0, which draws
    // an old-style frame).
    let full = capture_with(hwnd, PW_RENDERFULLCONTENT)?;
    if mostly_black(&full) {
        if let Some(seen) = from_screen(hwnd).filter(|c| !mostly_black(c)) {
            return Some(seen);
        }
        if let Some(own) = capture_with(hwnd, 0).filter(|c| !mostly_black(c)) {
            return Some(own);
        }
    }
    Some(full)
}

/// The window as the screen shows it: its visible bounds (without the invisible resize border
/// GetWindowRect counts) copied from the screen, the window brought to the front first.
fn from_screen(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    from_screen_around(hwnd, 0)
}

/// [`from_screen`], with `m` pixels more of the screen on each side.
fn from_screen_around(hwnd: HWND, m: i32) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let _ = wm::SetForegroundWindow(hwnd);
        let _ = Gdi::RedrawWindow(Some(hwnd), None, None, Gdi::RDW_INVALIDATE | Gdi::RDW_UPDATENOW | Gdi::RDW_ALLCHILDREN);
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    screen_as_is_around(hwnd, m)
}

/// The window's place on the screen copied as it is, nothing brought forward - a menu open over it
/// stays open.
fn screen_as_is(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    screen_as_is_around(hwnd, 0)
}

/// [`screen_as_is`], with `m` pixels more of the screen on each side.
fn screen_as_is_around(hwnd: HWND, m: i32) -> Option<(Vec<u8>, u32, u32)> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    unsafe {
        let mut r = RECT::default();
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32).ok()?;
        let r = RECT { left: r.left - m, top: r.top - m, right: r.right + m, bottom: r.bottom + m };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = Gdi::GetDC(None);
        let dc = Gdi::CreateCompatibleDC(Some(screen));
        let bmp = Gdi::CreateCompatibleBitmap(screen, w, h);
        let old = Gdi::SelectObject(dc, bmp.into());
        let ok = Gdi::BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, Gdi::SRCCOPY).is_ok();
        Gdi::SelectObject(dc, old);
        let mut info = Gdi::BITMAPINFO {
            bmiHeader: Gdi::BITMAPINFOHEADER { biSize: std::mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: Gdi::BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let lines = Gdi::GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, Gdi::DIB_RGB_COLORS);
        let _ = Gdi::DeleteObject(bmp.into());
        let _ = Gdi::DeleteDC(dc);
        Gdi::ReleaseDC(None, screen);
        if !ok || lines == 0 {
            return None;
        }
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Some((px, w as u32, h as u32))
    }
}

/// More than nine pixels in ten of its inside pure black (the title bar left out, which the
/// black ones keep): a picture PrintWindow could not take.
fn mostly_black((px, w, h): &(Vec<u8>, u32, u32)) -> bool {
    let (w, h) = (*w as usize, *h as usize);
    let rows = h * 3 / 10..h * 9 / 10;
    let (mut all, mut black) = (0usize, 0usize);
    for y in rows {
        for p in px[y * w * 4..(y + 1) * w * 4].as_chunks::<4>().0 {
            all += 1;
            black += usize::from(p[0] == 0 && p[1] == 0 && p[2] == 0);
        }
    }
    all > 0 && black * 10 > all * 9
}

fn capture_with(hwnd: HWND, flags: u32) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut r = RECT::default();
        wm::GetWindowRect(hwnd, &mut r).ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = Gdi::GetDC(None);
        let dc = Gdi::CreateCompatibleDC(Some(screen));
        let bmp = Gdi::CreateCompatibleBitmap(screen, w, h);
        let old = Gdi::SelectObject(dc, bmp.into());
        let ok = PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(flags)).as_bool();
        let mut info = Gdi::BITMAPINFO {
            bmiHeader: Gdi::BITMAPINFOHEADER {
                biSize: std::mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: Gdi::BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        Gdi::SelectObject(dc, old);
        let lines = Gdi::GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, Gdi::DIB_RGB_COLORS);
        let _ = Gdi::DeleteObject(bmp.into());
        let _ = Gdi::DeleteDC(dc);
        Gdi::ReleaseDC(None, screen);
        if !ok || lines == 0 {
            return None;
        }
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Some((px, w as u32, h as u32))
    }
}

/// Saves the window as a PNG at `path`. `PHAI_SHOT_AROUND=<px>`: the screen around it as well,
/// that far on each side - the shadow Windows draws outside a window is not in the window.
pub fn save(hwnd: HWND, path: &Path) -> std::io::Result<()> {
    let around = std::env::var("PHAI_SHOT_AROUND").ok().and_then(|n| n.parse::<i32>().ok()).filter(|n| *n > 0);
    let taken = match around {
        Some(m) => from_screen_around(hwnd, m),
        None => capture(hwnd),
    };
    let (px, w, h) = taken.ok_or_else(|| std::io::Error::other("PrintWindow could not photograph the window"))?;
    write_png(path, &px, w, h)
}

/// Saves what the screen shows where the window is - a menu open over it, too - as a PNG.
pub fn save_screen(hwnd: HWND, path: &Path) -> std::io::Result<()> {
    let (px, w, h) = screen_as_is(hwnd).ok_or_else(|| std::io::Error::other("the screen could not be copied"))?;
    write_png(path, &px, w, h)
}

/// Pixels (red, green, blue, alpha; top row first) saved as a PNG - what `paint::picture` drew.
pub fn save_png(path: &Path, rgba: &[u8], w: u32, h: u32) -> std::io::Result<()> {
    write_png(path, rgba, w, h)
}

/// Phai's own PNG writer (phai-image, filtered row by row and deflated by phai-gzip: a screen comes out small).
fn write_png(path: &Path, px: &[u8], w: u32, h: u32) -> std::io::Result<()> {
    let (w, h) = (w as usize, h as usize);
    if w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(px.len()) {
        return Err(std::io::Error::other(format!("{} bytes are not a {w} by {h} picture", px.len())));
    }
    let img = phai_image::Image { width: w, height: h, rgba: px.to_vec() };
    std::fs::write(path, phai_image::png::encode_with(&img, &phai_gzip::deflate))
}
