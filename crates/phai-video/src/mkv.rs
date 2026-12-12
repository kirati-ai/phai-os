//! Matroska and WebM, read from their specifications: EBML (RFC 8794) and Matroska (RFC 9559).
//! The tracks (codec, size, sample rate), the duration, and every frame's track, time and place
//! (SimpleBlock and BlockGroup, with Xiph, fixed and EBML lacing). Damaged files give an error or
//! what could be read, never a panic.

use crate::{Container, Error, Kind, Packet, Track};

/// An EBML variable-size integer at `at` (RFC 8794 4): its value (the length marker removed when
/// `strip`), and its length in bytes.
pub fn vint(b: &[u8], at: usize, strip: bool) -> Option<(u64, usize)> {
    let first = *b.get(at)?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    let bytes = b.get(at..at + len)?;
    let mut v = if strip { (first as u64) & (0xFF >> len) } else { first as u64 };
    for &x in &bytes[1..] {
        v = v << 8 | x as u64;
    }
    Some((v, len))
}

/// One element: its id, where its data starts and its size (`None`: unknown size, to the end of
/// its parent).
struct El {
    id: u64,
    data: usize,
    size: Option<usize>,
}

fn element(b: &[u8], at: usize) -> Option<El> {
    let (id, il) = vint(b, at, false)?;
    let (size, sl) = vint(b, at + il, true)?;
    let unknown = size == (1u64 << (7 * sl)) - 1;
    Some(El { id, data: at + il + sl, size: if unknown { None } else { Some(size as usize) } })
}

/// The children of `[start, end)`: (id, data range).
fn children(b: &[u8], start: usize, end: usize) -> Vec<(u64, usize, usize)> {
    let mut out = Vec::new();
    let mut at = start;
    let end = end.min(b.len());
    while at < end {
        let Some(e) = element(b, at) else { break };
        let stop = match e.size {
            Some(s) => e.data.saturating_add(s).min(end),
            None => unknown_end(b, e.id, e.data, end),
        };
        if stop < e.data {
            break;
        }
        out.push((e.id, e.data, stop));
        if stop <= at {
            break;
        }
        at = stop;
    }
    out
}

/// Where an element `id` of unknown size whose data starts at `start` ends (RFC 8794 6.2): at
/// the first element that cannot be one of its children. A Segment's children are the level-1
/// elements, so it runs to a new EBML header or Segment (or `end`); anything else (a Cluster)
/// ends at the next level-1 element (another Cluster, Cues, Tags...), else at `end`.
fn unknown_end(b: &[u8], id: u64, start: usize, end: usize) -> usize {
    const EBML: u64 = 0x1A45DFA3;
    const SEGMENT: u64 = 0x18538067;
    const LEVEL1: [u64; 8] = [0x1F43B675, 0x1C53BB6B, 0x1254C367, 0x1043A770, 0x1941A469, 0x114D9B74, 0x1549A966, 0x1654AE6B];
    let mut at = start;
    while at < end {
        let Some(e) = element(b, at) else { return end };
        if e.id == EBML || e.id == SEGMENT || (id != SEGMENT && LEVEL1.contains(&e.id)) {
            return at;
        }
        // a child of unknown size too (not looked into: no nesting a file could make deep)
        let Some(size) = e.size else { return end };
        let next = e.data.saturating_add(size);
        if next <= at {
            return end;
        }
        at = next;
    }
    end
}

fn uint(b: &[u8], s: usize, e: usize) -> u64 {
    b.get(s..e).map(|x| x.iter().take(8).fold(0u64, |v, &c| v << 8 | c as u64)).unwrap_or(0)
}

fn float(b: &[u8], s: usize, e: usize) -> f64 {
    match b.get(s..e) {
        Some(x) if x.len() == 4 => f32::from_be_bytes([x[0], x[1], x[2], x[3]]) as f64,
        Some(x) if x.len() == 8 => f64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]),
        _ => 0.0,
    }
}

fn text(b: &[u8], s: usize, e: usize) -> String {
    b.get(s..e).map(|x| String::from_utf8_lossy(x).trim_end_matches('\0').to_string()).unwrap_or_default()
}

// element ids (RFC 9559 and RFC 8794)
const EBML: u64 = 0x1A45DFA3;
const DOCTYPE: u64 = 0x4282;
const SEGMENT: u64 = 0x18538067;
const INFO: u64 = 0x1549A966;
const TIMESTAMP_SCALE: u64 = 0x2AD7B1;
const DURATION: u64 = 0x4489;
const TRACKS: u64 = 0x1654AE6B;
const TRACK_ENTRY: u64 = 0xAE;
const TRACK_NUMBER: u64 = 0xD7;
const TRACK_TYPE: u64 = 0x83;
const CODEC_ID: u64 = 0x86;
const CODEC_PRIVATE: u64 = 0x63A2;
const LANGUAGE: u64 = 0x22B59C;
const VIDEO: u64 = 0xE0;
const PIXEL_WIDTH: u64 = 0xB0;
const PIXEL_HEIGHT: u64 = 0xBA;
const AUDIO: u64 = 0xE1;
const SAMPLING_FREQUENCY: u64 = 0xB5;
const CHANNELS: u64 = 0x9F;
const CLUSTER: u64 = 0x1F43B675;
const CLUSTER_TIMESTAMP: u64 = 0xE7;
const SIMPLE_BLOCK: u64 = 0xA3;
const BLOCK_GROUP: u64 = 0xA0;
const BLOCK: u64 = 0xA1;
const REFERENCE_BLOCK: u64 = 0xFB;

pub fn is_matroska(b: &[u8]) -> bool {
    b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
}

/// The frames of one block (RFC 9559 10.3): (offset, length) of each, after its lacing.
fn laced(b: &[u8], start: usize, end: usize, flags: u8) -> Option<Vec<(usize, usize)>> {
    let lacing = (flags >> 1) & 3;
    if lacing == 0 {
        return Some(vec![(start, end - start)]);
    }
    let count = *b.get(start)? as usize + 1;
    let mut at = start + 1;
    let mut sizes: Vec<usize> = Vec::new();
    match lacing {
        1 => {
            // Xiph: each size as 255s and a last byte
            for _ in 0..count - 1 {
                let mut s = 0usize;
                loop {
                    let v = *b.get(at)? as usize;
                    at += 1;
                    s += v;
                    if v != 255 {
                        break;
                    }
                }
                sizes.push(s);
            }
        }
        3 => {
            // EBML: the first size, then signed differences
            let (first, l) = vint(b, at, true)?;
            at += l;
            sizes.push(first as usize);
            for _ in 1..count - 1 {
                let (raw, l) = vint(b, at, true)?;
                at += l;
                let bias = (1i64 << (7 * l - 1)) - 1;
                let next = *sizes.last()? as i64 + raw as i64 - bias;
                sizes.push(usize::try_from(next).ok()?);
            }
        }
        _ => {}
    }
    let used: usize = sizes.iter().sum();
    let rest = end.checked_sub(at)?;
    if lacing == 2 {
        // fixed: all the same
        let each = rest / count;
        return Some((0..count).map(|i| (at + i * each, each)).collect());
    }
    sizes.push(rest.checked_sub(used)?);
    let mut out = Vec::new();
    for s in sizes {
        out.push((at, s));
        at += s;
    }
    (at <= end).then_some(out)
}

/// Reads a Matroska or WebM file.
pub fn read(b: &[u8]) -> Result<Container, Error> {
    if !is_matroska(b) {
        return Err(Error::Bad("not Matroska"));
    }
    let top = children(b, 0, b.len());
    let mut doc = String::new();
    if let Some(&(_, s, e)) = top.iter().find(|c| c.0 == EBML) {
        for (id, cs, ce) in children(b, s, e) {
            if id == DOCTYPE {
                doc = text(b, cs, ce);
            }
        }
    }
    if doc != "matroska" && doc != "webm" {
        return Err(Error::Bad("an EBML file that is not Matroska or WebM"));
    }
    let &(_, ss, se) = top.iter().find(|c| c.0 == SEGMENT).ok_or(Error::Bad("Matroska without a segment"))?;
    let mut c = Container { format: if doc == "webm" { "WebM".into() } else { "Matroska".into() }, ..Default::default() };
    let mut scale = 1_000_000u64; // ns per tick
    let mut duration_ticks = 0.0f64;
    for (id, s, e) in children(b, ss, se) {
        match id {
            INFO => {
                for (cid, cs, ce) in children(b, s, e) {
                    match cid {
                        TIMESTAMP_SCALE => scale = uint(b, cs, ce).max(1),
                        DURATION => duration_ticks = float(b, cs, ce),
                        _ => {}
                    }
                }
            }
            TRACKS => {
                for (tid, ts, te) in children(b, s, e).into_iter().filter(|t| t.0 == TRACK_ENTRY) {
                    let mut t = Track::default();
                    for (cid, cs, ce) in children(b, ts, te) {
                        match cid {
                            TRACK_NUMBER => t.id = uint(b, cs, ce) as u32,
                            TRACK_TYPE => {
                                t.kind = match uint(b, cs, ce) {
                                    1 => Kind::Video,
                                    2 => Kind::Audio,
                                    17 => Kind::Subtitle,
                                    _ => Kind::Other,
                                }
                            }
                            CODEC_ID => t.codec = text(b, cs, ce),
                            CODEC_PRIVATE => t.private = b[cs..ce].to_vec(),
                            LANGUAGE => t.language = text(b, cs, ce),
                            VIDEO => {
                                for (vid, vs, ve) in children(b, cs, ce) {
                                    match vid {
                                        PIXEL_WIDTH => t.width = uint(b, vs, ve) as u32,
                                        PIXEL_HEIGHT => t.height = uint(b, vs, ve) as u32,
                                        _ => {}
                                    }
                                }
                            }
                            AUDIO => {
                                for (aid, as_, ae) in children(b, cs, ce) {
                                    match aid {
                                        SAMPLING_FREQUENCY => t.rate = float(b, as_, ae) as u32,
                                        CHANNELS => t.channels = uint(b, as_, ae) as u32,
                                        _ => {}
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    let _ = tid;
                    c.tracks.push(t);
                }
            }
            CLUSTER => {
                let mut base = 0u64;
                for (cid, cs, ce) in children(b, s, e) {
                    let (block, key_known) = match cid {
                        CLUSTER_TIMESTAMP => {
                            base = uint(b, cs, ce);
                            continue;
                        }
                        SIMPLE_BLOCK => ((cs, ce), true),
                        BLOCK_GROUP => {
                            let kids = children(b, cs, ce);
                            let Some(&(_, bs, be)) = kids.iter().find(|k| k.0 == BLOCK) else { continue };
                            // a block with no ReferenceBlock is a keyframe (RFC 9559 10.2)
                            let key = !kids.iter().any(|k| k.0 == REFERENCE_BLOCK);
                            let (track, rel, frames) = match block_header(b, bs, be) {
                                Some(x) => x,
                                None => continue,
                            };
                            push(&mut c, track, base, rel, key, frames, scale);
                            continue;
                        }
                        _ => continue,
                    };
                    let _ = key_known;
                    let (bs, be) = block;
                    let Some((track, rel, frames)) = block_header(b, bs, be) else { continue };
                    let key = b.get(bs + vint(b, bs, true).map(|v| v.1).unwrap_or(1) + 2).is_some_and(|f| f & 0x80 != 0);
                    push(&mut c, track, base, rel, key, frames, scale);
                }
            }
            _ => {}
        }
    }
    c.duration_ns = (duration_ticks * scale as f64) as u64;
    if c.duration_ns == 0 {
        c.duration_ns = c.packets.iter().map(|p| p.pts_ns).max().unwrap_or(0);
    }
    Ok(c)
}

/// A block's track, its time relative to its cluster, and its frames (offset, length).
type BlockHeader = (u32, i16, Vec<(usize, usize)>);

/// A block's track, its time relative to its cluster, and its frames.
fn block_header(b: &[u8], s: usize, e: usize) -> Option<BlockHeader> {
    let (track, l) = vint(b, s, true)?;
    let rel = i16::from_be_bytes([*b.get(s + l)?, *b.get(s + l + 1)?]);
    let flags = *b.get(s + l + 2)?;
    let frames = laced(b, s + l + 3, e, flags)?;
    Some((track as u32, rel, frames))
}

fn push(c: &mut Container, track: u32, base: u64, rel: i16, key: bool, frames: Vec<(usize, usize)>, scale: u64) {
    let t = (base as i64).saturating_add(rel as i64).max(0) as u64;
    let t = t.saturating_mul(scale);
    for (offset, size) in frames {
        c.packets.push(Packet { track, pts_ns: t, keyframe: key, offset, size });
    }
}
