use crate::raster::rasterize;
use crate::shape::{caret_stops, layout, shape_run, Words};
use crate::{Cmd, Font};

fn noto() -> Font {
    Font::parse(include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf").to_vec()).unwrap()
}

#[test]
fn reads_noto_sans_thai() {
    let f = noto();
    assert_eq!(f.units_per_em, 1000);
    assert!(f.name(4).unwrap().contains("Noto Sans Thai"), "{:?}", f.name(4));
    let ko = f.glyph('ก');
    assert_ne!(ko, 0);
    assert!(f.advance(ko) > 300 && f.advance(ko) < 900, "{}", f.advance(ko));
    let o = f.outline(ko);
    assert!(matches!(o[0], Cmd::Move(..)) && o.contains(&Cmd::Close));
    assert_eq!(f.glyph('\u{10FFFF}'), 0);
    assert!(f.table(b"GPOS").is_some() && f.table(b"GSUB").is_some() && f.table(b"GDEF").is_some());
}

/// A square of 10 x 10 pixels: every pixel inside full, the edges half when on half pixels.
#[test]
fn coverage_is_area() {
    let sq = [Cmd::Move(0.0, 0.0), Cmd::Line(10.0, 0.0), Cmd::Line(10.0, 10.0), Cmd::Line(0.0, 10.0), Cmd::Close];
    let b = rasterize(&sq, 1.0, 0.0);
    assert_eq!((b.w, b.h), (10, 10));
    assert!(b.cov.iter().all(|&c| c == 255));
    let b = rasterize(&sq, 1.0, 0.5);
    assert_eq!(b.w, 11);
    assert_eq!(b.cov[0], 128, "half a pixel");
    assert_eq!(b.cov[5], 255);
    // either direction fills the same (non-zero), and a triangle's area is right
    let tri = [Cmd::Move(0.0, 0.0), Cmd::Line(0.0, 20.0), Cmd::Line(20.0, 0.0), Cmd::Close];
    let b = rasterize(&tri, 1.0, 0.0);
    let area: f32 = b.cov.iter().map(|&c| c as f32 / 255.0).sum();
    assert!((area - 200.0).abs() < 1.0, "{area}");
    // a curve: a quarter disc of radius 40 made of one quadratic is close to its area
    let q = [Cmd::Move(0.0, 0.0), Cmd::Line(40.0, 0.0), Cmd::Quad(40.0, 40.0, 0.0, 40.0), Cmd::Close];
    let b = rasterize(&q, 1.0, 0.0);
    let area: f32 = b.cov.iter().map(|&c| c as f32 / 255.0).sum();
    // the triangle (800) and the parabola's segment over its chord (2/3 of 800)
    // lines a tenth of a pixel inside the curve lose a little (under 1%)
    assert!((area - 4000.0 / 3.0).abs() < 10.0, "{area}");
}

#[test]
fn a_glyph_draws() {
    let f = noto();
    let g = f.glyph('ก');
    let b = rasterize(&f.outline(g), 32.0 / 1000.0, 0.0);
    assert!(b.w > 10 && b.h > 10 && b.top < 0, "{} {} {}", b.w, b.h, b.top);
    let ink = b.cov.iter().filter(|&&c| c > 128).count();
    assert!(ink > 40 && ink < b.w * b.h / 2, "{ink}");
}

fn glyphs(f: &Font, s: &str) -> Vec<(u16, i32, i32, Option<usize>)> {
    let mut x = 0;
    let mut origin = vec![];
    shape_run(f, s, 0)
        .into_iter()
        .map(|(g, p)| {
            let (ox, oy) = match p.attach {
                Some((j, dx, dy)) => (origin[j] as i32 + dx, dy + p.y_off),
                None => (x + p.x_off, p.y_off),
            };
            let o: Vec<i32> = vec![ox];
            origin.push(o[0]);
            x += p.x_adv;
            (g.id, ox, oy, p.attach.map(|a| a.0))
        })
        .collect()
}

/// The ink of a placed glyph, in font units: (xmin, ymin, xmax, ymax).
fn ink(f: &Font, g: (u16, i32, i32, Option<usize>)) -> (f32, f32, f32, f32) {
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for c in f.outline(g.0) {
        if let Cmd::Move(x, y) | Cmd::Line(x, y) | Cmd::Quad(_, _, x, y) = c {
            let (x, y) = (x + g.1 as f32, y + g.2 as f32);
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
    }
    b
}

/// A tone mark over an upper vowel sits above it, higher than over the letter alone (Noto picks
/// the lower tone mark when nothing is above: GSUB; and hangs marks on anchors: GPOS).
#[test]
fn tone_mark_above_a_vowel() {
    let f = noto();
    let alone = glyphs(&f, "ท่");
    let stacked = glyphs(&f, "ที่");
    assert_eq!(alone.len(), 2);
    assert_eq!(stacked.len(), 3);
    assert_eq!(stacked[1].3, Some(0), "the vowel on the letter: {stacked:?}");
    assert_eq!(stacked[2].3, Some(1), "the tone mark on the vowel: {stacked:?}");
    let (t1, v, t2) = (ink(&f, alone[1]), ink(&f, stacked[1]), ink(&f, stacked[2]));
    assert!(t2.1 >= v.3 - 10.0, "tone above vowel: {t2:?} {v:?}");
    assert!(t2.1 > t1.1 + 100.0, "higher than alone: {t2:?} {t1:?}");
    // over the letter: the mark's ink lies over the letter's right half, above it
    let base = ink(&f, alone[0]);
    assert!(t1.0 > base.0 && t1.2 <= base.2 + 30.0 && t1.1 > base.3 - 30.0, "{t1:?} {base:?}");
}

/// SARA AM: NIKHAHIT before the tone mark, SARA AA after: น้ำ = น ํ ้ า; the tone mark above the
/// NIKHAHIT.
#[test]
fn sara_am() {
    let f = noto();
    let g = glyphs(&f, "น้ำ");
    assert_eq!(g.len(), 4);
    assert_eq!((g[0].0, g[1].0, g[3].0), (f.glyph('น'), f.glyph('\u{0E4D}'), f.glyph('\u{0E32}')), "{g:?}");
    assert_eq!(g[2].3, Some(1), "{g:?}");
    let (n, t) = (ink(&f, g[1]), ink(&f, g[2]));
    assert!(t.1 >= n.3 - 10.0, "{t:?} over {n:?}");
}

/// A tall letter (ป) takes its upper vowel clear of its stem, further left than on ก.
#[test]
fn tall_letters_move_marks_left() {
    let f = noto();
    let ko = glyphs(&f, "กิ");
    let po = glyphs(&f, "ปิ");
    let right = |g: &Vec<(u16, i32, i32, Option<usize>)>| ink(&f, g[1]).2 - ink(&f, g[0]).2;
    assert!(right(&po) < right(&ko) - 50.0, "{} {}", right(&po), right(&ko));
}

/// Letters with a tail below lose it over a lower vowel (ccmp in GSUB): ญ before ุ.
#[test]
fn tails_go_under_lower_vowels() {
    let f = noto();
    let plain = glyphs(&f, "ญ");
    let with = glyphs(&f, "ญุ");
    assert_ne!(plain[0].0, with[0].0, "a tail-less ญ: {with:?}");
}

#[test]
fn caret_steps_over_whole_letters() {
    let s = "ที่นี่";
    let stops = caret_stops(s);
    assert_eq!(stops, vec![0, "ที่".len(), s.len()]);
    assert_eq!(caret_stops("น้ำ"), vec![0, "น้".len(), "น้ำ".len()]);
}

#[test]
fn thai_words_break() {
    let w = Words::default();
    let s = "ระบบติดตั้งเสร็จแล้ว";
    let cut: Vec<&str> = {
        let mut v = vec![];
        let mut a = 0;
        for b in w.breaks(s).into_iter().chain([s.len()]) {
            v.push(&s[a..b]);
            a = b;
        }
        v
    };
    assert_eq!(cut, vec!["ระบบ", "ติดตั้ง", "เสร็จ", "แล้ว"]);
    // an unknown word stays whole between known ones, and spaces break
    let s = "ไผ่ฮึกเหิมมาก hello world";
    let b = w.breaks(s);
    assert!(b.contains(&"ไผ่".len()) && b.contains(&"ไผ่ฮึกเหิม".len()), "{b:?}");
    assert!(!b.contains(&"ไผ่ฮึก".len()));
    assert!(b.contains(&"ไผ่ฮึกเหิมมาก hello ".len()));
}

/// Everyday sentences break between their words (the dictionary of 2026-12-03, about 880 words).
#[test]
fn everyday_sentences_break_between_words() {
    let w = Words::default();
    let cut = |s: &str| -> Vec<String> {
        let mut v = vec![];
        let mut a = 0;
        for b in w.breaks(s).into_iter().chain([s.len()]) {
            v.push(s[a..b].to_string());
            a = b;
        }
        v
    };
    for (s, want) in [
        ("วันนี้อากาศดีมาก", vec!["วันนี้", "อากาศ", "ดี", "มาก"]),
        ("ผมไปทำงานที่บริษัททุกวัน", vec!["ผม", "ไป", "ทำงาน", "ที่", "บริษัท", "ทุก", "วัน"]),
        ("กรุณาใส่รหัสผ่านอีกครั้ง", vec!["กรุณา", "ใส่", "รหัสผ่าน", "อีก", "ครั้ง"]),
        ("สำรองข้อมูลเสร็จแล้วครับ", vec!["สำรองข้อมูล", "เสร็จ", "แล้ว", "ครับ"]),
        ("เปิดไฟล์จากแฟลชไดรฟ์", vec!["เปิด", "ไฟล์", "จาก", "แฟลชไดรฟ์"]),
    ] {
        assert_eq!(cut(s), want, "{s}");
    }
}

#[test]
fn layout_places_a_line() {
    let f = noto();
    let (g, w) = layout(&[&f], "สวัสดีไผ่", 20.0);
    assert!(w > 50.0 && w < 120.0, "{w}");
    // marks come back at their letter's cluster, and x never runs backwards for bases
    assert_eq!(g.first().map(|p| p.cluster), Some(0));
    let mut last = -1.0;
    let s = "สวัสดีไผ่";
    for p in g.iter().filter(|p| !crate::shape::is_thai_mark(s[p.cluster..].chars().next().unwrap())) {
        assert!(p.x >= last);
        last = p.x;
    }
}


/// A collection of one font made from Noto Sans Thai (a `ttcf` header before it, its tables'
/// offsets moved by the header's 16 bytes): font 0 reads as the file alone, font 1 is not there.
#[test]
fn a_font_of_a_collection() {
    let one = noto().data().to_vec();
    let mut ttc = b"ttcf".to_vec();
    ttc.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 16]);
    ttc.extend_from_slice(&one);
    let n = u16::from_be_bytes([one[4], one[5]]) as usize;
    for i in 0..n {
        let at = 16 + 12 + i * 16 + 8;
        let off = u32::from_be_bytes([ttc[at], ttc[at + 1], ttc[at + 2], ttc[at + 3]]) + 16;
        ttc[at..at + 4].copy_from_slice(&off.to_be_bytes());
    }
    let a = Font::parse_index(ttc.clone(), 0).expect("font 0 of the collection");
    let b = noto();
    assert_eq!((a.glyph('ก'), a.advance(a.glyph('ก'))), (b.glyph('ก'), b.advance(b.glyph('ก'))));
    assert!(Font::parse_index(ttc, 1).is_err(), "no font 1");
    assert!(Font::parse_index(one, 1).is_err(), "a file of one font has no font 1");
}
