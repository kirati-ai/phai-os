//! The boot region (section 3): twelve sectors, twice.

use crate::{BlockDevice, Error, Result, u16_at, u32_at, u64_at};
use alloc::vec;

pub const VOLUME_DIRTY: u16 = 2;
/// Where VolumeFlags is in the first sector.
pub const FLAGS_AT: usize = 106;

/// Where everything of the volume is (3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Bytes of a sector and of a cluster.
    pub sector: u32,
    pub cluster: u32,
    /// Bytes from the volume's start to the first FAT, and its length.
    pub fat: u64,
    pub fat_len: u64,
    pub fats: u8,
    /// Bytes to cluster 2, and how many clusters there are.
    pub heap: u64,
    pub clusters: u32,
    pub root: u32,
    pub flags: u16,
    pub volume: u64,
    pub serial: u32,
}

/// 3.4: over the first eleven sectors, but VolumeFlags and PercentInUse.
pub fn checksum(b: &[u8]) -> u32 {
    let mut c = 0u32;
    for (i, &x) in b.iter().enumerate() {
        if !matches!(i, 106 | 107 | 112) {
            c = c.rotate_right(1).wrapping_add(u32::from(x));
        }
    }
    c
}

impl Geometry {
    pub fn parse(b: &[u8], device: u64) -> Result<Geometry> {
        let no = |why| Err(Error::NotExfat(why));
        if b.len() < 512 || &b[3..11] != b"EXFAT   " {
            return no("the name in its boot sector");
        }
        if b[510..512] != [0x55, 0xAA] || b[11..64].iter().any(|&x| x != 0) {
            return no("its boot sector's fixed bytes");
        }
        if b[105] != 1 {
            return no("its revision");
        }
        let (s, c) = (u32::from(b[108]), u32::from(b[109]));
        if !(9..=12).contains(&s) || c > 25 - s {
            return no("its sector or cluster size");
        }
        let fats = b[110];
        if !matches!(fats, 1 | 2) {
            return no("its number of FATs");
        }
        let volume = u64_at(b, 72);
        let (fat, fat_len, heap) = (u64::from(u32_at(b, 80)), u64::from(u32_at(b, 84)), u64::from(u32_at(b, 88)));
        let (clusters, root) = (u32_at(b, 92), u32_at(b, 96));
        if volume == 0 || volume > device >> s {
            return no("its length: more than the disk has");
        }
        if fat < 24 || fat_len << s < (u64::from(clusters) + 2) * 4 || heap < fat + fat_len * u64::from(fats) {
            return no("the place of its FAT");
        }
        if clusters == 0 || clusters > 0xFFFF_FFF5 || heap + (u64::from(clusters) << c) > volume {
            return no("its count of clusters");
        }
        if root < 2 || root - 2 >= clusters {
            return no("the place of its root folder");
        }
        Ok(Geometry {
            sector: 1 << s,
            cluster: 1 << (s + c),
            fat: fat << s,
            fat_len: fat_len << s,
            fats,
            heap: heap << s,
            clusters,
            root,
            flags: u16_at(b, FLAGS_AT),
            volume: volume << s,
            serial: u32_at(b, 100),
        })
    }

    /// The volume on `d`, and whether its main boot region is whole (false: the backup's was used).
    pub fn read(d: &mut impl BlockDevice) -> Result<(Geometry, bool)> {
        let size = d.size();
        // The sector's size is in the sector itself: every size there is, the main region first.
        let mut why = Error::NotExfat("no exFAT here");
        for main in [true, false] {
            for shift in 9..=12u32 {
                let s = 1usize << shift;
                let mut b = vec![0u8; s * 12];
                let at = if main { 0 } else { b.len() as u64 };
                if at + b.len() as u64 > size {
                    continue;
                }
                d.read(at, &mut b)?;
                if u32::from(b[108]) != shift {
                    continue;
                }
                let g = match Geometry::parse(&b, size) {
                    Ok(g) => g,
                    Err(e) => {
                        why = if main { e } else { why };
                        continue;
                    }
                };
                let sum = checksum(&b[..s * 11]);
                if b[s * 11..].chunks_exact(4).all(|c| u32_at(c, 0) == sum) {
                    return Ok((g, main));
                }
                why = Error::NotExfat("the checksum of its boot region");
            }
        }
        Err(why)
    }

    /// Bytes from the volume's start to a cluster that is one.
    pub fn place(&self, cluster: u32) -> u64 {
        self.heap + u64::from(cluster - 2) * u64::from(self.cluster)
    }

    pub fn is_cluster(&self, c: u32) -> bool {
        c >= 2 && c - 2 < self.clusters
    }

    /// Clusters that `bytes` take.
    pub fn span(&self, bytes: u64) -> u64 {
        bytes.div_ceil(u64::from(self.cluster))
    }
}
