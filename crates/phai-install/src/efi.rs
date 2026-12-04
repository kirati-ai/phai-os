//! Booting a UEFI machine with no boot loader (blueprint 2.8, ร5): the Linux kernel is itself a
//! UEFI program (its EFI stub), so the firmware is given a boot entry that starts it from the
//! boot partition with its command line, initrd= included.
//!
//! The entry is an EFI_LOAD_OPTION (UEFI 2.10, 3.1.3) in the variable Boot#### of the global
//! variable GUID, and its number goes first in BootOrder (3.3). Its device path is a Hard Drive
//! node (10.3.5.1) and a File Path node (10.3.5.4), ended (10.3.1). Linux shows the variables as
//! files in efivarfs: four bytes of attributes, then the data.

use std::io;

/// EFI_GLOBAL_VARIABLE, as efivarfs spells it in file names.
pub const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
pub const EFIVARS: &str = "/sys/firmware/efi/efivars";
/// NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS.
pub const ATTRS: u32 = 0x7;
const LOAD_OPTION_ACTIVE: u32 = 0x1;

/// The partition the kernel is on, as the Hard Drive device path names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Partition {
    /// 1-based.
    pub number: u32,
    pub start: u64,
    pub size: u64,
    /// The GPT entry's unique partition GUID, in its on-disk byte order.
    pub guid: [u8; 16],
}

fn ucs2(s: &str) -> Vec<u8> {
    let mut b: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    b.extend_from_slice(&[0, 0]);
    b
}

/// The device path: Hard Drive (type 4, sub-type 1), File Path (4, 4), End Entire (0x7F, 0xFF).
pub fn device_path(p: &Partition, file: &str) -> Vec<u8> {
    let mut d = vec![4u8, 1, 42, 0];
    d.extend_from_slice(&p.number.to_le_bytes());
    d.extend_from_slice(&p.start.to_le_bytes());
    d.extend_from_slice(&p.size.to_le_bytes());
    d.extend_from_slice(&p.guid);
    d.push(0x02); // MBRType: GPT
    d.push(0x02); // SignatureType: GUID
    let path = ucs2(file);
    d.extend_from_slice(&[4, 4]);
    d.extend_from_slice(&((4 + path.len()) as u16).to_le_bytes());
    d.extend_from_slice(&path);
    d.extend_from_slice(&[0x7F, 0xFF, 4, 0]);
    d
}

/// The EFI_LOAD_OPTION: attributes, the device path's length, the description, the path, and
/// the kernel's command line as the optional data (UCS-2, which the EFI stub reads).
pub fn load_option(description: &str, p: &Partition, file: &str, cmdline: &str) -> Vec<u8> {
    let path = device_path(p, file);
    let mut b = Vec::new();
    b.extend_from_slice(&LOAD_OPTION_ACTIVE.to_le_bytes());
    b.extend_from_slice(&(path.len() as u16).to_le_bytes());
    b.extend_from_slice(&ucs2(description));
    b.extend_from_slice(&path);
    let mut cmd: Vec<u8> = cmdline.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    cmd.extend_from_slice(&[0, 0]);
    b.extend_from_slice(&cmd);
    b
}

/// The description of an EFI_LOAD_OPTION (after attributes and the path length), for finding
/// an entry this installer made before.
pub fn description_of(option: &[u8]) -> Option<String> {
    let words: Vec<u16> = option.get(6..)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|w| *w != 0).collect();
    String::from_utf16(&words).ok()
}

/// The kernel's command line on a UEFI machine: the initrds the EFI stub loads from the same
/// partition (paths with backslashes, from its root), then the system's own arguments.
pub fn cmdline(initrds: &[&str], args: &str) -> String {
    let mut s: Vec<String> = initrds.iter().map(|i| format!("initrd={}", i.replace('/', "\\"))).collect();
    s.push(args.to_string());
    s.join(" ")
}

/// Reads a GPT partition entry's unique GUID from the disk (UEFI 2.10, 5.3: the header at LBA 1
/// gives where the entries are and how big each is).
pub fn gpt_unique_guid(disk: &[u8], number: u32) -> Option<[u8; 16]> {
    let h = disk.get(512..1024)?;
    if &h[0..8] != b"EFI PART" {
        return None;
    }
    let entries_lba = u64::from_le_bytes(h[72..80].try_into().ok()?);
    let size = u32::from_le_bytes(h[84..88].try_into().ok()?) as u64;
    let at = (entries_lba * 512 + (number as u64 - 1) * size) as usize;
    disk.get(at + 16..at + 32)?.try_into().ok()
}

/// BootOrder with `n` last and nowhere else (a way in that is not the default).
pub fn boot_order_last(old: &[u8], n: u16) -> Vec<u8> {
    let mut order: Vec<u16> = old.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).filter(|x| *x != n).collect();
    order.push(n);
    order.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// BootOrder with `n` first and nowhere else.
pub fn boot_order_with(old: &[u8], n: u16) -> Vec<u8> {
    let mut order = vec![n];
    order.extend(old.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).filter(|x| *x != n));
    order.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    /// efivarfs marks variables immutable so a stray `rm` cannot brick a machine; this lifts
    /// the mark from one variable before it is written (chattr(1), BusyBox's; this crate has
    /// no unsafe code for the ioctl).
    fn mutable(path: &str) {
        if std::path::Path::new(path).exists() {
            let _ = std::process::Command::new("chattr").args(["-i", path]).status();
        }
    }

    fn var(name: &str) -> String {
        format!("{EFIVARS}/{name}-{GLOBAL}")
    }

    fn write_var(name: &str, data: &[u8]) -> io::Result<()> {
        let path = var(name);
        mutable(&path);
        let mut b = ATTRS.to_le_bytes().to_vec();
        b.extend_from_slice(data);
        // efivarfs takes a variable in one write.
        std::fs::write(&path, b)
    }

    fn read_var(name: &str) -> Option<Vec<u8>> {
        std::fs::read(var(name)).ok().map(|b| b[4.min(b.len())..].to_vec())
    }

    /// Writes the boot entry, first in BootOrder or (`first` false) last. An entry with the same
    /// description (an earlier install) is used again; otherwise the first free Boot#### number.
    pub fn add_entry(description: &str, option: &[u8], first: bool) -> io::Result<u16> {
        // Alpine does not mount efivarfs by itself; the module may not be loaded either.
        if std::fs::read_dir(EFIVARS).map(|mut d| d.next().is_none()).unwrap_or(true) {
            let _ = std::process::Command::new("modprobe").arg("efivarfs").status();
            let _ = std::process::Command::new("mount").args(["-t", "efivarfs", "efivarfs", EFIVARS]).status();
        }
        let mut used = Vec::new();
        let mut same = None;
        for e in std::fs::read_dir(EFIVARS)?.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(hex) = name.strip_prefix("Boot").and_then(|r| r.strip_suffix(&format!("-{GLOBAL}"))) else { continue };
            let Ok(n) = u16::from_str_radix(hex, 16) else { continue };
            if hex.len() != 4 {
                continue;
            }
            used.push(n);
            if read_var(&format!("Boot{hex}")).as_deref().and_then(description_of).as_deref() == Some(description) {
                same = Some(n);
            }
        }
        let n = same.unwrap_or_else(|| (0..=u16::MAX).find(|x| !used.contains(x)).unwrap_or(0x7F00));
        write_var(&format!("Boot{n:04X}"), option)?;
        let order = read_var("BootOrder").unwrap_or_default();
        write_var("BootOrder", &if first { boot_order_with(&order, n) } else { boot_order_last(&order, n) })?;
        Ok(n)
    }

    /// The machine was started by UEFI (Linux has /sys/firmware/efi then).
    pub fn booted_by_uefi() -> bool {
        std::path::Path::new("/sys/firmware/efi").exists()
    }

    /// What the Hard Drive node needs about the partition `dev` (e.g. /dev/sda1) on `disk`.
    pub fn partition_of(disk: &str, dev: &str) -> io::Result<Partition> {
        let name = dev.rsplit('/').next().unwrap_or(dev);
        let sys = |w: &str| -> io::Result<u64> {
            std::fs::read_to_string(format!("/sys/class/block/{name}/{w}"))?.trim().parse().map_err(|_| io::Error::other(format!("{name}/{w}")))
        };
        let number = sys("partition")? as u32;
        let mut head = vec![0u8; 34 * 512];
        use std::io::Read;
        std::fs::File::open(disk)?.read_exact(&mut head)?;
        let guid = gpt_unique_guid(&head, number).ok_or_else(|| io::Error::other(format!("{disk}: no GPT entry {number}")))?;
        // /sys gives sizes in 512-byte sectors; the device path wants the disk's own blocks.
        let lbs: u64 = std::fs::read_to_string(format!("/sys/class/block/{}/queue/logical_block_size", disk.rsplit('/').next().unwrap_or(disk)))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(512);
        Ok(Partition { number, start: sys("start")? * 512 / lbs, size: sys("size")? * 512 / lbs, guid })
    }
}

#[cfg(target_os = "linux")]
pub use linux::{add_entry, booted_by_uefi, partition_of};

#[cfg(not(target_os = "linux"))]
pub fn add_entry(_: &str, _: &[u8], _: bool) -> io::Result<u16> {
    Err(io::Error::other("UEFI variables are written on Linux"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part() -> Partition {
        Partition { number: 1, start: 2048, size: 524288, guid: [0xAB; 16] }
    }

    #[test]
    fn the_device_path_is_laid_out_as_uefi_10_3() {
        let d = device_path(&part(), "\\vmlinuz-lts");
        // Hard Drive: type 4, sub-type 1, length 42.
        assert_eq!(&d[0..4], &[4, 1, 42, 0]);
        assert_eq!(u32::from_le_bytes(d[4..8].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(d[8..16].try_into().unwrap()), 2048);
        assert_eq!(u64::from_le_bytes(d[16..24].try_into().unwrap()), 524288);
        assert_eq!(&d[24..40], &[0xAB; 16]);
        assert_eq!(&d[40..42], &[2, 2]);
        // File Path: "\vmlinuz-lts" in UCS-2 with its NUL: 13 characters, 26 bytes, plus 4.
        assert_eq!(&d[42..46], &[4, 4, 30, 0]);
        assert_eq!(&d[46..48], &[b'\\', 0]);
        // End Entire.
        assert_eq!(&d[d.len() - 4..], &[0x7F, 0xFF, 4, 0]);
        assert_eq!(d.len(), 42 + 30 + 4);
    }

    #[test]
    fn a_load_option_carries_the_command_line() {
        let cmd = cmdline(&["/amd-ucode.img", "/intel-ucode.img", "/initramfs-lts"], "root=LABEL=phai-root quiet");
        assert_eq!(cmd, "initrd=\\amd-ucode.img initrd=\\intel-ucode.img initrd=\\initramfs-lts root=LABEL=phai-root quiet");
        let o = load_option("Phai Server", &part(), "\\vmlinuz-lts", &cmd);
        assert_eq!(u32::from_le_bytes(o[0..4].try_into().unwrap()), 1); // active
        let path_len = u16::from_le_bytes([o[4], o[5]]) as usize;
        assert_eq!(path_len, 76);
        assert_eq!(description_of(&o).as_deref(), Some("Phai Server"));
        let desc_end = 6 + ("Phai Server".len() + 1) * 2;
        let opt = &o[desc_end + path_len..];
        let words: Vec<u16> = opt.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|w| *w != 0).collect();
        assert_eq!(String::from_utf16(&words).unwrap(), cmd);
    }

    #[test]
    fn boot_order_last_keeps_the_default() {
        let old: Vec<u8> = [3u16, 0].iter().flat_map(|x| x.to_le_bytes()).collect();
        assert_eq!(boot_order_last(&old, 3), [0u16, 3].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
        assert_eq!(boot_order_last(&old, 7), [3u16, 0, 7].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
    }

    #[test]
    fn boot_order_puts_ours_first_once() {
        let old: Vec<u8> = [0u16, 3, 1].iter().flat_map(|x| x.to_le_bytes()).collect();
        assert_eq!(boot_order_with(&old, 3), [3u16, 0, 1].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
        assert_eq!(boot_order_with(&[], 5), vec![5, 0]);
    }

    #[test]
    fn the_unique_guid_comes_from_the_gpt_entry() {
        let mut disk = vec![0u8; 34 * 512];
        disk[512..520].copy_from_slice(b"EFI PART");
        disk[512 + 72..512 + 80].copy_from_slice(&2u64.to_le_bytes());
        disk[512 + 84..512 + 88].copy_from_slice(&128u32.to_le_bytes());
        disk[1024 + 128 + 16..1024 + 128 + 32].copy_from_slice(&[9; 16]); // entry 2
        assert_eq!(gpt_unique_guid(&disk, 2), Some([9; 16]));
        assert_eq!(gpt_unique_guid(&[0; 2048], 1), None);
    }
}
