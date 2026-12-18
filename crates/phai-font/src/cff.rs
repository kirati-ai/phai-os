//! CFF and CFF2 outlines: the `CFF ` table (Adobe Technical Note #5176, "The Compact Font Format
//! Specification", 1.0) and the `CFF2` table (OpenType 1.9, "CFF2 - Compact Font Format (CFF)
//! Version 2"), each glyph a Type 2 charstring (Adobe Technical Note #5177, "The Type 2 Charstring
//! Format"; CFF2's changes in the OpenType chapter): cubic curves in font units.
//!
//! Read: the header, the INDEXes (Name, Top DICT, String, Global Subrs, CharStrings, Subrs, FDArray),
//! the DICTs (Top, Font, Private) with their numbers (integers, reals, CFF2's blend), FDSelect
//! (formats 0, 3, 4), the charset (formats 0, 1, 2, for `seac`), CFF2's item variation store, and the
//! FontMatrix (a font whose matrix is not 1/1000 of an em has its points scaled by it).
//!
//! Every charstring operator is drawn: the moves, lines and curves (`rlineto` to `hvcurveto`, the
//! four flexes), hints counted only (stems, `hintmask`, `cntrmask`: an outline is unhinted here),
//! subroutines (`callsubr`, `callgsubr`, `return`, the bias by count), `endchar` with its accented
//! form (`seac`: two glyphs of the standard encoding), the arithmetic and storage operators of
//! TN #5177 (`and` to `roll`, with the transient array) and CFF2's `blend` and `vsindex`.
//!
//! Nothing in a font is trusted: every offset and count is checked against the data, the argument
//! stack is 48 deep in CFF and 513 in CFF2, subroutines nest 10 deep, and a glyph has a budget of
//! operators (a font whose subroutines call each other into the millions stops, its outline cut
//! there). A glyph that breaks a rule ends where it broke: what was drawn before stays (as FreeType
//! and skrifa keep it), with its open contour closed.

use crate::Cmd;

/// Arguments a CFF charstring may hold (TN #5177, appendix B: 48).
const STACK_CFF: usize = 48;
/// Arguments a CFF2 charstring may hold (OpenType CFF2: maxstack, 513).
const STACK_CFF2: usize = 513;
/// Subroutine calls inside each other (TN #5177 appendix B: 10).
const NEST: usize = 10;
/// Operators and numbers a glyph may run, subroutines included.
const BUDGET: u32 = 200_000;
/// The transient array's cells (TN #5177 appendix B: 32).
const TRANSIENT: usize = 32;

/// 1.0 in 16.16.
const ONE: i32 = 1 << 16;

/// Where a font's CFF data is, read once (`Font::cff`): offsets into the table only.
#[derive(Debug, Clone)]
pub(crate) struct Cff {
    cff2: bool,
    charstrings: Index,
    gsubrs: Index,
    /// Each Font DICT's local subroutines (a non-CID CFF: the one Private DICT's), and for CFF2 the
    /// Private DICT's default `vsindex`.
    fds: Vec<(Index, u16)>,
    fd_select: FdSelect,
    /// The charset (CFF only, for `seac`): where it is, or the predefined one (0 ISOAdobe,
    /// 1 Expert, 2 ExpertSubset).
    charset: Charset,
    /// CFF2's item variation store (after its length), as (offset, length) in the table.
    vstore: Option<(usize, usize)>,
    /// The FontMatrix times the units an em, when it is not 1/1000 an em's units: (a, b, c, d, e, f)
    /// applied to every point.
    matrix: Option<[f64; 6]>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Index {
    /// Items.
    count: u32,
    /// Bytes an offset.
    off_size: u8,
    /// Where the offsets start.
    offsets: usize,
    /// The byte before the first item's data (offsets count from 1).
    base: usize,
    /// The end of the table (an item past it is not read).
    limit: usize,
}

impl Index {
    /// An INDEX at `at`: a 2-byte count in CFF, 4-byte in CFF2. Gives the INDEX and where its data
    /// ends. An empty INDEX is a count of 0 alone.
    fn read(d: &[u8], at: usize, cff2: bool) -> Option<(Index, usize)> {
        let (count, mut p) = if cff2 { (u32_at(d, at)?, at + 4) } else { (u16_at(d, at)? as u32, at + 2) };
        if count == 0 {
            return Some((Index::default(), p));
        }
        let off_size = *d.get(p)?;
        if !(1..=4).contains(&off_size) {
            return None;
        }
        p += 1;
        let offsets = p;
        let table_end = offsets.checked_add((count as usize + 1).checked_mul(off_size as usize)?)?;
        if table_end > d.len() {
            return None;
        }
        let base = table_end - 1;
        let idx = Index { count, off_size, offsets, base, limit: d.len() };
        let last = idx.offset(d, count)?;
        let end = base.checked_add(last)?;
        (end <= d.len() && last >= 1).then_some((idx, end))
    }

    fn offset(&self, d: &[u8], i: u32) -> Option<usize> {
        let at = self.offsets + i as usize * self.off_size as usize;
        let b = d.get(at..at + self.off_size as usize)?;
        Some(b.iter().fold(0usize, |v, &x| (v << 8) | x as usize))
    }

    /// Item `i`'s bytes; None for an item the INDEX does not have, or offsets out of order or
    /// past the data.
    fn get<'a>(&self, d: &'a [u8], i: u32) -> Option<&'a [u8]> {
        if i >= self.count {
            return None;
        }
        let (a, b) = (self.offset(d, i)?, self.offset(d, i + 1)?);
        if a < 1 || a > b || self.base + b > self.limit {
            return None;
        }
        d.get(self.base + a..self.base + b)
    }

    /// The subroutine number bias (TN #5177 section 4.7): 107, 1131 or 32768 by the count.
    fn bias(&self) -> i32 {
        match self.count {
            c if c < 1240 => 107,
            c if c < 33900 => 1131,
            _ => 32768,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum FdSelect {
    /// One Font DICT for every glyph (a non-CID CFF, or a CFF2 with one and no FDSelect).
    One,
    /// Format 0: a byte a glyph, at this offset.
    Bytes(usize),
    /// Format 3 (2-byte glyphs, 1-byte FDs) or 4 (CFF2: 4-byte glyphs, 2-byte FDs): ranges at this
    /// offset, their count.
    Ranges { at: usize, count: u32, wide: bool },
}

#[derive(Debug, Clone, Copy)]
enum Charset {
    Predefined(u8),
    At(usize),
}

/// A DICT's operator and its operands (numbers as f64: integers and reals alike).
fn dict(d: &[u8], mut f: impl FnMut(u16, &[f64])) {
    let mut ops: Vec<f64> = Vec::new();
    let mut p = 0;
    while p < d.len() {
        let b0 = d[p];
        p += 1;
        match b0 {
            // CFF's operators 0-21, CFF2's vstore (24) and maxstack (25)
            0..=21 | 24 | 25 => {
                let op = if b0 == 12 {
                    let Some(&b1) = d.get(p) else { return };
                    p += 1;
                    1200 + b1 as u16
                } else {
                    b0 as u16
                };
                f(op, &ops);
                ops.clear();
            }
            // CFF2's vsindex (22) and blend (23) in a Private DICT: blend leaves its defaults (the
            // deltas belong to an instance; a Private DICT's values are hints, unused here)
            22 => ops.clear(),
            23 => {
                let n = ops.last().copied().unwrap_or(0.0);
                if n >= 0.0 && (n as usize) < ops.len() {
                    let n = n as usize;
                    // n defaults stay; the deltas after them and n go
                    let keep = ops.len() - 1;
                    let k = if n > 0 { (keep - n) / n } else { 0 };
                    let defaults_from = keep.saturating_sub(n * (k + 1));
                    let defaults: Vec<f64> = ops[defaults_from..defaults_from + n].to_vec();
                    ops.truncate(defaults_from);
                    ops.extend(defaults);
                } else {
                    ops.clear();
                }
            }
            28 => {
                let Some(v) = u16_at(d, p) else { return };
                ops.push(v as i16 as f64);
                p += 2;
            }
            29 => {
                let Some(v) = u32_at(d, p) else { return };
                ops.push(v as i32 as f64);
                p += 4;
            }
            30 => {
                let (v, n) = real(&d[p..]);
                ops.push(v);
                p += n;
            }
            32..=246 => ops.push(b0 as f64 - 139.0),
            247..=250 => {
                let Some(&b1) = d.get(p) else { return };
                ops.push((b0 as f64 - 247.0) * 256.0 + b1 as f64 + 108.0);
                p += 1;
            }
            251..=254 => {
                let Some(&b1) = d.get(p) else { return };
                ops.push(-(b0 as f64 - 251.0) * 256.0 - b1 as f64 - 108.0);
                p += 1;
            }
            // reserved: the DICT stops being read
            _ => return,
        }
        if ops.len() > STACK_CFF2 {
            return;
        }
    }
}

/// A DICT real (TN #5176 table 5: nibbles of digits, '.', 'E', 'E-', '-', ended by 0xf): its
/// value and its bytes.
fn real(d: &[u8]) -> (f64, usize) {
    let mut s = String::new();
    let mut n = 0;
    'bytes: for &b in d.iter().take(64) {
        n += 1;
        for nib in [b >> 4, b & 15] {
            match nib {
                0..=9 => s.push((b'0' + nib) as char),
                0xa => s.push('.'),
                0xb => s.push('E'),
                0xc => s.push_str("E-"),
                0xe => s.push('-'),
                0xf => break 'bytes,
                _ => {}
            }
        }
    }
    (s.parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(0.0), n)
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// A DICT offset operand: a whole number inside the table.
fn off(v: f64, len: usize) -> Option<usize> {
    (v >= 0.0 && v.fract() == 0.0 && (v as usize) < len).then_some(v as usize)
}

impl Cff {
    /// Reads `CFF ` (cff2 false) or `CFF2` (true); None when the table cannot be read (no outlines
    /// then, as a font without `glyf`). `upem` is the font's units an em, for the FontMatrix.
    pub(crate) fn parse(d: &[u8], cff2: bool, upem: u16) -> Option<Cff> {
        let major = *d.first()?;
        let hdr = *d.get(2)? as usize;
        let (top, after_top): (Vec<u8>, usize) = if cff2 {
            if major != 2 {
                return None;
            }
            let len = u16_at(d, 3)? as usize;
            (d.get(hdr..hdr.checked_add(len)?)?.to_vec(), hdr + len)
        } else {
            if major != 1 {
                return None;
            }
            let (_names, p) = Index::read(d, hdr, false)?;
            let (tops, p2) = Index::read(d, p, false)?;
            (tops.get(d, 0)?.to_vec(), p2)
        };
        // CFF: the String INDEX, then the Global Subrs; CFF2: the Global Subrs at once
        let gsubr_at = if cff2 { after_top } else { Index::read(d, after_top, false)?.1 };
        let (gsubrs, _) = Index::read(d, gsubr_at, cff2)?;

        let (mut charstrings_at, mut private, mut fd_array, mut fd_select_at, mut charset_at) = (None, None, None, None, 0usize);
        let (mut vstore, mut matrix, mut cs_type) = (None, None, 2.0);
        dict(&top, |op, a| match op {
            17 => charstrings_at = a.first().and_then(|&v| off(v, d.len())),
            18 if a.len() >= 2 => private = Some((a[0], a[1])),
            15 => charset_at = a.first().map_or(0, |&v| if v >= 0.0 && v < d.len() as f64 { v as usize } else { 0 }),
            24 => vstore = a.first().and_then(|&v| off(v, d.len())),
            1206 => cs_type = a.first().copied().unwrap_or(2.0),
            1207 if a.len() == 6 => matrix = Some([a[0], a[1], a[2], a[3], a[4], a[5]]),
            1236 => fd_array = a.first().and_then(|&v| off(v, d.len())),
            1237 => fd_select_at = a.first().and_then(|&v| off(v, d.len())),
            _ => {}
        });
        if cs_type != 2.0 {
            return None;
        }
        let (charstrings, _) = Index::read(d, charstrings_at?, cff2)?;
        if charstrings.count == 0 {
            return None;
        }

        // the Private DICTs: one per Font DICT (FDArray), or the Top DICT's own
        let private_subrs = |size: f64, at: f64| -> (Index, u16) {
            let (Some(at), true) = (off(at, d.len()), size >= 0.0) else { return (Index::default(), 0) };
            let end = at.saturating_add(size as usize).min(d.len());
            let mut subrs = None;
            let mut vsindex = 0u16;
            // vsindex (22) is a Private DICT operator in CFF2: read it apart (dict() drops it)
            private_vsindex(&d[at..end], &mut vsindex);
            dict(&d[at..end], |op, a| {
                if op == 19 {
                    subrs = a.first().and_then(|&v| (v >= 0.0).then_some(at.saturating_add(v as usize)));
                }
            });
            let subrs = subrs.and_then(|s| Index::read(d, s, cff2)).map_or(Index::default(), |x| x.0);
            (subrs, vsindex)
        };
        let fds: Vec<(Index, u16)> = match fd_array {
            Some(at) => {
                let (fda, _) = Index::read(d, at, cff2)?;
                (0..fda.count.min(256)).map(|i| {
                    let mut p = None;
                    if let Some(fd) = fda.get(d, i) {
                        dict(fd, |op, a| {
                            if op == 18 && a.len() >= 2 {
                                p = Some((a[0], a[1]));
                            }
                        });
                    }
                    p.map_or((Index::default(), 0), |(s, a)| private_subrs(s, a))
                }).collect()
            }
            None if cff2 => return None,
            None => vec![private.map_or((Index::default(), 0), |(s, a)| private_subrs(s, a))],
        };
        if fds.is_empty() {
            return None;
        }
        let fd_select = match fd_select_at {
            Some(at) if fd_array.is_some() => match *d.get(at)? {
                0 => FdSelect::Bytes(at + 1),
                3 => FdSelect::Ranges { at: at + 3, count: u16_at(d, at + 1)? as u32, wide: false },
                4 if cff2 => FdSelect::Ranges { at: at + 5, count: u32_at(d, at + 1)?, wide: true },
                _ => return None,
            },
            _ => FdSelect::One,
        };
        let vstore = match (cff2, vstore) {
            (true, Some(at)) => {
                let len = u16_at(d, at)? as usize;
                (at + 2 + len <= d.len()).then_some((at + 2, len))
            }
            _ => None,
        };
        let charset = if cff2 { Charset::Predefined(0) } else if charset_at <= 2 { Charset::Predefined(charset_at as u8) } else { Charset::At(charset_at) };
        // a matrix that only says the units an em (1/1000, or 1/upem written as a real) changes
        // nothing; any other (a skew, a scale, a move) is applied
        let u = upem.max(1) as f64;
        let plain = |m: &[f64; 6]| m[1] == 0.0 && m[2] == 0.0 && m[4] == 0.0 && m[5] == 0.0 && m[0] == m[3] && ((m[0] * u - 1.0).abs() < 1e-4 || m[0] == 0.001);
        let matrix = matrix.filter(|m| m.iter().all(|v| v.is_finite()) && !plain(m)).map(|m| {
            let u = upem.max(1) as f64;
            [m[0] * u, m[1] * u, m[2] * u, m[3] * u, m[4] * u, m[5] * u]
        });
        Some(Cff { cff2, charstrings, gsubrs, fds, fd_select, charset, vstore, matrix })
    }

    /// Glyphs in the CharStrings INDEX.
    pub(crate) fn glyphs(&self) -> u32 {
        self.charstrings.count
    }

    /// Which Font DICT glyph `g` takes (0 for one the FDSelect does not cover).
    fn fd(&self, d: &[u8], g: u32) -> usize {
        let i = match self.fd_select {
            FdSelect::One => 0,
            FdSelect::Bytes(at) => d.get(at + g as usize).copied().unwrap_or(0) as usize,
            FdSelect::Ranges { at, count, wide } => {
                let (rec, gw) = if wide { (6, 4) } else { (3, 2) };
                let first = |i: u32| -> Option<u32> {
                    let p = at + i as usize * rec;
                    if wide { u32_at(d, p) } else { u16_at(d, p).map(u32::from) }
                };
                let fd = |i: u32| -> usize {
                    let p = at + i as usize * rec + gw;
                    if wide { u16_at(d, p).unwrap_or(0) as usize } else { d.get(p).copied().unwrap_or(0) as usize }
                };
                // the last range whose first glyph is at or before g, below the sentinel
                let (mut lo, mut hi) = (0u32, count);
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    match first(mid) {
                        Some(f) if f <= g => lo = mid + 1,
                        _ => hi = mid,
                    }
                }
                let sentinel = first(count).unwrap_or(0);
                if lo == 0 || g >= sentinel { 0 } else { fd(lo - 1) }
            }
        };
        if i < self.fds.len() { i } else { 0 }
    }

    /// Glyph `g`'s outline, in font units (y up), at the normalized coordinates `coords` (CFF2;
    /// empty: the default instance). Empty for a glyph the font does not have.
    pub(crate) fn outline(&self, d: &[u8], g: u32, coords: &[i16], out: &mut Vec<Cmd>) {
        let Some(cs) = self.charstrings.get(d, g) else { return };
        let fd = self.fd(d, g);
        let mut r = Run {
            d,
            cff: self,
            subrs: self.fds[fd].0,
            coords,
            stack: Vec::with_capacity(if self.cff2 { STACK_CFF2 } else { STACK_CFF }),
            max: if self.cff2 { STACK_CFF2 } else { STACK_CFF },
            x: 0,
            y: 0,
            stems: 0,
            open: false,
            width_seen: self.cff2,
            budget: BUDGET,
            transient: [0; TRANSIENT],
            vsindex: self.fds[fd].1,
            scalars: None,
            seed: 0x1234_5678,
            path: Vec::new(),
            depth: 0,
            done: false,
            seac: None,
            seac_inner: false,
        };
        let _ = r.exec(cs);
        r.close();
        let seac = r.seac.take();
        let mut path = std::mem::take(&mut r.path);
        if let Some((adx, ady, base, accent)) = seac {
            // the base glyph, then the accent moved by (adx, ady) (TN #5177 appendix C); the
            // origin of the accent is the base's (its side bearing is not used)
            path.clear();
            let (Some(b), Some(a)) = (self.glyph_of_code(d, base), self.glyph_of_code(d, accent)) else {
                self.emit(path, out);
                return;
            };
            for (gid, dx, dy) in [(b, 0, 0), (a, adx, ady)] {
                let Some(cs) = self.charstrings.get(d, gid) else { continue };
                let fd = self.fd(d, gid);
                let mut r = Run { subrs: self.fds[fd].0, vsindex: self.fds[fd].1, x: dx, y: dy, seac_inner: true, ..r.fresh() };
                let _ = r.exec(cs);
                r.close();
                path.extend(std::mem::take(&mut r.path));
            }
        }
        self.emit(path, out);
    }

    fn emit(&self, path: Vec<Seg>, out: &mut Vec<Cmd>) {
        let f = |v: i32| v as f64 / 65536.0;
        let tf = |x: i32, y: i32| -> (f32, f32) {
            let (x, y) = (f(x), f(y));
            match &self.matrix {
                Some(m) => ((m[0] * x + m[2] * y + m[4]) as f32, (m[1] * x + m[3] * y + m[5]) as f32),
                None => (x as f32, y as f32),
            }
        };
        out.reserve(path.len());
        for s in path {
            out.push(match s {
                Seg::Move(x, y) => {
                    let (x, y) = tf(x, y);
                    Cmd::Move(x, y)
                }
                Seg::Line(x, y) => {
                    let (x, y) = tf(x, y);
                    Cmd::Line(x, y)
                }
                Seg::Curve(a, b, c, e, x, y) => {
                    let ((a, b), (c, e), (x, y)) = (tf(a, b), tf(c, e), tf(x, y));
                    Cmd::Cubic(a, b, c, e, x, y)
                }
                Seg::Close => Cmd::Close,
            });
        }
    }

    /// The glyph for a standard-encoding code (`seac`'s base and accent): the code's standard
    /// string, then the glyph the charset gives that string.
    fn glyph_of_code(&self, d: &[u8], code: i32) -> Option<u32> {
        let sid = *STANDARD_ENCODING.get(usize::try_from(code).ok()?)? as u32;
        if sid == 0 {
            return None;
        }
        match self.charset {
            // ISOAdobe: glyph i is string i (0 to 228)
            Charset::Predefined(0) => (sid < self.glyphs() && sid <= 228).then_some(sid),
            Charset::Predefined(_) => None,
            Charset::At(at) => {
                let n = self.glyphs();
                let fmt = *d.get(at)?;
                let mut p = at + 1;
                let mut g = 1u32;
                while g < n {
                    match fmt {
                        0 => {
                            if u16_at(d, p)? as u32 == sid {
                                return Some(g);
                            }
                            p += 2;
                            g += 1;
                        }
                        1 | 2 => {
                            let first = u16_at(d, p)? as u32;
                            let left = if fmt == 1 { *d.get(p + 2)? as u32 } else { u16_at(d, p + 2)? as u32 };
                            if sid >= first && sid <= first + left {
                                let gid = g + (sid - first);
                                return (gid < n).then_some(gid);
                            }
                            g += left + 1;
                            p += if fmt == 1 { 3 } else { 4 };
                        }
                        _ => return None,
                    }
                }
                None
            }
        }
    }
}

/// CFF2's vsindex in a Private DICT (operator 22), the last one given.
fn private_vsindex(d: &[u8], out: &mut u16) {
    let mut last: Option<f64> = None;
    let mut p = 0;
    while p < d.len() {
        let b0 = d[p];
        p += 1;
        match b0 {
            22 => {
                if let Some(v) = last {
                    if (0.0..65536.0).contains(&v) {
                        *out = v as u16;
                    }
                }
            }
            12 => p += 1,
            28 => {
                last = u16_at(d, p).map(|v| v as i16 as f64);
                p += 2;
                continue;
            }
            29 => {
                last = u32_at(d, p).map(|v| v as i32 as f64);
                p += 4;
                continue;
            }
            30 => {
                let (v, n) = real(&d[p..]);
                last = Some(v);
                p += n;
                continue;
            }
            32..=246 => {
                last = Some(b0 as f64 - 139.0);
                continue;
            }
            247..=250 => {
                last = d.get(p).map(|&b1| (b0 as f64 - 247.0) * 256.0 + b1 as f64 + 108.0);
                p += 1;
                continue;
            }
            251..=254 => {
                last = d.get(p).map(|&b1| -(b0 as f64 - 251.0) * 256.0 - b1 as f64 - 108.0);
                p += 1;
                continue;
            }
            _ => {}
        }
        last = None;
    }
}

/// A piece of the path, in 16.16 font units.
#[derive(Debug, Clone, Copy)]
enum Seg {
    Move(i32, i32),
    Line(i32, i32),
    Curve(i32, i32, i32, i32, i32, i32),
    Close,
}

/// Why a charstring stopped before its end.
#[derive(Debug)]
enum Stop {
    /// `endchar`, or the end of a CFF2 charstring: done.
    End,
    /// A rule broken (too deep, too many arguments, a subroutine not there, the budget spent...).
    Broken,
}

/// One glyph's run.
struct Run<'a> {
    d: &'a [u8],
    cff: &'a Cff,
    subrs: Index,
    coords: &'a [i16],
    stack: Vec<i32>,
    max: usize,
    x: i32,
    y: i32,
    stems: u32,
    /// A contour started and not closed.
    open: bool,
    /// The width (CFF's optional first argument) has had its chance.
    width_seen: bool,
    budget: u32,
    transient: [i32; TRANSIENT],
    vsindex: u16,
    /// CFF2: the regions' scalars for `vsindex` at `coords` (16.16), made when first blended.
    scalars: Option<Vec<i32>>,
    seed: u32,
    path: Vec<Seg>,
    depth: usize,
    done: bool,
    /// `endchar`'s accented form: (adx, ady, base code, accent code), adx/ady in 16.16.
    seac: Option<(i32, i32, i32, i32)>,
    seac_inner: bool,
}

impl<'a> Run<'a> {
    fn fresh(&self) -> Run<'a> {
        Run {
            d: self.d,
            cff: self.cff,
            subrs: self.subrs,
            coords: self.coords,
            stack: Vec::with_capacity(self.max),
            max: self.max,
            x: 0,
            y: 0,
            stems: 0,
            open: false,
            width_seen: self.cff.cff2,
            budget: BUDGET,
            transient: [0; TRANSIENT],
            vsindex: 0,
            scalars: None,
            seed: 0x1234_5678,
            path: Vec::new(),
            depth: 0,
            done: false,
            seac: None,
            seac_inner: false,
        }
    }

    fn push(&mut self, v: i32) -> Result<(), Stop> {
        if self.stack.len() >= self.max {
            return Err(Stop::Broken);
        }
        self.stack.push(v);
        Ok(())
    }

    /// Ends the open contour: closed, or dropped when it is a moveto alone (a moveto after a moveto
    /// draws nothing, as FreeType and skrifa read it).
    fn close(&mut self) {
        if self.open {
            if matches!(self.path.last(), Some(Seg::Move(..))) {
                self.path.pop();
            } else {
                // a last line back to the contour's start is the closing edge itself
                let start = self.path.iter().rev().find_map(|s| if let Seg::Move(x, y) = s { Some((*x, *y)) } else { None });
                if let (Some(Seg::Line(x, y)), Some(st)) = (self.path.last(), start) {
                    if (*x, *y) == st {
                        self.path.pop();
                    }
                }
                self.path.push(Seg::Close);
            }
            self.open = false;
        }
    }

    fn move_to(&mut self, dx: i32, dy: i32) {
        self.close();
        self.x = self.x.wrapping_add(dx);
        self.y = self.y.wrapping_add(dy);
        self.path.push(Seg::Move(self.x, self.y));
        self.open = true;
    }

    fn line(&mut self, dx: i32, dy: i32) {
        self.start_if_needed();
        self.x = self.x.wrapping_add(dx);
        self.y = self.y.wrapping_add(dy);
        self.path.push(Seg::Line(self.x, self.y));
    }

    fn curve(&mut self, a: i32, b: i32, c: i32, e: i32, f: i32, g: i32) {
        self.start_if_needed();
        let (x1, y1) = (self.x.wrapping_add(a), self.y.wrapping_add(b));
        let (x2, y2) = (x1.wrapping_add(c), y1.wrapping_add(e));
        self.x = x2.wrapping_add(f);
        self.y = y2.wrapping_add(g);
        self.path.push(Seg::Curve(x1, y1, x2, y2, self.x, self.y));
    }

    /// A line or curve with no moveto before it starts at the current point (TN #5177 4.1: the
    /// first operator must be a moveto; readers start at the origin).
    fn start_if_needed(&mut self) {
        if !self.open {
            self.path.push(Seg::Move(self.x, self.y));
            self.open = true;
        }
    }

    /// The optional width before a stack-clearing operator's arguments: dropped when the count is
    /// one more than the operator takes (`even`: takes pairs; else takes `n`).
    fn take_width(&mut self, odd_means_width: bool) {
        if !self.width_seen {
            self.width_seen = true;
            if odd_means_width && !self.stack.is_empty() {
                self.stack.remove(0);
            }
        }
    }

    fn stems(&mut self) {
        let odd = self.stack.len() % 2 == 1;
        self.take_width(odd);
        self.stems = self.stems.saturating_add(self.stack.len() as u32 / 2);
        self.stack.clear();
    }

    fn scalars(&mut self) -> &[i32] {
        if self.scalars.is_none() {
            let s = match self.cff.vstore {
                Some((at, len)) if !self.coords.is_empty() => {
                    crate::var::Store(&self.d[at..at + len]).scalars(self.vsindex, self.coords)
                }
                Some((at, len)) => vec![0; crate::var::Store(&self.d[at..at + len]).region_count(self.vsindex)],
                None => Vec::new(),
            };
            self.scalars = Some(s);
        }
        self.scalars.as_deref().unwrap_or(&[])
    }

    fn exec(&mut self, cs: &[u8]) -> Result<(), Stop> {
        if self.depth > NEST {
            return Err(Stop::Broken);
        }
        let mut p = 0;
        while p < cs.len() {
            if self.done {
                return Err(Stop::End);
            }
            self.budget = self.budget.checked_sub(1).ok_or(Stop::Broken)?;
            let b0 = cs[p];
            p += 1;
            match b0 {
                // numbers
                28 => {
                    let v = u16_at(cs, p).ok_or(Stop::Broken)? as i16 as i32;
                    p += 2;
                    self.push(v << 16)?;
                }
                32..=246 => self.push((b0 as i32 - 139) << 16)?,
                247..=250 => {
                    let b1 = *cs.get(p).ok_or(Stop::Broken)? as i32;
                    p += 1;
                    self.push(((b0 as i32 - 247) * 256 + b1 + 108) << 16)?;
                }
                251..=254 => {
                    let b1 = *cs.get(p).ok_or(Stop::Broken)? as i32;
                    p += 1;
                    self.push((-(b0 as i32 - 251) * 256 - b1 - 108) << 16)?;
                }
                255 => {
                    let v = u32_at(cs, p).ok_or(Stop::Broken)? as i32;
                    p += 4;
                    self.push(v)?;
                }
                // hints: counted, not used
                1 | 3 | 18 | 23 => self.stems(),
                19 | 20 => {
                    // hintmask / cntrmask: arguments left are an implied vstem
                    if !self.stack.is_empty() {
                        self.stems();
                    } else {
                        self.take_width(false);
                    }
                    let bytes = (self.stems as usize).div_ceil(8);
                    p = p.checked_add(bytes).filter(|&e| e <= cs.len()).ok_or(Stop::Broken)?;
                }
                21 => {
                    let odd = self.stack.len() > 2;
                    self.take_width(odd);
                    let (dx, dy) = (self.arg(0), self.arg(1));
                    self.stack.clear();
                    self.move_to(dx, dy);
                }
                22 | 4 => {
                    let odd = self.stack.len() > 1;
                    self.take_width(odd);
                    let v = self.arg(0);
                    self.stack.clear();
                    if b0 == 22 { self.move_to(v, 0) } else { self.move_to(0, v) }
                }
                5 => {
                    let s = std::mem::take(&mut self.stack);
                    for c in s.chunks_exact(2) {
                        self.line(c[0], c[1]);
                    }
                }
                6 | 7 => {
                    let s = std::mem::take(&mut self.stack);
                    let mut horizontal = b0 == 6;
                    for &v in &s {
                        if horizontal { self.line(v, 0) } else { self.line(0, v) }
                        horizontal = !horizontal;
                    }
                }
                8 => {
                    let s = std::mem::take(&mut self.stack);
                    for c in s.chunks_exact(6) {
                        self.curve(c[0], c[1], c[2], c[3], c[4], c[5]);
                    }
                }
                24 => {
                    // rcurveline: curves, then a line
                    let s = std::mem::take(&mut self.stack);
                    if s.len() >= 8 {
                        let curves = (s.len() - 2) / 6;
                        for c in s[..curves * 6].chunks_exact(6) {
                            self.curve(c[0], c[1], c[2], c[3], c[4], c[5]);
                        }
                        let l = &s[curves * 6..];
                        if l.len() >= 2 {
                            self.line(l[0], l[1]);
                        }
                    }
                }
                25 => {
                    // rlinecurve: lines, then a curve
                    let s = std::mem::take(&mut self.stack);
                    if s.len() >= 8 {
                        let lines = (s.len() - 6) / 2;
                        for c in s[..lines * 2].chunks_exact(2) {
                            self.line(c[0], c[1]);
                        }
                        let c = &s[lines * 2..];
                        if c.len() >= 6 {
                            self.curve(c[0], c[1], c[2], c[3], c[4], c[5]);
                        }
                    }
                }
                26 => {
                    // vvcurveto: dx1? {dya dxb dyb dyc}+
                    let s = std::mem::take(&mut self.stack);
                    let (mut dx1, rest) = if s.len() % 4 == 1 { (s[0], &s[1..]) } else { (0, &s[..]) };
                    for c in rest.chunks_exact(4) {
                        self.curve(dx1, c[0], c[1], c[2], 0, c[3]);
                        dx1 = 0;
                    }
                }
                27 => {
                    // hhcurveto: dy1? {dxa dxb dyb dxc}+
                    let s = std::mem::take(&mut self.stack);
                    let (mut dy1, rest) = if s.len() % 4 == 1 { (s[0], &s[1..]) } else { (0, &s[..]) };
                    for c in rest.chunks_exact(4) {
                        self.curve(c[0], dy1, c[1], c[2], c[3], 0);
                        dy1 = 0;
                    }
                }
                30 | 31 => {
                    // vhcurveto / hvcurveto: curves alternating vertical and horizontal starts; the
                    // last may end with one more (the end's other coordinate)
                    let s = std::mem::take(&mut self.stack);
                    let mut horizontal = b0 == 31;
                    let mut i = 0;
                    while i + 4 <= s.len() {
                        let last = s.len() - i == 5;
                        let extra = if last { s[i + 4] } else { 0 };
                        if horizontal {
                            self.curve(s[i], 0, s[i + 1], s[i + 2], extra, s[i + 3]);
                        } else {
                            self.curve(0, s[i], s[i + 1], s[i + 2], s[i + 3], extra);
                        }
                        i += if last { 5 } else { 4 };
                        horizontal = !horizontal;
                    }
                }
                10 | 29 => {
                    // callsubr / callgsubr
                    let n = self.stack.pop().ok_or(Stop::Broken)? >> 16;
                    let index = if b0 == 10 { self.subrs } else { self.cff.gsubrs };
                    let i = n.checked_add(index.bias()).filter(|&i| i >= 0).ok_or(Stop::Broken)?;
                    let sub = index.get(self.d, i as u32).ok_or(Stop::Broken)?;
                    self.depth += 1;
                    let r = self.exec(sub);
                    self.depth -= 1;
                    match r {
                        Ok(()) => {}
                        Err(Stop::End) => {
                            self.done = true;
                            return Err(Stop::End);
                        }
                        Err(e) => return Err(e),
                    }
                }
                11 => {
                    // return (CFF): back to the caller
                    if self.cff.cff2 {
                        return Err(Stop::Broken);
                    }
                    return Ok(());
                }
                14 => {
                    // endchar (CFF): with 4 arguments (5 with a width), the accented glyph
                    if self.cff.cff2 {
                        return Err(Stop::Broken);
                    }
                    let odd = self.stack.len() == 5 || self.stack.len() == 1;
                    self.take_width(odd);
                    if self.stack.len() >= 4 && !self.seac_inner {
                        let s = &self.stack;
                        self.seac = Some((s[0], s[1], s[2] >> 16, s[3] >> 16));
                    }
                    self.stack.clear();
                    self.close();
                    self.done = true;
                    return Err(Stop::End);
                }
                15 => {
                    // vsindex (CFF2)
                    if !self.cff.cff2 {
                        return Err(Stop::Broken);
                    }
                    let v = self.stack.pop().ok_or(Stop::Broken)? >> 16;
                    self.vsindex = u16::try_from(v).map_err(|_| Stop::Broken)?;
                    self.scalars = None;
                    self.stack.clear();
                }
                16 => {
                    // blend (CFF2): n values, each moved by its k deltas times the regions' scalars
                    if !self.cff.cff2 {
                        return Err(Stop::Broken);
                    }
                    let n = (self.stack.pop().ok_or(Stop::Broken)? >> 16) as i64;
                    let k = self.scalars().len();
                    let scalars = self.scalars.clone().unwrap_or_default();
                    let n = usize::try_from(n).map_err(|_| Stop::Broken)?;
                    let need = n.checked_mul(k + 1).ok_or(Stop::Broken)?;
                    if need > self.stack.len() {
                        return Err(Stop::Broken);
                    }
                    let base = self.stack.len() - need;
                    for i in 0..n {
                        let mut v = self.stack[base + i] as i64;
                        for (j, s) in scalars.iter().enumerate() {
                            let delta = self.stack[base + n + i * k + j] as i64;
                            v += mul_fixed(delta, *s as i64);
                        }
                        self.stack[base + i] = v as i32;
                    }
                    self.stack.truncate(base + n);
                }
                12 => {
                    let b1 = *cs.get(p).ok_or(Stop::Broken)?;
                    p += 1;
                    self.escape(b1)?;
                }
                // reserved operators: the glyph is broken
                _ => return Err(Stop::Broken),
            }
        }
        // the end of a charstring: CFF2's end of a glyph; CFF's end of a subroutine (a return)
        if self.depth == 0 {
            self.done = true;
            return Err(Stop::End);
        }
        Ok(())
    }

    fn arg(&self, i: usize) -> i32 {
        self.stack.get(i).copied().unwrap_or(0)
    }

    /// The two-byte operators (12 x).
    fn escape(&mut self, op: u8) -> Result<(), Stop> {
        let cff2 = self.cff.cff2;
        match op {
            // flex: 12 coordinates and a depth
            35 => {
                let s = std::mem::take(&mut self.stack);
                if s.len() >= 12 {
                    self.curve(s[0], s[1], s[2], s[3], s[4], s[5]);
                    self.curve(s[6], s[7], s[8], s[9], s[10], s[11]);
                }
            }
            // hflex: dx1 dx2 dy2 dx3 dx4 dx5 dx6
            34 => {
                let s = std::mem::take(&mut self.stack);
                if s.len() >= 7 {
                    self.curve(s[0], 0, s[1], s[2], s[3], 0);
                    self.curve(s[4], 0, s[5], s[2].wrapping_neg(), s[6], 0);
                }
            }
            // hflex1: dx1 dy1 dx2 dy2 dx3 dx4 dx5 dy5 dx6
            36 => {
                let s = std::mem::take(&mut self.stack);
                if s.len() >= 9 {
                    let dy6 = (s[1].wrapping_add(s[3]).wrapping_add(s[7])).wrapping_neg();
                    self.curve(s[0], s[1], s[2], s[3], s[4], 0);
                    self.curve(s[5], 0, s[6], s[7], s[8], dy6);
                }
            }
            // flex1: dx1 dy1 ... dx5 dy5 d6 (the last a dx or a dy, by which way the curve went)
            37 => {
                let s = std::mem::take(&mut self.stack);
                if s.len() >= 11 {
                    let dx = [s[0], s[2], s[4], s[6], s[8]].iter().fold(0i64, |a, &v| a + v as i64);
                    let dy = [s[1], s[3], s[5], s[7], s[9]].iter().fold(0i64, |a, &v| a + v as i64);
                    let (dx6, dy6) = if dx.abs() > dy.abs() { (s[10], (-dy) as i32) } else { ((-dx) as i32, s[10]) };
                    self.curve(s[0], s[1], s[2], s[3], s[4], s[5]);
                    self.curve(s[6], s[7], s[8], s[9], dx6, dy6);
                }
            }
            // the arithmetic and storage operators (TN #5177 4.4-4.6; not in CFF2)
            _ if cff2 => return Err(Stop::Broken),
            3 | 4 => {
                let (b, a) = (self.pop()?, self.pop()?);
                let v = if op == 3 { a != 0 && b != 0 } else { a != 0 || b != 0 };
                self.push(if v { ONE } else { 0 })?;
            }
            5 => {
                let a = self.pop()?;
                self.push(if a == 0 { ONE } else { 0 })?;
            }
            9 => {
                let a = self.pop()?;
                self.push(a.wrapping_abs())?;
            }
            10 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(a.wrapping_add(b))?;
            }
            11 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(a.wrapping_sub(b))?;
            }
            12 => {
                let (b, a) = (self.pop()?, self.pop()?);
                if b == 0 {
                    return Err(Stop::Broken);
                }
                let q = ((a as i64) << 16) / b as i64;
                self.push(q.clamp(i32::MIN as i64, i32::MAX as i64) as i32)?;
            }
            14 => {
                let a = self.pop()?;
                self.push(a.wrapping_neg())?;
            }
            15 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(if a == b { ONE } else { 0 })?;
            }
            18 => {
                self.pop()?;
            }
            20 => {
                let (i, v) = (self.pop()? >> 16, self.pop()?);
                *self.transient.get_mut(usize::try_from(i).map_err(|_| Stop::Broken)?).ok_or(Stop::Broken)? = v;
            }
            21 => {
                let i = self.pop()? >> 16;
                let v = *self.transient.get(usize::try_from(i).map_err(|_| Stop::Broken)?).ok_or(Stop::Broken)?;
                self.push(v)?;
            }
            22 => {
                let (v2, v1, s2, s1) = (self.pop()?, self.pop()?, self.pop()?, self.pop()?);
                let _ = (s2, v2);
                self.push(if v1 <= v2 { s1 } else { s2 })?;
            }
            23 => {
                // random: a number in (0, 1], made the same way every time (a glyph drawn twice is
                // the same glyph)
                self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let v = ((self.seed >> 16) & 0xFFFF) as i32;
                self.push(v.max(1))?;
            }
            24 => {
                let (b, a) = (self.pop()? as i64, self.pop()? as i64);
                let v = mul_fixed(a, b);
                self.push(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32)?;
            }
            26 => {
                let a = self.pop()?;
                if a < 0 {
                    return Err(Stop::Broken);
                }
                let v = ((a as f64 / 65536.0).sqrt() * 65536.0) as i32;
                self.push(v)?;
            }
            27 => {
                let a = *self.stack.last().ok_or(Stop::Broken)?;
                self.push(a)?;
            }
            28 => {
                let (b, a) = (self.pop()?, self.pop()?);
                self.push(b)?;
                self.push(a)?;
            }
            29 => {
                // index: the i-th from the top (a negative i takes the top)
                let i = self.pop()? >> 16;
                let n = self.stack.len();
                let k = if i < 0 { 0 } else { i as usize };
                if k >= n {
                    return Err(Stop::Broken);
                }
                let v = self.stack[n - 1 - k];
                self.push(v)?;
            }
            30 => {
                // roll: the top n turned j places
                let (j, n) = (self.pop()? >> 16, self.pop()? >> 16);
                let n = usize::try_from(n).map_err(|_| Stop::Broken)?;
                if n > self.stack.len() {
                    return Err(Stop::Broken);
                }
                if n > 0 {
                    let len = self.stack.len();
                    let part = &mut self.stack[len - n..];
                    let j = j.rem_euclid(n as i32) as usize;
                    part.rotate_right(j);
                }
            }
            _ => return Err(Stop::Broken),
        }
        Ok(())
    }

    fn pop(&mut self) -> Result<i32, Stop> {
        self.stack.pop().ok_or(Stop::Broken)
    }
}

/// a × b in 16.16, rounded to the nearest (halves away from zero).
fn mul_fixed(a: i64, b: i64) -> i64 {
    let p = a * b;
    if p >= 0 { (p + 0x8000) >> 16 } else { -((-p + 0x8000) >> 16) }
}

/// The Standard Encoding (TN #5176 appendix B): a code's standard string id, 0 for none.
const STANDARD_ENCODING: [u8; 256] = {
    let mut t = [0u8; 256];
    // 32 to 126: space to asciitilde, strings 1 to 95
    let mut c = 32;
    while c <= 126 {
        t[c] = (c - 31) as u8;
        c += 1;
    }
    let high: [(usize, u8); 54] = [
        (161, 96), (162, 97), (163, 98), (164, 99), (165, 100), (166, 101), (167, 102), (168, 103),
        (169, 104), (170, 105), (171, 106), (172, 107), (173, 108), (174, 109), (175, 110), (177, 111),
        (178, 112), (179, 113), (180, 114), (182, 115), (183, 116), (184, 117), (185, 118), (186, 119),
        (187, 120), (188, 121), (189, 122), (191, 123), (193, 124), (194, 125), (195, 126), (196, 127),
        (197, 128), (198, 129), (199, 130), (200, 131), (202, 132), (203, 133), (205, 134), (206, 135),
        (207, 136), (208, 137), (225, 138), (227, 139), (232, 140), (233, 141), (234, 142), (235, 143),
        (241, 144), (245, 145), (248, 146), (249, 147), (250, 148), (251, 149),
    ];
    let mut i = 0;
    while i < high.len() {
        t[high[i].0] = high[i].1;
        i += 1;
    }
    t
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A charstring number (TN #5177 3.2): one byte, two, or 28 and two.
    fn n(v: i32) -> Vec<u8> {
        match v {
            -107..=107 => vec![(v + 139) as u8],
            108..=1131 => vec![((v - 108) / 256 + 247) as u8, ((v - 108) % 256) as u8],
            -1131..=-108 => vec![((-v - 108) / 256 + 251) as u8, ((-v - 108) % 256) as u8],
            _ => {
                let b = (v as i16).to_be_bytes();
                vec![28, b[0], b[1]]
            }
        }
    }

    /// A charstring from numbers and operators: a number is `N(v)`, an operator `O(op)`.
    enum T {
        N(i32),
        O(u8),
        E(u8),
        B(u8),
    }
    use T::*;
    fn cs(t: &[T]) -> Vec<u8> {
        let mut v = vec![];
        for x in t {
            match *x {
                N(k) => v.extend(n(k)),
                O(o) => v.push(o),
                E(o) => v.extend([12, o]),
                B(b) => v.push(b),
            }
        }
        v
    }

    /// An INDEX (2-byte count, 4-byte offsets).
    fn index(items: &[Vec<u8>]) -> Vec<u8> {
        let mut v = (items.len() as u16).to_be_bytes().to_vec();
        if items.is_empty() {
            return v;
        }
        v.push(4);
        let mut at = 1u32;
        v.extend(at.to_be_bytes());
        for i in items {
            at += i.len() as u32;
            v.extend(at.to_be_bytes());
        }
        for i in items {
            v.extend(i);
        }
        v
    }

    /// A DICT integer, always 5 bytes (so offsets can be laid out before they are known).
    fn int(v: i32) -> Vec<u8> {
        let mut b = vec![29];
        b.extend(v.to_be_bytes());
        b
    }

    /// A CFF table: these charstrings, global and local subroutines, the ISOAdobe charset.
    fn build(charstrings: &[Vec<u8>], gsubrs: &[Vec<u8>], subrs: &[Vec<u8>]) -> Vec<u8> {
        let header = vec![1, 0, 4, 4];
        let names = index(&[b"T".to_vec()]);
        let strings = index(&[]);
        let g = index(gsubrs);
        let c = index(charstrings);
        let l = index(subrs);
        // the Private DICT: Subrs (19) right after it
        let private_len = 5 + 1;
        let private = |subrs_at: i32| [int(subrs_at), vec![19]].concat();
        // the Top DICT's size is fixed: CharStrings (5 + 1), Private (5 + 5 + 1)
        let top_len = 6 + 11;
        let top_index_len = index(&[vec![0; top_len]]).len();
        let base = header.len() + names.len() + top_index_len + strings.len() + g.len();
        let charstrings_at = base;
        let private_at = charstrings_at + c.len();
        let top = [int(charstrings_at as i32), vec![17], int(private_len as i32), int(private_at as i32), vec![18]].concat();
        assert_eq!(top.len(), top_len);
        [header, names, index(&[top]), strings, g, c, private(private_len as i32), l].concat()
    }

    fn outline(table: &[u8], g: u32) -> Vec<Cmd> {
        let c = Cff::parse(table, false, 1000).expect("the CFF reads");
        let mut out = vec![];
        c.outline(table, g, &[], &mut out);
        out
    }

    fn square(x: i32, y: i32, s: i32) -> Vec<u8> {
        cs(&[N(x), N(y), O(21), N(s), N(0), O(5), N(0), N(s), O(5), N(-s), N(0), O(5), O(14)])
    }

    #[test]
    fn a_square_and_its_width() {
        // 500 is the width (an odd count before rmoveto): dropped
        let t = build(&[cs(&[N(500), N(10), N(20), O(21), N(100), O(6), N(100), O(7), N(-100), O(6), O(14)])], &[], &[]);
        assert_eq!(outline(&t, 0), [Cmd::Move(10.0, 20.0), Cmd::Line(110.0, 20.0), Cmd::Line(110.0, 120.0), Cmd::Line(10.0, 120.0), Cmd::Close]);
    }

    #[test]
    fn hintmask_bytes_are_skipped_by_the_stems_counted() {
        // 2 stems by hstemhm, 1 implied vstem before hintmask: 3 stems, one mask byte (0xFF, which
        // would read as a number if not skipped)
        let t = build(&[cs(&[N(0), N(10), N(20), N(10), O(18), N(30), N(40), O(19), B(0xFF), N(5), N(6), O(21), N(10), N(0), O(5), O(14)])], &[], &[]);
        assert_eq!(outline(&t, 0), [Cmd::Move(5.0, 6.0), Cmd::Line(15.0, 6.0), Cmd::Close]);
    }

    #[test]
    fn subroutines_by_their_bias() {
        // local subr 0 (-107 with the bias 107) draws a line; global subr 1 (-106) moves
        let t = build(&[cs(&[N(-106), O(29), N(-107), O(10), O(14)])], &[vec![11], cs(&[N(7), N(8), O(21), O(11)])], &[cs(&[N(3), N(4), O(5), O(11)])]);
        assert_eq!(outline(&t, 0), [Cmd::Move(7.0, 8.0), Cmd::Line(10.0, 12.0), Cmd::Close]);
    }

    #[test]
    fn a_subroutine_calling_itself_stops() {
        // subr 0 draws a line and calls itself: 10 calls deep, then the glyph stops with what it drew
        let t = build(&[cs(&[N(0), N(0), O(21), N(-107), O(10), O(14)])], &[], &[cs(&[N(1), N(1), O(5), N(-107), O(10), O(11)])]);
        let o = outline(&t, 0);
        assert!(matches!(o[0], Cmd::Move(..)) && o.last() == Some(&Cmd::Close));
        assert!((9..=13).contains(&o.len()), "{}", o.len());
    }

    #[test]
    fn many_calls_cost_one_budget() {
        // nine subrs deep, each calling the next twice: 512 lines, all drawn (10 deep is allowed)
        let chain = |levels: i32, calls: usize| {
            let mut subrs = vec![];
            for i in 0..levels {
                let mut t = vec![];
                for _ in 0..calls {
                    t.extend([N(i + 1 - 107), O(10)]);
                }
                t.push(O(11));
                subrs.push(cs(&t));
            }
            subrs.push(cs(&[N(1), N(0), O(5), O(11)]));
            build(&[cs(&[N(0), N(0), O(21), N(-107), O(10), O(14)])], &[], &subrs)
        };
        let o = outline(&chain(9, 2), 0);
        assert_eq!(o.len(), 1 + 512 + 1);
        // four deep, each calling the next 60 times: 13 million lines asked; the budget stops it
        let started = std::time::Instant::now();
        let o = outline(&chain(4, 60), 0);
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
        assert!(o.len() > 2 && o.len() < BUDGET as usize);
        // eleven deep: past the limit, the glyph stops where it was (a moveto alone: nothing)
        assert!(outline(&chain(11, 1), 0).is_empty());
    }

    #[test]
    fn too_many_arguments_end_the_glyph() {
        let mut t = vec![N(0), N(0), O(21), N(5), N(5), O(5)];
        t.extend((0..60).map(|_| N(1)));
        t.push(O(5));
        let tb = build(&[cs(&t)], &[], &[]);
        assert_eq!(outline(&tb, 0), [Cmd::Move(0.0, 0.0), Cmd::Line(5.0, 5.0), Cmd::Close]);
    }

    #[test]
    fn arithmetic_on_the_stack() {
        // (3 + 4) * 2 = 14 by add and mul; 10 / 4 = 2.5 by div; exch swaps them
        let t = build(&[cs(&[N(0), N(0), O(21), N(3), N(4), E(10), N(2), E(24), N(10), N(4), E(12), E(28), O(5), O(14)])], &[], &[]);
        assert_eq!(outline(&t, 0), [Cmd::Move(0.0, 0.0), Cmd::Line(2.5, 14.0), Cmd::Close]);
    }

    #[test]
    fn flexes_end_where_their_points_say() {
        // hflex: two curves, the middle height returns to the start's
        let t = build(&[cs(&[N(0), N(0), O(21), N(10), N(20), N(30), N(40), N(50), N(60), N(70), E(34), O(14)])], &[], &[]);
        let o = outline(&t, 0);
        assert_eq!(o[1], Cmd::Cubic(10.0, 0.0, 30.0, 30.0, 70.0, 30.0));
        assert_eq!(o[2], Cmd::Cubic(120.0, 30.0, 180.0, 0.0, 250.0, 0.0));
        // flex1 with a mostly horizontal run: the last argument is dx, dy returns to the start's
        let t = build(&[cs(&[N(0), N(0), O(21), N(10), N(1), N(10), N(1), N(10), N(1), N(10), N(-1), N(10), N(-1), N(10), E(37), O(14)])], &[], &[]);
        let o = outline(&t, 0);
        assert_eq!(o[2].end(), Some((60.0, 0.0)));
    }

    #[test]
    fn seac_draws_the_base_and_the_accent_moved() {
        // ISOAdobe: code 65 (A) is string 34, glyph 34; code 193 (grave) is string 124, glyph 124
        let mut glyphs: Vec<Vec<u8>> = (0..130).map(|_| vec![14]).collect();
        glyphs[34] = square(0, 0, 100);
        glyphs[124] = square(0, 0, 10);
        glyphs[1] = cs(&[N(400), N(100), N(200), N(65), N(193), O(14)]);
        let t = build(&glyphs, &[], &[]);
        let o = outline(&t, 1);
        assert_eq!(o.iter().filter(|c| matches!(c, Cmd::Move(..))).count(), 2);
        assert!(o.contains(&Cmd::Move(0.0, 0.0)) && o.contains(&Cmd::Move(100.0, 200.0)), "{o:?}");
        // a code with no standard glyph: nothing, not a panic
        glyphs[2] = cs(&[N(0), N(0), N(65), N(1), O(14)]);
        assert!(outline(&build(&glyphs, &[], &[]), 2).is_empty());
    }

    #[test]
    fn a_broken_table_is_no_font() {
        let t = build(&[square(0, 0, 10)], &[], &[]);
        for cut in [0, 3, 10, 20, t.len() / 2] {
            assert!(Cff::parse(&t[..cut], false, 1000).is_none() || cut > 20);
        }
        // every cut and every byte changed: no panic
        for cut in 0..t.len() {
            if let Some(c) = Cff::parse(&t[..cut], false, 1000) {
                let mut o = vec![];
                c.outline(&t[..cut], 0, &[], &mut o);
            }
        }
        for i in 0..t.len() {
            for b in [0u8, 1, 12, 28, 255] {
                let mut u = t.clone();
                u[i] = b;
                if let Some(c) = Cff::parse(&u, false, 1000) {
                    let mut o = vec![];
                    c.outline(&u, 0, &[], &mut o);
                }
            }
        }
    }
}
