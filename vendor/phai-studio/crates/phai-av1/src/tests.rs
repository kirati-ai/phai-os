//! Tests of the AV1 decoder.
//!
//! The files are read here by two small readers of their own (IVF, and Matroska/WebM's blocks
//! as RFC 9559 lays them out), as phai-av1 has no container reader: a player's (phai-video's)
//! gives it the packets. MD5 is RFC 1321's, Phai's own (lifted from phai-crypto, a test's only).
//!
//! The official test vectors are libaom's av1-1-b8-* and av1-1-b10-* (BSD-2-Clause, AOMedia),
//! each with an .md5 file of one line per shown frame: the MD5 (RFC 1321, phai-crypto's) of the
//! frame written as planes Y, U, V, each row only its visible width, one byte a sample at 8 bits
//! (two, little-endian, above 8). A few of the smallest are kept in `tests/av1` and always run;
//! all are read from `D:\Project.Rust\specs-dl\av1\vectors` (or `PHAI_AV1_VECTORS`) when that
//! folder is there (without it the tests say so). `PHAI_AV1_ONLY=name` runs only the vectors
//! whose name contains it.

use super::*;
use std::path::{Path, PathBuf};

const DIR: &str = r"D:\Project.Rust\specs-dl\av1\vectors";

fn vectors_dir() -> Option<PathBuf> {
    let d = std::env::var_os("PHAI_AV1_VECTORS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(DIR));
    d.is_dir().then_some(d)
}

fn own_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("av1")
}

/// Every vector (.ivf or .mkv with its .md5) in the crate's folder and the big one, by name,
/// each once.
pub(crate) fn all_vectors() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let mut dirs = vec![own_dir()];
    match vectors_dir() {
        Some(d) => dirs.push(d),
        None => println!("note: {DIR} is not here; only the vectors in tests/av1 are run"),
    }
    let only = std::env::var("PHAI_AV1_ONLY").ok();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut names: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("ivf" | "mkv"))).collect();
        names.sort();
        for p in names {
            let name = p.file_name().unwrap().to_owned();
            if only.as_ref().is_some_and(|o| !name.to_string_lossy().contains(o.as_str())) {
                continue;
            }
            if !v.iter().any(|q| q.file_name().unwrap() == name) {
                v.push(p);
            }
        }
    }
    v
}

pub(crate) fn md5_lines(path: &Path) -> Vec<String> {
    let ext = path.extension().unwrap().to_str().unwrap();
    let text = std::fs::read_to_string(path.with_extension(format!("{ext}.md5"))).unwrap();
    text.lines().filter_map(|l| l.split_whitespace().next().map(str::to_owned)).collect()
}

/// The packets (temporal units) of a vector.
pub(crate) fn packets(bytes: &[u8]) -> Vec<&[u8]> {
    demux(bytes).1
}

/// A file's AV1 configuration (Matroska's CodecPrivate, the av1C box: 4 bytes then OBUs; empty
/// for IVF) and its packets in order.
fn demux(bytes: &[u8]) -> (Vec<u8>, Vec<&[u8]>) {
    if bytes.starts_with(b"DKIF") {
        // IVF: a 32-byte header (its length at 6), then 12 bytes before each frame (its length)
        let mut at = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let mut v = Vec::new();
        while at + 12 <= bytes.len() {
            let n = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            let end = (at + 12 + n).min(bytes.len());
            v.push(&bytes[at + 12..end]);
            at = end;
        }
        return (Vec::new(), v);
    }
    let mut m = Mkv { track: None, private: Vec::new(), blocks: Vec::new() };
    m.walk(bytes, 0, bytes.len(), 0);
    let track = m.track.expect("an AV1 track");
    (m.private, m.blocks.into_iter().filter(|b| b.0 == track).map(|b| b.1).collect())
}

/// What the tests need of Matroska (RFC 9559): the V_AV1 track's number and CodecPrivate, and
/// every SimpleBlock's or Block's track and bytes (AV1 is never laced: RFC 9559 and the AV1
/// mapping say one temporal unit a block).
struct Mkv<'a> {
    track: Option<u64>,
    private: Vec<u8>,
    blocks: Vec<(u64, &'a [u8])>,
}

impl<'a> Mkv<'a> {
    /// An EBML variable-length integer at `at`: its value (the marker bit kept for IDs, taken
    /// off for sizes; a size of all ones is unknown, None) and its length.
    fn vint(b: &[u8], at: usize, id: bool) -> Option<(Option<u64>, usize)> {
        let first = *b.get(at)?;
        let len = first.leading_zeros() as usize + 1;
        if len > 8 || at + len > b.len() {
            return None;
        }
        let mut v = if id { first as u64 } else { (first as u64) & (0xFF >> len) };
        for &x in &b[at + 1..at + len] {
            v = (v << 8) | x as u64;
        }
        let unknown = !id && v == (1u64 << (7 * len)) - 1;
        Some((if unknown { None } else { Some(v) }, len))
    }

    fn walk(&mut self, b: &'a [u8], mut at: usize, end: usize, depth: usize) {
        while at < end {
            let Some((Some(id), il)) = Self::vint(b, at, true) else { return };
            let Some((size, sl)) = Self::vint(b, at + il, false) else { return };
            let start = at + il + sl;
            let stop = size.map_or(end, |s| (start as u64).saturating_add(s).min(end as u64) as usize);
            match id {
                // Segment, Tracks, Cluster, BlockGroup: go in
                0x1853_8067 | 0x1654_AE6B | 0x1F43_B675 | 0xA0 if depth < 6 => self.walk(b, start, stop, depth + 1),
                // TrackEntry: its number, codec and CodecPrivate
                0xAE if depth < 6 => {
                    let mut t = Mkv { track: None, private: Vec::new(), blocks: Vec::new() };
                    t.entry(b, start, stop);
                    if t.track.is_some() && self.track.is_none() {
                        self.track = t.track;
                        self.private = t.private;
                    }
                }
                // SimpleBlock, Block: the track (a vint), 2 bytes of time, 1 of flags, the data
                0xA3 | 0xA1 => {
                    if let Some((Some(track), tl)) = Self::vint(b, start, false) {
                        if start + tl + 3 <= stop {
                            self.blocks.push((track, &b[start + tl + 3..stop]));
                        }
                    }
                }
                _ => {}
            }
            at = stop;
        }
    }

    /// A TrackEntry's TrackNumber (0xD7), CodecID (0x86) and CodecPrivate (0x63A2): the track
    /// kept only when its codec is V_AV1.
    fn entry(&mut self, b: &[u8], mut at: usize, end: usize) {
        let (mut number, mut av1, mut private) = (None, false, Vec::new());
        while at < end {
            let Some((Some(id), il)) = Self::vint(b, at, true) else { return };
            let Some((Some(size), sl)) = Self::vint(b, at + il, false) else { return };
            let start = at + il + sl;
            let stop = (start as u64).saturating_add(size).min(end as u64) as usize;
            let data = &b[start..stop];
            match id {
                0xD7 => number = Some(data.iter().fold(0u64, |v, &x| (v << 8) | x as u64)),
                0x86 => av1 = data == b"V_AV1",
                0x63A2 => private = data.to_vec(),
                _ => {}
            }
            at = stop;
        }
        if av1 {
            self.track = number;
            self.private = private;
        }
    }
}

/// MD5 of `data` (RFC 1321 section 3; phai-crypto's, Phai's own).
fn md5(data: &[u8]) -> [u8; 16] {
    let t: [u32; 64] = core::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32);
    const SHIFT: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut s = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let bits = (data.len() as u64).wrapping_mul(8);
    let mut tail = data[data.len() / 64 * 64..].to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&bits.to_le_bytes());
    for chunk in data[..data.len() / 64 * 64].chunks_exact(64).chain(tail.chunks_exact(64)) {
        let x: [u32; 16] = core::array::from_fn(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]));
        let [mut a, mut b, mut c, mut d] = s;
        for i in 0..64 {
            let (f, k) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((b & d) | (c & !d), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let n = b.wrapping_add(a.wrapping_add(f).wrapping_add(t[i]).wrapping_add(x[k]).rotate_left(SHIFT[i / 16][i % 4]));
            a = d;
            d = c;
            c = b;
            b = n;
        }
        s = [s[0].wrapping_add(a), s[1].wrapping_add(b), s[2].wrapping_add(c), s[3].wrapping_add(d)];
    }
    let mut out = [0u8; 16];
    for (i, w) in s.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// The readers above, on what they will meet: RFC 1321's examples, and a Matroska file made
/// here with a block of each kind, an unknown-size cluster and a track of another codec first.
#[test]
fn the_tests_own_readers() {
    for (m, want) in [("", "d41d8cd98f00b204e9800998ecf8427e"), ("abc", "900150983cd24fb0d6963f7d28e17f72"), ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "57edf4a22be3c955ac49da2e2107b67a")] {
        assert_eq!(hex(&md5(m.as_bytes())), want, "{m:?}");
    }
    let el = |id: &[u8], data: &[u8]| -> Vec<u8> { [id, &[0x01], &(data.len() as u64).to_be_bytes()[1..], data].concat() };
    let opus = [el(&[0xD7], &[1]), el(&[0x86], b"A_OPUS")].concat();
    let av1 = [el(&[0xD7], &[2]), el(&[0x86], b"V_AV1"), el(&[0x63, 0xA2], &[0x81, 0, 0, 0, 0x0A])].concat();
    let tracks = el(&[0x16, 0x54, 0xAE, 0x6B], &[el(&[0xAE], &opus), el(&[0xAE], &av1)].concat());
    let simple = el(&[0xA3], &[0x82, 0, 0, 0x80, 1, 2, 3]);
    let other = el(&[0xA3], &[0x81, 0, 0, 0x80, 9]);
    let group = el(&[0xA0], &el(&[0xA1], &[0x82, 0, 1, 0, 4, 5]));
    // a cluster of unknown size (all ones) runs to its parent's end
    let cluster = [&[0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF][..], &simple, &other, &group].concat();
    let file = [el(&[0x1A, 0x45, 0xDF, 0xA3], &[]), el(&[0x18, 0x53, 0x80, 0x67], &[tracks, cluster].concat())].concat();
    let (private, blocks) = demux(&file);
    assert_eq!(private, [0x81, 0, 0, 0, 0x0A]);
    assert_eq!(blocks, [&[1u8, 2, 3][..], &[4, 5]]);
    // IVF: two frames, the second cut short
    let mut ivf = b"DKIF\0\0\x20\0AV01".to_vec();
    ivf.resize(32, 0);
    ivf.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 8, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(demux(&ivf).1, [&[7u8, 8][..], &[1]]);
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

/// The size a vector's name gives (`size-WxH`), or the quantizer vectors' 352x288 (8-bit) and 640x360 (10-bit).
fn size_from_name(name: &str) -> Option<(u32, u32)> {
    if let Some(i) = name.find("size-") {
        let rest = &name[i + 5..];
        let rest = rest.split('.').next()?;
        let (w, h) = rest.split_once('x')?;
        return Some((w.parse().ok()?, h.parse().ok()?));
    }
    if name.contains("b8-00-quantizer") {
        return Some((352, 288));
    }
    if name.contains("b10-00-quantizer") {
        return Some((640, 360));
    }
    None
}

/// Phase 1: every vector's OBUs and headers read, the frames it shows counted against its .md5,
/// the sizes against its name and the bit depth against b8 / b10.
#[test]
fn every_vectors_headers_parse() {
    let mut n = 0;
    let mut frames = 0;
    for path in all_vectors() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let want = md5_lines(&path);
        let mut d = Decoder::new();
        d.set_headers_only(true);
        let mut shown = Vec::new();
        for (i, p) in packets(&bytes).into_iter().enumerate() {
            match d.decode(p) {
                Ok(f) => shown.extend(f.into_iter().map(|f| (f.width, f.height, f.bit_depth))),
                Err(e) => panic!("{name}: packet {i}: {e}"),
            }
        }
        assert_eq!(shown.len(), want.len(), "{name}: frames shown");
        if let Some((w, h)) = size_from_name(&name) {
            for (i, s) in shown.iter().enumerate() {
                assert_eq!((s.0, s.1), (w, h), "{name}: frame {i}'s size");
            }
        }
        let depth = if name.contains("-b10-") { 10 } else { 8 };
        assert!(shown.iter().all(|s| s.2 == depth), "{name}: bit depth");
        n += 1;
        frames += shown.len();
    }
    println!("{n} vectors, {frames} frames: headers read, counts and sizes as their .md5 and names say");
    assert!(n > 0);
}

/// Annex B (length-delimited): a low-overhead temporal unit written again as Annex B decodes to
/// the same headers.
#[test]
fn annex_b_gives_the_same_frames() {
    let Some(path) = all_vectors().into_iter().find(|p| p.to_string_lossy().contains("size-16x18")) else { return };
    let bytes = std::fs::read(&path).unwrap();
    let mut a = Decoder::new();
    a.set_headers_only(true);
    let mut b = Decoder::new();
    b.set_headers_only(true);
    b.set_annex_b(true);
    for p in packets(&bytes) {
        let fa = a.decode(p).unwrap();
        let fb = b.decode(&to_annex_b(p)).unwrap();
        assert_eq!(fa.len(), fb.len());
        for (x, y) in fa.iter().zip(&fb) {
            assert_eq!((x.width, x.height), (y.width, y.height));
        }
    }
}

fn leb(mut v: usize, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

/// A low-overhead temporal unit as Annex B's temporal_unit (one frame_unit holding all OBUs,
/// each without its size field).
fn to_annex_b(tu: &[u8]) -> Vec<u8> {
    let obus = obu::split_low_overhead(tu).unwrap();
    let mut fu = Vec::new();
    for o in obus {
        let mut one = vec![(o.kind << 3) | if o.has_extension { 4 } else { 0 }];
        if o.has_extension {
            one.push(((o.temporal_id << 5) | (o.spatial_id << 3)) as u8);
        }
        one.extend_from_slice(o.payload);
        leb(one.len(), &mut fu);
        fu.extend(one);
    }
    let mut tu_out = Vec::new();
    leb(fu.len(), &mut tu_out);
    tu_out.extend(fu);
    let mut out = Vec::new();
    leb(tu_out.len(), &mut out);
    out.extend(tu_out);
    out
}

fn hex(d: &[u8; 16]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// One vector decoded: frames matching their MD5, frames expected, and the first that did not
/// (or the error), checking at most `max` frames.
pub(crate) fn run_vector(path: &Path, max: usize, threads: usize) -> (usize, usize, Option<String>) {
    let bytes = std::fs::read(path).unwrap();
    let want = md5_lines(path);
    let mut d = Decoder::new();
    d.set_threads(threads);
    let mut shown = 0;
    let mut matched = 0;
    let mut first_bad = None;
    'outer: for (i, p) in packets(&bytes).into_iter().enumerate() {
        match d.decode(p) {
            Ok(frames) => {
                for f in frames {
                    if shown >= max {
                        break 'outer;
                    }
                    if let Some(dir) = std::env::var_os("PHAI_AV1_DUMP") {
                        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                        let (w, h) = f.plane_size(0);
                        let sh = f.bit_depth - 8;
                        let g: Vec<u8> = (0..h).flat_map(|y| f.planes[0][y * w..y * w + w].iter().map(move |&v| (v >> sh) as u8)).collect();
                        write_png(&Path::new(&dir).join(format!("{name}-{shown}.png")), w, h, &g);
                    }
                    let got = hex(&md5(&frame_bytes(&f)));
                    if want.get(shown).is_some_and(|w| *w == got) {
                        matched += 1;
                    } else if first_bad.is_none() {
                        first_bad = Some(format!("frame {shown} (packet {i}) differs"));
                    }
                    shown += 1;
                }
            }
            Err(e) => {
                if first_bad.is_none() {
                    first_bad = Some(format!("packet {i}: {e}"));
                }
                if shown >= max {
                    break;
                }
            }
        }
        if shown >= max {
            break;
        }
    }
    (matched, want.len().min(max), first_bad)
}

/// Phase 4's first step: the lossless key frames (quantizer-00, no loop filter, CDEF or loop
/// restoration) MD5-exact, 8-bit and 10-bit.
#[test]
fn lossless_key_frames_match() {
    let mut n = 0;
    for path in all_vectors().into_iter().filter(|p| p.to_string_lossy().contains("00-quantizer-00")) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (m, want, bad) = run_vector(&path, 1, 1);
        assert_eq!(m, want, "{name}: {bad:?}");
        n += 1;
    }
    println!("{n} lossless key frames MD5-exact");
}

/// Phase 4's milestone: the first (key) frame of every quantizer vector, 8-bit and 10-bit,
/// MD5-exact (each with the loop filter, CDEF and loop restoration its header asks for).
#[test]
fn quantizer_key_frames_match() {
    let mut n = 0;
    for path in all_vectors().into_iter().filter(|p| p.to_string_lossy().contains("-00-quantizer-")) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (m, want, bad) = run_vector(&path, 1, 1);
        assert_eq!(m, want, "{name}: {bad:?}");
        n += 1;
    }
    println!("{n} quantizer key frames MD5-exact");
}

/// The vectors kept in the crate (tests/av1): every frame MD5-exact, on one thread and on four.
#[test]
fn own_vectors_match() {
    let Ok(rd) = std::fs::read_dir(own_dir()) else { panic!("tests/av1 is missing") };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("ivf" | "mkv"))).collect();
    paths.sort();
    assert!(!paths.is_empty());
    let mut frames = 0;
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        for threads in [1, 4] {
            let (m, want, bad) = run_vector(path, usize::MAX, threads);
            assert_eq!(m, want, "{name} on {threads} thread(s): {bad:?}");
            if threads == 1 {
                frames += m;
            }
        }
    }
    println!("{} vectors in tests/av1, {frames} frames MD5-exact on 1 and 4 threads", paths.len());
}

/// Every frame the same on 1, 2, 3 and 8 threads (tiles, CDEF and loop restoration on threads),
/// for the vectors at hand with several tiles or the largest frames.
#[test]
fn threads_give_the_same_frames() {
    let pick = ["allintra", "svc-L2T2-2", "quantizer-40", "mfmv", "cdfupdate"];
    let mut n = 0;
    for path in all_vectors().into_iter().filter(|p| pick.iter().any(|k| p.to_string_lossy().contains(k))) {
        let bytes = std::fs::read(&path).unwrap();
        let pk = packets(&bytes);
        let decode = |threads: usize| -> Vec<Vec<u8>> {
            let mut d = Decoder::new();
            d.set_threads(threads);
            pk.iter().take(12).flat_map(|p| d.decode(p).unwrap()).map(|f| frame_bytes(&f)).collect()
        };
        let one = decode(1);
        for t in [2, 3, 8] {
            assert!(decode(t) == one, "{}: {t} threads differ from 1", path.display());
        }
        n += 1;
    }
    println!("{n} vectors: the same frames on 1, 2, 3 and 8 threads");
}

/// A stream that lies or is cut short gives an error or a frame, never a panic or a hang:
/// each vector's packets cut at many lengths, and with bits flipped (a fixed pseudo-random
/// sequence, so a failure can be found again), fed to one decoder after another.
#[test]
fn broken_packets_never_panic() {
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let Ok(rd) = std::fs::read_dir(own_dir()) else { panic!("tests/av1 is missing") };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("ivf" | "mkv"))).collect();
    paths.sort();
    let started = std::time::Instant::now();
    let mut tries = 0;
    for path in &paths {
        let bytes = std::fs::read(path).unwrap();
        let pk = packets(&bytes);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        for round in 0..6 {
            let mut d = Decoder::new();
            d.set_threads(1 + round % 3);
            for (i, p) in pk.iter().enumerate().take(6) {
                let mut q = p.to_vec();
                match round {
                    // cut short
                    0 => q.truncate(q.len() * 2 / 3),
                    1 => q.truncate(q.len().saturating_sub(1 + (next() as usize % 8))),
                    // bits flipped, few or many
                    2 | 3 => {
                        let flips = if round == 2 { 1 } else { 1 + q.len() / 16 };
                        for _ in 0..flips {
                            if q.is_empty() {
                                break;
                            }
                            let at = next() as usize % q.len();
                            q[at] ^= 1 << (next() % 8);
                        }
                    }
                    // bytes after the headers only, so the tiles read garbage
                    4 => {
                        for b in q.iter_mut().skip(16) {
                            *b = next() as u8;
                        }
                    }
                    // a good packet, then the same one again cut in the middle of its tiles
                    _ => q.truncate(q.len() / 2 + 1),
                }
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.decode(&q)));
                assert!(r.is_ok(), "{name}: round {round}, packet {i} panicked");
                tries += 1;
            }
        }
    }
    println!("{tries} broken packets: errors or frames, no panic, {:.1}s", started.elapsed().as_secs_f64());
}

const FILM: &str = r"D:\Project.Rust\specs-dl\av1\films\bbb_1080p_10s_5MB_av1.webm";

/// The 1080p film used to measure speed (Big Buck Bunny, kept outside the crate), or a note.
fn film() -> Option<PathBuf> {
    let p = std::env::var_os("PHAI_AV1_FILM").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(FILM));
    if p.is_file() {
        Some(p)
    } else {
        println!("note: {} is not here; the film is skipped", p.display());
        None
    }
}

/// A file's AV1 packets, with the track's av1C configuration OBUs first (as the player gives
/// them: AV1-ISOBMFF 2.3, 4 bytes then the OBUs), at most `max` frames.
fn film_packets(bytes: &[u8], max: usize) -> Vec<Vec<u8>> {
    let (private, frames) = demux(bytes);
    let mut v = Vec::new();
    if private.len() > 4 && private[0] == 0x81 {
        v.push(private[4..].to_vec());
    }
    v.extend(frames.into_iter().take(max).map(<[u8]>::to_vec));
    v
}

/// Decodes the packets on `threads` threads: (frames, samples of luma, seconds), best of `runs`.
fn time_decode(pk: &[Vec<u8>], threads: usize, runs: usize) -> (usize, u64, f64) {
    let mut best = f64::MAX;
    let mut n = 0;
    let mut px = 0u64;
    for _ in 0..runs {
        let mut d = Decoder::new();
        d.set_threads(threads);
        n = 0;
        px = 0;
        let t = std::time::Instant::now();
        for p in pk {
            for f in d.decode(p).unwrap_or_default() {
                px += f.width as u64 * f.height as u64;
                n += 1;
            }
        }
        best = best.min(t.elapsed().as_secs_f64());
    }
    (n, px, best)
}

/// Speed (release builds, `--ignored --nocapture --test-threads 1`): megapixels of luma decoded
/// a second, the best of several runs (other programs share the machine), on 1, 4 and 8
/// threads, for each kind of vector and the 1080p film; then, with PHAI_AV1_STAGES=N, where
/// the time goes on N threads (per-tile stages are processor time summed over the threads;
/// TileWall, the post-filters and Frame are wall time). PHAI_AV1_FRAMES limits the film's
/// frames (all by default), PHAI_AV1_RUNS the runs (3), PHAI_AV1_THREAD_COUNTS the thread
/// counts (1,4,8).
#[test]
#[ignore]
fn speed() {
    let runs: usize = std::env::var("PHAI_AV1_RUNS").ok().and_then(|t| t.parse().ok()).unwrap_or(3);
    let film_frames: usize = std::env::var("PHAI_AV1_FRAMES").ok().and_then(|t| t.parse().ok()).unwrap_or(usize::MAX);
    let mut sets: Vec<(String, Vec<Vec<u8>>)> = Vec::new();
    for key in ["b8-00-quantizer-40", "b10-00-quantizer-40", "allintra", "mfmv", "b8-23-film_grain"] {
        let Some(path) = all_vectors().into_iter().find(|p| p.to_string_lossy().contains(key)) else { continue };
        let bytes = std::fs::read(&path).unwrap();
        sets.push((path.file_name().unwrap().to_string_lossy().into_owned(), packets(&bytes).into_iter().map(<[u8]>::to_vec).collect()));
    }
    if let Some(p) = film() {
        let bytes = std::fs::read(&p).unwrap();
        sets.push((p.file_name().unwrap().to_string_lossy().into_owned(), film_packets(&bytes, film_frames)));
    }
    let only = std::env::var("PHAI_AV1_ONLY").ok();
    for (name, pk) in &sets {
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        let mut line = String::new();
        let counts: Vec<usize> = std::env::var("PHAI_AV1_THREAD_COUNTS").ok().map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![1, 4, 8]);
        for &threads in &counts {
            let (n, px, s) = time_decode(pk, threads, runs);
            line += &format!("  {threads}t: {:.1} Mpx/s {:.1} fps", px as f64 / s / 1e6, n as f64 / s);
        }
        println!("{name}:{line}");
        if let Some(st_threads) = std::env::var("PHAI_AV1_STAGES").ok().and_then(|t| t.parse::<usize>().ok()) {
            super::prof::start(true);
            let (_, _, s) = time_decode(pk, st_threads.max(1), 1);
            super::prof::start(false);
            let st = super::prof::read();
            let get = |k: &str| st.iter().find(|(x, _)| format!("{x:?}") == k).map_or(0.0, |v| v.1);
            let inner = get("Coeffs") + get("MvPred") + get("Intra") + get("Inter") + get("Recon");
            let mut parts = format!("    {st_threads} thread(s) {s:.2}s: parse {:.0}%", (get("Tiles") - inner) / s * 100.0);
            for (k, v) in &st {
                if !matches!(k, super::prof::Stage::Tiles) && *v > 0.0 {
                    // Warp and Obmc are inside Inter
                    parts += &format!(", {k:?} {:.0}%", v / s * 100.0);
                }
            }
            println!("{parts}");
            let calls: Vec<String> = super::prof::calls().iter().filter(|c| c.1 > 0).map(|(k, n)| format!("{k:?} {n}")).collect();
            println!("    calls: {}", calls.join(", "));
            for t in super::prof::tools() {
                println!("    uses: {t}");
            }
        }
    }
}

/// The 1080p film (when it is here): the same frames on 1, 4 and 8 threads (its first 48 frames,
/// or PHAI_AV1_FRAMES), with one digest of them all to compare with another run.
#[test]
#[ignore]
fn film_same_on_threads() {
    let Some(p) = film() else { return };
    let max: usize = std::env::var("PHAI_AV1_FRAMES").ok().and_then(|t| t.parse().ok()).unwrap_or(48);
    let bytes = std::fs::read(&p).unwrap();
    let pk = film_packets(&bytes, max);
    let decode = |threads: usize| -> Vec<String> {
        let mut d = Decoder::new();
        d.set_threads(threads);
        pk.iter().flat_map(|p| d.decode(p).unwrap()).map(|f| hex(&md5(&frame_bytes(&f)))).collect()
    };
    let one = decode(1);
    assert!(!one.is_empty());
    for t in [4, 8] {
        assert_eq!(decode(t), one, "{t} threads differ from 1");
    }
    // one digest of all the frames, to compare runs (PHAI_SIMD=plain against the SIMD)
    let all = hex(&md5(one.concat().as_bytes()));
    println!("{} frames of the film the same on 1, 4 and 8 threads (all frames' MD5s: {all})", one.len());
}

/// Every vector, frame by frame: prints what matches (run by hand, `--ignored --nocapture`).
#[test]
#[ignore]
fn every_vector_report() {
    let threads = std::env::var("PHAI_AV1_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(1);
    let (mut vm, mut vn, mut fm, mut fn_) = (0, 0, 0, 0);
    for path in all_vectors() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let t = std::time::Instant::now();
        let r = std::panic::catch_unwind(|| run_vector(&path, usize::MAX, threads));
        let (m, want, bad) = r.unwrap_or((0, 0, Some("panicked".into())));
        println!("{name}: {m}/{want} {:.2}s {}", t.elapsed().as_secs_f64(), bad.unwrap_or_default());
        vn += 1;
        vm += (m == want && want > 0) as usize;
        fm += m;
        fn_ += want;
    }
    println!("vectors exact {vm}/{vn}, frames exact {fm}/{fn_}");
}

/// A grey PNG (stored deflate blocks), to look at a frame while debugging.
pub(crate) fn write_png(path: &Path, w: usize, h: usize, g: &[u8]) {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc(&body).to_be_bytes());
    }
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&g[y * w..y * w + w]);
    }
    let mut z = vec![0x78, 0x01];
    for (i, part) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        z.push(last as u8);
        z.extend_from_slice(&(part.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(part.len() as u16)).to_le_bytes());
        z.extend_from_slice(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out).unwrap();
}
