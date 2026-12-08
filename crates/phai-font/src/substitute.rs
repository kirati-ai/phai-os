//! The free font that stands in for one a document names but the machine lacks (Microsoft's
//! Cordia New, Angsana New, Tahoma, Calibri...: never passed on with Phai, docs of Phai Office
//! rules section 6), chosen so the document's lines move as little as possible: the free font whose
//! letters, drawn at [`StandIn::scale`] times the size, are nearest in width to the missing font's,
//! letter by letter, and the missing font's own line height ([`Substitute::line`]), so its lines are
//! as tall as Word sets them. Lifted for Phai Office (ใบไผ่, 2026-12-08).
//!
//! The table is measured, not guessed: `cargo run -p phai-font --example substitutes` (on a machine
//! that has the missing fonts) writes `substitutes_table.rs`: numbers only, no part of their fonts.
//! A missing font not in the table has no stand-in here (the caller's own fallback draws it).

use crate::LineMetrics;

/// One free font that may stand in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StandIn {
    /// Its family (as installed, or as a program brings it: phai-os's free fonts).
    pub family: &'static str,
    /// The size it is drawn at, over the size the document asks: its letters as wide as the
    /// missing font's.
    pub scale: f32,
    /// How far its letters' widths are from the missing font's once scaled (the weighted spread
    /// of their logarithms; 0 is every letter as wide).
    pub miss: f32,
}

/// A missing font: its line metrics (as Word sets a line of it) and its stand-ins, nearest first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Substitute {
    pub missing: &'static str,
    /// Whether it draws Thai (measured on Thai first) or only Latin.
    pub thai: bool,
    pub line: LineMetrics,
    pub stand_ins: &'static [StandIn],
}

include!("substitutes_table.rs");

/// The entry for a missing family (case not minded), `None` when the table has none.
pub fn substitute(missing: &str) -> Option<&'static Substitute> {
    let missing = missing.trim();
    TABLE.iter().find(|s| s.missing.eq_ignore_ascii_case(missing))
}

/// The nearest stand-in for `missing` that `available` says is there (installed or given), with
/// the missing font's line metrics.
pub fn stand_in(missing: &str, available: impl Fn(&str) -> bool) -> Option<(StandIn, LineMetrics)> {
    let s = substitute(missing)?;
    s.stand_ins.iter().find(|c| available(c.family)).map(|c| (*c, s.line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_whole_and_sarabun_stands_in_for_word_s_thai_fonts() {
        assert!(TABLE.len() >= 20);
        for s in TABLE {
            assert!(s.line.ascent > 0.5 && s.line.descent > 0.1 && s.line.height() < 2.0, "{}", s.missing);
            assert!(s.stand_ins.windows(2).all(|w| w[0].miss <= w[1].miss), "{}: nearest first", s.missing);
            assert!(s.stand_ins.iter().all(|c| (0.3..2.0).contains(&c.scale) && c.miss >= 0.0), "{}", s.missing);
        }
        // Word's Thai body and heading fonts: Sarabun (which every Phai program can bring) nearest,
        // drawn about two thirds the size (Cordia New's letters are narrow)
        for name in ["Cordia New", "angsana new", " Browallia New "] {
            let (c, line) = stand_in(name, |_| true).unwrap();
            assert_eq!(c.family, "Sarabun", "{name}");
            assert!((0.6..0.75).contains(&c.scale), "{name}: {}", c.scale);
            assert_eq!(line, substitute(name).unwrap().line);
        }
        // only what is there: the next one
        let (c, _) = stand_in("Cordia New", |f| f != "Sarabun").unwrap();
        assert_ne!(c.family, "Sarabun");
        assert!(stand_in("Cordia New", |_| false).is_none());
        assert!(substitute("No Such Font").is_none() && substitute("").is_none());
    }

    /// The fonts as wide as Microsoft's (assets/fonts/office, OFL): each file is the one its
    /// SHA256SUMS line names and reads with its own family; Arial, Times New Roman, Courier New
    /// and Calibri each have theirs first, at their own size, every letter as wide (miss 0).
    #[test]
    fn microsoft_s_widths_have_their_free_fonts() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/office");
        let sums = std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap();
        let mut n = 0;
        for line in sums.lines().filter(|l| !l.trim().is_empty()) {
            let (sum, file) = line.split_once("  ").unwrap();
            let data = std::fs::read(dir.join(file.trim())).unwrap();
            let got: String = phai_crypto::Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(got, sum, "{file}");
            let f = crate::Font::parse(data).unwrap();
            let fam = f.name(16).or_else(|| f.name(1)).unwrap();
            assert!(["Carlito", "Caladea", "Liberation Sans", "Liberation Serif", "Liberation Mono"].contains(&fam.as_str()), "{file}: {fam}");
            assert!(f.has('A') && f.has('0') && !f.has('ก'), "{file}");
            n += 1;
        }
        assert_eq!(n, 20, "four faces of five families");
        for (missing, free) in [("Arial", "Liberation Sans"), ("Times New Roman", "Liberation Serif"), ("Courier New", "Liberation Mono"), ("Calibri", "Carlito")] {
            let (c, _) = stand_in(missing, |_| true).unwrap();
            assert_eq!(c.family, free, "{missing}");
            assert!((c.scale - 1.0).abs() < 1e-3 && c.miss < 1e-3, "{missing}: {c:?}");
        }
    }

    /// The table measured again from the fonts installed here, when they are: the same numbers
    /// (a font updated by Windows would show here).
    #[test]
    fn the_table_is_what_the_fonts_installed_here_measure() {
        let faces = crate::system::installed_faces();
        let Some(f) = crate::system::find_face(&faces, "Cordia New", false, false).filter(|f| f.family.eq_ignore_ascii_case("Cordia New")) else {
            return eprintln!("skipped: Cordia New is not installed here");
        };
        let font = crate::Font::parse_index(std::fs::read(&f.path).unwrap(), f.index).unwrap();
        let m = font.line_metrics();
        let t = substitute("Cordia New").unwrap().line;
        assert!((m.ascent - t.ascent).abs() < 1e-3 && (m.descent - t.descent).abs() < 1e-3 && (m.gap - t.gap).abs() < 1e-3, "{m:?} against {t:?}");
    }
}
