//! The text API a browser engine calls (linebreak, grapheme, shaper): Thai broken between its words and
//! never inside a letter, and long text taking time in step with its length (never its square).

use phai_font::linebreak::{line_breaks, LineBreakOptions, Strictness, WordOption};
use phai_font::shaper::{shape, ShapeOptions};
use phai_font::Font;

fn cut(s: &str, o: &LineBreakOptions) -> Vec<String> {
    let mut v = vec![];
    let mut a = 0;
    for b in line_breaks(s, o) {
        v.push(s[a..b.at].to_string());
        a = b.at;
    }
    v
}

#[test]
fn thai_breaks_between_words() {
    let o = LineBreakOptions::default();
    for (s, want) in [
        ("ระบบติดตั้งเสร็จแล้ว", vec!["ระบบ", "ติดตั้ง", "เสร็จ", "แล้ว"]),
        ("วันนี้อากาศดีมาก", vec!["วันนี้", "อากาศ", "ดี", "มาก"]),
        ("กรุณาใส่รหัสผ่านอีกครั้ง", vec!["กรุณา", "ใส่", "รหัสผ่าน", "อีก", "ครั้ง"]),
        ("เปิดไฟล์จากแฟลชไดรฟ์", vec!["เปิด", "ไฟล์", "จาก", "แฟลชไดรฟ์"]),
        // Thai beside Latin, digits and punctuation: UAX #14 around it, the dictionary inside it
        ("ติดตั้ง Phai OS 1.0 เสร็จแล้ว", vec!["ติดตั้ง ", "Phai ", "OS ", "1.0 ", "เสร็จ", "แล้ว"]),
        ("(ระบบติดตั้ง) ดีมาก!", vec!["(ระบบ", "ติดตั้ง) ", "ดี", "มาก!"]),
        // a word the dictionary has whole stays whole
        ("ภาษาไทย", vec!["ภาษาไทย"]),
    ] {
        assert_eq!(cut(s, &o), want, "{s}");
    }
}

#[test]
fn breaks_never_fall_inside_a_letter() {
    let words = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/thai-words/words.txt")).unwrap();
    let mut n = 0;
    for w in words.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let g = phai_font::grapheme::boundaries(w);
        for o in [LineBreakOptions::default(), LineBreakOptions { strictness: Strictness::Anywhere, ..Default::default() }, LineBreakOptions { word: WordOption::BreakAll, ..Default::default() }] {
            for b in line_breaks(w, &o) {
                assert!(g.contains(&b.at), "{w}: a break at {} inside a letter ({o:?})", b.at);
                n += 1;
            }
        }
    }
    assert!(n > 200, "{n}");
}

#[test]
fn hard_breaks_and_options() {
    let b = line_breaks("a\nb\r\nc", &LineBreakOptions::default());
    assert_eq!(b.iter().map(|b| (b.at, b.hard)).collect::<Vec<_>>(), vec![(2, true), (5, true), (6, true)]);
    // break-all: letters break anywhere; keep-all: CJK keeps together
    assert_eq!(cut("abc", &LineBreakOptions { word: WordOption::BreakAll, ..Default::default() }), vec!["a", "b", "c"]);
    assert_eq!(cut("中文字", &LineBreakOptions::default()), vec!["中", "文", "字"]);
    assert_eq!(cut("中文字", &LineBreakOptions { word: WordOption::KeepAll, ..Default::default() }), vec!["中文字"]);
    // small kana: normal breaks before it, strict does not
    assert_eq!(cut("キャ", &LineBreakOptions::default()), vec!["キ", "ャ"]);
    assert_eq!(cut("キャ", &LineBreakOptions { strictness: Strictness::Strict, ..Default::default() }), vec!["キャ"]);
    assert!(line_breaks("", &LineBreakOptions::default()).is_empty());
}

/// Time for `f` on text of `n` and `2n` repeats: the second at most about twice the first (3x allowed
/// for noise), so the work is linear. Each the fastest of three runs: a machine busy with other work
/// slows one run by 2-4x (seen while other builds ran), never all three, and work that grows as the
/// square stays 4x in every run.
fn linear(name: &str, unit: &str, n: usize, f: impl Fn(&str)) {
    let small = unit.repeat(n);
    let big = unit.repeat(2 * n);
    f(&small); // warm
    let best = |text: &str| {
        (0..3)
            .map(|_| {
                let t = std::time::Instant::now();
                f(text);
                t.elapsed().as_secs_f64()
            })
            .fold(f64::MAX, f64::min)
    };
    let a = best(&small);
    let b = best(&big);
    eprintln!("{name}: {} bytes {:.1} ms, {} bytes {:.1} ms", small.len(), a * 1e3, big.len(), b * 1e3);
    assert!(b < a * 3.0 + 0.02, "{name}: {a} s then {b} s for twice the text");
}

#[test]
fn long_text_is_linear() {
    let unit = "ระบบติดตั้งเสร็จแล้ว น้ำที่นี่ Phai OS 1.0, (ok) 中文 👩‍👩‍👧\n";
    linear("line_breaks", unit, 1000, |t| {
        let _ = line_breaks(t, &LineBreakOptions::default());
    });
    linear("graphemes", unit, 1000, |t| {
        let _ = phai_font::grapheme::boundaries(t);
    });
    let font = Font::parse(std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/NotoSansThai-Regular.ttf")).unwrap()).unwrap();
    linear("shape", "ปั๊มน้ำที่นี่ ภาษาไทย ฟื้นฟู ", 600, |t| {
        let _ = shape(&font, t, &ShapeOptions::default());
    });
}

/// A font without Thai gives the missing glyph (0) for Thai letters and never panics; the caller takes
/// the next font for those (fallback), and the shaper reports which characters it could not draw.
#[test]
fn a_font_without_thai() {
    let font = Font::parse(std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/office/carlito/Carlito-Regular.ttf")).unwrap()).unwrap();
    let g = shape(&font, "aไผ่b", &ShapeOptions::default());
    assert_eq!(g.len(), 5);
    assert!(g[1..4].iter().all(|g| g.id == 0) && g[0].id != 0 && g[4].id != 0, "{g:?}");
    assert_eq!(g.iter().map(|g| g.cluster).collect::<Vec<_>>(), vec![0, 1, 4, 7, 10]);
}

#[test]
fn metrics_and_bounds() {
    let font = Font::parse(std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/NotoSansThai-Regular.ttf")).unwrap()).unwrap();
    let m = font.metrics();
    assert_eq!(m.units_per_em, 1000);
    assert!(m.ascender > 0 && m.descender < 0);
    assert!(m.x_height.is_some_and(|x| x > 400 && x < 600), "{m:?}");
    assert!(m.underline_position.is_some_and(|u| u < 0) && m.underline_thickness.is_some_and(|u| u > 0), "{m:?}");
    assert!(m.strikeout_position.is_some() && m.average_advance.is_some(), "{m:?}");
    let b = font.glyph_bounds(font.glyph('ก')).unwrap();
    assert!(b[0] < b[2] && b[1] < b[3] && b[1] >= -20, "{b:?}");
    assert_eq!(font.glyph_bounds(font.glyph(' ')), None);
    assert_eq!(font.glyph_index('ก'), Some(font.glyph('ก')));
    assert_eq!(font.glyph_index('\u{10FFFD}'), None);
    assert_eq!((font.weight(), font.width_class(), font.width_percent(), font.italic()), (400, 5, 100.0, false));
}
