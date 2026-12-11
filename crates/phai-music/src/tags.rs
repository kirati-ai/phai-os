//! What a song file says of itself, read from each format's specification without decoding its
//! sound: FLAC's metadata blocks (RFC 9639 8: STREAMINFO for the length, VORBIS_COMMENT, PICTURE),
//! Ogg's comment header (Vorbis I 5, the same comments in Opus's OpusTags, RFC 7845 5.2) with its
//! METADATA_BLOCK_PICTURE, WAV's LIST INFO chunk (RIFF 1.0), MP3's ID3v2 (2.2, 2.3, 2.4) and its
//! first frame for the length (read by phai-audio), the same for `.aac` (ADTS) files; MP4's
//! (`.m4a`, `.m4b`) iTunes-style tags (moov/udta/meta/ilst) and QuickTime's `©xxx` text, with its
//! length from the sound track (its edit list, mdhd, or a fragmented file's mehd or sidx), read
//! by phai-audio's `mp4` wherever the movie is in the file (its top-level boxes stepped over by
//! their headers alone).
//!
//! Only the head of a file is read (and Ogg's last page, for the length): a library of fifty
//! thousand songs is read in minutes, not hours. Nothing here panics on a damaged file; what
//! cannot be read is left empty, and the name comes from the file's name.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// What kind of file a song is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    Flac,
    Vorbis,
    Wav,
    Mp3,
    Opus,
    /// AAC in ADTS frames (`.aac`).
    Aac,
    /// MP4 audio (`.m4a`, `.m4b`): AAC in it plays (ALAC and the rest do not yet: the player says so).
    M4a,
    #[default]
    Other,
}

impl Format {
    /// Whether phai-audio decodes it.
    pub fn playable(self) -> bool {
        matches!(self, Format::Flac | Format::Vorbis | Format::Opus | Format::Wav | Format::Mp3 | Format::Aac | Format::M4a)
    }

    /// Its name as people know it.
    pub fn name(self) -> &'static str {
        match self {
            Format::Flac => "FLAC",
            Format::Vorbis => "Ogg Vorbis",
            Format::Wav => "WAV",
            Format::Mp3 => "MP3",
            Format::Opus => "Opus",
            Format::Aac => "AAC",
            Format::M4a => "M4A",
            Format::Other => "?",
        }
    }

    /// By the file's name (a guess the bytes correct).
    pub fn of_name(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "flac" => Format::Flac,
            "ogg" | "oga" => Format::Vorbis,
            "wav" | "wave" => Format::Wav,
            "mp3" => Format::Mp3,
            "opus" => Format::Opus,
            "aac" | "adts" => Format::Aac,
            "m4a" | "m4b" | "m4r" | "mp4" => Format::M4a,
            _ => return None,
        })
    }
}

/// A song's tags and what its sound is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: String,
    pub track: u32,
    pub disc: u32,
    pub seconds: f64,
    pub rate: u32,
    pub channels: u32,
    pub bits: u32,
    pub format: Format,
    /// ReplayGain (in dB) and peaks, when the file has them.
    pub gain_track: Option<f32>,
    pub gain_album: Option<f32>,
    pub peak_track: Option<f32>,
    pub peak_album: Option<f32>,
    /// It holds a picture (the album's cover).
    pub art: bool,
}

/// The most of a file's head read for its tags (a cover inside can be large).
const MOST: u64 = 16 << 20;

/// The tags of the song at `path`; what is missing is filled from its name. An error (in Thai,
/// for people) when it cannot be opened at all.
pub fn read(path: &Path) -> Result<Tags, String> {
    let mut f = File::open(path).map_err(|e| open_words(&e))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut head = vec![0u8; len.min(256 << 10) as usize];
    let n = read_full(&mut f, &mut head);
    head.truncate(n);
    let mut t = Tags { format: Format::of_name(path).unwrap_or_default(), ..Tags::default() };
    if head.starts_with(b"fLaC") {
        t.format = Format::Flac;
        flac_blocks(&mut f, &mut t, None);
    } else if head.starts_with(b"OggS") {
        ogg(&mut f, &head, len, &mut t);
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
        t.format = Format::Wav;
        wav(&mut f, len, &mut t);
    } else if phai_audio::mp4::is_iso(&head) {
        // MP4 (before MPEG: its mdat may begin the file, full of AAC)
        m4a(&mut f, len, &mut t, None);
    } else if head.starts_with(b"ID3") || phai_audio::mpeg::header(&head, 0).is_some() || phai_audio::adts::is_adts_at_start(&head) {
        // MP3, or AAC's ADTS frames (both may have ID3v2 first): the frames after the tag say
        t.format = if Format::of_name(path) == Some(Format::Aac) { Format::Aac } else { Format::Mp3 };
        mp3(&mut f, &head, len, &mut t);
    } else if Format::of_name(path) == Some(Format::Aac) && phai_audio::adts::is_adts(&head) {
        // an .aac whose frames begin after some junk
        mp3(&mut f, &head, len, &mut t);
    } else if !head.is_empty() && Format::of_name(path).is_some_and(|k| k.playable()) {
        // a .flac or .ogg whose bytes are something else (a page saved by a browser, a damaged copy)
        t.format = Format::Other;
    }
    from_name(path, &mut t);
    Ok(t)
}

/// Words for why a file could not be opened.
pub fn open_words(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "ไม่พบไฟล์ (ถูกลบ ย้าย หรือถอดไดรฟ์ออกแล้ว)".into(),
        std::io::ErrorKind::PermissionDenied => "ไม่มีสิทธิ์เปิดไฟล์นี้".into(),
        _ => format!("เปิดไฟล์ไม่ได้: {e}"),
    }
}

fn read_full(f: &mut File, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

/// `n` bytes at `at` of the file (fewer at its end).
fn bytes_at(f: &mut File, at: u64, n: u64) -> Vec<u8> {
    if f.seek(SeekFrom::Start(at)).is_err() {
        return Vec::new();
    }
    let mut v = vec![0u8; n.min(MOST) as usize];
    let k = read_full(f, &mut v);
    v.truncate(k);
    v
}

/// The title, track and album from the file's name and folder when the tags have none:
/// `03 - ชื่อเพลง.flac` is track 3; `ศิลปิน - ชื่อเพลง.flac` gives the artist too.
pub fn from_name(path: &Path, t: &mut Tags) {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut rest = stem.trim();
    // a leading track number: "03 ", "03. ", "03 - ", "3-"
    let digits: usize = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits <= 3 && rest.len() > digits {
        let after = rest[digits..].trim_start_matches([' ', '.', '-', '_']).trim_start();
        if after.len() < rest.len() - digits && !after.is_empty() {
            if t.track == 0 {
                t.track = rest[..digits].parse().unwrap_or(0);
            }
            rest = after;
        }
    }
    if t.title.trim().is_empty() {
        match rest.split_once(" - ") {
            Some((a, b)) if t.artist.trim().is_empty() && !a.trim().is_empty() && !b.trim().is_empty() => {
                t.artist = a.trim().to_string();
                t.title = b.trim().to_string();
            }
            _ => t.title = if rest.is_empty() { stem.clone() } else { rest.to_string() },
        }
    }
}

/// A comment's KEY=value given to the tags (Vorbis I 5.2.2's field names, case not minded).
fn comment(t: &mut Tags, key: &str, value: &str, art: &mut Option<Vec<u8>>) {
    let v = value.trim();
    let num = |s: &str| s.split('/').next().unwrap_or("").trim().parse::<u32>().unwrap_or(0);
    let db = |s: &str| s.trim().trim_end_matches("dB").trim_end_matches("db").trim().parse::<f32>().ok();
    match key.to_ascii_uppercase().as_str() {
        "TITLE" if t.title.is_empty() => t.title = v.into(),
        "ARTIST" if t.artist.is_empty() => t.artist = v.into(),
        "ALBUM" if t.album.is_empty() => t.album = v.into(),
        "ALBUMARTIST" | "ALBUM ARTIST" | "ALBUM_ARTIST" if t.album_artist.is_empty() => t.album_artist = v.into(),
        "GENRE" if t.genre.is_empty() => t.genre = v.into(),
        "DATE" | "YEAR" if t.year.is_empty() => t.year = v.chars().take(4).collect(),
        "TRACKNUMBER" => t.track = num(v),
        "DISCNUMBER" => t.disc = num(v),
        "REPLAYGAIN_TRACK_GAIN" => t.gain_track = db(v),
        "REPLAYGAIN_ALBUM_GAIN" => t.gain_album = db(v),
        "REPLAYGAIN_TRACK_PEAK" => t.peak_track = v.parse().ok(),
        "REPLAYGAIN_ALBUM_PEAK" => t.peak_album = v.parse().ok(),
        "METADATA_BLOCK_PICTURE" => {
            t.art = true;
            if art.is_none() {
                *art = base64(v).and_then(|b| flac_picture(&b)).map(|(_, d)| d);
            }
        }
        "COVERART" => {
            t.art = true;
            if art.is_none() {
                *art = base64(v);
            }
        }
        _ => {}
    }
}

/// A Vorbis comment block (Vorbis I 5.2.1; FLAC's VORBIS_COMMENT and Opus's OpusTags without
/// their framing): the vendor, then each KEY=value.
fn vorbis_comments(b: &[u8], t: &mut Tags, art: &mut Option<Vec<u8>>) {
    let u32le = |at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let Some(vendor) = u32le(0) else { return };
    let mut at = 4usize.saturating_add(vendor);
    let Some(count) = u32le(at) else { return };
    at += 4;
    for _ in 0..count.min(10_000) {
        let Some(len) = u32le(at) else { return };
        let Some(field) = b.get(at + 4..(at + 4).saturating_add(len)) else { return };
        at += 4 + len;
        let s = String::from_utf8_lossy(field);
        if let Some((k, v)) = s.split_once('=') {
            comment(t, k, v, art);
        }
    }
}

/// A FLAC PICTURE block's body (RFC 9639 8.8): its picture type and its image's bytes.
pub fn flac_picture(b: &[u8]) -> Option<(u32, Vec<u8>)> {
    let u32be = |at: usize| b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let kind = u32be(0)? as u32;
    let mime = u32be(4)?;
    let mut at = 8usize.checked_add(mime)?;
    let desc = u32be(at)?;
    at = at.checked_add(4 + desc + 16)?;
    let len = u32be(at)?;
    Some((kind, b.get(at + 4..(at + 4).checked_add(len)?)?.to_vec()))
}

/// Base64 (RFC 4648 4), the padding and any line breaks forgiven. None for other letters.
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut n) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    Some(out)
}

/// FLAC's metadata blocks, each header read and its body only when wanted (a large cover is
/// stepped over unless `art` asks for it).
fn flac_blocks(f: &mut File, t: &mut Tags, mut art: Option<&mut Option<Vec<u8>>>) {
    let mut at = 4u64;
    for _ in 0..1000 {
        let h = bytes_at(f, at, 4);
        if h.len() < 4 {
            return;
        }
        let kind = h[0] & 0x7F;
        let len = u32::from_be_bytes([0, h[1], h[2], h[3]]) as u64;
        let body = at + 4;
        match kind {
            0 => {
                let b = bytes_at(f, body, len.min(34));
                if b.len() >= 18 {
                    let rate = (b[10] as u32) << 12 | (b[11] as u32) << 4 | (b[12] as u32) >> 4;
                    let channels = ((b[12] >> 1) & 7) as u32 + 1;
                    let bits = (((b[12] & 1) << 4) | (b[13] >> 4)) as u32 + 1;
                    let total = ((b[13] & 0x0F) as u64) << 32 | u32::from_be_bytes([b[14], b[15], b[16], b[17]]) as u64;
                    t.rate = rate;
                    t.channels = channels;
                    t.bits = bits;
                    if rate > 0 {
                        t.seconds = total as f64 / rate as f64;
                    }
                }
            }
            4 => {
                let b = bytes_at(f, body, len);
                let mut none = None;
                vorbis_comments(&b, t, art.as_deref_mut().unwrap_or(&mut none));
            }
            6 => {
                t.art = true;
                if let Some(a) = art.as_deref_mut() {
                    // the front cover (type 3) first, else the first picture
                    let b = bytes_at(f, body, len);
                    if let Some((k, d)) = flac_picture(&b) {
                        if a.is_none() || k == 3 {
                            *a = Some(d);
                        }
                    }
                }
            }
            _ => {}
        }
        at = body + len;
        if h[0] & 0x80 != 0 {
            return;
        }
    }
}

/// The packets that begin an Ogg stream (RFC 3533), as far as `want` whole ones, from pages read
/// one after another; damaged pages end it.
fn ogg_packets(f: &mut File, want: usize) -> Vec<Vec<u8>> {
    let (mut out, mut cur) = (Vec::new(), Vec::new());
    let mut at = 0u64;
    while out.len() < want && at < MOST {
        let h = bytes_at(f, at, 27);
        if h.len() < 27 || &h[..4] != b"OggS" {
            break;
        }
        let segs = h[26] as u64;
        let table = bytes_at(f, at + 27, segs);
        if table.len() as u64 != segs {
            break;
        }
        let size: u64 = table.iter().map(|x| *x as u64).sum();
        let body = bytes_at(f, at + 27 + segs, size);
        let mut p = 0;
        for &s in &table {
            let Some(part) = body.get(p..p + s as usize) else { break };
            cur.extend_from_slice(part);
            p += s as usize;
            if s < 255 {
                out.push(std::mem::take(&mut cur));
                if out.len() >= want {
                    break;
                }
            }
        }
        at += 27 + segs + size;
    }
    out
}

/// The granule of the last page in the file's last 70 KB (A.2: the stream's length).
fn ogg_last_granule(f: &mut File, len: u64) -> u64 {
    let from = len.saturating_sub(70_000);
    let tail = bytes_at(f, from, len - from);
    let mut g = 0;
    let mut at = 0;
    while let Some(k) = tail.get(at..).and_then(|t| t.windows(4).position(|w| w == b"OggS")) {
        let p = at + k;
        if let Some(b) = tail.get(p + 6..p + 14) {
            let v = u64::from_le_bytes(b.try_into().unwrap_or([0; 8]));
            if v != u64::MAX && tail.get(p + 4) == Some(&0) {
                g = v;
            }
        }
        at = p + 4;
    }
    g
}

fn ogg(f: &mut File, head: &[u8], len: u64, t: &mut Tags) {
    let p = ogg_packets(f, 2);
    let Some(id) = p.first() else { return };
    let mut none = None;
    if id.starts_with(b"\x01vorbis") && id.len() >= 16 {
        t.format = Format::Vorbis;
        t.channels = id[11] as u32;
        t.rate = u32::from_le_bytes([id[12], id[13], id[14], id[15]]);
        if let Some(c) = p.get(1).filter(|c| c.starts_with(b"\x03vorbis")) {
            vorbis_comments(&c[7..], t, &mut none);
        }
        if t.rate > 0 {
            t.seconds = ogg_last_granule(f, len) as f64 / t.rate as f64;
        }
    } else if id.starts_with(b"OpusHead") && id.len() >= 19 {
        t.format = Format::Opus;
        t.channels = id[9] as u32;
        t.rate = 48_000;
        let pre_skip = u16::from_le_bytes([id[10], id[11]]) as u64;
        if let Some(c) = p.get(1).filter(|c| c.starts_with(b"OpusTags")) {
            vorbis_comments(&c[8..], t, &mut none);
        }
        t.seconds = ogg_last_granule(f, len).saturating_sub(pre_skip) as f64 / 48_000.0;
    }
    let _ = head;
}

fn wav(f: &mut File, len: u64, t: &mut Tags) {
    let mut at = 12u64;
    let mut block = 0u64;
    for _ in 0..1000 {
        let h = bytes_at(f, at, 8);
        if h.len() < 8 {
            return;
        }
        let size = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as u64;
        let body = at + 8;
        match &h[..4] {
            b"fmt " => {
                let b = bytes_at(f, body, size.min(40));
                if b.len() >= 16 {
                    t.channels = u16::from_le_bytes([b[2], b[3]]) as u32;
                    t.rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
                    block = u16::from_le_bytes([b[12], b[13]]) as u64;
                    t.bits = u16::from_le_bytes([b[14], b[15]]) as u32;
                }
            }
            b"data" => {
                let real = size.min(len.saturating_sub(body));
                if block > 0 && t.rate > 0 {
                    t.seconds = (real / block) as f64 / t.rate as f64;
                }
            }
            b"LIST" => {
                let b = bytes_at(f, body, size.min(1 << 20));
                if b.starts_with(b"INFO") {
                    let mut p = 4;
                    while p + 8 <= b.len() {
                        let n = u32::from_le_bytes([b[p + 4], b[p + 5], b[p + 6], b[p + 7]]) as usize;
                        let Some(v) = b.get(p + 8..p + 8 + n) else { break };
                        let s = text_8bit(v.split(|c| *c == 0).next().unwrap_or(&[]));
                        let mut none = None;
                        let key = match &b[p..p + 4] {
                            b"INAM" => "TITLE",
                            b"IART" => "ARTIST",
                            b"IPRD" => "ALBUM",
                            b"IGNR" => "GENRE",
                            b"ICRD" => "DATE",
                            b"ITRK" | b"IPRT" => "TRACKNUMBER",
                            _ => "",
                        };
                        comment(t, key, &s, &mut none);
                        p += 8 + n + (n & 1);
                    }
                }
            }
            _ => {}
        }
        at = body + size + (size & 1);
        if at >= len {
            return;
        }
    }
}

/// Text of one byte a letter: UTF-8 when it is that, else Thai's TIS-620 (Windows-874) when its
/// high bytes are all Thai letters (Thai songs' tags are often written so), else ISO-8859-1.
pub fn text_8bit(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_string();
    }
    // Thai when every high byte is a Thai letter and every vowel or tone mark written above or
    // below follows a Thai letter ("Caf\xE9" is Latin-1: a tone mark cannot follow an f)
    let mark = |c: u8| c == 0xD1 || (0xD4..=0xDA).contains(&c) || (0xE7..=0xEE).contains(&c);
    let thai = b.iter().any(|c| *c >= 0x80)
        && b.iter().enumerate().all(|(i, &c)| c < 0x80 || ((0xA1..=0xFB).contains(&c) && (!mark(c) || (i > 0 && b[i - 1] >= 0xA1))));
    b.iter().map(|&c| if thai && c >= 0xA1 { char::from_u32(0x0E01 + (c - 0xA1) as u32).unwrap_or('?') } else { c as char }).collect()
}

/// UTF-16 with a byte-order mark (or big-endian without one).
fn utf16(b: &[u8], big_default: bool) -> String {
    let (big, b) = match b {
        [0xFE, 0xFF, rest @ ..] => (true, rest),
        [0xFF, 0xFE, rest @ ..] => (false, rest),
        _ => (big_default, b),
    };
    let units: Vec<u16> = b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
    String::from_utf16_lossy(&units)
}

/// An ID3v2 text (its first byte the encoding: 0 Latin-1, 1 UTF-16, 2 UTF-16BE, 3 UTF-8).
fn id3_text(b: &[u8]) -> String {
    let Some((&enc, rest)) = b.split_first() else { return String::new() };
    let s = match enc {
        1 => utf16(rest, false),
        2 => utf16(rest, true),
        3 => String::from_utf8_lossy(rest).into_owned(),
        _ => text_8bit(rest),
    };
    s.trim_end_matches('\0').split('\0').next().unwrap_or("").to_string()
}

/// ID3v1's genres 0-79 (the list ID3v2's "(17)" points into), as Winamp kept them.
const GENRES: [&str; 80] = [
    "Blues", "Classic Rock", "Country", "Dance", "Disco", "Funk", "Grunge", "Hip-Hop", "Jazz", "Metal", "New Age", "Oldies", "Other", "Pop", "R&B", "Rap", "Reggae", "Rock", "Techno", "Industrial",
    "Alternative", "Ska", "Death Metal", "Pranks", "Soundtrack", "Euro-Techno", "Ambient", "Trip-Hop", "Vocal", "Jazz+Funk", "Fusion", "Trance", "Classical", "Instrumental", "Acid", "House", "Game", "Sound Clip", "Gospel", "Noise",
    "Alternative Rock", "Bass", "Soul", "Punk", "Space", "Meditative", "Instrumental Pop", "Instrumental Rock", "Ethnic", "Gothic", "Darkwave", "Techno-Industrial", "Electronic", "Pop-Folk", "Eurodance", "Dream", "Southern Rock", "Comedy", "Cult", "Gangsta",
    "Top 40", "Christian Rap", "Pop/Funk", "Jungle", "Native American", "Cabaret", "New Wave", "Psychedelic", "Rave", "Showtunes", "Trailer", "Lo-Fi", "Tribal", "Acid Punk", "Acid Jazz", "Polka", "Retro", "Musical", "Rock & Roll", "Hard Rock",
];

/// An ID3v2 tag at the head of `b` (id3.org's 2.2, 2.3 and 2.4 structures): its frames given to
/// the tags; the picture's bytes when `art` asks. How long the tag is.
fn id3v2(b: &[u8], t: &mut Tags, mut art: Option<&mut Option<Vec<u8>>>) -> usize {
    if b.len() < 10 || &b[..3] != b"ID3" {
        return 0;
    }
    let ver = b[3];
    let flags = b[5];
    let size = b[6..10].iter().fold(0usize, |a, &c| a << 7 | (c & 0x7F) as usize);
    let end = (10 + size).min(b.len());
    let mut body: Vec<u8> = b[10..end].to_vec();
    // the whole tag unsynchronised (2.3): FF 00 back to FF
    if flags & 0x80 != 0 && ver < 4 {
        let mut out = Vec::with_capacity(body.len());
        let mut i = 0;
        while i < body.len() {
            out.push(body[i]);
            if body[i] == 0xFF && body.get(i + 1) == Some(&0) {
                i += 1;
            }
            i += 1;
        }
        body = out;
    }
    let mut p = 0;
    // an extended header stepped over
    if flags & 0x40 != 0 && body.len() >= 4 {
        let n = if ver == 4 { body[..4].iter().fold(0usize, |a, &c| a << 7 | (c & 0x7F) as usize) } else { 4 + u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize };
        p = n.min(body.len());
    }
    let (id_len, head) = if ver == 2 { (3, 6) } else { (4, 10) };
    let mut none = None;
    while p + head <= body.len() {
        let id = &body[p..p + id_len];
        if id[0] == 0 {
            break;
        }
        let n = match ver {
            2 => (body[p + 3] as usize) << 16 | (body[p + 4] as usize) << 8 | body[p + 5] as usize,
            4 => body[p + 4..p + 8].iter().fold(0usize, |a, &c| a << 7 | (c & 0x7F) as usize),
            _ => u32::from_be_bytes([body[p + 4], body[p + 5], body[p + 6], body[p + 7]]) as usize,
        };
        let Some(data) = body.get(p + head..(p + head).saturating_add(n)) else { break };
        let key = match id {
            b"TIT2" | b"TT2" => "TITLE",
            b"TPE1" | b"TP1" => "ARTIST",
            b"TALB" | b"TAL" => "ALBUM",
            b"TPE2" | b"TP2" => "ALBUMARTIST",
            b"TRCK" | b"TRK" => "TRACKNUMBER",
            b"TPOS" | b"TPA" => "DISCNUMBER",
            b"TYER" | b"TDRC" | b"TYE" => "DATE",
            b"TCON" | b"TCO" => "GENRE",
            _ => "",
        };
        if !key.is_empty() {
            let mut v = id3_text(data);
            if key == "GENRE" {
                // "(17)" or "17": ID3v1's list
                let k = v.trim_start_matches('(').split(')').next().unwrap_or("");
                if let Ok(i) = k.parse::<usize>() {
                    if let Some(g) = GENRES.get(i) {
                        v = g.to_string();
                    }
                }
            }
            comment(t, key, &v, &mut none);
        } else if id == b"APIC" || id == b"PIC" {
            t.art = true;
            if let Some(a) = art.as_deref_mut().filter(|a| a.is_none()) {
                *a = id3_picture(data, ver == 2);
            }
        } else if id == b"TXXX" {
            // ReplayGain written by foobar2000 and others: a description and a value
            let s = id3_text(data);
            let enc = data.first().copied().unwrap_or(0);
            let parts: Vec<String> = if enc == 1 || enc == 2 { utf16(&data[1..], enc == 2).split('\0').map(str::to_string).collect() } else { String::from_utf8_lossy(&data[1.min(data.len())..]).split('\0').map(str::to_string).collect() };
            if parts.len() >= 2 {
                comment(t, &parts[0], &parts[1], &mut none);
            }
            let _ = s;
        }
        p += head + n;
    }
    end
}

/// An APIC (or 2.2's PIC) frame's image bytes.
fn id3_picture(d: &[u8], v22: bool) -> Option<Vec<u8>> {
    let enc = *d.first()?;
    let mut p = 1;
    if v22 {
        p += 3;
    } else {
        p += d.get(p..)?.iter().position(|c| *c == 0)? + 1;
    }
    p += 1; // the picture's type
    // the description, ended by one zero (two for UTF-16)
    if enc == 1 || enc == 2 {
        let rest = d.get(p..)?;
        let k = rest.chunks_exact(2).position(|c| c == [0, 0])?;
        p += k * 2 + 2;
    } else {
        p += d.get(p..)?.iter().position(|c| *c == 0)? + 1;
    }
    Some(d.get(p..)?.to_vec())
}

fn mp3(f: &mut File, head: &[u8], len: u64, t: &mut Tags) {
    let tag_len = id3v2(head, t, None);
    // a tag longer than the head read: read it whole
    let tag_len = if tag_len >= head.len() && head.len() >= 10 {
        let size = head[6..10].iter().fold(0usize, |a, &c| a << 7 | (c & 0x7F) as usize) + 10;
        let whole = bytes_at(f, 0, size as u64 + 4096);
        let mut fresh = Tags { format: t.format, ..Tags::default() };
        id3v2(&whole, &mut fresh, None);
        *t = fresh;
        size
    } else {
        tag_len
    };
    // the first frame, and the length its Xing, Info or VBRI header says (else its bitrate's):
    // phai-audio's reading of the frames (ISO/IEC 11172-3 2.4.1.3), the same the player decodes by
    let after = bytes_at(f, tag_len as u64, 16 << 10);
    let stream_len = len.saturating_sub(tag_len as u64);
    // AAC's ADTS frames (13818-7 6.2): the length from the frames in the head
    if phai_audio::adts::is_adts_at_start(&after) || (t.format == Format::Aac && phai_audio::adts::is_adts(&after)) {
        t.format = Format::Aac;
        let Some(h) = phai_audio::adts::head(&after, stream_len) else { return };
        t.rate = h.header.rate;
        t.channels = h.channels;
        t.seconds = h.seconds;
        return;
    }
    t.format = Format::Mp3;
    let Some(h) = phai_audio::mpeg::head(&after, stream_len) else { return };
    t.rate = h.header.rate;
    t.channels = h.header.channels();
    t.seconds = h.seconds;
}

/// The movie box of an MP4 file (wherever it is: before or after the mdat) and its first segment
/// index (a fragmented file's length), found by reading the top-level boxes' headers alone. A
/// movie larger than [`MOST`] is read to there.
fn mp4_movie(f: &mut File, len: u64) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let (mut at, mut moov, mut sidx) = (0u64, None, None);
    // a file of thousands of tiny boxes is made to be: the movie is among its first ones
    for _ in 0..4096 {
        if at.saturating_add(8) > len {
            break;
        }
        let h = bytes_at(f, at, 16);
        if h.len() < 8 {
            break;
        }
        let size32 = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let (size, head) = match size32 {
            1 if h.len() >= 16 => (u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]), 16),
            1 => break,
            0 => (len - at, 8),
            n => (n, 8),
        };
        if size < head {
            break;
        }
        let size = size.min(len - at);
        match &h[4..8] {
            b"moov" if moov.is_none() => moov = Some(bytes_at(f, at, size)),
            b"sidx" if sidx.is_none() => sidx = Some(bytes_at(f, at, size.min(1 << 20))),
            // the fragments or the sound after the movie: nothing more to find
            b"moof" | b"mdat" if moov.is_some() => break,
            _ => {}
        }
        at += size;
    }
    moov.map(|m| (m, sidx))
}

/// An MP4's tags (ilst's items, QuickTime's text), its sound's rate, channels and length; its
/// cover's bytes when `art` asks.
fn m4a(f: &mut File, len: u64, t: &mut Tags, mut art: Option<&mut Option<Vec<u8>>>) {
    t.format = Format::M4a;
    let Some((moov, sidx)) = mp4_movie(f, len) else { return };
    if let Some(h) = phai_audio::m4a::head(&moov, sidx.as_deref()) {
        t.rate = h.rate;
        t.channels = h.channels;
        t.seconds = h.seconds;
    }
    let Some(bx) = phai_audio::mp4::boxes(&moov, 0, moov.len()).next() else { return };
    let mut none = None;
    for it in phai_audio::mp4::items(&moov, &bx) {
        let Some(v) = moov.get(it.value.clone()) else { continue };
        let text = || {
            let s = if it.kind == 2 { utf16(v, true) } else { text_8bit(v) };
            s.trim_end_matches('\0').to_string()
        };
        let pair = || if v.len() >= 4 { u16::from_be_bytes([v[2], v[3]]) as u32 } else { 0 };
        match &it.key {
            b"\xA9nam" => comment(t, "TITLE", &text(), &mut none),
            b"\xA9ART" => comment(t, "ARTIST", &text(), &mut none),
            b"aART" => comment(t, "ALBUMARTIST", &text(), &mut none),
            b"\xA9alb" => comment(t, "ALBUM", &text(), &mut none),
            b"\xA9gen" => comment(t, "GENRE", &text(), &mut none),
            // iTunes' genre by number: ID3v1's list, counted from 1
            b"gnre" if v.len() >= 2 => {
                if let Some(g) = (u16::from_be_bytes([v[0], v[1]]) as usize).checked_sub(1).and_then(|i| GENRES.get(i)) {
                    comment(t, "GENRE", g, &mut none);
                }
            }
            b"\xA9day" => comment(t, "DATE", &text(), &mut none),
            b"trkn" if t.track == 0 => t.track = pair(),
            b"disk" if t.disc == 0 => t.disc = pair(),
            b"covr" => {
                t.art = true;
                if let Some(a) = art.as_deref_mut().filter(|a| a.is_none()) {
                    *a = Some(v.to_vec()).filter(|p| !p.is_empty());
                }
            }
            // free-form: com.apple.iTunes:replaygain_track_gain and the like
            b"----" => {
                let key = it.name.rsplit(':').next().unwrap_or("");
                comment(t, key, &text(), &mut none);
            }
            _ => {}
        }
    }
}

/// The song's cover picture's bytes (PNG or JPEG), when it holds one: FLAC's PICTURE (the front
/// cover first), Ogg's METADATA_BLOCK_PICTURE, ID3's APIC, MP4's covr.
pub fn art(path: &Path) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let head = bytes_at(&mut f, 0, 16);
    let mut t = Tags::default();
    let mut pic = None;
    if head.starts_with(b"fLaC") {
        flac_blocks(&mut f, &mut t, Some(&mut pic));
    } else if head.starts_with(b"OggS") {
        let p = ogg_packets(&mut f, 2);
        if let Some(c) = p.get(1) {
            let skip = if c.starts_with(b"\x03vorbis") { 7 } else if c.starts_with(b"OpusTags") { 8 } else { return None };
            vorbis_comments(&c[skip..], &mut t, &mut pic);
        }
    } else if phai_audio::mp4::is_iso(&head) {
        m4a(&mut f, len, &mut t, Some(&mut pic));
    } else if head.starts_with(b"ID3") {
        let size = head[6..10].iter().fold(0usize, |a, &c| a << 7 | (c & 0x7F) as usize) + 10;
        let whole = bytes_at(&mut f, 0, (size as u64).min(len));
        id3v2(&whole, &mut t, Some(&mut pic));
    }
    pic.filter(|p| !p.is_empty())
}

/// A picture file beside the song (cover.jpg, folder.jpg, front.png...), as Windows' players use.
pub fn art_beside(path: &Path) -> Option<Vec<u8>> {
    let dir = path.parent()?;
    for name in ["cover", "folder", "front", "album", "Cover", "Folder", "Front", "AlbumArtSmall", "AlbumArt"] {
        for ext in ["jpg", "jpeg", "png", "JPG", "PNG"] {
            let p = dir.join(format!("{name}.{ext}"));
            if let Ok(b) = std::fs::read(&p) {
                if !b.is_empty() && b.len() < MOST as usize {
                    return Some(b);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("phai-music-tags-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A FLAC file's comments, its length from STREAMINFO, its cover: Thai words kept whole.
    #[test]
    fn flac_tags_and_cover() {
        let d = tmp("flac");
        let song = demo::Song { title: "ลมหนาว", artist: "วงไผ่", album: "ฤดูกาล", year: "2569", track: 3, genre: "ลูกทุ่ง", seconds: 185, tone: 440.0 };
        let p = d.join("x.flac");
        std::fs::write(&p, demo::flac(&song, Some(&demo::cover(32, 1)), 44_100)).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str(), t.year.as_str(), t.genre.as_str(), t.track), ("ลมหนาว", "วงไผ่", "ฤดูกาล", "2569", "ลูกทุ่ง", 3));
        assert_eq!((t.format, t.rate, t.channels, t.bits), (Format::Flac, 44_100, 2, 16));
        assert!((t.seconds - 185.0).abs() < 0.01, "{}", t.seconds);
        assert!(t.art);
        let a = art(&p).expect("its cover");
        let img = phai_image::decode(&a).unwrap();
        assert_eq!((img.width, img.height), (32, 32));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Ogg Vorbis: the comment header read, the length from the last page.
    #[test]
    fn vorbis_tags_and_length() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-audio/tests/data/stereo44.ogg");
        let t = read(&p).unwrap();
        assert_eq!((t.format, t.rate, t.channels), (Format::Vorbis, 44_100, 2));
        let whole = phai_audio::vorbis::decode(&std::fs::read(&p).unwrap()).unwrap();
        assert!((t.seconds - whole.samples.len() as f64 / 2.0 / 44_100.0).abs() < 0.001);
        assert_eq!(t.title, "stereo44", "no tags: the file's name");
        // a comment header with a picture inside, as base64 (METADATA_BLOCK_PICTURE)
        let mut tt = Tags::default();
        let mut pic = None;
        let mut block = Vec::new();
        block.extend_from_slice(&3u32.to_be_bytes());
        block.extend_from_slice(&9u32.to_be_bytes());
        block.extend_from_slice(b"image/png");
        block.extend_from_slice(&0u32.to_be_bytes());
        block.extend_from_slice(&[0; 16]);
        block.extend_from_slice(&4u32.to_be_bytes());
        block.extend_from_slice(b"\x89PNG");
        let b64 = demo::base64(&block);
        let field = format!("METADATA_BLOCK_PICTURE={b64}");
        let mut c = Vec::new();
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(&2u32.to_le_bytes());
        for f in ["TITLE=เพลงไทย", field.as_str()] {
            c.extend_from_slice(&(f.len() as u32).to_le_bytes());
            c.extend_from_slice(f.as_bytes());
        }
        vorbis_comments(&c, &mut tt, &mut pic);
        assert_eq!(tt.title, "เพลงไทย");
        assert_eq!(pic.as_deref(), Some(&b"\x89PNG"[..]));
    }

    /// Ogg Opus (RFC 7845): OpusTags read, the length from the last granule less the pre-skip,
    /// and phai-audio plays it at 48 kHz.
    #[test]
    fn opus_tags_and_length() {
        // Ogg's page (RFC 3533): CRC-32 with 0x04C11DB7, nothing reflected
        fn page(serial: u32, seq: u32, kind: u8, granule: i64, packets: &[&[u8]]) -> Vec<u8> {
            let mut table = Vec::new();
            for p in packets {
                table.extend(std::iter::repeat_n(255u8, p.len() / 255));
                table.push((p.len() % 255) as u8);
            }
            let mut f = b"OggS\0".to_vec();
            f.push(kind);
            f.extend_from_slice(&granule.to_le_bytes());
            f.extend_from_slice(&serial.to_le_bytes());
            f.extend_from_slice(&seq.to_le_bytes());
            f.extend_from_slice(&[0; 4]);
            f.push(table.len() as u8);
            f.extend(table);
            for p in packets {
                f.extend_from_slice(p);
            }
            let mut crc = 0u32;
            for &b in &f {
                crc ^= (b as u32) << 24;
                for _ in 0..8 {
                    crc = if crc & 0x8000_0000 != 0 { crc << 1 ^ 0x04C1_1DB7 } else { crc << 1 };
                }
            }
            f[22..26].copy_from_slice(&crc.to_le_bytes());
            f
        }
        let mut head = b"OpusHead\x01\x02".to_vec();
        head.extend_from_slice(&312u16.to_le_bytes());
        head.extend_from_slice(&44_100u32.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]);
        let mut tags = b"OpusTags".to_vec();
        let vendor = b"phai";
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor);
        let fields = ["TITLE=เสียงขลุ่ย", "ARTIST=วงไผ่"];
        tags.extend_from_slice(&(fields.len() as u32).to_le_bytes());
        for f in fields {
            tags.extend_from_slice(&(f.len() as u32).to_le_bytes());
            tags.extend_from_slice(f.as_bytes());
        }
        // fifty 20 ms CELT packets, stereo, each an empty frame (decoded as a gap): one second
        let audio: Vec<&[u8]> = vec![&[0xFC]; 50];
        let mut f = page(7, 0, 2, 0, &[&head]);
        f.extend(page(7, 1, 0, 0, &[&tags]));
        f.extend(page(7, 2, 4, 48_000, &audio));
        let d = tmp("opus");
        let p = d.join("x.opus");
        std::fs::write(&p, &f).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.title.as_str(), t.artist.as_str()), ("เสียงขลุ่ย", "วงไผ่"));
        assert_eq!((t.format, t.rate, t.channels), (Format::Opus, 48_000, 2));
        assert!((t.seconds - (48_000.0 - 312.0) / 48_000.0).abs() < 1e-6, "{}", t.seconds);
        assert!(t.format.playable());
        let mut dec = phai_audio::stream::Decoder::open(f.into()).unwrap();
        assert_eq!((dec.rate, dec.channels, dec.total), (48_000, 2, 48_000 - 312));
        let mut n = 0;
        while let Some(x) = dec.next() {
            n += x.unwrap().len();
        }
        assert_eq!(n, 2 * (48_000 - 312));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// ID3v2.3 and 2.4: UTF-16 and UTF-8 frames, a Thai title in TIS-620, a genre by its number,
    /// the track of "4/12"; the length from the first frame's bitrate.
    #[test]
    fn id3_tags() {
        let d = tmp("id3");
        let frame = |id: &str, body: &[u8], v4: bool| -> Vec<u8> {
            let mut f = id.as_bytes().to_vec();
            let n = body.len() as u32;
            if v4 {
                f.extend_from_slice(&[(n >> 21 & 0x7F) as u8, (n >> 14 & 0x7F) as u8, (n >> 7 & 0x7F) as u8, (n & 0x7F) as u8]);
            } else {
                f.extend_from_slice(&n.to_be_bytes());
            }
            f.extend_from_slice(&[0, 0]);
            f.extend_from_slice(body);
            f
        };
        for v4 in [false, true] {
            let mut title = vec![1u8, 0xFF, 0xFE];
            for u in "สายฝน".encode_utf16() {
                title.extend_from_slice(&u.to_le_bytes());
            }
            // "ไผ่" in TIS-620: ไ 0xE4, ผ 0xBC, ่ 0xE8
            let artist = [0u8, 0xE4, 0xBC, 0xE8];
            let mut frames = Vec::new();
            frames.extend(frame("TIT2", &title, v4));
            frames.extend(frame("TPE1", &artist, v4));
            frames.extend(frame("TALB", "\u{3}อัลบั้ม".as_bytes(), v4));
            frames.extend(frame("TCON", b"\x00(17)", v4));
            frames.extend(frame("TRCK", b"\x004/12", v4));
            let n = frames.len() as u32;
            let mut f = vec![b'I', b'D', b'3', if v4 { 4 } else { 3 }, 0, 0, (n >> 21 & 0x7F) as u8, (n >> 14 & 0x7F) as u8, (n >> 7 & 0x7F) as u8, (n & 0x7F) as u8];
            f.extend(frames);
            // MPEG-1 layer III, 128 kbit/s, 44.1 kHz, joint stereo; then 16 000 bytes: one second
            f.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x44]);
            f.extend(std::iter::repeat_n(0u8, 15_996));
            let p = d.join(format!("s{v4}.mp3"));
            std::fs::write(&p, &f).unwrap();
            let t = read(&p).unwrap();
            assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str(), t.genre.as_str(), t.track), ("สายฝน", "ไผ่", "อัลบั้ม", "Rock", 4), "v4 {v4}");
            assert_eq!((t.format, t.rate, t.channels), (Format::Mp3, 44_100, 2));
            assert!((t.seconds - 1.0).abs() < 0.01, "{}", t.seconds);
            assert!(t.format.playable());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// An .aac (ADTS frames), with ID3v2 first and without, and after junk: AAC, its rate,
    /// channels and length; an .m4a that is only an ftyp is MP4 with nothing known.
    #[test]
    fn aac_files() {
        let d = tmp("aac");
        // a silent mono frame at 44.1 kHz: the ADTS header (11 bytes long), then one SCE with
        // nothing in it and END
        let frame = [0xFF, 0xF1, 0x50, 0x40, 0x01, 0x7F, 0xFC, 0x00, 0xC8, 0x00, 0x07];
        let frames: Vec<u8> = frame.iter().copied().cycle().take(frame.len() * 431).collect();
        let mut tagged = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 17];
        tagged.extend(b"TIT2\0\0\0\x07\0\0\x03");
        tagged.extend("ฝน".as_bytes());
        tagged.extend(&frames);
        let mut junk = vec![0x55u8; 40];
        junk.extend(&frames);
        for (name, bytes, title) in [("plain.aac", &frames, ""), ("tagged.aac", &tagged, "ฝน"), ("junk.aac", &junk, "")] {
            let p = d.join(name);
            std::fs::write(&p, bytes).unwrap();
            let t = read(&p).unwrap();
            assert_eq!((t.format, t.rate, t.channels), (Format::Aac, 44_100, 1), "{name}");
            assert!((t.seconds - 431.0 * 1024.0 / 44_100.0).abs() < 0.05, "{name}: {}", t.seconds);
            assert!(t.format.playable());
            if !title.is_empty() {
                assert_eq!(t.title, title);
            }
            // and phai-audio plays it
            let mut dec = phai_audio::stream::Decoder::open(bytes.clone().into()).unwrap();
            assert_eq!((dec.rate, dec.channels, dec.total), (44_100, 1, 431 * 1024), "{name}");
            assert!(dec.next().unwrap().is_ok());
        }
        let p = d.join("song.m4a");
        std::fs::write(&p, b"\0\0\0\x20ftypM4A \0\0\0\0M4A mp42isom\0\0\0\0").unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.format, t.seconds, t.title.as_str()), (Format::M4a, 0.0, "song"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A box.
    fn bx(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [((data.len() + 8) as u32).to_be_bytes().to_vec(), kind.to_vec(), data.to_vec()].concat()
    }

    /// VLC's M4A (phai-audio's test data) made again with its movie after the sound and iTunes
    /// tags in it (Thai words, the track of 12, a cover, ReplayGain, a genre by number): its tags,
    /// its cover, its length, and phai-audio plays it.
    #[test]
    fn m4a_tags_and_cover() {
        use phai_audio::mp4;
        let v = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-audio/tests/data/vlc-mo44.m4a")).unwrap();
        let moov = mp4::top(&v, b"moov", 10).unwrap();
        let mdat = mp4::top(&v, b"mdat", 10).unwrap();
        let ftyp = &v[..moov.at];
        // the movie's boxes but its udta, the chunk offsets moved to where the mdat will be
        let new_mdat_at = ftyp.len();
        let mut kids: Vec<u8> = moov.children(&v, 0).filter(|x| &x.kind != b"udta").flat_map(|x| v[x.at..x.end].to_vec()).collect();
        let s = kids.windows(4).position(|w| w == b"stco").unwrap() + 4;
        let n = u32::from_be_bytes(kids[s + 4..s + 8].try_into().unwrap()) as usize;
        for i in 0..n {
            let at = s + 8 + i * 4;
            let o = u32::from_be_bytes(kids[at..at + 4].try_into().unwrap()) as usize;
            kids[at..at + 4].copy_from_slice(&((o - mdat.at + new_mdat_at) as u32).to_be_bytes());
        }
        let item = |k: &[u8; 4], kind: u32, val: &[u8]| bx(k, &bx(b"data", &[&kind.to_be_bytes()[..], &[0; 4], val].concat()));
        let cover = demo::cover(16, 3);
        let ilst = [
            item(b"\xA9nam", 1, "ฝนตก".as_bytes()),
            item(b"\xA9ART", 1, "วงไผ่".as_bytes()),
            item(b"aART", 1, "รวมศิลปิน".as_bytes()),
            item(b"\xA9alb", 1, "ฤดูกาล".as_bytes()),
            item(b"\xA9day", 1, b"2569-03-01"),
            // iTunes counts ID3v1's genres from 1: 14 is 13, Pop
            item(b"gnre", 0, &[0, 14]),
            item(b"trkn", 0, &[0, 0, 0, 5, 0, 12, 0, 0]),
            item(b"disk", 0, &[0, 0, 0, 2, 0, 2]),
            item(b"covr", 14, &cover),
            bx(b"----", &[bx(b"mean", b"\0\0\0\0com.apple.iTunes"), bx(b"name", b"\0\0\0\0replaygain_track_gain"), item(b"data", 1, b"-6.50 dB")[8..].to_vec()].concat()),
        ]
        .concat();
        let meta = bx(b"meta", &[&[0u8; 4][..], &bx(b"hdlr", &[&[0u8; 8][..], b"mdir", &[0; 13]].concat()), &bx(b"ilst", &ilst)].concat());
        let new_moov = bx(b"moov", &[kids, bx(b"udta", &meta)].concat());
        let file = [ftyp, &v[mdat.at..mdat.end], &new_moov].concat();
        let d = tmp("m4a");
        let p = d.join("x.m4a");
        std::fs::write(&p, &file).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album_artist.as_str(), t.album.as_str(), t.year.as_str(), t.genre.as_str(), t.track, t.disc), ("ฝนตก", "วงไผ่", "รวมศิลปิน", "ฤดูกาล", "2569", "Pop", 5, 2));
        assert_eq!((t.format, t.rate, t.channels, t.gain_track), (Format::M4a, 44_100, 1, Some(-6.5)));
        assert!((t.seconds - 42_003.0 / 44_100.0).abs() < 1e-6, "{}", t.seconds);
        assert!(t.art && t.format.playable());
        assert_eq!(art(&p).as_deref(), Some(&cover[..]));
        let mut dec = phai_audio::stream::Decoder::open(file.into()).unwrap();
        assert_eq!((dec.kind, dec.rate, dec.channels, dec.total), (phai_audio::stream::Kind::M4a, 44_100, 1, 41 * 1024));
        let mut n = 0;
        while let Some(b) = dec.next() {
            n += b.unwrap().len();
        }
        assert_eq!(n, 41 * 1024);
        // VLC's own file: no ilst, QuickTime's ©enc only; the name from the file's
        let q = d.join("03 - ลมหนาว.m4a");
        std::fs::write(&q, &v).unwrap();
        let t = read(&q).unwrap();
        assert_eq!((t.title.as_str(), t.track, t.rate, t.channels), ("ลมหนาว", 3, 44_100, 1));
        // cut and damaged M4As: a name, never a panic
        for cut in (0..file_len(&p)).step_by(37) {
            let c = d.join("cut.m4a");
            std::fs::write(&c, &std::fs::read(&p).unwrap()[..cut]).unwrap();
            assert!(!read(&c).unwrap().title.is_empty());
            let _ = art(&c);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    fn file_len(p: &Path) -> usize {
        std::fs::metadata(p).unwrap().len() as usize
    }

    /// No tags: the title, track and artist from the file's name.
    #[test]
    fn names_when_no_tags() {
        let mut t = Tags::default();
        from_name(Path::new("/m/03 - ฝนตก.flac"), &mut t);
        assert_eq!((t.title.as_str(), t.track), ("ฝนตก", 3));
        let mut t = Tags::default();
        from_name(Path::new("/m/คาราบาว - เมดอินไทยแลนด์.ogg"), &mut t);
        assert_eq!((t.artist.as_str(), t.title.as_str()), ("คาราบาว", "เมดอินไทยแลนด์"));
        let mut t = Tags::default();
        from_name(Path::new("/m/1999.wav"), &mut t);
        assert_eq!((t.title.as_str(), t.track), ("1999", 0), "a year is a name, not a track");
        let mut t = Tags { title: "ของเดิม".into(), ..Tags::default() };
        from_name(Path::new("/m/02 อื่น.flac"), &mut t);
        assert_eq!((t.title.as_str(), t.track), ("ของเดิม", 2));
    }

    /// Damaged, cut, empty or foreign files: a name and nothing else, never a panic; a missing one
    /// says so in Thai.
    #[test]
    fn damage_gives_a_name() {
        let d = tmp("bad");
        let song = demo::Song { title: "ก", artist: "ข", album: "ค", year: "", track: 1, genre: "", seconds: 3, tone: 300.0 };
        let good = demo::flac(&song, Some(&demo::cover(8, 2)), 22_050);
        // close steps through the head (where the tags are), then wide ones through the sound
        for cut in (0..good.len().min(2048)).step_by(7).chain((2048..good.len()).step_by(997)) {
            let p = d.join("cut.flac");
            std::fs::write(&p, &good[..cut]).unwrap();
            let t = read(&p).unwrap();
            assert!(!t.title.is_empty());
            let _ = art(&p);
        }
        for (name, bytes) in [("page.flac", &b"<html>not sound</html>"[..]), ("empty.ogg", b""), ("x.mp3", b"ID3\x03\0\0\x7F\x7F\x7F\x7F"), ("w.wav", b"RIFF\xFF\xFF\xFF\xFFWAVEdata\xFF\xFF\xFF\xFF")] {
            let p = d.join(name);
            std::fs::write(&p, bytes).unwrap();
            let t = read(&p).unwrap();
            assert!(!t.title.is_empty(), "{name}");
        }
        assert_eq!(read(&d.join("page.flac")).unwrap().format, Format::Other, "not FLAC whatever its name");
        assert!(read(&d.join("gone.flac")).unwrap_err().contains("ไม่พบไฟล์"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn eight_bit_text() {
        assert_eq!(text_8bit(&[0xE4, 0xBC, 0xE8]), "ไผ่");
        assert_eq!(text_8bit(b"Caf\xE9"), "Café", "Latin-1 where the high bytes are not all Thai");
        assert_eq!(text_8bit("ไผ่".as_bytes()), "ไผ่");
        assert_eq!(base64("4LmE4Lic4LmI").map(|b| String::from_utf8(b).unwrap()).as_deref(), Some("ไผ่"));
    }
}
