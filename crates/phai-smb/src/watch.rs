//! Watching folders for CHANGE_NOTIFY (MS-SMB2 3.3.5.19): the kernel's inotify(7), one per
//! connection, by raw calls into the C library (no crate; phai_sys::notify, shared with ไฟล์ไผ่). A folder watched by several opens is
//! one watch. Elsewhere than Linux nothing is watched (tests give changes by hand).
//!
//! What if: a folder renamed or deleted while watched (IN_IGNORED: its watch is gone; the opens
//! still pending answer when they close), the kernel's queue overflowing (IN_Q_OVERFLOW: every
//! watcher is told to read its folder again), thousands of changes at once (read in one pass of
//! a 64 KiB buffer, as many passes as there are).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What changed (MS-FSCC 2.7.1's actions; `filter` is the CompletionFilter bits it matches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub dir: PathBuf,
    pub name: String,
    pub action: u32,
    pub filter: u32,
}

pub mod action {
    pub const ADDED: u32 = 1;
    pub const REMOVED: u32 = 2;
    pub const MODIFIED: u32 = 3;
    pub const RENAMED_OLD_NAME: u32 = 4;
    pub const RENAMED_NEW_NAME: u32 = 5;
}

/// CompletionFilter bits (2.2.35).
pub mod filter {
    pub const FILE_NAME: u32 = 0x001;
    pub const DIR_NAME: u32 = 0x002;
    pub const ATTRIBUTES: u32 = 0x004;
    pub const SIZE: u32 = 0x008;
    pub const LAST_WRITE: u32 = 0x010;
    pub const SECURITY: u32 = 0x100;
}

/// An inotify event as a change (None: nothing a client asks about).
pub fn change_of(dir: &Path, mask: u32, name: &str) -> Option<Change> {
    use phai_sys::notify::{IN_ATTRIB, IN_CLOSE_WRITE, IN_CREATE, IN_DELETE, IN_ISDIR, IN_MODIFY, IN_MOVED_FROM, IN_MOVED_TO};
    if name.is_empty() {
        return None;
    }
    let named = if mask & IN_ISDIR != 0 { filter::DIR_NAME } else { filter::FILE_NAME };
    let (action, f) = if mask & IN_CREATE != 0 {
        (action::ADDED, named)
    } else if mask & IN_DELETE != 0 {
        (action::REMOVED, named)
    } else if mask & IN_MOVED_FROM != 0 {
        (action::RENAMED_OLD_NAME, named)
    } else if mask & IN_MOVED_TO != 0 {
        (action::RENAMED_NEW_NAME, named)
    } else if mask & (IN_MODIFY | IN_CLOSE_WRITE) != 0 {
        (action::MODIFIED, filter::SIZE | filter::LAST_WRITE)
    } else if mask & IN_ATTRIB != 0 {
        (action::MODIFIED, filter::ATTRIBUTES | filter::LAST_WRITE | filter::SECURITY)
    } else {
        return None;
    };
    Some(Change { dir: dir.to_path_buf(), name: name.to_string(), action, filter: f })
}

/// What came out of the kernel: changes, and whether its queue overflowed.
#[derive(Default, Debug)]
pub struct Read {
    pub changes: Vec<Change>,
    pub overflow: bool,
}

/// One connection's watches.
#[derive(Default)]
pub struct Watcher {
    fd: Option<phai_sys::notify::Inotify>,
    /// Watch descriptor to folder, and how many opens watch each folder.
    dirs: HashMap<i32, PathBuf>,
    users: HashMap<PathBuf, (i32, usize)>,
}

impl Watcher {
    /// The descriptor to wait on (None: nothing watched yet).
    pub fn fd(&self) -> Option<i32> {
        self.fd.as_ref().map(|i| i.fd())
    }

    /// `dir` (a folder in the share at `root`) watched (once, however many opens ask); false
    /// when the kernel refuses (no right to read it as this thread's person, too many watches,
    /// or no way to it beneath the share: a link on the way is never followed).
    #[cfg(target_os = "linux")]
    pub fn add(&mut self, root: &Path, dir: &Path) -> bool {
        if let Some((_, n)) = self.users.get_mut(dir) {
            *n += 1;
            return true;
        }
        if self.fd.is_none() {
            // IN_NONBLOCK | IN_CLOEXEC
            self.fd = phai_sys::notify::Inotify::new(false);
        }
        let Some(ino) = self.fd.as_ref() else { return false };
        // the folder opened beneath the share (openat2), then watched through its descriptor's
        // own name in /proc: the very folder opened, whatever was swapped in since
        let rel = phai_beneath::relative(root, dir).unwrap_or(Path::new(".."));
        let Ok(f) = phai_beneath::open(root, rel, phai_beneath::How { dir: true, ..phai_beneath::How::PATH }) else { return false };
        let at = format!("/proc/self/fd/{}", std::os::unix::io::AsRawFd::as_raw_fd(&f));
        // names made, removed, moved, written, closed after writing, their attributes; the
        // folder itself only (IN_ONLYDIR), entries unlinked but open left out (IN_EXCL_UNLINK)
        let mask = 0x2 | 0x4 | 0x8 | 0x40 | 0x80 | 0x100 | 0x200 | 0x0100_0000 | 0x0400_0000;
        let Some(wd) = ino.add(Path::new(&at), mask) else { return false };
        self.dirs.insert(wd, dir.to_path_buf());
        self.users.insert(dir.to_path_buf(), (wd, 1));
        true
    }

    #[cfg(not(target_os = "linux"))]
    pub fn add(&mut self, _root: &Path, dir: &Path) -> bool {
        self.users.entry(dir.to_path_buf()).or_insert((0, 0)).1 += 1;
        true
    }

    /// One open no longer watches `dir`; the last takes the watch away.
    pub fn remove(&mut self, dir: &Path) {
        let Some((wd, n)) = self.users.get_mut(dir) else { return };
        *n -= 1;
        if *n > 0 {
            return;
        }
        let wd = *wd;
        self.users.remove(dir);
        self.dirs.remove(&wd);
        if let Some(ino) = &self.fd {
            ino.remove(wd);
        }
    }

    /// How many folders are watched.
    pub fn len(&self) -> usize {
        self.users.len()
    }

    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    /// Everything the kernel has to say now (never waits).
    #[cfg(target_os = "linux")]
    pub fn read(&mut self) -> Read {
        let mut out = Read::default();
        let Some(ino) = &self.fd else { return out };
        for e in ino.read() {
            if e.mask & phai_sys::notify::IN_Q_OVERFLOW != 0 {
                out.overflow = true;
            } else if e.mask & phai_sys::notify::IN_IGNORED != 0 {
                // the folder went; its watch with it
                if let Some(d) = self.dirs.remove(&e.wd) {
                    self.users.remove(&d);
                }
            } else if let Some(c) = self.dirs.get(&e.wd).and_then(|d| change_of(d, e.mask, &e.name)) {
                out.changes.push(c);
            }
        }
        out
    }

    #[cfg(not(target_os = "linux"))]
    pub fn read(&mut self) -> Read {
        Read::default()
    }
}

/// FILE_NOTIFY_INFORMATION entries (MS-FSCC 2.7.1), each on a 4-byte boundary; None when they
/// do not fit in `room` bytes (the client is told to read the folder again).
pub fn entries(changes: &[(u32, String)], room: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for (i, (action, name)) in changes.iter().enumerate() {
        let n = crate::share::utf16(name);
        let start = out.len();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&action.to_le_bytes());
        out.extend_from_slice(&(n.len() as u32).to_le_bytes());
        out.extend_from_slice(&n);
        if i + 1 < changes.len() {
            while out.len() % 4 != 0 {
                out.push(0);
            }
            let next = (out.len() - start) as u32;
            out[start..start + 4].copy_from_slice(&next.to_le_bytes());
        }
    }
    (out.len() <= room).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inotify_events_as_changes() {
        let d = Path::new("/srv/share/docs");
        assert_eq!(change_of(d, 0x100, "ใหม่.txt").map(|c| (c.action, c.filter)), Some((action::ADDED, filter::FILE_NAME)));
        assert_eq!(change_of(d, 0x100 | 0x4000_0000, "งาน").map(|c| (c.action, c.filter)), Some((action::ADDED, filter::DIR_NAME)));
        assert_eq!(change_of(d, 0x200, "a").map(|c| c.action), Some(action::REMOVED));
        assert_eq!(change_of(d, 0x40, "a").map(|c| c.action), Some(action::RENAMED_OLD_NAME));
        assert_eq!(change_of(d, 0x80, "b").map(|c| c.action), Some(action::RENAMED_NEW_NAME));
        assert_eq!(change_of(d, 0x2, "a").map(|c| c.filter), Some(filter::SIZE | filter::LAST_WRITE));
        assert_eq!(change_of(d, 0x4, "a").map(|c| c.filter & filter::ATTRIBUTES), Some(filter::ATTRIBUTES));
        assert_eq!(change_of(d, 0x100, ""), None, "the folder itself");
        assert_eq!(change_of(d, 0x10, "a"), None, "closed without writing: nothing");
    }

    #[test]
    fn notify_entries_laid_out() {
        let e = entries(&[(1, "ก".into()), (2, "ab".into())], 1000).unwrap();
        // first: next at 16 (12 + 2 bytes of name, up to 4), action 1, 2 bytes
        assert_eq!(&e[..12], &[16, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(&e[12..14], &"ก".encode_utf16().next().unwrap().to_le_bytes());
        // the last: next 0
        assert_eq!(&e[16..28], &[0, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0]);
        assert_eq!(e.len(), 32);
        assert_eq!(entries(&[(1, "ก".into()), (2, "ab".into())], 31), None, "too big for the client's buffer");
    }
}
