//! A disk's partitions, from whichever table is its own.
//!
//! A GPT counts only behind a protective MBR, which UEFI puts in block 0 of every GPT disk (5.2.3): a tool that knows only
//! MBRs writes its table there and leaves the GPT it does not know of, on a disk whose old partitions are gone. The
//! kernel would offer them, and a write to one would destroy what is there now. Such a disk is its MBR's, or has no table.

use alloc::string::String;
use alloc::vec::Vec;

use crate::{BlockDevice, gpt, mbr};

/// One partition, in the disk's own blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub number: u32,
    pub first: u64,
    pub blocks: u64,
    /// The GPT's name for it; empty for an MBR's.
    pub name: String,
    /// The GPT's unique GUID of it, as its 16 bytes stand on the disk; an MBR's has none.
    pub guid: Option<[u8; 16]>,
}

/// What kind of table, in words for the log, and its partitions (an MBR's extended and overlapping ones left out).
pub fn read<D: BlockDevice>(dev: &mut D) -> (&'static str, Vec<Part>) {
    let gpt = gpt::read(dev);
    if let Ok(t) = &gpt
        && t.protective_mbr
    {
        let kind = match (&t.other, t.mismatch) {
            (None, false) => "GPT, both copies whole",
            (_, true) => "GPT, its two copies differ (the first is used)",
            _ => "GPT, one copy broken (the other is used)",
        };
        let parts = t.partitions.iter().map(|(i, p)| Part {
            number: i + 1,
            first: p.first_lba,
            blocks: p.last_lba - p.first_lba + 1,
            name: p.name.clone(),
            guid: Some(p.unique_guid.0).filter(|g| *g != [0; 16]),
        });
        return (kind, parts.collect());
    }
    match (mbr::read(dev), gpt) {
        (Ok(t), g) => {
            let parts = t.partitions.iter().filter(|p| !p.extended && !p.shared);
            let kind = if g.is_ok() { "MBR (a GPT left from before is not used)" } else { "MBR" };
            (kind, parts.map(|p| Part { number: p.number, first: p.first, blocks: p.blocks, name: String::new(), guid: None }).collect())
        }
        (Err(_), Ok(_)) => ("a GPT with no protective MBR: not used", Vec::new()),
        (Err(_), Err(_)) => ("no partition table", Vec::new()),
    }
}
