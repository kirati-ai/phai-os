//! phai-video: Phai's own video player, written from the specifications stage by stage
//! (blueprint 2.8, ภ0-ภ8). This is ภ0, the reader of the files: Matroska and WebM (RFC 8794,
//! RFC 9559) and MP4 (ISO/IEC 14496-12, the ISO base media file format, and 14496-14): the tracks,
//! the duration, and every frame's track, time and place, for the decoders of ภ1 onward.
//!
//! Damaged files give an error or what could be read; they never make a program fall over.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod mkv;
pub mod mp4;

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
