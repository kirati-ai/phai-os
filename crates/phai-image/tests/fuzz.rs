//! Inputs phai-fuzz found that once panicked the readers (tests/fuzz/): each must now give an
//! error or a picture, never a panic.

#[test]
fn jpeg_found_by_fuzzing() {
    for name in ["jpeg-two-frames.jpg", "jpeg-short-scan.jpg", "jpeg-huge-frame.jpg", "jpeg-scan-past-63.jpg"] {
        let b = std::fs::read(format!("{}/tests/fuzz/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(phai_image::jpeg::decode(&b).is_err(), "{name}");
    }
}
