//! What one of Phai's images is, told from the file itself: an ISO 9660 disc (ECMA-119: its first volume descriptor at
//! sector 16 of 2,048 bytes) whose volume is named `phai-desktop ...` or `phai-server ...`, that starts as a disk too (a boot
//! record, 0x55AA at 510). This tells a wrong file from the right one; that the right one is unchanged only its SHA-256 says.

use crate::Error;
use std::io::{Read, Seek, SeekFrom};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edition {
    Desktop,
    Server,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub edition: Edition,
    /// The volume's name, cut by its field at 32 letters: `phai-server 1.0.0-preview x86_64`.
    pub label: String,
    pub bytes: u64,
}

pub fn look(f: &mut (impl Read + Seek)) -> Result<Image, Error> {
    let io = |e: std::io::Error| Error::Io { doing: "reading the image", at: 0, why: e.to_string() };
    let bytes = f.seek(SeekFrom::End(0)).map_err(io)?;
    let mut head = [0u8; 17 * 2048];
    if bytes < head.len() as u64 {
        return Err(Error::NotPhai("too short"));
    }
    f.seek(SeekFrom::Start(0)).map_err(io)?;
    f.read_exact(&mut head).map_err(io)?;
    let v = &head[16 * 2048..];
    if v[..7] != *b"\x01CD001\x01" {
        return Err(Error::NotPhai("not an .iso"));
    }
    let label = String::from_utf8_lossy(&v[40..72]).trim_end_matches([' ', '\0']).to_string();
    let edition = if label.starts_with("phai-desktop ") {
        Edition::Desktop
    } else if label.starts_with("phai-server ") {
        Edition::Server
    } else {
        return Err(Error::NotPhai("another system's .iso"));
    };
    if head[510..512] != [0x55, 0xAA] {
        return Err(Error::NotPhai("it starts from a disc only, not from a stick"));
    }
    // The volume's size in blocks of 2,048 (8.4.8): a download cut short is seen before the stick is touched.
    let blocks = u32::from_le_bytes([v[80], v[81], v[82], v[83]]);
    if bytes < u64::from(blocks) * 2048 {
        return Err(Error::NotPhai("cut short: download it again"));
    }
    if bytes % 512 != 0 {
        return Err(Error::NotPhai("its length is not of whole blocks"));
    }
    Ok(Image { edition, label, bytes })
}
