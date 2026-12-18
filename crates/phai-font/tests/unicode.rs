//! Unicode's own conformance tests (Unicode 18): every case of LineBreakTest.txt (UAX #14) and
//! GraphemeBreakTest.txt (UAX #29), read from tests/unicode/.

use phai_font::linebreak::{line_breaks, LineBreakOptions, Strictness};

/// Each case: the text, and the byte offsets the file marks with ÷ (a break), 0 left out.
fn cases(file: &str) -> Vec<(String, Vec<usize>)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/unicode").join(file);
    let text = std::fs::read_to_string(path).unwrap();
    let mut out = vec![];
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let mut s = String::new();
        let mut breaks = vec![];
        for tok in line.split_whitespace() {
            match tok {
                "÷" => breaks.push(s.len()),
                "×" => {}
                hex => s.push(char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap()),
            }
        }
        breaks.retain(|&b| b > 0);
        out.push((s, breaks));
    }
    out
}

fn show(s: &str) -> String {
    s.chars().map(|c| format!("{:04X} ", c as u32)).collect()
}

#[test]
fn line_break_test() {
    // UAX #14's own rules: CJ as NS (strict), no dictionary for SA
    let o = LineBreakOptions { strictness: Strictness::Strict, dictionary: false, ..Default::default() };
    let all = cases("LineBreakTest-18.txt");
    let mut bad = vec![];
    for (s, want) in &all {
        let got: Vec<usize> = line_breaks(s, &o).iter().map(|b| b.at).collect();
        if &got != want {
            bad.push(format!("{}: want {want:?} got {got:?}", show(s)));
        }
    }
    assert!(all.len() > 19000, "{}", all.len());
    assert!(bad.is_empty(), "{} of {} wrong, first:\n{}", bad.len(), all.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn grapheme_break_test() {
    let all = cases("GraphemeBreakTest-18.txt");
    let mut bad = vec![];
    for (s, want) in &all {
        let got: Vec<usize> = phai_font::grapheme::boundaries(s).into_iter().filter(|&b| b > 0).collect();
        if &got != want {
            bad.push(format!("{}: want {want:?} got {got:?}", show(s)));
        }
    }
    assert!(all.len() > 700, "{}", all.len());
    assert!(bad.is_empty(), "{} of {} wrong, first:\n{}", bad.len(), all.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

/// One of the UCD's `CODE(..CODE) ; Value` files, as a map.
fn ucd_map(file: &str) -> std::collections::HashMap<u32, String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/unicode").join(file);
    let mut m = std::collections::HashMap::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let (range, value) = line.split_once(';').unwrap();
        let (a, b) = range.trim().split_once("..").unwrap_or((range.trim(), range.trim()));
        for c in u32::from_str_radix(a, 16).unwrap()..=u32::from_str_radix(b, 16).unwrap() {
            m.insert(c, value.trim().to_string());
        }
    }
    m
}

/// The Indic shaper's table (`ucd::indic`, HarfBuzz's categories and positions by way of HarfRust) for
/// the nine main Indic scripts (U+0900-U+0D7F, every code point), made again from Unicode 18's own
/// IndicSyllabicCategory.txt and IndicPositionalCategory.txt (unicode.org, kept in tests/unicode) by
/// the rules HarfBuzz's Indic shaper keeps: each syllabic category its shaping category, a matra's place
/// by its script and its positional category, and the handful of letters HarfBuzz sets apart (each Ra
/// that makes a reph, Gurmukhi's IRI and URA, Oriya's candrabindu and overline, Telugu's and Kannada's
/// matras up to U+0C42 / U+0CC2 before the subjoined forms). Every code point must agree.
#[test]
#[allow(non_snake_case)]
fn indic_table_from_the_ucd() {
    use phai_font::ucd::indic;
    let isc = ucd_map("IndicSyllabicCategory-18.txt");
    let ipc = ucd_map("IndicPositionalCategory-18.txt");
    // indic::cat and indic::pos (HarfBuzz's numbers)
    const C: u8 = 1;
    const V: u8 = 2;
    const N: u8 = 3;
    const H: u8 = 4;
    const M: u8 = 7;
    const SM: u8 = 8;
    const A: u8 = 9;
    const PLACEHOLDER: u8 = 10;
    const MPST: u8 = 13;
    const REPHA: u8 = 14;
    const RA: u8 = 15;
    const CM: u8 = 16;
    const SYMBOL: u8 = 17;
    const CS: u8 = 18;
    let (PRE_M, BASE_C, AFTER_MAIN, ABOVE_C, BEFORE_SUB, BELOW_C, AFTER_SUB, AFTER_POST, SMVD, END): (u8, u8, u8, u8, u8, u8, u8, u8, u8, u8) = (2, 4, 5, 6, 7, 8, 9, 12, 13, 14);
    let scripts = ["Deva", "Beng", "Guru", "Gujr", "Orya", "Taml", "Telu", "Knda", "Mlym"];
    let mut wrong = vec![];
    for c in 0x0900u32..0x0D80 {
        let ch = char::from_u32(c).unwrap();
        let script = scripts[((c - 0x0900) / 0x80) as usize];
        let s = isc.get(&c).map(String::as_str).unwrap_or("Other");
        let p = ipc.get(&c).map(String::as_str).unwrap_or("NA");
        // the category from the syllabic category
        let cat = match (c, s) {
            // the Ra of each script, which makes a reph
            (0x0930 | 0x09B0 | 0x09F0 | 0x0A30 | 0x0AB0 | 0x0B30 | 0x0BB0 | 0x0C30 | 0x0CB0 | 0x0D30, _) => RA,
            // Gurmukhi IRI and URA carry vowels as consonants do
            (0x0A72 | 0x0A73, _) => C,
            // Gurmukhi's sign udaat is a matra below
            (0x0A51, _) => M,
            // Gurmukhi's vowel sign II is a post-base matra of its own kind
            (0x0A40, _) => MPST,
            // Oriya's sign overline and Gujarati's sign shadda behave as nuktas; Gurmukhi's addak as a bindu
            (0x0B55 | 0x0AFB, _) => N,
            (0x0A71, _) => SM,
            // Devanagari's grave and acute accents: syllable modifiers
            (0x0953 | 0x0954, _) => SM,
            // Bengali's anji: a placeholder
            (0x0980, _) => PLACEHOLDER,
            (_, "Consonant" | "Consonant_Dead") => C,
            (_, "Vowel_Independent") => V,
            (_, "Vowel_Dependent" | "Pure_Killer") => M,
            (_, "Virama") => H,
            (_, "Nukta") => N,
            (_, "Bindu") if p == "NA" => PLACEHOLDER,
            (_, "Bindu" | "Visarga" | "Syllable_Modifier" | "Gemination_Mark") => SM,
            (_, "Avagraha") => SYMBOL,
            (_, "Cantillation_Mark") => A,
            (_, "Number" | "Consonant_Placeholder") => PLACEHOLDER,
            (_, "Consonant_Medial") => CM,
            (_, "Consonant_Preceding_Repha") => REPHA,
            (_, "Consonant_With_Stacker") => CS,
            _ => 0,
        };
        // a matra's place: by its script and where Unicode puts it (a split matra by its last part)
        let matra = |p: &str| -> u8 {
            let side = if p.contains("Right") {
                "Right"
            } else if p == "Left" {
                "Left"
            } else if p.starts_with("Top") {
                "Top"
            } else {
                "Bottom"
            };
            match (side, script) {
                ("Left", _) => PRE_M,
                (_, "Telu") if c <= 0x0C42 && side == "Right" => BEFORE_SUB,
                (_, "Knda") if c <= 0x0CC2 && side == "Right" => BEFORE_SUB,
                (_, "Telu" | "Knda") if side == "Right" => AFTER_SUB,
                (_, "Telu" | "Knda") => BEFORE_SUB,
                ("Right", "Deva") => AFTER_SUB,
                ("Right", _) => AFTER_POST,
                ("Top", "Guru") => AFTER_POST,
                ("Top", "Orya") => AFTER_MAIN,
                ("Top", _) => AFTER_SUB,
                ("Bottom", "Deva" | "Beng" | "Orya") => AFTER_SUB,
                ("Bottom", _) => AFTER_POST,
                _ => unreachable!(),
            }
        };
        let pos = match cat {
            _ if c == 0x0A51 => BELOW_C,
            _ if c == 0x0B01 => BEFORE_SUB,
            M | MPST => matra(p),
            C | V | RA | CM | CS | PLACEHOLDER => BASE_C,
            SM | A | SYMBOL => SMVD,
            H if p == "Top" => ABOVE_C,
            H => BELOW_C,
            _ => END,
        };
        if indic(ch) != (cat, pos) {
            wrong.push(format!("U+{c:04X} {s}/{p}: table {:?}, from the UCD {:?}", indic(ch), (cat, pos)));
        }
    }
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong.join("\n"));
}

/// Indic_Syllabic_Category as phai-font has it (read from ICU4X's compiled data, `ucd::indic_category`)
/// is unicode.org's IndicSyllabicCategory.txt, every code point.
#[test]
fn indic_syllabic_category_is_the_ucds() {
    let isc = ucd_map("IndicSyllabicCategory-18.txt");
    let mut wrong = vec![];
    for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
        let want = isc.get(&(c as u32)).map(String::as_str).unwrap_or("Other");
        let got = phai_font::ucd::indic_category(c);
        if got != want {
            wrong.push(format!("U+{:04X}: ours {got}, the UCD {want}", c as u32));
        }
    }
    assert!(wrong.is_empty(), "{} differ: {:?}", wrong.len(), &wrong[..wrong.len().min(10)]);
}
