//! Phai OS ด4's Thai test words (tests/thai-words/words.txt) shaped by Phai's shaper (`shaper::shape`) in
//! 14 fonts, glyph for glyph against the reference program: HarfRust 0.15 (HarfBuzz in Rust, the shaper
//! Servo uses), whose output for each font is kept in tests/thai-words/FONT.hb.txt (written 2026-12-17 by
//! a tool outside this repository, the words in font units). Same glyphs, same clusters, same advances,
//! same offsets: the vowels and tone marks stand where the reference puts them.

use phai_font::shaper::{shape, ShapeOptions};
use phai_font::Font;

const FONTS: [(&str, &str); 14] = [
    ("NotoSansThai-Regular", "NotoSansThai-Regular.ttf"),
    ("NotoSansThai-Bold", "NotoSansThai-Bold.ttf"),
    ("IBMPlexSansThai-Latin-Regular", "IBMPlexSansThai-Latin-Regular.ttf"),
    ("Sarabun-Regular", "google-thai/sarabun/Sarabun-Regular.ttf"),
    ("Kanit-Regular", "google-thai/kanit/Kanit-Regular.ttf"),
    ("Prompt-Regular", "google-thai/prompt/Prompt-Regular.ttf"),
    ("ChakraPetch-Regular", "google-thai/chakrapetch/ChakraPetch-Regular.ttf"),
    ("NotoSerifThai-VF", "google-thai/notoserifthai/NotoSerifThai[wdth,wght].ttf"),
    ("NotoSansThaiLooped-VF", "google-thai/notosansthailooped/NotoSansThaiLooped[wdth,wght].ttf"),
    ("Mali-Regular", "google-thai/mali/Mali-Regular.ttf"),
    ("Charm-Regular", "google-thai/charm/Charm-Regular.ttf"),
    ("Pridi-Regular", "google-thai/pridi/Pridi-Regular.ttf"),
    ("Taviraj-Regular", "google-thai/taviraj/Taviraj-Regular.ttf"),
    ("Athiti-Regular", "google-thai/athiti/Athiti-Regular.ttf"),
];

fn ours(font: &Font, w: &str) -> String {
    shape(font, w, &ShapeOptions::default())
        .iter()
        .map(|g| format!("{}:{}:{}:{}:{}:{}", g.id, g.cluster, g.x_advance, g.y_advance, g.x_offset, g.y_offset))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn d4_words_match_the_reference_in_every_font() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut words = 0;
    let mut bad = vec![];
    for (name, path) in FONTS {
        let font = Font::parse(std::fs::read(dir.join("../../assets/fonts").join(path)).unwrap()).unwrap();
        let want = std::fs::read_to_string(dir.join("tests/thai-words").join(format!("{name}.hb.txt"))).unwrap();
        for line in want.lines() {
            let (w, glyphs) = line.split_once('\t').unwrap();
            words += 1;
            let got = ours(&font, w);
            if got != glyphs {
                bad.push(format!("{name} {w}\n  want {glyphs}\n  got  {got}"));
            }
        }
    }
    assert!(words >= 14 * 80, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

fn compare(dir_name: &str, fixtures: &[(&str, &str, phai_font::shaper::Direction)]) -> (usize, Vec<String>) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut words = 0;
    let mut bad = vec![];
    for &(name, path, direction) in fixtures {
        let font = Font::parse(std::fs::read(dir.join("../../assets/fonts").join(path)).unwrap()).unwrap();
        let want = std::fs::read_to_string(dir.join("tests").join(dir_name).join(format!("{name}.hb.txt"))).unwrap();
        for line in want.lines() {
            let (w, glyphs) = line.split_once('\t').unwrap();
            words += 1;
            let got = shape(&font, w, &ShapeOptions { direction, ..Default::default() })
                .iter()
                .map(|g| format!("{}:{}:{}:{}:{}:{}", g.id, g.cluster, g.x_advance, g.y_advance, g.x_offset, g.y_offset))
                .collect::<Vec<_>>()
                .join(" ");
            if got != glyphs {
                bad.push(format!("{name} {w}\n  want {glyphs}\n  got  {got}"));
            }
        }
    }
    (words, bad)
}

/// Other scripts and right to left (tests/other-words): Latin with ligatures and kerning, accents, Greek,
/// Cyrillic, Vietnamese, digits, invisible characters; Hebrew right to left with mirrored brackets.
#[test]
fn other_scripts_match_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "other-words",
        &[
            ("Carlito-Regular", "office/carlito/Carlito-Regular.ttf", LeftToRight),
            ("Caladea-Italic", "office/caladea/Caladea-Italic.ttf", LeftToRight),
            ("LiberationSans-Regular", "office/liberation/LiberationSans-Regular.ttf", LeftToRight),
            ("LiberationSerif-Bold", "office/liberation/LiberationSerif-Bold.ttf", LeftToRight),
            ("LiberationMono-Regular", "office/liberation/LiberationMono-Regular.ttf", LeftToRight),
            ("NotoSansThai-Regular", "NotoSansThai-Regular.ttf", LeftToRight),
            ("IBMPlexSansThai-Latin-Regular", "IBMPlexSansThai-Latin-Regular.ttf", LeftToRight),
            ("LiberationSans-Regular.rtl", "office/liberation/LiberationSans-Regular.ttf", RightToLeft),
            ("LiberationSerif-Regular.rtl", "office/liberation/LiberationSerif-Regular.ttf", RightToLeft),
        ],
    );
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}
