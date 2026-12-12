//! The streaming reader against the in-memory one (`crate::open`, the reference), on films made
//! here by tiny writers and on the real files of this machine when they are there.

use super::*;
use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;

type Got3 = (u32, u64, bool, u64, Vec<u8>);

/// Every frame of a file, read by the streaming reader (an error fails the test).
fn streamed<R: Read + Seek>(d: &mut Demuxer<R>) -> Vec<Frame> {
    let mut out = Vec::new();
    for f in d.by_ref() {
        out.push(f.unwrap_or_else(|e| panic!("frame {}: {e}", out.len())));
    }
    out
}

fn tuple(f: &Frame) -> Got3 {
    (f.track, f.pts_ns, f.keyframe, f.offset, f.data.clone())
}

/// The reference's frames in the file's order.
fn reference(b: &[u8]) -> Vec<Got3> {
    let c = crate::open(b).unwrap();
    let mut p = c.packets.clone();
    p.sort_by_key(|p| p.offset);
    p.iter().map(|p| (p.track, p.pts_ns, p.keyframe, p.offset as u64, b[p.offset..p.offset + p.size].to_vec())).collect()
}

fn open_mem(b: &[u8]) -> Demuxer<Cursor<Vec<u8>>> {
    Demuxer::open(Cursor::new(b.to_vec())).unwrap()
}

/// The two readers give the same frames, the same tracks and the same length.
fn same_as_reference(b: &[u8], what: &str) -> Vec<Frame> {
    same_as(b, b, what)
}

/// The streaming reader on `b` gives what the in-memory reader gives on `r` (the same film laid
/// out as the in-memory reader reads it: its offsets the same).
fn same_as(b: &[u8], r: &[u8], what: &str) -> Vec<Frame> {
    let mut d = open_mem(b);
    let c = crate::open(r).unwrap();
    assert_eq!(d.tracks(), &c.tracks[..], "{what}: tracks");
    assert_eq!(d.format(), c.format, "{what}: format");
    assert_eq!(d.duration_ns(), c.duration_ns, "{what}: duration");
    let got = streamed(&mut d);
    let want = reference(r);
    assert_eq!(got.len(), want.len(), "{what}: how many frames");
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        assert_eq!(&tuple(g), w, "{what}: frame {i}");
    }
    got
}

// ---------------------------------------------------------------- a tiny Matroska writer

fn id_bytes(id: u64) -> Vec<u8> {
    let b = id.to_be_bytes();
    let skip = b.iter().take_while(|&&c| c == 0).count();
    b[skip..].to_vec()
}

/// An element with an 8-byte size.
fn el(id: u64, body: &[u8]) -> Vec<u8> {
    [id_bytes(id), vec![0x01], (body.len() as u64).to_be_bytes()[1..].to_vec(), body.to_vec()].concat()
}

/// An element of unknown size.
fn el_unknown(id: u64, body: &[u8]) -> Vec<u8> {
    [id_bytes(id), vec![0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], body.to_vec()].concat()
}

fn u(id: u64, v: u64) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}

fn st(id: u64, s: &str) -> Vec<u8> {
    el(id, s.as_bytes())
}

/// A block: track, time against the cluster, flags, data (already laced).
fn block(track: u8, rel: i16, flags: u8, data: &[u8]) -> Vec<u8> {
    [vec![0x80 | track], rel.to_be_bytes().to_vec(), vec![flags], data.to_vec()].concat()
}

fn payload(track: u32, g: u64, len: usize) -> Vec<u8> {
    let mut v = vec![track as u8];
    v.extend_from_slice(&g.to_be_bytes());
    v.extend((0..len).map(|i| (i as u64 * 7 + g * 13 + track as u64) as u8));
    v
}

/// Laced audio: three frames of different sizes (fixed lacing: of the same size).
fn lace(kind: u32, g: u64) -> (u8, Vec<u8>) {
    let a = payload(2, g * 3, 5 + (g % 4) as usize);
    let b = payload(2, g * 3 + 1, if g.is_multiple_of(5) { 300 } else { 30 } + (g % 3) as usize);
    let c = payload(2, g * 3 + 2, 7);
    match kind % 3 {
        0 => {
            // Xiph
            let mut h = vec![2u8];
            for s in [a.len(), b.len()] {
                h.extend(std::iter::repeat_n(255u8, s / 255));
                h.push((s % 255) as u8);
            }
            (0x02, [h, a, b, c].concat())
        }
        1 => {
            // EBML: the first size, then the difference (14-bit, bias 8191)
            let d = b.len() as i64 - a.len() as i64 + 8191;
            let h = vec![2u8, 0x80 | a.len() as u8, 0x40 | (d >> 8) as u8, d as u8];
            (0x06, [h, a, b, c].concat())
        }
        _ => {
            let a = payload(2, g * 3, 9);
            let b = payload(2, g * 3 + 1, 9);
            let c = payload(2, g * 3 + 2, 9);
            (0x04, [vec![2u8], a, b, c].concat())
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Opt {
    webm: bool,
    seg_unknown: bool,
    cl_unknown: bool,
    cues: bool,
    seekhead: bool,
    no_duration: bool,
    clusters: u64,
    /// DefaultDuration on the laced audio track (the reference gives laced frames one time).
    laced_dd: bool,
    /// Tracks 4 (header stripping) and 5 (zlib).
    encodings: bool,
    /// A Void this long before the clusters (its body zeros, given as a gap).
    gap: u64,
}

/// A piece of a file: bytes, or zeros not held.
#[derive(Clone)]
enum Piece {
    Bytes(Vec<u8>),
    Zeros(u64),
}

/// A film: video (1, 25 a second, a key frame every 12, some in BlockGroups with a
/// ReferenceBlock), laced audio (2, three lacings in turn, the first block of each cluster
/// 5 ms before it), subtitles (3, BlockGroups with a BlockDuration), clusters of a second; Void,
/// CRC-32 and Tags on the way.
fn film_pieces(o: Opt) -> Vec<Piece> {
    let header = el(0x1A45DFA3, &[u(0x4286, 1), st(0x4282, if o.webm { "webm" } else { "matroska" })].concat());
    let mut info = u(0x2AD7B1, 1_000_000);
    if !o.no_duration {
        info.extend(el(0x4489, &((o.clusters * 1000) as f64).to_be_bytes()));
    }
    let info = el(0x1549A966, &info);
    let video = el(0xAE, &[u(0xD7, 1), u(0x83, 1), st(0x86, "V_VP9"), st(0x536E, "ภาพ"), el(0xE0, &[u(0xB0, 640), u(0xBA, 360)].concat())].concat());
    let mut audio = [u(0xD7, 2), u(0x83, 2), st(0x86, "A_OPUS"), el(0x63A2, b"OpusHead"), st(0x22B59C, "tha"), u(0x56AA, 6_500_000), u(0x56BB, 80_000_000), el(0xE1, &[el(0xB5, &48000.0f64.to_be_bytes()), u(0x9F, 2)].concat())].concat();
    if o.laced_dd {
        audio.extend(u(0x23E383, 10_000_000));
    }
    let audio = el(0xAE, &audio);
    let subs = el(0xAE, &[u(0xD7, 3), u(0x83, 17), st(0x86, "S_TEXT/UTF8"), u(0x88, 0), u(0x55AA, 1), st(0x536E, "ไทย")].concat());
    let mut tracks = [video, audio, subs].concat();
    if o.encodings {
        let strip = el(0x6D80, &el(0x6240, &el(0x5034, &[u(0x4254, 3), el(0x4255, &[0x0B, 0x77])].concat())));
        tracks.extend(el(0xAE, &[u(0xD7, 4), u(0x83, 2), st(0x86, "A_AC3"), strip].concat()));
        let zlib = el(0x6D80, &el(0x6240, &el(0x5034, &u(0x4254, 0))));
        tracks.extend(el(0xAE, &[u(0xD7, 5), u(0x83, 2), st(0x86, "A_FLAC"), zlib].concat()));
    }
    let tracks = el(0x1654AE6B, &tracks);
    let tags = el(0x1254C367, &el(0x7373, &st(0x45A3, "not read")));
    let void = el(0xEC, &[0u8; 10]);
    // the segment's start: [SeekHead] Void Info Tracks Tags [gap Void], then the clusters
    let seekhead_len = el(0x114D9B74, &[0u64; 3].iter().map(|_| el(0x4DBB, &[el(0x53AB, &[0, 0, 0, 0]), u(0x53AC, 0)].concat())).collect::<Vec<_>>().concat()).len() as u64;
    let lead = if o.seekhead { seekhead_len } else { 0 };
    let info_at = lead + void.len() as u64;
    let tracks_at = info_at + info.len() as u64;
    let mut before = [void.clone(), info.clone(), tracks.clone(), tags].concat();
    let gap_head = if o.gap > 0 { [vec![0xEC, 0x01], o.gap.to_be_bytes()[1..].to_vec()].concat() } else { Vec::new() };
    let clusters_at = lead + before.len() as u64 + gap_head.len() as u64 + o.gap;
    // the clusters
    let mut clusters = Vec::new();
    let mut cues = Vec::new();
    for c in 0..o.clusters {
        let base = c * 1000;
        let mut body = u(0xE7, base);
        body.extend(el(0xBF, &[1, 2, 3, 4]));
        for i in 0..25u64 {
            let g = c * 25 + i;
            let rel = (i * 40) as i16;
            if g % 12 == 0 {
                cues.push((base + i * 40, clusters_at + clusters.len() as u64));
                body.extend(el(0xA3, &block(1, rel, 0x80, &payload(1, g, 300 + (g % 7) as usize * 13))));
            } else if g % 2 == 0 {
                body.extend(el(0xA3, &block(1, rel, 0x00, &payload(1, g, 40 + (g % 5) as usize * 11))));
            } else {
                body.extend(el(0xA0, &[el(0xA1, &block(1, rel, 0x00, &payload(1, g, 40 + (g % 5) as usize * 11))), el(0xFB, &(-40i16).to_be_bytes())].concat()));
            }
            let (flags, data) = lace((g % 3) as u32, g);
            let arel = rel - if i == 0 && c > 0 { 5 } else { 0 };
            body.extend(el(0xA3, &block(2, arel, 0x80 | flags, &data)));
            if i == 10 {
                body.extend(el(0xA0, &[el(0xA1, &block(3, rel, 0, format!("สวัสดี {c}").as_bytes())), u(0x9B, 1500)].concat()));
                body.extend(void.clone());
            }
            if o.encodings && i == 5 {
                body.extend(el(0xA3, &block(4, rel, 0x80, &payload(4, g, 20))));
                body.extend(el(0xA3, &block(5, rel, 0x80, &payload(5, g, 20))));
            }
        }
        clusters.extend(if o.cl_unknown { el_unknown(0x1F43B675, &body) } else { el(0x1F43B675, &body) });
    }
    let cues_at = clusters_at + clusters.len() as u64;
    let mut after = clusters;
    if o.cues {
        let points: Vec<u8> = cues.iter().map(|&(t, p)| el(0xBB, &[u(0xB3, t), el(0xB7, &[u(0xF7, 1), u(0xF1, p)].concat())].concat())).collect::<Vec<_>>().concat();
        after.extend(el(0x1C53BB6B, &points));
    }
    if o.seekhead {
        let entry = |id: u64, p: u64| el(0x4DBB, &[el(0x53AB, &id_bytes(id)), u(0x53AC, p)].concat());
        let sh = el(0x114D9B74, &[entry(0x1549A966, info_at), entry(0x1654AE6B, tracks_at), entry(0x1C53BB6B, if o.cues { cues_at } else { 1 << 40 })].concat());
        assert_eq!(sh.len() as u64, seekhead_len);
        before = [sh, before].concat();
    }
    let total = before.len() as u64 + gap_head.len() as u64 + o.gap + after.len() as u64;
    let seg_head = if o.seg_unknown { [id_bytes(0x18538067), vec![0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]].concat() } else { [id_bytes(0x18538067), vec![0x01], total.to_be_bytes()[1..].to_vec()].concat() };
    let mut pieces = vec![Piece::Bytes([header, seg_head, before, gap_head].concat())];
    if o.gap > 0 {
        pieces.push(Piece::Zeros(o.gap));
    }
    pieces.push(Piece::Bytes(after));
    pieces
}

fn flat(p: &[Piece]) -> Vec<u8> {
    let mut v = Vec::new();
    for x in p {
        match x {
            Piece::Bytes(b) => v.extend_from_slice(b),
            Piece::Zeros(n) => v.resize(v.len() + *n as usize, 0),
        }
    }
    v
}

fn film(o: Opt) -> Vec<u8> {
    flat(&film_pieces(o))
}

fn base() -> Opt {
    Opt { clusters: 6, ..Opt::default() }
}

/// Every way of laying a Matroska file out: the same frames as the in-memory reader.
#[test]
fn matroska_as_the_in_memory_reader_reads_it() {
    let mut n = 0;
    for bits in 0..64u32 {
        let o = Opt { webm: bits & 1 != 0, seg_unknown: bits & 2 != 0, cl_unknown: bits & 4 != 0, cues: bits & 8 != 0, seekhead: bits & 16 != 0, no_duration: bits & 32 != 0, ..base() };
        if o.cues && !o.seekhead {
            continue;
        }
        // clusters of unknown size end at the next one (RFC 8794 6.2) in the in-memory reader
        // too (it once took the first to run to the segment's end); and it reads the same
        // frames as the same film with sizes known (the same bytes but the sizes)
        let f = film(o);
        let got = same_as(&f, &f, &format!("layout {bits:06b}"));
        let r = film(Opt { cl_unknown: false, ..o });
        let (a, b) = (crate::open(&f).expect("unknown sizes"), crate::open(&r).expect("known sizes"));
        assert_eq!(a.packets, b.packets, "layout {bits:06b}: the in-memory reader, sizes unknown or known");
        n += got.len();
        assert_eq!(got.len(), 6 * 25 * 4 + 6, "video, three laced audio frames a block, a subtitle a cluster");
    }
    assert!(n > 0);
}

/// What each track says, and frames' durations: BlockDuration on subtitles, none elsewhere.
#[test]
fn matroska_track_info_and_durations() {
    let f = film(Opt { encodings: true, ..base() });
    let mut d = open_mem(&f);
    let i = d.track_info();
    assert_eq!((i[0].name.as_str(), i[0].default, i[0].forced, i[0].enabled), ("ภาพ", true, false, true));
    assert_eq!((i[1].codec_delay_ns, i[1].seek_pre_roll_ns, i[1].default_duration_ns), (6_500_000, 80_000_000, None));
    assert_eq!((i[2].name.as_str(), i[2].default, i[2].forced), ("ไทย", false, true));
    assert_eq!(i[3].problem, None);
    assert_eq!(i[4].problem, Some("zlib-compressed frames (not read yet)"));
    let all = streamed(&mut d);
    let subs: Vec<&Frame> = all.iter().filter(|f| f.track == 3).collect();
    assert_eq!(subs.len(), 6);
    for (c, s) in subs.iter().enumerate() {
        assert_eq!((s.pts_ns, s.duration_ns, s.keyframe), (c as u64 * 1_000_000_000 + 400_000_000, Some(1_500_000_000), true));
        assert_eq!(s.data, format!("สวัสดี {c}").as_bytes());
    }
    // header stripping: the two bytes put back on every frame; zlib's frames not given
    let ac3: Vec<&Frame> = all.iter().filter(|f| f.track == 4).collect();
    assert_eq!(ac3.len(), 6);
    for (c, a) in ac3.iter().enumerate() {
        assert_eq!(a.data, [&[0x0B, 0x77][..], &payload(4, c as u64 * 25 + 5, 20)].concat());
    }
    assert!(all.iter().all(|f| f.track != 5));
    assert!(all.iter().filter(|f| f.track == 1).all(|f| f.duration_ns.is_none()));
}

/// DefaultDuration on a laced track: each laced frame its own time, and a seek inside a laced
/// block lands on its frame.
#[test]
fn matroska_laced_frames_with_a_default_duration() {
    let f = film(Opt { laced_dd: true, ..base() });
    let mut d = open_mem(&f);
    let all = streamed(&mut d);
    let reference = reference(&f);
    let audio: Vec<&Frame> = all.iter().filter(|f| f.track == 2).collect();
    let ref_audio: Vec<&Got3> = reference.iter().filter(|f| f.0 == 2).collect();
    assert_eq!(audio.len(), ref_audio.len());
    for (i, (a, r)) in audio.iter().zip(&ref_audio).enumerate() {
        assert_eq!(a.pts_ns, r.1 + (i % 3) as u64 * 10_000_000, "frame {i}: the block's time and 10 ms a frame");
        assert_eq!((a.duration_ns, &a.data), (Some(10_000_000), &r.4));
    }
    // a seek to 2.025 s on the audio: the block at 1.995 s (5 ms before its cluster), its third
    // frame (2.015 s)
    let t = d.seek(2_025_000_000, 2).unwrap();
    assert_eq!(t, 2_015_000_000);
    let next = d.next().unwrap().unwrap();
    assert_eq!((next.track, next.pts_ns), (2, 2_015_000_000));
    let i = all.iter().position(|f| f.offset == next.offset).unwrap();
    for f in &all[i + 1..i + 30] {
        assert_eq!(&d.next().unwrap().unwrap(), f);
    }
}

/// The key frame a seek should land on: the latest of the track at or before the time (the
/// earliest in the file among equals), else the track's first.
fn expected_landing(all: &[Frame], ns: u64, track: u32) -> usize {
    let keys = || all.iter().enumerate().filter(|(_, f)| f.track == track && f.keyframe);
    let mut best: Option<usize> = None;
    for (i, f) in keys() {
        if f.pts_ns <= ns && best.is_none_or(|b| f.pts_ns > all[b].pts_ns) {
            best = Some(i);
        }
    }
    best.unwrap_or_else(|| keys().min_by_key(|(_, f)| f.pts_ns).unwrap().0)
}

/// Seeks to many times: the right key frame, then the file's frames from it on.
fn check_seeks<R: Read + Seek>(d: &mut Demuxer<R>, all: &[Frame], track: u32, times: impl Iterator<Item = u64>, what: &str) -> usize {
    let mut n = 0;
    if !all.iter().any(|f| f.track == track && f.keyframe) {
        // no key frame to land on: said, and nothing moved
        assert!(d.seek(0, track).is_err(), "{what}: no key frames");
        return 0;
    }
    for ns in times {
        let want = expected_landing(all, ns, track);
        let t = d.seek(ns, track).unwrap_or_else(|e| panic!("{what}: seek {ns}: {e}"));
        assert_eq!(t, all[want].pts_ns, "{what}: seek to {ns} on {track}");
        for (k, i) in (want..).take(40).enumerate() {
            let Some(f) = d.next() else {
                assert_eq!(i, all.len(), "{what}: the end too soon after seeking to {ns}");
                break;
            };
            let f = f.unwrap();
            assert_eq!(tuple(&f), tuple(&all[i]), "{what}: frame {k} after seeking to {ns}");
        }
        n += 1;
    }
    n
}

#[test]
fn matroska_seeks_with_cues_without_and_unknown_sizes() {
    for (o, what) in [
        (Opt { cues: true, seekhead: true, ..base() }, "cues"),
        (base(), "no cues"),
        (Opt { cl_unknown: true, seg_unknown: true, ..base() }, "no cues, unknown sizes"),
        (Opt { cues: true, seekhead: true, cl_unknown: true, seg_unknown: true, ..base() }, "cues, unknown sizes"),
        (Opt { clusters: 60, ..base() }, "no cues, a minute"),
    ] {
        let f = film(o);
        let mut d = open_mem(&f);
        let all = streamed(&mut d);
        let end = o.clusters * 1_000_000_000;
        let n = check_seeks(&mut d, &all, 1, (0..end + 500_000_000).step_by(37_000_000), what);
        assert!(n > 100);
        // backwards, and on the audio track (negative relative times at cluster starts)
        check_seeks(&mut d, &all, 1, (0..end).step_by(170_000_000).collect::<Vec<_>>().into_iter().rev(), what);
        check_seeks(&mut d, &all, 2, (0..end).step_by(13_000_000), what);
        // the subtitles: the latest at or before, else the first
        check_seeks(&mut d, &all, 3, (0..end).step_by(250_000_000), what);
        assert_eq!(d.damaged(), 0, "{what}");
    }
}

/// Cues that point at nothing: passed, and the binary search finds the way.
#[test]
fn matroska_lying_cues() {
    let o = Opt { cues: true, seekhead: true, ..base() };
    let pieces = film_pieces(o);
    let mut f = flat(&pieces);
    // every CueClusterPosition (id, an 8-byte size of 8, the value) moved 3 bytes on
    let mut i = 0;
    let mut n = 0;
    while i + 17 <= f.len() {
        if f[i..i + 9] == [0xF1, 0x01, 0, 0, 0, 0, 0, 0, 8] {
            let v = u64::from_be_bytes(f[i + 9..i + 17].try_into().unwrap());
            f[i + 9..i + 17].copy_from_slice(&(v + 3).to_be_bytes());
            n += 1;
        }
        i += 1;
    }
    assert_eq!(n, 13);
    let mut d = open_mem(&f);
    let all = streamed(&mut d);
    check_seeks(&mut d, &all, 1, (0..6_000_000_000).step_by(300_000_000), "lying cues");
    assert!(d.damaged() > 0);
}

/// Cut at every length: no panic, no error, and the frames are the whole file's first ones
/// (a frame cut through is not given).
#[test]
fn cut_at_every_length() {
    let mkv = film(Opt { cues: true, seekhead: true, clusters: 2, ..base() });
    let mkv_unknown = film(Opt { cl_unknown: true, seg_unknown: true, clusters: 2, ..base() });
    let (mp4, _) = mp4_film(Mp4Opt { tracks: 2, samples: 30, ..Mp4Opt::default() });
    let frag = frag_film(true).0;
    let ivf = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vp9/vp90-2-05-resize.ivf")).unwrap();
    let ivf = ivf[..ivf.len().min(6000)].to_vec();
    for (f, what) in [(mkv, "mkv"), (mkv_unknown, "mkv unknown sizes"), (mp4, "mp4"), (frag, "fragmented mp4"), (ivf, "ivf")] {
        let whole = streamed(&mut open_mem(&f));
        let mut opened = 0;
        for n in (0..f.len()).filter(|&n| n < 4000 || n % 7 == 0 || n + 64 > f.len()) {
            let Ok(mut d) = Demuxer::open(Cursor::new(f[..n].to_vec())) else { continue };
            opened += 1;
            let got = streamed(&mut d);
            assert!(got.len() <= whole.len(), "{what} cut at {n}");
            for (i, g) in got.iter().enumerate() {
                assert_eq!(tuple(g), tuple(&whole[i]), "{what} cut at {n}: frame {i}");
            }
            if n == f.len() - 1 && what != "ivf" {
                assert!(got.len() + 3 >= whole.len(), "{what}: a byte short, at most the last block missing");
            }
            // and seeking in it never fails badly
            if let Some(t) = d.tracks().first().map(|t| t.id) {
                let _ = d.seek(1_000_000_000, t);
                for f in d.by_ref() {
                    f.unwrap();
                }
            }
        }
        assert!(opened > 0, "{what}");
    }
}

/// A byte changed anywhere: never a panic, and reading ends.
#[test]
fn damaged_bytes_never_panic() {
    let mkv = film(Opt { cues: true, seekhead: true, clusters: 2, encodings: true, ..base() });
    let mkv_unknown = film(Opt { cl_unknown: true, seg_unknown: true, clusters: 2, ..base() });
    let (mp4, _) = mp4_film(Mp4Opt { tracks: 2, samples: 20, ctts: true, ..Mp4Opt::default() });
    let frag = frag_film(true).0;
    for f in [mkv, mkv_unknown, mp4, frag] {
        for i in (0..f.len()).filter(|&i| i < 1500 || i % 13 == 0) {
            for x in [0xFF, 0x80, 0x01] {
                let mut g = f.clone();
                g[i] ^= x;
                let Ok(mut d) = Demuxer::open(Cursor::new(g.clone())) else { continue };
                let mut n = 0;
                for r in d.by_ref() {
                    if let Ok(fr) = r {
                        assert!(fr.data.len() as u64 <= FRAME_MOST + 16);
                    }
                    n += 1;
                    assert!(n < 100_000, "byte {i}: reading must end");
                }
                let ids: Vec<u32> = d.tracks().iter().map(|t| t.id).collect();
                for t in ids {
                    for ns in [0, 500_000_000, 1_500_000_000, u64::MAX] {
                        let _ = d.seek(ns, t);
                        let _ = d.next();
                    }
                }
            }
        }
    }
}

/// A file still being written: what is there is read, then the end; asked again after it grew,
/// the rest.
#[test]
fn a_file_that_grows() {
    #[derive(Clone)]
    struct Growing(Rc<RefCell<Vec<u8>>>, u64);
    impl Read for Growing {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let b = self.0.borrow();
            let at = (self.1 as usize).min(b.len());
            let n = out.len().min(b.len() - at);
            out[..n].copy_from_slice(&b[at..at + n]);
            self.1 += n as u64;
            Ok(n)
        }
    }
    impl Seek for Growing {
        fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
            self.1 = match p {
                SeekFrom::Start(n) => n,
                SeekFrom::End(d) => (self.0.borrow().len() as i64 + d) as u64,
                SeekFrom::Current(d) => (self.1 as i64 + d) as u64,
            };
            Ok(self.1)
        }
    }
    // (the moov first and within the first third)
    let (mp4, _) = mp4_film(Mp4Opt { tracks: 2, samples: 300, ..Mp4Opt::default() });
    for (f, what) in [(film(Opt { cl_unknown: true, seg_unknown: true, ..base() }), "mkv"), (film(base()), "mkv known sizes"), (mp4, "mp4")] {
        let whole = streamed(&mut open_mem(&f));
        let shared = Rc::new(RefCell::new(f[..f.len() / 3].to_vec()));
        let mut d = Demuxer::open(Growing(shared.clone(), 0)).unwrap();
        let mut got = streamed(&mut d);
        assert!(got.len() < whole.len(), "{what}");
        shared.borrow_mut().extend_from_slice(&f[f.len() / 3..f.len() * 2 / 3]);
        got.extend(streamed(&mut d));
        shared.borrow_mut().extend_from_slice(&f[f.len() * 2 / 3..]);
        got.extend(streamed(&mut d));
        assert_eq!(got.len(), whole.len(), "{what}");
        assert!(got.iter().zip(&whole).all(|(a, b)| a == b), "{what}");
    }
}

// ---------------------------------------------------------------- past 4 GiB, without memory

/// A file of pieces, zeros not held: a Read + Seek of any length.
struct Sparse {
    pieces: Vec<(u64, Piece)>,
    len: u64,
    pos: u64,
    /// How many bytes were read (to see that the zeros were not read through).
    read: u64,
}

impl Sparse {
    fn new(p: Vec<Piece>) -> Sparse {
        let mut at = 0;
        let mut pieces = Vec::new();
        for x in p {
            let n = match &x {
                Piece::Bytes(b) => b.len() as u64,
                Piece::Zeros(n) => *n,
            };
            pieces.push((at, x));
            at += n;
        }
        Sparse { pieces, len: at, pos: 0, read: 0 }
    }
}

impl Read for Sparse {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.len || out.is_empty() {
            return Ok(0);
        }
        let i = self.pieces.partition_point(|(at, _)| *at <= self.pos) - 1;
        let (at, p) = &self.pieces[i];
        let into = self.pos - at;
        let n = match p {
            Piece::Bytes(b) => {
                let n = out.len().min(b.len() - into as usize);
                out[..n].copy_from_slice(&b[into as usize..into as usize + n]);
                n
            }
            Piece::Zeros(z) => {
                let n = (out.len() as u64).min(z - into) as usize;
                out[..n].fill(0);
                n
            }
        };
        self.pos += n as u64;
        self.read += n as u64;
        Ok(n)
    }
}

impl Seek for Sparse {
    fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
        self.pos = match p {
            SeekFrom::Start(n) => n,
            SeekFrom::End(d) => self.len.saturating_add_signed(d),
            SeekFrom::Current(d) => self.pos.saturating_add_signed(d),
        };
        Ok(self.pos)
    }
}

const GAP: u64 = 5 << 30;

#[test]
fn matroska_past_4_gib() {
    for o in [Opt { cues: true, seekhead: true, ..base() }, base(), Opt { cl_unknown: true, seg_unknown: true, ..base() }] {
        // the same film with a small gap is the reference
        let small = film(Opt { gap: 1000, ..o });
        let want = streamed(&mut open_mem(&small));
        let mut d = Demuxer::open(Sparse::new(film_pieces(Opt { gap: GAP, ..o }))).unwrap();
        assert_eq!(d.duration_ns(), 6_000_000_000);
        let got = streamed(&mut d);
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(&want) {
            assert_eq!((g.track, g.pts_ns, g.keyframe, &g.data), (w.track, w.pts_ns, w.keyframe, &w.data));
            assert_eq!(g.offset, w.offset + GAP - 1000);
            assert!(g.offset > 4 << 30);
        }
        let shifted: Vec<Frame> = want.iter().map(|w| Frame { offset: w.offset + GAP - 1000, ..w.clone() }).collect();
        check_seeks(&mut d, &shifted, 1, (0..6_000_000_000).step_by(90_000_000), "past 4 GiB");
        let src = d.into_inner();
        assert!(src.read < 64 << 20, "the gap is not read through: {} bytes read", src.read);
    }
}

// ---------------------------------------------------------------- a tiny MP4 writer

fn bx(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [((data.len() + 8) as u32).to_be_bytes().to_vec(), kind.to_vec(), data.to_vec()].concat()
}

fn full(kind: &[u8; 4], version: u8, flags: u32, data: &[u8]) -> Vec<u8> {
    bx(kind, &[&[version][..], &flags.to_be_bytes()[1..], data].concat())
}

fn be(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

#[derive(Clone, Copy, Default)]
struct Mp4Opt {
    tracks: u32,
    samples: u32,
    ctts: bool,
    moov_last: bool,
    /// An edit list on track 1: an empty edit of 100 ms then the media from 2 samples in.
    edits: bool,
    /// A gap of zeros at the start of mdat (co64 offsets past it).
    gap: u64,
    /// mdat of size 0 (to the end of the file), last.
    mdat_size0: bool,
}

/// A sample's bytes.
fn sample(track: u32, k: u32) -> Vec<u8> {
    payload(track, k as u64, 10 + (k as usize * 7 + track as usize * 3) % 50)
}

/// An MP4: track 1 video (25 a second, timescale 12800, a sync sample every 5), track 2 audio
/// (1024 a frame at 48000), chunks of 3 samples interleaved; returns the pieces and the moov's
/// length.
fn mp4_pieces(o: Mp4Opt) -> (Vec<Piece>, usize) {
    let ftyp = bx(b"ftyp", b"isom\0\0\0\x01isomavc1");
    // the samples, in chunks of 3, the tracks in turn
    let mut data = Vec::new();
    let mut chunks: Vec<Vec<u64>> = vec![Vec::new(); o.tracks as usize];
    let mut k = 0;
    while k < o.samples {
        for t in 0..o.tracks {
            chunks[t as usize].push(data.len() as u64);
            for j in k..(k + 3).min(o.samples) {
                data.extend(sample(t + 1, j));
            }
        }
        k += 3;
    }
    let build = |mdat_data_at: u64| -> Vec<u8> {
        let mvhd = full(b"mvhd", 0, 0, &[be(&[0, 0, 1000, o.samples * 40]), vec![0; 80]].concat());
        let mut traks = Vec::new();
        for t in 0..o.tracks {
            let id = t + 1;
            let video = t == 0;
            let (scale, delta) = if video { (12800, 512) } else { (48000, 1024) };
            let tkhd = full(b"tkhd", 0, 1, &[be(&[0, 0, id, 0, o.samples * 40]), vec![0; 60]].concat());
            let mdhd = full(b"mdhd", 0, 0, &[be(&[0, 0, scale, o.samples * delta]), vec![0x15, 0xC7, 0, 0]].concat());
            let hdlr = full(b"hdlr", 0, 0, &[be(&[0]), if video { b"vide".to_vec() } else { b"soun".to_vec() }, vec![0; 12], if video { b"Video\0".to_vec() } else { b"Sound\0".to_vec() }].concat());
            let entry = if video {
                let mut v = vec![0u8; 78];
                v[24..26].copy_from_slice(&640u16.to_be_bytes());
                v[26..28].copy_from_slice(&360u16.to_be_bytes());
                bx(b"avc1", &[v, bx(b"avcC", b"\x01\x64\x00\x28")].concat())
            } else {
                let mut a = vec![0u8; 28];
                a[16..18].copy_from_slice(&2u16.to_be_bytes());
                a[18..20].copy_from_slice(&16u16.to_be_bytes());
                a[24..28].copy_from_slice(&(48000u32 << 16).to_be_bytes());
                bx(b"mp4a", &[a, full(b"esds", 0, 0, b"\x03\x00")].concat())
            };
            let stsd = full(b"stsd", 0, 0, &[be(&[1]), entry].concat());
            let stts = full(b"stts", 0, 0, &be(&[1, o.samples, delta]));
            let stsc = full(b"stsc", 0, 0, &be(&[1, 1, 3, 1]));
            let sizes: Vec<u32> = (0..o.samples).map(|k| sample(id, k).len() as u32).collect();
            let stsz = full(b"stsz", 0, 0, &[be(&[0, o.samples]), be(&sizes)].concat());
            let co = &chunks[t as usize];
            let co64 = full(b"co64", 0, 0, &[be(&[co.len() as u32]), co.iter().flat_map(|c| (c + mdat_data_at).to_be_bytes()).collect()].concat());
            let mut stbl = [stsd, stts, stsc, stsz, co64].concat();
            if video {
                let syncs: Vec<u32> = (0..o.samples).filter(|k| k % 5 == 0).map(|k| k + 1).collect();
                stbl.extend(full(b"stss", 0, 0, &[be(&[syncs.len() as u32]), be(&syncs)].concat()));
                if o.ctts {
                    // B-frame-like: shown 2 frames later, then 1 earlier in turn
                    let offs: Vec<u32> = (0..o.samples).flat_map(|k| [1, if k % 2 == 0 { 1024 } else { 0 }]).collect();
                    stbl.extend(full(b"ctts", 0, 0, &[be(&[o.samples]), be(&offs)].concat()));
                }
            }
            let mdia = bx(b"mdia", &[mdhd, hdlr, bx(b"minf", &bx(b"stbl", &stbl))].concat());
            let mut trak = tkhd;
            if o.edits && video {
                trak.extend(bx(b"edts", &full(b"elst", 0, 0, &be(&[2, 100, u32::MAX, 0x10000, o.samples * 40, 1024, 0x10000]))));
            }
            trak.extend(mdia);
            traks.push(bx(b"trak", &trak));
        }
        bx(b"moov", &[mvhd, traks.concat()].concat())
    };
    let mdat_head = |n: u64| -> Vec<u8> {
        if o.mdat_size0 {
            [0u32.to_be_bytes().to_vec(), b"mdat".to_vec()].concat()
        } else {
            [1u32.to_be_bytes().to_vec(), b"mdat".to_vec(), (n + 16).to_be_bytes().to_vec()].concat()
        }
    };
    let head_len = if o.mdat_size0 { 8 } else { 16 };
    let mdat_len = o.gap + data.len() as u64;
    if o.moov_last {
        let at = ftyp.len() as u64 + head_len + o.gap;
        let moov = build(at);
        let mut p = vec![Piece::Bytes([ftyp, mdat_head(mdat_len)].concat())];
        if o.gap > 0 {
            p.push(Piece::Zeros(o.gap));
        }
        p.push(Piece::Bytes([data, moov.clone()].concat()));
        (p, moov.len())
    } else {
        let moov_len = build(0).len() as u64;
        let at = ftyp.len() as u64 + moov_len + head_len + o.gap;
        let moov = build(at);
        let mut p = vec![Piece::Bytes([ftyp, moov.clone(), mdat_head(mdat_len)].concat())];
        if o.gap > 0 {
            p.push(Piece::Zeros(o.gap));
        }
        p.push(Piece::Bytes(data));
        (p, moov.len())
    }
}

fn mp4_film(o: Mp4Opt) -> (Vec<u8>, usize) {
    let (p, n) = mp4_pieces(o);
    (flat(&p), n)
}

#[test]
fn mp4_as_the_in_memory_reader_reads_it() {
    for moov_last in [false, true] {
        for ctts in [false, true] {
            for mdat_size0 in [false, true] {
                for tracks in [1, 2] {
                    if mdat_size0 && !moov_last {
                        // size 0 runs to the end: only last
                        let (f, _) = mp4_film(Mp4Opt { tracks, samples: 50, ctts, mdat_size0, ..Mp4Opt::default() });
                        same_as_reference(&f, "mdat of size 0");
                        continue;
                    }
                    let (f, _) = mp4_film(Mp4Opt { tracks, samples: 50, ctts, moov_last, ..Mp4Opt::default() });
                    let got = same_as_reference(&f, &format!("moov_last {moov_last}, ctts {ctts}, {tracks} tracks"));
                    assert_eq!(got.len(), 50 * tracks as usize);
                    assert!(got.windows(2).all(|w| w[0].offset < w[1].offset), "the file's order");
                }
            }
        }
    }
    let (f, _) = mp4_film(Mp4Opt { tracks: 2, samples: 10, ..Mp4Opt::default() });
    let d = open_mem(&f);
    assert_eq!((d.track_info()[0].name.as_str(), d.track_info()[1].name.as_str()), ("Video", "Sound"));
}

#[test]
fn mp4_seeks() {
    for (o, what) in [(Mp4Opt { tracks: 2, samples: 100, ..Mp4Opt::default() }, "tables"), (Mp4Opt { tracks: 2, samples: 100, moov_last: true, ..Mp4Opt::default() }, "moov last")] {
        let (f, _) = mp4_film(o);
        let mut d = open_mem(&f);
        let all = streamed(&mut d);
        for ns in (0..4_200_000_000u64).step_by(23_000_000) {
            let want = expected_landing(&all, ns, 1);
            let t = d.seek(ns, 1).unwrap();
            assert_eq!(t, all[want].pts_ns, "{what}: {ns}");
            let rest = streamed(&mut d);
            // the video from its key frame on, every one after it
            let v: Vec<&Frame> = rest.iter().filter(|f| f.track == 1).collect();
            let w: Vec<&Frame> = all[want..].iter().filter(|f| f.track == 1).collect();
            assert_eq!(v, w, "{what}: {ns}");
            // the sound from the sample at that time (none after its end)
            match rest.iter().find(|f| f.track == 2) {
                Some(a) => assert!(a.pts_ns <= t && a.pts_ns + a.duration_ns.unwrap() > t, "{what}: {ns}: sound at {}", a.pts_ns),
                None => assert!(t >= 100 * 1024 * 1_000_000_000 / 48000, "{what}: {ns}: no sound"),
            }
            assert!(rest.windows(2).all(|w| w[0].offset < w[1].offset));
        }
        // on the sound
        for ns in (0..2_000_000_000u64).step_by(77_000_000) {
            let t = d.seek(ns, 2).unwrap();
            let f = d.next().unwrap().unwrap();
            assert!(t <= ns && t + 21_333_334 > ns, "{what}: sound {ns} -> {t}");
            assert!(f.pts_ns <= t || f.track == 1);
        }
    }
}

/// With B-frames (ctts): a seek lands on a key frame shown at or before the time.
#[test]
fn mp4_seek_with_composition_offsets() {
    let (f, _) = mp4_film(Mp4Opt { tracks: 1, samples: 100, ctts: true, ..Mp4Opt::default() });
    let mut d = open_mem(&f);
    let all = streamed(&mut d);
    for ns in (0..4_000_000_000u64).step_by(9_000_000) {
        let t = d.seek(ns, 1).unwrap();
        let first = d.next().unwrap().unwrap();
        assert!(first.keyframe && first.pts_ns == t);
        assert!(t <= ns || all.iter().filter(|f| f.keyframe).all(|f| f.pts_ns >= t), "{ns} -> {t}");
    }
}

#[test]
fn mp4_edit_list_moves_the_times() {
    let (f, _) = mp4_film(Mp4Opt { tracks: 2, samples: 20, edits: true, ..Mp4Opt::default() });
    let mut d = open_mem(&f);
    // 100 ms empty (movie timescale 1000), then media from 1024 (two frames at 512): -80 + 100
    assert_eq!(d.track_info()[0].edit_shift_ns, 20_000_000);
    let all = streamed(&mut d);
    let want = reference(&f);
    for (g, w) in all.iter().zip(&want) {
        let shift = if g.track == 1 { 20_000_000 } else { 0 };
        assert_eq!(g.pts_ns, w.1 + shift);
        assert_eq!((g.offset, &g.data), (w.3, &w.4));
    }
}

#[test]
fn mp4_past_4_gib() {
    for moov_last in [false, true] {
        let o = Mp4Opt { tracks: 2, samples: 60, moov_last, ..Mp4Opt::default() };
        let (small, _) = mp4_film(Mp4Opt { gap: 1000, ..o });
        let want = streamed(&mut open_mem(&small));
        let mut d = Demuxer::open(Sparse::new(mp4_pieces(Mp4Opt { gap: GAP, ..o }).0)).unwrap();
        let got = streamed(&mut d);
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(&want) {
            assert_eq!((g.track, g.pts_ns, g.keyframe, &g.data, g.offset), (w.track, w.pts_ns, w.keyframe, &w.data, w.offset + GAP - 1000));
        }
        assert_eq!(d.seek(1_100_000_000, 1).unwrap(), 1_000_000_000);
        let first = std::iter::from_fn(|| d.next()).map(|f| f.unwrap()).find(|f| f.track == 1).unwrap();
        assert_eq!(first.offset, got.iter().find(|f| f.track == 1 && f.pts_ns == 1_000_000_000).unwrap().offset);
        assert!(d.into_inner().read < 64 << 20);
    }
}

/// A moov over the limit is refused; a file with no moov (cut before it) says so.
#[test]
fn mp4_without_its_movie() {
    let (f, n) = mp4_film(Mp4Opt { tracks: 1, samples: 10, moov_last: true, ..Mp4Opt::default() });
    assert!(Demuxer::open(Cursor::new(f[..f.len() - n].to_vec())).is_err());
    assert!(Demuxer::open(Cursor::new(f[..f.len() - 1].to_vec())).is_err());
    // a moov that says it is 1 GiB
    let mut g = f.clone();
    let at = f.len() - n;
    g[at..at + 4].copy_from_slice(&1u32.to_be_bytes());
    g.splice(at + 8..at + 8, (1u64 << 30).to_be_bytes());
    let e = Demuxer::open(Cursor::new(g)).err().unwrap();
    assert_eq!(e, Error::Bad("a moov box over 256 MiB"));
}

// ---------------------------------------------------------------- fragmented MP4

/// A fragmented MP4: video (timescale 1000, 40 ms a frame, the first of each fragment a sync
/// sample) and sound (20 ms a frame), four moofs of a second each; `tfdt` in each when asked.
/// Returns the file and every frame as it should be read.
fn frag_film(tfdt: bool) -> (Vec<u8>, Vec<Frame>) {
    let ftyp = bx(b"ftyp", b"iso6\0\0\0\x01iso6dash");
    let mvhd = full(b"mvhd", 0, 0, &[be(&[0, 0, 1000, 0]), vec![0; 80]].concat());
    let trak = |id: u32, video: bool| {
        let tkhd = full(b"tkhd", 0, 1, &[be(&[0, 0, id, 0, 0]), vec![0; 60]].concat());
        let mdhd = full(b"mdhd", 0, 0, &[be(&[0, 0, 1000, 0]), vec![0x15, 0xC7, 0, 0]].concat());
        let hdlr = full(b"hdlr", 0, 0, &[be(&[0]), if video { b"vide".to_vec() } else { b"soun".to_vec() }, vec![0; 12], b"\0".to_vec()].concat());
        let entry = if video { bx(b"vp09", &[0u8; 78]) } else { bx(b"Opus", &[0u8; 28]) };
        let stbl = [full(b"stsd", 0, 0, &[be(&[1]), entry].concat()), full(b"stts", 0, 0, &be(&[0])), full(b"stsc", 0, 0, &be(&[0])), full(b"stsz", 0, 0, &be(&[0, 0])), full(b"stco", 0, 0, &be(&[0]))].concat();
        bx(b"trak", &[tkhd, bx(b"mdia", &[mdhd, hdlr, bx(b"minf", &bx(b"stbl", &stbl))].concat())].concat())
    };
    // trex: video 40 ms, flags non-sync; sound 20 ms, size 11, sync
    let mvex = bx(b"mvex", &[full(b"trex", 0, 0, &be(&[1, 1, 40, 0, 0x0001_0000])), full(b"trex", 0, 0, &be(&[2, 1, 20, 11, 0]))].concat());
    let moov = bx(b"moov", &[mvhd, trak(1, true), trak(2, false), mvex].concat());
    let mut file = [ftyp, moov].concat();
    let mut frames = Vec::new();
    for m in 0..4u32 {
        let vsizes: Vec<u32> = (0..25).map(|k| 30 + (k * 7 + m) % 40).collect();
        let vdata: Vec<Vec<u8>> = (0..25).map(|k| payload(1, (m * 25 + k) as u64, vsizes[k as usize] as usize - 9)).collect();
        let adata: Vec<Vec<u8>> = (0..50).map(|k| payload(2, (m * 50 + k) as u64, 2)).collect();
        let build = |vo: u32, ao: u32| {
            let mut vt = vec![full(b"tfhd", 0, 0x20000, &be(&[1]))];
            let mut at = vec![full(b"tfhd", 0, 0x20000, &be(&[2]))];
            if tfdt {
                vt.push(full(b"tfdt", 1, 0, &(m as u64 * 1000).to_be_bytes()));
                at.push(full(b"tfdt", 0, 0, &be(&[m * 1000])));
            }
            // video: data offset, first sample flags (sync), sizes
            vt.push(full(b"trun", 0, 0x1 | 0x4 | 0x200, &[be(&[25, vo, 0]), be(&vsizes)].concat()));
            at.push(full(b"trun", 0, 0x1, &be(&[50, ao])));
            bx(b"moof", &[full(b"mfhd", 0, 0, &be(&[m + 1])), bx(b"traf", &vt.concat()), bx(b"traf", &at.concat())].concat())
        };
        let len = build(0, 0).len() as u32;
        let vbytes: u32 = vsizes.iter().sum();
        let moof = build(len + 8, len + 8 + vbytes);
        let moof_at = file.len() as u64;
        let mut v_at = moof_at + len as u64 + 8;
        for (k, d) in vdata.iter().enumerate() {
            frames.push(Frame { track: 1, pts_ns: (m as u64 * 1000 + k as u64 * 40) * 1_000_000, duration_ns: Some(40_000_000), keyframe: k == 0, offset: v_at, data: d.clone() });
            v_at += d.len() as u64;
        }
        for (k, d) in adata.iter().enumerate() {
            frames.push(Frame { track: 2, pts_ns: (m as u64 * 1000 + k as u64 * 20) * 1_000_000, duration_ns: Some(20_000_000), keyframe: true, offset: v_at, data: d.clone() });
            v_at += d.len() as u64;
        }
        file.extend(moof);
        file.extend(bx(b"mdat", &[vdata.concat(), adata.concat()].concat()));
    }
    (file, frames)
}

#[test]
fn fragmented_mp4_frames_and_seeks() {
    for tfdt in [true, false] {
        let (f, want) = frag_film(tfdt);
        let mut d = open_mem(&f);
        assert_eq!(d.tracks().len(), 2);
        let got = streamed(&mut d);
        assert_eq!(got, want, "tfdt {tfdt}");
        for ns in (0..4_500_000_000u64).step_by(61_000_000) {
            let t = d.seek(ns, 1).unwrap();
            assert_eq!(t, (ns / 1_000_000_000).min(3) * 1_000_000_000, "tfdt {tfdt}: {ns}");
            let rest = streamed(&mut d);
            let v: Vec<&Frame> = rest.iter().filter(|f| f.track == 1).collect();
            let w: Vec<&Frame> = want.iter().filter(|f| f.track == 1 && f.pts_ns >= t).collect();
            assert_eq!(v, w);
            assert_eq!(rest.iter().find(|f| f.track == 2).unwrap().pts_ns, t);
        }
        // backwards and on the sound
        for ns in (0..4_000_000_000u64).step_by(333_000_000).collect::<Vec<_>>().into_iter().rev() {
            let t = d.seek(ns, 2).unwrap();
            assert_eq!(t, ns / 20_000_000 * 20_000_000);
            let rest = streamed(&mut d);
            assert_eq!(rest.iter().find(|f| f.track == 2).unwrap().pts_ns, t);
        }
    }
}

// ---------------------------------------------------------------- IVF and the real files

#[test]
fn ivf_as_the_in_memory_reader_reads_it() {
    let f = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vp9/vp90-2-05-resize.ivf")).unwrap();
    let mut d = open_mem(&f);
    let c = crate::open(&f).unwrap();
    assert_eq!((d.tracks(), d.duration_ns()), (&c.tracks[..], c.duration_ns));
    let got = streamed(&mut d);
    let want = reference(&f);
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(&want) {
        assert_eq!((g.track, g.pts_ns, g.offset, &g.data), (w.0, w.1, w.3, &w.4));
    }
    assert!(got[0].keyframe);
    let keys: Vec<u64> = got.iter().filter(|f| f.keyframe).map(|f| f.pts_ns).collect();
    eprintln!("IVF: {} frames, {} key frames", got.len(), keys.len());
    // key frames known by their first bytes: each decodes alone
    for g in got.iter().filter(|f| f.keyframe) {
        let mut fresh = crate::vp9::Decoder::new();
        assert!(fresh.decode(&g.data).is_ok_and(|f| !f.is_empty()), "a key frame decodes alone");
    }
    check_seeks(&mut d, &got, 1, (0..c.duration_ns + 1).step_by(c.duration_ns as usize / 50 + 1), "ivf");
}

/// The files of this machine (the VP9 vectors here and in specs-dl, Windows' own Matroska
/// files): every frame as the in-memory reader reads it, and seeks.
#[test]
fn real_files_as_the_in_memory_reader_reads_them() {
    let mut paths = Vec::new();
    for dir in [std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vp9"), std::path::PathBuf::from(r"D:\Project.Rust\specs-dl\vp9\vectors")] {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if matches!(p.extension().and_then(|x| x.to_str()), Some("webm" | "mkv" | "mp4" | "ivf")) {
                    paths.push(p);
                }
            }
        }
    }
    let win = std::path::Path::new(r"C:\Windows\SystemResources\Windows.UI.SettingsAppThreshold\SystemSettings\Assets");
    for n in ["SDRSample.mkv", "HDRSample.mkv", "EdrCalibration.mkv"] {
        if win.join(n).exists() {
            paths.push(win.join(n));
        }
    }
    paths.sort();
    for p in &paths {
        let f = std::fs::read(p).unwrap();
        let what = p.display().to_string();
        let c = crate::open(&f).unwrap();
        let mut d = open_mem(&f);
        assert_eq!((d.tracks(), d.duration_ns()), (&c.tracks[..], c.duration_ns), "{what}");
        let got = streamed(&mut d);
        let want = reference(&f);
        assert_eq!(got.len(), want.len(), "{what}");
        let ivf = d.format() == "IVF";
        for (i, (g, w)) in got.iter().zip(&want).enumerate() {
            let mut t = tuple(g);
            if ivf {
                t.2 = w.2;
            }
            assert_eq!(&t, w, "{what}: frame {i}");
        }
        let video = d.tracks().iter().find(|t| t.kind == Kind::Video).or(d.tracks().first()).unwrap().id;
        let dur = c.duration_ns.max(1);
        let n = check_seeks(&mut d, &got, video, (0..dur + 1).step_by(dur as usize / 40 + 1), &what);
        eprintln!("{what}: {} {} frames, {} seeks, damaged {}", d.format(), got.len(), n, d.damaged());
        assert_eq!(d.damaged(), 0, "{what}");
    }
    eprintln!("{} files", paths.len());
}

/// Windows' SDRSample.mkv: the time to open it and to read every frame, against the in-memory
/// reader, and what the reader holds; seeks with its Cues and with them hidden.
#[test]
fn windows_sdr_sample_numbers() {
    let p = std::path::Path::new(r"C:\Windows\SystemResources\Windows.UI.SettingsAppThreshold\SystemSettings\Assets\SDRSample.mkv");
    let Ok(file) = std::fs::File::open(p) else { return };
    let len = file.metadata().unwrap().len();
    let t0 = std::time::Instant::now();
    let mut d = Demuxer::open(file).unwrap();
    let opened = t0.elapsed();
    let held_open = d.held();
    let mut frames = 0;
    let mut bytes = 0u64;
    let mut most = 0;
    let mut held_most = 0;
    while let Some(f) = d.next() {
        let f = f.unwrap();
        frames += 1;
        bytes += f.data.len() as u64;
        most = most.max(f.data.len());
        held_most = held_most.max(d.held());
    }
    let read = t0.elapsed();
    let t1 = std::time::Instant::now();
    let all = std::fs::read(p).unwrap();
    let c = crate::open(&all).unwrap();
    let reference = t1.elapsed();
    let t2 = std::time::Instant::now();
    let mut seeks = 0;
    for ns in (0..c.duration_ns).step_by(250_000_000) {
        d.seek(ns, 1).unwrap();
        d.next().unwrap().unwrap();
        seeks += 1;
    }
    let seek_time = t2.elapsed();
    eprintln!(
        "SDRSample.mkv ({len} bytes, {frames} frames, {bytes} bytes of frames, the largest {most}): opened in {:.2} ms holding {held_open} bytes; every frame read in {:.1} ms holding at most {held_most} bytes besides the frame given; in memory: {:.1} ms for the file and its {} packets ({} bytes held); {seeks} seeks in {:.1} ms ({:.2} ms each)",
        opened.as_secs_f64() * 1e3,
        read.as_secs_f64() * 1e3,
        reference.as_secs_f64() * 1e3,
        c.packets.len(),
        all.len() + c.packets.len() * std::mem::size_of::<crate::Packet>(),
        seek_time.as_secs_f64() * 1e3,
        seek_time.as_secs_f64() * 1e3 / seeks as f64
    );
    assert_eq!(frames, c.packets.len());
    assert!(held_most < 1 << 20);
    // the Cues hidden (their ID changed to one not known): the binary search
    let mut hidden = all.clone();
    let mut n = 0;
    for i in 0..hidden.len().saturating_sub(4) {
        if hidden[i..i + 4] == [0x1C, 0x53, 0xBB, 0x6B] {
            hidden[i + 3] = 0x6C;
            n += 1;
        }
    }
    let mut d = open_mem(&hidden);
    let got = streamed(&mut d);
    let t3 = std::time::Instant::now();
    let k = check_seeks(&mut d, &got, 1, (0..c.duration_ns).step_by(250_000_000), "SDRSample without cues");
    eprintln!("without its Cues ({n} hidden): {k} seeks checked in {:.1} ms", t3.elapsed().as_secs_f64() * 1e3);
}

/// Windows' films say their colour in Matroska's Colour: HDRSample is PQ (ST 2084) in BT.2020,
/// mastered at 800 nits, EdrCalibration at 1200; SDRSample says none of it or SDR.
#[test]
fn matroska_colour_of_windows_own_films() {
    let win = std::path::Path::new(r"C:\Windows\SystemResources\Windows.UI.SettingsAppThreshold\SystemSettings\Assets");
    let colour = |n: &str| -> Option<Colour> {
        let f = std::fs::File::open(win.join(n)).ok()?;
        let d = Demuxer::open(std::io::BufReader::new(f)).ok()?;
        let i = d.tracks().iter().position(|t| t.kind == Kind::Video)?;
        Some(d.track_info()[i].colour)
    };
    if let Some(c) = colour("HDRSample.mkv") {
        // its matrix left unspecified (the VP9 stream's own colour space says BT.2020)
        assert_eq!((c.transfer, c.matrix, c.primaries, c.range), (Some(16), None, Some(9), Some(1)), "{c:?}");
        assert_eq!(c.max_nits.map(|n| n.round() as u64), Some(800), "{c:?}");
        let f = crate::picture::Transfer::from_h273(c.transfer.unwrap());
        assert_eq!(f, crate::picture::Transfer::Pq);
    }
    if let Some(c) = colour("EdrCalibration.mkv") {
        assert_eq!(c.max_nits.map(|n| n.round() as u64), Some(1200), "{c:?}");
    }
    if let Some(c) = colour("SDRSample.mkv") {
        assert!(c.transfer.is_none_or(|t| t != 16 && t != 18), "{c:?}");
    }
}
