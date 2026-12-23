//! The MBR's partition table read from a device: what most USB sticks and older disks carry. The first sector's layout
//! is in the UEFI specification (2.10, 5.2.1). Logical partitions have no standard; what fdisk programs write is a
//! chain of sectors of the same layout inside an extended partition: the first entry is a partition, counted from
//! that sector, the next one the following sector, counted from the extended partition's start.
//!
//! All numbers are in the device's own blocks. Nothing here is ever past the device, whatever the disk says: such an
//! entry is left out and named in [`Table::skipped`]. Partitions may lie over one another (a hybrid CD image written to a
//! stick does that on purpose), so that is told, not refused: [`Partition::shared`]. Whoever mounts to write asks it.
//!
//! A disk with an 0xEE entry belongs to [`crate::gpt`]: [`ReadError::Protective`].

use crate::{BlockDevice, Error};
use alloc::vec;
use alloc::vec::Vec;

/// The most sectors of one disk's chains that are followed.
pub const MAX_LOGICAL: usize = 128;
/// The first number of a logical partition, whatever the first four are.
const FIRST_LOGICAL: u32 = 5;
const TABLE: usize = 446;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Partition {
    /// 1 to 4 by its place in the first sector; logical ones from 5 in the chain's order, as Linux numbers them.
    pub number: u32,
    /// The type byte (0x0C FAT32, 0x83 Linux, 0x82 swap, 0xEF an EFI system partition...).
    pub kind: u8,
    pub active: bool,
    pub first: u64,
    /// Never 0.
    pub blocks: u64,
    /// Holds the logical partitions and is no place for a file system.
    pub extended: bool,
    /// Some of its blocks are also another partition's, or hold a partition table.
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The disk's 32-bit signature; 0 is none.
    pub signature: u32,
    /// By number.
    pub partitions: Vec<Partition>,
    /// Numbers of entries that reach past the disk, or past the extended partition they are in.
    pub skipped: Vec<u32>,
    /// A chain ended wrongly: unreadable, unsigned, leading out of its partition, back into itself or on without
    /// end. The partitions before that are there.
    pub chain_broken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// A block size this format has no meaning for, or no blocks.
    Device,
    Read(Error),
    /// No table: no signature, or the sector is a file system's own.
    NoTable,
    /// The disk has a GPT.
    Protective,
}

struct Entry {
    active: bool,
    kind: u8,
    start: u64,
    blocks: u64,
}

impl Entry {
    fn used(&self) -> bool {
        self.kind != 0 && self.blocks != 0
    }

    fn extended(&self) -> bool {
        matches!(self.kind, 0x05 | 0x0F | 0x85)
    }
}

fn word(b: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]))
}

fn entries(sector: &[u8]) -> [Entry; 4] {
    core::array::from_fn(|i| {
        let e = &sector[TABLE + 16 * i..][..16];
        Entry { active: e[0] == 0x80, kind: e[4], start: word(e, 8), blocks: word(e, 12) }
    })
}

fn signed(sector: &[u8]) -> bool {
    sector[510..512] == [0x55, 0xAA]
}

/// A disk without partitions starts with its file system, whose first sector has the same signature at its end.
fn file_system(sector: &[u8]) -> bool {
    let jump = sector[0] == 0xEB || sector[0] == 0xE9;
    jump && (&sector[54..57] == b"FAT" || &sector[82..87] == b"FAT32" || &sector[3..11] == b"EXFAT   " || &sector[3..11] == b"NTFS    ")
}

/// Reads the table and the chains of its extended partitions. At most `1 + MAX_LOGICAL` blocks are read.
pub fn read<D: BlockDevice>(dev: &mut D) -> Result<Table, ReadError> {
    let (bs, blocks) = (dev.block_size(), dev.blocks());
    if bs < 512 || !bs.is_power_of_two() || blocks == 0 {
        return Err(ReadError::Device);
    }
    let mut sector = vec![0u8; bs];
    dev.read(0, &mut sector).map_err(ReadError::Read)?;
    if !signed(&sector) || file_system(&sector) || (0..4).any(|i| sector[TABLE + 16 * i] & 0x7F != 0) {
        return Err(ReadError::NoTable);
    }
    let first = entries(&sector);
    if first.iter().any(|e| e.kind == 0xEE) {
        return Err(ReadError::Protective);
    }
    let mut t = Table { signature: word(&sector, 440) as u32, partitions: Vec::new(), skipped: Vec::new(), chain_broken: false };
    // Where tables are: no partition's own blocks.
    let mut tables = vec![0u64];
    for (number, e) in (1..).zip(&first).filter(|(_, e)| e.used()) {
        t.take(number, e, 0, (0, blocks));
    }
    let mut next = FIRST_LOGICAL;
    let extended: Vec<(u64, u64)> = t.partitions.iter().filter(|p| p.extended).map(|p| (p.first, p.first + p.blocks)).collect();
    for room in extended {
        let mut at = room.0;
        loop {
            // The count of all tables bounds this, and the search in it.
            if tables.len() > MAX_LOGICAL || tables.contains(&at) || dev.read(at, &mut sector).is_err() || !signed(&sector) {
                t.chain_broken = true;
                break;
            }
            tables.push(at);
            let chain = entries(&sector);
            for e in chain[..2].iter().filter(|e| e.used() && !e.extended()) {
                t.take(next, e, at, room);
                next += 1;
            }
            let Some(link) = chain.iter().find(|e| e.used() && e.extended()) else { break };
            at = room.0 + link.start;
            if at >= room.1 {
                t.chain_broken = true;
                break;
            }
        }
    }
    t.mark_shared(&tables);
    Ok(t)
}

impl Table {
    /// Adds an entry counted from `base`, whole inside `room` (from, to), or its number to those left out.
    fn take(&mut self, number: u32, e: &Entry, base: u64, room: (u64, u64)) {
        let first = base + e.start;
        if first < room.0 || first + e.blocks > room.1 {
            self.skipped.push(number);
            return;
        }
        self.partitions.push(Partition {
            number,
            kind: e.kind,
            active: e.active,
            first,
            blocks: e.blocks,
            extended: e.extended(),
            shared: false,
        });
    }

    /// In the order of their starts, each is compared with the one that reaches furthest so far.
    fn mark_shared(&mut self, tables: &[u64]) {
        let mut all: Vec<(u64, u64, Option<usize>)> = tables.iter().map(|&b| (b, b + 1, None)).collect();
        // An extended partition holds its logical ones; its own extent is not asked for.
        all.extend(self.partitions.iter().enumerate().filter(|(_, p)| !p.extended).map(|(i, p)| (p.first, p.first + p.blocks, Some(i))));
        phai_slots::sort_in_place(&mut all, |a, b| a < b);
        let mut furthest: Option<(u64, Option<usize>)> = None;
        for (from, to, who) in all {
            if let Some((end, other)) = furthest.filter(|f| from < f.0) {
                for i in [who, other].into_iter().flatten() {
                    self.partitions[i].shared = true;
                }
                if to <= end {
                    continue;
                }
            }
            furthest = Some((to, who));
        }
    }
}
