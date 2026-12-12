//! `make-film OUT.mkv VIDEO.(mkv|webm|ivf) [OPUS.bit] [--subs FILE.srt] [--no-cues] [--seconds S]`:
//! a Matroska film made from parts on this machine, to try วิดีโอไผ่ with sound and subtitles (a
//! development tool, on no CD). The picture's packets are VIDEO's first video track's (VP9 from
//! Windows' own SDRSample.mkv, say); the sound is the Opus packets of an `opus_demo -e` file (RFC
//! 6716's reference encoder's: length, final range, packet), repeated to the picture's length; the
//! subtitles a SubRip file's cues as an S_TEXT/UTF8 track in Thai. Clusters of about a second,
//! Cues pointing at each (left out with --no-cues, to try seeking without them). Written from RFC
//! 8794 (EBML) and RFC 9559 (Matroska).

use std::path::Path;

/// An element: its ID's bytes, then its size as an 8-byte vint, then its data.
fn el(id: u32, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let idb = id.to_be_bytes();
    let skip = idb.iter().position(|&b| b != 0).unwrap_or(3);
    v.extend_from_slice(&idb[skip..]);
    let n = data.len() as u64;
    v.push(0x01);
    v.extend_from_slice(&n.to_be_bytes()[1..]);
    v.extend_from_slice(data);
    v
}

fn uint(id: u32, x: u64) -> Vec<u8> {
    let b = x.to_be_bytes();
    let skip = b.iter().position(|&c| c != 0).unwrap_or(7);
    el(id, &b[skip..])
}

fn float(id: u32, x: f64) -> Vec<u8> {
    el(id, &x.to_be_bytes())
}

fn text(id: u32, s: &str) -> Vec<u8> {
    el(id, s.as_bytes())
}

/// SubRip's cues: (start ms, end ms, text).
fn srt(t: &str) -> Vec<(u64, u64, String)> {
    let ms = |s: &str| -> Option<u64> {
        let s = s.trim().replace(',', ".");
        let (hms, frac) = s.split_once('.')?;
        let p: Vec<u64> = hms.split(':').filter_map(|x| x.parse().ok()).collect();
        if p.len() != 3 {
            return None;
        }
        Some((p[0] * 3600 + p[1] * 60 + p[2]) * 1000 + frac.parse::<u64>().ok()?)
    };
    let mut out = Vec::new();
    for block in t.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(i) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let Some((a, b)) = lines[i].split_once("-->") else { continue };
        if let (Some(a), Some(b)) = (ms(a), ms(b)) {
            out.push((a, b, lines[i + 1..].join("\n")));
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let plain: Vec<&String> = args.iter().enumerate().filter(|(i, a)| !a.starts_with("--") && !(*i > 0 && args[i - 1].starts_with("--") && args[i - 1] != "--no-cues")).map(|(_, a)| a).collect();
    if plain.len() < 2 {
        eprintln!("make-film OUT.mkv VIDEO [OPUS.bit] [--subs FILE.srt] [--no-cues] [--seconds S]");
        std::process::exit(2);
    }
    let out = Path::new(plain[0]);
    let vb = std::fs::read(plain[1]).expect("the video file");
    let c = phai_video::open(&vb).expect("a video file read by phai-video");
    let vt = c.tracks.iter().find(|t| t.kind == phai_video::Kind::Video).expect("a video track").clone();
    let mut frames: Vec<(u64, bool, Vec<u8>)> = c.frames(vt.id).map(|p| (p.pts_ns / 1_000_000, p.keyframe, vb[p.offset..p.offset + p.size].to_vec())).collect();
    frames.sort_by_key(|f| f.0);
    let base = frames.first().map(|f| f.0).unwrap_or(0);
    let step = if frames.len() > 1 { (frames[frames.len() - 1].0 - base) / (frames.len() as u64 - 1) } else { 40 };
    let one = frames.last().map(|f| f.0 - base + step).unwrap_or(0);
    // the picture repeated to make it as long as asked (each round starts on its key frame)
    let want = flag("--seconds").and_then(|s| s.parse::<u64>().ok()).map(|s| s * 1000).unwrap_or(one);
    let mut video: Vec<(u64, bool, Vec<u8>)> = Vec::new();
    let mut round = 0;
    while round * one < want.max(1) {
        for (t, k, d) in &frames {
            let at = t - base + round * one;
            if at < want.max(one) {
                video.push((at, *k, d.clone()));
            }
        }
        round += 1;
    }
    let length = video.last().map(|f| f.0 + step).unwrap_or(0);
    // the sound: opus_demo's packets, 20 ms each (the encoder's frame), repeated
    let mut audio: Vec<(u64, Vec<u8>)> = Vec::new();
    if let Some(op) = plain.get(2) {
        let b = std::fs::read(op).expect("the Opus packets");
        let mut packets = Vec::new();
        let mut at = 0;
        while at + 8 <= b.len() {
            let n = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
            at += 8;
            if at + n > b.len() {
                break;
            }
            packets.push(b[at..at + n].to_vec());
            at += n;
        }
        let mut t = 0u64;
        'fill: loop {
            for p in &packets {
                let ms = phai_audio::opus::packet_samples(p).map(|s| s as u64 * 1000 / 48_000).unwrap_or(20).max(1);
                if t >= length {
                    break 'fill;
                }
                audio.push((t, p.clone()));
                t += ms;
            }
            if packets.is_empty() {
                break;
            }
        }
    }
    let subs = flag("--subs").map(|f| srt(&std::fs::read_to_string(f).expect("the subtitles"))).unwrap_or_default();
    // tracks: 1 video, 2 sound, 3 subtitles
    let mut tracks = Vec::new();
    let mut v = [uint(0xD7, 1), uint(0x73C5, 1), uint(0x83, 1), text(0x86, &vt.codec), text(0x22B59C, "und")].concat();
    v.extend(el(0xE0, &[uint(0xB0, vt.width as u64), uint(0xBA, vt.height as u64)].concat()));
    if !vt.private.is_empty() {
        v.extend(el(0x63A2, &vt.private));
    }
    tracks.extend(el(0xAE, &v));
    if !audio.is_empty() {
        let mut head = b"OpusHead".to_vec();
        head.extend([1, 2, 0x38, 0x01, 0x80, 0xBB, 0, 0, 0, 0, 0]);
        let a = [uint(0xD7, 2), uint(0x73C5, 2), uint(0x83, 2), text(0x86, "A_OPUS"), text(0x22B59C, "tha"), el(0x63A2, &head), uint(0x56AA, 6_500_000), uint(0x56BB, 80_000_000), el(0xE1, &[float(0xB5, 48000.0), uint(0x9F, 2)].concat())].concat();
        tracks.extend(el(0xAE, &a));
    }
    if !subs.is_empty() {
        let s = [uint(0xD7, 3), uint(0x73C5, 3), uint(0x83, 0x11), text(0x86, "S_TEXT/UTF8"), text(0x22B59C, "tha"), text(0x536E, "ไทย")].concat();
        tracks.extend(el(0xAE, &s));
    }
    // every block in time order, clusters of about a second
    #[derive(Clone)]
    enum B {
        V(bool, Vec<u8>),
        A(Vec<u8>),
        S(u64, String),
    }
    let mut all: Vec<(u64, u8, B)> = Vec::new();
    all.extend(video.into_iter().map(|(t, k, d)| (t, 0, B::V(k, d))));
    all.extend(audio.into_iter().map(|(t, d)| (t, 1, B::A(d))));
    all.extend(subs.into_iter().map(|(a, b, t)| (a, 2, B::S(b.saturating_sub(a), t))));
    all.sort_by_key(|x| (x.0, x.1));
    let block = |track: u8, rel: i16, key: bool, data: &[u8]| -> Vec<u8> {
        let mut b = vec![0x80 | track];
        b.extend(rel.to_be_bytes());
        b.push(if key { 0x80 } else { 0 });
        b.extend_from_slice(data);
        b
    };
    let mut clusters: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let start = all[i].0;
        let mut body = uint(0xE7, start);
        while i < all.len() && (all[i].0 < start + 1000 || all[i].0 == start) {
            let (t, _, b) = &all[i];
            let rel = (t - start) as i16;
            match b {
                B::V(k, d) => body.extend(el(0xA3, &block(1, rel, *k, d))),
                B::A(d) => body.extend(el(0xA3, &block(2, rel, true, d))),
                B::S(dur, txt) => body.extend(el(0xA0, &[el(0xA1, &block(3, rel, true, txt.as_bytes())), uint(0x9B, *dur)].concat())),
            }
            i += 1;
        }
        clusters.push((start, el(0x1F43B675, &body)));
    }
    let info = el(0x1549A966, &[uint(0x2AD7B1, 1_000_000), float(0x4489, length as f64), text(0x4D80, "phai-player make-film"), text(0x5741, "phai-player make-film")].concat());
    let tracks = el(0x1654AE6B, &tracks);
    // Cues: each cluster's time and place (relative to the segment's data), the video track's
    let head_len = info.len() + tracks.len();
    let cues_on = !args.iter().any(|a| a == "--no-cues");
    let mut cues_len = 0;
    let mut cues = Vec::new();
    for _ in 0..2 {
        // twice: the cues' own length moves the clusters
        let mut pos = head_len + cues_len;
        let mut body = Vec::new();
        for (t, c) in &clusters {
            body.extend(el(0xBB, &[uint(0xB3, *t), el(0xB7, &[uint(0xF7, 1), uint(0xF1, pos as u64)].concat())].concat()));
            pos += c.len();
        }
        cues = if cues_on { el(0x1C53BB6B, &body) } else { Vec::new() };
        cues_len = cues.len();
    }
    let mut seg = Vec::new();
    seg.extend(info);
    seg.extend(tracks);
    seg.extend(cues);
    for (_, c) in clusters {
        seg.extend(c);
    }
    let ebml = el(0x1A45DFA3, &[uint(0x4286, 1), uint(0x42F7, 1), uint(0x42F2, 4), uint(0x42F3, 8), text(0x4282, "matroska"), uint(0x4287, 4), uint(0x4285, 2)].concat());
    let mut file = ebml;
    file.extend(el(0x18538067, &seg));
    std::fs::write(out, &file).expect("written");
    println!("{}: {} bytes, {} ms", out.display(), file.len(), length);
}
