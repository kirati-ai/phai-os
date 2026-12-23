//! A write-back that failed, remembered until everyone it concerns was told (fsync(2): `EIO` "may relate to data written to
//! the same file descriptor by an earlier write()"; "will be reported to at least one"). Whoever opens takes a mark
//! ([`Faults::mark`]); each sync asks with it ([`Faults::told`]) and hears of a failure since the mark once. So one
//! caller's sync never eats the error another is owed.
//!
//! What if: nobody had the file open when it failed (the next to open hears of it); it failed many times between two syncs
//! (told once); many ask at the same moment (each has its own mark; no lock is needed); the count runs over (2^63).

use core::sync::atomic::{AtomicU64, Ordering};

/// How many write-backs failed (above bit 0), and whether anyone was told of the last (bit 0).
#[derive(Debug, Default)]
pub struct Faults(AtomicU64);

/// What an opener already knows of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mark(u64);

impl Faults {
    pub const fn new() -> Faults {
        Faults(AtomicU64::new(0))
    }

    /// One more write-back failed.
    pub fn failed(&self) {
        let _ = self.0.try_update(Ordering::AcqRel, Ordering::Acquire, |v| Some((v & !1).wrapping_add(2)));
    }

    /// The mark of an open: a failure nobody was told of is still to be told.
    pub fn mark(&self) -> Mark {
        let v = self.0.load(Ordering::Acquire);
        let n = v >> 1;
        Mark(if v & 1 == 1 { n } else { n.saturating_sub(1) })
    }

    /// The mark of a user that asks for nothing from before it (a file system's mount, which reads what is there).
    pub fn now(&self) -> Mark {
        Mark(self.0.load(Ordering::Acquire) >> 1)
    }

    /// Whether one failed since `mark`; nobody is told by it.
    pub fn since(&self, mark: &Mark) -> bool {
        self.0.load(Ordering::Acquire) >> 1 != mark.0
    }

    /// Whether one failed since `mark`, which then knows of it.
    pub fn told(&self, mark: &mut Mark) -> bool {
        let v = self.0.load(Ordering::Acquire);
        if v >> 1 == mark.0 {
            return false;
        }
        mark.0 = v >> 1;
        // Only for the failure looked at: one that came since is not told yet.
        let _ = self.0.compare_exchange(v, v | 1, Ordering::AcqRel, Ordering::Acquire);
        true
    }
}
