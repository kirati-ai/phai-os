//! ICO and CUR files (Windows' icon and cursor files: ICONDIR, one ICONDIRENTRY a picture, each
//! picture a PNG or a DIB with its AND mask). The picture read is the best one: the largest, then
//! the most colours; one that cannot be read gives way to the next best.

use crate::{Error, Image};

/// Whether `bytes` start as an ICO (type 1) or CUR (type 2) file.
pub fn is_ico(bytes: &[u8]) -> bool {
    bytes.len() >= 6 && bytes[0] == 0 && bytes[1] == 0 && (bytes[2] == 1 || bytes[2] == 2) && bytes[3] == 0 && (bytes[4] != 0 || bytes[5] != 0)
}

/// The best picture of an ICO or CUR file.
pub fn decode_with(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    if !is_ico(bytes) {
        return Err(Error::Bad("not an ICO"));
    }
    let n = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let mut entries = Vec::new();
    for i in 0..n {
        let Some(e) = bytes.get(6 + 16 * i..22 + 16 * i) else { break };
        let side = |b: u8| if b == 0 { 256 } else { b as usize };
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let at = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let bits = u16::from_le_bytes([e[6], e[7]]);
        if let Some(data) = bytes.get(at..at.saturating_add(size)).or_else(|| bytes.get(at..)) {
            entries.push((side(e[0]) * side(e[1]), bits, data));
        }
    }
    // the largest, then the most bits; the order of the file breaks ties
    entries.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
    let mut last = Error::Bad("ICO with no picture");
    for (_, _, data) in entries {
        let got = if crate::png::is_png(data) {
            crate::png::decode_with(data, &crate::Limits { pixels: most_pixels, ..Default::default() })
        } else {
            crate::bmp::decode_icon_dib(data, most_pixels)
        };
        match got {
            Ok(img) => return Ok(img),
            Err(e) => last = e,
        }
    }
    Err(last)
}
