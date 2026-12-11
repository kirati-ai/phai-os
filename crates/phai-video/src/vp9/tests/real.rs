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
    for name in std::env::var("PHAI_VP9_ONLY").map(|v| vec![v]).unwrap_or_else(|_| vec!["SDRSample.mkv".into(), "HDRSample.mkv".into(), "EdrCalibration.mkv".into()]) {
        let name = name.as_str();
        let _ = crate::vp9::timing::take();
        crate::vp9::timing::COLS.store(0, std::sync::atomic::Ordering::Relaxed);
        let t = std::time::Instant::now();
        let Some((shown, errors, w, h)) = decode_file(name, usize::MAX, dump.as_deref()) else { continue };
        let s = t.elapsed().as_secs_f64();
        let [head, tiles, merge, lf, rest] = crate::vp9::timing::take();
        let cols = crate::vp9::timing::COLS.load(std::sync::atomic::Ordering::Relaxed);
        eprintln!("{name}: {w}x{h}, {shown} frames shown in {s:.2} s ({:.1} a second), {errors} errors", shown as f64 / s);
        eprintln!("  up to {cols} tile columns; seconds: headers {head:.2}, buffers {merge:.2}, tiles {tiles:.2}, loop filter {lf:.2}, the rest {rest:.2}");
    }
}


/// The same frames whatever the threads: each file decoded on one thread and on as many as the
/// machine has, frame by frame equal; and the time of each stage both ways.
/// `cargo test --release -p phai-video -- --ignored same_frames --nocapture` (`PHAI_VP9_ONLY`,
/// `PHAI_VP9_FRAMES=n` for the first n packets, `PHAI_VP9_THREADS=1,4,0` for the thread counts
/// tried, 0 meaning as many as the machine has).
#[test]
#[ignore]
fn same_frames_on_one_thread_and_on_many() {
    let limit: usize = std::env::var("PHAI_VP9_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    for name in std::env::var("PHAI_VP9_ONLY").map(|v| vec![v]).unwrap_or_else(|_| vec!["SDRSample.mkv".into(), "HDRSample.mkv".into(), "EdrCalibration.mkv".into()]) {
        let Ok(bytes) = std::fs::read(std::path::Path::new(DIR).join(&name)) else { continue };
        let c = open(&bytes).unwrap();
        let video = c.tracks.iter().find(|t| t.kind == Kind::Video).unwrap();
        let packets: Vec<&[u8]> = c.frames(video.id).take(limit).map(|p| &bytes[p.offset..p.offset + p.size]).collect();
        let mut outs = Vec::new();
        let counts: Vec<usize> = std::env::var("PHAI_VP9_THREADS").ok().map(|v| v.split(',').filter_map(|t| t.trim().parse().ok()).collect()).unwrap_or_else(|| vec![1, 0]);
        for threads in counts {
            let mut d = Decoder::new();
            d.set_threads(threads);
            let _ = crate::vp9::timing::take();
            let t = std::time::Instant::now();
            let mut digests = Vec::new();
            let mut frames = Vec::new();
            for p in &packets {
                for f in d.decode(p).unwrap() {
                    frames.push(f);
                }
                // the frames are kept only for a moment: their digests are compared
                for f in frames.drain(..) {
                    let b: Vec<u8> = f.planes.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
                    digests.push(phai_crypto::md::md5(&b));
                }
            }
            let s = t.elapsed().as_secs_f64();
            let [head, tiles, bufs, lf, rest] = crate::vp9::timing::take();
            let n = digests.len() as f64;
            eprintln!("{name}, threads {}: {} frames, {:.1} a second decoding alone; ms a frame: headers {:.2}, buffers {:.2}, tiles {:.2}, loop filter {:.2}, the rest {:.2}", if threads == 0 { "all".to_string() } else { threads.to_string() }, digests.len(), n / (head + bufs + tiles + lf + rest), head * 1e3 / n, bufs * 1e3 / n, tiles * 1e3 / n, lf * 1e3 / n, rest * 1e3 / n);
            let _ = s;
            outs.push(digests);
        }
        for o in &outs[1..] {
            assert_eq!(outs[0].len(), o.len(), "{name}");
            let first_diff = outs[0].iter().zip(o).position(|(a, b)| a != b);
            assert_eq!(first_diff, None, "{name}: the first frame that differs");
        }
    }
}

/// A file's frames against another decoder's decode of them (8-bit Y4M; VLC writes one with
/// `vlc -I dummy --no-audio --avcodec-hw=none --vout=yuv --yuv-file=OUT.y4m --yuv-chroma=I420
/// --stop-time=0.5 --play-and-exit FILE vlc://quit`). For each frame VLC wrote: whether it is equal
/// sample for sample (above 8 bits: after dropping the low bits, as VLC's I420 does), and if not,
/// for each plane how many 8x8 (luma) or 4x4 (chroma) blocks are equal and the first that is off by
/// more than 1 on average. `PHAI_VP9_FILE=SDRSample.mkv PHAI_VP9_REF=OUT.y4m cargo test --release
/// -p phai-video -- --ignored compare_with --nocapture`.
#[test]
#[ignore]
fn compare_with_a_reference_decode() {
    let (Ok(name), Ok(refpath)) = (std::env::var("PHAI_VP9_FILE"), std::env::var("PHAI_VP9_REF")) else { return };
    let Ok(bytes) = std::fs::read(std::path::Path::new(DIR).join(&name)) else { return };
    let (_, _, frames, wide) = read_y4m(&std::fs::read(refpath).unwrap());
    let c = open(&bytes).unwrap();
    let video = c.tracks.iter().find(|t| t.kind == Kind::Video).unwrap();
    let mut d = Decoder::new();
    let mut shown = 0usize;
    // a player may drop or repeat frames (VLC does at 4K): each of its frames is also looked for
    // among all the frames decoded here, by MD5
    let digest = |planes: &[Vec<u16>; 3]| {
        let bytes: Vec<u8> = planes.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        phai_crypto::md::md5(&bytes)
    };
    let theirs: Vec<[u8; 16]> = frames.iter().map(digest).collect();
    let mut ours = std::collections::HashMap::new();
    let mut in_order = 0;
    for (i, p) in c.frames(video.id).enumerate() {
        if shown >= frames.len() + 30 {
            break;
        }
        let out = match d.decode(&bytes[p.offset..p.offset + p.size]) {
            Ok(out) => out,
            Err(e) => {
                eprintln!("{name} packet {i}: {e}");
                continue;
            }
        };
        for f in out {
            let sh = if wide { 0 } else { f.bit_depth - 8 };
            let mine: [Vec<u16>; 3] = std::array::from_fn(|pl| f.planes[pl].iter().map(|&v| v >> sh).collect());
            ours.entry(digest(&mine)).or_insert(shown);
            if let Some(rf) = frames.get(shown) {
                let equal = mine == *rf;
                in_order += equal as usize;
                if !equal && std::env::var_os("PHAI_VP9_BLOCKS").is_some() {
                    eprintln!("{name} frame {shown} differs");
                    block_report(&f, rf, sh);
                }
            }
            shown += 1;
        }
    }
    let found: Vec<Option<&usize>> = theirs.iter().map(|h| ours.get(h)).collect();
    let n = found.iter().filter(|f| f.is_some()).count();
    eprintln!("{name}: {in_order} of {} reference frames equal in order; {n} found among the {shown} decoded here: {found:?}", frames.len());
}

fn block_report(f: &Frame, rf: &[Vec<u16>; 3], sh: u8) {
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
        eprintln!("  plane {pl}: {exact} of {total} blocks equal, first off by more than 1 on average at {first:?}");
        if pl == 0 && std::env::var_os("PHAI_VP9_MAP").is_some() {
            // a map of the luma plane, one character a 64x64: '.' equal, digits: 8x8 blocks unequal
            for sy in (0..ph).step_by(64) {
                let mut line = String::new();
                for sx in (0..pw).step_by(64) {
                    let mut n = 0;
                    for y0 in (sy..(sy + 64).min(ph)).step_by(8) {
                        for x0 in (sx..(sx + 64).min(pw)).step_by(8) {
                            let bad = (y0..(y0 + 8).min(ph)).any(|y| (x0..(x0 + 8).min(pw)).any(|x| f.planes[0][y * pw + x] >> sh != rf[0][y * pw + x]));
                            n += bad as usize;
                        }
                    }
                    line.push(if n == 0 { '.' } else if n < 10 { (b'0' + n as u8) as char } else { '#' });
                }
                eprintln!("  {line}");
            }
        }
    }
}

/// Frames of a YUV4MPEG2 file (4:2:0; 8-bit, or 16-bit little-endian samples when the header
/// says `C420p10`/`C420p12` or VLC's `I0AL`): each as its Y, U and V planes, and whether the
/// samples are wide.
pub fn read_y4m(bytes: &[u8]) -> (usize, usize, Vec<[Vec<u16>; 3]>, bool) {
    let nl = bytes.iter().position(|&b| b == b'\n').unwrap();
    let head = std::str::from_utf8(&bytes[..nl]).unwrap();
    let mut w = 0usize;
    let mut h = 0usize;
    let mut wide = false;
    for t in head.split(' ') {
        if let Some(v) = t.strip_prefix('W') {
            w = v.parse().unwrap();
        }
        if let Some(v) = t.strip_prefix('H') {
            h = v.parse().unwrap();
        }
        wide |= t == "I0AL" || t.starts_with("C420p1");
    }
    let bps = 1 + wide as usize;
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut pos = nl + 1;
    let mut out = Vec::new();
    let sample = |b: &[u8], i: usize| if wide { u16::from_le_bytes([b[2 * i], b[2 * i + 1]]) } else { b[i] as u16 };
    while pos < bytes.len() {
        let e = pos + bytes[pos..].iter().position(|&b| b == b'\n').unwrap() + 1;
        let need = (w * h + 2 * cw * ch) * bps;
        if e + need > bytes.len() {
            break;
        }
        let f = &bytes[e..e + need];
        let y = (0..w * h).map(|i| sample(f, i)).collect();
        let u = (0..cw * ch).map(|i| sample(f, w * h + i)).collect();
        let v = (0..cw * ch).map(|i| sample(f, w * h + cw * ch + i)).collect();
        out.push([y, u, v]);
        pos = e + need;
    }
    (w, h, out, wide)
}
