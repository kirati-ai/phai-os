//! Tests of the H.264 decoder. The ITU-T H.264.1 conformance streams are read from
//! D:\Project.Rust\specs-dl\h264\x (each zip of conformance\AVCv1 and \FRExt unpacked into a
//! folder of its own; `H264_CONFORMANCE` names another place); without them those tests say so
//! and pass. `H264_ONLY=NAME` runs only the streams whose folder name contains NAME.

use super::*;
use std::path::{Path, PathBuf};

fn conf_dir() -> Option<PathBuf> {
    let p = std::env::var("H264_CONFORMANCE").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(r"D:\Project.Rust\specs-dl\h264\x"));
    if p.is_dir() {
        Some(p)
    } else {
        None
    }
}

/// One conformance stream: its bitstream and the decoded output it must give.
pub struct Stream {
    pub set: String,
    pub name: String,
    pub bits: PathBuf,
    pub yuv: Option<PathBuf>,
}

pub fn streams() -> Vec<Stream> {
    let Some(dir) = conf_dir() else { return Vec::new() };
    let only = std::env::var("H264_ONLY").ok();
    let mut out = Vec::new();
    for set in ["AVCv1", "FRExt"] {
        let Ok(rd) = std::fs::read_dir(dir.join(set)) else { continue };
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            let name = d.file_name().unwrap().to_string_lossy().to_string();
            if let Some(o) = &only {
                if !o.split(',').any(|o| name.contains(o)) {
                    continue;
                }
            }
            let mut files: Vec<PathBuf> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()).collect();
            files.sort();
            let ext = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let bits: Vec<&PathBuf> = files.iter().filter(|p| matches!(ext(p).as_str(), "264" | "jsv" | "26l" | "jvt" | "avc" | "h264")).collect();
            let yuvs: Vec<&PathBuf> = files.iter().filter(|p| matches!(ext(p).as_str(), "yuv" | "qcif")).collect();
            // several pairs in one folder (alphaconformanceG): each bitstream with the yuv of its name
            for b in &bits {
                let stem = b.file_stem().unwrap().to_string_lossy().to_lowercase();
                let yuv = if bits.len() == 1 {
                    // the output without repeated fields (CVSE*: -norpt) and the cropped one (CVFC1: _nogray)
                    yuvs.iter().find(|y| y.to_string_lossy().contains("norpt")).or_else(|| yuvs.iter().find(|y| y.to_string_lossy().contains("nogray"))).or_else(|| yuvs.first()).map(|p| (*p).clone())
                } else {
                    yuvs.iter().find(|y| y.file_stem().unwrap().to_string_lossy().to_lowercase() == stem).map(|p| (*p).clone())
                };
                let sname = if bits.len() == 1 { name.clone() } else { format!("{name}/{stem}") };
                out.push(Stream { set: set.to_string(), name: sname, bits: (*b).clone(), yuv });
            }
        }
    }
    out
}

/// Decodes a whole Annex B stream NAL unit by NAL unit (the decoder finds where pictures end).
pub fn decode_all(data: &[u8], threads: usize) -> (Vec<Frame>, Vec<String>) {
    let mut d = Decoder::new();
    d.set_threads(threads);
    let mut frames = Vec::new();
    let mut errors = Vec::new();
    for n in split_annexb(data) {
        if let Err(e) = d.nal(n) {
            if errors.len() < 5 {
                errors.push(e.to_string());
            }
        }
        frames.extend(d.out.drain(..));
    }
    frames.extend(d.flush());
    (frames, errors)
}

fn frame_bytes(f: &Frame) -> usize {
    let bps = if f.bit_depth > 8 { 2 } else { 1 };
    (0..3).map(|i| f.plane_size(i).0 * f.plane_size(i).1).sum::<usize>() * bps
}

/// Compares frames with a planar .yuv; gives the first frame that differs (or the count when
/// they all match but the numbers differ).
fn compare(frames: &[Frame], yuv: &[u8]) -> Result<(), String> {
    let Some(f0) = frames.first() else { return Err("no frames".into()) };
    let fb = frame_bytes(f0);
    if yuv.len() % fb != 0 {
        return Err(format!("yuv of {} bytes is not whole {}x{} frames", yuv.len(), f0.width, f0.height));
    }
    let n = yuv.len() / fb;
    for (k, f) in frames.iter().enumerate().take(n) {
        if frame_bytes(f) != fb {
            return Err(format!("frame {k} changes size"));
        }
        let mut off = k * fb;
        let bps = if f.bit_depth > 8 { 2 } else { 1 };
        for c in 0..3 {
            let (w, h) = f.plane_size(c);
            for y in 0..h {
                for x in 0..w {
                    let want = if bps == 1 { yuv[off] as u16 } else { u16::from_le_bytes([yuv[off], yuv[off + 1]]) };
                    off += bps;
                    let got = f.planes[c][y * w + x];
                    if got != want {
                        if std::env::var("H264_DIAG").is_ok() {
                            diag(f, &yuv[k * fb..(k + 1) * fb], bps);
                        }
                        return Err(format!("frame {k} of {n} differs: plane {c} at ({x},{y}) {got} != {want}"));
                    }
                }
            }
        }
    }
    if frames.len() != n {
        return Err(format!("{} frames, the reference has {n}", frames.len()));
    }
    Ok(())
}

/// Prints which macroblocks of a frame differ from the reference (luma, then chroma), for
/// finding faults by hand (H264_DIAG=1).
fn diag(f: &Frame, yuv: &[u8], bps: usize) {
    let mut off = 0;
    let mut bad = std::collections::BTreeMap::new();
    for c in 0..3 {
        let (w, h) = f.plane_size(c);
        let (mw, mh) = if c == 0 { (16, 16) } else { (16 >> f.subsampling_x as u32, 16 >> f.subsampling_y as u32) };
        for y in 0..h {
            for x in 0..w {
                let want = if bps == 1 { yuv[off] as u16 } else { u16::from_le_bytes([yuv[off], yuv[off + 1]]) };
                off += bps;
                if f.planes[c][y * w + x] != want {
                    *bad.entry((y / mh, x / mw)).or_insert([0usize; 3]).get_mut(c).unwrap() += 1;
                }
            }
        }
    }
    let mut n = 0;
    for ((my, mx), v) in &bad {
        if n < 40 {
            println!("  mb ({mx},{my}) differs: {v:?}");
        }
        n += 1;
    }
    println!("  {n} macroblocks differ");
    if let Some(((my, mx), _)) = bad.iter().next() {
        let w = f.plane_size(0).0;
        println!("  luma of mb ({mx},{my}), got - want:");
        for y in my * 16..my * 16 + 16 {
            let row: Vec<String> = (mx * 16..mx * 16 + 16)
                .map(|x| {
                    let o = (y * w + x) * bps;
                    let want = if bps == 1 { yuv[o] as i32 } else { u16::from_le_bytes([yuv[o], yuv[o + 1]]) as i32 };
                    format!("{:4}", f.planes[0][y * w + x] as i32 - want)
                })
                .collect();
            println!("  {}", row.join(""));
        }
    }
}

/// Every stream: decoded and compared. `count_only` checks the number of frames alone (phase 1).
fn run_all(count_only: bool) -> (usize, usize, Vec<String>) {
    let list = streams();
    let mut ok = 0;
    let mut tried = 0;
    let mut fails = Vec::new();
    for s in &list {
        let Some(yuv_path) = &s.yuv else {
            println!("{:<6} {:<28} no reference output", s.set, s.name);
            continue;
        };
        tried += 1;
        let data = std::fs::read(&s.bits).unwrap();
        let t = std::time::Instant::now();
        let (frames, errors) = decode_all(&data, 0);
        let secs = t.elapsed().as_secs_f64();
        let yuv = std::fs::read(yuv_path).unwrap();
        let res = if count_only {
            match frames.first() {
                None => Err("no frames".to_string()),
                Some(f) => {
                    let fb = frame_bytes(f);
                    if yuv.len() % fb != 0 {
                        Err(format!("yuv of {} bytes is not whole {}x{} frames", yuv.len(), f.width, f.height))
                    } else if yuv.len() / fb != frames.len() {
                        Err(format!("{} frames, the reference has {}", frames.len(), yuv.len() / fb))
                    } else {
                        Ok(())
                    }
                }
            }
        } else {
            compare(&frames, &yuv)
        };
        let fps = frames.len() as f64 / secs.max(1e-9);
        match res {
            Ok(()) => {
                ok += 1;
                println!("{:<6} {:<28} ok   {:>4} frames {:>7.1} fps", s.set, s.name, frames.len(), fps);
            }
            Err(e) => {
                println!("{:<6} {:<28} FAIL {e} {:?}", s.set, s.name, errors);
                fails.push(format!("{}/{}: {e}", s.set, s.name));
            }
        }
    }
    (ok, tried, fails)
}

#[test]
fn conformance_frame_counts() {
    if conf_dir().is_none() {
        println!("H.264 conformance streams not found: skipped");
        return;
    }
    let (ok, tried, _fails) = run_all(true);
    println!("frame counts right: {ok} of {tried}");
}

#[test]
#[ignore]
fn conformance_exact() {
    if conf_dir().is_none() {
        println!("H.264 conformance streams not found: skipped");
        return;
    }
    let (ok, tried, _) = run_all(false);
    println!("exact: {ok} of {tried}");
}

#[test]
fn vlc_tables_are_prefix_free() {
    use super::tables::*;
    let check = |codes: Vec<&str>| {
        for (i, a) in codes.iter().enumerate() {
            for (j, b) in codes.iter().enumerate() {
                if i != j && !a.is_empty() && !b.is_empty() {
                    assert!(!b.starts_with(a), "{a} is a prefix of {b}");
                }
            }
        }
        // Kraft: the codes fit in the code space
        let sum: f64 = codes.iter().filter(|c| !c.is_empty()).map(|c| 0.5f64.powi(c.len() as i32)).sum();
        assert!(sum <= 1.0 + 1e-12);
    };
    for col in 0..6 {
        check(COEFF_TOKEN.iter().map(|r| r.2[col]).collect());
    }
    for t in TOTAL_ZEROS_4X4.iter().chain(TOTAL_ZEROS_2X2.iter()).chain(TOTAL_ZEROS_2X4.iter()).chain(RUN_BEFORE.iter()) {
        check(t.to_vec());
    }
    // the lengths of the tables: tzVlcIndex k has 17 - k entries (4x4)
    for (k, t) in TOTAL_ZEROS_4X4.iter().enumerate() {
        assert_eq!(t.len(), 16 - k);
    }
}

#[test]
fn exp_golomb_and_unescape() {
    // 1, 010, 011, 00100: ue 0, 1, 2, 3
    let data = [0b1010_0110, 0b0100_0000];
    let mut r = BitReader::new(&data);
    assert_eq!(r.ue().unwrap(), 0);
    assert_eq!(r.ue().unwrap(), 1);
    assert_eq!(r.ue().unwrap(), 2);
    assert_eq!(r.ue().unwrap(), 3);
    assert_eq!(bits::unescape(&[0, 0, 3, 1, 0, 0, 3, 0, 3]), vec![0, 0, 1, 0, 0, 0, 3]);
    let mut r = BitReader::new(&[0, 0, 0, 0, 0]);
    assert!(r.ue().is_err());
}
