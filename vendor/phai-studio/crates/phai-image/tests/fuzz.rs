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

/// Inputs tests/picture.rs made (WPT pictures changed) that once panicked, each now an error or
/// a picture with no panic at all (a hook counts even one a reader catches itself):
/// - an AVIF whose AV1 partition gave a block size with no chroma size (5.11.4 asks a stream never
///   to): phai-av1 indexed past its tables, and its tile guard caught it;
/// - a BMP whose V5 header (124 bytes) is cut before its colour masks: read past the bytes there.
#[test]
fn inputs_found_by_picture_rs() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PANICS: AtomicUsize = AtomicUsize::new(0);
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANICS.fetch_add(1, Ordering::SeqCst);
        default_hook(info);
    }));
    for name in ["avif-chroma-no-size.avif", "bmp-masks-cut.bmp"] {
        let b = std::fs::read(format!("{}/tests/fuzz/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let _ = std::panic::catch_unwind(|| {
            let _ = phai_image::picture(&b, &phai_image::Limits::default());
            let _ = phai_image::decode(&b);
        });
        assert_eq!(PANICS.load(Ordering::SeqCst), 0, "{name}: a reader panicked");
    }
    let _ = std::panic::take_hook();
}
