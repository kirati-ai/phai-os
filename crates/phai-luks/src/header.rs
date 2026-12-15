//! The LUKS2 header on the disk (LUKS2 section 2): a 4096-byte binary header and the JSON area
//! after it, stored twice. The primary starts at byte 0, the secondary right after the primary's
//! JSON area, at one of the offsets of Table 1. Each copy carries a checksum over itself with the
//! checksum field zeroed; the newer valid copy (higher `seqid`) is the header (4.5).
//!
//! What if...
//! - one copy is damaged or torn by a power cut mid-write: the other is read, and
//!   [`Header::needs_repair`] says so, so the next write puts both right;
//! - the primary is gone entirely: the secondary is looked for at every offset of Table 1;
//! - a copy claims a size not in Table 1, an offset that is not its own (a moved partition), a
//!   checksum it does not have, or JSON that is not text: that copy is not used;
//! - both are valid but differ: the higher `seqid` wins (an update cut between the two writes).

use crate::{Disk, Error, Result};
use phai_crypto::pbkdf2::Hash;

pub const MAGIC_1ST: [u8; 6] = *b"LUKS\xba\xbe";
pub const MAGIC_2ND: [u8; 6] = *b"SKUL\xba\xbe";
pub const BIN_SIZE: usize = 4096;

/// Table 1: the header sizes (binary + JSON) a LUKS2 header may have, which are also where the
/// secondary copy may start.
pub const SIZES: [u64; 9] = [16384, 32768, 65536, 131072, 262144, 524288, 1048576, 2097152, 4194304];

// field offsets in the binary header (Figure 2)
const O_VERSION: usize = 6;
const O_HDR_SIZE: usize = 8;
const O_SEQID: usize = 16;
const O_LABEL: usize = 24;
const O_CSUM_ALG: usize = 72;
const O_SALT: usize = 104;
const O_UUID: usize = 168;
const O_SUBSYSTEM: usize = 208;
const O_HDR_OFFSET: usize = 256;
const O_CSUM: usize = 448;
const LABEL_L: usize = 48;

/// A header read from the disk, or made to be written.
#[derive(Debug, Clone)]
pub struct Header {
    /// Binary header plus JSON area, in bytes (one of [`SIZES`]).
    pub hdr_size: u64,
    pub seqid: u64,
    pub label: String,
    pub subsystem: String,
    pub uuid: String,
    /// The checksum's algorithm ("sha256" unless the header said otherwise).
    pub csum_alg: String,
    /// Each copy's own salt (2.1: different in the two, kept on updates).
    pub salts: [[u8; 64]; 2],
    /// The JSON metadata, as text.
    pub json: String,
    /// One copy was missing, damaged or older: the next write repairs it.
    pub needs_repair: bool,
}

/// A NUL-terminated string field: the text before the NUL, which must be there.
fn c_string(field: &[u8]) -> Option<String> {
    let end = field.iter().position(|&b| b == 0)?;
    String::from_utf8(field[..end].to_vec()).ok()
}

fn put_c_string(field: &mut [u8], s: &str) -> Result<()> {
    if s.len() >= field.len() || s.as_bytes().contains(&0) {
        return Err(Error::Corrupt(format!("text too long for its field: {s:?}")));
    }
    field[..s.len()].copy_from_slice(s.as_bytes());
    Ok(())
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
}

/// The checksum of one copy (binary header and JSON area) with its checksum field zeroed.
fn checksum(alg: Hash, area: &[u8]) -> Vec<u8> {
    let zero = [0u8; 64];
    alg.digest(&[&area[..O_CSUM], &zero, &area[O_CSUM + 64..]])
}

/// One copy as read: its fields, or why it is not usable.
struct Copy {
    hdr_size: u64,
    seqid: u64,
    label: String,
    subsystem: String,
    uuid: String,
    csum_alg: String,
    salt: [u8; 64],
    json: String,
}

/// Reads the copy at `offset` with `magic`; None when it is not a valid LUKS2 header there.
fn read_copy(disk: &mut dyn Disk, offset: u64, magic: &[u8; 6], size: u64) -> Result<Option<Copy>> {
    if offset.checked_add(BIN_SIZE as u64).is_none_or(|e| e > size) {
        return Ok(None);
    }
    let mut bin = vec![0u8; BIN_SIZE];
    disk.read_at(offset, &mut bin)?;
    if bin[..6] != magic[..] || u16::from_be_bytes([bin[O_VERSION], bin[O_VERSION + 1]]) != 2 {
        return Ok(None);
    }
    let hdr_size = u64_at(&bin, O_HDR_SIZE);
    if !SIZES.contains(&hdr_size) || u64_at(&bin, O_HDR_OFFSET) != offset {
        return Ok(None);
    }
    if offset.checked_add(hdr_size).is_none_or(|e| e > size) {
        return Ok(None);
    }
    let Some(csum_alg) = c_string(&bin[O_CSUM_ALG..O_CSUM_ALG + 32]) else { return Ok(None) };
    let Some(alg) = Hash::from_name(&csum_alg) else { return Ok(None) };
    let mut area = bin;
    area.resize(hdr_size as usize, 0);
    disk.read_at(offset + BIN_SIZE as u64, &mut area[BIN_SIZE..])?;
    let want = checksum(alg, &area);
    let have = &area[O_CSUM..O_CSUM + 64];
    if have[..want.len()] != want[..] || have[want.len()..].iter().any(|&b| b != 0) {
        return Ok(None);
    }
    let (Some(label), Some(subsystem), Some(uuid)) = (
        c_string(&area[O_LABEL..O_LABEL + LABEL_L]),
        c_string(&area[O_SUBSYSTEM..O_SUBSYSTEM + LABEL_L]),
        c_string(&area[O_UUID..O_UUID + 40]),
    ) else {
        return Ok(None);
    };
    let Some(json) = c_string(&area[BIN_SIZE..]) else { return Ok(None) };
    let mut salt = [0u8; 64];
    salt.copy_from_slice(&area[O_SALT..O_SALT + 64]);
    Ok(Some(Copy { hdr_size, seqid: u64_at(&area, O_SEQID), label, subsystem, uuid, csum_alg, salt, json }))
}

impl Header {
    /// The header of `disk`: both copies read, the newer valid one taken (4.5).
    pub fn read(disk: &mut dyn Disk) -> Result<Header> {
        let size = disk.size()?;
        let primary = read_copy(disk, 0, &MAGIC_1ST, size)?;
        let secondary = match &primary {
            Some(p) => read_copy(disk, p.hdr_size, &MAGIC_2ND, size)?,
            None => {
                let mut found = None;
                for off in SIZES {
                    if let Some(c) = read_copy(disk, off, &MAGIC_2ND, size)? {
                        if c.hdr_size == off {
                            found = Some(c);
                            break;
                        }
                    }
                }
                found
            }
        };
        let fresh = || -> Result<[u8; 64]> {
            // a copy made anew gets a salt of its own (2.1)
            let mut salt = [0u8; 64];
            phai_sys::random::fill(&mut salt)?;
            Ok(salt)
        };
        let (best, salts, needs_repair) = match (primary, secondary) {
            (None, None) => {
                let mut magic = [0u8; 6];
                if size >= 6 {
                    disk.read_at(0, &mut magic)?;
                }
                return Err(if magic == MAGIC_1ST { Error::Corrupt("neither copy of the header is valid".into()) } else { Error::NotLuks });
            }
            (Some(p), None) => {
                let salts = [p.salt, fresh()?];
                (p, salts, true)
            }
            (None, Some(s)) => {
                let salts = [fresh()?, s.salt];
                (s, salts, true)
            }
            (Some(p), Some(s)) => {
                let salts = [p.salt, s.salt];
                if s.seqid > p.seqid {
                    (s, salts, true)
                } else {
                    let same = s.seqid == p.seqid && s.json == p.json && s.uuid == p.uuid && s.label == p.label && s.subsystem == p.subsystem;
                    (p, salts, !same)
                }
            }
        };
        Ok(Header {
            hdr_size: best.hdr_size,
            seqid: best.seqid,
            label: best.label,
            subsystem: best.subsystem,
            uuid: best.uuid,
            csum_alg: best.csum_alg,
            salts,
            json: best.json,
            needs_repair,
        })
    }

    /// One copy's bytes: binary header and JSON area, checksummed.
    pub fn copy_bytes(&self, which: usize) -> Result<Vec<u8>> {
        let alg = Hash::from_name(&self.csum_alg).ok_or_else(|| Error::Unsupported(format!("checksum {}", self.csum_alg)))?;
        if !SIZES.contains(&self.hdr_size) {
            return Err(Error::Corrupt(format!("header size {}", self.hdr_size)));
        }
        if self.json.len() + 1 > self.hdr_size as usize - BIN_SIZE || self.json.as_bytes().contains(&0) {
            return Err(Error::NoSpace);
        }
        let mut a = vec![0u8; self.hdr_size as usize];
        a[..6].copy_from_slice(if which == 0 { &MAGIC_1ST } else { &MAGIC_2ND });
        a[O_VERSION..O_VERSION + 2].copy_from_slice(&2u16.to_be_bytes());
        a[O_HDR_SIZE..O_HDR_SIZE + 8].copy_from_slice(&self.hdr_size.to_be_bytes());
        a[O_SEQID..O_SEQID + 8].copy_from_slice(&self.seqid.to_be_bytes());
        put_c_string(&mut a[O_LABEL..O_LABEL + LABEL_L], &self.label)?;
        put_c_string(&mut a[O_CSUM_ALG..O_CSUM_ALG + 32], &self.csum_alg)?;
        a[O_SALT..O_SALT + 64].copy_from_slice(&self.salts[which]);
        put_c_string(&mut a[O_UUID..O_UUID + 40], &self.uuid)?;
        put_c_string(&mut a[O_SUBSYSTEM..O_SUBSYSTEM + LABEL_L], &self.subsystem)?;
        let offset = if which == 0 { 0 } else { self.hdr_size };
        a[O_HDR_OFFSET..O_HDR_OFFSET + 8].copy_from_slice(&offset.to_be_bytes());
        a[BIN_SIZE..BIN_SIZE + self.json.len()].copy_from_slice(self.json.as_bytes());
        let c = checksum(alg, &a);
        a[O_CSUM..O_CSUM + c.len()].copy_from_slice(&c);
        Ok(a)
    }

    /// Both copies written with `seqid` one higher: the primary, synced, then the secondary,
    /// synced, so at every moment one valid copy holds either the old or the new metadata.
    pub fn write(&mut self, disk: &mut dyn Disk) -> Result<()> {
        self.seqid += 1;
        let p = self.copy_bytes(0)?;
        let s = self.copy_bytes(1)?;
        disk.write_at(0, &p)?;
        disk.sync()?;
        disk.write_at(self.hdr_size, &s)?;
        disk.sync()?;
        self.needs_repair = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Header {
        Header {
            hdr_size: 16384,
            seqid: 7,
            label: "phai".into(),
            subsystem: String::new(),
            uuid: "0b9f3c2e-1d5a-4c7b-9e6f-2a8d4b1c3e5f".into(),
            csum_alg: "sha256".into(),
            salts: [[1; 64], [2; 64]],
            json: r#"{"keyslots":{},"tokens":{},"segments":{},"digests":{},"config":{"json_size":"12288","keyslots_size":"16744448"}}"#.into(),
            needs_repair: false,
        }
    }

    #[test]
    fn write_then_read() {
        let mut disk = vec![0u8; 64 * 1024];
        let mut h = sample();
        h.write(&mut disk).unwrap();
        assert_eq!(&disk[..6], b"LUKS\xba\xbe");
        assert_eq!(&disk[16384..16390], b"SKUL\xba\xbe");
        let r = Header::read(&mut disk).unwrap();
        assert_eq!((r.seqid, r.uuid.as_str(), r.json.as_str(), r.needs_repair), (8, h.uuid.as_str(), h.json.as_str(), false));
        assert_eq!(r.salts, [[1; 64], [2; 64]]);
    }

    /// A damaged or torn copy: the other is used and the header asks to be repaired.
    #[test]
    fn one_copy_damaged() {
        let mut disk = vec![0u8; 64 * 1024];
        let mut h = sample();
        h.write(&mut disk).unwrap();
        for at in [10usize, 500, 5000, 16384 + 10, 16384 + 6000] {
            let mut d = disk.clone();
            d[at] ^= 0x40;
            let r = Header::read(&mut d).unwrap();
            assert_eq!(r.json, h.json, "byte {at}");
            assert!(r.needs_repair, "byte {at}");
            // the next write puts both right
            let mut r2 = r.clone();
            r2.write(&mut d).unwrap();
            assert!(!Header::read(&mut d).unwrap().needs_repair);
        }
        // the primary wiped whole: found by the secondary's offsets
        let mut d = disk.clone();
        d[..16384].fill(0);
        assert_eq!(Header::read(&mut d).unwrap().json, h.json);
        // both gone
        let mut d = disk.clone();
        d[..32768].fill(0xff);
        assert!(matches!(Header::read(&mut d), Err(Error::NotLuks)));
        let mut d = disk.clone();
        d[100] ^= 1;
        d[16384 + 100] ^= 1;
        assert!(matches!(Header::read(&mut d), Err(Error::Corrupt(_))));
    }

    /// An update cut between the two writes: the newer copy wins, whichever it is.
    #[test]
    fn newer_seqid_wins() {
        let mut disk = vec![0u8; 64 * 1024];
        let mut h = sample();
        h.write(&mut disk).unwrap();
        let mut newer = h.clone();
        newer.json = newer.json.replace("16744448", "16744449");
        newer.seqid += 1;
        // only the secondary written
        disk[16384..32768].copy_from_slice(&newer.copy_bytes(1).unwrap());
        let r = Header::read(&mut disk).unwrap();
        assert_eq!((r.seqid, r.json.contains("16744449"), r.needs_repair), (newer.seqid, true, true));
        // only the primary written
        let mut disk = vec![0u8; 64 * 1024];
        h.write(&mut disk).unwrap();
        disk[..16384].copy_from_slice(&newer.copy_bytes(0).unwrap());
        let r = Header::read(&mut disk).unwrap();
        assert_eq!((r.json.contains("16744449"), r.needs_repair), (true, true));
    }

    /// Fields that lie: a size outside Table 1, another copy's offset, a missing NUL, a
    /// device smaller than the header.
    #[test]
    fn lies_refused() {
        let h = sample();
        let mut good = h.copy_bytes(0).unwrap();
        good.resize(64 * 1024, 0);
        let fix = |d: &mut Vec<u8>| {
            let c = checksum(Hash::Sha256, &d[..16384]);
            d[O_CSUM..O_CSUM + 32].copy_from_slice(&c);
        };
        let mut d = good.clone();
        d[O_HDR_SIZE..O_HDR_SIZE + 8].copy_from_slice(&20000u64.to_be_bytes());
        assert!(Header::read(&mut d).is_err());
        let mut d = good.clone();
        d[O_HDR_OFFSET..O_HDR_OFFSET + 8].copy_from_slice(&512u64.to_be_bytes());
        fix(&mut d);
        assert!(Header::read(&mut d).is_err());
        let mut d = good.clone();
        d[O_UUID..O_UUID + 40].fill(b'a');
        fix(&mut d);
        assert!(Header::read(&mut d).is_err());
        let mut small = good[..8192].to_vec();
        assert!(Header::read(&mut small).is_err());
        let mut tiny = vec![0u8; 3];
        assert!(matches!(Header::read(&mut tiny), Err(Error::NotLuks)));
        // JSON too large for its area
        let mut big = sample();
        big.json = "x".repeat(12288);
        assert!(matches!(big.copy_bytes(0), Err(Error::NoSpace)));
    }
}
