//! phai-video: Phai's own video player, written from the specifications stage by stage
//! (blueprint 2.8, ภ0-ภ8). This is ภ0, the reader of the files: Matroska and WebM (RFC 8794,
//! RFC 9559) and MP4 (ISO/IEC 14496-12, the ISO base media file format, and 14496-14): the tracks,
//! the duration, and every frame's track, time and place, for the decoders of ภ1 onward.
//! MP4's boxes and sample tables are read by phai-audio's `mp4` (one MP4 reader for Phai; phai-audio
//! plays an MP4's AAC itself).
//!
//! Damaged files give an error or what could be read; they never make a program fall over.
//!
//! # ภ4: VP9 (`vp9`)
//!
//! What it has: `vp9::Decoder::new()` and `decode(packet) -> Result<Vec<Frame>, Error>`, frames
//! out in display order, never a panic, and after a broken packet it waits for the next key frame.
//! Profile 0 (8-bit 4:2:0) throughout; the structure for profiles 1-3 is there (10 and 12 bits,
//! 4:4:4, 4:2:2, 4:4:0: the header, the sample range, the high-bit-depth CAT6 lengths, quantizer
//! rows, clipping, chroma sizes and split chroma vectors), tried only on Windows' 10-bit files.
//! The parts: uncompressed and compressed headers (forward updates, segmentation, loop filter
//! levels and deltas, quantizers, tiles), the boolean decoder, backward adaptation, intra and
//! inter mode info with find_mv_refs and the vectors, tokens with the band and context model,
//! scans and dequantization, DCT/ADST 4-32 and the WHT, the ten intra predictors with their edge
//! rules, 8-tap regular/smooth/sharp and bilinear prediction with scaled references and compound
//! prediction, the 4/8/16 loop filters and their masks, the eight reference slots,
//! show_existing_frame, sizes from references, intra-only frames, size changes and superframes.
//! Limits: 16384 a side, 36 million samples, refused before anything is allocated.
//!
//! How it is checked (`cargo test -p phai-video`): no VP9 test vectors are on this machine and
//! none were downloaded, so each part is tested against a plain second version (the boolean
//! decoder against a boolean encoder in the tests; the transforms against the cosine and sine
//! sums; the WHT by undoing it; the intra predictors against blocks worked by hand; the 8-tap
//! filters against a direct convolution, scaled and compound too; the loop filter against edges
//! worked by hand), and whole frames against a tiny VP9 writer in the tests: a key frame with
//! chosen modes and coefficients and an inter frame with chosen vectors come back exactly, each
//! context worked out by hand. Then cut packets at every length, random and changed bytes, a
//! 65536 x 65536 header, missing references, a size change, 1x1 and 7x3, 16 tile columns and 4
//! tile rows, 30 000 packets with nothing growing, lying superframe indexes. Speed (release, this
//! machine, synthetic 1080p frames of 64x64 blocks): key frames 5.5 ms, inter frames whose every
//! block is predicted at sub-sample positions 35 ms (28 a second).
//!
//! What it lacks: **it does not yet decode real streams right.** Windows' own VP9 files
//! (SDRSample.mkv 1080p 8-bit, EdrCalibration.mkv 4K 10-bit), compared with VLC's decode, match for
//! the first blocks of each tile and then lose step with the stream (SDR's tiles at their 9th to
//! 154th transform block, EDR's first tile at its 268th), so most packets end in an error. The
//! tables were written from memory of the spec, and the comparison has shown two wrong:
//!
//! - pareto_table (probs_tables.rs) was made from its model, and node 2 had to be the model's TWO
//!   against THREE to match the streams (and the recalled last row); fixed, but other entries may
//!   still be off by one. Entries whose model value is within 0.01 of a half (row, node): (10,1)
//!   (30,4) (35,1) (35,4) (35,6) (46,2) (47,4) (50,1) (52,7) (55,4) (62,0) (62,2) (67,2) (72,3) (78,1)
//!   (80,6) (83,0) (109,3) (110,1) (121,2) (121,6).
//! - default_scan_16x16 (scan.rs) is wrong after its 17th place: in EDR's step block at (96,416)
//!   the first four coefficients decode exactly as the picture needs (114, -39, -28, -13), but the
//!   fifth (+8 at position 5) comes at place 26 of the stream, where this table has it at 24.
//!   The 32x32 scan and the col/row 8x8 and 16x16 scans were written the same way.
//! - Not yet explained: SDR's tile 1 goes wrong in the sub-8x8 block at mi (1,56) (4x4 blocks,
//!   modes V, D117, DC, D135) though no single probability change puts it right.
//!
//! To check against the spec text, besides those: the default coefficient probabilities, the
//! key-frame mode tables, the other scans, the 8-tap filter taps, dc/ac_qlookup at 10 and 12 bits,
//! the high-bit-depth CAT6 probabilities, the loop filter's 16-wide pairs taking the first
//! block's level, the sign bias cleared on error-resilient frames, intra-only frames with reset
//! 0/1 using saved context 0, show_existing_frame leaving last_show as it was, partition counts,
//! the hp count when the bit is not read, the counts of mv bits, the transform-size context from
//! skip only, sub-8x8 vector lists not lowered, 4:2:2 split chroma vectors, clamping in scaled
//! prediction, the segment map cleared on a size change.
//!
//! A reference decode to compare with: `vp9::tests::real::compare_with_a_reference_decode`.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod mkv;
pub mod mp4;
pub mod vp9;

/// What a track carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    Video,
    Audio,
    Subtitle,
    #[default]
    Other,
}

/// One track of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Track {
    /// Its number in the file (Matroska's TrackNumber, MP4's track_ID).
    pub id: u32,
    pub kind: Kind,
    /// The codec as the file names it: Matroska's CodecID (V_VP9, A_OPUS...), MP4's sample entry
    /// (avc1, hvc1, mp4a, Opus...).
    pub codec: String,
    /// What the decoder needs first (Matroska's CodecPrivate, MP4's avcC/esds...).
    pub private: Vec<u8>,
    pub language: String,
    pub width: u32,
    pub height: u32,
    pub rate: u32,
    pub channels: u32,
}

/// One coded frame: its track, when it is shown (nanoseconds), whether a decoder may start at it,
/// and where its bytes are in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    pub track: u32,
    pub pts_ns: u64,
    pub keyframe: bool,
    pub offset: usize,
    pub size: usize,
}

/// A file read: its kind, length, tracks and frames.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Container {
    pub format: String,
    pub duration_ns: u64,
    pub tracks: Vec<Track>,
    pub packets: Vec<Packet>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Bad(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Error::Bad(w) = self;
        write!(f, "{w}")
    }
}

impl std::error::Error for Error {}

/// Reads a video file of any kind read here, by what its bytes say it is.
pub fn open(bytes: &[u8]) -> Result<Container, Error> {
    if mkv::is_matroska(bytes) {
        mkv::read(bytes)
    } else if mp4::is_mp4(bytes) {
        mp4::read(bytes)
    } else {
        Err(Error::Bad("not Matroska, WebM or MP4"))
    }
}

impl Container {
    /// The track called `id`.
    pub fn track(&self, id: u32) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }
    /// A track's frames in the order of the file.
    pub fn frames(&self, id: u32) -> impl Iterator<Item = &Packet> {
        self.packets.iter().filter(move |p| p.track == id)
    }
}

#[cfg(test)]
mod tests;
