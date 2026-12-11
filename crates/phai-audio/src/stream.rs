//! Sound read a block at a time, whatever the file (FLAC, Ogg Vorbis, Ogg Opus, WAV, MP3, AAC in
//! ADTS or in MP4), for a player: it
//! never holds a whole song decoded (five minutes of CD sound would be 106 MB of samples), it can
//! jump to any time, and a damaged block is told and stepped over while the rest plays.
//!
//! Every block is floats between -1 and 1, channels interleaved in WAVE's order (front left,
//! front right, centre, LFE, back left, back right, side left, side right): FLAC and WAV have it
//! already; Vorbis's own order (Vorbis I 4.3.9), which Opus's mapping family 1 shares (RFC
//! 7845 5.1.1.2), is turned into it. MPEG audio has one or two.
//! AAC's channel configurations are placed in it (`aac::Pos`): one, two, three (FL FR FC), six
//! (5.1, the LFE silent where there is none; a back centre shared by BL and BR) or eight.

use std::sync::Arc;

use crate::{adts, flac, m4a, mpeg, ogg_opus, vorbis, wav, Error};

/// What a file is, by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Flac,
    Vorbis,
    Wav,
    /// MPEG audio: Layer III (MP3), and Layers I and II.
    Mp3,
    /// AAC-LC in ADTS frames (`.aac`); HE-AAC's core.
    Aac,
    /// Opus in Ogg (`.opus`, RFC 7845), always 48 kHz.
    Opus,
    /// AAC in MP4 (`.m4a`, `.m4b`, an `.mp4`'s sound).
    M4a,
}

/// What kind of sound `b` is, if one read here.
pub fn kind(b: &[u8]) -> Option<Kind> {
    if flac::is_flac(b) {
        Some(Kind::Flac)
    } else if ogg_opus::is_ogg_opus(b) {
        Some(Kind::Opus)
    } else if vorbis::is_ogg_vorbis(b) {
        Some(Kind::Vorbis)
    } else if wav::is_wav(b) {
        Some(Kind::Wav)
    } else if m4a::is_m4a(b) {
        // before MPEG and ADTS: an mdat full of AAC can hold what looks like their sync words
        Some(Kind::M4a)
    } else if adts::is_adts_at_start(b) {
        Some(Kind::Aac)
    } else if mpeg::is_mpeg(b) {
        Some(Kind::Mp3)
    } else if adts::is_adts(b) {
        Some(Kind::Aac)
    } else {
        None
    }
}

enum Inner {
    Flac(flac::Reader),
    Vorbis(Box<vorbis::Reader>),
    Wav { info: wav::Info, at: u64 },
    Mpeg(Box<mpeg::Reader>),
    Aac(Box<adts::Reader>),
    Opus(Box<ogg_opus::Reader>),
    M4a(Box<m4a::Reader>),
}

/// A song being read.
pub struct Decoder {
    data: Arc<[u8]>,
    inner: Inner,
    pub kind: Kind,
    pub rate: u32,
    pub channels: u32,
    /// Bits a sample as stored (FLAC, WAV); 0 for Vorbis, MP3, AAC and M4A, which have none.
    pub bits: u32,
    /// Frames (a sample a channel) in the whole song; 0: not known.
    pub total: u64,
}

/// Frames a WAV block holds (about 93 ms at 44.1 kHz, as a FLAC frame of 4096).
const WAV_BLOCK: u64 = 4096;

/// Vorbis I 4.3.9's channel order, as the WAVE order's places: `ORDER[n-1][k]` is where Vorbis's
/// channel `k` goes.
const VORBIS_TO_WAVE: [&[usize]; 8] = [&[0], &[0, 1], &[0, 2, 1], &[0, 1, 2, 3], &[0, 2, 1, 3, 4], &[0, 2, 1, 4, 5, 3], &[0, 2, 1, 6, 7, 4, 3], &[0, 2, 1, 6, 7, 4, 5, 3]];

/// Frames of `n` channels from Vorbis's order into WAVE's.
fn vorbis_to_wave(mut v: Vec<f32>, n: usize) -> Vec<f32> {
    if n > 2 && n <= 8 {
        let order = VORBIS_TO_WAVE[n - 1];
        let mut was = [0f32; 8];
        for frame in v.chunks_exact_mut(n) {
            was[..n].copy_from_slice(frame);
            for (k, &place) in order.iter().enumerate() {
                frame[place] = was[k];
            }
        }
    }
    v
}

impl Decoder {
    /// The song's headers read; nothing decoded yet.
    pub fn open(data: Arc<[u8]>) -> Result<Decoder, Error> {
        let b: &[u8] = &data;
        let (inner, kind, rate, channels, bits, total) = match kind(b) {
            Some(Kind::Flac) => {
                let r = flac::Reader::open(b)?;
                let i = r.info;
                if i.channels == 0 || i.bits < 4 || i.bits > 32 {
                    return Err(Error::Bad("FLAC: STREAMINFO"));
                }
                (Inner::Flac(r), Kind::Flac, i.rate, i.channels, i.bits, i.total)
            }
            Some(Kind::Vorbis) => {
                let r = vorbis::Reader::open(b)?;
                let (rate, ch, total) = (r.rate, r.channels, r.total);
                (Inner::Vorbis(Box::new(r)), Kind::Vorbis, rate, ch, 0, total)
            }
            Some(Kind::Wav) => {
                let info = wav::info(b)?;
                (Inner::Wav { info, at: 0 }, Kind::Wav, info.rate, info.channels, info.bits, info.frames())
            }
            Some(Kind::Mp3) => {
                let r = mpeg::Reader::open(b)?;
                let (rate, ch, total) = (r.rate, r.channels, r.total);
                (Inner::Mpeg(Box::new(r)), Kind::Mp3, rate, ch, 0, total)
            }
            Some(Kind::Aac) => {
                let r = adts::Reader::open(b)?;
                let (rate, ch, total) = (r.rate, r.channels, r.total);
                (Inner::Aac(Box::new(r)), Kind::Aac, rate, ch, 0, total)
            }
            Some(Kind::Opus) => {
                let r = ogg_opus::Reader::open(b)?;
                let (ch, total) = (r.channels, r.total);
                (Inner::Opus(Box::new(r)), Kind::Opus, 48000, ch, 0, total)
            }
            Some(Kind::M4a) => {
                let r = m4a::Reader::open(b)?;
                let (rate, ch, total) = (r.rate, r.channels, r.total);
                (Inner::M4a(Box::new(r)), Kind::M4a, rate, ch, 0, total)
            }
            None => return Err(Error::Bad("not a sound file read here (FLAC, Ogg Vorbis, Ogg Opus, WAV, MP3, AAC, M4A)")),
        };
        if rate == 0 || channels == 0 {
            return Err(Error::Bad("no rate or no channels"));
        }
        Ok(Decoder { data, inner, kind, rate, channels, bits, total })
    }

    /// The next block, or None at the end. An error is one damaged block; the call after goes on.
    pub fn next(&mut self) -> Option<Result<Vec<f32>, Error>> {
        let b: &[u8] = &self.data;
        match &mut self.inner {
            Inner::Flac(r) => {
                let scale = 1.0 / (1u64 << (r.info.bits - 1)) as f32;
                r.next(b).map(|f| f.map(|f| f.samples.iter().map(|&s| s as f32 * scale).collect()))
            }
            Inner::Vorbis(r) => {
                let n = r.channels as usize;
                r.next(b).map(|block| block.map(|v| vorbis_to_wave(v, n)))
            }
            Inner::Opus(r) => {
                let n = r.channels as usize;
                // family 255 says nothing of where its channels go: left as they come
                let family = r.head.family;
                r.next(b).map(|block| block.map(|v| if family == 255 { v } else { vorbis_to_wave(v, n) }))
            }
            Inner::Wav { info, at } => {
                let total = info.frames();
                if *at >= total {
                    return None;
                }
                let n = (total - *at).min(WAV_BLOCK);
                let ch = info.channels as usize;
                let first = *at as usize * ch;
                let out = (first..first + n as usize * ch).map(|i| wav::sample(b, info, i)).collect();
                *at += n;
                Some(Ok(out))
            }
            Inner::Mpeg(r) => r.next(b),
            Inner::Aac(r) => r.next(b),
            Inner::M4a(r) => r.next(b),
        }
    }

    /// Moves to frame `frame` (a sample a channel): the next block starts there or a little before
    /// (a FLAC frame's start; a Vorbis page's; MP3, AAC and M4A land on the sample itself, the frames
    /// before decoded to prime them). Where it starts.
    pub fn seek(&mut self, frame: u64) -> u64 {
        let b: &[u8] = &self.data;
        match &mut self.inner {
            Inner::Flac(r) => r.seek(b, frame),
            Inner::Vorbis(r) => r.seek(b, frame),
            Inner::Wav { info, at } => {
                *at = frame.min(info.frames());
                *at
            }
            Inner::Mpeg(r) => r.seek(b, frame),
            Inner::Aac(r) => r.seek(b, frame),
            Inner::Opus(r) => r.seek(b, frame),
            Inner::M4a(r) => r.seek(b, frame),
        }
    }

    /// The song's length in seconds (0: not known).
    pub fn seconds(&self) -> f64 {
        self.total as f64 / self.rate as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn all(d: &mut Decoder) -> Vec<f32> {
        let mut v = Vec::new();
        while let Some(b) = d.next() {
            v.extend(b.unwrap());
        }
        v
    }

    /// A WAV file around `samples`: PCM (tag 1), float (3) or extensible (0xFFFE), with a LIST
    /// chunk of an odd length before the data (its pad byte stepped over).
    pub fn wav_file(tag: u16, rate: u32, channels: u16, bits: u16, samples: &[u8]) -> Vec<u8> {
        let mut fmt = Vec::new();
        let block = channels * bits / 8;
        let plain = if tag == 0xFFFE { 1 } else { tag };
        fmt.extend_from_slice(&tag.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&rate.to_le_bytes());
        fmt.extend_from_slice(&(rate * block as u32).to_le_bytes());
        fmt.extend_from_slice(&block.to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        if tag == 0xFFFE {
            fmt.extend_from_slice(&22u16.to_le_bytes());
            fmt.extend_from_slice(&bits.to_le_bytes());
            fmt.extend_from_slice(&3u32.to_le_bytes());
            // KSDATAFORMAT_SUBTYPE_PCM: 00000001-0000-0010-8000-00aa00389b71
            fmt.extend_from_slice(&plain.to_le_bytes());
            fmt.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        }
        let mut body = b"WAVE".to_vec();
        let mut chunk = |id: &[u8], b: &[u8]| {
            body.extend_from_slice(id);
            body.extend_from_slice(&(b.len() as u32).to_le_bytes());
            body.extend_from_slice(b);
            if b.len() % 2 == 1 {
                body.push(0);
            }
        };
        chunk(b"fmt ", &fmt);
        chunk(b"LIST", b"INFOINAM\x03\x00\x00\x00ab\x00");
        chunk(b"data", samples);
        let mut f = b"RIFF".to_vec();
        f.extend_from_slice(&(body.len() as u32).to_le_bytes());
        f.extend(body);
        f
    }

    /// Every FLAC file read a frame at a time is the whole decode, sample for sample.
    #[test]
    fn flac_by_frames_is_the_whole() {
        for name in ["mono16", "stereo16", "stereo24", "mono8", "six16", "steps16"] {
            let b = data(&format!("{name}.flac"));
            let whole = flac::decode(&b).unwrap();
            let mut d = Decoder::open(b.into()).unwrap();
            assert_eq!((d.kind, d.rate, d.channels, d.bits), (Kind::Flac, whole.rate, whole.channels, whole.bits), "{name}");
            let scale = 1.0 / (1u64 << (whole.bits - 1)) as f32;
            let got = all(&mut d);
            assert_eq!(got.len(), whole.samples.len(), "{name}");
            assert!(got.iter().zip(&whole.samples).all(|(a, b)| *a == *b as f32 * scale), "{name}");
            assert_eq!(d.total * d.channels as u64, whole.samples.len() as u64, "{name}: STREAMINFO's length");
        }
    }

    /// A jump into a FLAC file lands on the start of the frame that holds the time asked for, and
    /// what follows is the whole decode from there; past the end, the last frame; 0, the start.
    #[test]
    fn flac_seeks_to_the_frame() {
        let b = data("stereo16.flac");
        let whole = flac::decode(&b).unwrap();
        let ch = whole.channels as u64;
        let mut d = Decoder::open(b.into()).unwrap();
        for want in [0, 1, 5000, d.total / 2, d.total - 1, d.total + 99_999] {
            let at = d.seek(want);
            assert!(at <= want, "{want}: landed at {at}");
            assert!(want.min(d.total) - at < 8192, "{want}: landed at {at}, a frame away at most");
            let first = d.next().unwrap().unwrap();
            let from = (at * ch) as usize;
            let scale = 1.0 / 32768.0;
            assert!(first.iter().zip(&whole.samples[from..]).all(|(a, b)| *a == *b as f32 * scale), "{want}");
        }
    }

    /// Ogg Vorbis read a packet at a time is the whole decode; its channels in WAVE's order.
    #[test]
    fn vorbis_by_packets_is_the_whole() {
        for name in ["stereo44", "mono22", "stereo48q9"] {
            let b = data(&format!("{name}.ogg"));
            let whole = vorbis::decode(&b).unwrap();
            let mut d = Decoder::open(b.into()).unwrap();
            assert_eq!((d.kind, d.rate, d.channels), (Kind::Vorbis, whole.rate, whole.channels));
            assert_eq!(all(&mut d), whole.samples, "{name}");
            assert_eq!(d.total * d.channels as u64, whole.samples.len() as u64, "{name}: the last granule");
        }
    }

    /// A jump into Vorbis lands on a page; what follows is the whole decode at the place said
    /// (within the one block a short window leaves unknown), and reading goes on to the end.
    #[test]
    fn vorbis_seeks_to_a_page() {
        let b = data("stereo44.ogg");
        let whole = vorbis::decode(&b).unwrap();
        let ch = whole.channels as usize;
        let mut d = Decoder::open(b.into()).unwrap();
        for want in [0u64, 20_000, d.total / 2, d.total - 2000] {
            let at = d.seek(want);
            assert!(at <= want + 1024, "{want}: at {at}");
            let mut got = Vec::new();
            while got.len() < 512 * ch {
                got.extend(d.next().unwrap().unwrap());
            }
            // the place where the samples that followed are found in the whole decode
            let probe = &got[..256 * ch];
            let found = (0..whole.samples.len() / ch - 256).find(|k| probe.iter().zip(&whole.samples[k * ch..]).all(|(a, b)| (a - b).abs() < 1e-6)).expect("found in the whole");
            assert!((found as i64 - at as i64).abs() <= 512, "{want}: said {at}, found at {found}");
            if want == 0 {
                assert_eq!(found, 0, "the start exactly");
            }
        }
    }

    /// WAV: 16 and 24 bits, 8 bits unsigned, floats, the extensible header; each the samples it
    /// was made from (libsndfile's decodes of the FLAC files: the reference's numbers).
    #[test]
    fn wav_is_what_was_written() {
        let ints = |name: &str| -> Vec<i32> { data(name).chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() };
        for (name, rate, ch, bits, tag) in [("stereo16", 44100u32, 2u16, 16u16, 1u16), ("stereo24", 48000, 2, 24, 1), ("mono8", 8000, 1, 8, 1), ("stereo16", 44100, 2, 16, 0xFFFE)] {
            let s = ints(&format!("{name}.pcm"));
            let bytes: Vec<u8> = s.iter().flat_map(|&v| match bits {
                8 => vec![(v + 128) as u8],
                16 => (v as i16).to_le_bytes().to_vec(),
                _ => v.to_le_bytes()[..3].to_vec(),
            }).collect();
            let f = wav_file(tag, rate, ch, bits, &bytes);
            let w = wav::decode(&f).unwrap();
            assert_eq!((w.rate, w.channels, w.bits), (rate, ch as u32, bits as u32), "{name}");
            assert_eq!(w.samples, s, "{name} {tag}");
            let mut d = Decoder::open(f.into()).unwrap();
            assert_eq!(d.total as usize, s.len() / ch as usize);
            let scale = 1.0 / (1u64 << (bits - 1)) as f32;
            assert!(all(&mut d).iter().zip(&s).all(|(a, b)| *a == *b as f32 * scale), "{name}");
        }
        let floats: Vec<f32> = data("stereo44.f32").chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        let f = wav_file(3, 44100, 2, 32, &bytes);
        assert!(wav::decode(&f).is_err(), "floats are the stream's");
        let mut d = Decoder::open(f.into()).unwrap();
        assert_eq!(all(&mut d), floats);
        assert_eq!(d.seek(1000), 1000);
        assert_eq!(d.next().unwrap().unwrap()[..2], floats[2000..2002]);
    }

    /// Cut, damaged or foreign files: an error or what could be read, never a panic or a hang.
    #[test]
    fn damage_never_stops_it() {
        for name in ["stereo16.flac", "stereo44.ogg"] {
            let f = data(name);
            for cut in (0..f.len()).step_by(997) {
                if let Ok(mut d) = Decoder::open(f[..cut].to_vec().into()) {
                    let mut n = 0;
                    while let Some(_b) = d.next() {
                        n += 1;
                        assert!(n < 100_000, "{name} cut at {cut}: it goes on");
                    }
                    d.seek(d.total / 2);
                }
            }
            // a changed byte in the middle: that block is an error, the rest read
            let mut g = f.clone();
            let mid = g.len() / 2;
            g[mid] ^= 0x55;
            let mut d = Decoder::open(g.into()).unwrap();
            let (mut good, mut bad) = (0, 0);
            while let Some(b) = d.next() {
                if b.is_ok() { good += 1 } else { bad += 1 }
            }
            assert!(good > 3, "{name}: the rest is read ({good} good, {bad} bad)");
        }
        let short = wav_file(1, 8000, 1, 16, &[1, 2, 3]);
        let mut d = Decoder::open(short.into()).unwrap();
        assert_eq!(all(&mut d).len(), 1, "a half frame at the end is left out");
        for junk in [&b""[..], b"RIFF", b"RIFF\x04\0\0\0WAVE", b"fLaC\0\0\0", b"OggS", b"ID3\x04\0\0\0\0\0\0", b"plain words"] {
            assert!(Decoder::open(junk.to_vec().into()).is_err(), "{junk:?}");
        }
    }
}
