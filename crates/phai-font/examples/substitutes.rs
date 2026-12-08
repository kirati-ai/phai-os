//! Measures the fonts documents often name but Phai never passes on (Microsoft's, installed on the
//! machine this runs on) against Phai's free fonts (phai-os assets/fonts), and writes the table
//! `src/substitutes_table.rs` (phai-font's [`phai_font::substitute`]): for each missing family its
//! line metrics (as Word sets a line) and the free fonts that stand in, nearest in width first, each
//! with the size it is drawn at so its words are as wide.
//!   cargo run -p phai-font --example substitutes [FOLDER...] > crates/phai-font/src/substitutes_table.rs
//! Only numbers are written: no part of a measured font. A missing family not installed here is
//! looked for in each FOLDER given (its regular face's file, read and measured, never kept: so TH
//! SarabunPSK, GPL and kept out of Phai's files, is measured from a downloaded copy).
//!
//! Width: character by character over three samples (Thai words with Thai digits, Latin words,
//! digits and signs), each character's advance in the missing font over its advance in the free
//! one (without shaping: Thai marks have no advance in every font measured, and are left out), each
//! weighted by how often it comes in the samples (Thai 3, Latin 1, digits 1: documents here are
//! Thai first). The scale is the weighted geometric mean of the ratios; the miss is their weighted
//! spread around it (0: every letter as wide as the missing font's once scaled, so lines break where
//! they did). A Latin-only family (no ก) is measured on Latin and digits. A free font lacking a
//! character the missing one draws is not a stand-in for it.

use phai_font::system::{find_face, installed_faces};
use phai_font::Font;
use std::path::Path;

const THAI: &str = "๑๒๓๔๕ การประชุมคณะกรรมการบริหารครั้งที่หนึ่งประจำปีงบประมาณ ได้พิจารณาเรื่องสำคัญหลายเรื่อง เช่น แผนการดำเนินงาน งบประมาณรายจ่าย และการจัดซื้อจัดจ้างตามระเบียบของทางราชการ ผู้เข้าร่วมประชุมทุกท่านเห็นชอบ";
const LATIN: &str = "The committee met on Monday to review the annual budget, the procurement plan and the quarterly report; all members agreed with the proposal.";
const DIGITS: &str = "0123456789 12,345.67 (2026) 08:30 - 100% [a/b] \"x\" & #1 @ 50$";

const MISSING: &[&str] = &[
    "Cordia New", "Angsana New", "Browallia New", "CordiaUPC", "AngsanaUPC", "BrowalliaUPC", "DilleniaUPC", "EucrosiaUPC",
    "FreesiaUPC", "IrisUPC", "JasmineUPC", "KodchiangUPC", "LilyUPC", "Leelawadee", "Leelawadee UI", "Tahoma",
    "Microsoft Sans Serif", "TH Sarabun New", "TH SarabunPSK", "Calibri", "Cambria", "Aptos", "Aptos Display", "Arial",
    "Times New Roman", "Segoe UI", "Verdana", "Georgia", "Courier New",
];

/// The free fonts that may stand in (text faces; display and hand-written ones left out).
const FREE: &[&str] = &[
    "google-thai/sarabun/Sarabun-Regular.ttf", "NotoSansThai-Regular.ttf", "IBMPlexSansThai-Latin-Regular.ttf",
    "google-thai/taviraj/Taviraj-Regular.ttf", "google-thai/trirong/Trirong-Regular.ttf", "google-thai/pridi/Pridi-Regular.ttf",
    "google-thai/kanit/Kanit-Regular.ttf", "google-thai/prompt/Prompt-Regular.ttf", "google-thai/mitr/Mitr-Regular.ttf",
    "google-thai/niramit/Niramit-Regular.ttf", "google-thai/krub/Krub-Regular.ttf", "google-thai/koho/KoHo-Regular.ttf",
    "google-thai/k2d/K2D-Regular.ttf", "google-thai/athiti/Athiti-Regular.ttf", "google-thai/baijamjuree/BaiJamjuree-Regular.ttf",
    "google-thai/chakrapetch/ChakraPetch-Regular.ttf", "google-thai/thasadith/Thasadith-Regular.ttf", "google-thai/fahkwang/Fahkwang-Regular.ttf",
    // as wide as Microsoft's, letter by letter (office/: OFL)
    "office/carlito/Carlito-Regular.ttf", "office/caladea/Caladea-Regular.ttf", "office/liberation/LiberationSans-Regular.ttf",
    "office/liberation/LiberationSerif-Regular.ttf", "office/liberation/LiberationMono-Regular.ttf",
];

/// The regular faces of the fonts in `dirs` (not in folders under them), by family: name ID 16,
/// else 1; a face is regular when its name ID 2 is "Regular".
fn regular_faces_in(dirs: &[String]) -> Vec<(String, Font)> {
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            eprintln!("{dir}: cannot be read, left out");
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext != "ttf" && ext != "otf" {
                continue;
            }
            let Some(f) = std::fs::read(&p).ok().and_then(|d| Font::parse(d).ok()) else { continue };
            if f.name(2).is_some_and(|n| n.eq_ignore_ascii_case("Regular")) {
                if let Some(fam) = f.name(16).or_else(|| f.name(1)) {
                    out.push((fam, f));
                }
            }
        }
    }
    out
}

/// The advance of `c` in ems; `None` when the font has no glyph for it.
fn em(f: &Font, c: char) -> Option<f32> {
    let g = f.glyph(c);
    (g != 0).then(|| f.advance(g) as f32 / f.units_per_em.max(16) as f32)
}

fn main() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let free: Vec<(String, Font)> = FREE
        .iter()
        .filter_map(|p| {
            let f = Font::parse(std::fs::read(assets.join(p)).ok()?).ok()?;
            Some((f.name(16).or_else(|| f.name(1))?, f))
        })
        .collect();
    let faces = installed_faces();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut elsewhere = regular_faces_in(&args);
    println!("// Written by `cargo run -p phai-font --example substitutes` (examples/substitutes.rs) from the fonts");
    println!("// installed where it ran: numbers only. Do not edit by hand: run it again.");
    println!("pub(crate) const TABLE: &[Substitute] = &[");
    for &name in MISSING {
        let m = match find_face(&faces, name, false, false).filter(|f| f.family.eq_ignore_ascii_case(name) && !f.italic && f.weight < 600) {
            Some(face) => match std::fs::read(&face.path).ok().and_then(|d| Font::parse_index(d, face.index).ok()) {
                Some(m) => m,
                None => continue,
            },
            None => match elsewhere.iter().position(|(fam, _)| fam.eq_ignore_ascii_case(name)) {
                Some(i) => elsewhere.swap_remove(i).1,
                None => {
                    eprintln!("{name}: not installed here nor in the folders given, left out");
                    continue;
                }
            },
        };
        let thai = m.has('ก');
        let samples: Vec<(&str, f32)> = if thai { vec![(THAI, 3.0), (LATIN, 1.0), (DIGITS, 1.0)] } else { vec![(LATIN, 1.0), (DIGITS, 1.0)] };
        // each character with its weight, those the missing font draws with an advance
        let mut weights: Vec<(char, f32)> = Vec::new();
        for (sample, wt) in &samples {
            for c in sample.chars() {
                if em(&m, c).is_some_and(|w| w > 0.0) {
                    match weights.iter_mut().find(|(x, _)| *x == c) {
                        Some((_, w)) => *w += wt,
                        None => weights.push((c, *wt)),
                    }
                }
            }
        }
        let mut rows: Vec<(String, f32, f32)> = Vec::new();
        'free: for (fam, f) in &free {
            let mut logs = Vec::new();
            for &(c, wt) in &weights {
                match (em(&m, c), em(f, c)) {
                    (Some(a), Some(b)) if b > 0.0 => logs.push(((a / b).ln(), wt)),
                    _ => continue 'free,
                }
            }
            let total: f32 = logs.iter().map(|l| l.1).sum();
            let mean = logs.iter().map(|(l, w)| l * w).sum::<f32>() / total;
            let miss = (logs.iter().map(|(l, w)| (l - mean).powi(2) * w).sum::<f32>() / total).sqrt();
            rows.push((fam.clone(), mean.exp(), miss));
        }
        rows.sort_by(|a, b| a.2.total_cmp(&b.2));
        let lm = m.line_metrics();
        let list: Vec<String> = rows.iter().take(6).map(|(f, s, miss)| format!("StandIn {{ family: {f:?}, scale: {s:.4}, miss: {miss:.4} }}")).collect();
        println!(
            "    Substitute {{ missing: {name:?}, thai: {thai}, line: LineMetrics {{ ascent: {:.4}, descent: {:.4}, gap: {:.4} }}, stand_ins: &[{}] }},",
            lm.ascent,
            lm.descent,
            lm.gap,
            list.join(", ")
        );
    }
    println!("];");
}
