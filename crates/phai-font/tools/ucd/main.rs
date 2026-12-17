use icu_properties::props::*;
use icu_properties::{CodePointMapData, CodePointSetData, PropertyNamesShort};
use std::fmt::Write;

fn runs<F: Fn(u32) -> String>(f: F) -> Vec<(u32, String)> {
    let mut v: Vec<(u32, String)> = Vec::new();
    for c in 0..=0x10FFFFu32 {
        let s = f(c);
        if v.last().map(|l| &l.1) != Some(&s) {
            v.push((c, s));
        }
    }
    v
}

fn main() {
    let lb = CodePointMapData::<LineBreak>::new();
    let lbn = PropertyNamesShort::<LineBreak>::new();
    let gcb = CodePointMapData::<GraphemeClusterBreak>::new();
    let gcbn = PropertyNamesShort::<GraphemeClusterBreak>::new();
    let ea = CodePointMapData::<EastAsianWidth>::new();
    let ean = PropertyNamesShort::<EastAsianWidth>::new();
    let gc = CodePointMapData::<GeneralCategory>::new();
    let gcn = PropertyNamesShort::<GeneralCategory>::new();
    let incb = CodePointMapData::<IndicConjunctBreak>::new();
    let incbn = PropertyNamesShort::<IndicConjunctBreak>::new();
    let sc = CodePointMapData::<Script>::new();
    let scn = PropertyNamesShort::<Script>::new();
    let ep = CodePointSetData::new::<ExtendedPictographic>();
    let di = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    let mir = CodePointMapData::<icu_properties::props::BidiMirroringGlyph>::new();
    let mode = std::env::args().nth(1).unwrap();
    let mut out = String::new();
    let name = |o: Option<&str>| o.unwrap_or("?").to_string();
    match mode.as_str() {
        "lb" => for (c, s) in runs(|c| name(lbn.get(lb.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); },
        "gcb" => for (c, s) in runs(|c| name(gcbn.get(gcb.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); },
        "ea" => for (c, s) in runs(|c| name(ean.get(ea.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); },
        "gc" => for (c, s) in runs(|c| name(gcn.get(gc.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); },
        "incb" => for (c, s) in runs(|c| name(incbn.get(incb.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); },
        "sc" => for (c, s) in runs(|c| name(scn.get(sc.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); },
        "ep" => for (c, s) in runs(|c| (ep.contains32(c) as u8).to_string()) { writeln!(out, "{c:X} {s}").unwrap(); },
        "di" => for (c, s) in runs(|c| (di.contains32(c) as u8).to_string()) { writeln!(out, "{c:X} {s}").unwrap(); },
        "mir" => for c in 0..=0x10FFFFu32 { let m = mir.get32(c); if let Some(g) = m.mirroring_glyph { writeln!(out, "{c:X} {:X}", g as u32).unwrap(); } },
        "jt" => { let m = CodePointMapData::<JoiningType>::new(); let n = PropertyNamesShort::<JoiningType>::new(); for (c, s) in runs(|c| name(n.get(m.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); } },
        "jg" => { let m = CodePointMapData::<JoiningGroup>::new(); let n = PropertyNamesShort::<JoiningGroup>::new(); for (c, s) in runs(|c| name(n.get(m.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); } },
        "insc" => { let m = CodePointMapData::<IndicSyllabicCategory>::new(); let n = PropertyNamesShort::<IndicSyllabicCategory>::new(); for (c, s) in runs(|c| name(n.get(m.get32(c)))) { writeln!(out, "{c:X} {s}").unwrap(); } },
        "ccc" => { let m = CodePointMapData::<CanonicalCombiningClass>::new(); for (c, s) in runs(|c| m.get32(c).to_icu4c_value().to_string()) { writeln!(out, "{c:X} {s}").unwrap(); } },
        "dec" => {
            use icu_normalizer::properties::{CanonicalDecompositionBorrowed, CanonicalCompositionBorrowed, Decomposed};
            let d = CanonicalDecompositionBorrowed::new();
            let k = CanonicalCompositionBorrowed::new();
            for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
                if ('\u{AC00}'..='\u{D7A3}').contains(&c) { continue; }
                match d.decompose(c) {
                    Decomposed::Default => {}
                    Decomposed::Singleton(a) => writeln!(out, "{:X} {:X} 0 0", c as u32, a as u32).unwrap(),
                    Decomposed::Expansion(a, b) => writeln!(out, "{:X} {:X} {:X} {}", c as u32, a as u32, b as u32, (k.compose(a, b) == Some(c)) as u8).unwrap(),
                }
            }
        }
        _ => panic!(),
    }
    print!("{out}");
}
