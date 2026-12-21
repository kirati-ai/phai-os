//! A picture on a window, as WinForms' PictureBox: read by phai-image (PNG, APNG, JPEG, GIF, WebP,
//! AVIF, HEIC, BMP, ICO, CUR, TIFF, DNG, DDS, JPEG XR: the same pixels on every system Phai runs on), stood upright
//! by its EXIF orientation, drawn whole inside the control - its shape kept - and drawn again at
//! every size. A path that is not absolute is looked for beside the program, then where it runs.
//!
//! Windows' own imaging (WIC) is asked only for the kinds Windows takes from the Store and
//! phai-image does not read (camera makers' own RAW, JPEG XL, and a DNG whose raw is in
//! JPEG XL with no preview beside it), and only here, in phai-ui's Windows part; it goes once
//! phai-image reads those. JPEG XR, AVIF and HEIF/HEIC files are phai-image's alone: what it does
//! not read (YCC of ICtCp, a JPEG XR of BT.2020's constant luminance, an HEIC predicted from
//! another picture or of several layers) opens as nothing, never through Windows.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging as wm;

use crate::win;

/// Where pictures with a relative path are found first - the designer sets it to the project.
static BASE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Relative picture paths are found under `dir` first (Phai Studio: the project's folder).
pub fn set_base(dir: Option<&Path>) {
    *BASE.lock().unwrap_or_else(|e| e.into_inner()) = dir.map(Path::to_path_buf);
}

/// Where a picture's file is: as written when absolute; else under the base, beside the
/// program, or where it runs - the first that is there.
pub fn resolve(path: &str) -> Option<PathBuf> {
    let p = PathBuf::from(path);
    if p.is_absolute() {
        return p.is_file().then_some(p);
    }
    let base = BASE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    [base, exe_dir, std::env::current_dir().ok()].into_iter().flatten().map(|d| d.join(&p)).find(|c| c.is_file())
}

/// A picture read into a 32-bit bitmap with its alpha premultiplied, and its size.
pub(crate) struct Image {
    pub(crate) bmp: Gdi::HBITMAP,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            let _ = Gdi::DeleteObject(self.bmp.into());
        }
    }
}

/// The largest picture read, as WIC's reader allowed: 16384 x 16384.
const MOST_SIDE: usize = 16384;

/// A picture's bytes as a bitmap ready to draw: phai-image's pixels, upright, at most `fit`
/// (width, height) when given (its shape kept). WIC only for what phai-image does not read.
fn from_bytes_fit(bytes: &[u8], fit: Option<(i32, i32)>) -> Option<Image> {
    let limits = phai_image::Limits { pixels: MOST_SIDE * MOST_SIDE, ..Default::default() };
    match phai_image::decode_with(bytes, &limits) {
        Ok(img) => {
            if img.width == 0 || img.height == 0 || img.width > MOST_SIDE || img.height > MOST_SIDE {
                return None;
            }
            let img = match phai_image::info(bytes).orientation {
                1 => img,
                o => phai_image::oriented(&img, o),
            };
            let img = match fit {
                Some((mw, mh)) if mw > 0 && mh > 0 && (img.width as i32 > mw || img.height as i32 > mh) => {
                    let to = self::fit(RECT { left: 0, top: 0, right: mw, bottom: mh }, img.width as i32, img.height as i32);
                    phai_image::resize(&img, (to.right - to.left).max(1) as usize, (to.bottom - to.top).max(1) as usize)
                }
                _ => img,
            };
            bitmap_of(&img)
        }
        Err(_) if phai_image::jxr::is_jxr(bytes) || phai_image::avif::is_avif(bytes) || phai_image::avif::is_heic(bytes) => None,
        Err(_) => unsafe { wic(bytes, fit) },
    }
}

/// A picture's bytes made exactly `w` x `h` pixels for an image list (a ListView's large pictures): as
/// large as fits, its shape kept, in the middle, clear round it; a smaller one is not made larger. None
/// when the bytes are not a picture phai-image reads.
pub(crate) fn framed(bytes: &[u8], w: i32, h: i32) -> Option<Image> {
    let (w, h) = (usize::try_from(w).ok().filter(|v| *v > 0)?, usize::try_from(h).ok().filter(|v| *v > 0)?);
    let img = framed_rgba(bytes, w, h)?;
    bitmap_of(&img)
}

/// [`framed`]'s pixels, straight RGBA, `w` x `h`.
pub(crate) fn framed_rgba(bytes: &[u8], w: usize, h: usize) -> Option<phai_image::Image> {
    let limits = phai_image::Limits { pixels: MOST_SIDE * MOST_SIDE, ..Default::default() };
    let img = phai_image::decode_with(bytes, &limits).ok()?;
    if img.width == 0 || img.height == 0 || img.width > MOST_SIDE || img.height > MOST_SIDE {
        return None;
    }
    let img = match phai_image::info(bytes).orientation {
        1 => img,
        o => phai_image::oriented(&img, o),
    };
    let img = if img.width > w || img.height > h {
        let to = fit(RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }, img.width as i32, img.height as i32);
        phai_image::resize(&img, (to.right - to.left).max(1) as usize, (to.bottom - to.top).max(1) as usize)
    } else {
        img
    };
    let (x0, y0) = ((w - img.width.min(w)) / 2, (h - img.height.min(h)) / 2);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..img.height.min(h) {
        let from = &img.rgba[y * img.width * 4..(y * img.width + img.width.min(w)) * 4];
        let at = ((y0 + y) * w + x0) * 4;
        rgba[at..at + from.len()].copy_from_slice(from);
    }
    Some(phai_image::Image { width: w, height: h, rgba })
}

/// Straight RGBA as the 32-bit top-down bitmap GDI's AlphaBlend draws: B, G, R, A, each colour
/// premultiplied by its alpha.
fn bitmap_of(img: &phai_image::Image) -> Option<Image> {
    let (w, h) = (i32::try_from(img.width).ok()?, i32::try_from(img.height).ok()?);
    if img.rgba.len() != img.width * img.height * 4 {
        return None;
    }
    let info = Gdi::BITMAPINFO {
        bmiHeader: Gdi::BITMAPINFOHEADER { biSize: std::mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: Gdi::BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    unsafe {
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = Gdi::CreateDIBSection(None, &info, Gdi::DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = Gdi::DeleteObject(bmp.into());
            return None;
        }
        let buf = std::slice::from_raw_parts_mut(bits as *mut u8, img.rgba.len());
        for (d, s) in buf.as_chunks_mut::<4>().0.iter_mut().zip(img.rgba.as_chunks::<4>().0) {
            let a = s[3] as u32;
            let pre = |c: u8| ((c as u32 * a + 127) / 255) as u8;
            *d = [pre(s[2]), pre(s[1]), pre(s[0]), s[3]];
        }
        Some(Image { bmp, w, h })
    }
}

/// What phai-image cannot read yet, through Windows' WIC (see the top of this file).
unsafe fn wic(bytes: &[u8], fit: Option<(i32, i32)>) -> Option<Image> {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let stream = factory.CreateStream().ok()?;
    stream.InitializeFromMemory(bytes).ok()?;
    let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
    decode(&factory, &decoder, fit)
}

pub(crate) fn load(path: &Path) -> Option<Image> {
    // a file larger than any picture read here is not read whole (a 16384 x 16384 BMP is 1 GiB)
    let len = std::fs::metadata(path).ok()?.len();
    if len > (MOST_SIDE * MOST_SIDE * 4 + (1 << 20)) as u64 {
        return None;
    }
    from_bytes_fit(&std::fs::read(path).ok()?, None)
}

/// The first frame of `decoder` as a premultiplied 32-bit bitmap - made at most `fit` (width,
/// height) when given, its shape kept, with Windows' good scaling rather than a blur at draw time.
unsafe fn decode(factory: &IWICImagingFactory, decoder: &IWICBitmapDecoder, fit: Option<(i32, i32)>) -> Option<Image> {
    let frame = decoder.GetFrame(0).ok()?;
    let (mut w, mut h) = (0u32, 0u32);
    frame.GetSize(&mut w, &mut h).ok()?;
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return None;
    }
    let source: IWICBitmapSource = match fit {
        Some((mw, mh)) if mw > 0 && mh > 0 && (w as i32 > mw || h as i32 > mh) => {
            let to = self::fit(RECT { left: 0, top: 0, right: mw, bottom: mh }, w as i32, h as i32);
            let (tw, th) = ((to.right - to.left).max(1) as u32, (to.bottom - to.top).max(1) as u32);
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeHighQualityCubic).ok()?;
            w = tw;
            h = th;
            windows::core::Interface::cast(&scaler).ok()?
        }
        _ => windows::core::Interface::cast(&frame).ok()?,
    };
    let conv = factory.CreateFormatConverter().ok()?;
    conv.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
    let info = Gdi::BITMAPINFO {
        bmiHeader: Gdi::BITMAPINFOHEADER { biSize: std::mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: Gdi::BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let bmp = Gdi::CreateDIBSection(None, &info, Gdi::DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    let stride = w * 4;
    let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (stride * h) as usize);
    if conv.CopyPixels(std::ptr::null(), stride, buf).is_err() {
        let _ = Gdi::DeleteObject(bmp.into());
        return None;
    }
    Some(Image { bmp, w: w as i32, h: h as i32 })
}

/// A picture made ready to draw again and again - a list's small pictures, say - without
/// reading it each time.
pub struct Bitmap(Image);

impl Bitmap {
    /// A picture held in memory (any kind phai-image reads), made at most `max_w` by `max_h` device
    /// pixels (its shape kept; a smaller one stays as it is).
    pub fn from_bytes(bytes: &[u8], max_w: i32, max_h: i32) -> Option<Bitmap> {
        from_bytes_fit(bytes, Some((max_w, max_h))).map(Bitmap)
    }

    /// Its width and height.
    pub fn size(&self) -> (i32, i32) {
        (self.0.w, self.0.h)
    }

    /// Drawn on `dc` as large as fits in `r`, its shape kept, in the middle; where it went.
    pub fn draw_in(&self, dc: Gdi::HDC, r: RECT) -> RECT {
        let to = fit(r, self.0.w, self.0.h);
        unsafe {
            let src = Gdi::CreateCompatibleDC(Some(dc));
            let old = Gdi::SelectObject(src, self.0.bmp.into());
            let blend = Gdi::BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 /* AC_SRC_ALPHA */ };
            let _ = Gdi::AlphaBlend(dc, to.left, to.top, to.right - to.left, to.bottom - to.top, src, 0, 0, self.0.w, self.0.h, blend);
            Gdi::SelectObject(src, old);
            let _ = Gdi::DeleteDC(src);
        }
        to
    }
}

struct Picture {
    image: Option<Image>,
    /// SizeMode: 0 zoom, 1 normal, 2 stretch, 3 center.
    mode: u8,
}

/// How the picture fills its box: `"zoom"`, `"normal"`, `"stretch"` or `"center"`.
pub fn set_size_mode(h: HWND, mode: &str) {
    if let Some(p) = unsafe { win::state::<Picture>(h) } {
        p.mode = match mode { "normal" => 1, "stretch" => 2, "center" => 3, _ => 0 };
        unsafe {
            let _ = Gdi::InvalidateRect(Some(h), None, false);
        }
    }
}

/// A picture control showing the file at `path` (nothing shown when it cannot be read).
pub fn picture(parent: HWND, id: i32, path: &str) -> HWND {
    let class = win::register("PhaiPicture", Some(proc_), None);
    let h = unsafe {
        wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_CLIPSIBLINGS, 0, 0, 10, 10, Some(parent), Some(wm::HMENU(id as isize as *mut _)), Some(win::instance()), None).unwrap_or_default()
    };
    win::set_state(h, Box::new(Picture { image: None, mode: 0 }));
    // the sheet knows it as `picture` (its .class and #id from the form)
    win::register_kind(h, win::Kind::Picture);
    set_picture(h, path);
    h
}

/// Shows another file in a picture control; an empty path shows none.
pub fn set_picture(h: impl Into<HWND>, path: &str) {
    let h: HWND = h.into();
    if let Some(p) = unsafe { win::state::<Picture>(h) } {
        p.image = (!path.trim().is_empty()).then(|| resolve(path.trim())).flatten().and_then(|f| load(&f));
        unsafe {
            let _ = Gdi::InvalidateRect(Some(h), None, true);
        }
    }
}

/// Shows a picture held in memory (any kind phai-image reads: an icon built into the program, say);
/// bytes that are not a picture show none.
pub fn set_picture_bytes(h: impl Into<HWND>, bytes: &[u8]) {
    let h: HWND = h.into();
    if let Some(p) = unsafe { win::state::<Picture>(h) } {
        p.image = from_bytes_fit(bytes, None);
        unsafe {
            let _ = Gdi::InvalidateRect(Some(h), None, true);
        }
    }
}

/// Where a `w` by `h` picture goes in `r`: as large as fits, its shape kept, in the middle.
pub fn fit(r: RECT, w: i32, h: i32) -> RECT {
    let (rw, rh) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 || rw <= 0 || rh <= 0 {
        return RECT { left: r.left, top: r.top, right: r.left, bottom: r.top };
    }
    let (sw, sh) = if rw as i64 * h as i64 <= rh as i64 * w as i64 { (rw, (rw as i64 * h as i64 / w as i64) as i32) } else { ((rh as i64 * w as i64 / h as i64) as i32, rh) };
    let x = r.left + (rw - sw) / 2;
    let y = r.top + (rh - sh) / 2;
    RECT { left: x, top: y, right: x + sw, bottom: y + sh }
}

extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        wm::WM_ERASEBKGND => LRESULT(1),
        wm::WM_SIZE => {
            unsafe {
                let _ = Gdi::InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        wm::WM_PAINT => unsafe {
            let mut ps = Gdi::PAINTSTRUCT::default();
            let screen = Gdi::BeginPaint(h, &mut ps);
            let buf = crate::win::off_screen(h, screen);
            let dc = buf.dc;
            let mut r = RECT::default();
            let _ = wm::GetClientRect(h, &mut r);
            // what is behind it and its frame: its sheet's (`picture { background; border-color }`),
            // else the window's and the theme's line
            let st = win::style_of(h, win::Kind::Picture, crate::theme::State::default());
            let bg = st.background.filter(|c| c.a > 0).unwrap_or_else(|| win::window_background_for(h));
            win::fill(dc, &r, bg);
            let mode = win::state::<Picture>(h).map(|p| p.mode).unwrap_or(0);
            match win::state::<Picture>(h).and_then(|p| p.image.as_ref()) {
                Some(img) => {
                    let to = match mode {
                        1 => RECT { left: 0, top: 0, right: img.w, bottom: img.h },
                        2 => r,
                        3 => {
                            let (x, y) = ((r.right - img.w) / 2, (r.bottom - img.h) / 2);
                            RECT { left: x, top: y, right: x + img.w, bottom: y + img.h }
                        }
                        _ => fit(r, img.w, img.h),
                    };
                    let src = Gdi::CreateCompatibleDC(Some(dc));
                    let old = Gdi::SelectObject(src, img.bmp.into());
                    let blend = Gdi::BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 /* AC_SRC_ALPHA */ };
                    let _ = Gdi::SetStretchBltMode(dc, Gdi::HALFTONE);
                    let _ = Gdi::AlphaBlend(dc, to.left, to.top, to.right - to.left, to.bottom - to.top, src, 0, 0, img.w, img.h, blend);
                    Gdi::SelectObject(src, old);
                    let _ = Gdi::DeleteDC(src);
                }
                None => {
                    // No picture: a faint frame, so the control can be seen and placed.
                    let line = st.border_color.or_else(|| crate::theme::current().var_color("--border")).unwrap_or(crate::theme::Color::rgb(0xc8, 0xc8, 0xc8));
                    win::fill(dc, &RECT { left: r.left, top: r.top, right: r.right, bottom: r.top + 1 }, line);
                    win::fill(dc, &RECT { left: r.left, top: r.bottom - 1, right: r.right, bottom: r.bottom }, line);
                    win::fill(dc, &RECT { left: r.left, top: r.top, right: r.left + 1, bottom: r.bottom }, line);
                    win::fill(dc, &RECT { left: r.right - 1, top: r.top, right: r.right, bottom: r.bottom }, line);
                }
            }
            drop(buf);
            let _ = Gdi::EndPaint(h, &ps);
            LRESULT(0)
        },
        wm::WM_NCDESTROY => {
            let _ = unsafe { win::take_state::<Picture>(h) };
            win::forget_kind(h);
            win::def(h, msg, w, l)
        }
        _ => win::def(h, msg, w, l),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// phai-image's test pictures: every kind PictureBox opened through WIC (tests/wic.rs there
    /// checks their pixels against WIC's), and the ones it reads beside.
    fn pictures() -> Vec<PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-image/tests/data");
        let mut all: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| phai_image::is_picture(&p.to_string_lossy())).collect();
        all.sort();
        all
    }

    /// The bitmap's pixels as GDI holds them (B, G, R, A premultiplied, top row first).
    fn bits(img: &Image) -> Vec<u8> {
        unsafe {
            let mut ds = Gdi::DIBSECTION::default();
            let n = Gdi::GetObjectW(img.bmp.into(), std::mem::size_of::<Gdi::DIBSECTION>() as i32, Some(&mut ds as *mut _ as *mut _));
            assert!(n > 0 && !ds.dsBm.bmBits.is_null());
            std::slice::from_raw_parts(ds.dsBm.bmBits as *const u8, (img.w * img.h * 4) as usize).to_vec()
        }
    }

    /// Every picture opens, upright, at its size, its pixels phai-image's premultiplied; each kind
    /// WIC opened is opened at the size WIC gave (turned when its EXIF says so); a JPEG XR
    /// phai-image does not read is not handed to WIC.
    #[test]
    fn picturebox_opens_every_kind_wic_opened() {
        let files = pictures();
        let kinds: std::collections::BTreeSet<String> = files.iter().filter_map(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).collect();
        for k in ["png", "jpg", "gif", "webp", "avif", "heic", "bmp", "ico", "cur", "tif", "dng", "dds", "jxr"] {
            assert!(kinds.contains(k), "no {k} picture to try");
        }
        // an HEIC phai-image refuses (cut short) is not handed to Windows either
        let heic = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-image/tests/data/heic_grid_alpha.heic")).unwrap();
        assert!(phai_image::decode(&heic[..heic.len() - 40]).is_err());
        assert!(from_bytes_fit(&heic[..heic.len() - 40], None).is_none());
        let mut wic_opened = 0;
        let mut refused = 0;
        for f in &files {
            let bytes = std::fs::read(f).unwrap();
            let Ok(want) = phai_image::decode(&bytes) else {
                // what phai-image does not read may only be a JPEG XR it refuses, which
                // Windows would open: PictureBox opens it as nothing, not through Windows
                assert!(phai_image::jxr::is_jxr(&bytes), "{}: phai-image does not read it", f.display());
                assert!(unsafe { wic(&bytes, None) }.is_some(), "{}: Windows opens it", f.display());
                assert!(load(f).is_none(), "{}: opened through Windows", f.display());
                refused += 1;
                continue;
            };
            let img = load(f).unwrap_or_else(|| panic!("{}: not opened", f.display()));
            let o = phai_image::info(&bytes).orientation;
            let want = if o == 1 { want } else { phai_image::oriented(&want, o) };
            assert_eq!((img.w as usize, img.h as usize), (want.width, want.height), "{}", f.display());
            let got = bits(&img);
            for (g, s) in got.as_chunks::<4>().0.iter().zip(want.rgba.as_chunks::<4>().0) {
                let a = s[3] as u32;
                let pre = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                assert_eq!(*g, [pre(s[2]), pre(s[1]), pre(s[0]), s[3]], "{}", f.display());
            }
            // what WIC made of the same bytes, where it opens them
            if let Some(w) = unsafe { wic(&bytes, None) } {
                wic_opened += 1;
                let (ww, wh) = if (5..=8).contains(&o) { (w.h, w.w) } else { (w.w, w.h) };
                // an ICO's largest picture, where WIC took the file's first; a DNG's raw, where
                // WIC's DNG codec gives only IFD 0's thumbnail (8 x 8 in these files)
                if !matches!(f.extension().and_then(|e| e.to_str()), Some("ico" | "cur" | "dng")) {
                    assert_eq!((img.w, img.h), (ww, wh), "{}: WIC's size", f.display());
                }
            }
        }
        assert!(wic_opened >= 60, "WIC opened {wic_opened} of {}", files.len());
        assert_eq!(refused, 0, "every JPEG XR here is phai-image's, high dynamic range and n channels too");
    }

    /// A picture held in memory is made to fit, its shape kept; a small one stays as it is; what
    /// is no picture opens as nothing.
    #[test]
    fn a_bitmap_from_bytes_fits_its_box() {
        let png = phai_image::png::encode(&phai_image::Image { width: 300, height: 100, rgba: [10, 200, 30, 255].repeat(300 * 100) });
        assert_eq!(Bitmap::from_bytes(&png, 60, 60).unwrap().size(), (60, 20));
        assert_eq!(Bitmap::from_bytes(&png, 600, 600).unwrap().size(), (300, 100));
        assert!(Bitmap::from_bytes(b"not a picture", 60, 60).is_none());
        assert!(Bitmap::from_bytes(&png[..40], 60, 60).is_none());
    }

    #[test]
    fn a_picture_fits_whole_with_its_shape() {
        let r = RECT { left: 0, top: 0, right: 200, bottom: 100 };
        let f = fit(r, 400, 400);
        assert_eq!((f.left, f.top, f.right, f.bottom), (50, 0, 150, 100), "square in a wide box: as tall as the box, in the middle");
        let f = fit(r, 400, 100);
        assert_eq!((f.left, f.top, f.right, f.bottom), (0, 25, 200, 75));
    }
}
