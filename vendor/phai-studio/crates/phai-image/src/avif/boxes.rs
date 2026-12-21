//! ISO base media file format boxes (ISO/IEC 14496-12 4.2), lifted from phai-audio's mp4.rs (Phai
//! OS), its one reader of MP4: a box of size 0 runs to the end of what holds it, size 1 has a
//! 64-bit size after its type, a box longer than what holds it is cut there and is the last read
//! in it, a size smaller than its header ends the reading of that level. No panic on any input.

/// A box: its type and where its header, its data and its end are in the bytes read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bx {
    pub(crate) kind: [u8; 4],
    pub(crate) at: usize,
    pub(crate) data: usize,
    pub(crate) end: usize,
}

impl Bx {
    /// Its children (for a box that holds boxes from `skip` bytes into its data).
    pub(crate) fn children<'a>(&self, b: &'a [u8], skip: usize) -> Boxes<'a> {
        boxes(b, self.data.saturating_add(skip), self.end)
    }

    /// The first child of type `kind`.
    pub(crate) fn child(&self, b: &[u8], kind: &[u8; 4]) -> Option<Bx> {
        self.children(b, 0).find(|x| &x.kind == kind)
    }

    /// A full box's version (its first byte).
    pub(crate) fn version(&self, b: &[u8]) -> u8 {
        if self.data < self.end {
            b.get(self.data).copied().unwrap_or(0)
        } else {
            0
        }
    }

    /// A full box's flags (24 bits after the version).
    pub(crate) fn flags(&self, b: &[u8]) -> u32 {
        if self.data + 4 <= self.end {
            u32at(b, self.data) & 0x00FF_FFFF
        } else {
            0
        }
    }
}

/// The boxes one after another in `[at, end)`.
#[derive(Debug, Clone)]
pub(crate) struct Boxes<'a> {
    b: &'a [u8],
    at: usize,
    end: usize,
}

/// The boxes in `b[s..e]` (`e` cut to the bytes there are).
pub(crate) fn boxes(b: &[u8], s: usize, e: usize) -> Boxes<'_> {
    let end = e.min(b.len());
    Boxes { b, at: s.min(end), end }
}

impl Iterator for Boxes<'_> {
    type Item = Bx;

    fn next(&mut self) -> Option<Bx> {
        let (b, at, end) = (self.b, self.at, self.end);
        if at.checked_add(8)? > end {
            return None;
        }
        let size32 = u32at(b, at) as u64;
        let kind = [b[at + 4], b[at + 5], b[at + 6], b[at + 7]];
        let (size, head) = match size32 {
            1 => {
                if at + 16 > end {
                    self.at = end;
                    return None;
                }
                (u64at(b, at + 8), 16u64)
            }
            0 => ((end - at) as u64, 8),
            n => (n, 8),
        };
        if size < head {
            // a size smaller than its own header: nothing after it can be found
            self.at = end;
            return None;
        }
        let room = (end - at) as u64;
        let len = if size > room {
            // longer than what holds it: cut there, and the last of this level
            self.at = end;
            room
        } else {
            self.at = at + size as usize;
            size
        };
        Some(Bx { kind, at, data: at + head as usize, end: at + len as usize })
    }
}

pub(crate) fn u32at(b: &[u8], at: usize) -> u32 {
    b.get(at..at.wrapping_add(4)).map_or(0, |x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

pub(crate) fn u64at(b: &[u8], at: usize) -> u64 {
    b.get(at..at.wrapping_add(8)).map_or(0, |x| u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]))
}

