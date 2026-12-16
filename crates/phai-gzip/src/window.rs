//! The output of the Brotli and Zstandard readers: one buffer that keeps the last `keep` bytes as
//! the history matches copy from, and room after them for what is decoded next. It grows only as
//! output comes (a stream that says "16 MiB window" and gives 100 bytes holds about 64 KiB), up to
//! `keep` plus as much again; past that the history slides to the front, so each byte is moved at
//! most once more. Memory is asked for with `try_reserve`: a machine without it is an error, not an
//! abort.

use super::Error;

pub(crate) struct Window {
    pub(crate) buf: Vec<u8>,
    /// Handed out up to here.
    pub(crate) pos: usize,
    /// Decoded up to here.
    pub(crate) len: usize,
    /// Bytes of the whole output before `buf[0]`.
    pub(crate) origin: u64,
    /// History that must stay (the format's window).
    keep: usize,
    /// The most the buffer grows to.
    cap: usize,
}

/// The least room grown at a time.
const STEP: usize = 1 << 16;

impl Window {
    pub(crate) fn new() -> Window {
        Window { buf: Vec::new(), pos: 0, len: 0, origin: 0, keep: 0, cap: STEP }
    }

    /// The history to keep from now on is `keep` bytes, and `need` bytes must fit after it.
    pub(crate) fn set_keep(&mut self, keep: usize, need: usize) {
        self.keep = keep;
        self.cap = keep + keep.max(need).max(STEP);
    }

    /// Every byte decoded so far.
    pub(crate) fn total(&self) -> u64 {
        self.origin + self.len as u64
    }

    /// Makes room for at least `need` bytes after `len` (all handed out first: `pos == len`).
    pub(crate) fn room(&mut self, need: usize) -> Result<(), Error> {
        debug_assert!(self.pos == self.len);
        if self.buf.len() - self.len >= need {
            return Ok(());
        }
        if self.len + need > self.cap {
            let k = self.len.min(self.keep);
            self.buf.copy_within(self.len - k..self.len, 0);
            self.origin += (self.len - k) as u64;
            self.len = k;
            self.pos = k;
            if self.buf.len() - self.len >= need {
                return Ok(());
            }
        }
        let want = (self.len + need).max(self.buf.len() * 2).max(STEP).min(self.cap.max(self.len + need));
        self.buf.try_reserve_exact(want - self.buf.len()).map_err(|_| Error::TooBig)?;
        self.buf.resize(want, 0);
        Ok(())
    }

    /// Hands out what is waiting into `dst`.
    pub(crate) fn hand_out(&mut self, dst: &mut [u8]) -> usize {
        let n = dst.len().min(self.len - self.pos);
        dst[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        n
    }
}

/// Copies `length` bytes from `distance` back, to `at` (the pattern repeats when they overlap).
#[inline]
pub(crate) fn copy_match(buf: &mut [u8], at: usize, distance: usize, length: usize) {
    let from = at - distance;
    if distance == 1 {
        let b = buf[from];
        buf[at..at + length].fill(b);
    } else if distance >= length {
        buf.copy_within(from..from + length, at);
    } else {
        let mut done = 0;
        let mut piece = distance;
        while done < length {
            let c = piece.min(length - done);
            buf.copy_within(from..from + c, at + done);
            done += c;
            // `done` is a whole number of patterns: copy all of it next time
            piece = done;
        }
    }
}
