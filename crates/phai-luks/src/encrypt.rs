//! Encrypting a disk in place, and decrypting it again (docs/disk-encryption.md ข4), while the
//! system on it runs.
//!
//! A partition of P bytes holds an ext4 of N = P - [`SHIFT`] bytes (made that much smaller first,
//! at boot, by resize2fs): room for the LUKS2 header in front. Its bytes are moved [`SHIFT`]
//! forward through dm-crypt one chunk at a time, from the end towards the start; the root is
//! mounted on /dev/mapper/phai-root throughout, whose table maps the file system's bytes below
//! the *boundary* to the plain partition where they were (`linear`) and those at or above it to
//! their encrypted place (`crypt`, [`targets`]). A step (the root suspended: no I/O can see it
//! half done):
//!
//! 1. the chunk [s, b) read as it is (plain at s, or encrypted at SHIFT + s when decrypting),
//! 2. written where it goes (the other way), synced,
//! 3. the new boundary written into the journal (two copies, each with its checksum; the newer
//!    whole one wins),
//! 4. the table loaded with it, the root resumed.
//!
//! A chunk is never larger than [`SHIFT`], so what a step writes never overlaps what it or any
//! later step reads: cut the power anywhere in 1-3 and the step is simply done again from the
//! journal's boundary; after 3 the boot builds the table from the journal. The volume key is
//! never on the disk in the clear: until the end it is in a LUKS2 header *file* on the boot
//! partition (its keyslots the person's password and recovery key), marked with the requirement
//! [`REQUIREMENT`] so cryptsetup refuses it; at the end that header is written in front of the
//! data and the file goes. Decrypting is the same way back: the header copied to the file first
//! (its place in front is about to be written over), the chunks moved from the start, the file
//! system grown back at the end.

use crate::header::Header;
use crate::luks::{FormatOptions, Luks};
use crate::meta::{self, s};
use phai_json::Value;
use crate::{Disk, Error, Result, Secret};

/// What the data moves by: the LUKS2 header and keyslots in front of it (cryptsetup's default,
/// also [`FormatOptions::default`]'s data offset).
pub const SHIFT: u64 = 16 * 1024 * 1024;
/// How much one step moves: small enough that the root is held for a moment only, never more
/// than [`SHIFT`] (the steps' safety rests on it).
pub const CHUNK: u64 = 4 * 1024 * 1024;
/// The header's requirement while the work is going on (LUKS2 3.5: programs that do not know it
/// must not open the device; cryptsetup does not).
pub const REQUIREMENT: &str = "phai-encrypt-v1";
/// The journal's two copies and the header file, on the boot partition.
pub const JOURNAL: [&str; 2] = ["phai-encrypt.0", "phai-encrypt.1"];
pub const HEADER_FILE: &str = "phai-root.luks";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Encrypt,
    Decrypt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The file system is still its full size: the boot shrinks it (encrypting only).
    Shrink,
    /// Chunks are being moved.
    Move,
    /// Every chunk is moved; the header (encrypting) or the file system's size (decrypting) is
    /// what is left.
    Finish,
}

/// Where the work stands, written after every step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    /// Higher is newer.
    pub seq: u64,
    pub direction: Direction,
    pub stage: Stage,
    /// The partition, by its GPT unique GUID (as /dev/disk/by-partuuid names it): the journal is
    /// never applied to another disk.
    pub partuuid: String,
    /// The LUKS2 header's UUID (the boot entries' `luks=UUID=`).
    pub luks_uuid: String,
    /// The partition's size, and the file system's when it is in its smaller place (P - SHIFT,
    /// whole 4 KiB blocks when Phai made it smaller; a disk encrypted elsewhere and decrypted here
    /// may have whole sectors only).
    pub part_bytes: u64,
    pub fs_bytes: u64,
    /// The file system's bytes below it are plain where they were; at or above it, encrypted
    /// SHIFT further on.
    pub boundary: u64,
}

impl Journal {
    /// The work to encrypt a partition of `part_bytes` (or to decrypt one: `fs_bytes` the data
    /// segment's size, the boundary at 0).
    pub fn new(direction: Direction, partuuid: &str, luks_uuid: &str, part_bytes: u64) -> Result<Journal> {
        let fs_bytes = part_bytes.checked_sub(SHIFT).map(|n| n / 4096 * 4096).filter(|n| *n >= 64 * 1024 * 1024).ok_or_else(|| Error::Unsupported(format!("a partition of {part_bytes} bytes is too small to encrypt")))?;
        Ok(Journal {
            seq: 1,
            direction,
            stage: if direction == Direction::Encrypt { Stage::Shrink } else { Stage::Move },
            partuuid: partuuid.to_ascii_lowercase(),
            luks_uuid: luks_uuid.to_ascii_lowercase(),
            part_bytes,
            fs_bytes,
            boundary: if direction == Direction::Encrypt { fs_bytes } else { 0 },
        })
    }

    /// How much is done, 0 to 1.
    pub fn done(&self) -> f64 {
        let d = match self.direction {
            Direction::Encrypt => self.fs_bytes - self.boundary.min(self.fs_bytes),
            Direction::Decrypt => self.boundary.min(self.fs_bytes),
        };
        if self.fs_bytes == 0 { 1.0 } else { d as f64 / self.fs_bytes as f64 }
    }

    /// The chunk the next step moves, [start, end) of the file system; None when all are moved.
    pub fn next_chunk(&self) -> Option<(u64, u64)> {
        match self.direction {
            Direction::Encrypt if self.boundary > 0 => Some((self.boundary.saturating_sub(CHUNK), self.boundary)),
            Direction::Decrypt if self.boundary < self.fs_bytes => Some((self.boundary, (self.boundary + CHUNK).min(self.fs_bytes))),
            _ => None,
        }
    }

    /// The journal after `chunk` was moved (the next copy, seq one higher).
    pub fn after(&self, chunk: (u64, u64)) -> Journal {
        let mut j = self.clone();
        j.seq += 1;
        j.boundary = if self.direction == Direction::Encrypt { chunk.0 } else { chunk.1 };
        if j.next_chunk().is_none() {
            j.stage = Stage::Finish;
        }
        j
    }

    pub fn to_text(&self) -> String {
        let body = format!(
            "phai-encrypt 1\nseq {}\ndirection {}\nstage {}\npartuuid {}\nluks {}\npart {}\nfs {}\nboundary {}\n",
            self.seq,
            if self.direction == Direction::Encrypt { "encrypt" } else { "decrypt" },
            match self.stage {
                Stage::Shrink => "shrink",
                Stage::Move => "move",
                Stage::Finish => "finish",
            },
            self.partuuid,
            self.luks_uuid,
            self.part_bytes,
            self.fs_bytes,
            self.boundary
        );
        format!("{body}sha256 {}\n", hex(&phai_crypto::Sha256::digest(body.as_bytes())))
    }

    /// A copy read back: None unless whole (its checksum right) and sound (the boundary inside,
    /// the sizes as [`Journal::new`] makes them).
    pub fn parse(text: &str) -> Option<Journal> {
        let at = text.rfind("sha256 ")?;
        let (body, sum) = text.split_at(at);
        if sum.trim_end() != format!("sha256 {}", hex(&phai_crypto::Sha256::digest(body.as_bytes()))) {
            return None;
        }
        let mut lines = body.lines();
        if lines.next()? != "phai-encrypt 1" {
            return None;
        }
        let mut get = |k: &str| lines.next().and_then(|l| l.strip_prefix(k)).and_then(|l| l.strip_prefix(' ')).map(str::to_string);
        let seq = get("seq")?.parse().ok()?;
        let direction = match get("direction")?.as_str() {
            "encrypt" => Direction::Encrypt,
            "decrypt" => Direction::Decrypt,
            _ => return None,
        };
        let stage = match get("stage")?.as_str() {
            "shrink" => Stage::Shrink,
            "move" => Stage::Move,
            "finish" => Stage::Finish,
            _ => return None,
        };
        let partuuid = get("partuuid")?;
        let luks_uuid = get("luks")?;
        let part_bytes: u64 = get("part")?.parse().ok()?;
        let fs_bytes: u64 = get("fs")?.parse().ok()?;
        let boundary: u64 = get("boundary")?.parse().ok()?;
        let sound = fs_bytes % 512 == 0 && fs_bytes.checked_add(SHIFT).is_some_and(|e| e <= part_bytes) && boundary <= fs_bytes && boundary % 512 == 0 && partuuid.len() == 36 && luks_uuid.len() == 36;
        sound.then_some(Journal { seq, direction, stage, partuuid, luks_uuid, part_bytes, fs_bytes, boundary })
    }

    /// The newer whole copy of the two (each the text of a file, or None when it is not there).
    pub fn newest(copies: [Option<&str>; 2]) -> Option<Journal> {
        copies.into_iter().flatten().filter_map(Journal::parse).max_by_key(|j| j.seq)
    }

    /// Which of [`JOURNAL`]'s files this copy goes to: never over the copy it follows.
    pub fn file(&self) -> &'static str {
        JOURNAL[(self.seq % 2) as usize]
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Where a step reads and writes: the plain partition, and the file system's bytes through
/// dm-crypt (a mapping of the partition from SHIFT on, IVs counted from the file system's start).
pub trait Mover {
    fn plain_read(&mut self, at: u64, buf: &mut [u8]) -> std::io::Result<()>;
    fn plain_write(&mut self, at: u64, buf: &[u8]) -> std::io::Result<()>;
    fn crypt_read(&mut self, at: u64, buf: &mut [u8]) -> std::io::Result<()>;
    fn crypt_write(&mut self, at: u64, buf: &[u8]) -> std::io::Result<()>;
    /// What was written is on the disk.
    fn sync(&mut self) -> std::io::Result<()>;
}

/// One step's moving (1 and 2 above): the next chunk read from where it is and written where it
/// goes, synced; the journal that follows it, for the caller to write before the table changes.
/// None when every chunk is moved. `buf` is the caller's, [`CHUNK`] bytes, wiped after.
pub fn step(j: &Journal, m: &mut dyn Mover, buf: &mut Vec<u8>) -> Result<Option<Journal>> {
    let Some((a, b)) = j.next_chunk() else { return Ok(None) };
    let n = (b - a) as usize;
    debug_assert!(n as u64 <= SHIFT);
    buf.resize(n, 0);
    match j.direction {
        Direction::Encrypt => {
            m.plain_read(a, buf)?;
            m.crypt_write(a, buf)?;
        }
        Direction::Decrypt => {
            m.crypt_read(a, buf)?;
            m.plain_write(a, buf)?;
        }
    }
    buf.fill(0);
    m.sync()?;
    Ok(Some(j.after((a, b))))
}

/// The table of /dev/mapper/phai-root at `boundary` (sectors of 512 bytes): the plain part as
/// `linear`, the encrypted part as `crypt` with its IVs counted from the file system's start (as
/// the finished LUKS2 disk's are), nothing of no length. `device` is the partition's MAJ:MIN.
pub fn targets(j: &Journal, cipher: &str, key: &Secret, device: &str, sector_size: u32) -> Vec<(crate::dm::Target, Secret)> {
    use crate::dm::{Crypt, Target};
    let (b, n) = (j.boundary / 512, j.fs_bytes / 512);
    let mut t = Vec::new();
    if b > 0 {
        t.push((Target { start: 0, length: b, kind: "linear".into() }, Secret::new(format!("{device} 0").into_bytes())));
    }
    if n > b {
        let p = Crypt { cipher, key, iv_offset: b, device, offset: SHIFT / 512 + b, sector_size, allow_discards: false }.params();
        t.push((Target { start: b, length: n - b, kind: "crypt".into() }, p));
    }
    t
}

/// A new LUKS2 header for encrypting in place: its bytes (all that goes in front of the data,
/// [`SHIFT`] of them) with the person's password in keyslot 0, the recovery key (when given, with
/// its key derivation) in the next at priority 2, and [`REQUIREMENT`] set, the header read back,
/// and the volume key.
pub fn new_header(opts: &FormatOptions, passphrase: &[u8], recovery: Option<(&[u8], crate::luks::NewKdf)>) -> Result<(Vec<u8>, Luks, Secret)> {
    if opts.data_offset != SHIFT {
        return Err(Error::Unsupported("the data offset must be the shift".into()));
    }
    let mut disk = vec![0u8; (SHIFT + 1024 * 1024) as usize];
    let (mut l, key) = Luks::format(&mut disk, opts, passphrase)?;
    if let Some((r, kdf)) = recovery {
        l.add_keyslot(&mut disk, &key, r, kdf, Some(2))?;
    }
    set_requirement(&mut l, &mut disk, true)?;
    disk.truncate(SHIFT as usize);
    Ok((disk, l, key))
}

/// [`REQUIREMENT`] put into the header's config (or taken out), written.
pub fn set_requirement(l: &mut Luks, disk: &mut dyn Disk, on: bool) -> Result<()> {
    let config = meta::member_mut(&mut l.meta.json, "config").ok_or_else(|| Error::Corrupt("no config".into()))?;
    if on {
        meta::set(config, "requirements", Value::object([("mandatory", Value::Array(vec![s(REQUIREMENT)]))]));
    } else {
        meta::remove(config, "requirements");
    }
    l.write(disk)
}

/// The cipher and sector size of a header made for encrypting in place, refused unless its data
/// is where the moving puts it (at [`SHIFT`], IVs from 0, aes-xts-plain64, no integrity).
pub fn layout(l: &Luks) -> Result<(String, u32)> {
    let seg = l.meta.data_segment().ok_or_else(|| Error::Corrupt("no data segment".into()))?;
    if seg.kind != "crypt" || seg.integrity || seg.encryption != "aes-xts-plain64" || seg.offset != SHIFT || seg.iv_tweak != 0 || seg.size.is_some() {
        return Err(Error::Unsupported(format!("a data segment Phai does not move ({} {} at {}, IVs from {})", seg.kind, seg.encryption, seg.offset, seg.iv_tweak)));
    }
    if !matches!(seg.sector_size, 512 | 1024 | 2048 | 4096) {
        return Err(Error::Unsupported(format!("sectors of {}", seg.sector_size)));
    }
    Ok((seg.encryption.clone(), seg.sector_size))
}

/// The header file's bytes checked before they go in front of the data: a LUKS2 header of
/// exactly [`SHIFT`] bytes whose UUID is the journal's.
pub fn check_header_file(bytes: &[u8], luks_uuid: &str) -> Result<Luks> {
    if bytes.len() as u64 != SHIFT {
        return Err(Error::Corrupt(format!("the header file is {} bytes, not {SHIFT}", bytes.len())));
    }
    let mut v = bytes.to_vec();
    v.resize((SHIFT + 1024 * 1024) as usize, 0);
    let l = Luks::read(&mut v)?;
    if !l.header.uuid.eq_ignore_ascii_case(luks_uuid) {
        return Err(Error::Corrupt(format!("the header file is {}, the journal's disk {luks_uuid}", l.header.uuid)));
    }
    let _: &Header = &l.header;
    Ok(l)
}

/// The bytes an ext2/3/4 file system covers: `s_blocks_count` (lo at 0x04, hi at 0x150 when
/// INCOMPAT_64BIT, 0x80 of `s_feature_incompat` at 0x60) times 1024 << `s_log_block_size` (0x18).
pub fn ext4_bytes(start: &[u8]) -> Option<u64> {
    let sb = start.get(1024..2048)?;
    if u16::from_le_bytes([sb[0x38], sb[0x39]]) != 0xEF53 {
        return None;
    }
    let u32_at = |o: usize| u32::from_le_bytes(sb[o..o + 4].try_into().unwrap());
    let log = u32_at(0x18);
    if log > 6 {
        return None;
    }
    let hi = if u32_at(0x60) & 0x80 != 0 { u32_at(0x150) as u64 } else { 0 };
    ((hi << 32) | u32_at(0x04) as u64).checked_mul(1024u64 << log)
}

/// A GPT partition entry's unique GUID as text (UEFI 2.10, 5.3: the header at LBA 1 names where
/// the entries are and how long each is; the GUID's first three fields are little-endian), from
/// the disk's first bytes; None when there is no such entry.
pub fn gpt_partuuid(head: &[u8], number: u32, lba: usize) -> Option<String> {
    let h = head.get(lba..lba + 92)?;
    if &h[0..8] != b"EFI PART" || number == 0 {
        return None;
    }
    let entries = u64::from_le_bytes(h[72..80].try_into().ok()?) as usize;
    let count = u32::from_le_bytes(h[80..84].try_into().ok()?);
    let size = u32::from_le_bytes(h[84..88].try_into().ok()?) as usize;
    if number > count || !(128..=4096).contains(&size) {
        return None;
    }
    let at = entries.checked_mul(lba)?.checked_add((number as usize - 1).checked_mul(size)?)?;
    let g = head.get(at + 16..at + 32)?;
    if g.iter().all(|b| *b == 0) {
        return None;
    }
    Some(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g[3], g[2], g[1], g[0], g[5], g[4], g[7], g[6], g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    ))
}

#[cfg(target_os = "linux")]
pub mod linux {
    //! The work on the machine: finding the partition, moving through the kernel's dm-crypt with
    //! the root suspended for each step, the journal on the boot partition, the end.
    use super::*;
    use crate::dm::{self, sys};
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Seek, SeekFrom, Write};
    use std::os::unix::fs::OpenOptionsExt;

    /// The root's mapping, and the whole file system's encrypted place for the steps' writes.
    pub const ROOT: &str = "phai-root";
    pub const MOVE: &str = "phai-move";

    #[cfg(target_arch = "aarch64")]
    const O_DIRECT: i32 = 0o200000;
    #[cfg(not(target_arch = "aarch64"))]
    const O_DIRECT: i32 = 0o40000;

    /// The partition `name` (sdb2) belongs to (sdb) and its number, from sysfs.
    fn parent_of(name: &str) -> io::Result<(String, u32)> {
        let number: u32 = std::fs::read_to_string(format!("/sys/class/block/{name}/partition"))?.trim().parse().map_err(|_| io::Error::other(format!("{name}: not a partition")))?;
        let link = std::fs::canonicalize(format!("/sys/class/block/{name}"))?;
        let disk = link.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| io::Error::other(format!("{name}: no disk above it")))?;
        Ok((disk, number))
    }

    /// The GPT unique GUID of partition `name`.
    pub fn partuuid(name: &str) -> io::Result<String> {
        let (disk, number) = parent_of(name)?;
        let lba: usize = std::fs::read_to_string(format!("/sys/class/block/{disk}/queue/logical_block_size")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(512);
        let mut head = vec![0u8; lba * 34 + 128 * 1024];
        let mut f = File::open(format!("/dev/{disk}"))?;
        let mut got = 0;
        while got < head.len() {
            match f.read(&mut head[got..])? {
                0 => break,
                n => got += n,
            }
        }
        gpt_partuuid(&head[..got], number, lba).ok_or_else(|| io::Error::other(format!("{name}: no GPT entry")))
    }

    /// The partition whose GPT unique GUID is `uuid` (`/dev/NAME`), among those the kernel has.
    pub fn find_partition(uuid: &str) -> Option<String> {
        let mut names: Vec<String> = std::fs::read_dir("/sys/class/block").ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names.into_iter().filter(|n| std::path::Path::new(&format!("/sys/class/block/{n}/partition")).exists()).find(|n| partuuid(n).is_ok_and(|u| u.eq_ignore_ascii_case(uuid))).map(|n| format!("/dev/{n}"))
    }

    /// The journal's newest whole copy in `dir`.
    pub fn read_journal(dir: &str) -> Option<Journal> {
        let a = std::fs::read_to_string(format!("{dir}/{}", JOURNAL[0])).ok();
        let b = std::fs::read_to_string(format!("{dir}/{}", JOURNAL[1])).ok();
        Journal::newest([a.as_deref(), b.as_deref()])
    }

    /// The journal taken away, the older copy first: cut between the two, the newer one (which
    /// says where the disk is) is what is left, never the older alone.
    pub fn remove_journal(dir: &str) -> io::Result<()> {
        let newest = read_journal(dir).map(|j| j.file());
        let mut order: Vec<&str> = JOURNAL.iter().copied().filter(|f| Some(*f) != newest).collect();
        order.extend(newest);
        for f in order {
            match std::fs::remove_file(format!("{dir}/{f}")) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            File::open(dir)?.sync_all()?;
        }
        Ok(())
    }

    /// Both copies' files, opened once (no path is looked up while the root is held), with
    /// their folder: the names are on the disk before the first copy is trusted (a power cut
    /// after a new journal was synced file by file left neither name on vfat, 2026-12-16).
    pub struct JournalFiles([File; 2], File);

    impl JournalFiles {
        pub fn open(dir: &str) -> io::Result<JournalFiles> {
            let o = |n: &str| OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(format!("{dir}/{n}"));
            let files = [o(JOURNAL[0])?, o(JOURNAL[1])?];
            let d = File::open(dir)?;
            d.sync_all()?;
            Ok(JournalFiles(files, d))
        }

        /// `j` into its copy, on the disk before this returns (the file, then the folder that
        /// holds its size on vfat).
        pub fn write(&mut self, j: &Journal) -> io::Result<()> {
            let f = &mut self.0[(j.seq % 2) as usize];
            let t = j.to_text();
            f.set_len(0)?;
            f.seek(SeekFrom::Start(0))?;
            f.write_all(t.as_bytes())?;
            f.sync_all()?;
            self.1.sync_all()
        }
    }

    use std::os::unix::fs::PermissionsExt as _;

    /// A file written whole or not at all: beside it, synced, renamed over it, the file synced
    /// again under its new name (vfat writes a renamed file's size into its new directory entry
    /// only then: a power cut 30 s after a rename followed by a sync of the folder alone left the
    /// header file 0 bytes long, 2026-12-16), the folder synced; then read back past the cache
    /// and compared.
    pub fn write_whole(path: &str, bytes: &[u8]) -> io::Result<()> {
        let tmp = format!("{path}.new");
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        OpenOptions::new().write(true).open(path)?.sync_all()?;
        if let Some(dir) = std::path::Path::new(path).parent() {
            File::open(dir)?.sync_all()?;
        }
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        if read_direct(path)? != bytes {
            return Err(io::Error::other(format!("{path} does not read back from the disk as written")));
        }
        Ok(())
    }

    /// A file read from the disk itself, not the page cache (O_DIRECT, in aligned blocks; else
    /// the cache dropped for it first, where O_DIRECT is refused).
    pub fn read_direct(path: &str) -> io::Result<Vec<u8>> {
        let len = std::fs::metadata(path)?.len() as usize;
        let mut f = match OpenOptions::new().read(true).custom_flags(O_DIRECT).open(path) {
            Ok(f) => f,
            Err(_) => {
                let _ = std::fs::write("/proc/sys/vm/drop_caches", "1");
                return std::fs::read(path);
            }
        };
        let mut raw = vec![0u8; len.div_ceil(4096) * 4096 + 4096];
        let at = raw.as_ptr().align_offset(4096);
        let end = at + len.div_ceil(4096) * 4096;
        let mut got = 0;
        while got < len {
            match f.read(&mut raw[at + got..end]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.raw_os_error() == Some(22) && got == 0 => {
                    // EINVAL: this file system takes no O_DIRECT reads
                    let _ = std::fs::write("/proc/sys/vm/drop_caches", "1");
                    return std::fs::read(path);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(raw[at..at + got.min(len)].to_vec())
    }

    /// Reading and writing past the page cache (O_DIRECT): the plain partition and the root's
    /// encrypted place are one disk seen two ways, and neither may answer from a stale copy.
    pub struct DevMover {
        plain: File,
        crypt: File,
        /// A buffer aligned to 4096 bytes (O_DIRECT's rule), CHUNK long, within `raw`.
        raw: Vec<u8>,
        at: usize,
    }

    impl DevMover {
        pub fn open(partition: &str, crypt: &str) -> io::Result<DevMover> {
            let o = |p: &str| OpenOptions::new().read(true).write(true).custom_flags(O_DIRECT).open(p);
            let raw = vec![0u8; CHUNK as usize + 4096];
            let at = raw.as_ptr().align_offset(4096);
            Ok(DevMover { plain: o(partition)?, crypt: o(crypt)?, raw, at })
        }

        fn io(f: &mut File, at: u64, buf: &mut [u8], write: bool) -> io::Result<()> {
            f.seek(SeekFrom::Start(at))?;
            if write { f.write_all(buf) } else { f.read_exact(buf) }
        }

        fn read(&mut self, crypt: bool, at: u64, buf: &mut [u8]) -> io::Result<()> {
            let n = buf.len();
            let a = self.at;
            let f = if crypt { &mut self.crypt } else { &mut self.plain };
            Self::io(f, at, &mut self.raw[a..a + n], false)?;
            buf.copy_from_slice(&self.raw[a..a + n]);
            Ok(())
        }

        fn write(&mut self, crypt: bool, at: u64, buf: &[u8]) -> io::Result<()> {
            let n = buf.len();
            let a = self.at;
            self.raw[a..a + n].copy_from_slice(buf);
            let f = if crypt { &mut self.crypt } else { &mut self.plain };
            Self::io(f, at, &mut self.raw[a..a + n], true)
        }
    }

    impl Drop for DevMover {
        fn drop(&mut self) {
            self.raw.fill(0);
        }
    }

    impl Mover for DevMover {
        fn plain_read(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            self.read(false, at, buf)
        }
        fn plain_write(&mut self, at: u64, buf: &[u8]) -> io::Result<()> {
            self.write(false, at, buf)
        }
        fn crypt_read(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            self.read(true, at, buf)
        }
        fn crypt_write(&mut self, at: u64, buf: &[u8]) -> io::Result<()> {
            self.write(true, at, buf)
        }
        fn sync(&mut self) -> io::Result<()> {
            self.crypt.sync_data()?;
            self.plain.sync_data()
        }
    }

    /// phai-move (the whole file system's encrypted place) and phai-root (the table at the
    /// journal's boundary) made, at boot, from the volume key; `partition` is /dev/NAME.
    pub fn activate(j: &Journal, cipher: &str, key: &Secret, partition: &str, sector_size: u32) -> Result<()> {
        let dev = sys::dev_of(partition)?;
        for (name, t) in [
            (MOVE, vec![(dm::Target { start: 0, length: j.fs_bytes / 512, kind: "crypt".into() }, dm::Crypt { cipher, key, iv_offset: 0, device: &dev, offset: SHIFT / 512, sector_size, allow_discards: false }.params())]),
            (ROOT, targets(j, cipher, key, &dev, sector_size)),
        ] {
            if sys::status(name)?.is_some() {
                return Err(Error::Unsupported(format!("/dev/mapper/{name} is already there")));
            }
            let (_, minor) = sys::create(name, &dm::luks_uuid(&j.luks_uuid, name))?;
            if let Err(e) = sys::load(name, &t, true, false).and_then(|_| sys::resume(name)) {
                let _ = sys::remove(name);
                if name == ROOT {
                    let _ = sys::remove(MOVE);
                }
                return Err(Error::Io(e));
            }
            sys::link_node(name, minor)?;
        }
        Ok(())
    }

    /// The cipher, key and sector size phai-move was loaded with (the key read back from the
    /// kernel, held only as a Secret).
    pub fn move_key() -> Result<(String, Secret, u32)> {
        let t = sys::table(MOVE, true)?;
        let (_, _, kind, params) = t.into_iter().next().ok_or_else(|| Error::Unsupported("phai-move has no table".into()))?;
        let mut params = params.into_bytes();
        let r = (|| {
            if kind != "crypt" {
                return Err(Error::Unsupported(format!("phai-move is {kind}")));
            }
            let text = std::str::from_utf8(&params).map_err(|_| Error::Corrupt("table".into()))?;
            let mut w = text.split_whitespace();
            let cipher = w.next().unwrap_or("").to_string();
            let hex = w.next().unwrap_or("");
            let key: Option<Vec<u8>> = (hex.len() % 2 == 0).then(|| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect()).flatten();
            let key = key.ok_or_else(|| Error::Corrupt("phai-move's key".into()))?;
            let sector = text.split_whitespace().find_map(|x| x.strip_prefix("sector_size:")).and_then(|x| x.parse().ok()).unwrap_or(512);
            Ok((cipher, Secret::new(key), sector))
        })();
        params.fill(0);
        r
    }

    /// The device phai-root is on (`MAJ:MIN` of its first target) as /dev/NAME.
    pub fn root_partition() -> Result<String> {
        let t = sys::table(ROOT, false)?;
        let (_, _, _, p) = t.first().ok_or_else(|| Error::Unsupported("phai-root has no table".into()))?;
        let w: Vec<&str> = p.split_whitespace().collect();
        // linear: DEV OFFSET; crypt: CIPHER KEY IV DEV OFFSET ...
        let dev = w.iter().find(|x| x.contains(':') && x.split(':').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))).ok_or_else(|| Error::Corrupt("phai-root's device".into()))?;
        let link = std::fs::canonicalize(format!("/sys/dev/block/{dev}"))?;
        Ok(format!("/dev/{}", link.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
    }

    /// Moves every chunk, the root held for each step only; `progress` is told after each step
    /// (the root running again). Stops at the first error with the root resumed: the journal
    /// says where to go on from.
    pub fn run(esp: &str, mut progress: impl FnMut(&Journal)) -> Result<Journal> {
        let mut j = read_journal(esp).ok_or_else(|| Error::Unsupported(format!("no journal in {esp}")))?;
        if j.stage != Stage::Move {
            return Ok(j);
        }
        let part = root_partition()?;
        let (cipher, key, sector) = move_key()?;
        let dev = sys::dev_of(&part)?;
        let mut files = JournalFiles::open(esp)?;
        let mut mover = DevMover::open(&part, &format!("/dev/mapper/{MOVE}"))?;
        let mut buf = Vec::with_capacity(CHUNK as usize);
        if j.direction == Direction::Decrypt && j.boundary < SHIFT {
            // the first steps write over the header in front: from then on the file is the only
            // copy of the keyslots, so it is read from the disk itself first
            let file = format!("{esp}/{HEADER_FILE}");
            let bytes = read_direct(&file)?;
            check_header_file(&bytes, &j.luks_uuid).map_err(|e| Error::Corrupt(format!("{file} on the disk: {e}; the header in front is kept, nothing moved")))?;
        }
        sys::lock_memory()?;
        loop {
            // the root held: what is in its cache written first, nothing new until resumed
            sys::suspend(ROOT)?;
            let held = (|| -> Result<Option<Journal>> {
                let Some(next) = step(&j, &mut mover, &mut buf)? else { return Ok(None) };
                files.write(&next)?;
                sys::load(ROOT, &targets(&next, &cipher, &key, &dev, sector), true, false)?;
                Ok(Some(next))
            })();
            // resumed whatever happened (a held root is a stopped machine)
            let resumed = sys::resume(ROOT);
            match held {
                Ok(Some(next)) => j = next,
                Ok(None) => return Ok(j),
                Err(e) => return Err(e),
            }
            resumed?;
            progress(&j);
            if j.stage == Stage::Finish {
                return Ok(j);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_crypto::aes::Xts;

    /// The partition and dm-crypt over it, in memory: the crypt side's sector k is XTS with IV k
    /// at SHIFT + 512 k, as the finished disk's mapping. `cut` writes: after that many bytes of
    /// writing, nothing more reaches the disk (the power is gone) and every call fails.
    struct Sim {
        disk: Vec<u8>,
        xts: Xts,
        cut: Option<usize>,
    }

    impl Sim {
        fn alive(&mut self, n: usize) -> std::io::Result<usize> {
            match self.cut {
                Some(0) => Err(std::io::Error::other("power cut")),
                Some(c) => {
                    self.cut = Some(c.saturating_sub(n));
                    Ok(c.min(n))
                }
                None => Ok(n),
            }
        }
    }

    impl Mover for Sim {
        fn plain_read(&mut self, at: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.alive(0)?;
            buf.copy_from_slice(&self.disk[at as usize..at as usize + buf.len()]);
            Ok(())
        }
        fn plain_write(&mut self, at: u64, buf: &[u8]) -> std::io::Result<()> {
            let n = self.alive(buf.len())?;
            self.disk[at as usize..at as usize + n].copy_from_slice(&buf[..n]);
            if n < buf.len() { Err(std::io::Error::other("power cut")) } else { Ok(()) }
        }
        fn crypt_read(&mut self, at: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.alive(0)?;
            let p = (SHIFT + at) as usize;
            buf.copy_from_slice(&self.disk[p..p + buf.len()]);
            self.xts.decrypt_sectors(at / 512, 512, buf);
            Ok(())
        }
        fn crypt_write(&mut self, at: u64, buf: &[u8]) -> std::io::Result<()> {
            let mut e = buf.to_vec();
            self.xts.encrypt_sectors(at / 512, 512, &mut e);
            let n = self.alive(e.len())?;
            let p = (SHIFT + at) as usize;
            self.disk[p..p + n].copy_from_slice(&e[..n]);
            if n < e.len() { Err(std::io::Error::other("power cut")) } else { Ok(()) }
        }
        fn sync(&mut self) -> std::io::Result<()> {
            self.alive(0).map(|_| ())
        }
    }

    /// What the file system sees through the table at the journal's boundary, bytes [a, b).
    fn seen(sim: &Sim, j: &Journal, a: u64, b: u64) -> Vec<u8> {
        let (a, b) = (a.min(j.fs_bytes), b.min(j.fs_bytes));
        let mut out = Vec::with_capacity((b - a) as usize);
        let k = j.boundary.clamp(a, b);
        out.extend_from_slice(&sim.disk[a as usize..k as usize]);
        let mut e = sim.disk[(SHIFT + k) as usize..(SHIFT + b) as usize].to_vec();
        sim.xts.decrypt_sectors(k / 512, 512, &mut e);
        out.extend_from_slice(&e);
        out
    }

    /// The chunks on both sides of the boundary are what the file system had (the whole of it is
    /// checked at the ends: every byte once through every place it passes).
    fn near(sim: &Sim, j: &Journal, fs: &[u8]) -> bool {
        let (a, b) = (j.boundary.saturating_sub(2 * CHUNK), (j.boundary + 2 * CHUNK).min(j.fs_bytes));
        seen(sim, j, a, b) == fs[a as usize..b as usize]
    }

    /// Run to the end, the power cut at the `cuts` given (bytes of writing into the run), each
    /// time picked up again from the journal as the boot would: after every step the file system
    /// sees exactly what it had.
    fn run(sim: &mut Sim, mut j: Journal, fs: &[u8], cuts: &[usize]) -> Journal {
        let mut buf = Vec::new();
        let mut cuts = cuts.iter();
        sim.cut = cuts.next().copied();
        let mut steps = 0;
        loop {
            steps += 1;
            assert!(steps < 10_000);
            match step(&j, sim, &mut buf) {
                Ok(Some(next)) => {
                    // the journal written (2 copies, never over the one it follows), then the table
                    let copies = [Some(j.to_text()), Some(next.to_text())];
                    let back = Journal::newest([copies[0].as_deref(), copies[1].as_deref()]).unwrap();
                    assert_eq!(back, next);
                    j = next;
                    assert!(near(sim, &j, fs), "after the step to {}", j.boundary);
                }
                Ok(None) => {
                    assert!(seen(sim, &j, 0, j.fs_bytes) == fs, "at the end");
                    return j;
                }
                Err(_) => {
                    // the power came back: the journal is the one before this step
                    assert!(near(sim, &j, fs), "after a cut at {}", j.boundary);
                    sim.cut = cuts.next().copied();
                }
            }
        }
    }

    #[test]
    fn encrypt_and_decrypt_in_place_through_power_cuts() {
        // not whole chunks, not whole blocks; smaller than Journal::new takes (64 MiB), so the
        // test stays within seconds: four chunks, the first one short, are every case there is
        let part = SHIFT + 3 * CHUNK + 12 * 1024 + 7 * 512;
        let j0 = Journal::new(Direction::Encrypt, "2391171d-bd7a-4251-a738-897d19dfdce0", "9fed0dae-b364-41ed-8f77-4858f4407132", part + (64 << 20)).unwrap();
        assert_eq!((j0.stage, j0.boundary, j0.done()), (Stage::Shrink, j0.fs_bytes, 0.0));
        let mut j = Journal { part_bytes: part, fs_bytes: 3 * CHUNK + 12 * 1024, boundary: 3 * CHUNK + 12 * 1024, ..j0 };
        let mut fs = vec![0u8; j.fs_bytes as usize];
        let mut x = 0x2545F4914F6CDD1Du64;
        for b in fs.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = x as u8;
        }
        let mut disk = vec![0xEEu8; part as usize];
        disk[..fs.len()].copy_from_slice(&fs);
        let key: Vec<u8> = (0..64u8).map(|i| i.wrapping_mul(7).wrapping_add(1)).collect();
        let mut sim = Sim { disk, xts: Xts::new(&key).unwrap(), cut: None };
        j.stage = Stage::Move;
        // cut in the middle of a chunk's writing, just at its end, before its sync, again at once
        let half = (CHUNK / 2) as usize;
        let j = run(&mut sim, j, &fs, &[half, CHUNK as usize, CHUNK as usize + 1, 0, 2 * CHUNK as usize - 512]);
        assert_eq!((j.stage, j.boundary, j.done()), (Stage::Finish, 0, 1.0));
        // the whole file system is now the encrypted data segment, as a LUKS2 disk's
        let mut e = sim.disk[SHIFT as usize..(SHIFT + j.fs_bytes) as usize].to_vec();
        sim.xts.decrypt_sectors(0, 512, &mut e);
        assert_eq!(e, fs);
        assert!(sim.disk[SHIFT as usize..SHIFT as usize + 4096] != fs[..4096], "encrypted on the disk");

        // and back
        let d0 = Journal::new(Direction::Decrypt, &j.partuuid, &j.luks_uuid, part + (64 << 20)).unwrap();
        assert_eq!((d0.stage, d0.boundary, d0.done()), (Stage::Move, 0, 0.0));
        let d = Journal { seq: j.seq + 1, part_bytes: part, fs_bytes: j.fs_bytes, ..d0 };
        let d = run(&mut sim, d, &fs, &[CHUNK as usize + 3, 0, 2 * CHUNK as usize]);
        assert_eq!((d.stage, d.boundary), (Stage::Finish, d.fs_bytes));
        assert_eq!(&sim.disk[..fs.len()], &fs[..]);
    }

    /// A partition's GPT unique GUID, as blkid writes PARTUUID (the first three fields' bytes
    /// turned round).
    #[test]
    fn a_partitions_gpt_guid() {
        let mut d = vec![0u8; 34 * 512];
        d[512..520].copy_from_slice(b"EFI PART");
        d[512 + 72..512 + 80].copy_from_slice(&2u64.to_le_bytes());
        d[512 + 80..512 + 84].copy_from_slice(&128u32.to_le_bytes());
        d[512 + 84..512 + 88].copy_from_slice(&128u32.to_le_bytes());
        let g = [0x1d, 0x17, 0x91, 0x23, 0x7a, 0xbd, 0x51, 0x42, 0xa7, 0x38, 0x89, 0x7d, 0x19, 0xdf, 0xdc, 0xe0];
        d[1024 + 128 + 16..1024 + 128 + 32].copy_from_slice(&g);
        assert_eq!(gpt_partuuid(&d, 2, 512).as_deref(), Some("2391171d-bd7a-4251-a738-897d19dfdce0"));
        assert_eq!(gpt_partuuid(&d, 1, 512), None, "an empty entry");
        assert_eq!(gpt_partuuid(&d, 0, 512), None);
        assert_eq!(gpt_partuuid(&d, 129, 512), None);
        assert_eq!(gpt_partuuid(&d[..1024 + 128], 2, 512), None, "cut short");
        d[512] = b'X';
        assert_eq!(gpt_partuuid(&d, 2, 512), None);
    }

    /// The journal: written and read back the same; a copy torn or changed is not taken, the
    /// newer whole one is; lies about sizes are refused.
    #[test]
    fn the_journal() {
        let j = Journal::new(Direction::Encrypt, "2391171D-BD7A-4251-A738-897D19DFDCE0", "9fed0dae-b364-41ed-8f77-4858f4407132", 20 << 30).unwrap();
        assert_eq!(j.partuuid, "2391171d-bd7a-4251-a738-897d19dfdce0");
        let t = j.to_text();
        assert_eq!(Journal::parse(&t), Some(j.clone()));
        let k = j.after((j.fs_bytes - CHUNK, j.fs_bytes));
        assert_eq!((k.seq, k.boundary), (2, j.fs_bytes - CHUNK));
        assert_ne!(j.file(), k.file());
        let kt = k.to_text();
        assert_eq!(Journal::newest([Some(&t), Some(&kt)]), Some(k.clone()));
        // the newer copy torn half way: the older is taken
        assert_eq!(Journal::newest([Some(&t), Some(&kt[..kt.len() / 2])]), Some(j.clone()));
        assert_eq!(Journal::newest([None, Some(&t)]), Some(j.clone()));
        assert_eq!(Journal::newest([None, None]), None);
        // one figure changed without its checksum
        assert_eq!(Journal::parse(&kt.replace("boundary 2", "boundary 1")), None);
        // a sound checksum over unsound figures
        let lie = |body: String| format!("{body}sha256 {}\n", hex(&phai_crypto::Sha256::digest(body.as_bytes())));
        let body = kt[..kt.rfind("sha256 ").unwrap()].to_string();
        assert!(Journal::parse(&lie(body.clone())).is_some());
        assert_eq!(Journal::parse(&lie(body.replace(&format!("boundary {}", k.boundary), &format!("boundary {}", k.fs_bytes + 512)))), None);
        assert_eq!(Journal::parse(&lie(body.replace(&format!("part {}", k.part_bytes), "part 4096"))), None);
        assert_eq!(Journal::parse(&lie(body.replace("direction encrypt", "direction sideways"))), None);
        // too small to encrypt
        assert!(Journal::new(Direction::Encrypt, "a", "b", SHIFT + 1024 * 1024).is_err());
    }

    /// The root's table at each point: plain below the boundary, encrypted above with its IVs
    /// from the file system's start; one target at either end.
    #[test]
    fn the_roots_table() {
        let key = Secret::new(vec![0x11; 64]);
        let mut j = Journal::new(Direction::Encrypt, "2391171d-bd7a-4251-a738-897d19dfdce0", "9fed0dae-b364-41ed-8f77-4858f4407132", SHIFT + (64 << 20)).unwrap();
        let t = targets(&j, "aes-xts-plain64", &key, "8:18", 512);
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].0.start, t[0].0.length, t[0].0.kind.as_str(), t[0].1.bytes()), (0, 131072, "linear", &b"8:18 0"[..]));
        j.boundary = 4 << 20;
        let t = targets(&j, "aes-xts-plain64", &key, "8:18", 512);
        assert_eq!((t[1].0.start, t[1].0.length, t[1].0.kind.as_str()), (8192, 122880, "crypt"));
        let p = String::from_utf8(t[1].1.bytes().to_vec()).unwrap();
        assert!(p.starts_with("aes-xts-plain64 1111") && p.ends_with(" 8192 8:18 40960"), "{p}");
        j.boundary = 0;
        let t = targets(&j, "aes-xts-plain64", &key, "8:18", 512);
        assert_eq!((t.len(), t[0].0.start, t[0].0.length, t[0].0.kind.as_str()), (1, 0, 131072, "crypt"));
    }

    /// The header for encrypting in place: exactly the shift long, opened by its password,
    /// refused by programs that do not know the requirement, taken by Phai, and whole again
    /// without it at the end.
    #[test]
    fn the_header_file() {
        let opts = FormatOptions { kdf: crate::luks::NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations: 1000 }, digest_iterations: 1000, label: "phai-root".into(), ..FormatOptions::default() };
        let rk = crate::recovery::from_bytes(&[7; 16]);
        let kdf = crate::luks::NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations: 1000 };
        let (bytes, l, key) = new_header(&opts, b"phai-\xe0\xb9\x84\xe0\xb8\x9c\xe0\xb9\x88", Some((rk.bytes(), kdf))).unwrap();
        assert_eq!(bytes.len() as u64, SHIFT);
        assert_eq!(l.meta.config.requirements, vec![REQUIREMENT.to_string()]);
        assert!(l.meta.unknown_requirements().is_empty());
        assert_eq!(layout(&l).unwrap(), ("aes-xts-plain64".to_string(), 512));
        let mut back = check_header_file(&bytes, &l.header.uuid).unwrap();
        let mut v = bytes.clone();
        v.resize((SHIFT + (1 << 20)) as usize, 0);
        let (_, k2) = back.unlock(&mut v, "phai-ไผ่".as_bytes(), &crate::luks::Limits::default()).unwrap();
        assert_eq!(k2.bytes(), key.bytes());
        // the recovery key opens it too, from its own keyslot
        let (slot, k3) = back.unlock(&mut v, rk.bytes(), &crate::luks::Limits::default()).unwrap();
        assert_eq!((slot, k3.bytes()), (1, key.bytes()));
        assert!(check_header_file(&bytes, "00000000-0000-0000-0000-000000000000").is_err());
        assert!(check_header_file(&bytes[..4096], &l.header.uuid).is_err());
        set_requirement(&mut back, &mut v, false).unwrap();
        assert!(Luks::read(&mut v).unwrap().meta.config.requirements.is_empty());
    }
}
