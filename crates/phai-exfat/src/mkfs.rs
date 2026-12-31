//! A new, empty volume: for the tests, and for whoever makes a stick anew.

use crate::boot::checksum;
use crate::entry::{BITMAP, LABEL, SIZE, UPCASE};
use crate::{BlockDevice, Error, Result, upcase};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, Default)]
pub struct MkfsOptions<'a> {
    pub label: &'a str,
    pub serial: u32,
    /// Bytes; 0: by the volume's size.
    pub cluster: u32,
    /// Sectors before the volume on its disk.
    pub hidden: u64,
}

/// A volume of sectors of 512 bytes over the whole of `d`.
pub fn mkfs(d: &mut impl BlockDevice, o: &MkfsOptions<'_>) -> Result<()> {
    let sectors = d.size() / 512;
    let size = sectors * 512;
    // The sizes Windows chooses: 4 KiB to 256 MiB, 32 KiB to 32 GiB, 128 KiB above.
    let cluster = match o.cluster {
        0 if size <= 256 << 20 => 4096,
        0 if size <= 32 << 30 => 32 << 10,
        0 => 128 << 10,
        c => c,
    };
    if !cluster.is_power_of_two() || !(512..=32 << 20).contains(&cluster) || size < 1 << 20 {
        return Err(Error::Invalid);
    }
    let one = u64::from(cluster / 512);
    let fat = 128u64;
    let fat_len = ((sectors / one + 2) * 4).div_ceil(512).next_multiple_of(8);
    let heap = (fat + fat_len).next_multiple_of(one.max(8));
    let clusters = (sectors.saturating_sub(heap) / one).min(0xFFFF_FFF5) as u32;
    let table = upcase::packed();
    let bits = u64::from(clusters).div_ceil(8);
    let span = |b: u64| b.div_ceil(u64::from(cluster)) as u32;
    let (n_bits, n_table) = (span(bits), span(table.len() as u64));
    let used = n_bits + n_table + 1;
    if clusters <= used {
        return Err(Error::NoSpace);
    }
    let place = |c: u32| (heap + u64::from(c - 2) * one) * 512;
    let root = 2 + n_bits + n_table;
    let mut write = |at: u64, b: &[u8]| -> Result<()> {
        let mut b = b.to_vec();
        b.resize(b.len().next_multiple_of(512), 0);
        d.write(at, &b).map_err(Error::from)
    };
    // The FAT: its two first words, then the three chains.
    let zeros = vec![0u8; 65536];
    let mut at = fat * 512;
    while at < (fat + fat_len) * 512 {
        let k = zeros.len().min(((fat + fat_len) * 512 - at) as usize);
        write(at, &zeros[..k])?;
        at += k as u64;
    }
    let mut words = vec![0xFFFF_FFF8u32, 0xFFFF_FFFF];
    for (first, n) in [(2, n_bits), (2 + n_bits, n_table), (root, 1)] {
        words.extend((0..n).map(|i| if i + 1 == n { 0xFFFF_FFFF } else { first + i + 1 }));
    }
    write(fat * 512, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>())?;
    // The bitmap by pieces: it may be megabytes.
    let mut left = bits;
    let mut from = 0u64;
    while left > 0 {
        let k = left.min(65536) as usize;
        let b: Vec<u8> = (0..k as u64).map(|i| ((0..8u64).filter(|b| (from + i) * 8 + b < u64::from(used)).map(|b| 1u16 << b).sum::<u16>()) as u8).collect();
        write(place(2) + from, &b)?;
        (from, left) = (from + k as u64, left - k as u64);
    }
    write(place(2 + n_bits), &table)?;
    let mut r = vec![0u8; cluster as usize];
    let label: Vec<u16> = o.label.encode_utf16().take(11).collect();
    r[0] = if label.is_empty() { LABEL & 0x7F } else { LABEL };
    r[1] = label.len() as u8;
    for (i, u) in label.iter().enumerate() {
        r[2 + i * 2..4 + i * 2].copy_from_slice(&u.to_le_bytes());
    }
    let mut put = |n: usize, kind: u8, first: u32, len: u64| {
        let e = &mut r[n * SIZE..(n + 1) * SIZE];
        e[0] = kind;
        e[20..24].copy_from_slice(&first.to_le_bytes());
        e[24..32].copy_from_slice(&len.to_le_bytes());
    };
    put(1, BITMAP, 2, bits);
    put(2, UPCASE, 2 + n_bits, table.len() as u64);
    r[2 * SIZE + 4..2 * SIZE + 8].copy_from_slice(&upcase::checksum(&table).to_le_bytes());
    write(place(root), &r)?;
    // The boot region, last: until it is there, there is no volume.
    let mut b = vec![0u8; 512 * 12];
    b[..3].copy_from_slice(&[0xEB, 0x76, 0x90]);
    b[3..11].copy_from_slice(b"EXFAT   ");
    b[64..72].copy_from_slice(&o.hidden.to_le_bytes());
    b[72..80].copy_from_slice(&sectors.to_le_bytes());
    for (i, v) in [fat as u32, fat_len as u32, heap as u32, clusters, root, o.serial].iter().enumerate() {
        b[80 + i * 4..84 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    b[105] = 1;
    b[108] = 9;
    b[109] = (cluster / 512).trailing_zeros() as u8;
    b[110] = 1;
    b[111] = 0x80;
    b[112] = 0xFF;
    b[120..510].fill(0xF4);
    b[510..512].copy_from_slice(&[0x55, 0xAA]);
    for s in 1..9 {
        b[s * 512 + 508..s * 512 + 512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    }
    let sum = checksum(&b[..512 * 11]).to_le_bytes();
    b[512 * 11..].chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&sum));
    write(512 * 12, &b)?;
    d.flush()?;
    d.write(0, &b)?;
    d.flush()?;
    Ok(())
}
