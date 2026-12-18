//! Thai paragraphs (Phai OS's own docs/blueprint.md, 653 of them, kept in tests/thai-lines) broken into
//! lines, into letters and shaped, against the programs Servo uses today:
//!
//! - line breaks against ICU 2.1.2's `LineSegmenter::new_auto` (`blueprint.icu.txt`, its breaks marked
//!   by U+2016; its breaks before a space left out, as UAX #14's LB7 forbids them). The two are not the
//!   same, and neither is the truth: ICU's Thai comes from a trained model (LSTM) that cuts finer and
//!   sometimes inside a word (หน้า|จอก|ราฟิก, มรก|ต, บู|ต), ours from a dictionary that keeps compounds
//!   whole (ระบบปฏิบัติการ, หน้าจอ). So the test holds what was measured: of ICU's breaks at least 89 %
//!   are ours, of ours at least 97 % are ICU's, and ours never leave a consonant alone on a line's edge
//!   (ICU's do, 248 times in Phai's Thai docs; ours did 147 times before 2026-12-18).
//! - grapheme clusters (what a caret steps over) against ICU's `GraphemeClusterSegmenter`: the same,
//!   every boundary (a hash a paragraph).
//! - shaping against HarfRust 0.15 in Noto Sans Thai Regular and Bold (`blueprint.FONT.hb.txt`): every
//!   Thai run's glyphs, clusters, advances and offsets the same (a hash a run).
//!
//! Written by a scratch program with icu_segmenter 2.1.2 and harfrust 0.15 (the versions Servo's
//! Cargo.lock names). On all of Phai's Thai docs (5,247 paragraphs, 11,290 runs) and seven fonts
//! (Sarabun, Kanit, IBM Plex Sans Thai, Leelawadee UI, Tahoma too), the same held.

use phai_font::linebreak::{line_breaks, LineBreakOptions};
use phai_font::shaper::{shape, ShapeOptions};
use phai_font::Font;

fn fnv(bytes: impl IntoIterator<Item = u8>) -> u32 {
    bytes.into_iter().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193))
}

/// The paragraphs with ICU's breaks and grapheme hash: (text, ICU's breaks, hash).
fn icu_lines() -> Vec<(String, Vec<usize>, u32)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(dir.join("tests/thai-lines/blueprint.icu.txt")).unwrap();
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let (h, marked) = l.split_once('\t').unwrap();
            let (mut s, mut at) = (String::new(), vec![]);
            for (k, piece) in marked.split('‖').enumerate() {
                if k > 0 {
                    at.push(s.len());
                }
                s += piece;
            }
            (s, at, u32::from_str_radix(h, 16).unwrap())
        })
        .collect()
}

fn thai(c: char) -> bool {
    ('\u{0E01}'..='\u{0E5B}').contains(&c)
}

/// The pieces between breaks that are one Thai consonant (with only its tone marks), inside Thai.
fn lone_consonants(line: &str, breaks: &[usize]) -> Vec<String> {
    let mut cuts = vec![0];
    cuts.extend_from_slice(breaks);
    cuts.push(line.len());
    let mut out = vec![];
    for w in cuts.windows(2) {
        let piece = line[w[0]..w[1]].trim_end();
        let cs: Vec<char> = piece.chars().collect();
        let after_thai = line[..w[0]].chars().last().is_some_and(thai);
        if after_thai
            && !cs.is_empty()
            && ('\u{0E01}'..='\u{0E2E}').contains(&cs[0])
            && cs[1..].iter().all(|c| ('\u{0E47}'..='\u{0E4E}').contains(c))
            // words of one letter
            && !["ณ", "ก็", "ธ"].contains(&piece)
        {
            out.push(format!("{piece} in {line}"));
        }
    }
    out
}

#[test]
fn thai_line_breaks_against_icu() {
    let lines = icu_lines();
    assert!(lines.len() >= 600, "{}", lines.len());
    let (mut ours_n, mut icu_n, mut both, mut lone) = (0, 0, 0, vec![]);
    for (line, icu, _) in &lines {
        let ours: Vec<usize> = line_breaks(line, &LineBreakOptions::default()).iter().map(|b| b.at).filter(|&a| a < line.len()).collect();
        ours_n += ours.len();
        icu_n += icu.len();
        both += ours.iter().filter(|o| icu.binary_search(o).is_ok()).count();
        lone.extend(lone_consonants(line, &ours));
    }
    let (of_icu, of_ours) = (both as f64 / icu_n as f64, both as f64 / ours_n as f64);
    eprintln!("{} paragraphs: breaks ours {ours_n}, ICU {icu_n}, both {both} ({:.2} % of ICU's, {:.2} % of ours)", lines.len(), of_icu * 100.0, of_ours * 100.0);
    assert!(of_icu >= 0.89 && of_ours >= 0.97, "{:.4} of ICU's, {:.4} of ours", of_icu, of_ours);
    assert!(lone.is_empty(), "{} lone consonants: {:?}", lone.len(), &lone[..lone.len().min(5)]);
}

/// Words the dictionaries lacked (added to words.txt 2026-12-18) and a letter they do not know
/// (มิน, ษ, ช) stay whole, or with the word before them.
#[test]
fn unknown_letters_stay_with_a_word() {
    let cut = |s: &str| -> Vec<String> {
        let mut out = vec![];
        let mut last = 0;
        for b in line_breaks(s, &LineBreakOptions::default()) {
            if b.at > last && b.at <= s.len() {
                out.push(s[last..b.at].to_string());
                last = b.at;
            }
        }
        if last < s.len() {
            out.push(s[last..].to_string());
        }
        out
    };
    for (text, whole) in [
        ("หน้าแอดมินของเครื่อง", "แอดมิน"),
        ("ปล่อยทีละกลุ่ม", "ทีละ"),
        ("ผังเกษมณีและปัตตะโชติ", "เกษมณี"),
        ("ผังเกษมณีและปัตตะโชติ", "ปัตตะโชติ"),
        ("สตูดิโอไผ่", "สตูดิโอ"),
        ("แฮชลายเซ็น", "แฮช"),
        ("ตั้งเราเตอร์ใหม่", "เราเตอร์"),
    ] {
        let pieces = cut(text);
        assert!(pieces.iter().any(|p| p.contains(whole)), "{text}: {pieces:?}");
    }
    // a letter no word has, inside Thai: never alone
    for text in ["กขฃคฅฆงจฉชซฌญ", "ไผ่ฬฮไผ่", "บ้านษษษเมือง", "บ้านษเมือง", "ไผ่ฬไผ่"] {
        let pieces = cut(text);
        assert!(lone_consonants(text, &line_breaks(text, &LineBreakOptions::default()).iter().map(|b| b.at).filter(|&a| a < text.len()).collect::<Vec<_>>()).is_empty(), "{text}: {pieces:?}");
    }
}

#[test]
fn thai_graphemes_against_icu() {
    let lines = icu_lines();
    let mut wrong = vec![];
    for (line, _, want) in &lines {
        let got = fnv(phai_font::grapheme::boundaries(line).iter().flat_map(|&b| (b as u32).to_le_bytes()));
        if got != *want {
            wrong.push(line.clone());
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ: {:?}", wrong.len(), lines.len(), &wrong[..wrong.len().min(3)]);
}

fn shaped_as_harfrust(font: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let f = Font::parse(std::fs::read(dir.join("../../assets/fonts").join(format!("{font}.ttf"))).unwrap()).unwrap();
    let want = std::fs::read_to_string(dir.join(format!("tests/thai-lines/blueprint.{font}.hb.txt"))).unwrap();
    let (mut n, mut wrong) = (0, vec![]);
    for line in want.lines().filter(|l| !l.starts_with('#')) {
        let (run, h) = line.split_once('\t').unwrap();
        n += 1;
        let got = shape(&f, run, &ShapeOptions::default())
            .iter()
            .map(|g| format!("{}:{}:{}:{}:{}:{}", g.id, g.cluster, g.x_advance, g.y_advance, g.x_offset, g.y_offset))
            .collect::<Vec<_>>()
            .join(" ");
        if fnv(got.bytes()) != u32::from_str_radix(h, 16).unwrap() {
            wrong.push(run.to_string());
        }
    }
    assert!(n >= 2000, "{n}");
    assert!(wrong.is_empty(), "{font}: {} of {n} runs differ from HarfRust's: {:?}", wrong.len(), &wrong[..wrong.len().min(5)]);
}

#[test]
fn thai_runs_shaped_as_harfrust_regular() {
    shaped_as_harfrust("NotoSansThai-Regular");
}

#[test]
fn thai_runs_shaped_as_harfrust_bold() {
    shaped_as_harfrust("NotoSansThai-Bold");
}
