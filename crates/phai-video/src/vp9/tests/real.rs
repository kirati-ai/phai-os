//! Real VP9 streams: the Matroska files Windows ships (VP9 inside), read with mkv.rs and decoded.
//! No VP9 test vectors are on this machine and none were downloaded, so these files are the only
//! real streams here: the test checks that nothing panics, that every frame shown has the size the
//! file says and samples inside its bit depth, and that a broken packet is an error, not a crash.
//! Skipped where the files are not.
//!
//! These streams do not decode right yet (lib.rs, ภ4): their tiles lose step with the stream after
//! some blocks, so most packets end in an error. `compare_with_a_reference_decode` measures how far
//! a frame matches another decoder's output (VLC's, written as Y4M), which is how the faults
//! listed in lib.rs were found.
//!
//! `PHAI_VP9_DUMP=DIR` writes some decoded frames there as PNG, to look at.

use super::super::*;
use crate::{open, Kind};

const DIR: &str = r"C:\Windows\SystemResources\Windows.UI.SettingsAppThreshold\SystemSettings\Assets";

/// Decodes up to `limit` frames of a file; returns (frames shown, errors).
fn decode_file(name: &str, limit: usize, dump: Option<&std::path::Path>) -> Option<(usize, usize, u32, u32)> {
    let bytes = std::fs::read(std::path::Path::new(DIR).join(name)).ok()?;
    let c = open(&bytes).unwrap();
    let video = c.tracks.iter().find(|t| t.kind == Kind::Video)?;
    assert_eq!(video.codec, "V_VP9", "{name}");
    let mut d = Decoder::new();
    let (mut shown, mut errors) = (0, 0);
    for (i, p) in c.frames(video.id).take(limit).enumerate() {
        match d.decode(&bytes[p.offset..p.offset + p.size]) {
            Ok(frames) => {
                for f in frames {
                    assert_eq!((f.width, f.height), (video.width, video.height), "{name} frame {i}");
                    for k in 0..3 {
                        let (w, h) = f.plane_size(k);
                        assert_eq!(f.planes[k].len(), w * h);
                        assert!(f.planes[k].iter().all(|&v| v < 1 << f.bit_depth));
                    }
                    if let Some(dir) = dump {
                        if [0, 1, 2, 10, 30, 100, 200, 284].contains(&shown) {
                            let path = dir.join(format!("{}-{shown:03}.png", name.trim_end_matches(".mkv")));
                            std::fs::write(&path, super::png::frame_png(&f)).unwrap();
                        }
                    }
                    shown += 1;
                }
            }
            Err(e) => {
                eprintln!("{name} packet {i}: {e}");
                errors += 1;
            }
        }
    }
    Some((shown, errors, video.width, video.height))
}

/// The first frames of each file (a debug build is slow at 1080p and 4K).
#[test]
fn windows_own_vp9_files_decode() {
    let dump = std::env::var_os("PHAI_VP9_DUMP").map(std::path::PathBuf::from);
    for (name, limit) in [("SDRSample.mkv", 6), ("HDRSample.mkv", 3), ("EdrCalibration.mkv", 2)] {
        let Some((shown, errors, w, h)) = decode_file(name, limit, dump.as_deref()) else { continue };
        eprintln!("{name}: {w}x{h}, {shown} frames shown, {errors} errors");
        assert!(shown + errors >= 1, "{name}: nothing came out of {limit} packets");
    }
}

/// Every frame of each file: `cargo test --release -p phai-video -- --ignored every_frame --nocapture`.
#[test]
#[ignore]
fn every_frame_of_windows_own_vp9_files() {
    let dump = std::env::var_os("PHAI_VP9_DUMP").map(std::path::PathBuf::from);
    for name in ["SDRSample.mkv", "HDRSample.mkv", "EdrCalibration.mkv"] {
        let t = std::time::Instant::now();
        let Some((shown, errors, w, h)) = decode_file(name, usize::MAX, dump.as_deref()) else { continue };
        let s = t.elapsed().as_secs_f64();
        eprintln!("{name}: {w}x{h}, {shown} frames shown in {s:.2} s ({:.1} a second), {errors} errors", shown as f64 / s);
    }
}


/// The first frame of a file against another decoder's decode of it (8-bit Y4M; VLC writes one with
/// `vlc -I dummy --no-audio --avcodec-hw=none --vout=yuv --yuv-file=OUT.y4m --yuv-chroma=I420
/// --stop-time=0.5 --play-and-exit FILE vlc://quit`). Prints, for each plane, how many 8x8 (luma)
/// or 4x4 (chroma) blocks are equal and the first that is not in each superblock column band.
/// `PHAI_VP9_FILE=SDRSample.mkv PHAI_VP9_REF=OUT.y4m cargo test --release -p phai-video -- --ignored
/// compare_with --nocapture`.
#[test]
#[ignore]
fn compare_with_a_reference_decode() {
    let (Ok(name), Ok(refpath)) = (std::env::var("PHAI_VP9_FILE"), std::env::var("PHAI_VP9_REF")) else { return };
    let Ok(bytes) = std::fs::read(std::path::Path::new(DIR).join(&name)) else { return };
    let (_, _, frames) = read_y4m(&std::fs::read(refpath).unwrap());
    let c = open(&bytes).unwrap();
    let video = c.tracks.iter().find(|t| t.kind == Kind::Video).unwrap();
    let p = c.frames(video.id).next().unwrap();
    let mut d = Decoder::new();
    let out = d.decode(&bytes[p.offset..p.offset + p.size]);
    eprintln!("{name} packet 0: {:?}", out.as_ref().map(|f| f.len()));
    let Ok(out) = out else { return };
    let Some(f) = out.first() else { return };
    let rf = &frames[0];
    let sh = f.bit_depth - 8;
    for pl in 0..3 {
        let (pw, ph) = f.plane_size(pl);
        let unit = if pl == 0 { 8 } else { 4 };
        let (mut exact, mut total) = (0, 0);
        let mut first = None;
        for y0 in (0..ph).step_by(unit) {
            for x0 in (0..pw).step_by(unit) {
                let mut diff = 0i64;
                for y in y0..(y0 + unit).min(ph) {
                    for x in x0..(x0 + unit).min(pw) {
                        diff += ((f.planes[pl][y * pw + x] >> sh) as i64 - rf[pl][y * pw + x] as i64).abs();
                    }
                }
                total += 1;
                if diff == 0 {
                    exact += 1;
                } else if first.is_none() && diff > (unit * unit) as i64 {
                    first = Some((x0, y0));
                }
            }
        }
        eprintln!("plane {pl}: {exact} of {total} blocks equal, first off by more than 1 on average at {first:?}");
    }
}

/// Frames of a YUV4MPEG2 file (8-bit 4:2:0): each as its Y, U and V planes.
pub fn read_y4m(bytes: &[u8]) -> (usize, usize, Vec<[Vec<u8>; 3]>) {
    let nl = bytes.iter().position(|&b| b == b'\n').unwrap();
    let head = std::str::from_utf8(&bytes[..nl]).unwrap();
    let mut w = 0usize;
    let mut h = 0usize;
    for t in head.split(' ') {
        if let Some(v) = t.strip_prefix('W') {
            w = v.parse().unwrap();
        }
        if let Some(v) = t.strip_prefix('H') {
            h = v.parse().unwrap();
        }
    }
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut pos = nl + 1;
    let mut out = Vec::new();
    while pos < bytes.len() {
        let e = pos + bytes[pos..].iter().position(|&b| b == b'\n').unwrap() + 1;
        let need = w * h + 2 * cw * ch;
        if e + need > bytes.len() {
            break;
        }
        let y = bytes[e..e + w * h].to_vec();
        let u = bytes[e + w * h..e + w * h + cw * ch].to_vec();
        let v = bytes[e + w * h + cw * ch..e + need].to_vec();
        out.push([y, u, v]);
        pos = e + need;
    }
    (w, h, out)
}
