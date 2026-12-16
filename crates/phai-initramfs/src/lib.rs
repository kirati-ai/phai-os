//! Phai's initramfs (docs/blueprint.md 2.8, ร3 step 3; docs/init.md): what the kernel unpacks into
//! memory at boot, and the `/init` in it that finds the root disk and hands over to phai-init.
//! In place of mkinitfs (shell and C, GPL-2.0): written from the kernel's documentation, not
//! from mkinitfs's code.
//!
//! Here, on bytes and text and tested anywhere:
//! - [`Cpio`]: the "newc" archive the kernel reads (Documentation/driver-api/early-userspace/
//!   buffer-format.rst: a 110-byte ASCII header "070701" and 13 hexadecimal fields, the name with
//!   its NUL, each padded to 4 bytes, the trailer "TRAILER!!!");
//! - [`load_order`]: the modules a list needs, from `modules.dep` (modules.dep(5): each line is a
//!   module's path and the paths it needs), dependencies first;
//! - [`Cmdline`]: what the kernel's command line says (Documentation/admin-guide/kernel-parameters:
//!   `root=`, `rootfstype=`, `init=`, `ro`/`rw`; `modules=` as Alpine's boot entries write it);
//! - [`ext4_uuid`]: a disk's UUID from its ext4 superblock (Documentation/filesystems/ext4/
//!   super.rst: at byte 1024; `s_magic` 0xEF53 at 0x38, `s_uuid` at 0x68);
//! - [`swap`]: the swap header (include/linux/swap.h) Phai's installer writes and the boot reads to
//!   find `resume=UUID=...` (Documentation/power/swsusp.rst), and a hibernation image's signature.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod swap;

/// A newc cpio archive being written.
#[derive(Default)]
pub struct Cpio {
    out: Vec<u8>,
    ino: u32,
}

/// File types in a cpio entry's mode (the stat(2) bits).
pub const DIR: u32 = 0o040000;
pub const FILE: u32 = 0o100000;
pub const CHAR: u32 = 0o020000;
pub const LINK: u32 = 0o120000;

impl Cpio {
    pub fn new() -> Cpio {
        Cpio::default()
    }

    fn entry(&mut self, name: &str, mode: u32, data: &[u8], rdev: (u32, u32)) {
        self.ino += 1;
        let name = name.trim_start_matches('/');
        // c_magic, c_ino, c_mode, c_uid, c_gid, c_nlink, c_mtime, c_filesize, c_devmajor,
        // c_devminor, c_rdevmajor, c_rdevminor, c_namesize, c_check
        let nlink = if mode & 0o170000 == DIR { 2 } else { 1 };
        let fields = [self.ino, mode, 0, 0, nlink, 0, data.len() as u32, 0, 0, rdev.0, rdev.1, name.len() as u32 + 1, 0];
        self.out.extend_from_slice(b"070701");
        for f in fields {
            self.out.extend_from_slice(format!("{f:08X}").as_bytes());
        }
        self.out.extend_from_slice(name.as_bytes());
        self.out.push(0);
        pad4(&mut self.out);
        self.out.extend_from_slice(data);
        pad4(&mut self.out);
    }

    pub fn dir(&mut self, name: &str) {
        self.entry(name, DIR | 0o755, &[], (0, 0));
    }

    pub fn file(&mut self, name: &str, perm: u32, data: &[u8]) {
        self.entry(name, FILE | (perm & 0o7777), data, (0, 0));
    }

    /// A character device (the kernel opens /dev/console before /init runs).
    pub fn char_dev(&mut self, name: &str, perm: u32, major: u32, minor: u32) {
        self.entry(name, CHAR | (perm & 0o7777), &[], (major, minor));
    }

    pub fn symlink(&mut self, name: &str, target: &str) {
        self.entry(name, LINK | 0o777, target.as_bytes(), (0, 0));
    }

    /// The archive, its trailer written.
    pub fn finish(mut self) -> Vec<u8> {
        self.ino = 0;
        self.entry("TRAILER!!!", 0, &[], (0, 0));
        self.out
    }
}

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

/// One entry read back from a newc archive: (name, mode, data, rdev major, rdev minor).
pub type Entry = (String, u32, Vec<u8>, u32, u32);

/// A newc archive read back, up to its trailer (for the tests, and `phai-initramfs list`).
pub fn read_cpio(b: &[u8]) -> Result<Vec<Entry>, String> {
    let mut at = 0;
    let mut out = Vec::new();
    loop {
        let h = b.get(at..at + 110).ok_or("short header")?;
        if &h[..6] != b"070701" {
            return Err(format!("bad magic at {at}"));
        }
        let field = |i: usize| -> Result<u32, String> {
            let s = std::str::from_utf8(&h[6 + i * 8..14 + i * 8]).map_err(|e| e.to_string())?;
            u32::from_str_radix(s, 16).map_err(|e| e.to_string())
        };
        let (mode, size, rmaj, rmin, nsize) = (field(1)?, field(6)? as usize, field(9)?, field(10)?, field(11)? as usize);
        if nsize == 0 {
            return Err("empty name".into());
        }
        let name_at = at + 110;
        let name = b.get(name_at..name_at + nsize - 1).ok_or("short name")?;
        let name = String::from_utf8_lossy(name).into_owned();
        let mut data_at = name_at + nsize;
        data_at += (4 - data_at % 4) % 4;
        let data = b.get(data_at..data_at + size).ok_or("short data")?.to_vec();
        at = data_at + size;
        at += (4 - at % 4) % 4;
        if name == "TRAILER!!!" {
            return Ok(out);
        }
        out.push((name, mode, data, rmaj, rmin));
    }
}

/// A module's name as the kernel and modprobe compare them: its file's name without `.ko` and
/// a compression suffix, `-` and `_` the same.
pub fn module_name(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    let base = base.split(".ko").next().unwrap_or(base);
    base.replace('-', "_")
}

/// The modules to load for `wanted` (names, as in `modules=`), each after what it needs, from
/// `modules.dep`'s text; names not there (built into the kernel, or not built at all) left out.
/// Paths as modules.dep gives them (relative to /lib/modules/VERSION).
pub fn load_order(modules_dep: &str, wanted: &[&str]) -> Vec<String> {
    let mut deps: std::collections::HashMap<String, (String, Vec<String>)> = std::collections::HashMap::new();
    for line in modules_dep.lines() {
        let Some((path, rest)) = line.split_once(':') else { continue };
        let path = path.trim().to_string();
        deps.insert(module_name(&path), (path, rest.split_whitespace().map(str::to_string).collect()));
    }
    let mut out: Vec<String> = Vec::new();
    fn visit(name: &str, deps: &std::collections::HashMap<String, (String, Vec<String>)>, out: &mut Vec<String>, depth: u32) {
        let Some((path, needs)) = deps.get(name) else { return };
        if out.contains(path) || depth > 64 {
            return;
        }
        for n in needs {
            visit(&module_name(n), deps, out, depth + 1);
        }
        if !out.contains(path) {
            out.push(path.clone());
        }
    }
    for w in wanted {
        visit(&w.replace('-', "_"), &deps, &mut out, 0);
    }
    out
}

/// Which disk is the root, as the command line names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Root {
    Uuid([u8; 16]),
    /// The file system's volume label (phai-install names the root "phai-root").
    Label(String),
    Path(String),
}

/// What the kernel's command line asks of the initramfs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cmdline {
    pub root: Option<Root>,
    pub fstype: Option<String>,
    pub init: Option<String>,
    pub rw: bool,
    pub modules: Vec<String>,
    /// `resume=`: the swap a hibernation image is restored from (swsusp.rst), looked for before
    /// the root is mounted at all.
    pub resume: Option<swap::Spec>,
    /// `resume_offset=`: where the image starts in a swap file, in pages (written to
    /// /sys/power/resume_offset first); none for a swap partition.
    pub resume_offset: Option<u64>,
    /// `noresume` (or `hibernate=noresume`): no image is looked for.
    pub noresume: bool,
    /// `luks=UUID=...` (or `luks=` the UUID alone, or `luks=/dev/...`): the root is inside this
    /// LUKS2 disk, unlocked first (docs/disk-encryption.md ข3) and mapped as /dev/mapper/phai-root.
    pub luks: Option<Luks>,
}

/// Which LUKS2 disk holds the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Luks {
    /// The header's UUID, lower case with its dashes, as LUKS2 writes it.
    Uuid(String),
    Path(String),
}

/// The name the unlocked root is mapped under.
pub const LUKS_NAME: &str = "phai-root";

impl Luks {
    pub fn parse(v: &str) -> Option<Luks> {
        let u = v.strip_prefix("UUID=").unwrap_or(v);
        if parse_uuid(u).is_some() {
            Some(Luks::Uuid(u.to_ascii_lowercase()))
        } else if v.starts_with("/dev/") && !v.contains("..") {
            Some(Luks::Path(v.into()))
        } else {
            None
        }
    }
}

/// How many seconds the next try waits after `wrong` wrong passwords in a row: none for the first
/// two (a slip), then 2, 4, 8... up to a minute, so a guesser at the keyboard gets a few tries a
/// minute on top of what Argon2 costs each (docs/security.md: attacks slowed and noticed).
pub fn wait_after(wrong: u32) -> u32 {
    if wrong < 3 {
        0
    } else {
        1u32.checked_shl(wrong - 2).unwrap_or(u32::MAX).min(60)
    }
}

/// A recovery key typed with its groups' separators, or with the Thai layout on (Thai digits, or
/// Kedmanee's and Pattachote's number row): its digits alone, as the recovery keyslot was made
/// with. None when it is not one (a letter in it, or nothing but digits already: tried as typed).
pub fn recovery_form(typed: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(typed.len());
    let mut changed = false;
    // typed on a Thai layout's number row: its 3 key is `-` (Kedmanee), so `-` is a digit there
    // and only spaces part the groups
    let thai_row = typed.chars().any(|c| c != '-' && !c.is_ascii_digit() && !('๐'..='๙').contains(&c) && phai_input::digit_of(c).is_some());
    for c in typed.chars() {
        if c == ' ' || c == '-' && !thai_row {
            changed = true;
        } else if let Some(d) = phai_input::digit_of(c) {
            changed |= d != c;
            out.push(d as u8);
        } else {
            out.fill(0);
            return None;
        }
    }
    if changed && out.len() >= 8 {
        Some(out)
    } else {
        out.fill(0);
        None
    }
}

/// A UUID written as 8-4-4-4-12 hexadecimal digits, to its 16 bytes.
pub fn parse_uuid(s: &str) -> Option<[u8; 16]> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || s.len() != 36 {
        return None;
    }
    let mut u = [0u8; 16];
    for (i, b) in u.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(u)
}

pub fn parse_cmdline(text: &str) -> Cmdline {
    let mut c = Cmdline::default();
    for w in text.split_whitespace() {
        let (k, v) = w.split_once('=').unwrap_or((w, ""));
        match k {
            "root" => {
                c.root = if let Some(u) = v.strip_prefix("UUID=") {
                    parse_uuid(u).map(Root::Uuid)
                } else if let Some(l) = v.strip_prefix("LABEL=") {
                    (!l.is_empty()).then(|| Root::Label(l.into()))
                } else if v.starts_with("/dev/") {
                    Some(Root::Path(v.into()))
                } else {
                    None
                }
            }
            "rootfstype" => c.fstype = Some(v.into()),
            "init" if !v.is_empty() => c.init = Some(v.into()),
            "rw" => c.rw = true,
            "ro" => c.rw = false,
            "modules" => c.modules.extend(v.split(',').filter(|m| !m.is_empty()).map(str::to_string)),
            "resume" => c.resume = swap::Spec::parse(v),
            "resume_offset" => c.resume_offset = v.parse().ok(),
            "noresume" => c.noresume = true,
            "luks" => c.luks = Luks::parse(v),
            "hibernate" if v == "noresume" || v == "no" => c.noresume = true,
            _ => {}
        }
    }
    c
}

/// The UUID of an ext2/3/4 file system from the bytes at the start of its partition (at least
/// 2048 of them); None when there is no ext superblock.
pub fn ext4_uuid(start: &[u8]) -> Option<[u8; 16]> {
    let sb = start.get(1024..2048)?;
    if u16::from_le_bytes([sb[0x38], sb[0x39]]) != 0xEF53 {
        return None;
    }
    sb[0x68..0x78].try_into().ok()
}

/// The volume label of an ext2/3/4 file system (`s_volume_name`, 16 bytes at 0x78 of the
/// superblock, NUL-padded); None when there is no ext superblock.
pub fn ext4_label(start: &[u8]) -> Option<String> {
    ext4_uuid(start)?;
    let raw = &start[1024 + 0x78..1024 + 0x88];
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    Some(String::from_utf8_lossy(&raw[..end]).into_owned())
}

/// The bytes an ext2/3/4 file system covers (phai-luks's, which the encryption in place reads).
pub use phai_luks::encrypt::ext4_bytes;

/// A FAT file system's boot sector (the boot partition): 0x55AA at 510, a jump at 0, and "FAT"
/// where FAT12/16 (0x36) or FAT32 (0x52) name themselves.
pub fn is_fat(start: &[u8]) -> bool {
    start.len() >= 512 && start[510] == 0x55 && start[511] == 0xAA && matches!(start[0], 0xEB | 0xE9) && (&start[0x36..0x39] == b"FAT" || &start[0x52..0x55] == b"FAT")
}

/// What a dynamic ELF64 program needs to start (the System V gABI, chapter 5): its interpreter
/// (`PT_INTERP`) and the libraries its `PT_DYNAMIC` names by `DT_NEEDED` in `DT_STRTAB` (an
/// address, turned into a place in the file through the `PT_LOAD` that holds it). None for a file
/// that is not a little-endian ELF64 or does not hold together; (None, []) for a static one.
pub fn elf_needs(f: &[u8]) -> Option<(Option<String>, Vec<String>)> {
    if f.len() < 64 || &f[..4] != b"\x7fELF" || f[4] != 2 || f[5] != 1 {
        return None;
    }
    let u16_at = |o: usize| f.get(o..o + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap()));
    let u32_at = |o: usize| f.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let u64_at = |o: usize| f.get(o..o + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    let phoff = u64_at(0x20)? as usize;
    let phentsize = u16_at(0x36)? as usize;
    let phnum = u16_at(0x38)? as usize;
    if phentsize < 56 || phnum > 256 {
        return None;
    }
    let cstr = |at: usize| -> Option<String> {
        let rest = f.get(at..)?;
        let end = rest.iter().take(4096).position(|b| *b == 0)?;
        String::from_utf8(rest[..end].to_vec()).ok()
    };
    let mut interp = None;
    let mut dynamic = None;
    let mut loads = Vec::new();
    for i in 0..phnum {
        let h = phoff.checked_add(i.checked_mul(phentsize)?)?;
        let (kind, off, vaddr, filesz) = (u32_at(h)?, u64_at(h + 8)?, u64_at(h + 16)?, u64_at(h + 32)?);
        match kind {
            1 => loads.push((vaddr, off, filesz)),
            2 => dynamic = Some((off as usize, filesz as usize)),
            3 => interp = Some(cstr(off as usize)?),
            _ => {}
        }
    }
    let Some((doff, dsize)) = dynamic else { return Some((interp, Vec::new())) };
    let mut needed = Vec::new();
    let mut strtab = None;
    for k in 0..dsize.min(1 << 16) / 16 {
        let at = doff.checked_add(k * 16)?;
        let (tag, val) = (u64_at(at)?, u64_at(at + 8)?);
        match tag {
            0 => break,
            1 => needed.push(val),
            5 => strtab = Some(val),
            _ => {}
        }
    }
    if needed.is_empty() {
        return Some((interp, Vec::new()));
    }
    let s = strtab?;
    let (va, off, _) = loads.iter().find(|(va, _, sz)| s >= *va && s - *va < *sz)?;
    let base = (s - va).checked_add(*off)? as usize;
    let names = needed.iter().map(|n| cstr(base.checked_add(*n as usize)?)).collect::<Option<Vec<_>>>()?;
    names.iter().all(|n| !n.is_empty() && !n.contains("..")).then_some((interp, names))
}

/// The file system tools the boot runs to make room for an encryption in place (ข4; e2fsprogs,
/// Alpine's, a temporary path): put into the image with what they need while one is going on.
pub const ROOM_TOOLS: [&str; 2] = ["/sbin/e2fsck", "/usr/sbin/resize2fs"];

/// The drivers a root disk may need, by kind (what Alpine's `features="ata base ide scsi usb
/// virtio ext4"` stands for, named here by module): the file systems, the disk controllers of
/// PCs and VMs, USB disks, SD cards.
pub const ROOT_MODULES: [&str; 22] = [
    "ext4", "vfat", "nls_cp437", "nls_iso8859_1", "sd_mod", "ahci", "ata_piix", "ata_generic", "pata_acpi", "nvme", "virtio_pci", "virtio_blk", "virtio_scsi", "mptspi", "usb_storage", "uas", "xhci_pci", "ehci_pci", "ohci_pci", "mmc_block", "sdhci_pci", "sdhci_acpi",
];

/// What an encrypted root needs besides (docs/disk-encryption.md ข3): device-mapper and dm-crypt;
/// XTS and AES ahead of time (the kernel would ask modprobe for them, and there is none here;
/// those built in are simply not found and skipped); and the keyboards and their events for the
/// password page (evdev, USB and Bluetooth-less HID, QEMU's virtio keyboard); UTF-8 names on the
/// boot partition, where an encryption in place keeps its journal (Alpine's vfat takes utf8 by
/// default and will not mount without it); the TPM's drivers, which give the key back by
/// themselves when the boot is unchanged (ข6: the core, its TIS and CRB interfaces). No graphics driver:
/// the page is drawn on the firmware's screen (simpledrm).
pub const LUKS_MODULES: [&str; 16] = ["dm_mod", "dm_crypt", "xts", "aes_generic", "aesni_intel", "aes_neon_bs", "evdev", "usbhid", "hid_generic", "virtio_input", "atkbd", "nls_utf8", "tpm", "tpm_tis_core", "tpm_tis", "tpm_crb"];

#[cfg(test)]
mod tests;
