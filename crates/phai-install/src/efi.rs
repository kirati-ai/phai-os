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
/// Phai Kernel has no efivarfs; this is there where the firmware can stop at its setup when asked.
pub const PHAI_SETUP: &str = "/sys/firmware/phai/setup";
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

/// The command line an EFI_LOAD_OPTION carries (its optional data, UCS-2); None when it has none
/// or it is not text.
pub fn cmdline_of(option: &[u8]) -> Option<String> {
    let path_len = u16::from_le_bytes(option.get(4..6)?.try_into().ok()?) as usize;
    let desc_words = option.get(6..)?.as_chunks::<2>().0.iter().position(|c| *c == [0, 0])?;
    let data = option.get(6 + (desc_words + 1) * 2 + path_len..)?;
    let words: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|w| *w != 0).collect();
    if words.is_empty() {
        return None;
    }
    String::from_utf16(&words).ok()
}

/// The same EFI_LOAD_OPTION (attributes, description, device path kept) with `cmdline` as its
/// command line.
pub fn with_cmdline(option: &[u8], cmdline: &str) -> Option<Vec<u8>> {
    let path_len = u16::from_le_bytes(option.get(4..6)?.try_into().ok()?) as usize;
    let desc_words = option.get(6..)?.as_chunks::<2>().0.iter().position(|c| *c == [0, 0])?;
    let keep = 6 + (desc_words + 1) * 2 + path_len;
    let mut b = option.get(..keep)?.to_vec();
    b.extend(cmdline.encode_utf16().flat_map(|u| u.to_le_bytes()));
    b.extend_from_slice(&[0, 0]);
    Some(b)
}

/// `key=value`, or `key` alone for a flag (an empty value: `quiet`).
fn arg(key: &str, value: &str) -> String {
    if value.is_empty() { key.to_string() } else { format!("{key}={value}") }
}

/// `line` with the argument `key=...` set to `value` (in its place, or added at the end), or
/// taken out (`None`); an encrypted root (`luks`) is booted by Phai's initramfs only (mkinitfs's
/// cannot open it), so its entries' initramfs becomes Phai's.
pub fn set_arg(line: &str, key: &str, value: Option<&str>) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut placed = false;
    for w in line.split_whitespace() {
        if w == key || w.split_once('=').is_some_and(|(k, _)| k == key) {
            if let (Some(v), false) = (value, placed) {
                words.push(arg(key, v));
                placed = true;
            }
            continue;
        }
        words.push(w.to_string());
    }
    if let (Some(v), false) = (value, placed) {
        words.push(arg(key, v));
    }
    let mut out = words.join(" ");
    if key == "luks" && value.is_some() {
        out = out.replace("\\initramfs-lts", "\\initramfs-phai").replace("/initramfs-lts", "/initramfs-phai");
    }
    out
}

/// syslinux's extlinux.conf with `key` set (or taken out) on every APPEND line, and Phai's
/// initramfs on every INITRD line when the root is encrypted (as [`set_arg`]).
pub fn extlinux_set_arg(conf: &str, key: &str, value: Option<&str>) -> String {
    let mut out = String::with_capacity(conf.len() + 64);
    for l in conf.split_inclusive('\n') {
        let body = l.trim_end_matches(['\r', '\n']);
        let end = &l[body.len()..];
        let indent = &body[..body.len() - body.trim_start().len()];
        let t = body.trim_start();
        if let Some(args) = t.strip_prefix("APPEND ").or_else(|| (t == "APPEND").then_some("")) {
            out += &format!("{indent}APPEND {}{end}", set_arg(args, key, value));
        } else if t.starts_with("INITRD ") && key == "luks" && value.is_some() {
            out += &format!("{}{end}", body.replace("/initramfs-lts", "/initramfs-phai"));
        } else {
            out += l;
        }
    }
    out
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

/// OsIndicationsSupported's and OsIndications' bit for "stop at the firmware's own setup at the next
/// boot" (EFI_OS_INDICATIONS_BOOT_TO_FW_UI; UEFI 2.10, 8.5.4): what people call the BIOS.
pub const BOOT_TO_FW_UI: u64 = 0x1;

/// A variable of 8 bytes, little-endian; None when it is not that (a firmware's oddity).
fn indications(v: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(v.try_into().ok()?))
}

/// Whether the firmware says it can stop at its setup, from OsIndicationsSupported's data.
pub fn setup_supported(supported: Option<&[u8]>) -> bool {
    supported.and_then(indications).is_some_and(|s| s & BOOT_TO_FW_UI != 0)
}

/// OsIndications' new data: what was asked already kept, the setup asked for too.
pub fn setup_asked(now: Option<&[u8]>) -> [u8; 8] {
    (now.and_then(indications).unwrap_or(0) | BOOT_TO_FW_UI).to_le_bytes()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    /// efivarfs there to read and write: neither Alpine nor phai-init promises it is mounted, and
    /// its module may not be loaded.
    fn mount_vars() {
        if std::fs::read_dir(EFIVARS).map(|mut d| d.next().is_none()).unwrap_or(true) {
            let _ = std::process::Command::new("modprobe").arg("efivarfs").status();
            let _ = std::process::Command::new("mount").args(["-t", "efivarfs", "efivarfs", EFIVARS]).status();
        }
    }

    /// Whether a restart into the firmware's setup can be offered on this machine: started by UEFI,
    /// whose firmware says it can. Looked at once (the answer does not change while it runs).
    pub fn setup_offered() -> bool {
        static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *CAN.get_or_init(|| {
            std::path::Path::new(PHAI_SETUP).exists() || booted_by_uefi() && {
                mount_vars();
                setup_supported(read_var("OsIndicationsSupported").as_deref())
            }
        })
    }

    /// The next boot, once, stops at the firmware's setup (the firmware takes the bit away itself).
    /// Read back after it is written: a restart that would not stop there is not begun.
    pub fn setup_next() -> io::Result<()> {
        if !setup_offered() {
            return Err(io::Error::other("this machine's firmware cannot be asked for its setup"));
        }
        if std::path::Path::new(PHAI_SETUP).exists() {
            // Phai Kernel asks the firmware itself, at the next start: a file on its partition, which the updater alone writes
            let o = std::process::Command::new("/usr/local/bin/phai-update").arg("bios-next").output()?;
            return if o.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&o.stderr).trim().to_string())) };
        }
        write_var("OsIndications", &setup_asked(read_var("OsIndications").as_deref()))?;
        match read_var("OsIndications").as_deref().and_then(indications) {
            Some(v) if v & BOOT_TO_FW_UI != 0 => Ok(()),
            _ => Err(io::Error::other("the firmware did not keep OsIndications")),
        }
    }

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
        mount_vars();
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

    /// `key` set to `value` (or taken out) on the command line of every boot entry of Phai's
    /// (its kernel \\vmlinuz-lts with a root= on its line); what each became, by number.
    pub fn set_boot_arg(key: &str, value: Option<&str>) -> io::Result<Vec<(u16, String)>> {
        mount_vars();
        let mut done = Vec::new();
        let mut names: Vec<String> = std::fs::read_dir(EFIVARS)?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        for name in names {
            let Some(hex) = name.strip_prefix("Boot").and_then(|r| r.strip_suffix(&format!("-{GLOBAL}"))) else { continue };
            let Ok(n) = u16::from_str_radix(hex, 16) else { continue };
            if hex.len() != 4 {
                continue;
            }
            let Some(opt) = read_var(&format!("Boot{hex}")) else { continue };
            let Some(line) = cmdline_of(&opt) else { continue };
            let path: Vec<u16> = vmlinuz_utf16();
            // the file path's words start at an even byte (after the attributes, the length and
            // the UCS-2 description)
            let ours = opt.as_chunks::<2>().0.windows(path.len()).any(|w| w.iter().map(|c| u16::from_le_bytes(*c)).eq(path.iter().copied()));
            if !ours || !line.split_whitespace().any(|w| w.starts_with("root=")) {
                continue;
            }
            let new = set_arg(&line, key, value);
            if new != line {
                let Some(o) = with_cmdline(&opt, &new) else { continue };
                write_var(&format!("Boot{hex}"), &o)?;
            }
            done.push((n, new));
        }
        Ok(done)
    }

    fn vmlinuz_utf16() -> Vec<u16> {
        "\\vmlinuz-lts".encode_utf16().collect()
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

/// grub.cfg with `key` set (or taken out) on every `linux` line, and Phai's initramfs on every `initrd` line when the root
/// is encrypted (as [`set_arg`]).
pub fn grub_set_arg(conf: &str, key: &str, value: Option<&str>) -> String {
    let mut out = String::with_capacity(conf.len() + 64);
    for l in conf.split_inclusive('\n') {
        let body = l.trim_end_matches(['\r', '\n']);
        let end = &l[body.len()..];
        let t = body.trim_start();
        let indent = &body[..body.len() - t.len()];
        if let Some((kernel, args)) = t.strip_prefix("linux ").map(|r| r.trim_start()).map(|r| r.split_once(' ').unwrap_or((r, ""))) {
            out += &format!("{indent}linux {kernel} {}{end}", set_arg(args, key, value));
        } else if t.starts_with("initrd ") && key == "luks" && value.is_some() {
            out += &format!("{}{end}", body.replace("/initramfs-lts", "/initramfs-phai"));
        } else {
            out += l;
        }
    }
    out
}

#[cfg(target_os = "linux")]
pub use linux::{add_entry, booted_by_uefi, partition_of, set_boot_arg, setup_next, setup_offered};

#[cfg(not(target_os = "linux"))]
pub fn add_entry(_: &str, _: &[u8], _: bool) -> io::Result<u16> {
    Err(io::Error::other("UEFI variables are written on Linux"))
}

#[cfg(not(target_os = "linux"))]
pub fn setup_offered() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn setup_next() -> io::Result<()> {
    Err(io::Error::other("UEFI variables are written on Linux"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part() -> Partition {
        Partition { number: 1, start: 2048, size: 524288, guid: [0xAB; 16] }
    }

    #[test]
    fn the_firmware_s_setup_is_asked_for_and_the_rest_kept() {
        assert!(setup_supported(Some(&[1, 0, 0, 0, 0, 0, 0, 0])) && setup_supported(Some(&[0x4D, 0, 0, 0, 0, 0, 0, 0])));
        // not said, said without the bit, of another size: not offered
        for v in [None, Some(&[0x4Cu8, 0, 0, 0, 0, 0, 0, 0][..]), Some(&[][..]), Some(&[1][..]), Some(&[1, 0, 0, 0, 0, 0, 0, 0, 0][..])] {
            assert!(!setup_supported(v), "{v:?}");
        }
        assert_eq!(setup_asked(None), [1, 0, 0, 0, 0, 0, 0, 0]);
        // a capsule's bit (0x4) stays; asked twice is asked once; a broken one starts again
        assert_eq!(setup_asked(Some(&[4, 0, 0, 0, 0, 0, 0, 0x80])), [5, 0, 0, 0, 0, 0, 0, 0x80]);
        assert_eq!(setup_asked(Some(&setup_asked(None))), setup_asked(None));
        assert_eq!(setup_asked(Some(&[9, 9])), setup_asked(None));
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

    /// ข3/ข4: an entry's command line read back and changed, the rest of the entry kept; an
    /// argument put in its place or added, taken out, never twice; an encrypted root's entries
    /// booted by Phai's initramfs.
    #[test]
    fn a_boot_entrys_command_line_changed() {
        let line = cmdline(&["/amd-ucode.img", "/initramfs-lts"], "root=LABEL=phai-root quiet");
        let o = load_option("Phai Server (recovery)", &part(), "\\vmlinuz-lts", &line);
        assert_eq!(cmdline_of(&o).as_deref(), Some(line.as_str()));
        let u = "0b3f7c2e-1d4a-4f6b-9c8d-7e6f5a4b3c2d";
        let new = set_arg(&line, "luks", Some(&format!("UUID={u}")));
        assert_eq!(new, format!("initrd=\\amd-ucode.img initrd=\\initramfs-phai root=LABEL=phai-root quiet luks=UUID={u}"));
        let o2 = with_cmdline(&o, &new).unwrap();
        assert_eq!(cmdline_of(&o2).as_deref(), Some(new.as_str()));
        assert_eq!(description_of(&o2).as_deref(), Some("Phai Server (recovery)"));
        assert_eq!(&o2[..o2.len() - (new.len() + 1) * 2], &o[..o.len() - (line.len() + 1) * 2], "attributes, description and path kept");
        // again: in its place, once
        let again = set_arg(&new, "luks", Some("UUID=x"));
        assert_eq!(again.matches("luks=").count(), 1);
        assert!(again.ends_with("quiet luks=UUID=x"));
        assert_eq!(set_arg("luks=a root=b luks=c", "luks", Some("d")), "luks=d root=b");
        // out
        assert_eq!(set_arg(&new, "luks", None), "initrd=\\amd-ucode.img initrd=\\initramfs-phai root=LABEL=phai-root quiet");
        assert_eq!(set_arg("luksx=1 luks", "luks", None), "luksx=1");
        assert_eq!(set_arg("root=a", "quiet", Some("")), "root=a quiet");
        assert_eq!(cmdline_of(&load_option("x", &part(), "\\vmlinuz-lts", "")), None);
        assert_eq!(cmdline_of(&[1, 0]), None);
    }

    #[test]
    fn grub_entries_changed() {
        let conf = "set default=0\nmenuentry \"a\" {\n  linux /vmlinuz-lts root=LABEL=phai-root quiet\n  initrd /amd-ucode.img /initramfs-lts\n}\n";
        let c = grub_set_arg(conf, "luks", Some("UUID=u"));
        assert_eq!(c, "set default=0\nmenuentry \"a\" {\n  linux /vmlinuz-lts root=LABEL=phai-root quiet luks=UUID=u\n  initrd /amd-ucode.img /initramfs-phai\n}\n");
        assert_eq!(grub_set_arg(conf, "quiet", None), conf.replace(" quiet", ""));
        assert_eq!(grub_set_arg("linux /k", "a", Some("1")), "linux /k a=1");
    }

    #[test]
    fn extlinux_entries_changed() {
        let conf = "DEFAULT phai-initramfs\nLABEL phai\n  LINUX /vmlinuz-lts\n  INITRD /amd-ucode.img,/initramfs-lts\n  APPEND root=LABEL=phai-root quiet\nLABEL phai-initramfs\n  INITRD /amd-ucode.img,/initramfs-phai\n  APPEND root=LABEL=phai-root quiet luks=old\n";
        let c = extlinux_set_arg(conf, "luks", Some("UUID=u"));
        assert_eq!(c, "DEFAULT phai-initramfs\nLABEL phai\n  LINUX /vmlinuz-lts\n  INITRD /amd-ucode.img,/initramfs-phai\n  APPEND root=LABEL=phai-root quiet luks=UUID=u\nLABEL phai-initramfs\n  INITRD /amd-ucode.img,/initramfs-phai\n  APPEND root=LABEL=phai-root quiet luks=UUID=u\n");
        let back = extlinux_set_arg(&c, "luks", None);
        assert!(!back.contains("luks") && back.contains("INITRD /amd-ucode.img,/initramfs-phai"));
        assert_eq!(extlinux_set_arg("APPEND\r\n", "luks", Some("u")), "APPEND luks=u\r\n");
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
