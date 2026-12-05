//! Fonts phai-fuzz found that once made shaping run for ever (tests/fuzz/; Noto Sans Thai, OFL,
//! with bytes changed): shaping must now end, and quickly.

#[test]
fn shaping_ends_on_broken_lookups() {
    for name in ["gsub-without-end.ttf", "gpos-features-repeated.ttf"] {
        let b = std::fs::read(format!("{}/tests/fuzz/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let t = std::time::Instant::now();
        if let Ok(f) = phai_font::Font::parse(b) {
            let _ = phai_font::shape::layout(&[&f], "ไผ่ที่นี่ ก้ำ Phai", 16.0);
        }
        // a debug build: seconds before the fix, milliseconds after
        assert!(t.elapsed().as_secs_f64() < 2.0, "{name}: {:?}", t.elapsed());
    }
}
