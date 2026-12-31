//! The board's own clock where Windows keeps it: in local time, not UTC. Whether a disk has Windows, and the kernel told once so (settimeofday(2) with a
//! zone and no time: the clock is put right, and what the kernel writes back to the board stays local).
//!
//! What if: no disk, one that never answers, a table that lies: looked at for 3 s at most, nothing read past 128 partitions of a table; then UTC, as
//! before. A zone with summer time: the offset is the one at that local time. The kernel was told before: it moves nothing again.

use std::io::{Read, Seek, SeekFrom};

/// Whether a volume's first sector is Windows' own: NTFS ("NTFS    " at byte 3) or a BitLocker volume ("-FVE-FS-"). Windows keeps the hardware clock in
/// local time, so a machine with one reads its clock as local (the friend's G41, 2026-12-14: 7 hours ahead when read as UTC; the owner's
/// new PC the same, 2026-12-31).
pub fn windows_volume(sector: &[u8]) -> bool {
    sector.get(3..11).is_some_and(|s| s == b"NTFS    " || s == b"-FVE-FS-")
}

/// The block devices worth looking at for Windows: partitions and whole disks, never loops, RAM disks, CD drives, zram or device-mapper (`name` as in
/// /sys/class/block).
pub fn disk_worth_reading(name: &str) -> bool {
    !["loop", "ram", "sr", "zram", "dm-", "md", "fd", "nbd"].iter().any(|p| name.starts_with(p)) && !name.is_empty() && !name.contains('/')
}

/// Where a whole disk's partitions begin, in bytes, by the table in its first 40 KiB: GPT (UEFI 2.10 5.3, blocks of 512 or 4096), else the
/// four of an MBR. For a kernel that lists whole disks alone (Phai Kernel). No table: none.
pub fn starts(head: &[u8]) -> Vec<u64> {
    let u32_at = |at: usize| head.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let u64_at = |at: usize| Some(u64::from(u32_at(at)?) | u64::from(u32_at(at + 4)?) << 32);
    for block in [512usize, 4096] {
        if head.get(block..block + 8) != Some(b"EFI PART") {
            continue;
        }
        let (Some(table), Some(many), Some(size)) = (u64_at(block + 72), u32_at(block + 80), u32_at(block + 84)) else { continue };
        let (Ok(table), size) = (usize::try_from(table), size as usize) else { continue };
        if !(128..=4096).contains(&size) || table > 64 {
            continue;
        }
        return (0..many.min(128) as usize)
            .map_while(|i| head.get(table * block + i * size..)?.get(..48))
            .filter(|e| e[..16] != [0; 16])
            .filter_map(|e| u64::from_le_bytes(e[32..40].try_into().ok()?).checked_mul(block as u64))
            .collect();
    }
    if head.get(510..512) != Some(&[0x55, 0xAA]) {
        return Vec::new();
    }
    (0..4).filter(|i| head[446 + i * 16 + 4] != 0).filter_map(|i| u32_at(446 + i * 16 + 8)).filter(|s| *s != 0).map(|s| u64::from(s) * 512).collect()
}

/// Whether `disk` (a partition, or a whole disk with a table) has a Windows volume.
pub fn windows_on(disk: &mut (impl Read + Seek)) -> bool {
    let mut head = Vec::new();
    // a small partition is shorter than this
    if disk.by_ref().take(40 << 10).read_to_end(&mut head).is_err() {
        return false;
    }
    windows_volume(&head)
        || starts(&head).into_iter().any(|at| {
            // whole blocks, for a disk of 4096
            let mut first = [0u8; 4096];
            disk.seek(SeekFrom::Start(at)).is_ok() && disk.read_exact(&mut first).is_ok() && windows_volume(&first)
        })
}

/// Whether any disk of the machine has a Windows volume, read in a thread given 3 s in all (a dying disk that never answers must not hold the start).
pub fn windows_on_disks() -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut names: Vec<String> = std::fs::read_dir("/sys/class/block")
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.retain(|n| disk_worth_reading(n));
        names.sort();
        let found = names.iter().take(256).any(|n| std::fs::File::open(format!("/dev/{n}")).is_ok_and(|mut f| windows_on(&mut f)));
        let _ = tx.send(found);
    });
    rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or(false)
}

/// The kernel told that the board keeps local time: `zone` is the seconds this place is ahead of UTC. Its clock, begun from the board's as if that were
/// UTC, is put right by it; only the first such call after a start moves it (settimeofday(2)).
#[cfg(target_os = "linux")]
pub fn tell_local(zone: i32) -> std::io::Result<()> {
    #[repr(C)]
    struct Timezone {
        minutes_west: i32,
        dst: i32,
    }
    // The kernel is asked itself: musl's settimeofday() drops a zone that comes without a time, and answers 0 (seen in a VM, 2026-12-31).
    const SETTIMEOFDAY: std::ffi::c_long = if cfg!(target_arch = "aarch64") { 170 } else { 164 };
    // SAFETY: syscall(2) as the C library has it.
    unsafe extern "C" {
        fn syscall(number: std::ffi::c_long, ...) -> std::ffi::c_long;
    }
    let tz = Timezone { minutes_west: -zone / 60, dst: 0 };
    // SAFETY: the kernel reads one struct timezone from `tz`; no time is given.
    if unsafe { syscall(SETTIMEOFDAY, std::ptr::null::<u8>(), &raw const tz) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// This place's offset at the local time `clock` shows (seconds since 1970 as if it were UTC).
pub fn offset_here(clock: i64) -> i32 {
    let near = crate::tz::local_offset(clock);
    crate::tz::local_offset(clock - i64::from(near))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn disk(block: usize, entries: &[(u64, bool)]) -> Vec<u8> {
        let mut d = vec![0u8; 4 << 20];
        d[510..512].copy_from_slice(&[0x55, 0xAA]);
        d[block..block + 8].copy_from_slice(b"EFI PART");
        d[block + 72..block + 80].copy_from_slice(&2u64.to_le_bytes());
        d[block + 80..block + 84].copy_from_slice(&128u32.to_le_bytes());
        d[block + 84..block + 88].copy_from_slice(&128u32.to_le_bytes());
        for (i, (at, windows)) in entries.iter().enumerate() {
            let e = 2 * block + i * 128;
            d[e] = 1;
            d[e + 32..e + 40].copy_from_slice(&at.to_le_bytes());
            if *windows {
                d[*at as usize * block + 3..][..8].copy_from_slice(b"NTFS    ");
            }
        }
        d
    }

    #[test]
    fn windows_is_found_on_a_whole_disk() {
        for block in [512, 4096] {
            assert!(windows_on(&mut Cursor::new(disk(block, &[(100, false), (200, false), (300, true)]))));
            assert!(!windows_on(&mut Cursor::new(disk(block, &[(100, false), (200, false)]))));
        }
        // an MBR's second partition; a volume with no table; one whose table points past the disk's end
        let mut mbr = vec![0u8; 1 << 20];
        mbr[510..512].copy_from_slice(&[0x55, 0xAA]);
        mbr[462 + 4] = 7;
        mbr[462 + 8..462 + 12].copy_from_slice(&64u32.to_le_bytes());
        assert!(!windows_on(&mut Cursor::new(mbr.clone())));
        mbr[64 * 512 + 3..][..8].copy_from_slice(b"-FVE-FS-");
        assert!(windows_on(&mut Cursor::new(mbr)));
        assert!(windows_on(&mut Cursor::new(b"\xEB\x52\x90NTFS    ".repeat(600))));
        assert!(!windows_on(&mut Cursor::new(disk(512, &[(u64::MAX / 512, false), (u64::MAX, false)]))));
    }

    /// Any bytes at all: an answer, no panic, few places.
    #[test]
    fn a_table_that_lies_is_borne() {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for round in 0..3000 {
            let mut d = disk(if round % 2 == 0 { 512 } else { 4096 }, &[(100, false)]);
            d.truncate(40 << 10);
            for _ in 0..40 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let at = (x >> 20) as usize % if round % 3 == 0 { d.len() } else { 9000 };
                d[at] = x as u8;
            }
            d.truncate((x >> 8) as usize % (d.len() + 1));
            assert!(starts(&d).len() <= 128);
        }
    }
}
