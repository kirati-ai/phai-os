//! A DNG file's TIFF structure (TIFF 6.0 section 2, DNG 1.7.1.0 chapter 2): IFDs read with every
//! offset and count checked against the file, each tag's values given as numbers of the kind the
//! reader asks for.

use crate::Error;
use std::collections::BTreeMap;

/// The most values one tag gives (a 16-bit linearization table has 65536; an opcode list or a
/// gain table is read as bytes, without this limit).
const MOST_VALUES: usize = 1 << 24;
/// The most entries an IFD may say it has.
const MOST_ENTRIES: usize = 4096;

pub(super) struct Reader<'a> {
    pub b: &'a [u8],
    pub big: bool,
}

/// Where one tag's values are: their TIFF type, how many, and the offset of the first.
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    pub kind: u16,
    pub count: usize,
    pub at: usize,
}

#[derive(Default)]
pub(super) struct Ifd {
    pub tags: BTreeMap<u16, Entry>,
}

/// The size of one value of a TIFF type (TIFF 6.0 section 2 and its supplement 1: SBYTE to DOUBLE,
/// and IFD), or None for a type not known.
fn size(kind: u16) -> Option<usize> {
    Some(match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Option<Reader<'a>> {
        if b.starts_with(b"II*\0") {
            Some(Reader { b, big: false })
        } else if b.starts_with(b"MM\0*") {
            Some(Reader { b, big: true })
        } else {
            None
        }
    }

    pub fn u16(&self, at: usize) -> Option<u16> {
        let s = self.b.get(at..at.checked_add(2)?)?;
        Some(if self.big {
            u16::from_be_bytes([s[0], s[1]])
        } else {
            u16::from_le_bytes([s[0], s[1]])
        })
    }

    pub fn u32(&self, at: usize) -> Option<u32> {
        let s: [u8; 4] = self.b.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big {
            u32::from_be_bytes(s)
        } else {
            u32::from_le_bytes(s)
        })
    }

    fn u64(&self, at: usize) -> Option<u64> {
        let s: [u8; 8] = self.b.get(at..at.checked_add(8)?)?.try_into().ok()?;
        Some(if self.big {
            u64::from_be_bytes(s)
        } else {
            u64::from_le_bytes(s)
        })
    }

    /// The IFD at `at`: its entries, those whose values lie outside the file left out.
    pub fn ifd(&self, at: usize) -> Result<Ifd, Error> {
        let n = self.u16(at).ok_or(Error::Short)? as usize;
        if n > MOST_ENTRIES {
            return Err(Error::Bad("DNG IFD with too many entries"));
        }
        let mut tags = BTreeMap::new();
        for i in 0..n {
            let e = at + 2 + 12 * i;
            let (Some(tag), Some(kind), Some(count)) =
                (self.u16(e), self.u16(e + 2), self.u32(e + 4))
            else {
                break;
            };
            let Some(one) = size(kind) else { continue };
            let Some(len) = (count as usize).checked_mul(one) else {
                continue;
            };
            let data = if len <= 4 {
                e + 8
            } else {
                self.u32(e + 8).ok_or(Error::Short)? as usize
            };
            if data.checked_add(len).is_none_or(|end| end > self.b.len()) {
                continue;
            }
            tags.insert(
                tag,
                Entry {
                    kind,
                    count: count as usize,
                    at: data,
                },
            );
        }
        Ok(Ifd { tags })
    }

    /// The bytes of a tag's values, whatever their type.
    pub fn bytes(&self, e: Entry) -> &'a [u8] {
        let len = e.count * size(e.kind).unwrap_or(1);
        self.b.get(e.at..e.at + len).unwrap_or(&[])
    }

    /// A tag's values as whole numbers (BYTE, SHORT, LONG, IFD, UNDEFINED); other types give none.
    pub fn uints(&self, e: Entry) -> Vec<u64> {
        if e.count > MOST_VALUES {
            return Vec::new();
        }
        (0..e.count)
            .filter_map(|i| match e.kind {
                1 | 7 => self.b.get(e.at + i).map(|v| *v as u64),
                3 => self.u16(e.at + 2 * i).map(|v| v as u64),
                4 | 13 => self.u32(e.at + 4 * i).map(|v| v as u64),
                _ => None,
            })
            .collect()
    }

    /// A tag's values as real numbers, any numeric type (a rational with a zero denominator is 0).
    pub fn reals(&self, e: Entry) -> Vec<f64> {
        if e.count > MOST_VALUES {
            return Vec::new();
        }
        (0..e.count)
            .filter_map(|i| match e.kind {
                1 | 7 => self.b.get(e.at + i).map(|v| *v as f64),
                6 => self.b.get(e.at + i).map(|v| *v as i8 as f64),
                3 => self.u16(e.at + 2 * i).map(|v| v as f64),
                8 => self.u16(e.at + 2 * i).map(|v| v as i16 as f64),
                4 | 13 => self.u32(e.at + 4 * i).map(|v| v as f64),
                9 => self.u32(e.at + 4 * i).map(|v| v as i32 as f64),
                5 => Some(ratio(
                    self.u32(e.at + 8 * i)? as f64,
                    self.u32(e.at + 8 * i + 4)? as f64,
                )),
                10 => Some(ratio(
                    self.u32(e.at + 8 * i)? as i32 as f64,
                    self.u32(e.at + 8 * i + 4)? as i32 as f64,
                )),
                11 => self.u32(e.at + 4 * i).map(|v| f32::from_bits(v) as f64),
                12 => self.u64(e.at + 8 * i).map(f64::from_bits),
                _ => None,
            })
            .map(|v| if v.is_finite() { v } else { 0.0 })
            .collect()
    }
}

fn ratio(n: f64, d: f64) -> f64 {
    if d == 0.0 {
        0.0
    } else {
        n / d
    }
}

/// An IFD with the reader, to ask its tags' values in one call.
pub(super) struct Tags<'r, 'a> {
    pub r: &'r Reader<'a>,
    pub ifd: Ifd,
}

impl<'a> Tags<'_, 'a> {
    pub fn has(&self, tag: u16) -> bool {
        self.ifd.tags.contains_key(&tag)
    }
    pub fn uints(&self, tag: u16) -> Vec<u64> {
        self.ifd
            .tags
            .get(&tag)
            .map(|e| self.r.uints(*e))
            .unwrap_or_default()
    }
    pub fn uint(&self, tag: u16, or: u64) -> u64 {
        self.uints(tag).first().copied().unwrap_or(or)
    }
    pub fn reals(&self, tag: u16) -> Vec<f64> {
        self.ifd
            .tags
            .get(&tag)
            .map(|e| self.r.reals(*e))
            .unwrap_or_default()
    }
    pub fn real(&self, tag: u16, or: f64) -> f64 {
        self.reals(tag).first().copied().unwrap_or(or)
    }
    pub fn bytes(&self, tag: u16) -> &'a [u8] {
        self.ifd
            .tags
            .get(&tag)
            .map(|e| self.r.bytes(*e))
            .unwrap_or(&[])
    }
}

/// Every IFD of the file: IFD 0, the chain after it, and the SubIFD trees under each (DNG 1.7.1.0
/// chapter 2), each read once (a file whose offsets loop ends there), at most 64 in all.
pub(super) fn all<'r, 'a>(r: &'r Reader<'a>) -> Vec<Tags<'r, 'a>> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut todo: Vec<(usize, usize)> = Vec::new(); // (offset, depth)
                                                    // the main chain
    let mut at = r.u32(4).unwrap_or(0) as usize;
    let mut chain = Vec::new();
    while at >= 8 && chain.len() < 16 && !chain.contains(&at) {
        chain.push(at);
        let Some(n) = r.u16(at) else { break };
        at = r.u32(at + 2 + 12 * n as usize).unwrap_or(0) as usize;
    }
    todo.extend(chain.iter().rev().map(|&a| (a, 0)));
    while let Some((at, depth)) = todo.pop() {
        if out.len() >= 64 || !seen.insert(at) {
            continue;
        }
        let Ok(ifd) = r.ifd(at) else { continue };
        let t = Tags { r, ifd };
        if depth < 4 {
            for sub in t.uints(330).into_iter().rev() {
                todo.push((sub as usize, depth + 1));
            }
        }
        out.push(t);
    }
    out
}
