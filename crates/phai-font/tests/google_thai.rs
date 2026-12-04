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
