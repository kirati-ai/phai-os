//! Phai OS's own Rust in the browser (WebAssembly), for phai-os's website: the page hands text in and
//! takes text or pixels out through the module's memory, with no glue library.
//!
//! The page: `ptr = alloc(n)`, writes n bytes of UTF-8 there, calls a function with (ptr, n), which
//! frees nothing and returns the length of its answer; `out_ptr()` says where the answer is (valid
//! until the next call). Every input is cut to a limit first: a page's script may send anything.
#![forbid(unsafe_op_in_unsafe_fn)]

use phai_crypto::{ed25519, hex, otp, Sha256};
use phai_font::shape::{self, Cache, Words};
use phai_font::Font;
use std::cell::RefCell;
use std::sync::OnceLock;

/// The most text a call takes (bytes); more is cut at a whole letter.
const MOST: usize = 4096;
/// The most a picture of text may be, in pixels each way.
const MOST_PX: usize = 4096;

thread_local! {
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

/// The most the page may ask room for.
const MOST_ALLOC: usize = 1 << 20;

/// Room for exactly `n` bytes the page writes its input into (null past [`MOST_ALLOC`]); freed by [`free`].
#[no_mangle]
pub extern "C" fn alloc(n: usize) -> *mut u8 {
    if n > MOST_ALLOC {
        return std::ptr::null_mut();
    }
    let mut v = Vec::<u8>::with_capacity(n.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Gives back what [`alloc`] gave.
///
/// # Safety
/// `p` and `n` are what one call of `alloc(n)` returned and was given, freed once.
#[no_mangle]
pub unsafe extern "C" fn free(p: *mut u8, n: usize) {
    if !p.is_null() && n <= MOST_ALLOC {
        // SAFETY: the page gives back exactly what alloc made, with the same capacity
        drop(unsafe { Vec::from_raw_parts(p, 0, n.max(1)) });
    }
}

/// Where the last answer is.
#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

fn answer(bytes: Vec<u8>) -> usize {
    let n = bytes.len();
    OUT.with(|o| *o.borrow_mut() = bytes);
    n
}

/// The page's input as text: at most [`MOST`] bytes, cut at a whole letter, broken UTF-8 replaced.
///
/// # Safety
/// `p` points at `n` bytes the page wrote.
unsafe fn input(p: *const u8, n: usize) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: the page wrote n bytes at p (into room alloc gave)
    let b = unsafe { std::slice::from_raw_parts(p, n.min(MOST * 4)) };
    let s = String::from_utf8_lossy(b);
    let mut end = s.len().min(MOST);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn fonts() -> &'static (Font, Font) {
    static F: OnceLock<(Font, Font)> = OnceLock::new();
    F.get_or_init(|| {
        let thai = Font::parse(include_bytes!("D:/Project.Rust/phai-os/assets/fonts/NotoSansThai-Regular.ttf").to_vec()).expect("Noto Sans Thai");
        let latin = Font::parse(include_bytes!("D:/Project.Rust/phai-os/assets/fonts/IBMPlexSansThai-Latin-Regular.ttf").to_vec()).expect("IBM Plex");
        (thai, latin)
    })
}

thread_local! {
    static SIZE: RefCell<(u32, u32)> = const { RefCell::new((0, 0)) };
}

/// The width of the last picture [`draw`] made.
#[no_mangle]
pub extern "C" fn draw_w() -> u32 {
    SIZE.with(|s| s.borrow().0)
}

/// The height of the last picture [`draw`] made.
#[no_mangle]
pub extern "C" fn draw_h() -> u32 {
    SIZE.with(|s| s.borrow().1)
}

/// Text drawn by phai-font at `px` pixels per em, as Phai Desktop draws it: shaped (Thai marks above
/// and below their letters), each glyph rasterized at the screen's own pixels. The answer is one
/// byte of coverage per pixel, `draw_w()` by `draw_h()`.
///
/// # Safety
/// As [`input`].
#[no_mangle]
pub unsafe extern "C" fn draw(p: *const u8, n: usize, px: f32) -> usize {
    let text: String = unsafe { input(p, n) }.chars().filter(|c| !c.is_control()).take(400).collect();
    let px = if px.is_finite() { px.clamp(6.0, 200.0) } else { 16.0 };
    let (thai, latin) = fonts();
    let list = [thai, latin];
    let m = thai.line_metrics();
    let pad = (px / 4.0).ceil() as usize;
    let (_, w) = shape::layout(&list, &text, px);
    let width = ((w.ceil() as usize) + pad * 2).clamp(1, MOST_PX);
    let height = (((m.ascent + m.descent) * px).ceil() as usize + pad * 2).clamp(1, MOST_PX);
    let base = (m.ascent * px).ceil() as i32 + pad as i32;
    let mut cov = vec![0u8; width * height];
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 4000 {
            *c = Cache::default();
        }
        shape::draw(&list, &mut c, &text, px, pad as i32, base, |x, y, v| {
            if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                let i = y as usize * width + x as usize;
                cov[i] = cov[i].saturating_add(v);
            }
        });
    });
    SIZE.with(|s| *s.borrow_mut() = (width as u32, height as u32));
    answer(cov)
}

/// Thai broken into words by phai-font's dictionary, as Phai Desktop breaks lines: the words with
/// U+001F between them.
///
/// # Safety
/// As [`input`].
#[no_mangle]
pub unsafe extern "C" fn words(p: *const u8, n: usize) -> usize {
    static W: OnceLock<Words> = OnceLock::new();
    let text = unsafe { input(p, n) };
    let breaks = W.get_or_init(Words::default).breaks(&text);
    let mut out = String::with_capacity(text.len() + breaks.len());
    let mut at = 0;
    for b in breaks.into_iter().filter(|&b| b > 0 && b < text.len() && text.is_char_boundary(b)) {
        if b > at {
            out.push_str(&text[at..b]);
            out.push('\u{1F}');
            at = b;
        }
    }
    out.push_str(&text[at..]);
    answer(out.into_bytes())
}

/// A QR code of the text (phai-qr, ISO/IEC 18004), as SVG; nothing when the text is too long.
///
/// # Safety
/// As [`input`].
#[no_mangle]
pub unsafe extern "C" fn qr(p: *const u8, n: usize) -> usize {
    let text = unsafe { input(p, n) };
    match phai_qr::encode(text.as_bytes(), phai_qr::Level::M) {
        Ok(code) => answer(code.to_svg(4).into_bytes()),
        Err(_) => answer(Vec::new()),
    }
}

/// The QR code's version (its size, 1-40) of the last [`qr`], 0 when none.
#[no_mangle]
pub extern "C" fn qr_version(p: *const u8, n: usize) -> u32 {
    // SAFETY: as input
    let text = unsafe { input(p, n) };
    phai_qr::encode(text.as_bytes(), phai_qr::Level::M).map(|c| c.version as u32).unwrap_or(0)
}

/// SHA-256 of the text (FIPS 180-4), in hex.
///
/// # Safety
/// As [`input`].
#[no_mangle]
pub unsafe extern "C" fn sha256(p: *const u8, n: usize) -> usize {
    let text = unsafe { input(p, n) };
    answer(hex(&Sha256::digest(text.as_bytes())).into_bytes())
}

/// The demonstration's signing key: a seed every visitor shares (SHA-256 of a known phrase), so it
/// signs nothing that matters. Never a key of Phai's.
fn demo_seed() -> [u8; 32] {
    Sha256::digest("phai-os.monrak.net demonstration key: signs nothing real".as_bytes())
}

/// The text signed by Ed25519 (RFC 8032) with the demonstration key: "PUBLIC_HEX SIGNATURE_HEX".
///
/// # Safety
/// As [`input`].
#[no_mangle]
pub unsafe extern "C" fn sign(p: *const u8, n: usize) -> usize {
    let text = unsafe { input(p, n) };
    let seed = demo_seed();
    let out = format!("{} {}", hex(&ed25519::public_key(&seed)), hex(&ed25519::sign(&seed, text.as_bytes())));
    answer(out.into_bytes())
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 || s.len() > 256 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// Checks a signature: input "SIGNATURE_HEX\nTEXT", against the demonstration key's public half.
/// 1 when it is that text's signature, 0 when not (a letter changed, a broken signature).
///
/// # Safety
/// As [`input`].
#[no_mangle]
pub unsafe extern "C" fn verify(p: *const u8, n: usize) -> u32 {
    let all = unsafe { input(p, n) };
    let Some((sig, text)) = all.split_once('\n') else { return 0 };
    let Some(sig) = unhex(sig).and_then(|v| <[u8; 64]>::try_from(v).ok()) else { return 0 };
    let public = ed25519::public_key(&demo_seed());
    ed25519::verify(&public, text.as_bytes(), &sig) as u32
}

/// A six-digit code (TOTP, RFC 6238) for a Base32 secret at a Unix time, as Phai Server's admin
/// pages ask for one; nothing when the secret is not Base32.
///
/// # Safety
/// As [`input`].
#[no_mangle]
pub unsafe extern "C" fn totp(p: *const u8, n: usize, unix: f64) -> usize {
    let secret = unsafe { input(p, n) };
    let unix = if unix.is_finite() && unix > 0.0 { unix as u64 } else { 0 };
    match otp::from_base32(&secret).filter(|s| !s.is_empty() && s.len() <= 64) {
        Some(s) => answer(otp::totp(&s, unix).into_bytes()),
        None => answer(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(f: unsafe extern "C" fn(*const u8, usize) -> usize, s: &str) -> String {
        let n = unsafe { f(s.as_ptr(), s.len()) };
        OUT.with(|o| String::from_utf8_lossy(&o.borrow()[..n]).into_owned())
    }

    #[test]
    fn each_demonstration_answers() {
        assert_eq!(call(sha256, "abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let w = call(words, "ภาษาไทยง่ายนิดเดียว");
        assert!(w.contains('\u{1F}'), "{w}");
        assert_eq!(w.replace('\u{1F}', ""), "ภาษาไทยง่ายนิดเดียว");
        assert!(call(qr, "https://phai-os.monrak.net/").starts_with("<svg"));
        let signed = call(sign, "ไผ่");
        let sig = signed.split(' ').nth(1).unwrap().to_string();
        let good = format!("{sig}\nไผ่");
        let bad = format!("{sig}\nไผ");
        assert_eq!(unsafe { verify(good.as_ptr(), good.len()) }, 1);
        assert_eq!(unsafe { verify(bad.as_ptr(), bad.len()) }, 0);
        // RFC 6238's SHA-1 vector: the secret "12345678901234567890" at 59 s gives 287082
        let s = otp::base32(b"12345678901234567890");
        let n = unsafe { totp(s.as_ptr(), s.len(), 59.0) };
        assert_eq!(OUT.with(|o| String::from_utf8_lossy(&o.borrow()[..n]).into_owned()), "287082");
        let n = unsafe { draw("ไผ่".as_ptr(), "ไผ่".len(), 32.0) };
        assert_eq!(n as u32, draw_w() * draw_h());
        assert!(OUT.with(|o| o.borrow().iter().any(|&v| v > 200)), "ink drawn");
        // what a script may send: nothing, broken UTF-8, far too much
        assert_eq!(call(qr, &"x".repeat(5000)), "");
        assert_eq!(unsafe { sha256(std::ptr::null(), 0) }, 64);
        let broken = [0xffu8, 0xfe, b'a'];
        assert_eq!(unsafe { sha256(broken.as_ptr(), 3) }, 64);
    }
}
