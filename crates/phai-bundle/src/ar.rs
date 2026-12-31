//! The `ar` archive a `.deb` is (deb(5), ar(5)): its members listed, one read at a time.

use std::io::{self, Read, Seek, SeekFrom};

use crate::{read_up_to, BundleError};

pub const AR_MAGIC: &[u8; 8] = b"!<arch>\n";
pub const HEADER_LEN: usize = 60;
const MAX_MEMBER_SIZE: u64 = 4 << 30; // 4 GiB

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArMember {
    pub name: String,
    pub offset: u64,
    pub size: u64,
}

/// Lists all members of an `ar` archive without reading their payloads into memory.
pub fn list<R: Read + Seek>(r: &mut R) -> Result<Vec<ArMember>, BundleError> {
    r.seek(SeekFrom::Start(0))?;
    let mut magic = [0u8; 8];
    if read_up_to(r, &mut magic)? != 8 || &magic != AR_MAGIC {
        return Err(BundleError::BadFormat("missing ar magic"));
    }
    let mut members = Vec::new();
    let mut pos = 8u64;
    let mut hdr = [0u8; HEADER_LEN];
    while members.len() < 256 {
        let n = read_up_to(r, &mut hdr)?;
        if n == 0 {
            break;
        }
        if n < HEADER_LEN {
            return Err(BundleError::BadFormat("truncated ar member header"));
        }
        if &hdr[58..60] != b"`\n" {
            return Err(BundleError::BadFormat("bad ar header terminator"));
        }
        let raw_name = std::str::from_utf8(&hdr[0..16]).map_err(|_| BundleError::BadFormat("non-UTF8 ar member name"))?;
        let name = raw_name.trim_end_matches(' ').trim_end_matches('/').to_string();
        let size_str = std::str::from_utf8(&hdr[48..58]).map_err(|_| BundleError::BadFormat("non-UTF8 ar member size"))?.trim();
        let size: u64 = size_str.parse().map_err(|_| BundleError::BadFormat("invalid ar member size"))?;
        if size > MAX_MEMBER_SIZE {
            return Err(BundleError::Limit("ar member exceeds 4 GiB"));
        }
        let data_off = pos + HEADER_LEN as u64;
        members.push(ArMember { name, offset: data_off, size });
        let padded = size + (size & 1);
        pos = data_off.checked_add(padded).ok_or(BundleError::BadFormat("ar offset overflow"))?;
        r.seek(SeekFrom::Start(pos))?;
    }
    Ok(members)
}

/// Opens a bounded reader for a single `ar` member.
pub fn open_member<'a, R: Read + Seek>(r: &'a mut R, m: &ArMember) -> io::Result<io::Take<&'a mut R>> {
    r.seek(SeekFrom::Start(m.offset))?;
    Ok(r.take(m.size))
}

