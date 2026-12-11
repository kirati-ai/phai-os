//! Linux's swap area, and the hibernation image that may sit in its place: written from the
//! kernel's include/linux/swap.h (`union swap_header`), kernel/power/swap.c (`struct
//! swsusp_header`, `HIBERNATE_SIG`) and Documentation/power/swsusp.rst. No mkswap: Phai writes
//! the header itself, reads it at boot to find the swap by its UUID (`resume=UUID=...`), and puts
//! the swap's own signature back when a hibernation image was left that must not be restored.
//!
//! The header is the first page of the area (the kernel's page size: 4096 on x86_64 and on
//! Alpine's aarch64 kernels):
//!
//! | bytes | what (`info` of the union) |
//! |---|---|
//! | 0..1024 | `bootbits`: left for a disk label, zero |
//! | 1024 | `version`: 1 (u32, the machine's own order: little-endian here) |
//! | 1028 | `last_page`: the last usable page, pages - 1 |
//! | 1032 | `nr_badpages`: 0 |
//! | 1036..1052 | `sws_uuid` |
//! | 1052..1068 | `sws_volume`: the label, NUL-padded |
//! | 1068..1536 | `padding[117]`, then `badpages[]` |
//! | page-10..page | `magic`: "SWAPSPACE2" |
//!
//! While a hibernation image is in the swap, the kernel's `swsusp_header` takes the same page:
//! its `orig_sig` (page-20..page-10) keeps "SWAPSPACE2" and its `sig` (page-10..page) says
//! "S1SUSPEND" (with its NUL); everything before them (the `info` above) is the page as it was
//! read, so the UUID and label stay readable.
//!
//! Phai's own note sits in `bootbits` (the first 32 bytes, which the kernel leaves alone and keeps
//! under an image): [`Stamp`], the root file system as it was when this boot made it
//! read-write. An image whose root has been mounted since (another boot entry, another system,
//! the disk used elsewhere) would bring back a machine whose disk changed under it, which
//! damages the file system: such an image is set aside, never restored ([`verdict`]).

use std::path::Path;

/// The swap's own signature (version 1, "new style" swap), at the page's last 10 bytes.
pub const MAGIC: &[u8; 10] = b"SWAPSPACE2";
pub const VERSION_AT: usize = 1024;
pub const LAST_PAGE_AT: usize = 1028;
pub const BADPAGES_AT: usize = 1032;
pub const UUID_AT: usize = 1036;
pub const LABEL_AT: usize = 1052;
pub const LABEL_LEN: usize = 16;
/// mkswap's least: 10 pages (40 KiB at 4096).
pub const MIN_PAGES: u64 = 10;
/// The page sizes a kernel may use; the header is looked for at each.
pub const PAGE_SIZES: [usize; 5] = [4096, 8192, 16384, 32768, 65536];

/// What sits where the swap's signature goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sig {
    /// "SWAPSPACE2": a swap area, ready.
    Swap,
    /// A hibernation image: the kernel's "S1SUSPEND" (kernel/power/swap.c), or "S2SUSPEND",
    /// "ULSUSPEND" (uswsusp) and "LINHIB0001" (other hibernators), as blkid knows them.
    Hibernated,
}

/// A swap header read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// The page size it was found at.
    pub page: usize,
    pub sig: Sig,
    pub version: u32,
    pub last_page: u32,
    pub uuid: [u8; 16],
    pub label: String,
}

/// Why a header cannot be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MakeError {
    /// Not one of [`PAGE_SIZES`].
    PageSize(usize),
    /// Fewer than [`MIN_PAGES`].
    TooSmall(u64),
    /// More pages than `last_page` (u32) can count.
    TooBig(u64),
    /// A label longer than 16 bytes.
    Label,
}

impl std::fmt::Display for MakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MakeError::PageSize(p) => write!(f, "{p} is not a kernel page size"),
            MakeError::TooSmall(n) => write!(f, "{n} pages: a swap needs at least {MIN_PAGES}"),
            MakeError::TooBig(n) => write!(f, "{n} pages: more than a swap header can count"),
            MakeError::Label => write!(f, "a swap label is at most {LABEL_LEN} bytes"),
        }
    }
}

/// The first page of a swap area of `pages` pages of `page` bytes, as mkswap writes it
/// (version 1, no bad pages).
pub fn make(page: usize, pages: u64, uuid: [u8; 16], label: &str) -> Result<Vec<u8>, MakeError> {
    if !PAGE_SIZES.contains(&page) {
        return Err(MakeError::PageSize(page));
    }
    if pages < MIN_PAGES {
        return Err(MakeError::TooSmall(pages));
    }
    if pages - 1 > u32::MAX as u64 {
        return Err(MakeError::TooBig(pages));
    }
    if label.len() > LABEL_LEN {
        return Err(MakeError::Label);
    }
    let mut p = vec![0u8; page];
    p[VERSION_AT..VERSION_AT + 4].copy_from_slice(&1u32.to_le_bytes());
    p[LAST_PAGE_AT..LAST_PAGE_AT + 4].copy_from_slice(&((pages - 1) as u32).to_le_bytes());
    p[BADPAGES_AT..BADPAGES_AT + 4].copy_from_slice(&0u32.to_le_bytes());
    p[UUID_AT..UUID_AT + 16].copy_from_slice(&uuid);
    p[LABEL_AT..LABEL_AT + label.len()].copy_from_slice(label.as_bytes());
    p[page - 10..].copy_from_slice(MAGIC);
    Ok(p)
}

fn sig_of(tail: &[u8]) -> Option<Sig> {
    if tail == MAGIC {
        return Some(Sig::Swap);
    }
    if tail == b"LINHIB0001" || [&b"S1SUSPEND"[..], b"S2SUSPEND", b"ULSUSPEND"].iter().any(|s| tail.starts_with(s)) {
        return Some(Sig::Hibernated);
    }
    None
}

/// The swap header in `head` (the area's first bytes: at least one page), found at the first page
/// size whose last 10 bytes are a swap's or a hibernation image's signature; None: not a swap.
/// A swap that is not version 1 (the old "SWAP-SPACE") is not one either: the kernel refuses it.
pub fn read(head: &[u8]) -> Option<Info> {
    for &page in PAGE_SIZES.iter().filter(|p| head.len() >= **p) {
        let Some(sig) = sig_of(&head[page - 10..page]) else { continue };
        let u32_at = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        let version = u32_at(VERSION_AT);
        if sig == Sig::Swap && version != 1 {
            continue;
        }
        let raw = &head[LABEL_AT..LABEL_AT + LABEL_LEN];
        let end = raw.iter().position(|b| *b == 0).unwrap_or(LABEL_LEN);
        let mut uuid = [0u8; 16];
        uuid.copy_from_slice(&head[UUID_AT..UUID_AT + 16]);
        return Some(Info { page, sig, version, last_page: u32_at(LAST_PAGE_AT), uuid, label: String::from_utf8_lossy(&raw[..end]).into_owned() });
    }
    None
}

/// The swap's own signature put back over a hibernation image's (what the kernel itself does
/// when it finds one, kernel/power/swap.c `swsusp_check`): the image is gone, the swap usable.
/// `page_bytes` is the header's page; false when it held no image.
pub fn restore(page_bytes: &mut [u8]) -> bool {
    match read(page_bytes) {
        Some(Info { sig: Sig::Hibernated, page, .. }) => {
            page_bytes[page - 10..page].copy_from_slice(MAGIC);
            true
        }
        _ => false,
    }
}

/// Phai's note in a swap's `bootbits`: which root, and that root's mount as this boot left it
/// (ext4's `s_mtime`, the last mount's time, and `s_mnt_count`, both written at every
/// read-write mount: Documentation/filesystems/ext4/super.rst, 0x2C and 0x34).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub root_uuid: [u8; 16],
    pub mtime: u32,
    pub mnt_count: u16,
}

/// The note's first 8 bytes.
pub const STAMP_MAGIC: &[u8; 8] = b"PHAIHIB1";
/// The note's length at the page's start (inside `bootbits`, 1024 bytes).
pub const STAMP_LEN: usize = 32;

impl Stamp {
    /// From an ext2/3/4 root's first 2048 bytes (its superblock at 1024); None when it is not one.
    pub fn of_root(head: &[u8]) -> Option<Stamp> {
        let root_uuid = crate::ext4_uuid(head)?;
        let sb = &head[1024..2048];
        Some(Stamp { root_uuid, mtime: u32::from_le_bytes([sb[0x2C], sb[0x2D], sb[0x2E], sb[0x2F]]), mnt_count: u16::from_le_bytes([sb[0x34], sb[0x35]]) })
    }

    /// The note in a swap's header page; None when there is none.
    pub fn read(page: &[u8]) -> Option<Stamp> {
        let b = page.get(..STAMP_LEN)?;
        if &b[..8] != STAMP_MAGIC {
            return None;
        }
        let mut root_uuid = [0u8; 16];
        root_uuid.copy_from_slice(&b[8..24]);
        Some(Stamp { root_uuid, mtime: u32::from_le_bytes([b[24], b[25], b[26], b[27]]), mnt_count: u16::from_le_bytes([b[28], b[29]]) })
    }

    /// The note written into a header page (`None` wipes it); the rest of the page untouched.
    pub fn write(page: &mut [u8], s: Option<&Stamp>) {
        let Some(b) = page.get_mut(..STAMP_LEN) else { return };
        b.fill(0);
        if let Some(s) = s {
            b[..8].copy_from_slice(STAMP_MAGIC);
            b[8..24].copy_from_slice(&s.root_uuid);
            b[24..28].copy_from_slice(&s.mtime.to_le_bytes());
            b[28..30].copy_from_slice(&s.mnt_count.to_le_bytes());
        }
    }
}

/// What the boot does with a swap's header page before the root is mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// No image: the swap is only given to the kernel as the resume device.
    NoImage,
    /// An image whose root is as Phai's note says: restored.
    Restore,
    /// An image with no note of Phai's (a swap not made or turned on by Phai): left to the
    /// kernel, as any Linux would.
    Unchecked,
    /// An image that must not be restored, and why (console English).
    SetAside(String),
}

/// The verdict on a header page: an image is restored only when its root (found by
/// `root_by_uuid`: its first 2048 bytes) has not been mounted since its note was written.
pub fn verdict(page: &[u8], root_by_uuid: impl Fn(&[u8; 16]) -> Option<Vec<u8>>) -> Verdict {
    match read(page) {
        Some(Info { sig: Sig::Hibernated, .. }) => {}
        _ => return Verdict::NoImage,
    }
    let Some(note) = Stamp::read(page) else { return Verdict::Unchecked };
    let Some(head) = root_by_uuid(&note.root_uuid) else {
        return Verdict::SetAside(format!("its root disk ({}) is not here", uuid_text(&note.root_uuid)));
    };
    match Stamp::of_root(&head) {
        Some(now) if now == note => Verdict::Restore,
        Some(now) => Verdict::SetAside(format!("its root was mounted since (mount {} at {}, now {} at {})", note.mnt_count, note.mtime, now.mnt_count, now.mtime)),
        None => Verdict::SetAside("its root is no longer an ext4 file system".into()),
    }
}

/// A UUID as people and fstab write it: 8-4-4-4-12 lowercase hexadecimal digits, the bytes in
/// their order (as blkid shows a swap's).
pub fn uuid_text(u: &[u8; 16]) -> String {
    let h: Vec<String> = u.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", h[..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..].concat())
}

/// A random UUID (version 4, RFC 9562) from 16 random bytes, in byte order.
pub fn uuid_v4(mut r: [u8; 16]) -> [u8; 16] {
    r[6] = (r[6] & 0x0f) | 0x40;
    r[8] = (r[8] & 0x3f) | 0x80;
    r
}

/// The kernel's page size from /proc/self/auxv (the ELF auxiliary vector: pairs of 64-bit words,
/// `AT_PAGESZ` = 6, ended by `AT_NULL` = 0); None when it is not there.
pub fn page_size_from_auxv(auxv: &[u8]) -> Option<usize> {
    for pair in auxv.as_chunks::<16>().0 {
        let key = u64::from_le_bytes(pair[..8].try_into().ok()?);
        let value = u64::from_le_bytes(pair[8..].try_into().ok()?);
        match key {
            0 => return None,
            6 => return usize::try_from(value).ok().filter(|v| PAGE_SIZES.contains(v)),
            _ => {}
        }
    }
    None
}

/// This machine's page size (4096 when it cannot be read).
pub fn page_size() -> usize {
    std::fs::read("/proc/self/auxv").ok().and_then(|a| page_size_from_auxv(&a)).unwrap_or(4096)
}

/// How a command line or fstab names a swap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    /// `UUID=...`: the swap header's UUID.
    Uuid([u8; 16]),
    /// `LABEL=...`: the swap header's label.
    Label(String),
    /// A path: `/dev/sda3`, or a swap file (fstab only).
    Path(String),
    /// `MAJ:MIN`, as /sys/power/resume takes it.
    Number(u32, u32),
}

impl Spec {
    pub fn parse(s: &str) -> Option<Spec> {
        if let Some(u) = s.strip_prefix("UUID=") {
            return crate::parse_uuid(u).map(Spec::Uuid);
        }
        if let Some(l) = s.strip_prefix("LABEL=") {
            return (!l.is_empty() && l.len() <= LABEL_LEN).then(|| Spec::Label(l.into()));
        }
        if s.starts_with('/') && s.len() > 1 && !s.contains('\0') {
            return Some(Spec::Path(s.into()));
        }
        let (a, b) = s.split_once(':')?;
        let n = |x: &str| (!x.is_empty() && x.len() <= 10 && x.chars().all(|c| c.is_ascii_digit())).then(|| x.parse::<u32>().ok()).flatten();
        Some(Spec::Number(n(a)?, n(b)?))
    }
}

/// A block device found for a [`Spec`]: its name (`sda3`) and number (`8:3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub number: String,
    /// Its header, when it was read (UUID, label).
    pub info: Option<Info>,
}

/// `MAJ:MIN` as /sys/class/block/NAME/dev says it ("8:3\n"), checked.
pub fn dev_number(text: &str) -> Option<String> {
    let t = text.trim();
    match Spec::parse(t) {
        Some(Spec::Number(a, b)) => Some(format!("{a}:{b}")),
        _ => None,
    }
}

/// The block device `want` names, from `sys_block` (the kernel's /sys/class/block: one folder a
/// device, its `dev` file the number) and `dev_dir` (/dev, where each is read). A UUID or a label
/// is looked for in each device's first `page` bytes, a swap's header or a hibernation image's,
/// else an ext4 file system's (`resume=UUID=` of the file system that holds a swap file, with
/// `resume_offset=`); a path or a number only needs the device to be there. Names are tried in order, so the same
/// disks give the same answer.
pub fn find(sys_block: &Path, dev_dir: &Path, want: &Spec, page: usize) -> Option<Found> {
    let number_of = |name: &str| std::fs::read_to_string(sys_block.join(name).join("dev")).ok().and_then(|t| dev_number(&t));
    match want {
        Spec::Path(p) => {
            let name = p.strip_prefix("/dev/")?;
            if name.contains('/') || name.is_empty() {
                return None;
            }
            number_of(name).map(|number| Found { name: name.into(), number, info: None })
        }
        Spec::Number(a, b) => {
            let n = format!("{a}:{b}");
            let mut names = names(sys_block);
            names.retain(|name| number_of(name).as_deref() == Some(n.as_str()));
            names.into_iter().next().map(|name| Found { name, number: n, info: None })
        }
        Spec::Uuid(_) | Spec::Label(_) => {
            for name in names(sys_block) {
                let Some(number) = number_of(&name) else { continue };
                let mut head = vec![0u8; page.max(2048)];
                let ok = std::fs::File::open(dev_dir.join(&name)).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok();
                if !ok {
                    continue;
                }
                if let Some(info) = read(&head[..page]) {
                    let hit = match want {
                        Spec::Uuid(u) => info.uuid == *u,
                        Spec::Label(l) => info.label == *l,
                        _ => false,
                    };
                    if hit {
                        return Some(Found { name, number, info: Some(info) });
                    }
                    continue;
                }
                let hit = match want {
                    Spec::Uuid(u) => crate::ext4_uuid(&head) == Some(*u),
                    Spec::Label(l) => crate::ext4_label(&head).as_deref() == Some(l.as_str()),
                    _ => false,
                };
                if hit {
                    return Some(Found { name, number, info: None });
                }
            }
            None
        }
    }
}

/// The devices in `sys_block`, sorted; loop and RAM disks left out (a swap is never one here).
fn names(sys_block: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(sys_block).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.retain(|n| !n.starts_with("loop") && !n.starts_with("ram") && !n.starts_with('.'));
    v.sort();
    v
}
