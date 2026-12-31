//! `phai-bundle`: programs of other Linux families, looked into and unpacked into a folder of their own (the box), for ท1 of
//! docs/universal.md: `.deb`, `.rpm` and AppImages, known by their first bytes; OCI is not read yet.
//!
//! Reading and unpacking run nothing (a package's install scripts are only told of) and ask no network; `run` starts a program of the box
//! in a room where only the box, its own home and the person's folders of work are. No `unsafe`: what needs it is phai-box's.
//! Begun from Gemini Helium's branch helium-universal (2026-12-26): its `ar` and `elf_deps`, its rules for a box; `xz`, `place` and `deb` anew.

#![forbid(unsafe_code)]

pub mod appimage;
pub mod ar;
pub mod deb;
pub mod debian;
pub mod elf_deps;
pub mod pgp;
pub mod place;
pub mod rpm;
pub mod run;
pub mod squash;
pub mod versions;
pub mod xz;

use std::io::{self, Read};
/// SHA-256, piece by piece.
pub use phai_crypto::Sha256 as Sum;

#[derive(Debug)]
pub enum BundleError {
    Io(io::Error),
    BadFormat(&'static str),
    Limit(&'static str),
    /// A name or a link that would leave the box, or a thing no box may hold.
    Unsafe(String),
    /// Known, and not read yet.
    NotYet(&'static str),
}

impl From<io::Error> for BundleError {
    fn from(e: io::Error) -> BundleError {
        BundleError::Io(e)
    }
}

impl std::fmt::Display for BundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BundleError::Io(e) => write!(f, "{e}"),
            BundleError::BadFormat(w) => write!(f, "not a package that can be read: {w}"),
            BundleError::Limit(w) => write!(f, "larger than allowed: {w}"),
            BundleError::Unsafe(w) => write!(f, "refused: {w}"),
            BundleError::NotYet(w) => write!(f, "{w} is not read yet"),
        }
    }
}

impl std::error::Error for BundleError {}

fn rpm(head: &[u8]) -> bool {
    head.starts_with(&[0xED, 0xAB, 0xEE, 0xDB])
}

/// An AppImage: a program (ELF) with its makers' own mark in the bytes ELF leaves free.
fn image(head: &[u8]) -> bool {
    matches!(head, [0x7F, b'E', b'L', b'F', _, _, _, _, b'A', b'I', 1 | 2, ..])
}

/// The forms a package file has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Deb,
    Rpm,
    Image,
}

/// By its first bytes: what is neither of the others is read as a `.deb`, which says so when it is none.
pub fn form<R: Read + io::Seek>(r: &mut R) -> io::Result<Form> {
    let mut head = [0; 11];
    let n = read_up_to(r, &mut head)?;
    r.seek(io::SeekFrom::Start(0))?;
    Ok(if rpm(&head[..n]) { Form::Rpm } else if image(&head[..n]) { Form::Image } else { Form::Deb })
}

/// What a package says of itself: a `.deb`, an `.rpm` or an AppImage.
pub fn look<R: Read + io::Seek>(r: &mut R) -> Result<deb::About, BundleError> {
    match form(r)? {
        Form::Deb => deb::look(r),
        Form::Rpm => rpm::look(r),
        Form::Image => appimage::look(r),
    }
}

/// The package's files into the box.
pub fn unpack<R: Read + io::Seek>(r: &mut R, into: &mut place::Place) -> Result<(), BundleError> {
    match form(r)? {
        Form::Deb => deb::unpack(r, into),
        Form::Rpm => rpm::unpack(r, into),
        Form::Image => appimage::unpack(r, into),
    }
}

/// A file's kind by its first bytes, never by its name.
pub fn known(head: &[u8]) -> Result<(), BundleError> {
    match head {
        _ if head.starts_with(ar::AR_MAGIC) || rpm(head) || image(head) => Ok(()),
        _ => Err(BundleError::BadFormat("neither .deb, .rpm nor AppImage")),
    }
}

pub(crate) fn read_up_to<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(m) => n += m,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}
