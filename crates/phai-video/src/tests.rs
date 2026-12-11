use super::*;

/// An EBML element: id bytes, size as an 8-byte vint, data.
fn el(id: &[u8], data: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    let n = data.len() as u64;
    v.push(0x01);
    v.extend_from_slice(&n.to_be_bytes()[1..]);
    v.extend_from_slice(data);
    v
}

fn uint(id: &[u8], n: u64) -> Vec<u8> {
    el(id, &n.to_be_bytes())
}

/// A WebM file as RFC 9559 writes one: a video track and an audio track, a cluster at 1 s with a
/// key SimpleBlock, a BlockGroup with a ReferenceBlock, and audio blocks laced three ways.
fn webm() -> Vec<u8> {
    let header = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"webm"));
    let info = el(&[0x15, 0x49, 0xA9, 0x66], &[uint(&[0x2A, 0xD7, 0xB1], 1_000_000), el(&[0x44, 0x89], &2500.0f64.to_be_bytes())].concat());
    let video = el(&[0xAE], &[uint(&[0xD7], 1), uint(&[0x83], 1), el(&[0x86], b"V_VP9"), el(&[0xE0], &[uint(&[0xB0], 640), uint(&[0xBA], 360)].concat())].concat());
    let audio = el(&[0xAE], &[uint(&[0xD7], 2), uint(&[0x83], 2), el(&[0x86], b"A_OPUS"), el(&[0x22, 0xB5, 0x9C], b"tha"), el(&[0x63, 0xA2], b"OpusHead"), el(&[0xE1], &[el(&[0xB5], &48000.0f64.to_be_bytes()), uint(&[0x9F], 2)].concat())].concat());
    let tracks = el(&[0x16, 0x54, 0xAE, 0x6B], &[video, audio].concat());
    // a block: track (vint), relative time, flags, data
    let block = |track: u8, rel: i16, flags: u8, data: &[u8]| [vec![0x80 | track], rel.to_be_bytes().to_vec(), vec![flags], data.to_vec()].concat();
    let key = el(&[0xA3], &block(1, 0, 0x80, b"KEYFRAME"));
    let group = el(&[0xA0], &[el(&[0xA1], &block(1, 40, 0x00, b"delta")), el(&[0xFB], &[0xD8])].concat());
    // Xiph lacing: three frames of 3, 300 and the rest (2)
    let xiph_sizes = [3u8, 255, 45];
    let xiph = el(&[0xA3], &block(2, 10, 0x80 | 0x02, &[&[2u8][..], &xiph_sizes, &[b'a'; 3], &[b'b'; 300], b"cc"].concat()));
    // fixed lacing: four frames of 5
    let fixed = el(&[0xA3], &block(2, 20, 0x80 | 0x04, &[&[3u8][..], &[b'f'; 20]].concat()));
    // EBML lacing: 4, then 4 + 2 = 6 (difference +2 with bias 63: 65 = 0x80 | 65), the rest 3
    let ebml = el(&[0xA3], &block(2, 30, 0x80 | 0x06, &[&[2u8][..], &[0x84, 0x80 | 65], &[b'x'; 4], &[b'y'; 6], b"zzz"].concat()));
    let cluster = el(&[0x1F, 0x43, 0xB6, 0x75], &[uint(&[0xE7], 1000), key, group, xiph, fixed, ebml].concat());
    let segment = el(&[0x18, 0x53, 0x80, 0x67], &[info, tracks, cluster].concat());
    [header, segment].concat()
}

#[test]
fn webm_as_the_specification_writes_it() {
    let f = webm();
    let c = open(&f).unwrap();
    assert_eq!((c.format.as_str(), c.duration_ns), ("WebM", 2_500_000_000));
    let v = c.track(1).unwrap();
    assert_eq!((v.kind, v.codec.as_str(), v.width, v.height), (Kind::Video, "V_VP9", 640, 360));
    let a = c.track(2).unwrap();
    assert_eq!((a.kind, a.codec.as_str(), a.rate, a.channels, a.language.as_str(), a.private.as_slice()), (Kind::Audio, "A_OPUS", 48000, 2, "tha", &b"OpusHead"[..]));
    let vf: Vec<&Packet> = c.frames(1).collect();
    assert_eq!(vf.len(), 2);
    assert_eq!((vf[0].pts_ns, vf[0].keyframe, &f[vf[0].offset..vf[0].offset + vf[0].size]), (1_000_000_000, true, &b"KEYFRAME"[..]));
    assert_eq!((vf[1].pts_ns, vf[1].keyframe, &f[vf[1].offset..vf[1].offset + vf[1].size]), (1_040_000_000, false, &b"delta"[..]), "a block with a ReferenceBlock is not a keyframe");
    let frames: Vec<&[u8]> = c.frames(2).map(|p| &f[p.offset..p.offset + p.size]).collect();
    assert_eq!(frames.len(), 3 + 4 + 3);
    assert_eq!((frames[0], frames[1].len(), frames[2]), (&b"aaa"[..], 300, &b"cc"[..]), "Xiph lacing");
    assert!(frames[3..7].iter().all(|f| *f == b"fffff"), "fixed lacing");
    assert_eq!((frames[7], frames[8], frames[9]), (&b"xxxx"[..], &b"yyyyyy"[..], &b"zzz"[..]), "EBML lacing");
}

/// An MP4 box.
fn bx(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [((data.len() + 8) as u32).to_be_bytes().to_vec(), kind.to_vec(), data.to_vec()].concat()
}

fn full(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    bx(kind, &[&[0u8, 0, 0, 0][..], data].concat())
}

fn be(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// An MP4 as 14496-12 lays one out: a video track of four samples at 25 per second in two chunks
/// (2 + 2), the first and third key, its moov before its mdat.
fn mp4(mdat_at: u32) -> Vec<u8> {
    let ftyp = bx(b"ftyp", b"isom\0\0\0\x01isomavc1");
    let mvhd = full(b"mvhd", &[be(&[0, 0, 1000, 160]), vec![0; 80]].concat());
    let tkhd = full(b"tkhd", &[be(&[0, 0, 7, 0, 160]), vec![0; 60]].concat());
    let mdhd = full(b"mdhd", &[be(&[0, 0, 25000, 4000]), vec![0x15, 0xC7, 0, 0]].concat()); // language "eng"
    let hdlr = full(b"hdlr", &[be(&[0]), b"vide".to_vec(), vec![0; 12], b"video\0".to_vec()].concat());
    let mut avc1 = vec![0u8; 78];
    avc1[24..26].copy_from_slice(&1920u16.to_be_bytes());
    avc1[26..28].copy_from_slice(&1080u16.to_be_bytes());
    let avc1 = bx(b"avc1", &[avc1, bx(b"avcC", b"\x01\x64\x00\x28")].concat());
    let stsd = full(b"stsd", &[be(&[1]), avc1].concat());
    let stts = full(b"stts", &be(&[1, 4, 1000]));
    let stsc = full(b"stsc", &be(&[1, 1, 2, 1]));
    let stsz = full(b"stsz", &be(&[0, 4, 10, 20, 30, 40]));
    let stco = full(b"stco", &be(&[2, mdat_at + 8, mdat_at + 8 + 30]));
    let stss = full(b"stss", &be(&[2, 1, 3]));
    let stbl = bx(b"stbl", &[stsd, stts, stsc, stsz, stco, stss].concat());
    let minf = bx(b"minf", &stbl);
    let mdia = bx(b"mdia", &[mdhd, hdlr, minf].concat());
    let trak = bx(b"trak", &[tkhd, mdia].concat());
    let moov = bx(b"moov", &[mvhd, trak].concat());
    let data: Vec<u8> = (0..100u8).collect();
    [ftyp, moov, bx(b"mdat", &data)].concat()
}

#[test]
fn mp4_as_the_specification_lays_it_out() {
    let at = mp4(0).len() as u32 - 108;
    let f = mp4(at);
    let c = open(&f).unwrap();
    assert_eq!((c.format.as_str(), c.duration_ns), ("MP4", 160_000_000));
    let t = c.track(7).unwrap();
    assert_eq!((t.kind, t.codec.as_str(), t.width, t.height, t.private.as_slice(), t.language.as_str()), (Kind::Video, "avc1", 1920, 1080, &b"\x01\x64\x00\x28"[..], "eng"));
    let p: Vec<(u64, bool, usize, usize)> = c.frames(7).map(|p| (p.pts_ns, p.keyframe, p.offset - at as usize - 8, p.size)).collect();
    assert_eq!(p, vec![(0, true, 0, 10), (40_000_000, false, 10, 20), (80_000_000, true, 30, 30), (120_000_000, false, 60, 40)]);
}

/// VLC's M4A (in phai-audio's test data): its one sound track, its esds, and a packet for every
/// access unit at 1024 samples apart (VLC's stts says 1023 to 1043; the times are stts's).
#[test]
fn vlc_m4a_tracks() {
    let f = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-audio/tests/data/vlc-st44.m4a")).unwrap();
    let c = open(&f).unwrap();
    assert_eq!(c.tracks.len(), 1);
    let t = &c.tracks[0];
    assert_eq!((t.kind, t.codec.as_str(), t.rate, t.channels), (Kind::Audio, "mp4a", 44_100, 2));
    assert_eq!(&t.private[..4], &[0, 0, 0, 0], "the esds box's body, from its version");
    let p: Vec<&Packet> = c.frames(t.id).collect();
    assert_eq!(p.len(), 84);
    assert!(p.windows(2).all(|w| w[1].offset == w[0].offset + w[0].size), "one chunk, back to back");
    assert!((p[83].pts_ns as f64 / 1e9 - 83.0 * 1024.0 / 44_100.0).abs() < 0.01);
    assert!((c.duration_ns as f64 / 1e9 - 86_034.0 / 44_100.0).abs() < 1e-6);
}

/// Damaged files: cut at every length, or a byte changed anywhere: an error or less read, never
/// a panic.
#[test]
fn damaged_files_never_panic() {
    let at = mp4(0).len() as u32 - 108;
    for f in [webm(), mp4(at)] {
        for n in 0..f.len() {
            let _ = open(&f[..n]);
        }
        for i in 0..f.len() {
            let mut g = f.clone();
            g[i] ^= 0xFF;
            if let Ok(c) = open(&g) {
                assert!(c.packets.iter().all(|p| p.offset + p.size <= g.len()), "frames inside the file");
            }
        }
    }
}

/// The Matroska files Windows ships (its HDR calibration videos), against what Windows' own media
/// parser says of them (Shell property Length: 11 s, 11 s, 33 s). Skipped where they are not.
#[test]
fn windows_own_matroska_files() {
    let dir = std::path::Path::new(r"C:\Windows\SystemResources\Windows.UI.SettingsAppThreshold\SystemSettings\Assets");
    for (name, seconds) in [("HDRSample.mkv", 11.0), ("SDRSample.mkv", 11.0), ("EdrCalibration.mkv", 33.0)] {
        let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
        let c = open(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let d = c.duration_ns as f64 / 1e9;
        let video = c.tracks.iter().find(|t| t.kind == Kind::Video).unwrap_or_else(|| panic!("{name}: a video track"));
        let frames = c.frames(video.id).count();
        let fps = frames as f64 / d;
        eprintln!("{name}: {} {:.3} s, {} tracks, video {} {}x{}, {} frames ({:.2} a second)", c.format, d, c.tracks.len(), video.codec, video.width, video.height, frames, fps);
        assert!((d - seconds).abs() < 1.0, "{name}: {d} s, Windows says {seconds}");
        assert!(video.width > 0 && video.height > 0 && fps > 10.0 && fps < 130.0);
        assert!(c.frames(video.id).next().is_some_and(|p| p.keyframe), "{name}: starts on a keyframe");
        assert!(c.packets.iter().all(|p| p.offset + p.size <= bytes.len()));
    }
}

/// An IVF file as libvpx writes one: the 32-byte header, then frames of 12-byte headers.
fn ivf(frames: &[&[u8]]) -> Vec<u8> {
    let mut v = b"DKIF".to_vec();
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(b"VP90");
    v.extend_from_slice(&352u16.to_le_bytes());
    v.extend_from_slice(&288u16.to_le_bytes());
    v.extend_from_slice(&30u32.to_le_bytes());
    v.extend_from_slice(&1u32.to_le_bytes());
    v.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    for (i, f) in frames.iter().enumerate() {
        v.extend_from_slice(&(f.len() as u32).to_le_bytes());
        v.extend_from_slice(&(i as u64).to_le_bytes());
        v.extend_from_slice(f);
    }
    v
}

#[test]
fn ivf_as_libvpx_writes_it() {
    let f = ivf(&[b"key", b"", b"inter frame"]);
    let c = open(&f).unwrap();
    assert_eq!(c.format, "IVF");
    let t = c.track(1).unwrap();
    assert_eq!((t.kind, t.codec.as_str(), t.width, t.height), (Kind::Video, "V_VP9", 352, 288));
    let got: Vec<(&[u8], u64)> = c.frames(1).map(|p| (&f[p.offset..p.offset + p.size], p.pts_ns)).collect();
    assert_eq!(got, vec![(&b"key"[..], 0), (&b""[..], 33_333_333), (&b"inter frame"[..], 66_666_666)]);
    // cut anywhere: the whole frames before the cut, never a panic
    for cut in 0..f.len() {
        match open(&f[..cut]) {
            Ok(c) => assert!(c.packets.iter().all(|p| p.offset + p.size <= cut)),
            Err(_) => assert!(cut < 32),
        }
    }
    // a frame claiming 4 GB ends the list rather than being believed
    let mut bad = ivf(&[b"one"]);
    bad[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(open(&bad).unwrap().packets.len(), 0);
    // a time scale of zero and a header length below 32 are survived
    let mut odd = ivf(&[b"x"]);
    odd[16..20].fill(0);
    odd[6..8].copy_from_slice(&4u16.to_le_bytes());
    assert_eq!(open(&odd).unwrap().packets.len(), 1);
}
