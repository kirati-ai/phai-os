//! MP4, read from its specifications: the ISO base media file format (ISO/IEC 14496-12) and MP4
//! (14496-14). The boxes, the movie, its tracks, their sample entries and where every sample is
//! are read by phai-audio's `mp4` (one reader of MP4 for Phai's sound and video); here the
//! tracks become [`Track`]s and the samples [`Packet`]s, with each one's time (stts, ctts) and
//! whether a decoder may start at it (stss). Samples in fragments (moof) are not given here yet:
//! their times are in the fragments, which this reader does not follow (phai-audio's `m4a` plays
//! a fragmented file's sound).

use crate::{Container, Error, Kind, Packet, Track};
use phai_audio::mp4 as iso;

pub fn is_mp4(b: &[u8]) -> bool {
    iso::is_iso(b)
}

/// Reads an MP4 file.
pub fn read(b: &[u8]) -> Result<Container, Error> {
    let moov = iso::top(b, b"moov", usize::MAX).ok_or(Error::Bad("MP4 without a moov box"))?;
    let m = iso::movie(b, moov);
    let mut c = Container { format: "MP4".into(), ..Default::default() };
    if m.timescale > 0 {
        c.duration_ns = (m.duration as u128 * 1_000_000_000 / m.timescale as u128).min(u64::MAX as u128) as u64;
    }
    for tr in &m.tracks {
        let mut t = Track { id: tr.id, language: tr.language.clone(), ..Track::default() };
        t.kind = match &tr.handler {
            b"vide" => Kind::Video,
            b"soun" => Kind::Audio,
            b"sbtl" | b"text" | b"subt" => Kind::Subtitle,
            _ => Kind::Other,
        };
        let Some(stbl) = tr.stbl else { continue };
        // the sample entry: the codec, and the size or the sample rate
        if let Some(e) = tr.entry {
            t.codec = String::from_utf8_lossy(&e.kind).into_owned();
            match t.kind {
                Kind::Video => {
                    t.width = iso::u16at(b, e.data + 24) as u32;
                    t.height = iso::u16at(b, e.data + 26) as u32;
                    if let Some(x) = iso::boxes(b, e.data + 78, e.end).find(|x| matches!(&x.kind, b"avcC" | b"hvcC" | b"av1C" | b"vpcC")) {
                        t.private = b[x.data..x.end].to_vec();
                    }
                }
                Kind::Audio => {
                    let s = iso::sound(b, &e);
                    t.channels = s.channels;
                    t.rate = s.rate;
                    let found = iso::boxes(b, s.boxes_at, e.end).find_map(|x| match &x.kind {
                        b"esds" | b"dOps" | b"dfLa" => Some(x),
                        b"wave" => x.child(b, b"esds"),
                        _ => None,
                    });
                    if let Some(x) = found {
                        t.private = b[x.data..x.end].to_vec();
                    }
                }
                _ => {}
            }
        }
        let timescale = tr.timescale.max(1) as u128;
        let index = iso::Index::of(b, tr, &m);
        // the samples of the tables (fragments come after them; not read here yet)
        let count = index.count - index.fragment_samples;
        let mut stts = iso::stts(b, stbl).flat_map(|(n, d)| std::iter::repeat_n(d, n as usize));
        let ctts_at = stbl.child(b, b"ctts");
        let mut ctts = ctts_at.into_iter().flat_map(|x| {
            let n = (iso::u32at(b, x.data + 4) as usize).min(x.end.saturating_sub(x.data + 8) / 8);
            (0..n).flat_map(move |i| std::iter::repeat_n(iso::u32at(b, x.data + 12 + i * 8) as i32, iso::u32at(b, x.data + 8 + i * 8) as usize))
        });
        // stss lists the sync samples in order (8.6.2): followed with one place, not searched
        let stss = stbl.child(b, b"stss").map(|x| (x.data + 8, (iso::u32at(b, x.data + 4) as usize).min(x.end.saturating_sub(x.data + 8) / 4)));
        let mut sync_i = 0;
        let mut dts = 0u64;
        let mut a = index.at(b, 0);
        while let Some(s) = a {
            if s.k >= count {
                break;
            }
            let Some(_) = s.bytes(b) else { break };
            let delta = stts.next().unwrap_or(0);
            let off = ctts.next().unwrap_or(0);
            let pts = (dts as i64).saturating_add(off as i64).max(0) as u64;
            let keyframe = match stss {
                None => true,
                Some((at, n)) => {
                    let no = s.k as u32 + 1;
                    while sync_i < n && iso::u32at(b, at + sync_i * 4) < no {
                        sync_i += 1;
                    }
                    sync_i < n && iso::u32at(b, at + sync_i * 4) == no
                }
            };
            c.packets.push(Packet { track: t.id, pts_ns: (pts as u128 * 1_000_000_000 / timescale).min(u64::MAX as u128) as u64, keyframe, offset: s.offset as usize, size: s.size as usize });
            dts = dts.saturating_add(delta as u64);
            a = index.after(b, s);
        }
        c.tracks.push(t);
    }
    Ok(c)
}
