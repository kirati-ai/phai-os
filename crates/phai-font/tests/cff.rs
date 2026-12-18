//! CFF and CFF2 outlines against skrifa 0.49's (`tests/cff/*.skrifa.txt`: each glyph's outline at
//! font units, unhinted, as a hash). The fonts, from the web-platform-tests (their licences in
//! NOTICE), each try a part: Rochester (`seac`, a FontMatrix of 1/2048), Noto Sans JP's subset (a
//! CID font: FDArray, FDSelect), Exo 2 (hints, flex, subroutines in number), Ahem (hintmasks),
//! FontWithFeatures2 (a moveto after a moveto, a last line back to the start), VarVert-CFF2 (CFF2:
//! blend, vsindex, the variation store).

use phai_font::{raster, Cmd, Font};
use std::path::Path;

fn dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests"))
}

/// The hash the references were written with: contours sorted (`seac` is drawn base first here and
/// accent first by skrifa), each value as round(v x 65536), a contour's end as i64::MIN; FNV-1a 64
/// folded to 32 bits.
fn hash(cmds: &[Cmd]) -> u32 {
    let mut c: Vec<Vec<i64>> = vec![];
    for cmd in cmds {
        let (k, p): (char, Vec<f32>) = match *cmd {
            Cmd::Move(x, y) => ('M', vec![x, y]),
            Cmd::Line(x, y) => ('L', vec![x, y]),
            Cmd::Quad(a, b, x, y) => ('Q', vec![a, b, x, y]),
            Cmd::Cubic(a, b, c, d, x, y) => ('C', vec![a, b, c, d, x, y]),
            Cmd::Close => ('Z', vec![]),
        };
        if k == 'M' || c.is_empty() {
            c.push(vec![]);
        }
        let cur = c.last_mut().unwrap();
        cur.push(k as i64);
        cur.extend(p.iter().map(|x| (*x as f64 * 65536.0).round() as i64));
    }
    c.sort();
    let mut h: u64 = 0xcbf29ce484222325;
    for x in c.iter().flat_map(|c| c.iter().copied().chain([i64::MIN])) {
        for b in x.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    (h ^ (h >> 32)) as u32
}

fn compare(font: &Font, refs: &str) -> (usize, Vec<u16>) {
    let text = std::fs::read_to_string(dir().join("cff").join(refs)).unwrap();
    let mut wrong = vec![];
    let mut n = 0;
    for line in text.lines() {
        let (g, h) = line.split_once(' ').unwrap();
        let (g, h): (u16, u32) = (g.parse().unwrap(), u32::from_str_radix(h, 16).unwrap());
        n += 1;
        if hash(&font.outline(g)) != h {
            wrong.push(g);
        }
    }
    (n, wrong)
}

#[test]
fn cff_outlines_are_skrifas() {
    for name in ["Rochester", "NotoSansJP-cjk-kerning-test-subset", "Exo2-SemiBoldCondensed", "ahem-ex-250", "FontWithFeatures2"] {
        let font = Font::parse(std::fs::read(dir().join("cff").join(format!("{name}.otf"))).unwrap()).unwrap();
        assert!(font.has_outlines(), "{name}");
        let (n, wrong) = compare(&font, &format!("{name}.skrifa.txt"));
        assert_eq!(n, font.num_glyphs as usize, "{name}: a reference for every glyph");
        assert!(wrong.is_empty(), "{name}: {} of {n} differ: {:?}", wrong.len(), &wrong[..wrong.len().min(10)]);
    }
}

#[test]
fn cff2_outlines_are_skrifas_at_the_masters_and_blended_between() {
    let path = dir().join("var-vertical/VarVert-CFF2.otf");
    let mut font = Font::parse(std::fs::read(&path).unwrap()).unwrap();
    let (_, wrong) = compare(&font, "VarVert-CFF2-default.skrifa.txt");
    assert!(wrong.is_empty(), "default: {wrong:?}");
    font.set_variations(&[(*b"wght", 700.0)]);
    let (_, wrong) = compare(&font, "VarVert-CFF2-wght700.skrifa.txt");
    assert!(wrong.is_empty(), "wght 700: {wrong:?}");
    // between the masters: glyph 0's right edge is 450 at 400 and 510 at 700; at 433 the blend in
    // 16.16 gives 450 + 60 x 0.10998 (the coordinate in F2Dot14, 1802/16384). skrifa gives 456
    // there (whole units); the fraction is the specification's (blend in 16.16).
    font.set_variations(&[(*b"wght", 433.0)]);
    let right = font.outline(0).iter().filter_map(|c| c.end()).map(|p| p.0).fold(f32::MIN, f32::max);
    assert!((right - 456.599).abs() < 0.01, "{right}");
}

#[test]
fn cff_glyphs_are_drawn() {
    let font = Font::parse(std::fs::read(dir().join("cff/Exo2-SemiBoldCondensed.otf")).unwrap()).unwrap();
    let g = font.glyph('O');
    assert_ne!(g, 0);
    assert!(font.outline(g).iter().any(|c| matches!(c, Cmd::Cubic(..))));
    let style = raster::GlyphStyle::new(32.0);
    let b = raster::draw_glyph(&font, g, &style);
    assert!(b.w > 10 && b.h > 10, "{}x{}", b.w, b.h);
    // an O: ink round the edge, none in the middle
    let ink: u32 = b.cov.iter().map(|&v| v as u32).sum();
    assert!(ink > 255 * 30);
    assert_eq!(b.cov[(b.h / 2) * b.w + b.w / 2], 0);
    assert_eq!(raster::glyph_box(&font, g, &style), Some((b.left, b.top, b.w, b.h)));
    // a hinter made for a CFF font gives the outline scaled (CFF hints are not TrueType's)
    let h = phai_font::hint::Hinter::new(&font, 32.0);
    let k = 32.0 / font.units_per_em as f32;
    let scaled: Vec<Cmd> = font.outline(g).into_iter().map(|c| c.map(|x, y| (x * k, y * k))).collect();
    assert_eq!(h.outline(&font, g), scaled);
}

#[test]
fn a_cubic_circle_covers_its_area() {
    // a circle of radius 40 px by four cubics (the 0.5523 rule): its coverage is pi r^2 within 0.5 %
    let (r, k) = (40.0f32, 0.552_284_8f32 * 40.0);
    let c = [
        Cmd::Move(r, 0.0),
        Cmd::Cubic(r, k, k, r, 0.0, r),
        Cmd::Cubic(-k, r, -r, k, -r, 0.0),
        Cmd::Cubic(-r, -k, -k, -r, 0.0, -r),
        Cmd::Cubic(k, -r, r, -k, r, 0.0),
        Cmd::Close,
    ];
    let b = raster::rasterize_affine(&c, [1.0, 0.0, 0.0, 1.0, 0.3, 0.7]);
    let area: f32 = b.cov.iter().map(|&v| v as f32 / 255.0).sum();
    let want = std::f32::consts::PI * r * r;
    assert!((area - want).abs() / want < 0.005, "{area} vs {want}");
}

/// CFF fonts shaped across and down the line as HarfRust shapes them: glyph boxes from the charstrings
/// (marks placed by them, vertical origins), the line from OS/2 or hhea read by its size alone (a
/// descender stored above zero), marks placed from their base's vertical origin, `vert` alone.
#[test]
fn cff_fonts_shape_as_harfrust() {
    use phai_font::shaper::{can_shape_with, script_of, shape, Direction, ShapeOptions};
    let refs = std::fs::read_to_string(dir().join("cff/harfrust-shape.txt")).unwrap();
    let mut fonts = std::collections::HashMap::new();
    let (mut n, mut bad) = (0, vec![]);
    for line in refs.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        let font = fonts.entry(f[0]).or_insert_with(|| Font::parse(std::fs::read(dir().join("cff").join(f[0])).unwrap()).unwrap());
        let direction = if f[1] == "ttb" { Direction::TopToBottom } else { Direction::LeftToRight };
        let o = ShapeOptions { direction, script: Some(script_of(f[2])), ..Default::default() };
        assert!(can_shape_with(font, &o), "{} {} {}", f[0], f[1], f[2]);
        let got: Vec<String> = shape(font, f[2], &o).iter().map(|g| format!("{}:{}:{}:{}:{}:{}", g.id, g.cluster, g.x_advance, g.y_advance, g.x_offset, g.y_offset)).collect();
        n += 1;
        if got.join(" ") != f[3] {
            bad.push(format!("{} {} {}\n  harfrust {}\n  ours     {}", f[0], f[1], f[2], f[3], got.join(" ")));
        }
    }
    assert!(n >= 90, "{n} runs");
    assert!(bad.is_empty(), "{} of {n} differ:\n{}", bad.len(), bad.join("\n"));
}

/// Arabic in a font with presentation forms but no joining features: HarfBuzz joins it by those forms,
/// which phai-font does not yet, so it says no (and Servo shapes it with HarfRust); other scripts yes.
#[test]
fn arabic_by_presentation_forms_is_declined() {
    use phai_font::shaper::{can_shape_with, Direction, ShapeOptions};
    let font = Font::parse(std::fs::read(dir().join("cff/CSSFWOrientationTest.otf")).unwrap()).unwrap();
    assert_ne!(font.glyph('\u{FE8D}'), 0, "the font has ALEF's isolated form");
    let arab = ShapeOptions { script: Some(*b"Arab"), direction: Direction::RightToLeft, ..Default::default() };
    assert!(!can_shape_with(&font, &arab));
    assert!(can_shape_with(&font, &ShapeOptions { script: Some(*b"Latn"), ..Default::default() }));
    assert!(can_shape_with(&font, &ShapeOptions { script: Some(*b"Jpan"), direction: Direction::TopToBottom, ..Default::default() }));
}
