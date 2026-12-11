//! IVF: the plain container libvpx's tools write (a 32-byte file header "DKIF", then each frame
//! as a 12-byte header - its size in 4 bytes and its time in 8, little-endian - and its bytes).
//! Damaged files give the frames that could be read, or an error when the header is wrong; a
//! frame size larger than what is left ends the list.

use crate::{Container, Error, Kind, Packet, Track};

/// Whether the bytes begin as an IVF file.
pub fn is_ivf(b: &[u8]) -> bool {
    b.len() >= 32 && &b[..4] == b"DKIF"
}

/// Reads an IVF file: one video track (id 1) and its frames.
pub fn read(b: &[u8]) -> Result<Container, Error> {
    if !is_ivf(b) {
        return Err(Error::Bad("not an IVF file"));
    }
    let le16 = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]) as u32;
    let le32 = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let header_len = (le16(6) as usize).max(32);
    let fourcc = &b[8..12];
    let codec = match fourcc {
        b"VP90" => "V_VP9".to_string(),
        b"VP80" => "V_VP8".to_string(),
        b"AV01" => "V_AV1".to_string(),
        other => String::from_utf8_lossy(other).into_owned(),
    };
    let (width, height) = (le16(12), le16(14));
    let (rate, scale) = (le32(16), le32(20));
    let mut packets = Vec::new();
    let mut pos = header_len.min(b.len());
    let mut last_pts = 0u64;
    while b.len() - pos >= 12 {
        let size = le32(pos) as usize;
        let pts = u64::from_le_bytes(b[pos + 4..pos + 12].try_into().unwrap_or([0; 8]));
        pos += 12;
        if size > b.len() - pos {
            break;
        }
        // time in units of scale/rate seconds; a zero rate gives the frame number as microseconds
        let pts_ns = if rate != 0 { (pts as u128 * scale as u128 * 1_000_000_000 / rate as u128).min(u64::MAX as u128) as u64 } else { pts.saturating_mul(1000) };
        last_pts = last_pts.max(pts_ns);
        // VP9 and VP8: the first bit after the frame marker says a key frame; read by the decoder,
        // so here only the first frame is marked
        packets.push(Packet { track: 1, pts_ns, keyframe: packets.is_empty(), offset: pos, size });
        pos += size;
    }
    let track = Track { id: 1, kind: Kind::Video, codec, width, height, ..Track::default() };
    Ok(Container { format: "IVF".to_string(), duration_ns: last_pts, tracks: vec![track], packets })
}
