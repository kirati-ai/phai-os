//! What a picture says about itself beyond its pixels, as a browser needs it: the EXIF
//! orientation (a camera held sideways; CIPA DC-008 "Exif", tag 0x0112 in TIFF 6.0's first IFD)
//! and the ICC profile (ICC.1) of its colours, from JPEG (APP1 "Exif", APP2 "ICC_PROFILE"), PNG
//! (eXIf, iCCP), WebP (EXIF, ICCP), TIFF (tag 34675) and JPEG XR (tag 0x8773). The profile is handed out as bytes; turning colours by
//! it is the caller's (a colour engine of its own, later).

use crate::Image;

/// What was found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    /// The EXIF orientation, 1 to 8 (1 when there is none, or it is not one of the eight).
    pub orientation: u8,
    /// The ICC profile, whole.
    pub icc: Option<Vec<u8>>,
}

/// The orientation in a TIFF block (EXIF's body): 1 when it has none or cannot be read.
pub fn exif_orientation(tiff: &[u8]) -> u8 {
    // some writers keep the "Exif\0\0" before the TIFF header (WebP's EXIF chunk may have it)
    let t = tiff.strip_prefix(b"Exif\0\0").unwrap_or(tiff);
    let le = match t.get(0..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return 1,
    };
    let u16_at = |at: usize| t.get(at..at + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let u32_at = |at: usize| t.get(at..at + 4).map(|b| if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) });
    let Some(ifd) = u32_at(4).map(|v| v as usize) else { return 1 };
    let Some(n) = u16_at(ifd) else { return 1 };
    for i in 0..n as usize {
        let e = ifd + 2 + i * 12;
        if u16_at(e) == Some(0x0112) {
            // type SHORT, one value, kept in the entry itself
            if u16_at(e + 2) == Some(3) && u32_at(e + 4) == Some(1) {
                return u16_at(e + 8).filter(|v| (1..=8).contains(v)).map_or(1, |v| v as u8);
            }
            return 1;
        }
    }
    1
}

/// The EXIF block and the ICC profile of a JPEG: APP1 "Exif\0\0" and APP2 "ICC_PROFILE\0"
/// chunks (ICC.1 B.4: numbered, joined in their order).
fn jpeg(b: &[u8]) -> (Option<&[u8]>, Option<Vec<u8>>) {
    let mut exif = None;
    let mut parts: Vec<(u8, &[u8])> = Vec::new();
    let mut at = 2;
    while at + 4 <= b.len() && b[at] == 0xFF {
        let m = b[at + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) || m == 0xFF {
            at += if m == 0xFF { 1 } else { 2 };
            continue;
        }
        // the metadata comes before the picture's data
        if m == 0xDA || m == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([b[at + 2], b[at + 3]]) as usize;
        if len < 2 {
            break;
        }
        let Some(seg) = b.get(at + 4..at + 2 + len) else { break };
        if m == 0xE1 && seg.starts_with(b"Exif\0\0") && exif.is_none() {
            exif = Some(&seg[6..]);
        }
        if m == 0xE2 && seg.starts_with(b"ICC_PROFILE\0") && seg.len() >= 14 {
            parts.push((seg[12], &seg[14..]));
        }
        at += 2 + len;
    }
    parts.sort_by_key(|p| p.0);
    let icc = (!parts.is_empty()).then(|| parts.iter().flat_map(|p| p.1.iter().copied()).collect());
    (exif, icc)
}

/// The orientation and ICC profile of a picture of any kind read here (GIF has neither).
pub fn info(bytes: &[u8]) -> Info {
    // a DNG: IFD 0's orientation (its raw and previews are in other IFDs); its colours are its
    // own (DNG chapter 6), never an ICC profile's
    if crate::dng::is_dng(bytes) {
        return Info { orientation: crate::dng::orientation(bytes), icc: None };
    }
    let (exif, icc): (Option<&[u8]>, Option<Vec<u8>>) = if crate::png::is_png(bytes) {
        match crate::png::Png::new(bytes, &crate::Limits::default()) {
            Ok(p) => (p.exif, p.icc),
            Err(_) => (None, None),
        }
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg(bytes)
    } else if crate::webp::is_webp(bytes) {
        let (icc, exif) = crate::webp::metadata(bytes);
        (exif, icc.map(|i| i.to_vec()))
    } else if crate::tiff::is_tiff(bytes) {
        (None, crate::tiff::icc(bytes))
    } else if crate::jxr::is_jxr(bytes) {
        (None, crate::jxr::icc(bytes))
    } else if crate::avif::is_avif(bytes) {
        // its turns and mirrors are irot and imir, done as it is read (HEIF: EXIF's orientation
        // is not used again)
        (None, crate::avif::icc(bytes))
    } else {
        (None, None)
    };
    Info { orientation: exif.map_or(1, exif_orientation), icc }
}

/// `img` turned as its EXIF orientation says, so it shows upright (CSS's
/// `image-orientation: from-image`, which browsers do by default).
pub fn oriented(img: &Image, orientation: u8) -> Image {
    let (w, h) = (img.width, img.height);
    // where pixel (x, y) of the result comes from, and the result's size
    let swap = (5..=8).contains(&orientation);
    let (ow, oh) = if swap { (h, w) } else { (w, h) };
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..oh {
        for x in 0..ow {
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            let (d, s) = ((y * ow + x) * 4, (sy * w + sx) * 4);
            rgba[d..d + 4].copy_from_slice(&img.rgba[s..s + 4]);
        }
    }
    Image { width: ow, height: oh, rgba }
}
