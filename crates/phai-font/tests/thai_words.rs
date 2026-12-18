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
        // a font of the machine's (an absolute path) may be missing: its words are skipped
        // "FILE|AAAA>BBBB|...": the font with its bytes AAAA made BBBB (a script tag hidden, to reach the
        // old Indic specification in a font made for both; a table hidden, as GSUB and morx)
        // "FILE@wght=700,opsz=8": a variable font's instance
        // "FILE!liga=0,dlig": features asked
        // "FILE~ug": the run's language (BCP 47), as a page's lang gives it
        let (path, lang) = path.split_once('~').unwrap_or((path, ""));
        let language = phai_font::shaper::language_tag(lang);
        let (path, feats) = path.split_once('!').unwrap_or((path, ""));
        let feats: Vec<([u8; 4], u32)> = feats
            .split(',')
            .filter(|v| !v.is_empty())
            .map(|v| {
                let (t, x) = v.split_once('=').unwrap_or((v, "1"));
                (t.as_bytes().try_into().unwrap(), x.parse().unwrap())
            })
            .collect();
        let (path, vars) = path.split_once('@').unwrap_or((path, ""));
        let vars: Vec<([u8; 4], f32)> = vars
            .split(',')
            .filter(|v| !v.is_empty())
            .map(|v| {
                let (t, x) = v.split_once('=').unwrap();
                (t.as_bytes().try_into().unwrap(), x.parse().unwrap())
            })
            .collect();
        let mut parts = path.split('|');
        let path = parts.next().unwrap();
        let swaps: Vec<(&str, &str)> = parts.map(|w| w.split_once('>').unwrap()).collect();
        // "FILE#N": the N-th font of a collection
        let (path, index) = match path.split_once('#') {
            Some((p, n)) => (p, n.parse().unwrap()),
            None => (path, 0),
        };
        let Ok(bytes) = std::fs::read(dir.join("../../assets/fonts").join(path)) else {
            assert!(std::path::Path::new(path).is_absolute(), "{path} missing");
            eprintln!("skipped: {path} is not on this machine");
            continue;
        };
        let mut bytes = bytes;
        for &(from, to) in &swaps {
            for i in 0..bytes.len().saturating_sub(3) {
                if &bytes[i..i + 4] == from.as_bytes() {
                    bytes[i..i + 4].copy_from_slice(to.as_bytes());
                }
            }
        }
        let mut font = Font::parse_index(bytes, index).unwrap();
        font.set_variations(&vars);
        let want = std::fs::read_to_string(dir.join("tests").join(dir_name).join(format!("{name}.hb.txt"))).unwrap();
        for line in want.lines() {
            let (w, glyphs) = line.split_once('\t').unwrap();
            words += 1;
            let got = shape(&font, w, &ShapeOptions { direction, features: &feats, language, ..Default::default() })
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

/// Arabic, Persian and Urdu right to left (tests/arabic-words): joining forms, LAM-ALEF, harakat and
/// shadda on their letters, Quranic marks, modifier marks (UAX #53), cursive attachment, TATWEEL, ZWJ and
/// ZWNJ; Mongolian (left to right, its variation selectors) and N'Ko and Adlam (Windows' Mongolian Baiti and
/// Ebrima). Scheherazade (SIL, OFL) is kept in
/// tests/fonts; Windows' Arial, Times New Roman, Tahoma, Segoe UI and Microsoft Uighur are used when the
/// machine has them.
#[test]
fn arabic_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "arabic-words",
        &[
            ("Scheherazade-Regular", "../../crates/phai-font/tests/fonts/scheherazade/Scheherazade-Regular.ttf", RightToLeft),
            ("arial", "C:/Windows/Fonts/arial.ttf", RightToLeft),
            ("times", "C:/Windows/Fonts/times.ttf", RightToLeft),
            ("tahoma", "C:/Windows/Fonts/tahoma.ttf", RightToLeft),
            ("segoeui", "C:/Windows/Fonts/segoeui.ttf", RightToLeft),
            ("monbaiti", "C:/Windows/Fonts/monbaiti.ttf", LeftToRight),
            ("ebrima", "C:/Windows/Fonts/ebrima.ttf", RightToLeft),
            // Microsoft Uighur: a mark on a mark is looked for back to its own letter, no further (its
            // mark-to-mark lookup ignores bases); in Uyghur (ug) its local forms
            ("msuighur", "C:/Windows/Fonts/MSUIGHUR.TTF", RightToLeft),
            ("msuighur-ug", "C:/Windows/Fonts/MSUIGHUR.TTF~ug", RightToLeft),
        ],
    );
    assert!(words >= 44, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

/// Indic scripts (tests/indic-words) against HarfRust: conjuncts, reph, half forms, nukta, the left
/// matra, ZWJ and ZWNJ, broken clusters with their dotted circle, look-alike vowels. Noto Sans
/// Devanagari is in tests/fonts, read twice: as it is (the second specification, dev2) and with dev2 hidden
/// (the first, deva); Windows' Nirmala UI is used when the machine has it, for all nine scripts and 900
/// random sequences of their characters.
#[test]
fn indic_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "indic-words",
        &[
            ("NotoSansDevanagari-Regular", "../../crates/phai-font/tests/fonts/noto-devanagari/NotoSansDevanagari-Regular.ttf", LeftToRight),
            ("NotoSansDevanagari-old", "../../crates/phai-font/tests/fonts/noto-devanagari/NotoSansDevanagari-Regular.ttf|dev2>dxv2", LeftToRight),
            ("Nirmala", "C:/Windows/Fonts/Nirmala.ttc#0", LeftToRight),
            ("Nirmala-others", "C:/Windows/Fonts/Nirmala.ttc#0", LeftToRight),
            ("Nirmala-random", "C:/Windows/Fonts/Nirmala.ttc#0", LeftToRight),
        ],
    );
    assert!(words >= 164, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

/// Khmer (tests/khmer-words) against HarfRust: COENG subscripts, COENG RO moved to the left, pre-base and
/// split vowels, ROBAT, register shifters, broken clusters with their dotted circle, and 300 random
/// sequences of Khmer characters. Windows' Leelawadee UI, when the machine has it.
#[test]
fn khmer_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare("khmer-words", &[("LeelawUI", "C:/Windows/Fonts/LeelawUI.ttf", LeftToRight), ("LeelawUI-random", "C:/Windows/Fonts/LeelawUI.ttf", LeftToRight)]);
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

/// Myanmar (tests/myanmar-words) against HarfRust: medials, kinzi, the pre-base vowel, asat, stacked
/// consonants, Mon and Shan letters and tones, broken clusters, and 300 random sequences of Myanmar
/// characters. Windows' Myanmar Text (a `mym2` font), when the machine has it.
#[test]
fn myanmar_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare("myanmar-words", &[("mmrtext", "C:/Windows/Fonts/mmrtext.ttf", LeftToRight), ("mmrtext-random", "C:/Windows/Fonts/mmrtext.ttf", LeftToRight)]);
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

/// Lao (tests/lao-words) against HarfRust: vowels above and below, tone marks, SARA AM split after them, the
/// ligature-like digraphs, Pali letters. Windows' Leelawadee UI, when the machine has it.
#[test]
fn lao_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare("lao-words", &[("LeelawUI", "C:/Windows/Fonts/LeelawUI.ttf", LeftToRight)]);
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

/// Thai in a font with no Thai GSUB (tests/thai-pua-words): TH Sarabun PSK, the font of Thai government
/// documents, shapes Thai by Apple's `morx` (its shifted tone marks, tail-less letters); with that hidden
/// too, by Windows' private-use glyphs chosen by the shaper (Microsoft's "Developing OpenType Fonts for
/// Thai Script", the PUA table). Against HarfRust.
#[test]
fn thai_without_gsub_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "thai-pua-words",
        &[
            ("THSarabunPSK-Regular", "gpl/th-sarabun-psk/THSarabunPSK-Regular.ttf", LeftToRight),
            ("THSarabunPSK-Bold", "gpl/th-sarabun-psk/THSarabunPSK-Bold.ttf", LeftToRight),
            // the same with neither GSUB nor morx: the shaper's private-use forms alone
            ("THSarabunPSK-Regular-pua", "gpl/th-sarabun-psk/THSarabunPSK-Regular.ttf|GSUB>XSUB|morx>xorx", LeftToRight),
            ("THSarabunPSK-Bold-pua", "gpl/th-sarabun-psk/THSarabunPSK-Bold.ttf|GSUB>XSUB|morx>xorx", LeftToRight),
        ],
    );
    assert!(words >= 500, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// A variable font top to bottom (tests/var-vertical, fonts made by its make.py): advances down by
/// `VVAR`, origins by `VORG` and `VVAR`'s delta, at five instances of a CFF2 font and across too; the
/// glyf one at its default (origins from the top phantom point). Against HarfRust.
#[test]
fn variable_vertical_matches_the_reference() {
    use phai_font::shaper::{can_shape, can_shape_with, Direction::*};
    let at = |w: u32, ttb| {
        let name: &'static str = Box::leak(if ttb { format!("cff2-{w}") } else { format!("cff2-ltr-{w}") }.into_boxed_str());
        let path: &'static str = Box::leak(format!("../../crates/phai-font/tests/var-vertical/VarVert-CFF2.otf@wght={w}").into_boxed_str());
        (name, path, if ttb { TopToBottom } else { LeftToRight })
    };
    let mut fixtures: Vec<_> = [400, 433, 550, 617, 700].iter().flat_map(|&w| [at(w, true), at(w, false)]).collect();
    fixtures.push(("glyf-default", "../../crates/phai-font/tests/var-vertical/VarVert-glyf.ttf", TopToBottom));
    let (words, bad) = compare("var-vertical", &fixtures);
    assert!(words >= 66, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
    // can_shape: yes for the CFF2 font's instances top to bottom; not yet for the glyf one's (gvar's
    // phantom points), yes at its default
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/var-vertical");
    let ttb = ShapeOptions { script: Some(*b"Latn"), direction: TopToBottom, ..Default::default() };
    let mut cff2 = Font::parse(std::fs::read(dir.join("VarVert-CFF2.otf")).unwrap()).unwrap();
    cff2.set_variations(&[(*b"wght", 600.0)]);
    assert!(can_shape_with(&cff2, &ttb));
    let mut glyf = Font::parse(std::fs::read(dir.join("VarVert-glyf.ttf")).unwrap()).unwrap();
    assert!(can_shape_with(&glyf, &ttb));
    glyf.set_variations(&[(*b"wght", 600.0)]);
    assert!(!can_shape_with(&glyf, &ttb) && can_shape(&glyf, *b"Latn"));
}

/// Features asked of a font shaped by `morx` (tests/morx-feature-words): TH Sarabun PSK's `feat` has
/// Ligatures, its chains a setting to turn them off (ฤๅ, fi, ffi); `liga` off, on, both (the first asked
/// kept, as HarfBuzz), and tags its `feat` has no type for. Against HarfRust.
#[test]
fn morx_features_match_the_reference() {
    use phai_font::shaper::Direction::*;
    let psk = "gpl/th-sarabun-psk/THSarabunPSK";
    let (words, bad) = compare(
        "morx-feature-words",
        &[
            ("regular-liga0", &format!("{psk}-Regular.ttf!liga=0"), LeftToRight),
            ("bold-liga0", &format!("{psk}-Bold.ttf!liga=0"), LeftToRight),
            ("regular-liga01", &format!("{psk}-Regular.ttf!liga=0,liga=1"), LeftToRight),
            ("regular-other", &format!("{psk}-Regular.ttf!dlig,smcp,aalt=2,c2sc,clig=0,kern=0"), LeftToRight),
            ("italic-liga1", &format!("{psk}-Italic.ttf!liga=1"), LeftToRight),
        ]
        .iter()
        .map(|(n, p, d)| (*n, p.as_str(), *d))
        .collect::<Vec<_>>(),
    );
    assert!(words >= 600, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// Spaces and a hyphen the font lacks (tests/space-words, from WPT css-text's failing tests): U+2000-200A,
/// 202F, 205F and 3000 drawn with the space glyph at their own widths (an em's fraction, a digit's, a
/// full stop's, half a space), U+2011 with U+2010's glyph, as HarfBuzz; across and top to bottom.
/// Against HarfRust.
#[test]
fn spaces_the_font_lacks_match_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "space-words",
        &[
            ("noto", "NotoSansThai-Regular.ttf", LeftToRight),
            ("noto-ttb", "NotoSansThai-Regular.ttf", TopToBottom),
            ("leelawui", "C:/Windows/Fonts/LeelawUI.ttf", LeftToRight),
            ("arial", "C:/Windows/Fonts/arial.ttf", LeftToRight),
        ],
    );
    assert!(words >= 100, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// Thai top to bottom (tests/thai-vertical-words, ด4's words): each glyph from its vertical origin, and a
/// mark from the origin of the glyph it sits on (a tone mark on a vowel on a letter: the letter's), as
/// HarfBuzz. In six fonts, one variable. Against HarfRust.
#[test]
fn thai_top_to_bottom_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "thai-vertical-words",
        &[
            ("noto", "NotoSansThai-Regular.ttf", TopToBottom),
            ("sarabun", "google-thai/sarabun/Sarabun-Regular.ttf", TopToBottom),
            ("kanit", "google-thai/kanit/Kanit-Regular.ttf", TopToBottom),
            ("notoserif", "google-thai/notoserifthai/NotoSerifThai[wdth,wght].ttf", TopToBottom),
            ("leelawui", "C:/Windows/Fonts/LeelawUI.ttf", TopToBottom),
            ("tahoma", "C:/Windows/Fonts/tahoma.ttf", TopToBottom),
        ],
    );
    assert!(words >= 4 * 80, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// Khmer with the features Servo asks (liga and clig on) and with ligatures turned off (CSS
/// font-variant-ligatures: none): HarfBuzz's Khmer shaper forces clig on and liga off over what is
/// asked (tests/khmer-feature-words, from WPT's letter-spacing-ligatures). Against HarfRust.
#[test]
fn khmer_features_asked_match_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "khmer-feature-words",
        &[
            ("leelawui-off", "C:/Windows/Fonts/LeelawUI.ttf!liga=0,clig=0,dlig=0,hlig=0,calt=0", LeftToRight),
            ("leelawui-servo", "C:/Windows/Fonts/LeelawUI.ttf!liga=1,clig=1", LeftToRight),
        ],
    );
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// Marks in fonts with no GPOS to place them (tests/mark-fallback-words): placed by their boxes as
/// HarfBuzz does (above, below, beside, stacked, on a ligature's component), by the default, Hebrew and
/// Arabic shapers; Thai's keeps them where the font draws them. Fonts with GPOS hidden (and once GDEF, so
/// the classes come from Unicode), and Ink Free, which has none. Against HarfRust.
#[test]
fn marks_without_gpos_match_the_reference() {
    use phai_font::shaper::Direction::*;
    let plex = "IBMPlexSansThai-Latin-Regular.ttf|GPOS>XPOS";
    let (words, bad) = compare(
        "mark-fallback-words",
        &[
            ("plex-latin", plex, LeftToRight),
            ("plex-thai", plex, LeftToRight),
            ("plex-nogdef-latin", "IBMPlexSansThai-Latin-Regular.ttf|GPOS>XPOS|GDEF>XDEF", LeftToRight),
            ("scheherazade-arabic", "../../crates/phai-font/tests/fonts/scheherazade/Scheherazade-Regular.ttf|GPOS>XPOS", RightToLeft),
            ("arial-latin", "C:/Windows/Fonts/arial.ttf|GPOS>XPOS", LeftToRight),
            ("arial-hebrew", "C:/Windows/Fonts/arial.ttf|GPOS>XPOS", RightToLeft),
            ("arial-arabic", "C:/Windows/Fonts/arial.ttf|GPOS>XPOS", RightToLeft),
            // with its GPOS: not made for Hebrew, so not used for it
            ("arial-gpos-hebrew", "C:/Windows/Fonts/arial.ttf", RightToLeft),
            ("inkfree-latin", "C:/Windows/Fonts/Inkfree.ttf", LeftToRight),
        ],
    );
    assert!(words >= 100, "{words}");
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// What `can_shape` says: yes for what matches the reference above, no for what is not written yet.
#[test]
fn can_shape_says_what_is_done() {
    use phai_font::shaper::{can_shape, can_shape_with, ShapeOptions};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let load = |p: &str| Font::parse(std::fs::read(dir.join(p)).unwrap()).unwrap();
    let noto = load("../../assets/fonts/NotoSansThai-Regular.ttf");
    let psk = load("../../assets/fonts/gpl/th-sarabun-psk/THSarabunPSK-Regular.ttf");
    let deva = load("tests/fonts/noto-devanagari/NotoSansDevanagari-Regular.ttf");
    for s in [b"Thai", b"Latn", b"Grek", b"Cyrl", b"Hebr", b"Arab", b"Hani", b"Laoo", b"Khmr", b"Mymr", b"Zyyy"] {
        assert!(can_shape(&noto, *s), "{}", String::from_utf8_lossy(s));
    }
    assert!(can_shape(&psk, *b"Thai"));
    assert!(can_shape(&deva, *b"Deva"));
    // a font made for no script in particular (DFLT): HarfBuzz's default shaper, done
    assert!(can_shape(&noto, *b"Tibt"));
    // the Universal Shaping Engine's scripts in a font not made for DFLT, and Hangul's shaper: done
    let mut bytes = std::fs::read(dir.join("../../assets/fonts/NotoSansThai-Regular.ttf")).unwrap();
    for i in 0..bytes.len() - 3 {
        if &bytes[i..i + 4] == b"GSUB" {
            bytes[i..i + 4].copy_from_slice(b"XSUB");
        }
    }
    let bare = Font::parse(bytes).unwrap();
    assert!(can_shape(&bare, *b"Tibt"));
    assert!(can_shape(&bare, *b"Java"));
    assert!(can_shape(&bare, *b"Thai"));
    assert!(can_shape(&noto, *b"Hang"));
    // a variable font's instance: yes with HVAR across the line; top to bottom not (its origins from gvar's outlines)
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/bahnschrift.ttf") {
        let mut bahn = Font::parse(bytes).unwrap();
        bahn.set_variations(&[(*b"wght", 700.0)]);
        assert!(!bahn.coords().is_empty());
        assert!(can_shape(&bahn, *b"Latn"));
        let ttb = ShapeOptions { script: Some(*b"Latn"), direction: phai_font::shaper::Direction::TopToBottom, ..Default::default() };
        assert!(!can_shape_with(&bahn, &ttb));
        bahn.set_variations(&[]);
        assert!(bahn.coords().is_empty() && can_shape_with(&bahn, &ttb));
    }
    // features asked of a morx font (by its feat) and of an OpenType font: yes
    let liga_off = [(*b"liga", 0)];
    assert!(can_shape_with(&psk, &ShapeOptions { script: Some(*b"Thai"), features: &liga_off, ..Default::default() }));
    assert!(can_shape_with(&noto, &ShapeOptions { script: Some(*b"Thai"), features: &liga_off, ..Default::default() }));
}

/// The Universal Shaping Engine (tests/use-words): Tibetan, Javanese, Mongolian, Phags-pa, N'Ko, Chakma,
/// Meetei Mayek, Brahmi, Kharoshthi and Egyptian hieroglyphs in
/// Windows' fonts for them, clusters of every shape the grammar knows (made from the categories, a few
/// of each) and real words. Against HarfRust; skipped where the fonts are missing.
#[test]
fn use_scripts_match_the_reference() {
    use phai_font::shaper::Direction::*;
    let (words, bad) = compare(
        "use-words",
        &[
            ("himalaya", "C:/Windows/Fonts/himalaya.ttf", LeftToRight),
            ("javatext", "C:/Windows/Fonts/javatext.ttf", LeftToRight),
            ("monbaiti", "C:/Windows/Fonts/monbaiti.ttf", LeftToRight),
            ("phagspa", "C:/Windows/Fonts/phagspa.ttf", LeftToRight),
            ("ebrima-nko", "C:/Windows/Fonts/ebrima.ttf", RightToLeft),
            ("nirmala-chakma", "C:/Windows/Fonts/Nirmala.ttc#0", LeftToRight),
            ("nirmala-meetei", "C:/Windows/Fonts/Nirmala.ttc#0", LeftToRight),
            ("seguihis-brahmi", "C:/Windows/Fonts/seguihis.ttf", LeftToRight),
            ("seguihis-kharoshthi", "C:/Windows/Fonts/seguihis.ttf", RightToLeft),
            ("seguihis-egyptian", "C:/Windows/Fonts/seguihis.ttf", LeftToRight),
        ],
    );
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// A variable font's instances (tests/var-words): Bahnschrift (wght, wdth), Segoe UI Variable (wght, opsz),
/// Sitka (opsz, wght) and Cascadia Code (wght, its feature variations), each at instances between and at
/// the axes' ends, Latin, Greek and Cyrillic with kerning, marks on anchors and ligatures. Advances by
/// HVAR, GPOS moved by GDEF's deltas, the feature tables the instance takes. Against HarfRust.
#[test]
fn variable_instances_match_the_reference() {
    use phai_font::shaper::Direction::LeftToRight as L;
    let (words, bad) = compare(
        "var-words",
        &[
            ("bahnschrift-default", "C:/Windows/Fonts/bahnschrift.ttf", L),
            ("bahnschrift-wght300", "C:/Windows/Fonts/bahnschrift.ttf@wght=300", L),
            ("bahnschrift-wght700", "C:/Windows/Fonts/bahnschrift.ttf@wght=700", L),
            ("bahnschrift-wght550-wdth80", "C:/Windows/Fonts/bahnschrift.ttf@wght=550,wdth=80", L),
            ("seguivar-wght350-opsz8", "C:/Windows/Fonts/SegUIVar.ttf@wght=350,opsz=8", L),
            ("seguivar-wght700-opsz36", "C:/Windows/Fonts/SegUIVar.ttf@wght=700,opsz=36", L),
            ("seguivar-wght612.5", "C:/Windows/Fonts/SegUIVar.ttf@wght=612.5", L),
            ("sitka-opsz27.5-wght700", "C:/Windows/Fonts/SitkaVF.ttf@opsz=27.5,wght=700", L),
            ("sitka-opsz6", "C:/Windows/Fonts/SitkaVF.ttf@opsz=6", L),
            ("cascadia-wght200", "C:/Windows/Fonts/CascadiaCode.ttf@wght=200", L),
            ("cascadia-wght700", "C:/Windows/Fonts/CascadiaCode.ttf@wght=700", L),
            ("cascadia-wght457", "C:/Windows/Fonts/CascadiaCode.ttf@wght=457", L),
        ],
    );
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// Hangul's shaper (tests/hangul-words): modern and old Hangul in Malgun Gothic (regular, bold, top to
/// bottom, GSUB hidden) and in Arial (no Korean): syllables composed from jamo and split into them, an
/// LV syllable with a trailing consonant, old jamo for `ljmo`/`vjmo`/`tjmo`, tone marks before their
/// syllable or on a dotted circle, fillers, marks on syllables. Against HarfRust.
#[test]
fn hangul_matches_the_reference() {
    use phai_font::shaper::Direction::*;
    let nogsub = "C:/Windows/Fonts/malgun.ttf|GSUB>XSUB";
    let (words, bad) = compare(
        "hangul-words",
        &[
            ("malgun", "C:/Windows/Fonts/malgun.ttf", LeftToRight),
            ("malgunbd", "C:/Windows/Fonts/malgunbd.ttf", LeftToRight),
            ("malgun-ttb", "C:/Windows/Fonts/malgun.ttf", TopToBottom),
            ("malgun-nogsub", nogsub, LeftToRight),
            ("arial", "C:/Windows/Fonts/arial.ttf", LeftToRight),
            ("arial-ttb", "C:/Windows/Fonts/arial.ttf", TopToBottom),
        ],
    );
    assert!(bad.is_empty(), "{} of {words} differ:\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}

/// `shape_into` gives what `shape` gives, into a vector reused from run to run (emptied first, whatever
/// it held), and nothing for no text.
#[test]
fn shape_into_a_reused_vector_matches_shape() {
    use phai_font::shaper::shape_into;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let font = Font::parse(std::fs::read(dir.join("../../assets/fonts/NotoSansThai-Regular.ttf")).unwrap()).unwrap();
    let words = std::fs::read_to_string(dir.join("tests/thai-words/words.txt")).unwrap();
    let mut out = Vec::new();
    let o = ShapeOptions::default();
    for w in words.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).chain(["", "ภาษาไทย ภาษาไทย ภาษาไทย"]) {
        shape_into(&font, w, &o, &mut out);
        assert_eq!(out, shape(&font, w, &o), "{w}");
    }
}
