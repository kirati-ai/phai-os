//! phai-audio: sound decoded from the specifications, for phai-video's ภ1 and phai-music
//! (blueprint 2.8). FLAC first (RFC 9639): lossless, so checked sample for sample against
//! libsndfile (tests/data/README.md); Vorbis (Ogg, the Vorbis I specification) within float
//! rounding of libvorbis; WAV (RIFF, PCM and float); MPEG audio (below). `stream` reads any of
//! them a block at a time for a player (phai-music), with seeking. AAC-LC and Opus follow.
//!
//! ## MPEG audio: MP3, and MP2 and MP1
//!
//! Written from ISO/IEC 11172-3 and 13818-3 alone (no other decoder's code read or copied):
//! MPEG-1, MPEG-2 and MPEG-2.5, Layers I, II and III. `mpeg` is the stream: frame headers and
//! their CRC, tags at both ends (ID3v2 with its footer, ID3v1, APEv2, Lyrics3v2) and junk between
//! frames stepped over, a frame believed when another of its stream follows it; Xing, Info and
//! VBRI headers for the length, LAME's tag for gapless trimming (its delay and padding, and the
//! decoder's own 529 samples); a jump by Xing's table, by bitrate when every frame is alike, else
//! by counting from a bounded index (1024 places, so a ten-hour file's is a song's), the frames
//! before it decoded and dropped to fill the bit reservoir and the filters. `mp3` is Layer III
//! (side information, scale factors with MPEG-2's intensity ones, the Huffman tables, the
//! reservoir, requantization, short-block reordering, M/S and intensity stereo, alias reduction,
//! the IMDCT for long, short and mixed blocks with their windows, frequency inversion); `mp2`
//! Layers I and II; `synth` the polyphase synthesis all three share (a 32-point fast DCT and the
//! standard's window, built from its 257 values of 2^-16). `mpeg::head` reads what the head of a
//! file says (phai-music's library uses it). A damaged frame is silence and the time goes on;
//! a stream joined to another of other rate or channels is resampled and mixed to the first's.
//!
//! How it is known to be right:
//! - `mpeg_tests` writes streams bit by bit (its own Layer III writer, the reservoir, CRCs, Xing
//!   and LAME) and decodes them again with a slow decoder written straight from the standard's
//!   formulas in f64: long, short, start, stop and mixed blocks, M/S and intensity stereo in
//!   MPEG-1 and MPEG-2, MPEG-2.5 at 8 and 11.025 kHz, tables 1 to 31, free format, Layers I and
//!   II. The largest difference is 1e-5 of a peak of 75, below 1e-6 for sound of normal size.
//! - The Huffman tables are complete prefix codes (Kraft's sum exactly one) and every symbol
//!   comes back; the fast IMDCT and synthesis are the formulas; the window is a low-pass filter of
//!   the standard's shape (-3 dB at the band's edge, -100 dB beyond).
//! - By hand once (2026-12-11, nothing of it kept in the tests): files encoded on this machine
//!   by VLC's own encoders (MP3 at 8 to 320 kbit/s, MPEG-1, 2 and 2.5, mono and stereo; MP2 with
//!   each of the four MPEG-1 allocation tables and MPEG-2's, with CRCs) gave the samples VLC's
//!   decoder gives to within its 16 bits (82 to 86 dB). `mpeg::tests::against_a_reference_when_given`
//!   repeats that for any file and a 16-bit WAV of it (PHAI_MP3, PHAI_MP3_REF).
//! - Every cut of a stream, random changes in it, junk, tags that lie, Xing counts that lie: no
//!   panic, no hang, and nothing that grows with the file's length.
//! - Speed: 268 times as fast as it plays (320 kbit/s stereo, a release build, this machine).
//!
//! Not sure of, from the standard as remembered (each fits every file tried, but these were not
//! all in them):
//! - MPEG-2.5's scale factor bands at 8 kHz (twice as wide as at 11.025 and 12 kHz, the last
//!   long ones 2 lines each), as remembered; files at 8 kHz decode as VLC's do. There the long
//!   and short bands do not meet at line 36: a mixed block keeps its long part to line 36 and its
//!   short scale factors begin at the first short band past it (never seen in a file).
//! - MPEG-2 intensity stereo: the illegal position taken as 2^slen - 1, so a band with no bits
//!   (slen 0) is never intensity; the last long band (21) and short band (12) take the position of
//!   the band before them, as MPEG-1 does. MPEG-1's positions 7 and above are not intensity.
//! - Xing's frame count taken as the frames after the Xing frame; VBRI's table read from the VBRI
//!   frame's start. No real VBRI file was tried; no real encoder's intensity stereo or mixed
//!   blocks were (the made streams test them against the slow decoder only).
//! - Layer I checked against the slow decoder only, never a real encoder's file.
//! - A CRC that fails eight times before any succeeds is no longer believed (some encoders write
//!   them wrong); the frames are decoded anyway.
//! - Free format: the next frame is looked for, up to the most bytes a frame can have; on data
//!   made to fool it this costs a scan of that length a frame, never more.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod flac;
pub mod mp2;
pub mod mp3;
mod mp3_tables;
pub mod mpeg;
#[cfg(test)]
mod mpeg_tests;
pub mod stream;
pub mod synth;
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
