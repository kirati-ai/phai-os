use super::*;

#[test]
fn not_avif_and_broken_files_are_errors_not_panics() {
    assert!(!is_avif(b"") && !is_avif(b"\0\0\0\x0cftypheic"));
    assert!(is_avif(b"\0\0\0\x14ftypmif1\0\0\0\0avif"));
    assert!(is_avif(b"\0\0\0\x10ftypavis\0\0\0\0"));
    // ftyp only: no meta, no moov
    assert!(decode_with(b"\0\0\0\x10ftypavif\0\0\0\0", 1 << 20).is_err());
}
