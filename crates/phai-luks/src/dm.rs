//! dm-crypt through device-mapper's ioctls (ข2): no libdevmapper, no dmsetup.
//!
//! From the kernel's include/uapi/linux/dm-ioctl.h (struct dm_ioctl, 312 bytes; struct
//! dm_target_spec, 40 bytes; the commands DM_DEV_CREATE, DM_TABLE_LOAD, DM_DEV_SUSPEND,
//! DM_DEV_REMOVE, DM_TABLE_STATUS, DM_LIST_VERSIONS) and Documentation/admin-guide/
//! device-mapper/dm-crypt.rst (the `crypt` target's table: cipher, key, iv_offset, device,
//! offset, optional arguments).
//!
//! The sectors' encryption is the kernel's (docs/disk-encryption.md): Phai hands it the key
//! once, in a table loaded with DM_SECURE_DATA_FLAG (the kernel wipes its copy of the ioctl's
//! buffer), and wipes its own buffer after.
//!
//! The bytes of every ioctl are built and read by plain functions here, tested on any machine;
//! only [`sys`] calls the kernel (Linux).

use crate::Secret;

/// dm-ioctl.h's version this was written from: 4.x (any 4 kernel answers).
pub const VERSION: [u32; 3] = [4, 0, 0];
pub const IOCTL_SIZE: usize = 312;
pub const SPEC_SIZE: usize = 40;
pub const NAME_LEN: usize = 128;
pub const UUID_LEN: usize = 129;

// flags (dm-ioctl.h)
pub const READONLY_FLAG: u32 = 1 << 0;
pub const SUSPEND_FLAG: u32 = 1 << 1;
pub const STATUS_TABLE_FLAG: u32 = 1 << 4;
pub const ACTIVE_PRESENT_FLAG: u32 = 1 << 5;
pub const BUFFER_FULL_FLAG: u32 = 1 << 8;
pub const SECURE_DATA_FLAG: u32 = 1 << 15;

// commands (enum in dm-ioctl.h)
pub const DEV_CREATE: u32 = 3;
pub const DEV_REMOVE: u32 = 4;
pub const DEV_SUSPEND: u32 = 6;
pub const DEV_STATUS: u32 = 7;
pub const TABLE_LOAD: u32 = 9;
pub const TABLE_STATUS: u32 = 12;

/// _IOWR(0xfd, cmd, struct dm_ioctl): direction read|write (3) in bits 30-31, the size in bits
/// 16-29, the type 0xfd in bits 8-15.
pub fn request(cmd: u32) -> u64 {
    (3u64 << 30) | ((IOCTL_SIZE as u64) << 16) | (0xfd << 8) | cmd as u64
}

/// One line of a table: a target over `length` 512-byte sectors from `start`. Its parameters
/// travel apart, as a [`Secret`] (a crypt target's hold the key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub start: u64,
    pub length: u64,
    pub kind: String,
}

/// What dm-crypt is told for one segment (dm-crypt.rst).
pub struct Crypt<'a> {
    /// "aes-xts-plain64".
    pub cipher: &'a str,
    pub key: &'a Secret,
    /// iv_offset: added to the sector number for the IV.
    pub iv_offset: u64,
    /// The device underneath: "major:minor" or a path.
    pub device: &'a str,
    /// Where the data starts on it, in 512-byte sectors.
    pub offset: u64,
    /// The encryption unit: 512 or larger. The IV still counts 512-byte sectors (no
    /// `iv_large_sectors`), as cryptsetup sets up LUKS2 (interop.sh C).
    pub sector_size: u32,
    pub allow_discards: bool,
}

impl Crypt<'_> {
    /// The table's parameter text. It holds the key: built only to be loaded, then wiped.
    pub fn params(&self) -> Secret {
        let mut p = String::new();
        p.push_str(self.cipher);
        p.push(' ');
        for b in self.key.bytes() {
            p.push_str(&format!("{b:02x}"));
        }
        p.push_str(&format!(" {} {} {}", self.iv_offset, self.device, self.offset));
        let mut opts = Vec::new();
        if self.allow_discards {
            opts.push("allow_discards".to_string());
        }
        if self.sector_size != 512 {
            opts.push(format!("sector_size:{}", self.sector_size));
        }
        if !opts.is_empty() {
            p.push_str(&format!(" {} {}", opts.len(), opts.join(" ")));
        }
        Secret::new(p.into_bytes())
    }
}

/// A dm_ioctl buffer for `name` (and `uuid`), with room for `extra` bytes after the struct.
pub fn ioctl_buffer(name: &str, uuid: &str, flags: u32, extra: usize) -> Result<Vec<u8>, String> {
    if name.is_empty() || name.len() >= NAME_LEN || name.contains('/') || name == "." || name == ".." || name.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(format!("a device-mapper name may not be {name:?}"));
    }
    if uuid.len() >= UUID_LEN {
        return Err("device-mapper uuid too long".into());
    }
    let mut b = vec![0u8; IOCTL_SIZE + extra];
    for (i, v) in VERSION.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
    }
    let size = b.len() as u32;
    b[12..16].copy_from_slice(&size.to_ne_bytes()); // data_size
    b[16..20].copy_from_slice(&(IOCTL_SIZE as u32).to_ne_bytes()); // data_start
    b[28..32].copy_from_slice(&flags.to_ne_bytes());
    b[48..48 + name.len()].copy_from_slice(name.as_bytes());
    b[176..176 + uuid.len()].copy_from_slice(uuid.as_bytes());
    Ok(b)
}

/// DM_TABLE_LOAD's buffer: the struct, then each target spec with its NUL-ended parameters
/// padded to 8 bytes (`next` is the distance to the following spec).
pub fn table_buffer(name: &str, targets: &[(Target, Secret)], flags: u32) -> Result<Vec<u8>, String> {
    let mut specs = Vec::new();
    for (t, params) in targets {
        if t.kind.is_empty() || t.kind.len() >= 16 {
            return Err(format!("target type {:?}", t.kind));
        }
        if params.bytes().contains(&0) {
            return Err("a NUL in a target's parameters".into());
        }
        let len = (SPEC_SIZE + params.len() + 1).div_ceil(8) * 8;
        let mut s = vec![0u8; len];
        s[0..8].copy_from_slice(&t.start.to_ne_bytes());
        s[8..16].copy_from_slice(&t.length.to_ne_bytes());
        s[20..24].copy_from_slice(&(len as u32).to_ne_bytes());
        s[24..24 + t.kind.len()].copy_from_slice(t.kind.as_bytes());
        s[SPEC_SIZE..SPEC_SIZE + params.len()].copy_from_slice(params.bytes());
        specs.push(s);
    }
    let extra: usize = specs.iter().map(Vec::len).sum();
    let mut b = ioctl_buffer(name, "", flags, extra)?;
    b[20..24].copy_from_slice(&(targets.len() as u32).to_ne_bytes()); // target_count
    let mut at = IOCTL_SIZE;
    for mut s in specs {
        b[at..at + s.len()].copy_from_slice(&s);
        s.fill(0);
        at += s.len();
    }
    Ok(b)
}

/// The kernel's encoded dev (huge_encode_dev/new_encode_dev) as (major, minor).
pub fn decode_dev(dev: u64) -> (u32, u32) {
    let major = ((dev & 0xfff00) >> 8) as u32;
    let minor = ((dev & 0xff) | ((dev >> 12) & 0xfff00)) as u32;
    (major, minor)
}

/// The targets a DM_TABLE_STATUS answer holds: (start, length, type, text).
pub fn read_targets(b: &[u8]) -> Result<Vec<(u64, u64, String, String)>, String> {
    if b.len() < IOCTL_SIZE {
        return Err("short answer".into());
    }
    let u32_at = |o: usize| u32::from_ne_bytes(b[o..o + 4].try_into().unwrap());
    let count = u32_at(20) as usize;
    let start = u32_at(16) as usize;
    let size = (u32_at(12) as usize).min(b.len());
    let mut out = Vec::new();
    let mut at = start;
    for _ in 0..count {
        if at < start || at + SPEC_SIZE > size {
            return Err("a target past the answer's end".into());
        }
        let s = &b[at..];
        let sector = u64::from_ne_bytes(s[0..8].try_into().unwrap());
        let length = u64::from_ne_bytes(s[8..16].try_into().unwrap());
        let next = u32::from_ne_bytes(s[20..24].try_into().unwrap()) as usize;
        let kind_end = s[24..40].iter().position(|&c| c == 0).unwrap_or(16);
        let kind = String::from_utf8_lossy(&s[24..24 + kind_end]).into_owned();
        let p = &b[at + SPEC_SIZE..size];
        let p_end = p.iter().position(|&c| c == 0).unwrap_or(p.len());
        out.push((sector, length, kind, String::from_utf8_lossy(&p[..p_end]).into_owned()));
        // in an answer `next` is from the start of the data (dm-ioctl.c retrieve_status)
        if next == 0 {
            break;
        }
        at = start + next;
    }
    Ok(out)
}

/// The uuid cryptsetup gives a LUKS2 mapping, so tools that look for it find Phai's too.
pub fn luks_uuid(luks_uuid: &str, name: &str) -> String {
    format!("CRYPT-LUKS2-{}-{}", luks_uuid.replace('-', ""), name)
}

/// The kernel's side (Linux only).
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub mod sys {
    use super::*;
    use std::fs::OpenOptions;
    use std::io;
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
        fn mlockall(flags: i32) -> i32;
        fn statvfs(path: *const u8, buf: *mut u64) -> i32;
    }

    /// This process's memory kept in RAM, now and later (mlockall MCL_CURRENT | MCL_FUTURE): a
    /// program that suspends the device its own file is on must never wait for a page from it.
    pub fn lock_memory() -> io::Result<()> {
        // SAFETY: mlockall(2) takes flags only
        if unsafe { mlockall(1 | 2) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    /// The bytes a person may still write on the file system at `path` (statvfs: f_bavail
    /// blocks of f_frsize).
    pub fn free_bytes(path: &str) -> io::Result<u64> {
        let p = std::ffi::CString::new(path).map_err(io::Error::other)?;
        // struct statvfs (musl and glibc on 64-bit): f_bsize, f_frsize, f_blocks, f_bfree,
        // f_bavail first, all 64-bit; the rest fits in what is left
        let mut b = [0u64; 32];
        // SAFETY: a NUL-terminated path and a buffer larger than struct statvfs (112 bytes)
        if unsafe { statvfs(p.as_ptr() as *const u8, b.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(b[4].saturating_mul(b[1]))
    }

    /// device-mapper's control node; dm-crypt loaded first when it is not there yet (on a running
    /// system, by modprobe; Phai's initramfs loads it itself, and has no modprobe). Said plainly
    /// when there is still none.
    fn control() -> io::Result<std::fs::File> {
        let open = || OpenOptions::new().read(true).write(true).open("/dev/mapper/control");
        match open() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let _ = std::process::Command::new("modprobe").arg("dm_crypt").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
                open().map_err(|_| io::Error::new(io::ErrorKind::NotFound, "device-mapper is not loaded (no /dev/mapper/control: the dm_mod and dm_crypt modules)"))
            }
            r => r,
        }
    }

    /// One ioctl on device-mapper's control device; the buffer gets the kernel's answer.
    pub fn call(cmd: u32, buf: &mut [u8]) -> io::Result<()> {
        assert!(buf.len() >= IOCTL_SIZE);
        let f = control()?;
        // SAFETY: buf is a live, writable buffer of at least IOCTL_SIZE bytes whose data_size
        // field says its true length, so the kernel reads and writes only inside it.
        let r = unsafe { ioctl(f.as_raw_fd(), request(cmd), buf.as_mut_ptr()) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn flags_of(b: &[u8]) -> u32 {
        u32::from_ne_bytes(b[28..32].try_into().unwrap())
    }

    /// A new mapped device with no table yet: its (major, minor).
    pub fn create(name: &str, uuid: &str) -> io::Result<(u32, u32)> {
        let mut b = ioctl_buffer(name, uuid, 0, 0).map_err(io::Error::other)?;
        call(DEV_CREATE, &mut b)?;
        Ok(decode_dev(u64::from_ne_bytes(b[40..48].try_into().unwrap())))
    }

    /// A table loaded (inactive until [`resume`]); with `secure` the kernel wipes its copy.
    pub fn load(name: &str, targets: &[(Target, Secret)], secure: bool, readonly: bool) -> io::Result<()> {
        let flags = if secure { SECURE_DATA_FLAG } else { 0 } | if readonly { READONLY_FLAG } else { 0 };
        let mut b = table_buffer(name, targets, flags).map_err(io::Error::other)?;
        let r = call(TABLE_LOAD, &mut b);
        b.fill(0);
        r
    }

    /// The loaded table made live (DM_DEV_SUSPEND without SUSPEND_FLAG resumes).
    pub fn resume(name: &str) -> io::Result<()> {
        let mut b = ioctl_buffer(name, "", SECURE_DATA_FLAG, 0).map_err(io::Error::other)?;
        call(DEV_SUSPEND, &mut b)
    }

    /// I/O held (and flushed first) until [`resume`].
    pub fn suspend(name: &str) -> io::Result<()> {
        let mut b = ioctl_buffer(name, "", SUSPEND_FLAG, 0).map_err(io::Error::other)?;
        call(DEV_SUSPEND, &mut b)
    }

    pub fn remove(name: &str) -> io::Result<()> {
        let mut b = ioctl_buffer(name, "", SECURE_DATA_FLAG, 0).map_err(io::Error::other)?;
        call(DEV_REMOVE, &mut b)
    }

    /// Whether `name` exists, and its (major, minor) and open count.
    pub fn status(name: &str) -> io::Result<Option<((u32, u32), i32)>> {
        let mut b = ioctl_buffer(name, "", 0, 0).map_err(io::Error::other)?;
        match call(DEV_STATUS, &mut b) {
            Ok(()) => {
                let dev = decode_dev(u64::from_ne_bytes(b[40..48].try_into().unwrap()));
                let open = i32::from_ne_bytes(b[24..28].try_into().unwrap());
                Ok(Some((dev, open)))
            }
            Err(e) if e.raw_os_error() == Some(6) => Ok(None), // ENXIO: no such device
            Err(e) => Err(e),
        }
    }

    /// The live table's lines; the key is shown only when `keys` (dmsetup --showkeys).
    pub fn table(name: &str, keys: bool) -> io::Result<Vec<(u64, u64, String, String)>> {
        let mut size = 16 * 1024;
        loop {
            let flags = STATUS_TABLE_FLAG | if keys { SECURE_DATA_FLAG } else { 0 };
            let mut b = ioctl_buffer(name, "", flags, size).map_err(io::Error::other)?;
            call(TABLE_STATUS, &mut b)?;
            if flags_of(&b) & BUFFER_FULL_FLAG != 0 && size < 1 << 20 {
                size *= 4;
                continue;
            }
            let t = read_targets(&b).map_err(io::Error::other);
            b.fill(0);
            return t;
        }
    }

    /// /dev/mapper/NAME, a link to the dm-N node devtmpfs made, as udev would have it.
    pub fn link_node(name: &str, minor: u32) -> io::Result<()> {
        let path = format!("/dev/mapper/{name}");
        let _ = std::fs::remove_file(&path);
        std::os::unix::fs::symlink(format!("../dm-{minor}"), &path)
    }

    pub fn unlink_node(name: &str) {
        let _ = std::fs::remove_file(format!("/dev/mapper/{name}"));
    }

    /// The "major:minor" of a block device, for a table.
    pub fn dev_of(path: &str) -> io::Result<String> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let m = std::fs::metadata(path)?;
        if !m.file_type().is_block_device() {
            return Err(io::Error::other(format!("{path} is not a block device")));
        }
        let d = m.rdev();
        // glibc's and musl's dev_t: gnu_dev_major/minor
        let major = ((d >> 32) & 0xffff_f000) | ((d >> 8) & 0xfff);
        let minor = ((d >> 12) & 0xffff_ff00) | (d & 0xff);
        Ok(format!("{major}:{minor}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_numbers() {
        // _IOWR(0xfd, 9, struct dm_ioctl) as strace shows DM_TABLE_LOAD: 0xc138fd09
        assert_eq!(request(TABLE_LOAD), 0xc138fd09);
        assert_eq!(request(DEV_CREATE), 0xc138fd03);
        assert_eq!(request(DEV_SUSPEND), 0xc138fd06);
    }

    /// The crypt target's text as dm-crypt.rst writes it (and dmsetup table --showkeys prints
    /// cryptsetup's).
    #[test]
    fn crypt_params() {
        let key = Secret::new((0..64u8).collect());
        let c = Crypt { cipher: "aes-xts-plain64", key: &key, iv_offset: 0, device: "253:2", offset: 32768, sector_size: 512, allow_discards: false };
        let p = String::from_utf8(c.params().bytes().to_vec()).unwrap();
        let hex: String = (0..64u8).map(|b| format!("{b:02x}")).collect();
        assert_eq!(p, format!("aes-xts-plain64 {hex} 0 253:2 32768"));
        let c = Crypt { sector_size: 4096, allow_discards: true, ..c };
        let p = String::from_utf8(c.params().bytes().to_vec()).unwrap();
        assert!(p.ends_with(" 253:2 32768 2 allow_discards sector_size:4096"), "{p}");
    }

    #[test]
    fn buffers() {
        let b = ioctl_buffer("phai-root", "CRYPT-LUKS2-abc-phai-root", 0, 0).unwrap();
        assert_eq!(b.len(), 312);
        assert_eq!(u32::from_ne_bytes(b[0..4].try_into().unwrap()), 4);
        assert_eq!(u32::from_ne_bytes(b[12..16].try_into().unwrap()), 312);
        assert_eq!(&b[48..57], b"phai-root");
        assert_eq!(&b[176..201], b"CRYPT-LUKS2-abc-phai-root");
        for bad in ["", "a/b", "..", &"x".repeat(128)] {
            assert!(ioctl_buffer(bad, "", 0, 0).is_err(), "{bad:?}");
        }
        let t = Target { start: 0, length: 2048, kind: "crypt".into() };
        let p = Secret::new(b"aes-xts-plain64 00 0 8:1 0".to_vec());
        let b = table_buffer("x", &[(t.clone(), p.clone()), (Target { start: 2048, ..t }, p)], SECURE_DATA_FLAG).unwrap();
        assert_eq!(u32::from_ne_bytes(b[20..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_ne_bytes(b[12..16].try_into().unwrap()) as usize, b.len());
        let next = u32::from_ne_bytes(b[312 + 20..312 + 24].try_into().unwrap()) as usize;
        assert_eq!(next % 8, 0);
        assert_eq!(&b[312 + 24..312 + 29], b"crypt");
        assert_eq!(u64::from_ne_bytes(b[312 + next..312 + next + 8].try_into().unwrap()), 2048);
        assert_eq!(decode_dev((253 << 8) | 2), (253, 2));
        // new_encode_dev: minor's low byte, major << 8, minor's upper bits << 12
        assert_eq!(decode_dev(0x12 | (253 << 8) | (0x300 << 12)), (253, 0x312));
    }
}
