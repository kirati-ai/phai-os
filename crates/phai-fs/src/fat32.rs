//! FAT32, built on `phai_fat::mkfs` (Microsoft's FAT specification v1.03).

use crate::{Device, size, write_at};
use std::io::{self, SeekFrom};

pub const SECTOR: u64 = phai_fat::BLOCK_SIZE as u64;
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
    phai_fat::mkfs::sectors_per_cluster(sectors)
}

/// The FAT's size in sectors, by the computation of 3.5 (it may be a sector more than needed,
/// never less).
pub fn fat_sectors(sectors: u64, spc: u8) -> u32 {
    phai_fat::mkfs::fat_sectors(sectors, 32, 0, spc, 2, true)
}

const NO_NAME: &[u8; 11] = b"NO NAME    ";

/// The name as FAT keeps it: 11 bytes, capitals. A name with no letter FAT can take (all Thai) is FAT's own word for a
/// disk without a name: eleven spaces would show as a disk whose name is blank.
fn label11(label: &str) -> [u8; 11] {
    let mut l = [b' '; 11];
    for (i, c) in label
        .bytes()
        .filter(|c| c.is_ascii_graphic() && !b"\"*+,./:;<=>?[\\]|".contains(c))
        .take(11)
        .enumerate()
    {
        l[i] = c.to_ascii_uppercase();
    }
    if l == [b' '; 11] { *NO_NAME } else { l }
}

#[cfg(test)]
mod label_tests {
    use super::{NO_NAME, label11};

    #[test]
    fn a_name_fat_cannot_take_is_no_name() {
        for n in ["", "ไผ่", "ข้อมูล ๑", "   ", "*?/"] {
            assert_eq!(&label11(n), NO_NAME, "{n:?}");
        }
        assert_eq!(&label11("ไผ่ usb-1"), b"USB-1      ");
        assert_eq!(&label11("abcdefghijklmn"), b"ABCDEFGHIJK");
    }
}

struct FatDev<'a> {
    inner: &'a mut dyn Device,
    blocks: u64,
    last_err: Option<io::Error>,
}

impl FatDev<'_> {
    fn map_err(&mut self, e: io::Error) -> phai_fat::IoError {
        self.last_err = Some(e);
        phai_fat::IoError
    }
}

impl phai_fat::BlockDevice for FatDev<'_> {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), phai_fat::IoError> {
        self.inner.seek(SeekFrom::Start(lba * SECTOR)).map_err(|e| self.map_err(e))?;
        self.inner.read_exact(buf).map_err(|e| self.map_err(e))
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), phai_fat::IoError> {
        self.inner.seek(SeekFrom::Start(lba * SECTOR)).map_err(|e| self.map_err(e))?;
        self.inner.write_all(buf).map_err(|e| self.map_err(e))
    }
    fn flush(&mut self) -> Result<(), phai_fat::IoError> {
        self.inner.flush().map_err(|e| self.map_err(e))
    }
}

/// Makes FAT32 on the whole of `d` using `phai_fat::mkfs`.
pub fn make(d: &mut dyn Device, o: &Options) -> io::Result<Made> {
    let bytes = size(d)?;
    let blocks = bytes / SECTOR;
    let mut dev = FatDev { inner: d, blocks, last_err: None };
    let opts = phai_fat::mkfs::MkfsOptions {
        fat_type: Some(phai_fat::FatType::Fat32),
        bytes_per_sector: SECTOR as u32,
        sectors_per_cluster: None,
        fats: 2,
        root_entries: 0,
        label: "",
        hidden: o.hidden,
        volume_id: o.volume_id,
    };
    let g = match phai_fat::mkfs::mkfs(&mut dev, &opts) {
        Ok(g) => g,
        Err(e) => {
            return Err(dev.last_err.take().unwrap_or_else(|| io::Error::other(format!("{e:?}"))));
        }
    };
    // Write the runtime label into the primary/backup boot sectors and root directory entry.
    // (`phai_fat::mkfs::MkfsOptions.label` is `&'static str`.)
    if !o.label.is_empty() {
        let label = label11(&o.label);
        write_at(dev.inner, 71, &label)?;
        write_at(dev.inner, 6 * SECTOR + 71, &label)?;
        // a disk without a name has no name's entry in its root, as mkfs.fat leaves it
        if label != *NO_NAME {
            let mut vol = [0u8; 32];
            vol[0..11].copy_from_slice(&label);
            vol[11] = 0x08;
            write_at(dev.inner, u64::from(g.first_data_sector) * SECTOR, &vol)?;
        }
        dev.inner.flush()?;
    }
    Ok(Made {
        sectors: g.total_sectors,
        sectors_per_cluster: g.sectors_per_cluster as u8,
        fat_sectors: g.fat_sectors,
        clusters: g.clusters,
    })
}
