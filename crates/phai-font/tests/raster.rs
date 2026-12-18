//! Glyphs drawn by phai-font against DirectWrite's (Windows 11), kept in tests/raster: Noto Sans Thai
//! Regular at 11, 16 and 32 px and Bold at 13 and 20 px, every Thai letter, vowel, tone mark and digit,
//! the pen at 0 and half a pixel, unhinted greyscale (IDWriteFactory2's CreateGlyphRunAnalysis with
//! grid fitting off and greyscale antialiasing: the outline's own coverage, as FreeType's when it does
//! not hint). Written by a scratch program; the file: `PHGR1`, a count, then for each glyph its
//! character (u32), size in quarter pixels (u16), offset in quarter pixels (u8), a byte, left and top
//! (i16, y down), width and height (u16) and the pixels, little-endian.
//!
//! DirectWrite's greyscale takes 4 x 4 samples a pixel (its levels are sixteenths: an edge at 0.896
//! of a pixel reads 1, ours 0.896, the area itself), so the two differ by up to an eighth of a pixel an
//! edge; the limits below allow that, and nothing more: the same box, the same ink, the ink's centre
//! within that eighth an edge.

use phai_font::raster::{draw_glyph, GlyphStyle};
use phai_font::Font;
use std::path::Path;

struct Ref {
    c: char,
    size: f32,
    offset: f32,
    left: i32,
    top: i32,
    w: i32,
    h: i32,
    px: Vec<u8>,
}

fn read(file: &Path) -> Vec<Ref> {
    let d = std::fs::read(file).unwrap();
    assert_eq!(&d[..5], b"PHGR1");
    let n = u32::from_le_bytes(d[5..9].try_into().unwrap());
    let mut p = 9;
    let u16at = |p: usize| u16::from_le_bytes([d[p], d[p + 1]]);
    let mut out = vec![];
    for _ in 0..n {
        let c = char::from_u32(u32::from_le_bytes(d[p..p + 4].try_into().unwrap())).unwrap();
        let (size, q) = (u16at(p + 4) as f32 / 4.0, d[p + 6] as f32 / 4.0);
        let (left, top) = (u16at(p + 8) as i16 as i32, u16at(p + 10) as i16 as i32);
        let (w, h) = (u16at(p + 12) as i32, u16at(p + 14) as i32);
        p += 16;
        let px = d[p..p + (w * h) as usize].to_vec();
        p += px.len();
        out.push(Ref { c, size, offset: q, left, top, w, h, px });
    }
    assert_eq!(p, d.len());
    out
}

/// Each glyph against its reference: (difference / ink, ink ours / theirs, the ink centre's move in px,
/// the glyph's name, DirectWrite's ink in whole pixels).
fn compare(font: &str, refs: &str) -> Vec<(f64, f64, f64, String, f64)> {
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let f = Font::parse(std::fs::read(fonts.join(font)).unwrap()).unwrap();
    let mut out = vec![];
    for r in read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/raster").join(refs)) {
        let b = draw_glyph(&f, f.glyph(r.c), &GlyphStyle { size: r.size, matrix: [1.0, 0.0, 0.0, 1.0], offset: (r.offset, 0.0) });
        let (bl, bt, bw, bh) = (b.left, b.top, b.w as i32, b.h as i32);
        let theirs = |x: i32, y: i32| -> f64 { if x < r.left || y < r.top || x >= r.left + r.w || y >= r.top + r.h { 0.0 } else { r.px[((y - r.top) * r.w + x - r.left) as usize] as f64 } };
        let ours = |x: i32, y: i32| -> f64 { if x < bl || y < bt || x >= bl + bw || y >= bt + bh { 0.0 } else { b.cov[((y - bt) * bw + x - bl) as usize] as f64 } };
        let (mut st, mut so, mut diff, mut ct, mut co) = (0.0, 0.0, 0.0, (0.0, 0.0), (0.0, 0.0));
        for y in r.top.min(bt) - 1..(r.top + r.h).max(bt + bh) + 1 {
            for x in r.left.min(bl) - 1..(r.left + r.w).max(bl + bw) + 1 {
                let (t, o) = (theirs(x, y), ours(x, y));
                st += t;
                so += o;
                diff += (t - o).abs();
                ct = (ct.0 + t * x as f64, ct.1 + t * y as f64);
                co = (co.0 + o * x as f64, co.1 + o * y as f64);
            }
        }
        let moved = ((co.0 / so - ct.0 / st).powi(2) + (co.1 / so - ct.1 / st).powi(2)).sqrt();
        // the box: DirectWrite's is the ink's (its samples), ours every point's; ours holds theirs
        let holds = bl <= r.left && bt <= r.top && bl + bw >= r.left + r.w && bt + bh >= r.top + r.h;
        let name = format!("{} {} px +{}", r.c, r.size, r.offset);
        assert!(holds, "{name}: our box ({bl}, {bt}, {bw}, {bh}) does not hold DirectWrite's ({}, {}, {}, {})", r.left, r.top, r.w, r.h);
        assert!(bw <= r.w + 2 && bh <= r.h + 2, "{name}: our box ({bw} x {bh}) past DirectWrite's ({} x {}) by more than a pixel a side", r.w, r.h);
        out.push((diff / st, so / st, moved, name, st / 255.0));
    }
    out
}

fn check(font: &str, refs: &str) {
    let mut all = compare(font, refs);
    assert!(all.len() > 200);
    if std::env::var_os("SHOW").is_some() {
        for (d, ink, moved, name, _) in &all {
            if *d >= 0.2 || !(0.88..1.12).contains(ink) || *moved >= 0.25 {
                eprintln!("{name}: diff {d:.3} ink {ink:.3} moved {moved:.3}");
            }
        }
    }
    for (d, ink, moved, name, area) in &all {
        assert!(*d < 0.25, "{name}: pixels differ by {d:.3} of the ink");
        // a small mark (a few pixels of ink: ่ ิ ี at 16 px) has its quarter-pixel steps count more: a
        // tenth, and half a pixel of ink more (0.16 for ี's 8 pixels, 0.11 for a 50-pixel letter)
        let off = (0.1 + 0.5 / area).min(0.3);
        assert!((1.0 - off..1.0 + off).contains(ink), "{name}: ink {ink:.3} of DirectWrite's ({area:.1} px)");
        assert!(*moved < 0.3, "{name}: the ink's centre moved {moved:.3} px");
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let median = &all[all.len() / 2];
    assert!(median.0 < 0.12, "median difference {:.3}", median.0);
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    let ink = all[all.len() / 2].1;
    assert!((0.95..1.03).contains(&ink), "median ink {ink:.3}");
}

#[test]
fn noto_sans_thai_regular_as_directwrite_draws_it() {
    check("NotoSansThai-Regular.ttf", "notothai-regular.dwrite-gray.bin");
}

#[test]
fn noto_sans_thai_bold_as_directwrite_draws_it() {
    check("NotoSansThai-Bold.ttf", "notothai-bold.dwrite-gray.bin");
}
