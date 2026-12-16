//! The swap of a machine whose root is encrypted (docs/disk-encryption.md ข4): mapped through
//! dm-crypt with a key made anew from the kernel's random each boot and kept nowhere, so what
//! memory put there is unreadable once the machine is off. The partition's first page (its own
//! swap header, by whose UUID the boot finds it) stays as it is; the mapping starts after it and
//! gets a swap header of its own. No hibernation with it (the image could not be read back),
//! which the initramfs already refuses with an encrypted root.

/// Where the mapping lies in a partition of `size` bytes whose first `page` bytes are kept, in
/// 512-byte sectors: (offset, length), the length whole pages; None when too small for a swap
/// (10 pages, as the kernel wants) or the page is not a power of two from 4 KiB to 64 KiB.
pub fn area(size: u64, page: u64) -> Option<(u64, u64)> {
    if !page.is_power_of_two() || !(4096..=65536).contains(&page) {
        return None;
    }
    let pages = size.checked_sub(page)? / page;
    (pages >= 10).then_some((page / 512, pages * page / 512))
}

/// The table line for it (aes-xts-plain64, IVs from 0 over the mapping).
pub fn target(key: &crate::Secret, device: &str, size: u64, page: u64) -> Option<(crate::dm::Target, crate::Secret)> {
    let (offset, length) = area(size, page)?;
    let p = crate::dm::Crypt { cipher: "aes-xts-plain64", key, iv_offset: 0, device, offset, sector_size: 512, allow_discards: false }.params();
    Some((crate::dm::Target { start: 0, length, kind: "crypt".into() }, p))
}

/// The partition `dev` (/dev/NAME) mapped as /dev/mapper/`name` with a new random key; its
/// size in bytes, and whether it is new (false: mapped already, by an earlier step of this
/// boot, and in use). The key leaves this process only into the kernel, and is wiped here.
#[cfg(target_os = "linux")]
pub fn map(dev: &str, name: &str, page: u64) -> crate::Result<(String, u64, bool)> {
    use crate::dm::sys;
    use crate::Disk;
    let size = std::fs::File::open(dev)?.size()?;
    let key = crate::Secret::random(64)?;
    let devnum = sys::dev_of(dev)?;
    let t = target(&key, &devnum, size, page).ok_or_else(|| crate::Error::Unsupported(format!("{dev}: {size} bytes is too small for a swap")))?;
    drop(key);
    let bytes = t.0.length * 512;
    if sys::status(name)?.is_some() {
        return Ok((format!("/dev/mapper/{name}"), bytes, false));
    }
    // a plain mapping, named as cryptsetup names one (no LUKS header behind it)
    let (_, minor) = sys::create(name, &format!("CRYPT-PLAIN-{name}"))?;
    if let Err(e) = sys::load(name, &[t], true, false).and_then(|_| sys::resume(name)) {
        let _ = sys::remove(name);
        return Err(crate::Error::Io(e));
    }
    sys::link_node(name, minor)?;
    Ok((format!("/dev/mapper/{name}"), bytes, true))
}

/// How long a swap's header is: the page whose last 10 bytes are "SWAPSPACE2" (4, 8, 16 or 64 KiB,
/// as the machine that made it); None when `head` (its first 64 KiB) has none.
pub fn header_page(head: &[u8]) -> Option<u64> {
    [4096usize, 8192, 16384, 65536].into_iter().find(|p| head.get(p - 10..*p) == Some(&b"SWAPSPACE2"[..])).map(|p| p as u64)
}

/// The mark that a swap still holds what was written to it before the root was encrypted: phai-init
/// wipes it through its new mapping at the next boot, then takes the mark away.
pub const WIPE_MARK: &str = "/var/lib/phai-luks/swap-wipe";

/// `dev` written over with zeros from byte `from` to its end, synced: what was in it is gone.
/// The disk is asked to do it itself first (BLKZEROOUT: WRITE ZEROES on SSDs and virtual disks,
/// the kernel writing zeros where it cannot; a 256 MiB swap took 28 s written through dm-crypt
/// instead), then by writing zeros 4 MiB at a time.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub fn wipe(dev: &str, from: u64) -> std::io::Result<u64> {
    use crate::Disk;
    use std::io::{Seek, SeekFrom, Write};
    use std::os::fd::AsRawFd;
    extern "C" {
        fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
    }
    const BLKZEROOUT: u64 = 0x127F; // _IO(0x12, 127)
    let mut f = std::fs::OpenOptions::new().write(true).open(dev)?;
    let size = f.size().map_err(std::io::Error::other)?;
    // whole 512-byte sectors (the ioctl's unit); the odd tail, if any, by hand below
    let end = size / 512 * 512;
    if from % 512 == 0 && end > from {
        let mut range = [from, end - from];
        // SAFETY: BLKZEROOUT reads two u64 (start, length) from a buffer that lives for the call
        if unsafe { ioctl(f.as_raw_fd(), BLKZEROOUT, range.as_mut_ptr() as *mut u8) } == 0 {
            if end < size {
                f.seek(SeekFrom::Start(end))?;
                f.write_all(&vec![0u8; (size - end) as usize])?;
            }
            f.sync_all()?;
            return Ok(size - from);
        }
    }
    let zeros = vec![0u8; 4 << 20];
    f.seek(SeekFrom::Start(from))?;
    let mut at = from;
    while at < size {
        let n = (size - at).min(zeros.len() as u64) as usize;
        f.write_all(&zeros[..n])?;
        at += n as u64;
    }
    f.sync_all()?;
    Ok(at.saturating_sub(from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swaps_place_after_its_own_header() {
        assert_eq!(area(8 << 30, 4096), Some((8, ((8u64 << 30) - 4096) / 512)));
        // a size not of whole pages: the part page left out
        assert_eq!(area(4096 * 20 + 1000, 4096), Some((8, 19 * 8)));
        assert_eq!(area(64 * 1024 * 11, 65536), Some((128, 10 * 128)));
        assert_eq!(area(4096 * 10, 4096), None, "nine pages after the header");
        assert_eq!(area(100, 4096), None);
        assert_eq!(area(1 << 30, 3000), None);
        assert_eq!(area(1 << 30, 1 << 20), None);
        let key = crate::Secret::new(vec![0xAB; 64]);
        let (t, p) = target(&key, "8:3", 1 << 30, 4096).unwrap();
        assert_eq!((t.start, t.length, t.kind.as_str()), (0, ((1u64 << 30) - 4096) / 512, "crypt"));
        let p = String::from_utf8(p.bytes().to_vec()).unwrap();
        assert!(p.starts_with("aes-xts-plain64 abab") && p.ends_with(" 0 8:3 8"), "{p}");
        let mut h = vec![0u8; 65536];
        assert_eq!(header_page(&h), None);
        h[16384 - 10..16384].copy_from_slice(b"SWAPSPACE2");
        assert_eq!(header_page(&h), Some(16384));
        h[4086..4096].copy_from_slice(b"SWAPSPACE2");
        assert_eq!(header_page(&h), Some(4096));
        assert_eq!(header_page(&h[..100]), None);
    }
}
