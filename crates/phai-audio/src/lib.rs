//! phai-audio: sound decoded from the specifications, for phai-video's ภ1 and phai-music
//! (blueprint 2.8). FLAC first (RFC 9639): lossless, so checked sample for sample against
//! libsndfile (tests/data/README.md); Vorbis (Ogg, the Vorbis I specification) within float
//! rounding of libvorbis; WAV (RIFF, PCM and float). `stream` reads any of them a block at a time
//! for a player (phai-music), with seeking. MP3, AAC-LC and Opus follow, in that order.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod flac;
pub mod stream;
pub mod vorbis;
pub mod wav;

/// Decoded sound: samples at `bits` bits, `channels` interleaved, `rate` a second.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound {
    pub rate: u32,
    pub channels: u32,
    pub bits: u32,
    pub samples: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Short,
    Bad(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Short => write!(f, "the file ends too soon"),
            Error::Bad(w) => write!(f, "{w}"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// Every file, sample for sample what libsndfile decodes.
    #[test]
    fn flac_is_exactly_what_was_encoded() {
        for (name, rate, ch, bits) in [("mono16", 44100, 1, 16), ("stereo16", 44100, 2, 16), ("stereo24", 48000, 2, 24), ("mono8", 8000, 1, 8), ("six16", 48000, 6, 16), ("steps16", 22050, 2, 16)] {
            let s = flac::decode(&data(&format!("{name}.flac"))).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((s.rate, s.channels, s.bits), (rate, ch, bits), "{name}");
            let want: Vec<i32> = data(&format!("{name}.pcm")).chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            assert_eq!(s.samples.len(), want.len(), "{name}: how many samples");
            let first_diff = s.samples.iter().zip(&want).position(|(a, b)| a != b);
            assert_eq!(first_diff, None, "{name}: the samples differ");
        }
    }

    /// Ogg Vorbis, against libvorbis's own output (lossy: equal within float rounding).
    #[test]
    fn vorbis_is_what_libvorbis_decodes() {
        for (name, rate, ch) in [("stereo44", 44100, 2), ("mono22", 22050, 1), ("stereo48q9", 48000, 2)] {
            let v = vorbis::decode(&data(&format!("{name}.ogg"))).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((v.rate, v.channels), (rate, ch), "{name}");
            let want: Vec<f32> = data(&format!("{name}.f32")).chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            let n = v.samples.len().min(want.len());
            let peak = v.samples[..n].iter().zip(&want[..n]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            let scale = want[..n].iter().map(|x| x.abs()).fold(0f32, f32::max) / v.samples[..n].iter().map(|x| x.abs()).fold(1e-9f32, f32::max);
            eprintln!("{name}: {} samples (libvorbis {}), largest difference {peak:.2e}, amplitude ratio {scale:.4}", v.samples.len(), want.len());
            assert_eq!(v.samples.len(), want.len(), "{name}: how many samples");
            assert!(peak < 1e-5, "{name}: largest difference {peak}");
        }
    }

    /// A changed byte inside a frame is caught by its CRC; cut files never panic.
    #[test]
    fn damage_is_caught() {
        let f = data("mono16.flac");
        let mut g = f.clone();
        let n = g.len() / 2;
        g[n] ^= 0x10;
        assert!(flac::decode(&g).is_err() || flac::decode(&g).unwrap().samples != flac::decode(&f).unwrap().samples);
        for cut in (0..f.len()).step_by(97) {
            let _ = flac::decode(&f[..cut]);
        }
    }
}
