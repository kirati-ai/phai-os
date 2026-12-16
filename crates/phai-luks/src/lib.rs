//! `phai-luks`: Phai's disk encryption (docs/disk-encryption.md, decision 56).
//!
//! Written from the LUKS2 On-Disk Format Specification 1.1.5 (cryptsetup's project, 2026-11-22;
//! `D:\Project.Rust\specs-dl\disk-encryption\luks2_doc_wip.pdf`), never from libcryptsetup's code:
//! - [`header`]: the binary header twice over (2.1), its checksum, the JSON area (2.2), and the
//!   recovery that takes the newer valid copy (4.5);
//! - [`meta`]: the JSON objects (section 3) read as types and checked before use: what a header
//!   says is distrusted, since anyone holding the disk can write it (1.2): areas must lie inside
//!   the keyslots area, costs must stay under what this machine can spend, unknown requirements
//!   make the device read-only (3.5);
//! - [`luks`]: a device as a whole: format (4.1), keyslots added (4.2), opened (4.3) and revoked
//!   (4.4), and the volume key's digest;
//! - [`dm`]: dm-crypt's table and device-mapper's ioctls (linux/dm-ioctl.h), the one place the
//!   kernel does the sectors' encryption (docs/disk-encryption.md: dm-crypt is the kernel's).
//!
//! Every hash, cipher and key derivation is phai-crypto's (Argon2id, PBKDF2, XTS-AES, the AF
//! splitter); random comes only from the kernel (phai_sys::random). Secrets are wiped when
//! dropped ([`Secret`]).

#![deny(unsafe_code)]

pub mod base64;
pub mod dm;
pub mod encrypt;
pub mod header;
pub mod luks;
pub mod meta;
pub mod recovery;
pub mod swap;
pub mod tpm;

pub use luks::Luks;

use std::fmt;
use std::io;

/// Why a device could not be read, opened or changed.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// No LUKS2 header (no magic, or not version 2).
    NotLuks,
    /// A header that breaks the specification or Phai's limits; the text says what.
    Corrupt(String),
    /// Something valid that Phai does not do (a cipher, a KDF, integrity).
    Unsupported(String),
    /// A requirement this program does not know: the device may be looked at, not changed or
    /// activated (LUKS2 3.5).
    ReadOnly(String),
    /// No keyslot opened with what was given.
    WrongPassphrase,
    /// The keyslots area has no room left.
    NoSpace,
    /// Argon2 could not run (its costs, or the machine's memory).
    Kdf(String),
    /// The TPM did not seal or give back a key (ข6); the text says why.
    Tpm(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::NotLuks => write!(f, "not a LUKS2 device"),
            Error::Corrupt(s) => write!(f, "damaged LUKS2 header: {s}"),
            Error::Unsupported(s) => write!(f, "not supported: {s}"),
            Error::ReadOnly(s) => write!(f, "the device needs {s}, which this program does not know: read-only"),
            Error::WrongPassphrase => write!(f, "no keyslot opens with this passphrase"),
            Error::NoSpace => write!(f, "no room left in the keyslots area"),
            Error::Kdf(s) => write!(f, "{s}"),
            Error::Tpm(s) => write!(f, "TPM: {s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Bytes that must not outlive their use: a volume key, a derived key, a passphrase. Zeroed
/// when dropped; never printed by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new(bytes: Vec<u8>) -> Secret {
        Secret(bytes)
    }

    /// `n` random bytes from the kernel.
    pub fn random(n: usize) -> Result<Secret> {
        let mut v = vec![0u8; n];
        phai_sys::random::fill(&mut v)?;
        Ok(Secret(v))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        for b in self.0.iter_mut() {
            // a volatile-free wipe; the bytes are read back once so the stores are not dropped
            *b = 0;
        }
        std::hint::black_box(&self.0);
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret({} bytes)", self.0.len())
    }
}

/// Equal in time that does not depend on where they differ (a digest compared with one made
/// from a guess).
pub fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    std::hint::black_box(d) == 0
}

/// What a LUKS device is read from and written to: a disk, a partition, a file, or memory in
/// the tests. Offsets are bytes from the device's start.
pub trait Disk {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()>;
    /// The device's size in bytes.
    fn size(&mut self) -> io::Result<u64>;
    /// Everything written so far on the medium (fsync).
    fn sync(&mut self) -> io::Result<()>;
}

impl Disk for Vec<u8> {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = offset.checked_add(buf.len() as u64).filter(|&e| e <= self.len() as u64);
        match end {
            Some(e) => {
                buf.copy_from_slice(&self[offset as usize..e as usize]);
                Ok(())
            }
            None => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "read past the device's end")),
        }
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        let end = offset.checked_add(buf.len() as u64).filter(|&e| e <= self.len() as u64);
        match end {
            Some(e) => {
                self[offset as usize..e as usize].copy_from_slice(buf);
                Ok(())
            }
            None => Err(io::Error::new(io::ErrorKind::WriteZero, "write past the device's end")),
        }
    }

    fn size(&mut self) -> io::Result<u64> {
        Ok(self.len() as u64)
    }

    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Disk for std::fs::File {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        self.seek(SeekFrom::Start(offset))?;
        self.read_exact(buf)
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        self.seek(SeekFrom::Start(offset))?;
        self.write_all(buf)
    }

    /// A block device's metadata says 0; its end, found by seeking, is its size.
    fn size(&mut self) -> io::Result<u64> {
        use std::io::{Seek, SeekFrom};
        let here = self.stream_position()?;
        let end = self.seek(SeekFrom::End(0))?;
        self.seek(SeekFrom::Start(here))?;
        Ok(end)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}
