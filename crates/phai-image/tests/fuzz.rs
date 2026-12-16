//! Inputs phai-fuzz found that once panicked the readers (tests/fuzz/): each must now give an
//! error or a picture, never a panic.

#[test]
fn jpeg_found_by_fuzzing() {
    for name in ["jpeg-two-frames.jpg", "jpeg-short-scan.jpg", "jpeg-huge-frame.jpg", "jpeg-scan-past-63.jpg"] {
        let b = std::fs::read(format!("{}/tests/fuzz/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(phai_image::jpeg::decode(&b).is_err(), "{name}");
    }
}

/// A Huffman table whose DC sizes are past 16 (T.81 allows 11 for 8-bit samples) once shifted
/// past 32 bits and panicked (found by tests/odd.rs): now its bits give 0.
#[test]
fn jpeg_dc_size_past_16() {
    for name in ["gray.jpg", "progressive.jpg", "q90_420.jpg"] {
        let mut b = std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut at = 2;
        while at + 4 < b.len() && b[at] == 0xFF && b[at + 1] != 0xDA {
            let len = u16::from_be_bytes([b[at + 2], b[at + 3]]) as usize;
            if b[at + 1] == 0xC4 {
                // every table's values made 200
                let mut i = at + 4;
                while i + 17 <= at + 2 + len {
                    let n: usize = b[i + 1..i + 17].iter().map(|c| *c as usize).sum();
                    b[i + 17..i + 17 + n].fill(200);
                    i += 17 + n;
                }
            }
            at += 2 + len;
        }
        let _ = phai_image::jpeg::decode(&b);
    }
}
