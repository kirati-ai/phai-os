//! wine-font.exe: asks Windows' GDI (Wine's, on Phai Desktop) which font the menus use and
//! whether it has Thai: the menu font from SystemParametersInfoW(SPI_GETNONCLIENTMETRICS), the
//! face and charset GDI gives for it, and GetGlyphIndicesW of Thai words (0xFFFF: no glyph).
//! Win32 reference only (winuser.h, wingdi.h). Build on Windows:
//!   rustc -O desktop/tools/wine-font/wine-font.rs -o desktop/out/wine-font.exe
//! Run on Phai Desktop: LANG=th_TH.UTF-8 wine wine-font.exe

#![allow(non_snake_case)]
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct LogFontW {
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u8,
    underline: u8,
    strike: u8,
    charset: u8,
    out_precision: u8,
    clip_precision: u8,
    quality: u8,
    pitch_and_family: u8,
    face: [u16; 32],
}

#[repr(C)]
struct NonClientMetricsW {
    size: u32,
    border: i32,
    scroll_width: i32,
    scroll_height: i32,
    caption_width: i32,
    caption_height: i32,
    caption_font: LogFontW,
    sm_caption_width: i32,
    sm_caption_height: i32,
    sm_caption_font: LogFontW,
    menu_width: i32,
    menu_height: i32,
    menu_font: LogFontW,
    status_font: LogFontW,
    message_font: LogFontW,
    padded_border: i32,
}

#[repr(C)]
#[derive(Default)]
struct FontSignature {
    usb: [u32; 4],
    csb: [u32; 2],
}

#[link(name = "user32")]
extern "system" {
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, ini: u32) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: *mut c_void) -> *mut c_void;
    fn CreateFontIndirectW(lf: *const LogFontW) -> *mut c_void;
    fn SelectObject(dc: *mut c_void, obj: *mut c_void) -> *mut c_void;
    fn GetTextFaceW(dc: *mut c_void, n: i32, face: *mut u16) -> i32;
    fn GetTextCharsetInfo(dc: *mut c_void, sig: *mut FontSignature, flags: u32) -> i32;
    fn GetGlyphIndicesW(dc: *mut c_void, s: *const u16, n: i32, out: *mut u16, flags: u32) -> u32;
    fn DeleteObject(obj: *mut c_void) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetACP() -> u32;
}

fn face(lf: &LogFontW) -> String {
    let n = lf.face.iter().position(|&c| c == 0).unwrap_or(32);
    String::from_utf16_lossy(&lf.face[..n])
}

fn try_font(dc: *mut c_void, what: &str, lf: &LogFontW) {
    let words: Vec<u16> = "ไฟล์ แก้ไข Edit".encode_utf16().collect();
    unsafe {
        let f = CreateFontIndirectW(lf);
        let old = SelectObject(dc, f);
        let mut got = [0u16; 64];
        let n = GetTextFaceW(dc, 64, got.as_mut_ptr());
        let mut sig = FontSignature::default();
        let cs = GetTextCharsetInfo(dc, &mut sig, 0);
        let mut idx = vec![0u16; words.len()];
        GetGlyphIndicesW(dc, words.as_ptr(), words.len() as i32, idx.as_mut_ptr(), 1); // GGI_MARK_NONEXISTING_GLYPHS
        let missing = idx.iter().filter(|&&g| g == 0xFFFF).count();
        println!(
            "{what}: asked \"{}\" charset {} height {} -> GDI gave \"{}\" charset {cs}, code pages {:08x} (874 Thai: {}), glyphs {:?}, missing {missing} of {}",
            face(lf),
            lf.charset,
            lf.height,
            String::from_utf16_lossy(&got[..(n.max(1) - 1) as usize]),
            sig.csb[0],
            sig.csb[0] & (1 << 16) != 0,
            idx,
            idx.len()
        );
        SelectObject(dc, old);
        DeleteObject(f);
    }
}

fn main() {
    unsafe {
        println!("GetACP {}", GetACP());
        let mut m: NonClientMetricsW = std::mem::zeroed();
        m.size = std::mem::size_of::<NonClientMetricsW>() as u32;
        let ok = SystemParametersInfoW(0x29, m.size, &mut m as *mut _ as *mut c_void, 0); // SPI_GETNONCLIENTMETRICS
        println!("SPI_GETNONCLIENTMETRICS: {ok}");
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        try_font(dc, "menu", &m.menu_font);
        try_font(dc, "caption", &m.caption_font);
        try_font(dc, "message", &m.message_font);
        let mut lf = m.menu_font;
        for (name, cs) in [("Tahoma", 222u8), ("Tahoma", 1), ("MS Shell Dlg", 1), ("IBM Plex Sans Thai", 1), ("Noto Sans Thai", 222)] {
            lf.face = [0; 32];
            for (i, c) in name.encode_utf16().enumerate() {
                lf.face[i] = c;
            }
            lf.charset = cs;
            try_font(dc, "asked", &lf);
        }
    }
}
