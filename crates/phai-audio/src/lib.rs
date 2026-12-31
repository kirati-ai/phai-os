//! phai-audio: sound decoded from the specifications, for phai-video's ภ1 and phai-music
//! (blueprint 2.8). FLAC first (RFC 9639): lossless, so checked sample for sample against
//! libsndfile (tests/data/README.md); Vorbis (Ogg, the Vorbis I specification) within float
//! rounding of libvorbis; WAV (RIFF, PCM and float); MPEG audio (below). `stream` reads any of
//! them a block at a time for a player (phai-music), with seeking; AAC-LC (in ADTS and in MP4),
//! and Opus (below).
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
//!
//! ## AAC-LC
//!
//! Written from ISO/IEC 14496-3 and 13818-7 alone (no other decoder's code read or copied).
//! `aac` is the decoder: the AudioSpecificConfig (with a program config element, a rate written
//! out after index 15, HE-AAC's signalling both ways), the raw data block's elements (SCE, CPE with
//! a common window and M/S, LFE, CCE read past, DSE, PCE, FIL with its extensions stepped over,
//! END), ICS info, sections, scale factors with intensity positions and noise energies, the eleven
//! spectral books with escapes, pulses, TNS for long and short windows, inverse quantization, M/S,
//! intensity, perceptual noise substitution, and the filterbank (the IMDCT of 2048 and 256 by a
//! complex FFT, sine and KBD windows, the left half by the shape before, long, start, eight short
//! and stop, overlap-add). `Decoder::from_config` and `Decoder::decode` take MP4's access units
//! (for phai-video later); `adts` reads `.aac` files: ID3v2 at the start and in the middle, junk
//! between frames and tags at the end stepped over, a frame believed when another follows it,
//! one whose length lies taken to end where the next is found, CRCs checked once one has matched,
//! the length by stepping through every header once, a jump by the same bounded index MP3 uses,
//! the frame before decoded and dropped so the overlap is as it was. `adts::head` is for a music
//! library. HE-AAC and HE-AAC v2 give their AAC-LC core at the core's rate (half the full rate),
//! without SBR's upper band or PS's stereo: `adts::Reader::he_aac` and `Decoder::sbr` say so.
//!
//! Channels come out as WAVE orders them: 1 is the centre, 2 left and right, 3 adds the centre;
//! more is 5.1 (`FL FR FC LFE BL BR`, an absent LFE silent), or 7.1 (`... SL SR`) when sides are
//! there. A back centre is shared by `BL` and `BR` at -3 dB; 2.1 comes out as 5.1. Configuration 7
//! takes its second pair as the sides and its third as the back (as encoders write 7.1). A stream
//! whose channels change keeps its first channels and mixes the rest to them; a frame without
//! channels plays the tail of the one before.
//!
//! How it is known to be right:
//! - `aac_tests` writes streams bit by bit (sections, scale factors, every book with escapes up
//!   to 8191, pulses, TNS with orders past 12, short windows grouped every way, M/S masks 1 and 2,
//!   intensity both ways, noise in one and both channels, CCE, DSE, PCE, FIL, CRCs over one and
//!   three blocks) and decodes them again with a slow decoder written from the formulas in f64:
//!   the IMDCT summed as written, the windows from their definitions (I0 by its series), TNS by
//!   the step-up and the all-pole filter. Every case agrees to within 3e-7 of the loudest sample,
//!   at 96, 48, 44.1, 24, 22.05, 16 and 8 kHz, mono, stereo, 5.1 (by configuration and by a PCE)
//!   and configuration 7's eight channels. (TNS's coefficients are kept in f64: in f32, a filter
//!   with poles near the unit circle moved the sound by 1e-2 of its peak.)
//! - The twelve Huffman codes are complete prefix codes (Kraft's sum exactly one) and every
//!   symbol comes back with its length; the band tables add up to 1024 and 128 and have the
//!   standard's band counts; the windows meet their mirrors (Princen-Bradley).
//! - By hand once (2026-12-11, nothing of it kept in the tests): files encoded on this machine
//!   by VLC's AAC encoder (8, 11.025, 12, 16, 22.05, 24, 32, 44.1 and 48 kHz, mono and stereo, 16
//!   to 128 kbit/s, short windows, KBD, TNS, M/S, intensity, noise; 5.1 with its LFE) gave the
//!   samples VLC's decoder gives to within its 16 bits' rounding (0.5 of a step, 83 to 86 dB),
//!   frames with noise left out (each decoder makes its own noise; its power per band matched
//!   VLC's to 0.05 dB). VLC drops the first frame; ours keeps it. `aac_tests::against_a_reference_when_given`
//!   repeats that for any `.aac` and a 16-bit WAV of it (PHAI_AAC, PHAI_AAC_REF; PHAI_AAC_ORDER
//!   for another channel order: VLC writes 5.1 as `FL FR BL BR FC LFE`).
//! - Every cut of a stream and of an access unit, every bit of an access unit changed, random
//!   bytes as streams, access units and configs, lengths that lie both ways, a block longer than
//!   its frame, PCEs with 15 pairs in each place, channels that change, frames of fill alone, a
//!   ten-hour stream (its index stays at most 1024 places): no panic, no hang, the time kept.
//!   Seeking to any sample (the start, the middle, the end, past it) gives exactly the samples
//!   decoding from the start gives.
//! - Speed: 510 times as fast as it plays (44.1 kHz stereo at 163 kbit/s with every band coded,
//!   harder than music; VLC's 128 kbit/s file: 620 times), a release build, this machine
//!   (`aac_tests::aac_speed`).
//!
//! Not sure of, from the standard as remembered (each fits every file tried, but these were not
//! all in them):
//! - The scale factor band tables at 96, 88.2 and 64 kHz, and TNS's top band at those rates (VLC
//!   encodes no higher than 48 kHz); TNS's top bands at the other rates are as remembered and fit
//!   the files with TNS (48, 24, 16, 11.025 kHz). 7350 Hz takes 8000's tables.
//! - The parts a CRC covers (the header; of each channel element its first 192 bits, of a pair's
//!   second channel 128; DSE, PCE and FIL whole; with several blocks, the header with the
//!   blocks' places, then each block) were never met in a real file; the made ones are written
//!   by the same reading. So a CRC is believed only after one has matched.
//! - Noise (PNS) is Phai's own: the standard leaves the generator open; it is made from the
//!   frame's bytes, so the same bytes give the same noise and a jump gives what playing gives.
//!   A right channel's noise in a band where M/S is on and the left is noise too is the left's,
//!   at the right's energy. M/S is not applied to a band where either channel is noise or
//!   intensity. The intensity sign is inverted by M/S only when the mask is sent band by band
//!   (mask 1).
//! - A window shape before the first frame (and after a jump without one) is the frame's own.
//! - TNS orders past AAC-LC's 12 (7 in short windows) are cut to it, not refused; a section of
//!   length 0 is allowed; pulses in a band of book 0 are lost.
//! - CCE (coupling) is read past, not applied. Main and LTP profiles are read as LC, and a frame
//!   using prediction is damaged; 960-sample frames are refused.
//! - A PCE's places: front pairs after the first are the sides; single side channels left, right
//!   in turn; single back channels the same, an odd last one the back centre. An element the PCE
//!   does not name is dropped (when none is named, all go by their order).
//! - A rate written out (index 15) takes the tables of the nearest standard rate by the limits
//!   92017, 75132, 55426, 46009, 37566, 27713, 23004, 18783, 13856, 11502, 9391.
//!
//! ## AAC in MP4 (`.m4a`)
//!
//! `mp4` reads the ISO base media file format (ISO/IEC 14496-12) and MP4 (14496-14) from their
//! specifications: boxes (sizes 0 and 1), the movie and tracks, edit lists, sound sample entries
//! (ISO's, QuickTime's versions 1 and 2 and its `wave`), the esds (14496-1), where each sample is
//! (stsc, stsz/stz2, stco/co64, and fragments: mvex/trex, moof/traf/tfhd/trun), iTunes' ilst and
//! QuickTime's `©xxx` text, sidx's length. It is Phai's one MP4 reader: phai-video reads its tracks
//! with it. `m4a` plays the AAC track with `aac`: a time is the access unit `t / 1024` (stts is not
//! trusted: VLC writes deltas of 1023 to 1043), the unit before a jump decoded and dropped so the
//! overlap is as it was; gapless by one edit (media time and duration) or iTunSMPB; a unit not in
//! the file or that does not decode is silence; a cut file ends after its last whole unit. ALAC,
//! AC-3, Opus, FLAC, MP3 and PCM in MP4 and encrypted tracks are `Error::Unsupported`, by name.
//!
//! How it is known to be right (`m4a_tests`):
//! - VLC's files, encoded on this machine by VLC 3.0.23 from made sounds (tests/data/vlc-*.m4a),
//!   against VLC's own decode of them to 16-bit WAV: aligned (VLC drops the first unit), the
//!   correlation 0.99989-0.99996 over every sample, the level 1.0000003 or nearer, and leaving out
//!   the units with noise substitution (each decoder makes its own noise, 2-6 units a file) 83.9 to
//!   84.5 dB with the largest difference 0.50 of a 16-bit step: VLC's rounding. 44.1 and 48 kHz,
//!   mono and stereo, 64 to 128 kbit/s. One (vlc-mo44) is kept with VLC's decode and checked in every
//!   run; the others by `m4a_tests::against_a_reference_when_given` (PHAI_M4A, PHAI_M4A_REF).
//! - The same units written again here in every layout (moov after the mdat, co64, stz2 at 4, 8 and
//!   16 bits, chunks of every size, a fixed size, 64-bit and to-the-end mdat sizes, QuickTime's v1
//!   entry in `wave`, no esds, other tracks first, ADTS headers left on, four kinds of fragments)
//!   decode to exactly the same samples; edit lists and iTunSMPB trim exactly; a jump to any frame
//!   gives exactly what decoding from the start gives there.
//! - Lies and damage: four billion samples claimed by stsz, stsc, stts, elst and trun (nothing
//!   allocated by them; no more samples than the file's bytes), children longer than their parents,
//!   sizes smaller than a header, every cut, every byte of a file changed three ways, random bytes:
//!   no panic, no hang. phai-fuzz's `m4a` target: 800 000 inputs, nothing found (2026-12-11).
//!
//! Not done: HE-AAC's SBR and PS (the core is played, as for ADTS); an empty edit (a delay) is not
//! played as silence, and edit lists of more than one edit are not followed (the whole track
//! plays); several sample descriptions in one track take the first's config; ALAC and the rest
//! above; chapters (`.m4b`) are not read.
//!
//! ## Opus
//!
//! Written from RFC 6716 (with RFC 8251's corrections) and RFC 7845 as remembered: no other
//! decoder's code read, copied or translated, and nothing downloaded. `opus_range` is the range
//! decoder (4.1) with raw bits from the end; `opus` the packet: the TOC, framing codes 0-3 with
//! padding and the self-delimited form (multistream), the three modes and the switches between
//! them with CELT redundancy frames and the cross-fades; `silk` the speech layer (4.2: NB, MB, WB,
//! mono and stereo with its prediction, LBRR frames read past, the resampler to 48 kHz in the
//! reference's shape, which 4.2.9 leaves open); `celt` and `celt_pvq` the music layer (4.3:
//! energy, allocation, PVQ with band folding and spreading, TF, anti-collapse, the IMDCT by an
//! FFT, the post-filter, de-emphasis); hybrid is SILK below 8 kHz and CELT from band 17.
//! `ogg_opus` reads `.opus` files: OpusHead (pre-skip, output gain, families 0 and 1 to eight
//! channels with their coupled streams, 255 in stream order), OpusTags left to phai-music, the
//! granules at 48 kHz with the start trimmed by the pre-skip and the first page's granule (a
//! negative start, as VLC's muxer writes, is allowed) and the end by the last granule, a jump by
//! bisection over the pages with 80 ms decoded and dropped before the place. Out at 48 kHz, in
//! WAVE's channel order (5.1 as `FL FR FC LFE BL BR`, Vorbis's order mapped as `stream` does).
//! A lost packet: CELT fades out (its spectrum emptied, the post-filter halved); SILK gives
//! silence. Phai's own simple choice, not the reference's concealment.
//!
//! How it is known to be right:
//! - By hand (2026-12-11, nothing of it kept in the repository): files encoded on this machine by
//!   VLC's Opus encoder and decoded by VLC, against ours (`opus_tests::against_vlc` with
//!   PHAI_OPUS_VLC, a folder of NAME.opus and NAME.ref.wav; skipped without it). VLC's decode
//!   starts later in the file than ours (3528 samples here); after its first half second:
//!   CELT mono 96 kbit/s 84.3 dB, stereo 128 kbit/s 84.3 dB in each channel, 5.1 84.3 dB in five
//!   channels and 53.9 dB in the LFE, SILK NB 6 kbit/s 81.0 dB: VLC's own 16-bit rounding, so
//!   bit for bit but for it (the LFE excepted). Mode switches (hybrid to CELT) are in those files.
//! - `every_config_written_again_decodes_the_same`: for all 32 TOC configurations in mono and
//!   stereo, every symbol the decoder reads is written again by a range encoder in the tests and
//!   decoded again to the same symbols and sound (SILK, hybrid and CELT frames ending where
//!   their bits end); `range_coder_round_trip`: 2000 random runs of every kind of symbol, the
//!   values, `tell` and the final range as written.
//! - Slow references from the definitions: the IMDCT summed as written at every size; PVQ's
//!   codebook sizes by counting and every index of small codebooks decoded to each vector once;
//!   NLSF to LPC by finding the LPC's line spectral frequencies on the unit circle again; CELT's
//!   caps computed from the band widths and the allocation as the RFC says, equal to the table.
//! - Every table checked for what it must be (ICDFs falling to 0, sizes, band edges, the SILK
//!   codebooks ordered and the NLSF minimum spacings within 32768).
//! - Every packet framing of 3.2 and its errors (odd lengths for code 1, lengths past the end,
//!   padding, no frames, more than 120 ms, frames over 1275 bytes, the self-delimited form);
//!   random packets of every TOC and code, and every truncation of them, through mono and stereo
//!   decoders one after another: no panic. Ogg: a page with a wrong CRC (the rest plays), every
//!   byte changed in turn and every truncation (no panic, the reading ends), packets of 255 and
//!   510 bytes and a page of 255 lacing values, a pre-skip longer than the stream, eight channels each
//!   decoded as the stream it maps, a 25-hour position (granules past 2^32) read through with
//!   nothing held growing, a jump to the start, the middle, the end and past it giving what a
//!   reading from the start gives once the pre-roll settles (within 1e-3 of the peak; on VLC's
//!   files 63 dB and better).
//! - Speed, a release build, this machine: CELT mono 96 kbit/s 183-211 times as fast as it plays,
//!   stereo 128 kbit/s 90-95 times, 5.1 33 times, SILK NB 1200 times, SILK WB 720 times.
//!
//! Not sure of, or known wrong:
//! - **SILK WB (16 kHz) is wrong**, and so the lower band of hybrid: VLC's SILK-only WB file
//!   comes out at -6 dB (the right levels from 3 to 8 kHz, too loud below 1 kHz). It reads in
//!   step (every frame ends where its bits end), so the fault is in the values of the WB NLSF
//!   codebook as remembered (stage 1, `NLSF_CB1_WB`, rows 25 and 9 set from the data, and the
//!   WB stage-2 selection and predictor tables): needs RFC 6716's tables to fix (4.2.7.5).
//!   Most music files (CELT, 48 kbit/s and up) do not use it; speech at low rates does.
//! - SILK MB (12 kHz) was not in any file tried; it shares NB's tables (right at NB).
//! - In SILK NB, the stage-2 selection rows were fixed from the files: rows the files did not use
//!   are as remembered.
//! - Hybrid's CELT part matched VLC (46-49 dB above 8.5 kHz, the rest being SILK WB's error); a
//!   SILK-to-CELT redundancy frame and its cross-fade fit the files but were never singled out.
//! - CELT's LFE channel: 53.9 dB, not VLC's rounding; something in the LFE's special case differs.
//! - Concealment is simple (above), not 4.4's; family 255 is given in stream order, ambisonics
//!   (families 2 and 3) and more than 8 channels are refused; chained streams play the first.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod aac;
pub mod ac3;
#[cfg(test)]
mod aac_tests;
mod aac_tables;
pub mod adts;
pub mod flac;
pub mod m4a;
#[cfg(test)]
mod m4a_tests;
pub mod mp2;
pub mod mp3;
mod mp3_tables;
pub mod mp4;
pub mod mpeg;
#[cfg(test)]
mod mpeg_tests;
pub mod celt;
pub mod codec;
mod celt_pvq;
mod celt_tables;
pub mod ogg_opus;
pub mod opus;
mod opus_range;
#[cfg(test)]
mod opus_tests;
pub mod silk;
mod silk_tables;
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
    /// A file of a kind read here holding what is not read yet (ALAC in an MP4, ...): not damaged.
    Unsupported(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Short => write!(f, "the file ends too soon"),
            Error::Bad(w) | Error::Unsupported(w) => write!(f, "{w}"),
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
