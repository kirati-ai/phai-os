//! A control the program draws itself - WinForms' Paint event and its PaintEventArgs. A panel or a
//! picture whose `paint` event is set is drawn by the program's method each time Windows asks:
//! into a picture in memory first, then onto the screen in one step, so nothing flickers.
//! `ctl::Panel::invalidate()` asks for it again, as `Invalidate()` does.
//!
//! Places and sizes are the control's own pixels (`e.width`, `e.height`), its top left `0, 0`.

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{self, HDC};

use crate::theme::{self, Color};

/// What a Paint method draws on - WinForms' PaintEventArgs with its Graphics.
pub struct PaintEventArgs {
    dc: HDC,
    /// The control's size in pixels.
    pub width: i32,
    pub height: i32,
}

fn colour(css: &str) -> Color {
    theme::parse_color(css).unwrap_or(Color::rgb(0, 0, 0))
}

fn cr(c: Color) -> COLORREF {
    COLORREF(c.colorref())
}

impl PaintEventArgs {
    pub(crate) fn new(dc: HDC, width: i32, height: i32) -> PaintEventArgs {
        PaintEventArgs { dc, width, height }
    }

    /// The whole control in one colour - `#2a2a2c`, `white`, `var` colours of CSS.
    pub fn clear(&self, css: &str) {
        self.fill_rect(0, 0, self.width, self.height, css);
    }

    pub fn fill_rect(&self, x: i32, y: i32, w: i32, h: i32, css: &str) {
        crate::win::fill(self.dc, &RECT { left: x, top: y, right: x + w, bottom: y + h }, colour(css));
    }

    /// A line one pixel wide.
    pub fn draw_line(&self, x1: i32, y1: i32, x2: i32, y2: i32, css: &str) {
        unsafe {
            let pen = Gdi::CreatePen(Gdi::PS_SOLID, 1, cr(colour(css)));
            let old = Gdi::SelectObject(self.dc, pen.into());
            let _ = Gdi::MoveToEx(self.dc, x1, y1, None);
            let _ = Gdi::LineTo(self.dc, x2, y2);
            Gdi::SelectObject(self.dc, old);
            let _ = Gdi::DeleteObject(pen.into());
        }
    }

    /// A rectangle's edge, one pixel wide, inside `x, y, w, h`.
    pub fn draw_rect(&self, x: i32, y: i32, w: i32, h: i32, css: &str) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, css);
        self.fill_rect(x, y + h - 1, w, 1, css);
        self.fill_rect(x, y, 1, h, css);
        self.fill_rect(x + w - 1, y, 1, h, css);
    }

    /// How wide and high `text` is in the control's font - `TextRenderer.MeasureText`.
    pub fn text_size(&self, text: &str) -> (i32, i32) {
        let mut r = RECT { left: 0, top: 0, right: 10000, bottom: 10000 };
        let mut w: Vec<u16> = if text.is_empty() { vec![b' ' as u16] } else { text.encode_utf16().collect() };
        unsafe {
            crate::win::draw_text_w(self.dc, &mut w, &mut r, Gdi::DT_CALCRECT | Gdi::DT_NOPREFIX | Gdi::DT_SINGLELINE);
        }
        (if text.is_empty() { 0 } else { r.right - r.left }, r.bottom - r.top)
    }

    /// As [`Self::draw_text`], in the bold of the control's font.
    pub fn draw_text_bold(&self, text: &str, x: i32, y: i32, css: &str) {
        self.bold(|| self.draw_text(text, x, y, css));
    }

    /// As [`Self::text_size`], in the bold of the control's font.
    pub fn text_size_bold(&self, text: &str) -> (i32, i32) {
        let mut size = (0, 0);
        self.bold(|| size = self.text_size(text));
        size
    }

    /// `f` with the bold of the font chosen now, the font put back after.
    fn bold(&self, f: impl FnOnce()) {
        unsafe {
            let now = Gdi::GetCurrentObject(self.dc, Gdi::OBJ_FONT);
            let mut lf = Gdi::LOGFONTW::default();
            let got = Gdi::GetObjectW(now, std::mem::size_of::<Gdi::LOGFONTW>() as i32, Some(&mut lf as *mut _ as *mut _));
            if got == 0 {
                f();
                return;
            }
            lf.lfWeight = 700;
            let b = Gdi::CreateFontIndirectW(&lf);
            let old = Gdi::SelectObject(self.dc, b.into());
            f();
            Gdi::SelectObject(self.dc, old);
            let _ = Gdi::DeleteObject(b.into());
        }
    }

    /// A glyph of the icon font (`phai_ui::icon::glyph::KEY`), `size` square, its top left at
    /// `x, y`, in `css`'s colour; nothing where the icon font is missing.
    pub fn draw_glyph(&self, glyph: u16, x: i32, y: i32, size: i32, css: &str) {
        if let Some(px) = crate::icon::glyph_pixels(glyph, size, colour(css)) {
            self.draw_pixels_alpha(&px, (size, size), (x, y, size, size));
        }
    }

    /// Words in the control's font, their top left at `x, y`.
    pub fn draw_text(&self, text: &str, x: i32, y: i32, css: &str) {
        let mut r = RECT { left: x, top: y, right: self.width.max(x + 1), bottom: self.height.max(y + 1) };
        self.text(text, &mut r, css, Gdi::DT_NOPREFIX);
    }

    /// Words centred in the control - "Connecting..." - their lines kept, long ones wrapped
    /// inside a margin, the block in the middle.
    pub fn draw_text_centered(&self, text: &str, css: &str) {
        if text.is_empty() {
            return;
        }
        let margin = (self.width / 10).min(40);
        let flags = Gdi::DT_CENTER | Gdi::DT_WORDBREAK | Gdi::DT_NOPREFIX;
        let mut measure = RECT { left: margin, top: 0, right: (self.width - margin).max(margin + 1), bottom: self.height };
        let mut w: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            crate::win::draw_text_w(self.dc, &mut w, &mut measure, flags | Gdi::DT_CALCRECT);
        }
        let h = measure.bottom - measure.top;
        let top = ((self.height - h) / 2).max(0);
        let mut r = RECT { left: margin, top, right: (self.width - margin).max(margin + 1), bottom: top + h };
        self.text(text, &mut r, css, flags);
    }

    fn text(&self, text: &str, r: &mut RECT, css: &str, flags: Gdi::DRAW_TEXT_FORMAT) {
        if text.is_empty() {
            return;
        }
        unsafe {
            Gdi::SetBkMode(self.dc, Gdi::TRANSPARENT);
            Gdi::SetTextColor(self.dc, cr(colour(css)));
            let mut w: Vec<u16> = text.encode_utf16().collect();
            crate::win::draw_text_w(self.dc, &mut w, r, flags);
        }
    }

    /// A picture of `size` (width, height) pixels, 4 bytes each (blue, green, red, unused - what a
    /// screen capture gives), drawn into `place` (x, y, w, h): shrunk smoothly, grown as it is -
    /// `e.draw_pixels(&bgra, (pw, ph), e.fit(pw, ph))`.
    pub fn draw_pixels(&self, bgra: &[u8], size: (i32, i32), place: (i32, i32, i32, i32)) {
        let ((pw, ph), (x, y, w, h)) = (size, place);
        if pw <= 0 || ph <= 0 || bgra.len() < (pw * ph * 4) as usize {
            return;
        }
        let info = Gdi::BITMAPINFO {
            bmiHeader: Gdi::BITMAPINFOHEADER { biSize: std::mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32, biWidth: pw, biHeight: -ph, biPlanes: 1, biBitCount: 32, biCompression: Gdi::BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        unsafe {
            Gdi::SetStretchBltMode(self.dc, if w < pw { Gdi::HALFTONE } else { Gdi::COLORONCOLOR });
            let _ = Gdi::SetBrushOrgEx(self.dc, 0, 0, None);
            Gdi::StretchDIBits(self.dc, x, y, w, h, 0, 0, pw, ph, Some(bgra.as_ptr() as *const _), &info, Gdi::DIB_RGB_COLORS, Gdi::SRCCOPY);
        }
    }

    /// As [`Self::draw_pixels`], the picture's own transparency kept (its fourth byte) - a mouse
    /// pointer, an icon over what is drawn already.
    pub fn draw_pixels_alpha(&self, bgra: &[u8], size: (i32, i32), place: (i32, i32, i32, i32)) {
        let ((pw, ph), (x, y, w, h)) = (size, place);
        if let Some(icon) = crate::icon::from_bgra(bgra, pw, ph, 0, 0, true) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DrawIconEx(self.dc, x, y, icon, w.max(1), h.max(1), 0, None, windows::Win32::UI::WindowsAndMessaging::DI_NORMAL);
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
            }
        }
    }

    /// Where a picture of `pw` x `ph` fits the control whole, its shape kept and centred:
    /// `(x, y, w, h)` - never larger than it is.
    pub fn fit(&self, pw: i32, ph: i32) -> (i32, i32, i32, i32) {
        fit(self.width, self.height, pw, ph)
    }

    /// The device context, for drawing with Windows' own calls.
    pub fn hdc(&self) -> HDC {
        self.dc
    }
}

/// Where `pw` x `ph` fits `cw` x `ch` whole, its shape kept, centred, never grown.
pub fn fit(cw: i32, ch: i32, pw: i32, ph: i32) -> (i32, i32, i32, i32) {
    if pw <= 0 || ph <= 0 || cw <= 0 || ch <= 0 {
        return (0, 0, 0, 0);
    }
    let s = (cw as f64 / pw as f64).min(ch as f64 / ph as f64).min(1.0);
    let (w, h) = ((pw as f64 * s).round() as i32, (ph as f64 * s).round() as i32);
    ((cw - w) / 2, (ch - h) / 2, w, h)
}

/// What `draw` draws on a picture in memory of `w` x `h`, the window `font_of`'s font for its
/// words (`None`: Windows' own) and `background` under it: its pixels, red, green, blue and alpha
/// (always 255), top row first - for a picture saved to a file (`shot::save_png`), or a test
/// that looks at what a Paint method draws without a window on the screen.
pub fn picture(font_of: Option<HWND>, w: i32, h: i32, background: &str, draw: impl FnOnce(&PaintEventArgs)) -> Vec<u8> {
    let (w, h) = (w.max(1), h.max(1));
    unsafe {
        let screen = Gdi::GetDC(None);
        let dc = Gdi::CreateCompatibleDC(Some(screen));
        Gdi::ReleaseDC(None, screen);
        let info = Gdi::BITMAPINFO {
            bmiHeader: Gdi::BITMAPINFOHEADER { biSize: std::mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: Gdi::BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(bmp) = Gdi::CreateDIBSection(Some(dc), &info, Gdi::DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = Gdi::DeleteDC(dc);
            return vec![255; (w * h * 4) as usize];
        };
        let old = Gdi::SelectObject(dc, bmp.into());
        let font = font_of.map(|f| windows::Win32::UI::WindowsAndMessaging::SendMessageW(f, windows::Win32::UI::WindowsAndMessaging::WM_GETFONT, None, None).0).filter(|f| *f != 0);
        let font = font.map(|f| Gdi::HGDIOBJ(f as *mut _)).unwrap_or_else(|| Gdi::GetStockObject(Gdi::DEFAULT_GUI_FONT));
        let old_font = Gdi::SelectObject(dc, font);
        let e = PaintEventArgs::new(dc, w, h);
        e.clear(background);
        draw(&e);
        let _ = Gdi::GdiFlush();
        let mut px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Gdi::SelectObject(dc, old_font);
        Gdi::SelectObject(dc, old);
        let _ = Gdi::DeleteObject(bmp.into());
        let _ = Gdi::DeleteDC(dc);
        px
    }
}

/// `WM_PAINT` of a control whose Paint the program draws: `draw` given the args on a picture in
/// memory, the picture then copied to the screen.
pub(crate) fn paint(h: HWND, draw: impl FnOnce(&PaintEventArgs)) {
    unsafe {
        let mut ps = Gdi::PAINTSTRUCT::default();
        let hdc = Gdi::BeginPaint(h, &mut ps);
        let mut r = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut r);
        let (w, hh) = (r.right.max(1), r.bottom.max(1));
        let dc = Gdi::CreateCompatibleDC(Some(hdc));
        let bitmap = Gdi::CreateCompatibleBitmap(hdc, w, hh);
        let old = Gdi::SelectObject(dc, bitmap.into());
        // The window's own colour under whatever is drawn, and its font for words.
        crate::win::fill(dc, &r, crate::win::window_background_for(h));
        let font = windows::Win32::UI::WindowsAndMessaging::SendMessageW(h, windows::Win32::UI::WindowsAndMessaging::WM_GETFONT, None, None).0;
        let old_font = (font != 0).then(|| Gdi::SelectObject(dc, Gdi::HGDIOBJ(font as *mut _)));
        draw(&PaintEventArgs::new(dc, w, hh));
        if let Some(f) = old_font {
            Gdi::SelectObject(dc, f);
        }
        let _ = Gdi::BitBlt(hdc, 0, 0, w, hh, Some(dc), 0, 0, Gdi::SRCCOPY);
        Gdi::SelectObject(dc, old);
        let _ = Gdi::DeleteObject(bitmap.into());
        let _ = Gdi::DeleteDC(dc);
        let _ = Gdi::EndPaint(h, &ps);
    }
}

#[cfg(test)]
mod tests {
    /// Drawn in memory: a box's edge, bold words wider than plain ones, the colours where they
    /// were put.
    #[test]
    fn drawn_on_a_picture_in_memory() {
        let mut sizes = ((0, 0), (0, 0));
        let px = super::picture(None, 60, 40, "#ffffff", |e| {
            e.draw_rect(10, 10, 20, 10, "#ff0000");
            e.fill_rect(40, 30, 5, 5, "#0000ff");
            sizes = (e.text_size("Customer"), e.text_size_bold("Customer"));
        });
        let at = |x: usize, y: usize| px[(y * 60 + x) * 4..(y * 60 + x) * 4 + 3].to_vec();
        assert_eq!(at(10, 10), [255, 0, 0], "the edge");
        assert_eq!(at(29, 19), [255, 0, 0], "its far corner");
        assert_eq!(at(15, 15), [255, 255, 255], "inside it left as it was");
        assert_eq!(at(42, 32), [0, 0, 255]);
        let ((w, h), (bw, bh)) = sizes;
        assert!(w > 20 && h > 8 && bw > w && bh == h, "{sizes:?}");
        assert_eq!(super::picture(None, 0, 0, "#fff", |_| {}).len(), 4, "never smaller than a pixel");
    }

    #[test]
    fn a_picture_fits_whole_and_centred_never_grown() {
        assert_eq!(super::fit(1000, 600, 1920, 1080), (0, 18, 1000, 563));
        assert_eq!(super::fit(1000, 600, 800, 600), (100, 0, 800, 600), "the height fits as it is");
        assert_eq!(super::fit(2000, 2000, 800, 600), (600, 700, 800, 600), "never grown");
        assert_eq!(super::fit(0, 600, 800, 600), (0, 0, 0, 0));
    }
}
