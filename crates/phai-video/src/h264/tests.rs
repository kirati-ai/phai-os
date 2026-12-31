//! Tests of the H.264 decoder. The ITU-T H.264.1 conformance streams are read from
//! D:\Project.Rust\specs-dl\h264\x (each zip of conformance\AVCv1 and \FRExt unpacked into a
//! folder of its own; `H264_CONFORMANCE` names another place); without them those tests say so
//! and pass. `H264_ONLY=NAME` runs only the streams whose folder name contains NAME (several
//! names apart by commas); `H264_THREADS=N` decodes on N threads (by default as the decoder
//! chooses); `H264_DIAG=1` prints the macroblocks of the first frame that differs.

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
        d.give_due(false);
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
    if !yuv.len().is_multiple_of(fb) {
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
        let threads = std::env::var("H264_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let (frames, errors) = decode_all(&data, threads);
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

// The two runs over the whole conformance set decode every stream (minutes in a release build,
// far longer in a debug one): `cargo test --release -p phai-video conformance -- --ignored`.
#[test]
#[ignore]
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

// ----- the streams kept with the crate -----
//
// tests/h264 holds six of the smallest bitstreams of ITU-T H.264.1 (the conformance
// specification of H.264, its AVCv1 and professional-profile FRExt sets as ITU-T publishes them),
// 82 KB together, each beside a .md5 file: one line for each output frame, the MD5 (RFC 1321) of
// the frame of the stream's reference .yuv (the decoded output ITU-T gives with it), its planes Y,
// U, V row by row, one byte a sample at 8 bits and two (little-endian) above. They run without the
// conformance folder:
//   SVA_BA2_D      Baseline, CAVLC, I and P, QCIF
//   CABA3_SVA_B    Main, CABAC, I, P and B, QCIF
//   FM2_SVA_C      Baseline, slice groups (FMO), QCIF
//   HCAFF1_HHI_B   High, CABAC, field pictures (PAFF), 8x8 transforms
//   HCAMFF1_HHI_B  High, CABAC, MBAFF, 8x8 transforms
//   Hi422FR15_SONY_A  High 4:2:2 at 10 bits, CABAC, I, P and B

fn kept_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("h264")
}

const KEPT: [&str; 6] = ["SVA_BA2_D", "CABA3_SVA_B", "FM2_SVA_C", "HCAFF1_HHI_B", "HCAMFF1_HHI_B", "Hi422FR15_SONY_A"];

fn kept(name: &str) -> Vec<u8> {
    std::fs::read(kept_dir().join(format!("{name}.264"))).unwrap()
}

/// A frame's bytes as the .md5 files hash them.
fn md5_bytes(f: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..3 {
        let (w, h) = f.plane_size(i);
        for &v in &f.planes[i][..w * h] {
            if f.bit_depth == 8 {
                out.push(v as u8);
            } else {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    out
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn md5_of(f: &Frame) -> String {
    hex(&phai_crypto::md::md5(&md5_bytes(f)))
}

fn want_md5(name: &str) -> Vec<String> {
    std::fs::read_to_string(kept_dir().join(format!("{name}.md5"))).unwrap().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// Writes the .md5 files from the conformance folder's reference .yuv (the frame size from a
/// decode of the stream): `cargo test -p phai-video write_kept_md5 -- --ignored`.
#[test]
#[ignore]
fn write_kept_md5() {
    let Some(dir) = conf_dir() else { return };
    for name in KEPT {
        let set = if name.starts_with('H') { "FRExt" } else { "AVCv1" };
        let folder = dir.join(set).join(name);
        let yuv_path = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "yuv")).unwrap();
        let yuv = std::fs::read(yuv_path).unwrap();
        let (frames, _) = decode_all(&kept(name), 1);
        let fb = md5_bytes(&frames[0]).len();
        assert_eq!(yuv.len() % fb, 0, "{name}");
        let lines: Vec<String> = yuv.chunks(fb).map(|c| hex(&phai_crypto::md::md5(c))).collect();
        std::fs::write(kept_dir().join(format!("{name}.md5")), lines.join("\n") + "\n").unwrap();
    }
}

#[test]
fn kept_streams_decode_exactly() {
    for name in KEPT {
        let want = want_md5(name);
        for threads in [1, 4] {
            let (frames, errors) = decode_all(&kept(name), threads);
            assert!(errors.is_empty(), "{name}: {errors:?}");
            let got: Vec<String> = frames.iter().map(md5_of).collect();
            assert_eq!(got.len(), want.len(), "{name}: frames");
            for (k, (g, w)) in got.iter().zip(&want).enumerate() {
                assert_eq!(g, w, "{name}: frame {k} on {threads} threads");
            }
        }
    }
}

/// A live picture (a remote screen) is wanted now, not some frames later: each call gives the picture it
/// brought, and the pictures are the same ones.
#[test]
fn low_delay_gives_each_picture_with_its_own_call() {
    let name = "SVA_BA2_D";
    let data = kept(name);
    let mut d = Decoder::new();
    d.set_low_delay(true);
    let mut got = Vec::new();
    for n in split_annexb(&data) {
        let mut au = vec![0, 0, 0, 1];
        au.extend_from_slice(n);
        let out = d.decode(&au).unwrap();
        assert_eq!(out.len(), matches!(n[0] & 31, 1 | 5) as usize, "picture {}", got.len());
        got.extend(out.iter().map(md5_of));
    }
    assert!(d.flush().is_empty(), "nothing kept back");
    assert_eq!(got, want_md5(name));
}

#[test]
fn kept_streams_decode_by_access_unit_and_by_length_prefix() {
    // the same frames through decode(): Annex B access units, then length-prefixed NAL units
    // as MP4 and Matroska carry them, with the parameter sets given by an avcC record
    let name = "CABA3_SVA_B";
    let want = want_md5(name);
    let data = kept(name);
    let nals = split_annexb(&data);
    let mut d = Decoder::new();
    let mut got = Vec::new();
    for n in &nals {
        let mut au = vec![0, 0, 0, 1];
        au.extend_from_slice(n);
        got.extend(d.decode(&au).unwrap().iter().map(md5_of));
    }
    got.extend(d.flush().iter().map(md5_of));
    assert_eq!(got, want);

    let sps: Vec<&[u8]> = nals.iter().copied().filter(|n| n[0] & 31 == 7).collect();
    let pps: Vec<&[u8]> = nals.iter().copied().filter(|n| n[0] & 31 == 8).collect();
    let mut rec = vec![1, sps[0][1], sps[0][2], sps[0][3], 0xff, 0xe0 | sps.len() as u8];
    for s in &sps {
        rec.extend_from_slice(&(s.len() as u16).to_be_bytes());
        rec.extend_from_slice(s);
    }
    rec.push(pps.len() as u8);
    for p in &pps {
        rec.extend_from_slice(&(p.len() as u16).to_be_bytes());
        rec.extend_from_slice(p);
    }
    let mut d = Decoder::new();
    d.set_avcc(&rec).unwrap();
    let mut got = Vec::new();
    for n in nals.iter().filter(|n| !matches!(n[0] & 31, 7 | 8)) {
        let mut pkt = (n.len() as u32).to_be_bytes().to_vec();
        pkt.extend_from_slice(n);
        got.extend(d.decode(&pkt).unwrap().iter().map(md5_of));
    }
    got.extend(d.flush().iter().map(md5_of));
    assert_eq!(got, want);
}

/// Pictures no other is made from, left out: all the others come out as they were, in their order.
#[test]
fn what_is_disposable_may_be_left_out() {
    let mut left_out = 0;
    for name in ["SVA_BA2_D", "CABA3_SVA_B", "FM2_SVA_C", "Hi422FR15_SONY_A"] {
        let data = kept(name);
        let (mut d, mut got) = (Decoder::new(), Vec::new());
        let mut skipped = 0;
        for n in split_annexb(&data) {
            let mut au = vec![0, 0, 0, 1];
            au.extend_from_slice(n);
            if d.disposable(&au) {
                skipped += 1;
            } else {
                d.nal(n).unwrap();
            }
        }
        got.extend(d.flush().iter().map(md5_of));
        let want = want_md5(name);
        // each one kept is found after the one before it
        let mut from = want.iter();
        for (k, g) in got.iter().enumerate() {
            assert!(from.any(|w| w == g), "{name}: frame {k} of {} changed", got.len());
        }
        assert_eq!(got.len() < want.len(), skipped > 0, "{name}: {} of {} frames, {skipped} slices left out", got.len(), want.len());
        left_out += want.len() - got.len();
    }
    assert!(left_out > 0, "the kept streams hold some");
    let d = Decoder::new();
    for (bytes, want) in [(&[][..], false), (&[0, 0, 1, 0x01, 9], true), (&[0, 0, 1, 0x41, 9], false), (&[0, 0, 1, 0x65, 9], false), (&[0, 0, 1, 0x01, 9, 0, 0, 1, 0x67, 9], false), (&[0, 0, 1, 0x06, 9], false)] {
        assert_eq!(d.disposable(bytes), want, "{bytes:?}");
    }
}

// ----- lying and broken streams -----

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
}

/// Every frame that comes out has the planes its size says.
fn frames_whole(frames: &[Frame]) {
    for f in frames {
        for k in 0..3 {
            let (w, h) = f.plane_size(k);
            assert_eq!(f.planes[k].len(), w * h);
        }
    }
}

#[test]
fn cut_streams_are_survived_and_a_good_stream_decodes_after() {
    for name in ["SVA_BA2_D", "CABA3_SVA_B", "HCAMFF1_HHI_B"] {
        let data = kept(name);
        let want = want_md5(name);
        // fewer cuts in a debug build, where decoding is some twenty times slower
        let step = (data.len() / if cfg!(debug_assertions) { 15 } else { 60 }).max(1);
        let mut at = 0;
        while at < data.len() {
            let t = std::time::Instant::now();
            let mut d = Decoder::new();
            let mut frames = Vec::new();
            if let Ok(f) = d.decode(&data[..at]) {
                frames.extend(f);
            }
            frames.extend(d.flush());
            frames_whole(&frames);
            // the whole stream afterwards, on the same decoder: every frame right
            let mut frames = d.decode(&data).unwrap_or_default();
            frames.extend(d.flush());
            let got: Vec<String> = frames.iter().map(md5_of).collect();
            assert_eq!(got, want, "{name} after a cut at {at}");
            assert!(t.elapsed().as_secs() < 20, "{name} cut at {at} took {:?}", t.elapsed());
            at += step;
        }
    }
}

#[test]
fn changed_bytes_never_panic_or_hang() {
    let mut rng = Rng(0x2640_1996_feed_beef);
    for name in ["SVA_BA2_D", "CABA3_SVA_B", "FM2_SVA_C", "HCAFF1_HHI_B", "HCAMFF1_HHI_B", "Hi422FR15_SONY_A"] {
        let data = kept(name);
        let rounds = if cfg!(debug_assertions) { 9 } else { 150 };
        for i in 0..rounds {
            let mut p = data.clone();
            match i % 3 {
                0 => {
                    // a few bits flipped
                    for _ in 0..1 + rng.below(4) {
                        let at = rng.below(p.len() as u64) as usize;
                        p[at] ^= 1 << rng.below(8);
                    }
                }
                1 => {
                    // a run of random bytes
                    let at = rng.below(p.len() as u64) as usize;
                    for k in at..(at + 1 + rng.below(64) as usize).min(p.len()) {
                        p[k] = rng.next() as u8;
                    }
                }
                _ => {
                    // bytes after a header changed (the first slice's data)
                    let at = (200 + rng.below(p.len() as u64 - 200)) as usize;
                    p[at] = rng.next() as u8;
                }
            }
            let t = std::time::Instant::now();
            let (frames, _) = decode_all(&p, 1 + (i % 2) * 3);
            frames_whole(&frames);
            assert!(t.elapsed().as_secs() < 30, "{name} round {i} took {:?}", t.elapsed());
        }
    }
}

/// The same with the conformance streams, films' own kind among them (High, 8 bits, CABAC, B pictures, 8x8 transforms):
/// the first 60 KB of each, changed after the headers and in them, on 1 and 4 threads. PHAI_FUZZ_ROUNDS a stream.
#[test]
#[ignore]
fn changed_conformance_streams_never_panic_or_hang() {
    let rounds: u64 = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
    let mut rng = Rng(0x0264_1228_2026_0001);
    let (mut n, mut frames_out) = (0, 0);
    for s in streams() {
        let mut data = std::fs::read(&s.bits).unwrap();
        data.truncate(60_000);
        for i in 0..rounds {
            let mut p = data.clone();
            // mostly the pictures' data; one round in six the headers
            let from = if i % 6 == 5 { 0 } else { 200.min(p.len() as u64 - 1) };
            for _ in 0..1 + rng.below(12) {
                let at = (from + rng.below(p.len() as u64 - from)) as usize;
                p[at] = if rng.below(2) == 0 { rng.next() as u8 } else { p[at] ^ 1 << rng.below(8) };
            }
            let t = std::time::Instant::now();
            let (frames, _) = decode_all(&p, 1 + (i as usize % 2) * 3);
            frames_whole(&frames);
            n += 1;
            frames_out += frames.len();
            assert!(t.elapsed().as_secs() < 30, "{} round {i} took {:?}", s.name, t.elapsed());
        }
    }
    println!("{n} changed streams, {frames_out} pictures given");
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng(0x0123_4567_89ab_cdef);
    let mut d = Decoder::new();
    for i in 0..2000 {
        let n = rng.below(400) as usize;
        let mut p: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        if i % 2 == 0 && p.len() > 4 {
            // a start code and a NAL type the decoder reads
            p[..4].copy_from_slice(&[0, 0, 1, [0x67, 0x68, 0x65, 0x41, 0x01][rng.below(5) as usize]]);
        }
        if let Ok(f) = d.decode(&p) {
            frames_whole(&f);
        }
    }
    frames_whole(&d.flush());
    // and a good stream afterwards
    let mut frames = d.decode(&kept("SVA_BA2_D")).unwrap_or_default();
    frames.extend(d.flush());
    assert_eq!(frames.iter().map(md5_of).collect::<Vec<_>>(), want_md5("SVA_BA2_D"));
}

#[test]
fn a_huge_picture_is_refused_before_anything_is_allocated() {
    // an SPS of level 6.2 with 16384 x 16384 (MaxFS is 139264 macroblocks), then one of 8192 x
    // 4352 that is allowed but whose slice is empty
    let sps = |w_mbs: u32, h_mbs: u32| {
        let mut b = BitW::default();
        b.u(8, 100); // profile_idc High
        b.u(8, 0);
        b.u(8, 62); // level 6.2
        b.ue(0); // seq_parameter_set_id
        b.ue(1); // chroma_format_idc
        b.ue(0);
        b.ue(0);
        b.u(1, 0);
        b.u(1, 0); // no scaling matrices
        b.ue(0); // log2_max_frame_num_minus4
        b.ue(2); // pic_order_cnt_type
        b.ue(1); // max_num_ref_frames
        b.u(1, 0);
        b.ue(w_mbs - 1);
        b.ue(h_mbs - 1);
        b.u(1, 1); // frame_mbs_only_flag
        b.u(1, 1);
        b.u(1, 0); // no cropping
        b.u(1, 0); // no VUI
        b.trailing();
        let mut nal = vec![0, 0, 0, 1, 0x67];
        nal.extend(b.bytes);
        nal
    };
    let t = std::time::Instant::now();
    let mut d = Decoder::new();
    assert!(d.decode(&sps(1024, 1024)).is_err());
    assert!(d.decode(&sps(8192, 2)).is_err());
    assert!(t.elapsed().as_millis() < 500, "took {:?}", t.elapsed());
}

/// Bits written for the tests' own headers.
#[derive(Default)]
struct BitW {
    bytes: Vec<u8>,
    n: usize,
}

impl BitW {
    fn bit(&mut self, b: u32) {
        if self.n.is_multiple_of(8) {
            self.bytes.push(0);
        }
        if b != 0 {
            *self.bytes.last_mut().unwrap() |= 0x80 >> (self.n % 8);
        }
        self.n += 1;
    }
    fn u(&mut self, n: u32, v: u32) {
        for i in (0..n).rev() {
            self.bit((v >> i) & 1);
        }
    }
    fn ue(&mut self, v: u32) {
        let v = v + 1;
        let len = 32 - v.leading_zeros();
        self.u(len - 1, 0);
        self.u(len, v);
    }
    fn trailing(&mut self) {
        self.bit(1);
        while !self.n.is_multiple_of(8) {
            self.bit(0);
        }
    }
}

#[test]
fn a_stream_joined_after_its_idr_decodes_without_panic() {
    // the parameter sets, then everything from the second picture on: references missing
    for name in ["CABA3_SVA_B", "HCAFF1_HHI_B"] {
        let data = kept(name);
        let nals = split_annexb(&data);
        let mut d = Decoder::new();
        let mut frames = Vec::new();
        let mut pictures = 0;
        for n in &nals {
            let ty = n[0] & 31;
            if ty == 1 || ty == 5 {
                pictures += 1;
            }
            if matches!(ty, 7 | 8) || pictures > 2 {
                let mut au = vec![0, 0, 1];
                au.extend_from_slice(n);
                if let Ok(f) = d.decode(&au) {
                    frames.extend(f);
                }
            }
        }
        frames.extend(d.flush());
        frames_whole(&frames);
        assert!(!frames.is_empty(), "{name}");
    }
}

#[test]
fn streams_of_other_sizes_one_after_another() {
    // QCIF at 8 bits, then a stream of another size, then 4:2:2 at 10 bits: each new sequence
    // parameter set starts afresh, and every frame is still right
    let names = ["SVA_BA2_D", "HCAMFF1_HHI_B", "Hi422FR15_SONY_A", "CABA3_SVA_B"];
    let mut data = Vec::new();
    let mut want = Vec::new();
    for name in names {
        data.extend(kept(name));
        want.extend(want_md5(name));
    }
    let (frames, errors) = decode_all(&data, 2);
    assert!(errors.is_empty(), "{errors:?}");
    let got: Vec<String> = frames.iter().map(md5_of).collect();
    assert_eq!(got.len(), want.len());
    assert_eq!(got, want);
}

/// Decodes `packets` on `threads` threads (`avcc` first when given); gives the frames' MD5s,
/// the seconds and the frame size.
fn timed(packets: &[&[u8]], avcc: Option<&[u8]>, threads: usize) -> (Vec<String>, f64, (u32, u32)) {
    let mut d = Decoder::new();
    d.set_threads(threads);
    if let Some(a) = avcc {
        d.set_avcc(a).unwrap();
    }
    let t = std::time::Instant::now();
    let mut frames = Vec::new();
    for p in packets {
        frames.extend(d.decode(p).unwrap_or_default());
    }
    frames.extend(d.flush());
    let secs = t.elapsed().as_secs_f64();
    let size = frames.first().map_or((0, 0), |f| (f.width, f.height));
    (frames.iter().map(md5_of).collect(), secs, size)
}

/// Prints the speed of a stream on 1, 2, 4, 8 threads and the machine's (frames per second and
/// millions of luma samples per second), checks that the frames are the same on each, and prints
/// where the time went on one thread.
fn speed_of(name: &str, packets: &[&[u8]], avcc: Option<&[u8]>) {
    let mut first: Option<Vec<String>> = None;
    let mut counts = vec![1, 2, 4, 8, machine_threads()];
    counts.dedup();
    for threads in counts {
        if threads == 1 {
            prof::start();
        }
        let (sums, secs, (w, h)) = timed(packets, avcc, threads);
        if threads == 1 {
            let t = prof::stop();
            let ms = |i: usize| t[i].1;
            let inner = ms(2) + ms(3) + ms(4) + ms(5);
            let rows = [
                ("slice headers and lists", ms(0) - ms(1)),
                ("macroblock syntax, motion vectors", ms(1) - inner - ms(10)),
                ("residual parse", ms(2)),
                ("intra (prediction, transforms)", ms(3)),
                ("inter prediction", ms(4)),
                ("inter residual (transforms)", ms(5)),
                ("deblocking", ms(6) + ms(10)),
                ("picture start", ms(7)),
                ("motion kept", ms(8)),
                ("output (crop, copy)", ms(9)),
            ];
            let all: f64 = rows.iter().map(|r| r.1).sum();
            for (n, v) in rows {
                println!("    {n:<36} {v:9.1} ms {:5.1} %", 100.0 * v / all.max(1e-9));
            }
            println!("    {:<36} {all:9.1} ms of {:.1} ms", "timed", secs * 1e3);
        }
        let n = sums.len();
        println!("{name} {w}x{h}: {n} frames on {threads} threads: {:.1} fps, {:.1} Mpx/s", n as f64 / secs, n as f64 * w as f64 * h as f64 / secs / 1e6);
        match &first {
            None => first = Some(sums),
            Some(a) => assert_eq!(a, &sums, "{name}: the frames differ on {threads} threads"),
        }
    }
}

/// Decoding speed of conformance streams (`H264_SPEED=NAME,NAME`; HCHP3_HHI_A, 720x576 High,
/// CABAC, frame/field adaptive, 250 frames, by default) in a release build:
/// `cargo test --release -p phai-video h264_speed -- --ignored --nocapture --test-threads 1`.
#[test]
#[ignore]
fn h264_speed() {
    let names = std::env::var("H264_SPEED").unwrap_or_else(|_| "HCHP3_HHI_A".into());
    let list = streams();
    for name in names.split(',') {
        let Some(s) = list.iter().find(|s| s.name == name) else {
            println!("{name} not found: skipped");
            continue;
        };
        let data = std::fs::read(&s.bits).unwrap();
        let nals = split_annexb(&data);
        let packets: Vec<Vec<u8>> = nals
            .iter()
            .map(|n| {
                let mut v = vec![0, 0, 1];
                v.extend_from_slice(n);
                v
            })
            .collect();
        let refs: Vec<&[u8]> = packets.iter().map(|p| &p[..]).collect();
        speed_of(name, &refs, None);
    }
}

/// The conformance streams by picture size, largest first (to choose the ones to time).
#[test]
#[ignore]
fn h264_largest() {
    let mut sizes = Vec::new();
    for s in streams() {
        let data = std::fs::read(&s.bits).unwrap();
        let mut d = Decoder::new();
        let mut size = None;
        for n in split_annexb(&data) {
            let _ = d.nal(n);
            if let Some(sps) = d.spss.iter().flatten().next() {
                size = Some((sps.width_mbs * 16, sps.frame_height_mbs() * 16));
                break;
            }
        }
        if let Some((w, h)) = size {
            sizes.push((w * h, w, h, s.name.clone(), data.len()));
        }
    }
    sizes.sort_by(|a, b| b.cmp(a));
    for (_, w, h, n, len) in sizes.iter().take(15) {
        println!("{w}x{h} {n} {} KB", len / 1024);
    }
}

/// The film Windows plays at its first start (4500x3000 Main, level 6.0), read where it lies,
/// never copied; its first `H264_FILM_FRAMES` frames (20 by default) timed.
#[test]
#[ignore]
fn h264_film_speed() {
    // another film: `H264_FILM=PATH.mkv`, from its second `H264_FILM_AT`
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    if let Some(path) = std::env::var_os("H264_FILM") {
        let f = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let mut d = crate::demux::Demuxer::open(f).unwrap();
        let v = d.tracks().iter().find(|t| t.kind == crate::Kind::Video).unwrap();
        let (id, private) = (v.id, v.private.clone());
        d.seek(number("H264_FILM_AT", 0) * 1_000_000_000, id).unwrap();
        let mut packets = Vec::new();
        while packets.len() < number("H264_FILM_FRAMES", 100) as usize {
            match d.next() {
                Some(Ok(p)) if p.track == id => packets.push(p.data),
                Some(_) => {}
                None => break,
            }
        }
        let refs: Vec<&[u8]> = packets.iter().map(|p| &p[..]).collect();
        speed_of("the film", &refs, Some(&private));
        return;
    }
    let path = r"C:\Windows\SystemApps\Microsoft.Windows.CloudExperienceHost_cw5n1h2txyewy\media\oobe-intro.mp4";
    let Ok(bytes) = std::fs::read(path) else {
        println!("{path} not found: skipped");
        return;
    };
    let c = crate::open(&bytes).unwrap();
    let v = c.tracks.iter().find(|t| t.kind == crate::Kind::Video).unwrap();
    let limit = std::env::var("H264_FILM_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
    let packets: Vec<&[u8]> = c.frames(v.id).take(limit).map(|p| &bytes[p.offset..p.offset + p.size]).collect();
    speed_of("oobe-intro.mp4", &packets, Some(&v.private));
}
