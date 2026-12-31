//! Phai's install stick made (docs/phai-usb.md): the image written byte for byte, always, so there is no mode to choose
//! wrong; and never to a disk that is not a USB stick.
//!
//! What is the same everywhere is here and tested on disks of memory: which disk may be written ([`refuse`]), what is one of
//! Phai's images ([`image::look`]), and the writing ([`make`]). What an OS does its own way is in `windows.rs` and `linux.rs`:
//! `list()`, the disks; `open()`, one of them held for this program alone; `closed`, let go.
//!
//! What if...
//! - the disk is the machine's own, an external hard disk, or holds the image itself: refused by name, before it is opened;
//! - the stick was changed for another after the person chose it: `open` asks again who it is and refuses ([`Error::Changed`]);
//! - a program uses the stick: the lock is refused, and nothing is forced ([`Error::InUse`]);
//! - it is pulled out, or the image's file changes, halfway: the image's first MiB, without which no firmware starts from the
//!   stick, is written last, and only when the rest was right: a stick half made never looks whole;
//! - the stick says it is larger than it is, or keeps wrong bytes: everything is read back past the OS's cache and compared.

pub mod image;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;
#[cfg(target_os = "linux")]
pub use linux::{list, open};
#[cfg(windows)]
pub use windows::{list, open};

use phai_crypto::Sha256;
use std::fmt;
use std::io::{Read, Seek, SeekFrom};

/// Written and read back in pieces of this size.
pub const PIECE: usize = 1 << 20;
/// The end of the stick made empty: a backup partition table of what was on it before must not outlive it.
const TAIL: u64 = 1 << 20;

/// One disk of this machine, as the OS tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    /// The OS's own path: `\\.\PhysicalDrive1`, `/dev/sdb`.
    pub path: String,
    /// The maker's and the model's names.
    pub name: String,
    pub serial: String,
    pub bytes: u64,
    pub sector: u32,
    /// Reached over USB.
    pub usb: bool,
    /// The device says its medium is removable: a stick does, a USB hard disk does not.
    pub removable: bool,
    pub read_only: bool,
    /// The running system is on it, or uses it.
    pub system: bool,
    /// Where its volumes are seen: `E:\`, `/media/rung/DATA`.
    pub volumes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// This disk is never written; why.
    Refused(&'static str),
    /// The disk is no longer the one that was chosen.
    Changed,
    /// Some program has a file of the stick open.
    InUse,
    /// Writing a disk needs the administrator.
    NotAllowed,
    TooSmall { image: u64, disk: u64 },
    NotPhai(&'static str),
    /// The image's bytes are not those its SHA-256 promised.
    WrongSum,
    /// Read back, the piece at this byte was not what was written.
    Differs(u64),
    Stopped,
    Io { doing: &'static str, at: u64, why: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(why) => write!(f, "this disk is not written: {why}"),
            Error::Changed => write!(f, "the stick is not the one that was chosen: choose again"),
            Error::InUse => write!(f, "a program is using the stick: close it and try again"),
            Error::NotAllowed => write!(f, "writing a stick needs the administrator"),
            Error::TooSmall { image, disk } => write!(f, "the stick holds {} MiB, the image is {} MiB", disk >> 20, image >> 20),
            Error::NotPhai(why) => write!(f, "not an image of Phai's: {why}"),
            Error::WrongSum => write!(f, "the image is damaged: its SHA-256 is another"),
            Error::Differs(at) => write!(f, "the stick is bad: at {at} it gave back other bytes than it was given"),
            Error::Stopped => write!(f, "stopped; the stick does not start a machine"),
            Error::Io { doing, at, why } => write!(f, "{doing} at {at}: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Why this disk is never written, whatever the person says; None: it may be.
pub fn refuse(d: &Disk) -> Option<Error> {
    // The system first: whatever else the disk says of itself, that one weighs most.
    let why = if d.system {
        "the running system is on it"
    } else if !d.usb {
        "it is not on USB"
    } else if !d.removable {
        "it is a hard disk, not a stick"
    } else if d.read_only {
        "it is locked against writing"
    } else if d.bytes == 0 {
        "there is nothing in it"
    } else if d.sector != 512 {
        // The image's partition tables count in blocks of 512: elsewhere no firmware would find them.
        "its blocks are not of 512 bytes"
    } else {
        return None;
    };
    Some(Error::Refused(why))
}

/// The sticks a person may choose from.
pub fn sticks(all: Vec<Disk>) -> Vec<Disk> {
    all.into_iter().filter(|d| refuse(d).is_none()).collect()
}

/// Whether `now` is still the disk that was chosen. The volumes may have come or gone.
pub fn same(chosen: &Disk, now: &Disk) -> bool {
    (&chosen.path, &chosen.name, &chosen.serial, chosen.bytes, chosen.sector) == (&now.path, &now.name, &now.serial, now.bytes, now.sector)
}

/// Bytes at an address a disk opened past the cache takes (4096 is a multiple of every block there is).
pub struct Piece {
    held: Vec<u8>,
    from: usize,
}

impl Piece {
    pub fn new() -> Piece {
        let held = vec![0u8; PIECE + 4096];
        let from = held.as_ptr().align_offset(4096);
        Piece { from: if from <= 4096 { from } else { 0 }, held }
    }

    pub fn all(&mut self) -> &mut [u8] {
        &mut self.held[self.from..self.from + PIECE]
    }
}

impl Default for Piece {
    fn default() -> Piece {
        Piece::new()
    }
}

/// A stick held by this program alone. Offsets and lengths are whole blocks of 512; what fails says why in words.
pub trait Stick {
    fn bytes(&self) -> u64;
    fn write_at(&mut self, at: u64, data: &[u8]) -> Result<(), String>;
    /// From the stick itself, not from the OS's memory of what was written.
    fn read_at(&mut self, at: u64, data: &mut [u8]) -> Result<(), String>;
    fn flush(&mut self) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The image's SHA-256, before anything is written.
    Checking,
    Writing,
    ReadingBack,
}

/// Writes the image and reads it back. `sum`: the SHA-256 it must have. `told` hears how far each step is, and answers
/// false to stop. The SHA-256 of what is on the stick.
pub fn make(from: &mut (impl Read + Seek), sum: Option<[u8; 32]>, to: &mut impl Stick, mut told: impl FnMut(Step, u64, u64) -> bool) -> Result<[u8; 32], Error> {
    let len = image::look(from)?.bytes;
    write(from, len, sum, to, &mut told)
}

/// [`make`] for an image that is no .iso of Phai's (Phai Kernel's own, for trying it): only its SHA-256 says it is the right one,
/// so that is asked for. No window offers this.
pub fn make_by_sum(from: &mut (impl Read + Seek), sum: [u8; 32], to: &mut impl Stick, mut told: impl FnMut(Step, u64, u64) -> bool) -> Result<[u8; 32], Error> {
    let len = from.seek(SeekFrom::End(0)).map_err(|e| Error::Io { doing: "reading the image", at: 0, why: e.to_string() })?;
    if len == 0 || len % 512 != 0 {
        return Err(Error::NotPhai("its length is not of whole blocks"));
    }
    write(from, len, Some(sum), to, &mut told)
}

fn write(from: &mut (impl Read + Seek), len: u64, sum: Option<[u8; 32]>, to: &mut impl Stick, told: &mut impl FnMut(Step, u64, u64) -> bool) -> Result<[u8; 32], Error> {
    let disk = to.bytes();
    if len > disk {
        return Err(Error::TooSmall { image: len, disk });
    }
    let mut p = Piece::new();
    let mut tell = |s, at| if told(s, at, len) { Ok(()) } else { Err(Error::Stopped) };
    let sum = match sum {
        None => None,
        Some(want) => {
            let mut h = Sha256::new();
            rewind(from)?;
            each(len, |at, n| {
                tell(Step::Checking, at)?;
                read(from, at, &mut p.all()[..n])?;
                h.update(&p.all()[..n]);
                Ok(())
            })?;
            if h.finish() != want {
                return Err(Error::WrongSum);
            }
            Some(want)
        }
    };

    let io = |doing, at| move |why| Error::Io { doing, at, why };
    // The old start and the old end go first, so that from here on the stick is nothing until it is Phai's.
    p.all().fill(0);
    to.write_at(0, &p.all()[..(disk.min(PIECE as u64) / 512 * 512) as usize]).map_err(io("writing the stick", 0))?;
    let tail = disk.saturating_sub(TAIL).max(len) / 512 * 512;
    let n = ((disk - tail) / 512 * 512) as usize;
    if n > 0 {
        to.write_at(tail, &p.all()[..n]).map_err(io("writing the stick", tail))?;
    }
    let (mut whole, mut sums) = (Sha256::new(), Vec::with_capacity((len / PIECE as u64) as usize + 1));
    let mut first = Vec::new();
    rewind(from)?;
    each(len, |at, n| {
        tell(Step::Writing, at)?;
        let b = &mut p.all()[..n];
        read(from, at, b)?;
        whole.update(b);
        sums.push(Sha256::digest(b));
        if at == 0 {
            first = b.to_vec();
            return Ok(());
        }
        to.write_at(at, b).map_err(io("writing the stick", at))
    })?;
    let made = whole.finish();
    // The file changed between its check and its writing.
    if sum.is_some_and(|want| want != made) {
        return Err(Error::WrongSum);
    }
    to.flush().map_err(io("writing the stick", len))?;
    p.all()[..first.len()].copy_from_slice(&first);
    to.write_at(0, &p.all()[..first.len()]).map_err(io("writing the stick", 0))?;
    to.flush().map_err(io("writing the stick", 0))?;

    let mut wrong = None;
    let r = each(len, |at, n| {
        tell(Step::ReadingBack, at)?;
        let b = &mut p.all()[..n];
        to.read_at(at, b).map_err(io("reading the stick", at))?;
        if Sha256::digest(b) != sums[(at / PIECE as u64) as usize] {
            wrong = Some(at);
            return Err(Error::Differs(at));
        }
        Ok(())
    });
    if let Err(e) = r {
        // A stick that is not right must not start a machine; one that is only not read to its end is whole as far as known,
        // and nobody knows how far.
        p.all().fill(0);
        let _ = to.write_at(0, &p.all()[..first.len()]).and_then(|_| to.flush());
        return Err(e);
    }
    told(Step::ReadingBack, len, len);
    Ok(made)
}

/// `what` for each piece of `len` bytes: where it is, how long.
fn each(len: u64, mut what: impl FnMut(u64, usize) -> Result<(), Error>) -> Result<(), Error> {
    let mut at = 0;
    while at < len {
        let n = (len - at).min(PIECE as u64);
        what(at, n as usize)?;
        at += n;
    }
    Ok(())
}

fn rewind(from: &mut impl Seek) -> Result<(), Error> {
    from.seek(SeekFrom::Start(0)).map(|_| ()).map_err(|e| Error::Io { doing: "reading the image", at: 0, why: e.to_string() })
}

fn read(from: &mut impl Read, at: u64, b: &mut [u8]) -> Result<(), Error> {
    from.read_exact(b).map_err(|e| Error::Io { doing: "reading the image", at, why: e.to_string() })
}

#[cfg(test)]
mod tests;
