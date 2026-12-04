//! MP4, read from its specifications: the ISO base media file format (ISO/IEC 14496-12) and MP4
//! (14496-14). The boxes moov / trak / mdia / minf / stbl give each track's codec (the sample
//! entry), size or sample rate, timescale, and the sample tables (stts, ctts, stsc, stsz, stco or
//! co64, stss) give every sample's time, size and place. Fragmented files (moof) are not read yet.

use crate::{Container, Error, Kind, Packet, Track};

/// The boxes in `[s, e)`: (type, data start, end).
fn boxes(b: &[u8], s: usize, e: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    let mut at = s;
    let e = e.min(b.len());
    while at + 8 <= e {
        let size32 = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as u64;
        let kind = [b[at + 4], b[at + 5], b[at + 6], b[at + 7]];
        let (size, head) = match size32 {
            1 if at + 16 <= e => (u64::from_be_bytes(b[at + 8..at + 16].try_into().unwrap_or([0; 8])), 16),
            0 => ((e - at) as u64, 8),
            n => (n, 8),
        };
        if size < head as u64 || at as u64 + size > e as u64 {
            break;
        }
        out.push((kind, at + head, at + size as usize));
        at += size as usize;
    }
    out
}

fn find(b: &[u8], s: usize, e: usize, kind: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(b, s, e).into_iter().find(|x| &x.0 == kind).map(|x| (x.1, x.2))
}

fn u32at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).unwrap_or(0)
}

fn u16at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map(|x| u16::from_be_bytes([x[0], x[1]])).unwrap_or(0)
}

fn u64at(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map(|x| u64::from_be_bytes(x.try_into().unwrap_or([0; 8]))).unwrap_or(0)
}

pub fn is_mp4(b: &[u8]) -> bool {
    b.get(4..8).is_some_and(|k| k == b"ftyp" || k == b"moov" || k == b"mdat" || k == b"free")
}

/// The entries of a full box's table that starts with a count after version and flags: the
/// count (no more than the box holds, `each` bytes an entry) and where the entries start.
fn table(b: &[u8], s: usize, e: usize, each: usize) -> (usize, usize) {
    ((u32at(b, s + 4) as usize).min(e.saturating_sub(s + 8) / each), s + 8)
}

/// Reads an MP4 file.
pub fn read(b: &[u8]) -> Result<Container, Error> {
    let (ms, me) = find(b, 0, b.len(), b"moov").ok_or(Error::Bad("MP4 without a moov box"))?;
    let mut c = Container { format: "MP4".into(), ..Default::default() };
    if let Some((s, _)) = find(b, ms, me, b"mvhd") {
        let v = b.get(s).copied().unwrap_or(0);
        let (scale, dur) = if v == 1 { (u32at(b, s + 20) as u64, u64at(b, s + 24)) } else { (u32at(b, s + 12) as u64, u32at(b, s + 16) as u64) };
        if scale > 0 {
            c.duration_ns = (dur as u128 * 1_000_000_000 / scale as u128) as u64;
        }
    }
    for (kind, ts, te) in boxes(b, ms, me) {
        if &kind != b"trak" {
            continue;
        }
        let mut t = Track::default();
        if let Some((s, _)) = find(b, ts, te, b"tkhd") {
            t.id = u32at(b, s + if b.get(s) == Some(&1) { 20 } else { 12 });
        }
        let Some((ds, de)) = find(b, ts, te, b"mdia") else { continue };
        let mut timescale = 1u64;
        if let Some((s, _)) = find(b, ds, de, b"mdhd") {
            let v = b.get(s).copied().unwrap_or(0);
            timescale = if v == 1 { u32at(b, s + 20) } else { u32at(b, s + 12) }.max(1) as u64;
            // the language: three 5-bit letters (ISO 639-2/T)
            let lang = u16at(b, s + if v == 1 { 32 } else { 20 });
            t.language = (0..3).map(|i| (((lang >> (10 - 5 * i)) & 31) as u8 + 0x60) as char).collect();
        }
        if let Some((s, _)) = find(b, ds, de, b"hdlr") {
            t.kind = match b.get(s + 8..s + 12) {
                Some(b"vide") => Kind::Video,
                Some(b"soun") => Kind::Audio,
                Some(b"sbtl") | Some(b"text") | Some(b"subt") => Kind::Subtitle,
                _ => Kind::Other,
            };
        }
        let Some((ns, ne)) = find(b, ds, de, b"minf") else { continue };
        let Some((ss, se)) = find(b, ns, ne, b"stbl") else { continue };
        // the sample entry: the codec, and the size or the sample rate
        if let Some((s, e)) = find(b, ss, se, b"stsd") {
            if let Some(&(code, es, ee)) = boxes(b, s + 8, e).first() {
                t.codec = String::from_utf8_lossy(&code).into_owned();
                match t.kind {
                    Kind::Video => {
                        t.width = u16at(b, es + 24) as u32;
                        t.height = u16at(b, es + 26) as u32;
                        if let Some(&(_, ps, pe)) = boxes(b, es + 78, ee).iter().find(|x| matches!(&x.0, b"avcC" | b"hvcC" | b"av1C" | b"vpcC")) {
                            t.private = b[ps..pe].to_vec();
                        }
                    }
                    Kind::Audio => {
                        t.channels = u16at(b, es + 16) as u32;
                        t.rate = u32at(b, es + 24) >> 16;
                        if let Some(&(_, ps, pe)) = boxes(b, es + 28, ee).iter().find(|x| matches!(&x.0, b"esds" | b"dOps" | b"dfLa")) {
                            t.private = b[ps..pe].to_vec();
                        }
                    }
                    _ => {}
                }
            }
        }
        // the sample tables (14496-12 8.6, 8.7)
        let stts: Vec<(u32, u32)> = find(b, ss, se, b"stts").map(|(s, e)| {
            let (n, at) = table(b, s, e, 8);
            (0..n).map(|i| (u32at(b, at + i * 8), u32at(b, at + i * 8 + 4))).collect()
        }).unwrap_or_default();
        let ctts: Vec<(u32, i32)> = find(b, ss, se, b"ctts").map(|(s, e)| {
            let (n, at) = table(b, s, e, 8);
            (0..n).map(|i| (u32at(b, at + i * 8), u32at(b, at + i * 8 + 4) as i32)).collect()
        }).unwrap_or_default();
        let stsc: Vec<(u32, u32)> = find(b, ss, se, b"stsc").map(|(s, e)| {
            let (n, at) = table(b, s, e, 12);
            (0..n).map(|i| (u32at(b, at + i * 12), u32at(b, at + i * 12 + 4))).collect()
        }).unwrap_or_default();
        let sizes: Vec<u32> = find(b, ss, se, b"stsz").map(|(s, e)| {
            let fixed = u32at(b, s + 4);
            let n = u32at(b, s + 8) as usize;
            // a fixed size may describe more samples than the file holds bytes for: no more than that
            let n = if fixed != 0 { n.min(b.len() / fixed.max(1) as usize) } else { n.min(e.saturating_sub(s + 12) / 4) };
            if fixed != 0 {
                vec![fixed; n.min(1 << 24)]
            } else {
                (0..n).map(|i| u32at(b, s + 12 + i * 4)).collect()
            }
        }).unwrap_or_default();
        let chunks: Vec<u64> = if let Some((s, e)) = find(b, ss, se, b"stco") {
            let (n, at) = table(b, s, e, 4);
            (0..n).map(|i| u32at(b, at + i * 4) as u64).collect()
        } else if let Some((s, e)) = find(b, ss, se, b"co64") {
            let (n, at) = table(b, s, e, 8);
            (0..n).map(|i| u64at(b, at + i * 8)).collect()
        } else {
            Vec::new()
        };
        let sync: Option<Vec<u32>> = find(b, ss, se, b"stss").map(|(s, e)| {
            let (n, at) = table(b, s, e, 4);
            (0..n).map(|i| u32at(b, at + i * 4)).collect()
        });
        // each sample's decoding time, then its place: chunks hold runs of samples (stsc)
        let mut times = Vec::with_capacity(sizes.len());
        let mut dts = 0u64;
        'times: for &(count, delta) in &stts {
            for _ in 0..count {
                // only as many as there are samples: a damaged count is not followed further
                if times.len() >= sizes.len() {
                    break 'times;
                }
                times.push(dts);
                dts = dts.saturating_add(delta as u64);
            }
        }
        let mut offsets = Vec::with_capacity(sizes.len());
        let mut sample = 0usize;
        for (ci, &chunk_at) in chunks.iter().enumerate() {
            let chunk_no = ci as u32 + 1;
            let per = stsc.iter().rev().find(|(first, _)| *first <= chunk_no).map(|x| x.1).unwrap_or(0);
            let mut at = chunk_at;
            for _ in 0..per {
                let Some(&sz) = sizes.get(sample) else { break };
                offsets.push(at);
                at = at.saturating_add(sz as u64);
                sample += 1;
            }
        }
        let mut comp = ctts.iter().flat_map(|&(n, off)| std::iter::repeat_n(off, n as usize));
        for (i, (&size, &at)) in sizes.iter().zip(&offsets).enumerate() {
            let off = comp.next().unwrap_or(0);
            let pts = (times.get(i).copied().unwrap_or(0) as i64).saturating_add(off as i64).max(0) as u64;
            if (at as usize).saturating_add(size as usize) > b.len() {
                break;
            }
            c.packets.push(Packet { track: t.id, pts_ns: (pts as u128 * 1_000_000_000 / timescale as u128) as u64, keyframe: sync.as_ref().is_none_or(|s| s.contains(&(i as u32 + 1))), offset: at as usize, size: size as usize });
        }
        c.tracks.push(t);
    }
    Ok(c)
}
