//! The output of the Brotli and Zstandard readers: a ring of the stream's own window (`ring`
//! bytes, as the stream declares it, capped by the reader) with `slack` bytes after it, where one
//! step's output may run past the ring's end. It grows only as output comes (a stream that says
//! "16 MiB window" and gives 100 bytes holds a few KiB) and never past `ring + slack`. Once the
//! output has reached the ring's end and has all been handed out, what lies past it moves to the
//! front ([`Window::room`]): the bytes from there to the ring's end are the lap before, so a match
//! `d` back from `at` reads `at - d`, or `at + ring - d` when that is before the front
//! ([`copy_match_ring`], [`Window::back`]). No byte is moved again but those of the slack, and the
//! memory is the window and the slack, not twice the window. Memory is asked for with
//! `try_reserve`: a machine without it is an error, not an abort.

use super::Error;

pub(crate) struct Window {
    pub(crate) buf: Vec<u8>,
    /// Handed out up to here.
    pub(crate) pos: usize,
    /// Decoded up to here.
    pub(crate) len: usize,
    /// Bytes of the whole output before `buf[0]`.
    pub(crate) origin: u64,
    /// The ring: the history the format keeps (0 until the stream says it).
    pub(crate) ring: usize,
    /// The most the buffer grows to: the ring and its slack.
    cap: usize,
}

/// The least room grown at a time.
const STEP: usize = 1 << 12;
/// The ring's bytes beyond the history it keeps: more than any copy writes past its end.
const MARGIN: usize = 32;

impl Window {
    pub(crate) fn new() -> Window {
        Window { buf: Vec::new(), pos: 0, len: 0, origin: 0, ring: 0, cap: STEP }
    }

    /// From here on the history is `keep` bytes (a new ring: what came before is not reached
    /// back to), and one step writes at most `need` bytes. Everything must have been handed out.
    pub(crate) fn set_keep(&mut self, keep: usize, need: usize) {
        debug_assert!(self.pos == self.len);
        self.origin += self.len as u64;
        self.len = 0;
        self.pos = 0;
        // `MARGIN` more than the history: the copies that write up to 15 bytes past a match's end
        // (`copy_match`, Zstandard's short literal runs) never reach a byte still to be read
        self.ring = keep + MARGIN;
        self.cap = self.ring + need.max(STEP);
        if self.buf.len() > self.cap {
            self.buf.truncate(self.cap);
            self.buf.shrink_to_fit();
        }
    }

    /// Every byte decoded so far.
    pub(crate) fn total(&self) -> u64 {
        self.origin + self.len as u64
    }

    /// The byte `k` back from the end of the output (`k` at most the ring and the output so far).
    #[inline(always)]
    pub(crate) fn back(&self, k: usize) -> u8 {
        if self.len >= k {
            self.buf[self.len - k]
        } else {
            self.buf[self.len + self.ring - k]
        }
    }

    /// Makes room for at least `need` bytes after `len` (at most the slack `set_keep` was given;
    /// all handed out first: `pos == len`).
    pub(crate) fn room(&mut self, need: usize) -> Result<(), Error> {
        debug_assert!(self.pos == self.len);
        if self.ring > 0 && self.len >= self.ring {
            // the lap is done: what ran past the ring goes to its front
            let past = self.len - self.ring;
            self.buf.copy_within(self.ring..self.len, 0);
            self.origin += self.ring as u64;
            self.len = past;
            self.pos = past;
        }
        if self.buf.len() - self.len >= need {
            return Ok(());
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

/// [`copy_match`] in a ring of `ring` bytes: a match reaching before the buffer's front reads the
/// lap before, at the ring's end (`distance` at most the ring and the output so far).
#[inline(always)]
pub(crate) fn copy_match_ring(buf: &mut [u8], ring: usize, at: usize, distance: usize, length: usize) {
    if distance <= at {
        copy_match(buf, at, distance, length);
        return;
    }
    // from the lap before: [from, ring) then on from the front. The source lies after the
    // destination, so the copy never reads a byte it wrote
    let from = at + ring - distance;
    let first = length.min(ring - from);
    if first == length && length <= 16 && from + 16 <= buf.len() {
        // a short one (most are): one piece of sixteen. The source is at least the ring's margin
        // after the destination (`distance` is at most the history), so the piece does not reach
        // it, and the bytes past the match it writes are past the history
        let v: [u8; 16] = buf[from..from + 16].try_into().unwrap();
        buf[at..at + 16].copy_from_slice(&v);
        return;
    }
    buf.copy_within(from..from + first, at);
    if length > first {
        // `at + first` is now `distance` from the front: an ordinary match
        copy_match(buf, at + first, distance, length - first);
    }
}

/// Copies `length` bytes from `distance` back, to `at` (the pattern repeats when they overlap).
#[inline(always)]
pub(crate) fn copy_match(buf: &mut [u8], at: usize, distance: usize, length: usize) {
    let from = at - distance;
    if distance >= 16 && at + length + 16 <= buf.len() {
        if length <= 16 {
            // most matches: one piece of sixteen (up to 15 bytes past the match written over later)
            let v: [u8; 16] = buf[from..from + 16].try_into().unwrap();
            buf[at..at + 16].copy_from_slice(&v);
            return;
        }
        if distance >= length {
            // no overlap: one move (a piece-by-piece copy would read what the piece before it
            // just wrote when the distance is under 32, which the processor makes wait)
            buf.copy_within(from..from + length, at);
            return;
        }
        // sixteen bytes at a time: each piece reads only bytes written before it; up to 15 bytes
        // past the match are written and then written over
        let (mut f, mut t, end) = (from, at, at + length);
        while t < end {
            let v: [u8; 16] = buf[f..f + 16].try_into().unwrap();
            buf[t..t + 16].copy_from_slice(&v);
            f += 16;
            t += 16;
        }
    } else if distance == 1 {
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
