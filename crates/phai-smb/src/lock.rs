//! Byte-range locks (MS-SMB2 2.2.26, 3.3.5.14; MS-FSA 2.1.5.7 and 2.1.4.10): one table for the
//! whole server, every connection's opens in it, a file known by its device and inode (two names
//! of the same file share its locks). A range is shared or exclusive; another open's exclusive
//! range refuses its reads and writes, a shared one its writes (2.1.4.10).
//!
//! What if: thousands of locks on one file (each lock looks at that file's ranges only; at most
//! `MAX_PER_FILE`, then refused), a client that never unlocks (its locks go with its open: at
//! CLOSE, at the end of its tree, session or connection), ranges at the end of the 64-bit space
//! (start + length past 2^64 is refused, as MS-FSA says), length 0 (locks nothing and is never
//! in the way, but may be unlocked as it was locked).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// The most ranges on one file at once.
pub const MAX_PER_FILE: usize = 4096;

/// A file, as the kernel knows it.
pub type Key = (u64, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Range {
    owner: u64,
    start: u64,
    len: u64,
    exclusive: bool,
}

impl Range {
    fn overlaps(&self, start: u64, len: u64) -> bool {
        // [start, start + len): an empty range touches nothing
        self.len != 0 && len != 0 && (start as u128) < self.start as u128 + self.len as u128 && (self.start as u128) < start as u128 + len as u128
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another range is in the way (LOCK_NOT_GRANTED / FILE_LOCK_CONFLICT).
    Conflict,
    /// No such range of this open (RANGE_NOT_LOCKED).
    NotLocked,
    /// Past the end of the 64-bit space (INVALID_LOCK_RANGE).
    BadRange,
    /// Too many ranges on the file.
    TooMany,
}

#[derive(Default)]
pub struct Locks {
    files: Mutex<HashMap<Key, Vec<Range>>>,
}

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// A new owner for an open: unique in the whole server, whatever the connection.
pub fn owner() -> u64 {
    NEXT_OWNER.fetch_add(1, Ordering::Relaxed)
}

impl Locks {
    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Vec<Range>>> {
        self.files.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Several ranges taken together for `owner`: all of them, or none (those taken are let go
    /// when a later one is refused, as 3.3.5.14 says).
    pub fn lock(&self, key: Key, owner: u64, ranges: &[(u64, u64, bool)]) -> Result<(), Refused> {
        let mut t = self.table();
        let have = t.entry(key).or_default();
        let before = have.len();
        for &(start, len, exclusive) in ranges {
            let refused = if start as u128 + len as u128 > u64::MAX as u128 + 1 {
                Some(Refused::BadRange)
            } else if have.len() >= MAX_PER_FILE {
                Some(Refused::TooMany)
            } else if have.iter().any(|r| r.overlaps(start, len) && (r.exclusive || exclusive) && !(r.owner == owner && !exclusive)) {
                // MS-FSA: an exclusive range is in everyone's way, its own open's too, except that
                // the open holding it may take a shared range over it
                Some(Refused::Conflict)
            } else {
                None
            };
            if let Some(e) = refused {
                have.truncate(before);
                if have.is_empty() {
                    t.remove(&key);
                }
                return Err(e);
            }
            have.push(Range { owner, start, len, exclusive });
        }
        Ok(())
    }

    /// Ranges let go, each exactly as it was locked; the ones before a refused one stay let go.
    pub fn unlock(&self, key: Key, owner: u64, ranges: &[(u64, u64)]) -> Result<(), Refused> {
        let mut t = self.table();
        let Some(have) = t.get_mut(&key) else { return Err(Refused::NotLocked) };
        let mut result = Ok(());
        for &(start, len) in ranges {
            // the most recent such range: shared ones taken twice need two unlocks
            match have.iter().rposition(|r| r.owner == owner && r.start == start && r.len == len) {
                Some(i) => {
                    have.remove(i);
                }
                None => {
                    result = Err(Refused::NotLocked);
                    break;
                }
            }
        }
        if have.is_empty() {
            t.remove(&key);
        }
        result
    }

    /// Every range of an open, when it closes.
    pub fn release(&self, key: Key, owner: u64) {
        let mut t = self.table();
        if let Some(have) = t.get_mut(&key) {
            have.retain(|r| r.owner != owner);
            if have.is_empty() {
                t.remove(&key);
            }
        }
    }

    /// Whether `owner` may read (or write) [start, start + len): no other open's exclusive range
    /// over it, and to write, no other open's range at all (MS-FSA 2.1.4.10).
    pub fn may(&self, key: Key, owner: u64, start: u64, len: u64, write: bool) -> bool {
        let t = self.table();
        let Some(have) = t.get(&key) else { return true };
        !have.iter().any(|r| r.owner != owner && r.overlaps(start, len) && (r.exclusive || write))
    }

    /// How many files have ranges (for tests and the log).
    pub fn files(&self) -> usize {
        self.table().len()
    }
}

/// An open's place in the table: its file and owner; its ranges go when it is dropped, however
/// the open ends (CLOSE, its tree, its session, the connection).
pub struct Held {
    pub locks: std::sync::Arc<Locks>,
    pub key: Key,
    pub owner: u64,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.locks.release(self.key, self.owner);
    }
}

/// A file's key from its metadata.
#[cfg(unix)]
pub fn key_of(m: &std::fs::Metadata, _path: &std::path::Path) -> Key {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino())
}

/// On Windows (tests only): the path in small letters stands for the file.
#[cfg(not(unix))]
pub fn key_of(_m: &std::fs::Metadata, path: &std::path::Path) -> Key {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut h);
    (0, h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_as_ms_fsa_says() {
        let l = Locks::default();
        let f = (1, 2);
        let (a, b) = (owner(), owner());
        // two shared ranges over each other, from two opens
        assert_eq!(l.lock(f, a, &[(0, 100, false)]), Ok(()));
        assert_eq!(l.lock(f, b, &[(50, 100, false)]), Ok(()));
        // an exclusive one where a shared one is: refused, for anyone
        assert_eq!(l.lock(f, b, &[(10, 5, true)]), Err(Refused::Conflict));
        assert_eq!(l.lock(f, a, &[(10, 5, true)]), Err(Refused::Conflict));
        // reads go on, writes are stopped by another's range, not by one's own when alone
        assert!(l.may(f, a, 0, 10, false));
        assert!(!l.may(f, a, 60, 10, true));
        assert!(l.may(f, a, 0, 10, true));
        // let go exactly as taken
        assert_eq!(l.unlock(f, b, &[(50, 99)]), Err(Refused::NotLocked));
        assert_eq!(l.unlock(f, b, &[(50, 100)]), Ok(()));
        assert_eq!(l.unlock(f, a, &[(0, 100)]), Ok(()));
        assert_eq!(l.files(), 0);
        // exclusive: in the way of another's reads, not its own; its own open may take a shared
        // range over it, another may not
        assert_eq!(l.lock(f, a, &[(0, 10, true)]), Ok(()));
        assert!(!l.may(f, b, 5, 1, false));
        assert!(l.may(f, a, 5, 1, true));
        assert_eq!(l.lock(f, a, &[(0, 10, false)]), Ok(()));
        assert_eq!(l.lock(f, b, &[(0, 10, false)]), Err(Refused::Conflict));
        assert!(l.may(f, b, 10, 100, true));
        // all or none: the second refused, the first let go again
        assert_eq!(l.lock(f, b, &[(100, 10, true), (5, 1, false)]), Err(Refused::Conflict));
        assert!(l.may(f, a, 100, 10, true));
        // an open's ranges go when it closes
        l.release(f, a);
        assert_eq!(l.files(), 0);
        // the end of the space: the last byte may be locked, past it not
        assert_eq!(l.lock(f, a, &[(u64::MAX, 1, true)]), Ok(()));
        assert_eq!(l.lock(f, a, &[(u64::MAX, 2, true)]), Err(Refused::BadRange));
        assert!(!l.may(f, b, u64::MAX - 1, 2, false));
        // length 0 locks nothing, and is let go as it was taken
        assert_eq!(l.lock(f, b, &[(5, 0, true)]), Ok(()));
        assert!(l.may(f, a, 0, 100, true));
        assert_eq!(l.unlock(f, b, &[(5, 0)]), Ok(()));
        l.release(f, a);
        assert_eq!(l.files(), 0);
    }

    #[test]
    fn many_ranges_are_bounded() {
        let l = Locks::default();
        let a = owner();
        for i in 0..MAX_PER_FILE as u64 {
            assert_eq!(l.lock((9, 9), a, &[(i * 2, 1, false)]), Ok(()));
        }
        assert_eq!(l.lock((9, 9), a, &[(u64::MAX - 5, 1, false)]), Err(Refused::TooMany));
        l.release((9, 9), a);
        assert_eq!(l.files(), 0);
    }
}
