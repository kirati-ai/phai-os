//! The official VP9 test vectors (the WebM project's vp90-2-* and vp91-2-*, BSD-licensed, with
//! their per-frame MD5 files). Eight of the smallest (63 KB: sizes 8x8, 10x16 and 66x66, the
//! coarsest quantizer, sharpness, frame-parallel mode, a resize in IVF, and 4:4:4 in profile 1)
//! are in `tests/vp9` and always run; all 28 are read from `D:\Project.Rust\specs-dl\vp9\vectors`
//! (or `PHAI_VP9_VECTORS`) when that folder is there (without it the test says so). Each line of
//! a `.md5` file is the MD5 (RFC 1321, phai-crypto's) of one shown frame written as planes Y, U, V,
//! each row only its visible width, one byte a sample at 8 bits (two, little-endian, above 8).
//! Every vector must come out frame-exact.
//!
//! `PHAI_VP9_ONLY=name` decodes only the vectors whose name contains it; `PHAI_VP9_DUMP=DIR`
//! writes the first wrong frame of each as PNG.

use super::super::*;
use crate::open;
use std::path::{Path, PathBuf};

const DIR: &str = r"D:\Project.Rust\specs-dl\vp9\vectors";

fn vectors_dir() -> Option<PathBuf> {
    let d = std::env::var_os("PHAI_VP9_VECTORS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DIR));
    d.is_dir().then_some(d)
}

/// The vectors kept with the crate.
fn own_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("vp9")
}

/// The bytes the .md5 files hash: each plane's visible rows.
pub(crate) fn frame_bytes(f: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..3 {
        let (w, h) = f.plane_size(i);
        for y in 0..h {
            for &v in &f.planes[i][y * w..y * w + w] {
                if f.bit_depth == 8 {
                    out.push(v as u8);
                } else {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
    }
    out
}

fn hex(d: &[u8; 16]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// The result of one vector: frames matched, frames expected, the first frame that differed
/// (or an error) and how many frames came out.
pub(crate) struct Outcome {
    pub matched: usize,
    pub total: usize,
    pub first_bad: Option<String>,
}

pub(crate) fn run_vector(path: &Path, dump: Option<&Path>) -> Outcome {
    let bytes = std::fs::read(path).unwrap();
    let md5_text = std::fs::read_to_string(path.with_extension(format!("{}.md5", path.extension().unwrap().to_str().unwrap()))).unwrap();
    let want: Vec<&str> = md5_text.lines().filter_map(|l| l.split_whitespace().next()).collect();
    let c = open(&bytes).unwrap();
    let track = c.tracks.iter().find(|t| t.codec == "V_VP9").unwrap().id;
    let mut d = Decoder::new();
    let mut shown = 0usize;
    let mut matched = 0usize;
    let mut first_bad = None;
    for (i, p) in c.frames(track).enumerate() {
        match d.decode(&bytes[p.offset..p.offset + p.size]) {
            Ok(frames) => {
                for f in frames {
                    let got = hex(&phai_crypto::md::md5(&frame_bytes(&f)));
                    let ok = want.get(shown).is_some_and(|w| *w == got);
                    if ok {
                        matched += 1;
                    } else if first_bad.is_none() {
                        first_bad = Some(format!("frame {shown} (packet {i}, {}x{}) differs", f.width, f.height));
                        if let Some(dir) = dump {
                            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                            std::fs::write(dir.join(format!("{name}-{shown:03}.png")), super::png::frame_png(&f)).unwrap();
                        }
                    }
                    shown += 1;
                }
            }
            Err(e) => {
                if first_bad.is_none() {
                    first_bad = Some(format!("packet {i} (after {shown} frames): {e}"));
                }
            }
        }
    }
    if shown != want.len() && first_bad.is_none() {
        first_bad = Some(format!("{shown} frames shown, {} expected", want.len()));
    }
    Outcome { matched, total: want.len(), first_bad }
}

fn vectors_in(dir: &Path) -> Vec<PathBuf> {
    let only = std::env::var("PHAI_VP9_ONLY").ok();
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("webm" | "ivf")))
        .filter(|p| only.as_deref().is_none_or(|o| p.to_string_lossy().contains(o)))
        .collect();
    names.sort();
    names
}

fn check_all(names: &[PathBuf]) {
    let dump = std::env::var_os("PHAI_VP9_DUMP").map(PathBuf::from);
    let mut failed = Vec::new();
    for p in names {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let t = std::time::Instant::now();
        let o = run_vector(p, dump.as_deref());
        eprintln!("{name}: {}/{} {} ({:.1} s)", o.matched, o.total, o.first_bad.as_deref().unwrap_or("exact"), t.elapsed().as_secs_f64());
        if o.matched != o.total || o.first_bad.is_some() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "not frame-exact: {failed:?}");
}

#[test]
fn the_vectors_kept_here_are_frame_exact() {
    let names = vectors_in(&own_dir());
    assert!(names.len() >= 8 || std::env::var_os("PHAI_VP9_ONLY").is_some(), "tests/vp9 holds the vectors");
    check_all(&names);
}

#[test]
fn every_official_test_vector_is_frame_exact() {
    let Some(dir) = vectors_dir() else {
        eprintln!("VP9 test vectors not found at {DIR} (or PHAI_VP9_VECTORS): skipped");
        return;
    };
    check_all(&vectors_in(&dir));
}
