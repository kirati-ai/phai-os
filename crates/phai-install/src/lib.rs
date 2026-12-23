//! `phai-install`: the core of Phai's installer (docs/blueprint.md 2.2, milestone ก3).
//!
//! The answers (what to install where), the plan of the disk, and the GPT that is written on
//! it. Its faces (the console now, the phone page at ก5, the Desktop's window at ด7) share
//! this core. No `unsafe`: everything here is bytes and text.

#![forbid(unsafe_code)]

pub mod answers;
pub mod efi;
pub mod gpt;
pub mod install;

use gpt::{align_up, types, Guid, Partition, BLOCK, LEGACY_BIOS_BOOTABLE};

/// The boot partition: 256 MiB of FAT32, the EFI System Partition on a UEFI machine and `/boot`
/// for both (syslinux reads it on a BIOS machine through the "Legacy BIOS Bootable" bit).
pub const BOOT_MIB: u64 = 256;
/// The smallest disk the installer takes: the boot partition, the system, room to work.
///
/// 8 GB, as disks are sold: a fresh Desktop's disk held 3.3 GB and a Server's 2.9 GB (QEMU, 2026-12-23), so a
/// smaller one was erased and then ran full. The README advises 16 GB.
pub const MIN_DISK_BYTES: u64 = 8_000_000_000;

/// Why a disk cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    TooSmall { bytes: u64 },
    NotWholeBlocks,
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::TooSmall { bytes } => write!(f, "the disk is {} MiB; Phai needs at least {} MiB", bytes / (1024 * 1024), MIN_DISK_BYTES / (1024 * 1024)),
            PlanError::NotWholeBlocks => write!(f, "the disk's size is not a whole number of 512-byte blocks"),
        }
    }
}

/// The disk's two partitions: `phai-boot` (FAT32, 256 MiB from the first 1 MiB boundary) and
/// `phai-root` (ext4, the rest). `random` gives each GUID's 16 bytes (the disk's first).
pub fn plan(disk_bytes: u64, random: impl FnMut() -> [u8; 16]) -> Result<(Guid, Vec<Partition>), PlanError> {
    plan_with_swap(disk_bytes, 0, random)
}

/// The least the root keeps in any plan: 1 GiB (the edition's own rule for a swap,
/// `install::swap_size`, keeps far more).
pub const MIN_ROOT_BYTES: u64 = 1024 * 1024 * 1024;

/// [`plan`] with a third partition, `phai-swap` (Linux swap), of `swap_bytes` (rounded up to whole
/// MiB; 0: none) at the disk's end, after the root: the boot and the root keep their numbers (1
/// and 2) and places, so everything that names them is the same with a swap or without. A swap
/// that would leave the root less than [`MIN_ROOT_BYTES`] is refused (`TooSmall`), never shrunk.
pub fn plan_with_swap(disk_bytes: u64, swap_bytes: u64, mut random: impl FnMut() -> [u8; 16]) -> Result<(Guid, Vec<Partition>), PlanError> {
    if !disk_bytes.is_multiple_of(BLOCK) {
        return Err(PlanError::NotWholeBlocks);
    }
    if disk_bytes < MIN_DISK_BYTES {
        return Err(PlanError::TooSmall { bytes: disk_bytes });
    }
    let blocks = disk_bytes / BLOCK;
    let (first, last) = gpt::usable(blocks).ok_or(PlanError::TooSmall { bytes: disk_bytes })?;
    let disk = Guid::from_random(random());
    let boot_first = align_up(first);
    let boot_last = boot_first + BOOT_MIB * 1024 * 1024 / BLOCK - 1;
    let root_first = align_up(boot_last + 1);
    // The root ends on a 1 MiB boundary too, as the last whole MiB before the backup table.
    let end_last = (last + 1) / gpt::ALIGN * gpt::ALIGN - 1;
    // the swap in whole MiB, so the root ends on a MiB boundary too
    let swap_blocks = swap_bytes.div_ceil(gpt::ALIGN * BLOCK) * gpt::ALIGN;
    let root_last = end_last.checked_sub(swap_blocks).filter(|r| *r >= root_first && (r - root_first + 1) * BLOCK >= MIN_ROOT_BYTES).ok_or(PlanError::TooSmall { bytes: disk_bytes })?;
    let guid = |t: &str| Guid::parse(t).expect("a constant GUID");
    let mut parts = vec![
        Partition { type_guid: guid(types::EFI_SYSTEM), unique_guid: Guid::from_random(random()), first_lba: boot_first, last_lba: boot_last, attributes: LEGACY_BIOS_BOOTABLE, name: "phai-boot".into() },
        Partition { type_guid: guid(types::LINUX_FS), unique_guid: Guid::from_random(random()), first_lba: root_first, last_lba: root_last, attributes: 0, name: "phai-root".into() },
    ];
    if swap_blocks > 0 {
        parts.push(Partition { type_guid: guid(types::LINUX_SWAP), unique_guid: Guid::from_random(random()), first_lba: root_last + 1, last_lba: end_last, attributes: 0, name: "phai-swap".into() });
    }
    Ok((disk, parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter() -> impl FnMut() -> [u8; 16] {
        let mut n = 0u8;
        move || {
            n += 1;
            [n; 16]
        }
    }

    #[test]
    fn the_plan_of_a_16_gib_disk() {
        let bytes = 16 * 1024 * 1024 * 1024u64;
        let (disk, p) = plan(bytes, counter()).unwrap();
        assert_eq!(disk, Guid::from_random([1; 16]));
        assert_eq!((p[0].first_lba, p[0].last_lba), (2048, 2048 + 524_288 - 1), "256 MiB from 1 MiB");
        assert_eq!(p[1].first_lba, 2048 + 524_288);
        assert_eq!((p[1].last_lba + 1) % 2048, 0, "the root ends on a MiB boundary");
        assert!(p[1].last_lba <= bytes / 512 - 34, "before the backup table");
        assert_eq!(p[1].last_lba, bytes / 512 - 2048 - 1, "the last whole MiB before it");
        assert!(gpt::write(bytes / 512, disk, &p, &[]).is_ok(), "the plan is a table that can be written");
    }

    /// A 4 GiB swap on a 20 GiB disk (the QEMU Desktop's): the third partition, at the end, whole
    /// MiB, right after the root; the boot and the root where they are without one.
    #[test]
    fn the_plan_with_a_swap() {
        let bytes = 20 * 1024 * 1024 * 1024u64;
        let gib = 1024 * 1024 * 1024u64;
        let (_, plain) = plan(bytes, counter()).unwrap();
        let (disk, p) = plan_with_swap(bytes, 4 * gib, counter()).unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].first_lba, p[0].last_lba, p[1].first_lba), (plain[0].first_lba, plain[0].last_lba, plain[1].first_lba), "boot and root start where they did");
        assert_eq!(p[2].name, "phai-swap");
        assert_eq!(p[2].type_guid.to_text(), types::LINUX_SWAP);
        assert_eq!(p[2].unique_guid, Guid::from_random([4; 16]), "its own GUID, after the others");
        assert_eq!(p[2].last_lba, plain[1].last_lba, "the swap ends where the root did: the last whole MiB");
        assert_eq!((p[2].last_lba - p[2].first_lba + 1) * BLOCK, 4 * gib);
        assert_eq!(p[1].last_lba + 1, p[2].first_lba, "the root ends right before it");
        assert_eq!(p[2].first_lba % gpt::ALIGN, 0);
        assert_eq!((p[1].last_lba + 1 - p[1].first_lba) * BLOCK + 4 * gib, (plain[1].last_lba + 1 - plain[1].first_lba) * BLOCK);
        assert!(gpt::write(bytes / 512, disk, &p, &[]).is_ok(), "a table that can be written");
        // a size that is not whole MiB is rounded up
        let (_, q) = plan_with_swap(bytes, 4 * gib + 1, counter()).unwrap();
        assert_eq!((q[2].last_lba - q[2].first_lba + 1) * BLOCK, 4 * gib + 1024 * 1024);
        // a swap that leaves the root under 1 GiB: refused, not shrunk
        assert_eq!(plan_with_swap(MIN_DISK_BYTES, 7 * gib, counter()), Err(PlanError::TooSmall { bytes: MIN_DISK_BYTES }));
        assert_eq!(plan_with_swap(bytes, bytes, counter()), Err(PlanError::TooSmall { bytes }));
        assert_eq!(plan_with_swap(bytes, 0, counter()).unwrap().1, plain, "0: as plan");
    }

    #[test]
    fn disks_too_small_or_odd() {
        assert_eq!(plan(MIN_DISK_BYTES - 512, counter()), Err(PlanError::TooSmall { bytes: MIN_DISK_BYTES - 512 }));
        assert!(plan(MIN_DISK_BYTES, counter()).is_ok());
        assert_eq!(plan(MIN_DISK_BYTES + 1, counter()), Err(PlanError::NotWholeBlocks));
        assert_eq!(PlanError::TooSmall { bytes: 1024 * 1024 * 1024 }.to_string(), "the disk is 1024 MiB; Phai needs at least 7629 MiB");
    }
}
