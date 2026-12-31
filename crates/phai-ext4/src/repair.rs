//! The repair of a disk that was marked as having errors, or that no mount will write on: the one way the mark goes away. It is
//! begun by a person, never by a mount.
//!
//! First a look at the whole disk with nothing written. If one thing in it is wrong that nobody can know the right of, nothing
//! is mended: the disk stays as it is, only read, and the person is told. Else each thing is mended from what is right in the
//! rest of the disk, in a transaction of the journal, so a power cut leaves it as it was or mended, and the mark stands. The
//! files that were being deleted or cut short are finished. Then
//! the whole disk is looked at again, read from the disk itself, and only when nothing is wrong any more do the marks go: the
//! journal's first, the super block's last.

use crate::bytes::{g16, p16, p32};
use crate::check::{Look, Progress, Report, Round};
use crate::device::BlockDevice;
use crate::fs::{Fs, MountOptions, Open};
use crate::layout::*;
use crate::{Error, Result};
use alloc::format;

/// The least memory a repair does with: less is refused at once.
pub const CHECK_MEMORY_LEAST: usize = 256 << 10;
/// In `s_state`: taken out cleanly.
const STATE_VALID: u16 = 0x1;

/// What came of a repair.
#[derive(Clone, Debug)]
pub struct Repaired {
    /// Why the disk is not one to repair, whatever is wrong with it: nothing was written, and it was looked at only to be told.
    pub refused: Option<&'static str>,
    /// What was wrong. With anything `beyond` mending, nothing was written.
    pub found: Report,
    /// What the second look found, when there was one.
    pub left: Option<Report>,
}

impl Repaired {
    /// Whether nothing is wrong any more and the marks are gone.
    pub fn is_whole(&self) -> bool {
        self.left.as_ref().is_some_and(Report::is_clean)
    }
}

impl<D: BlockDevice> Fs<D> {
    /// Repairs the disk `dev`, which nobody has mounted, with about `memory` bytes for what it keeps of it (and what
    /// [`MountOptions`] lets a mount have), telling `told` how far it is.
    pub fn repair(dev: &mut D, opts: MountOptions, memory: usize, told: &mut dyn FnMut(Progress)) -> Result<Repaired> {
        if memory < CHECK_MEMORY_LEAST {
            return Err(Error::NoMemory);
        }
        let opts = MountOptions { read_only: false, ..opts };
        let mut fs = Fs::open_for(&mut *dev, opts, Open::Look)?;
        let refused = fs.ro_reason;
        let mut l = Look::new(Round::Look, memory, told);
        fs.look(&mut l)?;
        let found = l.r;
        if refused.is_some() || found.beyond > 0 {
            return Ok(Repaired { refused, found, left: None });
        }
        drop(fs);
        let mut fs = Fs::open_for(dev, opts, Open::Mend)?;
        if fs.ro_reason.is_some() || !fs.rw {
            return Ok(Repaired { refused: fs.ro_reason, found, left: None });
        }
        let mut mended = true;
        if found.mendable > 0 {
            let mut l = Look::new(Round::Mend, memory, told);
            fs.look(&mut l)?;
            mended = l.r.beyond == 0;
            fs.sync()?;
        }
        // Nobody has a file of it open: what a mount would do first is done here, so nothing waits on a disk said to be whole.
        // Not on tables that are known to be wrong still: it gives blocks back.
        let waiting = match mended.then(|| fs.finish_waiting()) {
            Some(Err(e @ (Error::Io | Error::NoMemory))) => return Err(e),
            Some(Err(e)) => Some(e),
            _ => None,
        };
        // What was written is read again, not remembered.
        fs.cache.clear();
        fs.table_of = None;
        fs.dirs.clear();
        let mut l = Look::new(Round::Again, memory, told);
        fs.look(&mut l)?;
        if let Some(e) = waiting {
            l.leave(format!("orphans that could not be finished: {e:?}"));
        }
        let left = l.r;
        if fs.dev.write_failed() {
            return Err(Error::Io);
        }
        if left.is_clean() {
            fs.unmark()?;
        }
        fs.unmount()?;
        Ok(Repaired { refused: None, found, left: Some(left) })
    }

    /// Finishes every orphan of the file and of the list.
    fn finish_waiting(&mut self) -> Result<()> {
        if self.uses_orphan_file() {
            self.process_orphan_file()?;
        }
        self.process_orphans()
    }

    /// Takes the marks off, and what is written of the errors that were seen. Gone from the journal alone, a disk is still
    /// marked. The super block is written as at an unmount, for nothing is left to commit.
    fn unmark(&mut self) -> Result<()> {
        let now = self.now;
        if let Some(j) = self.journal.as_mut() {
            j.clear_errors();
            j.start(&mut self.dev)?;
        }
        let sb = self.sb_mut()?;
        let state = g16(sb, S_STATE);
        p16(sb, S_STATE, state & !STATE_ERRORS | STATE_VALID);
        sb[S_ERROR_LOG].fill(0);
        p16(sb, S_MNT_COUNT, 0);
        p32(sb, S_LASTCHECK, now.sec as u32);
        self.write_dirty_home()
    }
}

#[cfg(test)]
#[path = "repair_tests.rs"]
mod tests;
