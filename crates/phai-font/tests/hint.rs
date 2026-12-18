//! TrueType hinting (`phai_font::hint`) against skrifa 0.49's interpreter (smooth target, symmetric,
//! the classic ClearType backward compatibility FreeType's v40 has): every glyph's hinted points, in
//! 26.6, kept in tests/hint as a 32-bit FNV-1a hash per size and glyph (`size glyph hash`). Written by a
//! scratch program (`HintingInstance::new(.., Size::new(px), .., Engine::Interpreter, Smooth { Normal,
//! symmetric_rendering: true, preserve_linear_metrics: false })`, `DrawSettings::hinted`), the points
//! of each command in order, a contour's end as (i32::MIN, 0), the implied on-curve points between two
//! off-curve ones cut toward zero as FreeType's outline walk does.
//!
//! The fonts: Noto Sans Thai Regular and Bold and IBM Plex Sans Thai (OFL, in assets/fonts); and, on
//! Windows, Leelawadee UI, Tahoma (8 px, where its prep turns hinting off, and 13), Arial, Times New
//! Roman and Segoe UI Variable at wght 700 (only hashes kept; the test passes over a font not there).

use phai_font::hint::Hinter;
use phai_font::{Cmd, Font};
use std::collections::BTreeMap;
use std::path::Path;

fn hash(cmds: &[Cmd]) -> u32 {
    let t = |v: f32| (v * 64.0).trunc() as i32;
    let mut pts = vec![];
    for c in cmds {
        match *c {
            Cmd::Move(x, y) | Cmd::Line(x, y) => pts.push((t(x), t(y))),
            Cmd::Quad(a, b, x, y) => {
                pts.push((t(a), t(b)));
                pts.push((t(x), t(y)));
            }
            Cmd::Close => pts.push((i32::MIN, 0)),
        }
    }
    let mut h = 0xcbf29ce484222325u64;
    for (x, y) in pts {
        for b in x.to_le_bytes().into_iter().chain(y.to_le_bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    (h ^ (h >> 32)) as u32
}

/// Every glyph at every size of `reference` hinted by ours; the ones that differ, and how many were
/// compared.
fn compare(font: &Path, variations: &[([u8; 4], f32)], reference: &str) -> (Vec<String>, usize) {
    let mut f = Font::parse(std::fs::read(font).unwrap()).unwrap();
    f.set_variations(variations);
    let mut sizes: BTreeMap<String, Vec<(u16, u32)>> = BTreeMap::new();
    for line in std::fs::read_to_string(Path::new("tests/hint").join(reference)).unwrap().lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut w = line.split(' ');
        let (s, g, h) = (w.next().unwrap(), w.next().unwrap(), w.next().unwrap());
        sizes.entry(s.to_string()).or_default().push((g.parse().unwrap(), u32::from_str_radix(h, 16).unwrap()));
    }
    let (mut wrong, mut seen) = (vec![], 0);
    for (size, glyphs) in sizes {
        let h = Hinter::new(&f, size.parse().unwrap());
        for (g, want) in glyphs {
            seen += 1;
            if hash(&h.outline(&f, g)) != want {
                wrong.push(format!("{size} px glyph {g}"));
            }
        }
    }
    (wrong, seen)
}

fn check(font: &str, variations: &[([u8; 4], f32)], reference: &str, at_least: usize) {
    let path = Path::new(font);
    if !path.exists() {
        eprintln!("{font} is not on this machine: passed over");
        return;
    }
    let t = std::time::Instant::now();
    let (wrong, seen) = compare(path, variations, reference);
    eprintln!("{reference}: {seen} glyphs, {} differ, {:?}", wrong.len(), t.elapsed());
    assert!(seen >= at_least, "{reference}: only {seen} glyphs read");
    assert!(wrong.is_empty(), "{reference}: {} of {seen} differ from skrifa's, first {:?}", wrong.len(), &wrong[..wrong.len().min(10)]);
}

// one test a font, so they run side by side
#[test]
fn noto_sans_thai_regular_hinted_as_skrifa() {
    check("../../assets/fonts/NotoSansThai-Regular.ttf", &[], "notothai-regular.skrifa.txt", 12 * 130);
}

#[test]
fn noto_sans_thai_bold_hinted_as_skrifa() {
    check("../../assets/fonts/NotoSansThai-Bold.ttf", &[], "notothai-bold.skrifa.txt", 12 * 130);
}

#[test]
fn ibm_plex_sans_thai_hinted_as_skrifa() {
    check("../../assets/fonts/IBMPlexSansThai-Latin-Regular.ttf", &[], "ibmplexthai-regular.skrifa.txt", 12 * 240);
}

#[test]
fn leelawadee_ui_hinted_as_skrifa() {
    check("C:/Windows/Fonts/LeelawUI.ttf", &[], "leelawui.skrifa.txt", 3 * 1000);
}

#[test]
fn tahoma_hinted_as_skrifa() {
    check("C:/Windows/Fonts/tahoma.ttf", &[], "tahoma.skrifa.txt", 2 * 4000);
}

#[test]
fn arial_hinted_as_skrifa() {
    check("C:/Windows/Fonts/arial.ttf", &[], "arial.skrifa.txt", 4000);
}

#[test]
fn times_hinted_as_skrifa() {
    check("C:/Windows/Fonts/times.ttf", &[], "times.skrifa.txt", 4000);
}

#[test]
fn segoe_ui_variable_bold_hinted_as_skrifa() {
    check("C:/Windows/Fonts/SegUIVar.ttf", &[(*b"wght", 700.0)], "seguivar-wght700.skrifa.txt", 2 * 2400);
}

/// Hinting snaps Thai's heights to the pixel grid: at 13 px Noto Sans Thai's flat tops and bottoms (the
/// base line, the x-height of ก) land on whole pixels, where the plain outline leaves them between.
#[test]
fn thai_heights_land_on_pixels() {
    let f = Font::parse(std::fs::read("../../assets/fonts/NotoSansThai-Regular.ttf").unwrap()).unwrap();
    let h = Hinter::new(&f, 13.0);
    assert!(h.is_hinting());
    assert_eq!(h.ppem(), 13);
    let g = f.glyph_index('ก').unwrap();
    let ys = |cmds: &[Cmd]| -> Vec<f32> {
        cmds.iter()
            .filter_map(|c| match *c {
                Cmd::Move(_, y) | Cmd::Line(_, y) | Cmd::Quad(_, _, _, y) => Some(y),
                Cmd::Close => None,
            })
            .collect()
    };
    let hinted = ys(&h.outline(&f, g));
    let top = hinted.iter().cloned().fold(f32::MIN, f32::max);
    let bottom = hinted.iter().cloned().fold(f32::MAX, f32::min);
    assert_eq!(top.fract(), 0.0, "the top of ก at {top}");
    assert_eq!(bottom.fract(), 0.0, "the bottom of ก at {bottom}");
    let k = 13.0 / f.units_per_em as f32;
    let plain: Vec<f32> = ys(&f.outline(g)).iter().map(|y| y * k).collect();
    let ptop = plain.iter().cloned().fold(f32::MIN, f32::max);
    assert!(ptop.fract() != 0.0 && (ptop - top).abs() <= 1.0, "plain top {ptop}, hinted {top}");
}

/// A hinter used with another font (or another instance) gives that font's outline, scaled, unhinted.
#[test]
fn another_fonts_glyphs_are_not_hinted_by_this_ones_state() {
    let data = std::fs::read("../../assets/fonts/NotoSansThai-Regular.ttf").unwrap();
    let (a, b) = (Font::parse(data.clone()).unwrap(), Font::parse(data).unwrap());
    let h = Hinter::new(&a, 13.0);
    let g = a.glyph_index('ก').unwrap();
    let k = 13.0 / b.units_per_em as f32;
    let plain: Vec<Cmd> = b.outline(g).into_iter().map(|c| match c {
        Cmd::Move(x, y) => Cmd::Move(x * k, y * k),
        Cmd::Line(x, y) => Cmd::Line(x * k, y * k),
        Cmd::Quad(p, q, x, y) => Cmd::Quad(p * k, q * k, x * k, y * k),
        Cmd::Close => Cmd::Close,
    }).collect();
    assert_eq!(h.outline(&b, g), plain);
    assert_ne!(h.outline(&a, g), plain);
}

/// Noto Sans Thai with table `tag`'s bytes replaced by `prog` (padded with NOPs... none: cut to its
/// length; the table's length is set to the program's when shorter).
fn with_program(tag: &[u8; 4], prog: &[u8]) -> Vec<u8> {
    let mut d = std::fs::read("../../assets/fonts/NotoSansThai-Regular.ttf").unwrap();
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    for i in 0..n {
        let r = 12 + i * 16;
        if &d[r..r + 4] == tag {
            let off = u32::from_be_bytes(d[r + 8..r + 12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(d[r + 12..r + 16].try_into().unwrap()) as usize;
            assert!(prog.len() <= len, "{} bytes do not fit in {len}", prog.len());
            d[off..off + prog.len()].copy_from_slice(prog);
            d[r + 12..r + 16].copy_from_slice(&(prog.len() as u32).to_be_bytes());
            return d;
        }
    }
    panic!("no {} table", String::from_utf8_lossy(tag));
}

/// Hinting at 13 px with the font's programs changed: it must end soon, without a panic, and give
/// each glyph some outline (the points as they were when a program fails).
fn survives(data: Vec<u8>) -> std::time::Duration {
    let f = Font::parse(data).unwrap();
    let t = std::time::Instant::now();
    let h = Hinter::new(&f, 13.0);
    for c in "กขคงจษฐ์ำ้".chars() {
        let g = f.glyph_index(c).unwrap();
        let _ = h.outline(&f, g);
    }
    t.elapsed()
}

/// Programs that never end, call themselves for ever, or ask for far more than there is: each stops
/// at a limit (2,000,000 instructions a program, 64 calls deep, the stack, the storage, the zones).
#[test]
fn programs_that_never_end_are_stopped() {
    let cases: &[(&[u8; 4], &[u8], &str)] = &[
        // PUSHW -3, JMPR: back to the push, for ever
        (b"prep", &[0xB8, 0xFF, 0xFD, 0x1C], "prep jumps back for ever"),
        (b"fpgm", &[0xB8, 0xFF, 0xFD, 0x1C], "fpgm jumps back for ever"),
        // FDEF 0 { PUSHB 0, CALL } ENDF; PUSHB 0, CALL: a function calling itself
        (b"fpgm", &[0xB0, 0x00, 0x2C, 0xB0, 0x00, 0x2B, 0x2D, 0xB0, 0x00, 0x2B], "a function calling itself"),
        // FDEF 0 { } ENDF; PUSHW 0x7FFF 0, LOOPCALL, again and again: a huge loop count
        (b"fpgm", &[0xB0, 0x00, 0x2C, 0x2D, 0xB9, 0x7F, 0xFF, 0x00, 0x00, 0x2A, 0xB8, 0xFF, 0xF6, 0x1C], "LOOPCALL 32767 for ever"),
        // PUSHB 1, DUP for ever: the stack overflows
        (b"prep", &[0xB0, 0x01, 0x20, 0xB8, 0xFF, 0xFF, 0x1C], "the stack grows for ever"),
        // PUSHW 32767 SZP... WS to storage 32767 and a CVT far past the table
        (b"prep", &[0xB9, 0x7F, 0xFF, 0x00, 0x01, 0x42, 0xB9, 0x7F, 0xFF, 0x00, 0x01, 0x44], "storage and CVT past their ends"),
        // SZPS 0 then MIAP on twilight point 30000
        (b"prep", &[0xB0, 0x00, 0x16, 0xB9, 0x75, 0x30, 0x00, 0x00, 0x3F], "a twilight point past the zone"),
        // a program cut in the middle of a push
        (b"prep", &[0xB8, 0x01], "a push cut short"),
        (b"fpgm", &[0x2C], "an FDEF with no number"),
    ];
    for (tag, prog, what) in cases {
        let t = survives(with_program(tag, prog));
        eprintln!("{what}: {t:?}");
        assert!(t.as_secs_f32() < 5.0, "{what}: {t:?}");
    }
}

/// Random bytes as fpgm and prep (a fixed sequence, the same every run): no panic, no hang.
#[test]
fn random_programs_do_not_break_the_hinter() {
    let mut s = 0x9E3779B97F4A7C15u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let lens = {
        let d = Font::parse(std::fs::read("../../assets/fonts/NotoSansThai-Regular.ttf").unwrap()).unwrap();
        (d.table(b"fpgm").map_or(0, |t| t.len()), d.table(b"prep").map_or(0, |t| t.len()))
    };
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    let t = std::time::Instant::now();
    for i in 0..rounds {
        let (tag, max) = if i % 2 == 0 { (b"prep", lens.1) } else { (b"fpgm", lens.0) };
        let n = (next() as usize % max.min(200)).max(1);
        let prog: Vec<u8> = (0..n).map(|_| next() as u8).collect();
        survives(with_program(tag, &prog));
    }
    eprintln!("{rounds} random programs: {:?}", t.elapsed());
}

/// Every function of the font loops for ever (and prep calls none): each glyph that calls one runs out
/// of instructions. The first does; the rest of the size are then drawn unhinted, so a page of such
/// glyphs costs one budget, not one a glyph.
#[test]
fn a_font_looping_in_its_glyphs_costs_one_budget() {
    let mut d = with_program(b"prep", &[0xB0, 0x00, 0x21]);
    let f0 = Font::parse(d.clone()).unwrap();
    let flen = f0.table(b"fpgm").unwrap().len();
    let mut fpgm = vec![];
    for k in 0..=255u8 {
        let def = [0xB0, k, 0x2C, 0xB8, 0xFF, 0xFD, 0x1C, 0x2D];
        if fpgm.len() + def.len() > flen {
            break;
        }
        fpgm.extend_from_slice(&def);
    }
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    for i in 0..n {
        let r = 12 + i * 16;
        if &d[r..r + 4] == b"fpgm" {
            let off = u32::from_be_bytes(d[r + 8..r + 12].try_into().unwrap()) as usize;
            d[off..off + fpgm.len()].copy_from_slice(&fpgm);
            d[r + 12..r + 16].copy_from_slice(&(fpgm.len() as u32).to_be_bytes());
        }
    }
    let f = Font::parse(d).unwrap();
    let h = Hinter::new(&f, 13.0);
    assert!(h.is_hinting(), "prep should still have run");
    let text = "ภาษาไทยเป็นภาษาราชการของประเทศไทย";
    let t = std::time::Instant::now();
    for c in text.chars() {
        let _ = h.outline(&f, f.glyph_index(c).unwrap());
    }
    let spent = t.elapsed();
    // one glyph's budget, the rest plain: well under one budget a glyph (about 0.3 s each)
    eprintln!("{} glyphs looping: {spent:?}", text.chars().count());
    assert!(spent.as_secs_f32() < 3.0, "{spent:?}");
    // the glyphs still come out, as their outlines
    assert!(!h.outline(&f, f.glyph_index('ก').unwrap()).is_empty());
}
