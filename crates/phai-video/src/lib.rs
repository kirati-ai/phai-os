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
//! Profiles 0 and 1 are checked frame for frame against the official vectors (8-bit 4:2:0 and
//! 4:4:4); profiles 2 and 3 (10 and 12 bits, 4:2:2, 4:4:0) are written from the spec and checked
//! on Windows' own 10-bit files against VLC, as no official vectors for them are on this machine.
//! The parts: uncompressed and compressed headers (forward updates, segmentation, loop filter
//! levels and deltas, quantizers, tiles), the boolean decoder, backward adaptation, intra and
//! inter mode info with find_mv_refs and the vectors, tokens with the band and context model,
//! scans and dequantization, DCT/ADST 4-32 and the WHT, the ten intra predictors with their edge
//! rules, 8-tap regular/smooth/sharp and bilinear prediction with scaled references and compound
//! prediction, the 4/8/16 loop filters and their masks, the eight reference slots,
//! show_existing_frame, sizes from references, intra-only frames, size changes and superframes.
//! Limits: 36 million samples (any side up to 65536), refused before anything is allocated.
//!
//! How it is checked (`cargo test -p phai-video`):
//!
//! - **The official test vectors, every frame's MD5** (`vp9::tests::vectors`): eight small ones
//!   are kept in `tests/vp9/` (63 KB with their `.md5` files: sizes 8x8, 10x16 and 66x66, the
//!   quantizer at 63, sharpness, frame-parallel, resizing in IVF, 4:4:4); all 28 in
//!   `D:\Project.Rust\specs-dl\vp9\vectors` (or `PHAI_VP9_VECTORS`) when they are there. All
//!   are frame-exact: quantizers, sharpness, odd sizes, delta-q, resizing and scaled references,
//!   bilinear, frame-parallel, tiles 4x1, 4x4 and 1x2, AQ segments, loop filter deltas,
//!   show_existing_frame, droppable frames, 20400x120, segment keys, intra-only frames, skip,
//!   superframes, 4:4:4. The MD5 is phai-crypto's (a dev-dependency only).
//! - Windows' own files, every frame decoded with no error (`vp9::tests::real`, ignored: run with
//!   `--ignored`): SDRSample.mkv (1080p, 8-bit), HDRSample.mkv (1080p, 10-bit) and
//!   EdrCalibration.mkv (4K, 10-bit); the frames VLC gives of them (`--no-video-title-show
//!   --no-osd --no-spu`, 10-bit as I0AL) are found exactly among ours.
//! - Each part against a plain second version (the boolean decoder against an encoder; the
//!   transforms against cosine and sine sums; the WHT by undoing it; intra predictors against
//!   blocks worked by hand; the 8-tap filters against a direct convolution, scaled and compound;
//!   the loop filter against edges worked by hand), whole frames against a tiny VP9 writer, cut
//!   packets at every length, random and changed bytes, headers up to 65536 x 65536 refused at
//!   once, missing references, 30 000 packets with nothing growing, lying superframe indexes.
//!
//! What was wrong until the vectors came (2026-12-12), each checked against the spec v0.7's text:
//! coefband_8x8plus had band 5 from position 15 where the spec has it from 21; default_scan_16x16
//! went wrong from its 39th place; pareto_table's last row had two entries swapped; MAX_SIDE
//! (16384) refused the 20400-wide vector. The rest of the tables match the spec entry for entry.
//!
//! Threads (2026-12-12): a frame's tile columns are decoded at once, each group of columns on
//! its own thread writing its own columns of the frame's rows (spec 6.4: no tile reads another
//! column's), the counts summed after; the loop filter runs superblock rows at once, each a
//! wavefront two superblocks behind the row above (the spec's order kept for every sample it
//! touches); a large frame is copied out on threads. As many threads as the machine has, up to
//! 12 (`Decoder::set_threads`); the frames are the same samples on one thread or many
//! (`tile_columns_on_threads_give_the_same_frames`, and on Windows' files
//! `same_frames_on_one_thread_and_on_many`). A tile that fails or panics on any thread is the
//! frame's error.
//!
//! Speed (release, this machine, 22 threads of 16 cores; `every_frame_of_windows_own_vp9_files`,
//! which also reads the file and checks every sample): SDRSample.mkv 1080p 8-bit about 41 frames
//! a second (16 before the threads), HDRSample.mkv 1080p 10-bit about 45 (17), EdrCalibration.mkv
//! 4K 10-bit about 24 (15). Decoding alone (`same_frames_on_one_thread_and_on_many`): 1080p about
//! 55 a second, 4K about 45; on one thread about 20 and 23.
//!
//! A reference decode to compare with: `vp9::tests::real::compare_with_a_reference_decode`.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6), with one exception the
// owner allowed on 2026-12-12: `simd`, where the only unsafe is calling a function written with
// the CPU's own instructions after asking the CPU whether it has them
#![deny(unsafe_code)]

pub mod av1;
pub mod demux;
pub mod h264;
pub mod ivf;
pub mod mkv;
pub mod mp4;
pub mod picture;
pub mod samples;
pub(crate) mod simd;
pub mod subtitle;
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
    } else if ivf::is_ivf(bytes) {
        ivf::read(bytes)
    } else {
        Err(Error::Bad("not Matroska, WebM, MP4 or IVF"))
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
