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
