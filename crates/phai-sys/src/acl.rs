//! POSIX ACLs as Linux keeps them (include/uapi/linux/posix_acl_xattr.h): the bytes of the extended
//! attributes `system.posix_acl_access` and `system.posix_acl_default`, read and written on a path
//! without following a link (lgetxattr, lsetxattr, lremovexattr). Shared by the directory's shares
//! (phai-directory, phaid) and a person's folders opened to the people of the machine ([`crate::share`]).
//!
//! The form: a u32 version 2, then entries of u16 tag, u16 perm, u32 id, little-endian, in the
//! order of their tags and then ids. How Linux reads it (fs/posix_acl.c, posix_acl_permission): the
//! owner, then a named user's entry for the caller (and it stops there), then every group entry the
//! caller is in (any that allows, allows; one matched and none allowing denies, "other" is not
//! looked at), then "other". A named entry or the owning group's is cut by the mask.

pub const USER_OBJ: u16 = 0x01;
pub const USER: u16 = 0x02;
pub const GROUP_OBJ: u16 = 0x04;
pub const GROUP: u16 = 0x08;
pub const MASK: u16 = 0x10;
pub const OTHER: u16 = 0x20;
/// The id of an entry that names nobody (the owner, the owning group, the mask, other).
pub const NO_ID: u32 = u32::MAX;
pub const ACCESS: &str = "system.posix_acl_access";
pub const DEFAULT: &str = "system.posix_acl_default";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub tag: u16,
    pub id: u32,
    pub perm: u16,
}

/// The xattr's bytes, the entries sorted as the kernel wants them.
pub fn to_xattr(entries: &[Entry]) -> Vec<u8> {
    let mut sorted = entries.to_vec();
    sorted.sort();
    let mut b = 2u32.to_le_bytes().to_vec();
    for e in &sorted {
        b.extend_from_slice(&e.tag.to_le_bytes());
        b.extend_from_slice(&e.perm.to_le_bytes());
        b.extend_from_slice(&e.id.to_le_bytes());
    }
    b
}

/// The entries of an xattr's bytes; None when they are not version 2 or not whole entries.
pub fn from_xattr(b: &[u8]) -> Option<Vec<Entry>> {
    if b.len() < 4 || (b.len() - 4) % 8 != 0 || u32::from_le_bytes(b[..4].try_into().ok()?) != 2 {
        return None;
    }
    let mut out: Vec<Entry> = b[4..]
        .chunks_exact(8)
        .map(|c| Entry { tag: u16::from_le_bytes([c[0], c[1]]), perm: u16::from_le_bytes([c[2], c[3]]) & 7, id: u32::from_le_bytes([c[4], c[5], c[6], c[7]]) })
        .collect();
    out.sort();
    Some(out)
}

/// The three entries a mode (its low nine bits) is.
pub fn from_mode(mode: u32) -> Vec<Entry> {
    vec![
        Entry { tag: USER_OBJ, id: NO_ID, perm: ((mode >> 6) & 7) as u16 },
        Entry { tag: GROUP_OBJ, id: NO_ID, perm: ((mode >> 3) & 7) as u16 },
        Entry { tag: OTHER, id: NO_ID, perm: (mode & 7) as u16 },
    ]
}

/// The entries with a named group's entry set to `perm` (None: taken out) and the mask made again,
/// the union of the named entries and the owning group (a mask never gives, only cuts; with no
/// named entry left there is no mask, and the ACL is a mode again).
pub fn with_group(entries: &[Entry], gid: u32, perm: Option<u16>) -> Vec<Entry> {
    let mut out: Vec<Entry> = entries.iter().copied().filter(|e| e.tag != MASK && !(e.tag == GROUP && e.id == gid)).collect();
    if let Some(p) = perm {
        out.push(Entry { tag: GROUP, id: gid, perm: p & 7 });
    }
    if out.iter().any(|e| e.tag == USER || e.tag == GROUP) {
        let mask = out.iter().filter(|e| matches!(e.tag, USER | GROUP | GROUP_OBJ)).fold(0, |m, e| m | e.perm);
        out.push(Entry { tag: MASK, id: NO_ID, perm: mask });
    }
    out.sort();
    out
}

/// A named group's entry, if there is one.
pub fn group_perm(entries: &[Entry], gid: u32) -> Option<u16> {
    entries.iter().find(|e| e.tag == GROUP && e.id == gid).map(|e| e.perm)
}

/// As `getfacl` writes it, for the log and the tests.
pub fn text(entries: &[Entry]) -> String {
    let p = |x: u16| format!("{}{}{}", if x & 4 != 0 { 'r' } else { '-' }, if x & 2 != 0 { 'w' } else { '-' }, if x & 1 != 0 { 'x' } else { '-' });
    let mut sorted = entries.to_vec();
    sorted.sort();
    sorted
        .iter()
        .map(|e| match e.tag {
            USER_OBJ => format!("user::{}", p(e.perm)),
            USER => format!("user:{}:{}", e.id, p(e.perm)),
            GROUP_OBJ => format!("group::{}", p(e.perm)),
            GROUP => format!("group:{}:{}", e.id, p(e.perm)),
            MASK => format!("mask::{}", p(e.perm)),
            _ => format!("other::{}", p(e.perm)),
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(unix)]
mod io {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    extern "C" {
        fn lgetxattr(path: *const i8, name: *const i8, value: *mut u8, size: usize) -> isize;
        fn lsetxattr(path: *const i8, name: *const i8, value: *const u8, size: usize, flags: i32) -> i32;
        fn lremovexattr(path: *const i8, name: *const i8) -> i32;
    }
    /// ENODATA (asm-generic/errno.h): no such attribute.
    const ENODATA: i32 = 61;

    fn c(path: &Path) -> std::io::Result<CString> {
        CString::new(path.as_os_str().as_bytes()).map_err(|_| std::io::Error::other("a NUL in the path"))
    }

    /// The ACL `name` of `path` (not following a link), None when it has none (a plain mode).
    pub fn get(path: &Path, name: &str) -> std::io::Result<Option<Vec<super::Entry>>> {
        let (p, n) = (c(path)?, CString::new(name).unwrap());
        // 240 entries at most on ext4: 4 + 8 * 240 bytes is enough, with room to spare
        let mut buf = vec![0u8; 4096];
        // SAFETY: both strings are NUL-terminated and live through the call; the kernel writes at
        // most `buf.len()` bytes into `buf`.
        let r = unsafe { lgetxattr(p.as_ptr().cast(), n.as_ptr().cast(), buf.as_mut_ptr(), buf.len()) };
        if r < 0 {
            let e = std::io::Error::last_os_error();
            return if e.raw_os_error() == Some(ENODATA) { Ok(None) } else { Err(e) };
        }
        buf.truncate(r as usize);
        super::from_xattr(&buf).map(Some).ok_or_else(|| std::io::Error::other("an ACL not in Linux's form"))
    }

    /// Writes the ACL `name` of `path` (not following a link).
    pub fn set(path: &Path, name: &str, entries: &[super::Entry]) -> std::io::Result<()> {
        let (p, n) = (c(path)?, CString::new(name).unwrap());
        let x = super::to_xattr(entries);
        // SAFETY: as in `get`; the kernel reads `x.len()` bytes from `x`.
        let r = unsafe { lsetxattr(p.as_ptr().cast(), n.as_ptr().cast(), x.as_ptr(), x.len(), 0) };
        if r != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// Takes the ACL `name` off `path`; none there is no error.
    pub fn remove(path: &Path, name: &str) -> std::io::Result<()> {
        let (p, n) = (c(path)?, CString::new(name).unwrap());
        // SAFETY: as in `get`.
        let r = unsafe { lremovexattr(p.as_ptr().cast(), n.as_ptr().cast()) };
        if r != 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(ENODATA) {
                return Err(e);
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
pub use io::{get, remove, set};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_both_ways_and_the_mask() {
        let e = with_group(&from_mode(0o750), 990, Some(5));
        assert_eq!(text(&e), "user::rwx,group::r-x,group:990:r-x,mask::r-x,other::---");
        assert_eq!(from_xattr(&to_xattr(&e)).unwrap(), e);
        // a named group that may do more than the owning group: the mask grows to it, the owning
        // group is still what it was (it is cut by the mask, never given by it)
        let e = with_group(&from_mode(0o700), 990, Some(7));
        assert_eq!(text(&e), "user::rwx,group::---,group:990:rwx,mask::rwx,other::---");
        assert_eq!(group_perm(&e, 990), Some(7));
        // taken out again: a mode, no mask
        assert_eq!(with_group(&e, 990, None), from_mode(0o700));
        assert_eq!(from_xattr(&[2, 0, 0, 0, 1]), None, "not whole entries");
        assert_eq!(from_xattr(&[1, 0, 0, 0]), None, "not version 2");
        assert_eq!(from_xattr(&[2, 0, 0, 0]), Some(vec![]));
    }
}
