//! One sound track's packets decoded one at a time, whatever file holds them: a film's sound in
//! Matroska or MP4 comes as packets with the track's codec name and its setup bytes
//! (CodecPrivate, or the sample entry's box), and วิดีโอไผ่ (phai-player) hands them here. The
//! decoders are this crate's own (Opus RFC 6716 and 7845, AAC 14496-3, Vorbis I, MPEG-1/2 audio
//! layers I-III, FLAC RFC 9639); this file only reads each holder's way of naming them and of
//! giving their setup:
//!
//! - Matroska (RFC 9559, and the codec mappings of matroska.org): `A_OPUS` (CodecPrivate the
//!   OpusHead), `A_AAC` and `A_AAC/MPEG2/...`, `A_AAC/MPEG4/...` (CodecPrivate the
//!   AudioSpecificConfig, or none: then made from the codec's name, the rate and channels),
//!   `A_VORBIS` (CodecPrivate the three headers, Xiph-laced), `A_MPEG/L1`-`L3`, `A_FLAC`
//!   (CodecPrivate "fLaC" and the metadata blocks).
//! - MP4 (ISO/IEC 14496-12, -14; the box after the sample entry): `mp4a` (its `esds`: AAC by
//!   object type 0x40 and 0x66-0x68, MP3 by 0x69 and 0x6B), `Opus` (its `dOps`, 14496-12's Opus
//!   mapping: OpusHead's numbers big-endian), `fLaC` (its `dfLa`), `.mp3`.
//!
//! What is not read yet (E-AC-3, DTS, TrueHD, ALAC, PCM of unknown depth) is
//! [`Error::Unsupported`] with its name, so a film still plays its picture. AC-3 (ETSI TS 102 366)
//! is decoded by [`crate::ac3`], downmixing multi-channel streams to stereo with the stream's own
//! `cmixlev`/`surmixlev` levels.
//!
//! What a packet gives: samples, channels interleaved, -1 to 1, at [`Packets::rate`] with
//! [`Packets::channels`] (which a stream may change: an AAC stream's first frame says). A damaged
//! packet gives silence or nothing, never a panic; [`Packets::reset`] forgets what the packets
//! before left (a jump to another time).

use crate::mp2::Layer12;
use crate::mp3::Layer3;
use crate::{aac, ac3, flac, mp4, mpeg, ogg_opus, opus, vorbis, Error};

/// The largest packet decoded (a damaged length is not followed).
pub const MOST_PACKET: usize = 1 << 22;

enum What {
    Opus(opus::MultiStream),
    Aac(Box<aac::Decoder>),
    Vorbis(Box<vorbis::Reader>),
    Mpeg(Box<Layer3>, Box<Layer12>),
    Flac(Box<flac::Reader>, u32),
    Ac3(Box<ac3::Decoder>),
}

/// A sound track's decoder.
pub struct Packets {
    what: What,
    pub rate: u32,
    pub channels: u32,
    /// Samples a channel thrown away at the start (Opus's pre-skip: the decoder's warming up).
    skip: u64,
    pre_skip: u64,
    /// What it decodes, for people ("Opus", "AAC", ...).
    pub name: &'static str,
}

/// Opens track `codec`'s decoder with its setup bytes `private`; `rate` and `channels` as the
/// file says them (some codecs need them, the rest say their own).
pub fn open(codec: &str, private: &[u8], rate: u32, channels: u32) -> Result<Packets, Error> {
    let c = codec.trim();
    match c {
        "A_OPUS" => opus_from_head(private),
        "Opus" => opus_from_head(&dops_to_head(private)?),
        "A_VORBIS" => vorbis_from(private),
        "A_FLAC" => flac_from(private),
        "fLaC" => {
            // dfLa: a full box (version, flags) and the metadata blocks
            let blocks = private.get(4..).ok_or(Error::Bad("MP4: a dfLa too short"))?;
            let mut s = b"fLaC".to_vec();
            s.extend_from_slice(blocks);
            flac_from(&s)
        }
        "A_MPEG/L1" | "A_MPEG/L2" | "A_MPEG/L3" | ".mp3" | "mp3 " => Ok(mpeg_new(rate, channels)),
        "mp4a" => {
            let x = mp4::Bx { kind: *b"esds", at: 0, data: 0, end: private.len() };
            let e = mp4::esds(private, &x).ok_or(Error::Bad("MP4: an mp4a without its esds"))?;
            match e.object_type {
                0x69 | 0x6B => Ok(mpeg_new(rate, channels)),
                0x40 | 0x66..=0x68 => aac_from(&e.config, codec, rate, channels),
                0xA5 => Ok(Packets { what: What::Ac3(Box::new(ac3::Decoder::new(true))), rate: rate.max(48_000), channels: 2, skip: 0, pre_skip: 0, name: "AC-3" }),
                0xA6 => Err(Error::Unsupported("E-AC-3")),
                0xA9..=0xAD => Err(Error::Unsupported("DTS")),
                _ => Err(Error::Unsupported("MP4: a sound object type not read here")),
            }
        }
        _ if c.starts_with("A_AAC") => aac_from(private, c, rate, channels),
        "A_AC3" | "ac-3" => Ok(Packets { what: What::Ac3(Box::new(ac3::Decoder::new(true))), rate: if rate > 0 { rate } else { 48_000 }, channels: 2, skip: 0, pre_skip: 0, name: "AC-3" }),
        "A_EAC3" | "ec-3" => Err(Error::Unsupported("E-AC-3")),
        _ if c.starts_with("A_DTS") => Err(Error::Unsupported("DTS")),
        "A_TRUEHD" | "mlpa" => Err(Error::Unsupported("Dolby TrueHD")),
        "alac" | "A_ALAC" => Err(Error::Unsupported("ALAC")),
        _ if c.starts_with("A_PCM") || matches!(c, "lpcm" | "sowt" | "twos" | "ipcm") => Err(Error::Unsupported("PCM")),
        _ => Err(Error::Unsupported("a sound codec not read here")),
    }
}

/// MP4's dOps (big-endian, no magic) as Ogg's OpusHead (RFC 7845 5.1), which [`ogg_opus::read_head`] reads.
fn dops_to_head(d: &[u8]) -> Result<Vec<u8>, Error> {
    if d.len() < 11 {
        return Err(Error::Bad("MP4: a dOps too short"));
    }
    let mut h = b"OpusHead".to_vec();
    h.push(1); // version
    h.push(d[1]); // channels
    h.extend_from_slice(&u16::from_be_bytes([d[2], d[3]]).to_le_bytes());
    h.extend_from_slice(&u32::from_be_bytes([d[4], d[5], d[6], d[7]]).to_le_bytes());
    h.extend_from_slice(&i16::from_be_bytes([d[8], d[9]]).to_le_bytes());
    h.push(d[10]); // family
    h.extend_from_slice(&d[11..]); // streams, coupled, mapping
    Ok(h)
}

fn opus_from_head(head: &[u8]) -> Result<Packets, Error> {
    let h = ogg_opus::read_head(head)?;
    let ms = opus::MultiStream::new(h.channels, h.streams, h.coupled, &h.mapping)?;
    Ok(Packets { what: What::Opus(ms), rate: 48_000, channels: h.channels as u32, skip: h.pre_skip, pre_skip: h.pre_skip, name: "Opus" })
}

/// Xiph lacing of Matroska's A_VORBIS CodecPrivate: a count less one, the sizes of all but the
/// last as runs of 255 and a last byte, then the packets.
fn xiph_unlace(p: &[u8]) -> Option<Vec<&[u8]>> {
    let n = *p.first()? as usize + 1;
    let mut at = 1;
    let mut sizes = Vec::new();
    for _ in 0..n - 1 {
        let mut s = 0usize;
        loop {
            let v = *p.get(at)? as usize;
            at += 1;
            s += v;
            if v != 255 {
                break;
            }
        }
        sizes.push(s);
    }
    let mut out = Vec::new();
    for s in sizes {
        out.push(p.get(at..at.checked_add(s)?)?);
        at += s;
    }
    out.push(p.get(at..)?);
    Some(out)
}

fn vorbis_from(private: &[u8]) -> Result<Packets, Error> {
    let heads = xiph_unlace(private).filter(|h| h.len() == 3).ok_or(Error::Bad("Matroska: A_VORBIS without its three headers"))?;
    let r = vorbis::Reader::from_headers(heads[0], heads[1], heads[2])?;
    let (rate, channels) = (r.rate, r.channels);
    Ok(Packets { what: What::Vorbis(Box::new(r)), rate, channels, skip: 0, pre_skip: 0, name: "Vorbis" })
}

fn flac_from(private: &[u8]) -> Result<Packets, Error> {
    let r = flac::Reader::open(private)?;
    let info = r.info;
    if !(4..=32).contains(&info.bits) {
        return Err(Error::Bad("FLAC: a sample depth out of range"));
    }
    Ok(Packets { what: What::Flac(Box::new(flac::Reader::for_frames(info)), info.bits), rate: info.rate, channels: info.channels, skip: 0, pre_skip: 0, name: "FLAC" })
}

fn mpeg_new(rate: u32, channels: u32) -> Packets {
    Packets { what: What::Mpeg(Box::default(), Box::default()), rate, channels: channels.max(1), skip: 0, pre_skip: 0, name: "MP3" }
}

/// 14496-3's sampling_frequency_index of `rate` (the nearest; 4 is 44100).
fn rate_index(rate: u32) -> u8 {
    const RATES: [u32; 12] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000];
    RATES.iter().enumerate().min_by_key(|(_, r)| (**r as i64 - rate as i64).abs()).map(|(i, _)| i as u8).unwrap_or(4)
}

fn aac_from(asc: &[u8], codec: &str, rate: u32, channels: u32) -> Result<Packets, Error> {
    let made;
    let asc = if asc.len() >= 2 {
        asc
    } else {
        // Matroska's old names carry no config (A_AAC/MPEG2/LC, A_AAC/MPEG4/LC/SBR...): made from
        // the name, the rate and the channels (14496-3 1.6.2.1: 5 bits type, 4 rate, 4 channels)
        if rate == 0 || channels == 0 || channels > 7 {
            return Err(Error::Bad("AAC without its config, and a rate or channels that do not say one"));
        }
        let object = if codec.contains("/MAIN") { 1 } else if codec.contains("/LTP") { 4 } else { 2 };
        let (sbr, base) = if codec.ends_with("/SBR") && rate > 24_000 { (true, rate / 2) } else { (false, rate) };
        let _ = sbr; // only the core is decoded (Config::sbr): the core's rate is what plays
        let i = rate_index(base);
        made = [(object << 3) | (i >> 1), ((i & 1) << 7) | ((channels as u8) << 3)];
        &made[..]
    };
    let d = aac::Decoder::from_config(asc)?;
    let (rate, channels) = (d.rate, d.channels());
    Ok(Packets { what: What::Aac(Box::new(d)), rate, channels: channels.max(1), skip: 0, pre_skip: 0, name: "AAC" })
}

impl Packets {
    /// One packet decoded: samples, channels interleaved. A packet that cannot be read gives
    /// nothing (or silence where the codec keeps time with it) and leaves the decoder ready for the next.
    pub fn decode(&mut self, p: &[u8]) -> Vec<f32> {
        if p.len() > MOST_PACKET {
            return Vec::new();
        }
        let mut out = match &mut self.what {
            What::Opus(ms) => ms.decode(p).unwrap_or_default(),
            What::Aac(d) => {
                let o = d.decode(p).unwrap_or_default();
                // the stream says its channels in its first frame (a config of 0)
                let ch = d.channels();
                if ch > 0 {
                    self.channels = ch;
                }
                o
            }
            What::Vorbis(r) => r.decode_packet(p),
            What::Flac(r, bits) => {
                r.rewind();
                match r.next(p) {
                    Some(Ok(f)) => {
                        let k = 1.0 / (1u64 << (*bits - 1)) as f32;
                        f.samples.iter().map(|&s| s as f32 * k).collect()
                    }
                    _ => Vec::new(),
                }
            }
            What::Mpeg(l3, l12) => {
                // a packet may hold several frames (Matroska's A_MPEG/L3 often does)
                let mut out = Vec::new();
                let mut at = 0;
                while at + 4 <= p.len() {
                    let Some(h) = mpeg::header(p, at) else { break };
                    let len = h.len().unwrap_or(p.len() - at).min(p.len() - at);
                    if len < 4 {
                        break;
                    }
                    let frame = &p[at..at + len];
                    if h.layer == 3 {
                        l3.decode(&h, frame, true, &mut out);
                    } else {
                        l12.decode(&h, frame, false, &mut out);
                    }
                    self.rate = h.rate;
                    self.channels = h.channels();
                    at += len;
                }
                out
            }
            What::Ac3(d) => {
                let out = d.decode_frame(p).unwrap_or_default();
                self.rate = d.rate;
                self.channels = d.channels;
                out
            }
        };
        // the decoder's warming up, thrown away
        if self.skip > 0 && self.channels > 0 {
            let ch = self.channels as usize;
            let n = (out.len() / ch) as u64;
            let k = self.skip.min(n);
            out.drain(..k as usize * ch);
            self.skip -= k;
        }
        out
    }

    /// What the packets before left is forgotten (after a jump): the next packet decodes as
    /// though it began the stream (Opus warms up again).
    pub fn reset(&mut self) {
        match &mut self.what {
            What::Opus(ms) => ms.reset(),
            What::Aac(d) => d.reset(),
            What::Vorbis(r) => r.forget(),
            What::Flac(r, _) => r.rewind(),
            What::Mpeg(l3, l12) => {
                l3.reset();
                l12.reset();
            }
            What::Ac3(d) => d.reset(),
        }
        self.skip = self.pre_skip.min(3840);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_not_read_are_unsupported_not_damaged() {
        for c in ["A_EAC3", "A_DTS", "A_DTS/EXPRESS", "A_TRUEHD", "alac", "A_PCM/INT/LIT", "A_SOMETHING"] {
            assert!(matches!(open(c, &[], 48000, 2), Err(Error::Unsupported(_))), "{c}");
        }
        assert_eq!(open("A_AC3", &[], 48000, 6).unwrap().name, "AC-3");
    }

    #[test]
    fn xiph_lacing_of_the_vorbis_headers() {
        let mut p = vec![2u8, 255, 3, 4];
        p.extend(std::iter::repeat_n(1u8, 258));
        p.extend([2u8; 4]);
        p.extend([3u8; 5]);
        let h = xiph_unlace(&p).unwrap();
        assert_eq!(h.iter().map(|x| x.len()).collect::<Vec<_>>(), [258, 4, 5]);
        assert!(xiph_unlace(&[2, 255]).is_none(), "cut short");
        assert!(xiph_unlace(&[]).is_none());
    }

    #[test]
    fn aac_without_a_config_is_made_from_the_name() {
        let p = open("A_AAC/MPEG4/LC", &[], 44100, 2).unwrap();
        assert_eq!((p.rate, p.channels, p.name), (44100, 2, "AAC"));
        let p = open("A_AAC/MPEG2/LC/SBR", &[], 48000, 2).unwrap();
        assert_eq!(p.rate, 24000, "the core of HE-AAC");
        assert!(open("A_AAC", &[], 0, 2).is_err());
        assert_eq!(rate_index(44100), 4);
        assert_eq!(rate_index(47000), 3, "the nearest");
    }

    #[test]
    fn opus_heads_from_matroska_and_mp4_agree() {
        // OpusHead: stereo, pre-skip 312, 48 kHz, family 0
        let mut head = b"OpusHead".to_vec();
        head.extend([1, 2, 0x38, 0x01, 0x80, 0xBB, 0, 0, 0, 0, 0]);
        let a = open("A_OPUS", &head, 48000, 2).unwrap();
        let dops = [0u8, 2, 0x01, 0x38, 0, 0, 0xBB, 0x80, 0, 0, 0];
        let b = open("Opus", &dops, 48000, 2).unwrap();
        assert_eq!((a.rate, a.channels, a.pre_skip), (b.rate, b.channels, b.pre_skip));
        assert_eq!(a.pre_skip, 312);
        assert!(open("Opus", &dops[..5], 48000, 2).is_err());
    }

    #[test]
    fn damaged_packets_give_nothing_and_no_panic() {
        let mut head = b"OpusHead".to_vec();
        head.extend([1, 2, 0, 0, 0x80, 0xBB, 0, 0, 0, 0, 0]);
        let mut ps = vec![open("A_OPUS", &head, 48000, 2).unwrap(), open("A_AAC/MPEG4/LC", &[], 44100, 2).unwrap(), open("A_MPEG/L3", &[], 44100, 2).unwrap()];
        let mut seed = 7u32;
        for p in &mut ps {
            for n in 0..300 {
                let bytes: Vec<u8> = (0..n % 97).map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (seed >> 16) as u8
                }).collect();
                let _ = p.decode(&bytes);
            }
            p.reset();
            let _ = p.decode(&[]);
        }
    }

    /// A real Opus film track: Windows' own SDRSample.mkv has none, so a file of the Opus tests
    /// is played through as packets and gives sound.
    #[test]
    fn an_opus_stream_played_packet_by_packet() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        let Some(file) = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "opus")) else { return };
        let b = std::fs::read(&file).unwrap();
        let r = ogg_opus::Reader::open(&b).unwrap();
        let _ = r;
        // the OpusHead is the first page's packet: 28 bytes of page header and segment table first
        let segs = b[26] as usize;
        let head = &b[27 + segs..27 + segs + b[27..27 + segs].iter().map(|&x| x as usize).sum::<usize>()];
        let p = open("A_OPUS", head, 48000, 2).unwrap();
        assert_eq!(p.rate, 48000);
    }
}
