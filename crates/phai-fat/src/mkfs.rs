//! Making a FAT volume. Lifted from phai-fs's `fat32.rs` (Phai's mkfs for the EFI partition, checked there
//! with fsck.vfat) and made no_std over a [`BlockDevice`]: its table of sectors per cluster (3.5), its FAT
//! size computation (3.5), its label rules, its boot sector and BPB (3.1, 3.3), its FSInfo (5) and backup
//! sectors at 6 and 7, and its first FAT entries (4) are the same bytes; added here are FAT12 and FAT16,
//! sector sizes past 512, a chosen cluster size and number of FATs (so the tests can make every kind), and
//! a FAT size checked against the clusters it must number.
//!
//! Nothing is written before what will be is known to be a volume [`Geometry::parse`] takes, and the boot sector is written last,
//! after a flush: a cut in the middle leaves no volume, never a broken one.

use crate::{BLOCK_SIZE, BlockDevice, Error, FatType, Geometry, Result};

/// What to make.
#[derive(Debug, Clone)]
pub struct MkfsOptions {
    /// `None`: FAT32 (the EFI system partition's kind). A kind the size cannot give is [`Error::Invalid`].
    pub fat_type: Option<FatType>,
    /// 512, 1024, 2048 or 4096.
    pub bytes_per_sector: u32,
    /// `None`: FAT32 by the table of 3.5; FAT12/16 the smallest that keeps the count in range.
    pub sectors_per_cluster: Option<u8>,
    pub fats: u8,
    /// Slots of FAT12/16's fixed root directory; made to fill its sectors, as 3.1 asks.
    pub root_entries: u16,
    /// Up to 11 characters (6.1's name rules; others are left out); empty, or with none of them, for none.
    pub label: &'static str,
    /// The partition's first sector on its disk (BPB_HiddSec).
    pub hidden: u32,
    pub volume_id: u32,
}

impl Default for MkfsOptions {
    fn default() -> Self {
        MkfsOptions {
            fat_type: None,
            bytes_per_sector: 512,
            sectors_per_cluster: None,
            fats: 2,
            root_entries: 512,
            label: "",
            hidden: 0,
            volume_id: 0x5048_4149,
        }
    }
}

/// Sectors per cluster for FAT32 by volume size (512-byte sectors): the table of 3.5 ("DskTableFAT32").
pub fn sectors_per_cluster(sectors: u64) -> Option<u8> {
    Some(match sectors {
        0..=66_600 => return None,
        66_601..=532_480 => 1,
        532_481..=16_777_216 => 8,
        16_777_217..=33_554_432 => 16,
        33_554_433..=67_108_864 => 32,
        _ => 64,
    })
}

/// The FAT's size in sectors by the computation of 3.5 (FAT16 and FAT32; it may be a sector more than
/// needed, never less).
pub fn fat_sectors(sectors: u64, reserved: u32, root_dir_sectors: u32, spc: u8, fats: u8, fat32: bool) -> u32 {
    let tmp1 = sectors.saturating_sub(u64::from(reserved) + u64::from(root_dir_sectors));
    let mut tmp2 = 256 * u64::from(spc) + u64::from(fats);
    if fat32 {
        tmp2 /= 2;
    }
    tmp1.div_ceil(tmp2) as u32
}

fn label11(label: &str) -> [u8; 11] {
    let mut l = [b' '; 11];
    for (i, c) in label.bytes().filter(|c| c.is_ascii_graphic() && !b"\"*+,./:;<=>?[\\]|".contains(c)).take(11).enumerate() {
        l[i] = c.to_ascii_uppercase();
    }
    l
}

fn put16(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 2].copy_from_slice(&(v as u16).to_le_bytes());
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

fn kind(clusters: u64) -> FatType {
    if clusters < 4085 {
        FatType::Fat12
    } else if clusters < 65525 {
        FatType::Fat16
    } else {
        FatType::Fat32
    }
}

/// Make a FAT volume on the whole of `d`; its geometry, as [`Geometry::parse`] reads it back.
pub fn mkfs<D: BlockDevice>(d: &mut D, o: &MkfsOptions) -> Result<Geometry> {
    let bps = o.bytes_per_sector;
    if !matches!(bps, 512 | 1024 | 2048 | 4096) || o.fats == 0 || o.fats > 4 {
        return Err(Error::Invalid);
    }
    let spb = u64::from(bps) / BLOCK_SIZE as u64;
    let total = (d.blocks() / spb).min(u64::from(u32::MAX));
    let want = o.fat_type.unwrap_or(FatType::Fat32);
    let fat32 = want == FatType::Fat32;
    let reserved: u32 = if fat32 { 32 } else { 1 };
    let slots = bps / 32;
    let root_entries = if fat32 { 0 } else { u32::from(o.root_entries.max(16)).div_ceil(slots).min(65535 / slots) * slots };
    let rds = (root_entries * 32).div_ceil(bps);
    let fats = u32::from(o.fats);
    let candidates: &[u8] = &[1, 2, 4, 8, 16, 32, 64, 128];
    let mut chosen = None;
    for &spc in candidates {
        let spc = match o.sectors_per_cluster {
            Some(s) => s,
            None if fat32 && bps == 512 => sectors_per_cluster(total).ok_or(Error::Invalid)?,
            None => spc,
        };
        if spc == 0 || !spc.is_power_of_two() || u32::from(spc) * bps > 65536 {
            return Err(Error::Invalid);
        }
        // The computation of 3.5 is for sectors of 512 bytes; for others the smallest is found below.
        let mut fsz = if want == FatType::Fat12 || bps != 512 { 1 } else { fat_sectors(total, reserved, rds, spc, o.fats, fat32).max(1) };
        // Grow the FAT until it numbers every cluster it leaves room for.
        let clusters = loop {
            let meta = u64::from(reserved) + u64::from(fats) * u64::from(fsz) + u64::from(rds);
            if meta >= total {
                return Err(Error::Invalid);
            }
            let clusters = (total - meta) / u64::from(spc);
            let entry_bytes = match kind(clusters) {
                FatType::Fat12 => (clusters + 2) * 3 / 2 + 1,
                FatType::Fat16 => (clusters + 2) * 2,
                FatType::Fat32 => (clusters + 2) * 4,
            };
            let need = entry_bytes.div_ceil(u64::from(bps)) as u32;
            if need <= fsz {
                break clusters;
            }
            fsz = need;
        };
        if kind(clusters) == want {
            chosen.get_or_insert((spc, fsz, clusters));
            // Not within 16 clusters of another kind when there is a choice: others count them slightly wrong (3.5).
            if clusters.abs_diff(4085) >= 16 && clusters.abs_diff(65525) >= 16 {
                chosen = Some((spc, fsz, clusters));
                break;
            }
        }
        if o.sectors_per_cluster.is_some() || (fat32 && bps == 512) {
            break;
        }
    }
    let Some((spc, fsz, clusters)) = chosen else { return Err(Error::Invalid) };
    let data_start = u64::from(reserved) + u64::from(fats) * u64::from(fsz) + u64::from(rds);
    let label = label11(o.label);
    let labelled = label != [b' '; 11];
    let media = 0xF8u8;

    // The boot sector and BPB (3.1, 3.3).
    let mut bs = alloc::vec![0u8; bps as usize];
    bs[0..3].copy_from_slice(if fat32 { &[0xEB, 0x58, 0x90] } else { &[0xEB, 0x3C, 0x90] });
    bs[3..11].copy_from_slice(b"PHAI    ");
    put16(&mut bs, 11, bps);
    bs[13] = spc;
    put16(&mut bs, 14, reserved);
    bs[16] = o.fats;
    put16(&mut bs, 17, root_entries);
    bs[21] = media;
    put16(&mut bs, 24, 63);
    put16(&mut bs, 26, 255);
    put32(&mut bs, 28, o.hidden);
    let total32 = total as u32;
    if !fat32 && total32 < 0x10000 {
        put16(&mut bs, 19, total32);
    } else {
        put32(&mut bs, 32, total32);
    }
    let sig_at = if fat32 {
        put32(&mut bs, 36, fsz);
        put32(&mut bs, 44, 2); // BPB_RootClus
        put16(&mut bs, 48, 1); // BPB_FSInfo
        put16(&mut bs, 50, 6); // BPB_BkBootSec
        bs[64] = 0x80;
        bs[82..90].copy_from_slice(b"FAT32   ");
        66
    } else {
        put16(&mut bs, 22, fsz);
        bs[36] = 0x80;
        bs[54..62].copy_from_slice(if want == FatType::Fat12 { b"FAT12   " } else { b"FAT16   " });
        38
    };
    bs[sig_at] = 0x29;
    put32(&mut bs, sig_at + 1, o.volume_id);
    bs[sig_at + 5..sig_at + 16].copy_from_slice(if labelled { &label } else { b"NO NAME    " });
    // A machine that boots this partition by mistake is told so and halted (int 18h).
    let code = if fat32 { 90 } else { 62 };
    bs[code] = 0xCD;
    bs[code + 1] = 0x18;
    bs[510] = 0x55;
    bs[511] = 0xAA;

    let mut b = [0u8; BLOCK_SIZE];
    b.copy_from_slice(&bs[..BLOCK_SIZE]);
    let geometry = Geometry::parse(&b, d.blocks())?;

    let sector = |s: u64| s * spb;
    // The reserved area, every FAT, the fixed root and FAT32's root cluster start as zeros.
    let root_clusters = if fat32 { u64::from(spc) } else { 0 };
    // What was there before goes first, for good: its boot sector, and FAT32's second one, which a mount looks at too.
    // One at a time: what holds the second one of one size of sectors is another volume's FAT.
    for at in [0, 6, 12, 24, 48] {
        if at < d.blocks() {
            d.write_zeros(at, 1)?;
            d.flush()?;
        }
    }
    d.write_zeros(0, sector(u64::from(reserved)))?;
    d.write_zeros(sector(u64::from(reserved)), sector(data_start + root_clusters - u64::from(reserved)))?;
    if fat32 {
        // FSInfo (5): free clusters known (all but the root directory's), next free from 3.
        let mut fsi = alloc::vec![0u8; bps as usize];
        put32(&mut fsi, 0, 0x4161_5252);
        put32(&mut fsi, 484, 0x6141_7272);
        put32(&mut fsi, 488, (clusters - 1) as u32);
        put32(&mut fsi, 492, 3);
        put32(&mut fsi, 508, 0xAA55_0000);
        let mut third = alloc::vec![0u8; bps as usize];
        third[510] = 0x55;
        third[511] = 0xAA;
        d.write(sector(1), &fsi)?;
        d.write(sector(2), &third)?;
        d.write(sector(7), &fsi)?;
        d.write(sector(8), &third)?;
    }
    // The FATs' first entries (4): FAT[0] the media byte, FAT[1] end of chain with the clean-shutdown and
    // no-error bits set, FAT32's FAT[2] the root directory's one cluster, ended.
    let mut head = alloc::vec![0u8; bps as usize];
    match want {
        FatType::Fat12 => head[..3].copy_from_slice(&[media, 0xFF, 0xFF]),
        FatType::Fat16 => head[..4].copy_from_slice(&[media, 0xFF, 0xFF, 0xFF]),
        FatType::Fat32 => {
            put32(&mut head, 0, 0x0FFF_FF00 | u32::from(media));
            put32(&mut head, 4, 0x0FFF_FFFF);
            put32(&mut head, 8, 0x0FFF_FFFF);
        }
    }
    for f in 0..u64::from(fats) {
        d.write(sector(u64::from(reserved) + f * u64::from(fsz)), &head)?;
    }
    // The root directory: the volume label entry (6: ATTR_VOLUME_ID).
    if labelled {
        let mut root = alloc::vec![0u8; bps as usize];
        root[0..11].copy_from_slice(&label);
        root[11] = 0x08;
        let at = if fat32 { data_start } else { u64::from(reserved) + u64::from(fats) * u64::from(fsz) };
        d.write(sector(at), &root)?;
    }
    d.flush()?;
    if fat32 {
        d.write(sector(6), &bs)?;
    }
    d.write(sector(0), &bs)?;
    d.flush()?;
    if d.write_failed() {
        return Err(Error::Io);
    }
    Ok(geometry)
}
