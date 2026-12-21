//! An .ico file from pictures (Windows' icon file: the program's icon in Explorer, on the
//! taskbar and in the window's corner). Each picture is kept as a PNG inside the file, as
//! Windows Vista and later read them at every size; 256 is written as 0 in its one-byte width,
//! as the format says. What AI drew for a program by hand, Studio now makes from its SVG
//! (`phai-studio --ico ICON.svg OUT.ico`; the owner, 2026-12-02: "อะไรที่ ai ทำได้ phai studio ทำได้").

use crate::draw::Image;

/// The sizes a program's icon is drawn at: the window's corner and lists (16-24), the taskbar
/// and desktop at each scale (32-64), Explorer's large views (128, 256).
pub const SIZES: [usize; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// An .ico of `pictures` (each square, 1 to 256), in the order given.
pub fn encode(pictures: &[Image]) -> Vec<u8> {
    let pngs: Vec<Vec<u8>> = pictures.iter().map(phai_image::png::encode).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(pictures.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * pictures.len();
    for (img, png) in pictures.iter().zip(&pngs) {
        let side = |v: usize| if v >= 256 { 0 } else { v as u8 };
        out.extend_from_slice(&[side(img.width), side(img.height), 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&(at as u32).to_le_bytes());
        at += png.len();
    }
    for png in &pngs {
        out.extend_from_slice(png);
    }
    out
}

/// An icon file read (`Kind::Logo`: colours, gradients) and drawn at every one of [`SIZES`], as
/// an .ico; or what is wrong with it, line by line.
pub fn from_svg(text: &str) -> Result<Vec<u8>, String> {
    let icon = crate::read(text, crate::Kind::Logo).map_err(|p| p.iter().map(|p| format!("line {}: {}", p.line, p.message)).collect::<Vec<_>>().join("\n"))?;
    let pics: Vec<Image> = SIZES.iter().map(|&s| crate::draw::draw(&icon, s, s, (0, 0, 0))).collect();
    Ok(encode(&pics))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The header, a line for each picture (256 written as 0), each PNG where its line says.
    #[test]
    fn an_ico_of_pngs_as_the_format_says() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect x="4" y="4" width="56" height="56" rx="12" fill="#34d399"/></svg>"##;
        let ico = from_svg(svg).unwrap();
        let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes([ico[i], ico[i + 1], ico[i + 2], ico[i + 3]]) as usize;
        assert_eq!((u16_at(0), u16_at(2), u16_at(4) as usize), (0, 1, SIZES.len()));
        for (k, &s) in SIZES.iter().enumerate() {
            let e = 6 + 16 * k;
            assert_eq!(ico[e] as usize, if s == 256 { 0 } else { s });
            assert_eq!(u16_at(e + 6), 32);
            let (len, at) = (u32_at(e + 8), u32_at(e + 12));
            assert_eq!(&ico[at..at + 8], b"\x89PNG\r\n\x1a\n", "picture {s}: a PNG");
            assert!(at + len <= ico.len());
            // the PNG's own size: its IHDR width
            assert_eq!(u32::from_be_bytes([ico[at + 16], ico[at + 17], ico[at + 18], ico[at + 19]]) as usize, s);
        }
        assert!(from_svg("<svg><script/></svg>").is_err(), "not an icon: said, not drawn");
    }
}
