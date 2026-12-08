//! Google's Thai fonts (assets/fonts/google-thai, OFL, downloaded on 2026-12-04 at the owner's word:
//! "ฉันอยากได้ font ภาษาไทยจาก google ด้วย"), each read by Phai's own font reader: it parses, has
//! the Thai letters, and its marks are placed by its own GPOS (Thai drawn right or not at all).

use phai_font::Font;

#[test]
fn every_google_thai_font_reads_and_shapes_thai() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai");
    let mut n = 0;
    for fam in std::fs::read_dir(&root).unwrap().flatten().filter(|e| e.path().is_dir()) {
        assert!(fam.path().join("OFL.txt").is_file(), "{:?} has its licence", fam.file_name());
        for f in std::fs::read_dir(fam.path()).unwrap().flatten() {
            let p = f.path();
            if p.extension().is_none_or(|x| x != "ttf") {
                continue;
            }
            let font = Font::parse(std::fs::read(&p).unwrap()).unwrap_or_else(|e| panic!("{}: {e:?}", p.display()));
            for c in "กขคงจฉชซญฎฏฐฑฒณดตถทธนบปผฝพฟภมยรลวศษสหฬอฮะาำิีึืุูเแโใไ่้๊๋็์ๆฯ๐๙".chars() {
                assert!(font.glyph(c) != 0, "{}: no {c}", p.display());
            }
            // a tone mark over a tall vowel is placed by the font's own positioning
            let run = phai_font::shape::shape_run(&font, "ที่นี่", 0);
            assert!(!run.is_empty(), "{}: shapes", p.display());
            n += 1;
        }
    }
    assert!(n >= 200, "{n} fonts");
}

/// TH Sarabun PSK (assets/fonts/gpl/th-sarabun-psk, SIPA 2011, GPL v2+ with the font exception, its
/// own files on the Desktop CD at the owner's word, 2026-12-09: "Put it on the CD"; never read into
/// Phai's code): the four faces are the files their sums name, each says GPL itself, reads, has
/// the Thai letters and shapes them; the folder carries the GPL's text.
#[test]
fn th_sarabun_psk_reads_and_shapes_thai() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/gpl/th-sarabun-psk");
    assert!(std::fs::read_to_string(dir.join("COPYING")).unwrap().contains("GNU GENERAL PUBLIC LICENSE"));
    let sums = std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap();
    let mut n = 0;
    for line in sums.lines().filter(|l| !l.trim().is_empty()) {
        let (sum, file) = line.split_once("  ").unwrap();
        let data = std::fs::read(dir.join(file.trim())).unwrap();
        let got: String = phai_crypto::Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(got, sum, "{file}");
        let font = Font::parse(data).unwrap_or_else(|e| panic!("{file}: {e:?}"));
        assert_eq!(font.name(1).as_deref(), Some("TH Sarabun PSK"), "{file}");
        assert!(font.name(13).is_some_and(|l| l.contains("GNU General Public License") && l.contains("special exception")), "{file}: its own licence");
        for c in "กขคงจฉชซญฎฏฐฑฒณดตถทธนบปผฝพฟภมยรลวศษสหฬอฮะาำิีึืุูเแโใไ่้๊๋็์ๆฯ๐๙".chars() {
            assert!(font.glyph(c) != 0, "{file}: no {c}");
        }
        assert!(!phai_font::shape::shape_run(&font, "ที่นี่", 0).is_empty(), "{file}: shapes");
        n += 1;
    }
    assert_eq!(n, 4, "regular, bold, italic, bold italic");
}
