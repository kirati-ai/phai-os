//! FAT32, as Microsoft's FAT specification (v1.03) lays it out. Section numbers are its.

use crate::{put16, put32, size, write_at, zero, Device};
use std::io;

pub const SECTOR: u64 = 512;
/// 32 reserved sectors: the boot sector, FSInfo, the backup at 6 and 7 (3.1 recommends 32).
const RESERVED: u32 = 32;
const FATS: u32 = 2;
/// "The FAT32 file system must have at least 65,525 clusters" (3.5).
pub const MIN_CLUSTERS: u64 = 65_525;

/// What to make.
#[derive(Debug, Clone)]
pub struct Options {
    /// Up to 11 characters, upper case (6.1: DIR_Name rules for the label).
    pub label: String,
    /// The partition's first sector on its disk (BPB_HiddSec, 3.1).
    pub hidden: u32,
    /// BS_VolID.
    pub volume_id: u32,
}

/// What was made.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub sectors: u32,
    pub sectors_per_cluster: u8,
    pub fat_sectors: u32,
    pub clusters: u32,
}

/// Sectors per cluster for FAT32 by volume size: the table of 3.5 ("DskTableFAT32").
pub fn sectors_per_cluster(sectors: u64) -> Option<u8> {
    Some(match sectors {
        0..=66_600 => return None, // too small for FAT32
        66_601..=532_480 => 1,     // up to 260 MB: 512 bytes
        532_481..=16_777_216 => 8, // up to 8 GB: 4 KB
        16_777_217..=33_554_432 => 16,
        33_554_433..=67_108_864 => 32,
        _ => 64, // 32 KB
    })
}

/// The FAT's size in sectors, by the computation of 3.5 (it may be a sector more than needed,
/// never less).
pub fn fat_sectors(sectors: u64, spc: u8) -> u32 {
    let tmp1 = sectors - RESERVED as u64;
    let tmp2 = (256 * spc as u64 + FATS as u64) / 2; // FAT32: divided by two
    tmp1.div_ceil(tmp2) as u32
}

fn label11(label: &str) -> [u8; 11] {
    let mut l = [b' '; 11];
    for (i, c) in label.bytes().filter(|c| c.is_ascii_graphic() && !b"\"*+,./:;<=>?[\\]|".contains(c)).take(11).enumerate() {
        l[i] = c.to_ascii_uppercase();
    }
    l
}

/// Makes FAT32 on the whole of `d`.
pub fn make(d: &mut dyn Device, o: &Options) -> io::Result<Made> {
    let bytes = size(d)?;
    let total = (bytes / SECTOR).min(u32::MAX as u64);
    let spc = sectors_per_cluster(total).ok_or_else(|| io::Error::other("too small for FAT32 (at least 33 MB)"))?;
    let fat = fat_sectors(total, spc);
    let data_start = RESERVED as u64 + FATS as u64 * fat as u64;
    let clusters = (total - data_start) / spc as u64;
    if clusters < MIN_CLUSTERS {
        return Err(io::Error::other(format!("{clusters} clusters: FAT32 needs at least {MIN_CLUSTERS}")));
    }
    // The FAT has an entry for every cluster from 2: it must not be short of them.
    debug_assert!(fat as u64 * SECTOR / 4 >= clusters + 2);
    let label = label11(&o.label);

    // The boot sector and BPB (3.1, 3.3).
    let mut bs = [0u8; 512];
    bs[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]); // jump over the BPB
    bs[3..11].copy_from_slice(b"PHAI    ");
    put16(&mut bs, 11, SECTOR as u16); // BPB_BytsPerSec
    bs[13] = spc; // BPB_SecPerClus
    put16(&mut bs, 14, RESERVED as u16); // BPB_RsvdSecCnt
    bs[16] = FATS as u8; // BPB_NumFATs
    // BPB_RootEntCnt, BPB_TotSec16 = 0 for FAT32.
    bs[21] = 0xF8; // BPB_Media: fixed
    // BPB_FATSz16 = 0.
    put16(&mut bs, 24, 63); // BPB_SecPerTrk
    put16(&mut bs, 26, 255); // BPB_NumHeads
    put32(&mut bs, 28, o.hidden); // BPB_HiddSec
    put32(&mut bs, 32, total as u32); // BPB_TotSec32
    put32(&mut bs, 36, fat); // BPB_FATSz32
    // BPB_ExtFlags 0 (both FATs mirrored), BPB_FSVer 0.0.
    put32(&mut bs, 44, 2); // BPB_RootClus
    put16(&mut bs, 48, 1); // BPB_FSInfo
    put16(&mut bs, 50, 6); // BPB_BkBootSec
    bs[64] = 0x80; // BS_DrvNum
    bs[66] = 0x29; // BS_BootSig: the next three fields are there
    put32(&mut bs, 67, o.volume_id); // BS_VolID
    bs[71..82].copy_from_slice(&label); // BS_VolLab
    bs[82..90].copy_from_slice(b"FAT32   "); // BS_FilSysType
    // A machine that boots this partition by mistake is told so and halted (int 18h).
    bs[90] = 0xCD;
    bs[91] = 0x18;
    bs[510] = 0x55;
    bs[511] = 0xAA;

    // FSInfo (5): free clusters known (all but the root directory's), next free from 3.
    let mut fsi = [0u8; 512];
    put32(&mut fsi, 0, 0x4161_5252); // FSI_LeadSig
    put32(&mut fsi, 484, 0x6141_7272); // FSI_StrucSig
    put32(&mut fsi, 488, (clusters - 1) as u32); // FSI_Free_Count
    put32(&mut fsi, 492, 3); // FSI_Nxt_Free
    put32(&mut fsi, 508, 0xAA55_0000); // FSI_TrailSig

    // The reserved area, both FATs and the root directory's cluster start as zeros.
    zero(d, 0, data_start * SECTOR + spc as u64 * SECTOR)?;
    write_at(d, 0, &bs)?;
    write_at(d, SECTOR, &fsi)?;
    // A third boot sector with the signature, as 3.1 allows for 512-byte sectors' "boot sectors 0-2".
    let mut third = [0u8; 512];
    third[510] = 0x55;
    third[511] = 0xAA;
    write_at(d, 2 * SECTOR, &third)?;
    write_at(d, 6 * SECTOR, &bs)?;
    write_at(d, 7 * SECTOR, &fsi)?;
    write_at(d, 8 * SECTOR, &third)?;

    // The FATs' first three entries (4): FAT[0] the media byte, FAT[1] end of chain with the
    // clean-shutdown and no-error bits set, FAT[2] the root directory's one cluster, ended.
    let mut head = [0u8; 12];
    put32(&mut head, 0, 0x0FFF_FFF8);
    put32(&mut head, 4, 0x0FFF_FFFF);
    put32(&mut head, 8, 0x0FFF_FFFF);
    for f in 0..FATS as u64 {
        write_at(d, (RESERVED as u64 + f * fat as u64) * SECTOR, &head)?;
    }

    // The root directory: the volume label entry (6: ATTR_VOLUME_ID).
    let mut vol = [0u8; 32];
    vol[0..11].copy_from_slice(&label);
    vol[11] = 0x08;
    write_at(d, data_start * SECTOR, &vol)?;
    d.flush()?;
    Ok(Made { sectors: total as u32, sectors_per_cluster: spc, fat_sectors: fat, clusters: clusters as u32 })
}
