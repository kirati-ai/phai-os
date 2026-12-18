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

/// Time for `f` on text of `n` repeats eight times over, against once on text of `8n`: the same work
/// if it is linear (about 1x, seen up to 2.3x), eight times as much if it grows as the square; the
/// limit is 3x. Equal
/// work, timed in turns and the fastest of each kept, so both see the same machine: other
/// sessions' builds keep its CPUs busy, and a short run fitting in one time slice against a long one
/// cut many times measured a one-pass scan at 11-36x (2026-12-18), though it took the same time a
/// byte at every size from 33 KB to 1 MB; three rounds were still not enough under that load (4x
/// once). So the rounds go on, up to fifteen, until the fastest of each are within the limit: work
/// that grows as the square (8x) stays above it however many rounds are tried, a busy moment does not.
fn linear(name: &str, unit: &str, n: usize, f: impl Fn(&str)) {
    let small = unit.repeat(n);
    let big = unit.repeat(8 * n);
    f(&small); // warm
    let time = |text: &str, times: usize| {
        let t = std::time::Instant::now();
        for _ in 0..times {
            f(text);
        }
        t.elapsed().as_secs_f64()
    };
    let (mut a, mut b) = (f64::MAX, f64::MAX);
    let within = |a: f64, b: f64| b < a * 3.0 + 0.02;
    let mut rounds = 0;
    while rounds < 3 || (rounds < 15 && !within(a, b)) {
        a = a.min(time(&small, 8));
        b = b.min(time(&big, 1));
        rounds += 1;
    }
    eprintln!("{name}: {} bytes 8 times {:.1} ms, {} bytes once {:.1} ms ({rounds} rounds)", small.len(), a * 1e3, big.len(), b * 1e3);
    assert!(within(a, b), "{name}: {a} s then {b} s for the same text in one piece");
}

#[test]
fn long_text_is_linear() {
    let unit = "ระบบติดตั้งเสร็จแล้ว น้ำที่นี่ Phai OS 1.0, (ok) 中文 👩‍👩‍👧\n";
    linear("line_breaks", unit, 50, |t| {
        let _ = line_breaks(t, &LineBreakOptions::default());
    });
    linear("graphemes", unit, 125, |t| {
        let _ = phai_font::grapheme::boundaries(t);
    });
    let font = Font::parse(std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/NotoSansThai-Regular.ttf")).unwrap()).unwrap();
    linear("shape", "ปั๊มน้ำที่นี่ ภาษาไทย ฟื้นฟู ", 20, |t| {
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
