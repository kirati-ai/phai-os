//! The boot sector and its BIOS Parameter Block (the specification's section 3): every field bounded, the
//! fields checked against each other, the FAT type by the count of clusters (section 3.5).

use crate::{Error, Result};

/// Which FAT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatType {
    Fat12,
    Fat16,
    Fat32,
}

/// The layout of a volume, from its boot sector, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Geometry {
    pub fat_type: FatType,
    /// 512, 1024, 2048 or 4096.
    pub bytes_per_sector: u32,
    /// A power of two, 1 to 128, at most 64 KiB a cluster.
    pub sectors_per_cluster: u32,
    pub reserved_sectors: u32,
    /// How many FATs (1 to 4).
    pub fats: u32,
    /// Sectors in one FAT.
    pub fat_sectors: u32,
    /// Slots in the fixed root directory (FAT12/16; 0 on FAT32).
    pub root_entries: u32,
    pub total_sectors: u32,
    pub first_root_sector: u32,
    pub first_data_sector: u32,
    /// Data clusters; they are numbered 2 to `clusters + 1`.
    pub clusters: u32,
    /// FAT32's root directory's first cluster (0 on FAT12/16).
    pub root_cluster: u32,
    /// FAT32's FSInfo sector, if the boot sector names one within the reserved sectors.
    pub fsinfo_sector: Option<u32>,
    /// FAT32 with mirroring off: the one FAT used.
    pub active_fat: Option<u32>,
    pub media: u8,
    pub volume_id: u32,
    pub label: [u8; 11],
}

/// The most clusters FAT32 can number: cluster 0x0FFFFFF6 is the last below the bad-cluster mark.
pub const MAX_FAT32_CLUSTERS: u32 = 0x0FFF_FFF5;

fn u16le(b: &[u8], o: usize) -> u32 {
    u32::from(u16::from_le_bytes([b[o], b[o + 1]]))
}

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

impl Geometry {
    /// Check a boot sector (its first 512 bytes) for a device of `device_blocks` blocks of 512 bytes.
    pub fn parse(b: &[u8], device_blocks: u64) -> Result<Geometry> {
        let bad = |why| Err(Error::NotFat(why));
        if b.len() < 512 {
            return bad("boot sector shorter than 512 bytes");
        }
        if b[510] != 0x55 || b[511] != 0xAA {
            return bad("no 0x55 0xAA signature at byte 510");
        }
        if !((b[0] == 0xEB && b[2] == 0x90) || b[0] == 0xE9) {
            return bad("no jump instruction at byte 0");
        }
        let bps = u16le(b, 11);
        if !matches!(bps, 512 | 1024 | 2048 | 4096) {
            return bad("bytes per sector not 512, 1024, 2048 or 4096");
        }
        let spc = u32::from(b[13]);
        if spc == 0 || !spc.is_power_of_two() {
            return bad("sectors per cluster not a power of two");
        }
        if bps * spc > 65536 {
            return bad("cluster larger than 64 KiB");
        }
        let rsvd = u16le(b, 14);
        if rsvd == 0 {
            return bad("no reserved sectors");
        }
        let fats = u32::from(b[16]);
        if fats == 0 || fats > 4 {
            return bad("number of FATs not 1 to 4");
        }
        let root_ent = u16le(b, 17);
        let tot16 = u16le(b, 19);
        let tot32 = u32le(b, 32);
        let media = b[21];
        if !(media == 0xF0 || media >= 0xF8) {
            return bad("media byte not 0xF0 or 0xF8 to 0xFF");
        }
        let fsz16 = u16le(b, 22);
        let fsz32 = u32le(b, 36);
        let tot = if tot16 != 0 {
            if tot32 != 0 && tot32 != tot16 {
                return bad("two total sector counts that differ");
            }
            tot16
        } else {
            tot32
        };
        if tot == 0 {
            return bad("no total sector count");
        }
        let fsz = if fsz16 != 0 { fsz16 } else { fsz32 };
        if fsz == 0 {
            return bad("no FAT size");
        }
        let rds = (root_ent * 32).div_ceil(bps);
        let meta = u64::from(rsvd) + u64::from(fats) * u64::from(fsz) + u64::from(rds);
        if meta >= u64::from(tot) {
            return bad("no room for data after the FATs and the root directory");
        }
        let clusters = ((u64::from(tot) - meta) / u64::from(spc)) as u32;
        if clusters == 0 {
            return bad("no data cluster");
        }
        let fat_type = if clusters < 4085 {
            FatType::Fat12
        } else if clusters < 65525 {
            FatType::Fat16
        } else {
            FatType::Fat32
        };
        if u64::from(tot) * u64::from(bps / 512) > device_blocks {
            return bad("the file system is larger than the device");
        }
        let fat_bytes = u64::from(fsz) * u64::from(bps);
        let entries = match fat_type {
            FatType::Fat12 => fat_bytes * 2 / 3,
            FatType::Fat16 => fat_bytes / 2,
            FatType::Fat32 => fat_bytes / 4,
        };
        if entries < u64::from(clusters) + 2 {
            return bad("FAT too small for the clusters");
        }
        let (root_cluster, fsinfo_sector, active_fat, sig_at) = if fat_type == FatType::Fat32 {
            if root_ent != 0 || fsz16 != 0 || tot16 != 0 {
                return bad("FAT32 by its cluster count, but laid out as FAT12/16");
            }
            if clusters > MAX_FAT32_CLUSTERS {
                return bad("more clusters than FAT32 can number");
            }
            let ext = u16le(b, 40);
            let active = if ext & 0x80 != 0 {
                let a = ext & 0xF;
                if a >= fats {
                    return bad("the active FAT is past the last FAT");
                }
                Some(a)
            } else {
                None
            };
            if u16le(b, 42) != 0 {
                return bad("FAT32 version not 0.0");
            }
            let rc = u32le(b, 44);
            if rc < 2 || rc > clusters + 1 {
                return bad("root cluster outside the volume");
            }
            let fi = u16le(b, 48);
            let fsinfo = if fi >= 1 && fi < rsvd { Some(fi) } else { None };
            (rc, fsinfo, active, 66)
        } else {
            if fsz16 == 0 || root_ent == 0 {
                return bad("FAT12/16 by its cluster count, but laid out as FAT32");
            }
            (0, None, None, 38)
        };
        let (volume_id, label) = if b[sig_at] == 0x29 {
            let mut l = [0u8; 11];
            l.copy_from_slice(&b[sig_at + 5..sig_at + 16]);
            (u32le(b, sig_at + 1), l)
        } else {
            (0, *b"NO NAME    ")
        };
        Ok(Geometry {
            fat_type,
            bytes_per_sector: bps,
            sectors_per_cluster: spc,
            reserved_sectors: rsvd,
            fats,
            fat_sectors: fsz,
            root_entries: root_ent,
            total_sectors: tot,
            first_root_sector: rsvd + fats * fsz,
            first_data_sector: (meta) as u32,
            clusters,
            root_cluster,
            fsinfo_sector,
            active_fat,
            media,
            volume_id,
            label,
        })
    }

    /// Bytes in a cluster.
    pub fn cluster_bytes(&self) -> u32 {
        self.bytes_per_sector * self.sectors_per_cluster
    }

    pub(crate) fn max_cluster(&self) -> u32 {
        self.clusters + 1
    }

    /// The first sector of cluster `c` (2 to max).
    pub(crate) fn cluster_sector(&self, c: u32) -> u64 {
        u64::from(self.first_data_sector) + u64::from(c - 2) * u64::from(self.sectors_per_cluster)
    }

    /// The value that ends a chain.
    pub(crate) fn eoc(&self) -> u32 {
        match self.fat_type {
            FatType::Fat12 => 0xFFF,
            FatType::Fat16 => 0xFFFF,
            FatType::Fat32 => 0x0FFF_FFFF,
        }
    }

    pub(crate) fn bad_mark(&self) -> u32 {
        self.eoc() - 8
    }

    /// The most clusters a directory can have (65,536 slots).
    pub(crate) fn max_dir_clusters(&self) -> u32 {
        (crate::MAX_DIR_ENTRIES * 32).div_ceil(self.cluster_bytes())
    }
}
