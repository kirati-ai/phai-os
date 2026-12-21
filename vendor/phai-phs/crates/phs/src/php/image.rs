//! A picture's size and kind from its first bytes (`getimagesize`, `getimagesizefromstring`,
//! `image_type_to_mime_type`), and a file's kind from its bytes (`finfo`, `finfo_*`,
//! `mime_content_type`), as PHP gives them.
//!
//! Each kind read from its own specification: PNG's IHDR (ISO/IEC 15948 11.2.2), JPEG's
//! start-of-frame segment (ITU-T T.81 B.2.2), GIF's logical screen descriptor (GIF89a 18), WebP's
//! RIFF chunks (RFC 9649: `VP8 `, `VP8L`, `VP8X`), BMP's BITMAPINFOHEADER. A file's kind: the
//! signatures of the kinds above, PDF, ZIP, GZIP, and text (UTF-8 without control bytes), else
//! `application/octet-stream`, as libmagic answers for those.

use super::rt::{self, ClassInfo, Ctx, MethodInfo, R};
use super::{Array, Key, Value};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(Value::Null)
}

/// PHP's IMAGETYPE_* numbers.
pub const IMAGETYPE_GIF: i64 = 1;
pub const IMAGETYPE_JPEG: i64 = 2;
pub const IMAGETYPE_PNG: i64 = 3;
pub const IMAGETYPE_BMP: i64 = 6;
pub const IMAGETYPE_WEBP: i64 = 18;

/// A picture as read: width, height, kind, bits, channels (JPEG and GIF say them).
#[derive(Debug, PartialEq)]
pub struct Size {
    pub w: u32,
    pub h: u32,
    pub kind: i64,
    pub bits: Option<u32>,
    pub channels: Option<u32>,
}

fn be16(b: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32)
}

fn le16(b: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32)
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn le24(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(i)?, *b.get(i + 1)?, *b.get(i + 2)?, 0]))
}

/// The picture's size and kind, or None (not a picture of these kinds, or cut short).
pub fn size(b: &[u8]) -> Option<Size> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        // the first chunk is IHDR: width, height, bit depth
        if b.get(12..16)? != b"IHDR" {
            return None;
        }
        return Some(Size { w: be32(b, 16)?, h: be32(b, 20)?, kind: IMAGETYPE_PNG, bits: Some(*b.get(24)? as u32), channels: None });
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        let flags = *b.get(10)?;
        return Some(Size { w: le16(b, 6)?, h: le16(b, 8)?, kind: IMAGETYPE_GIF, bits: Some((flags & 7) as u32 + 1), channels: Some(3) });
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        return jpeg(b);
    }
    if b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP" {
        let (w, h) = match b.get(12..16)? {
            // lossy: a key frame's start code, then 14-bit width and height
            b"VP8 " => {
                if b.get(23..26)? != [0x9D, 0x01, 0x2A] {
                    return None;
                }
                (le16(b, 26)? & 0x3FFF, le16(b, 28)? & 0x3FFF)
            }
            // lossless: the signature 0x2F, then 14 bits each of width - 1 and height - 1
            b"VP8L" => {
                if *b.get(20)? != 0x2F {
                    return None;
                }
                let v = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
                ((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1)
            }
            // extended: the canvas, 24 bits each of width - 1 and height - 1
            b"VP8X" => (le24(b, 24)? + 1, le24(b, 27)? + 1),
            _ => return None,
        };
        return Some(Size { w, h, kind: IMAGETYPE_WEBP, bits: Some(8), channels: None });
    }
    if b.starts_with(b"BM") && b.len() >= 30 {
        let w = i32::from_le_bytes(b.get(18..22)?.try_into().ok()?);
        let h = i32::from_le_bytes(b.get(22..26)?.try_into().ok()?);
        return Some(Size { w: w.unsigned_abs(), h: h.unsigned_abs(), kind: IMAGETYPE_BMP, bits: Some(le16(b, 28)?), channels: None });
    }
    None
}

/// JPEG: segment after segment to the first start of frame (SOF0 to SOF15 but DHT, JPG, DAC).
fn jpeg(b: &[u8]) -> Option<Size> {
    let mut i = 2;
    loop {
        // a marker: 0xFF (fill bytes 0xFF may come before it), then its code
        while *b.get(i)? != 0xFF {
            i += 1;
        }
        while *b.get(i)? == 0xFF {
            i += 1;
        }
        let code = *b.get(i)?;
        i += 1;
        match code {
            // no length: start of image, restarts, TEM
            0xD8 | 0xD0..=0xD7 | 0x01 => continue,
            // end of image or start of scan before a frame: no size
            0xD9 | 0xDA => return None,
            0xC0..=0xCF if !matches!(code, 0xC4 | 0xC8 | 0xCC) => {
                return Some(Size { w: be16(b, i + 5)?, h: be16(b, i + 3)?, kind: IMAGETYPE_JPEG, bits: Some(*b.get(i + 2)? as u32), channels: Some(*b.get(i + 7)? as u32) });
            }
            _ => {
                let len = be16(b, i)? as usize;
                if len < 2 {
                    return None;
                }
                i += len;
            }
        }
    }
}

/// `image_type_to_mime_type($type)`.
pub fn mime_of(kind: i64) -> &'static str {
    match kind {
        IMAGETYPE_GIF => "image/gif",
        IMAGETYPE_JPEG => "image/jpeg",
        IMAGETYPE_PNG => "image/png",
        IMAGETYPE_BMP => "image/bmp",
        IMAGETYPE_WEBP => "image/webp",
        _ => "application/octet-stream",
    }
}

/// PHP's array: [width, height, type, 'width="w" height="h"', bits, channels, mime].
fn size_array(s: &Size) -> Value {
    let mut a = Array::new();
    a.push(Value::Int(s.w as i64));
    a.push(Value::Int(s.h as i64));
    a.push(Value::Int(s.kind));
    a.push(Value::from(format!("width=\"{}\" height=\"{}\"", s.w, s.h)));
    if let Some(b) = s.bits {
        a.set(Key::from("bits"), Value::Int(b as i64));
    }
    if let Some(c) = s.channels {
        a.set(Key::from("channels"), Value::Int(c as i64));
    }
    a.set(Key::from("mime"), Value::from(mime_of(s.kind)));
    Value::from(a)
}

/// `getimagesizefromstring($data)`: the array, or false.
pub fn getimagesizefromstring(a: &[Value]) -> Value {
    size(&arg(a, 0).bytes()).map_or(Value::Bool(false), |s| size_array(&s))
}

/// `getimagesize($file)`: the array, or false (no file, not a picture).
pub fn getimagesize(a: &[Value]) -> Value {
    match std::fs::read(super::file::path(&arg(a, 0))) {
        Ok(b) => size(&b).map_or(Value::Bool(false), |s| size_array(&s)),
        Err(_) => Value::Bool(false),
    }
}

/// `image_type_to_mime_type($type)`.
pub fn image_type_to_mime_type(a: &[Value]) -> Value {
    Value::from(mime_of(arg(a, 0).int()))
}

/// The kind of what the bytes are, as libmagic names it.
pub fn mime(b: &[u8]) -> &'static str {
    if b.is_empty() {
        return "application/x-empty";
    }
    if let Some(s) = size(b) {
        return mime_of(s.kind);
    }
    if b.starts_with(b"%PDF-") {
        return "application/pdf";
    }
    if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
        return "application/zip";
    }
    if b.starts_with(&[0x1F, 0x8B]) {
        return "application/gzip";
    }
    let text = std::str::from_utf8(b).is_ok() && !b.iter().any(|&c| c < 0x20 && !matches!(c, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B));
    if text {
        let head = String::from_utf8_lossy(&b[..b.len().min(256)]).trim_start().to_ascii_lowercase();
        if head.starts_with("<!doctype html") || head.starts_with("<html") {
            return "text/html";
        }
        if head.starts_with("<?xml") {
            return "text/xml";
        }
        return "text/plain";
    }
    "application/octet-stream"
}

/// FILEINFO_MIME (16 | 1024): the kind and its charset, as libmagic says it.
fn with_charset(b: &[u8], flags: i64) -> Value {
    let m = mime(b);
    if flags & 1024 == 0 {
        return Value::from(m);
    }
    let cs = if m == "application/x-empty" {
        "binary"
    } else if m.starts_with("text/") {
        if b.is_ascii() { "us-ascii" } else { "utf-8" }
    } else {
        "binary"
    };
    Value::from(format!("{m}; charset={cs}"))
}

/// `mime_content_type($file)`.
pub fn mime_content_type(a: &[Value]) -> Value {
    match std::fs::read(super::file::path(&arg(a, 0))) {
        Ok(b) => Value::from(mime(&b)),
        Err(_) => Value::Bool(false),
    }
}

// ---- finfo: the class and its functions --------------------------------------------------------

fn finfo_flags(o: &Value) -> i64 {
    match rt::prop(o, "\0flags") {
        Value::Null => 16,
        f => f.int(),
    }
}

fn finfo_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let f = if a.is_empty() { 16 } else { arg(a, 0).int() };
    let _ = rt::set_prop(&ctx.this, "\0flags", Value::Int(f));
    Ok(Value::Null)
}

fn finfo_buffer_m(ctx: &Ctx, a: &mut [Value]) -> R {
    let f = if a.len() > 1 && !arg(a, 1).is_null() { arg(a, 1).int() } else { finfo_flags(&ctx.this) };
    Ok(with_charset(&arg(a, 0).bytes(), f))
}

fn finfo_file_m(ctx: &Ctx, a: &mut [Value]) -> R {
    let f = if a.len() > 1 && !arg(a, 1).is_null() { arg(a, 1).int() } else { finfo_flags(&ctx.this) };
    Ok(match std::fs::read(super::file::path(&arg(a, 0))) {
        Ok(b) => with_charset(&b, f),
        Err(_) => Value::Bool(false),
    })
}

/// `finfo_open($flags)`: a finfo object, as PHP 8's.
pub fn finfo_open(a: &[Value]) -> R {
    let mut args = [if a.is_empty() { Value::Int(16) } else { arg(a, 0) }];
    rt::new("finfo", &mut args)
}

/// `finfo_close($finfo)`: true (the object goes when nothing holds it).
pub fn finfo_close(_: &[Value]) -> Value {
    Value::Bool(true)
}

/// `finfo_buffer($finfo, $data, $flags)`.
pub fn finfo_buffer(a: &[Value]) -> R {
    let o = arg(a, 0);
    finfo_buffer_m(&Ctx { this: o, class: "finfo" }, &mut a[1..].to_vec())
}

/// `finfo_file($finfo, $file, $flags)`.
pub fn finfo_file(a: &[Value]) -> R {
    let o = arg(a, 0);
    finfo_file_m(&Ctx { this: o, class: "finfo" }, &mut a[1..].to_vec())
}

macro_rules! m {
    ($lower:literal, $name:literal, $code:expr) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: 0, by_ref: &[], params: &[], attrs: &[] }
    };
}

const FINFO_METHODS: &[MethodInfo] = &[m!("__construct", "__construct", finfo_construct), m!("buffer", "buffer", finfo_buffer_m), m!("file", "file", finfo_file_m)];

fn no_consts(_: &str) -> Option<R> {
    None
}

pub static CLASSES: &[ClassInfo] = &[ClassInfo { name: "finfo", parent: None, interfaces: &[], interface: false, methods: FINFO_METHODS, consts: no_consts, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] }];

#[cfg(test)]
mod tests {
    use super::*;

    /// Each kind's size from bytes made as its specification says; cut short or not a picture: none.
    #[test]
    fn sizes_from_each_kind() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 1, 44, 0, 0, 0, 200, 8, 6, 0, 0, 0]);
        assert_eq!(size(&png), Some(Size { w: 300, h: 200, kind: IMAGETYPE_PNG, bits: Some(8), channels: None }));
        assert_eq!(size(&png[..20]), None, "cut short");
        let gif = b"GIF89a\x40\x01\xc8\x00\xf7\x00\x00";
        assert_eq!(size(gif), Some(Size { w: 320, h: 200, kind: IMAGETYPE_GIF, bits: Some(8), channels: Some(3) }));
        // SOI, an APP0 of 16 bytes, SOF0: precision 8, height 480, width 640, 3 components
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        jpg.extend_from_slice(&[0; 14]);
        jpg.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8, 1, 0xE0, 2, 0x80, 3]);
        assert_eq!(size(&jpg), Some(Size { w: 640, h: 480, kind: IMAGETYPE_JPEG, bits: Some(8), channels: Some(3) }));
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        webp.extend_from_slice(&[0x3F, 0x01, 0x00, 0xC7, 0x00, 0x00]);
        assert_eq!(size(&webp).map(|s| (s.w, s.h, s.kind)), Some((320, 200, IMAGETYPE_WEBP)));
        assert_eq!(size(b"not a picture"), None);
        assert_eq!(mime(b"%PDF-1.7\n"), "application/pdf");
        assert_eq!(mime(b"hello"), "text/plain");
        assert_eq!(mime(&[0, 1, 2, 3]), "application/octet-stream");
        assert_eq!(mime(&png), "image/png");
        assert_eq!(mime(b""), "application/x-empty");
    }
}
