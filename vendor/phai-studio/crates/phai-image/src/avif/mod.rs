//! AVIF (AOMedia's AV1 Image File Format 1.2): a picture coded by AV1 in a HEIF file (ISO/IEC
//! 23008-12 on the ISO base media file format, 14496-12). docs/avif.md in Phai Studio. And HEIC,
//! the same container with HEVC pictures (23008-12 Annex B: `hvc1` items with their `hvcC`, the
//! first sample of an `hvc1`/`hev1` track), decoded by phai-hevc: everything below holds for
//! them too (grids, alpha by `urn:mpeg:hevc:2015:auxid:1`, colours, crops and turns). docs/heic.md.
//!
//! What is read: the meta box's items (`pitm`, `iinf`/`infe`, `iloc` versions 0-2 from the file
//! or `idat`, `iref`, `iprp`/`ipco`/`ipma`), the AV1 image item (its `av1C`, its frame decoded by
//! phai-av1, the frame `lsel`/`ispe` names among a layered one's), the grid (`grid`, its tiles
//! put side by side), the alpha (an auxiliary item of `urn:mpeg:mpegB:cicp:systems:auxiliary:alpha`,
//! premultiplied when `prem` says so), the colours (`colr`: `nclx`'s H.273 numbers, or an ICC
//! profile, which [`crate::colours`] uses), the transforms in the order `ipma` lists them (`clap`,
//! `irot`, `imir`), the tone map item (`tmap`: its base image is shown) and the alternatives of
//! `grpl`/`altr`. A sequence (`avis` its major brand) plays as browsers play it ([`Anim`]: its
//! first AV1 track of `pict` or `vide` frame by frame through one decoder, its sample table read
//! whole: `stsz`, `stco`/`co64` with `stsc`, `stts` by `mdhd`'s timescale, the edit list's repeat
//! flag; its alpha track by `auxl`); read as a still picture, a sequence with no image item shows
//! its first frame.
//!
//! Y, Cb, Cr are made R', G', B' by the matrix and range `nclx` gives (or the AV1 sequence
//! header, when there is no `nclx`): BT.601, BT.709, BT.2020, FCC, SMPTE 240, YCgCo, the
//! identity (GBR, as lossless files are) and the chromaticity-derived matrix of their primaries
//! (the constant luminance ones by their non-constant matrix; ICtCp and ST 2085 refused).
//! High dynamic range (PQ and HLG, BT.2100) is made light (203 cd/m2 as white, BT.2408), taken
//! to BT.709's primaries, tone mapped as JPEG XR's is ([`crate::hdr`]) and shown as sRGB.
//!
//! Nothing a file says is trusted: every size is checked against the caller's pixels before any
//! memory is taken, an item's data is never more than the file's bytes, an unknown property marked
//! essential refuses its item (as AVIF asks), and AV1 data that is broken gives an [`Error`] (the
//! decoder catches its own panics too).

mod boxes;

use std::borrow::Cow;
use std::collections::HashMap;

use crate::{Error, Image};
use boxes::{boxes, Bx};

/// The most items (and properties, and references) of one file: a camera's AVIF has a few, a
/// grid of 8K tiles a few hundred.
const MOST_ITEMS: usize = 65_536;

/// Whether `b` is an HEIF file of HEVC pictures (HEIC, a phone's camera picture): its first box
/// `ftyp`, with `heic`, `heix`, `heim`, `heis`, `hevc`, `hevx` (ISO/IEC 23008-12 Annex B) or the
/// brands of any HEIF, `mif1` and `msf1`, among its brands (what its items are decides the rest).
pub fn is_heic(b: &[u8]) -> bool {
    brand(b, |x| matches!(x, b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1"))
}

fn brand(b: &[u8], is: impl Fn(&[u8]) -> bool) -> bool {
    let Some(f) = boxes(b, 0, b.len()).next() else { return false };
    if &f.kind != b"ftyp" {
        return false;
    }
    let at = |at: usize| b.get(at..at + 4).filter(|_| at + 4 <= f.end);
    // major_brand, then after minor_version the compatible brands
    std::iter::once(f.data).chain((f.data + 8..f.end).step_by(4)).any(|x| at(x).is_some_and(&is))
}

/// Whether `b` is an AVIF file: its first box `ftyp`, with `avif` or `avis` among its brands.
pub fn is_avif(b: &[u8]) -> bool {
    brand(b, |x| matches!(x, b"avif" | b"avis"))
}

/// A bounded reader of big-endian numbers inside one box.
struct Rd<'a> {
    b: &'a [u8],
    at: usize,
    end: usize,
}

impl<'a> Rd<'a> {
    fn of(b: &'a [u8], x: &Bx) -> Rd<'a> {
        Rd { b, at: x.data, end: x.end.min(b.len()) }
    }

    /// After a full box's version and flags.
    fn full(b: &'a [u8], x: &Bx) -> Rd<'a> {
        let mut r = Rd::of(b, x);
        r.at = (r.at + 4).min(r.end);
        r
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let e = self.at.checked_add(n).filter(|&e| e <= self.end).ok_or(Error::Short)?;
        let s = &self.b[self.at..e];
        self.at = e;
        Ok(s)
    }

    /// An unsigned number of `n` bytes (0, 1, 2, 4 or 8).
    fn n(&mut self, n: usize) -> Result<u64, Error> {
        Ok(self.bytes(n)?.iter().fold(0u64, |v, &x| v << 8 | x as u64))
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.n(1)? as u8)
    }

    fn u16(&mut self) -> Result<u16, Error> {
        Ok(self.n(2)? as u16)
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(self.n(4)? as u32)
    }

    /// A string ended by a 0 (or by the box).
    fn cstr(&mut self) -> &'a [u8] {
        let rest = &self.b[self.at..self.end];
        let n = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
        self.at = (self.at + n + 1).min(self.end);
        &rest[..n]
    }
}

/// Where an item's bytes are: in the file, or in the meta box's `idat`.
#[derive(Debug, Clone, Default)]
struct Loc {
    in_idat: bool,
    extents: Vec<(u64, u64)>,
}

#[derive(Debug, Clone, Default)]
struct Item {
    kind: [u8; 4],
    hidden: bool,
    loc: Option<Loc>,
    /// The properties' indexes into `ipco` (from 1) and whether each is essential.
    props: Vec<(usize, bool)>,
}

/// The colours an `nclx` (or the AV1 sequence header) gives: H.273's primaries, transfer and
/// matrix, and the full range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cicp {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full: bool,
}

/// A file's meta box, read.
struct Meta<'a> {
    b: &'a [u8],
    items: Vec<(u32, Item)>,
    index: HashMap<u32, usize>,
    props: Vec<Bx>,
    /// (kind, from, to)
    refs: Vec<([u8; 4], u32, Vec<u32>)>,
    primary: Option<u32>,
    idat: Option<Bx>,
    altr: Vec<Vec<u32>>,
}

impl<'a> Meta<'a> {
    fn read(b: &'a [u8]) -> Result<Option<Meta<'a>>, Error> {
        let Some(meta) = boxes(b, 0, b.len()).find(|x| &x.kind == b"meta") else { return Ok(None) };
        let mut m = Meta { b, items: Vec::new(), index: HashMap::new(), props: Vec::new(), refs: Vec::new(), primary: None, idat: None, altr: Vec::new() };
        // a full box: its children after version and flags
        let kids: Vec<Bx> = meta.children(b, 4).collect();
        let hdlr = kids.iter().find(|x| &x.kind == b"hdlr").ok_or(Error::Bad("HEIF: a meta box without its handler"))?;
        // FullBox, pre_defined, then handler_type
        if b.get(hdlr.data + 8..hdlr.data + 12) != Some(b"pict") || hdlr.data + 12 > hdlr.end {
            return Err(Error::Bad("HEIF: a meta box whose handler is not pict"));
        }
        for k in &kids {
            match &k.kind {
                b"pitm" => {
                    let mut r = Rd::full(b, k);
                    m.primary = Some(if k.version(b) == 0 { r.u16()? as u32 } else { r.u32()? });
                }
                b"iinf" => m.iinf(k)?,
                b"iloc" => m.iloc(k)?,
                b"iref" => m.iref(k)?,
                b"iprp" => m.iprp(k)?,
                b"idat" => m.idat = Some(*k),
                b"grpl" => {
                    for g in k.children(b, 0).filter(|g| &g.kind == b"altr") {
                        let mut r = Rd::full(b, &g);
                        let _group_id = r.u32()?;
                        let n = r.u32()? as usize;
                        let mut ids = Vec::new();
                        for _ in 0..n.min((g.end - g.data) / 4) {
                            ids.push(r.u32()?);
                        }
                        m.altr.push(ids);
                    }
                }
                _ => {}
            }
        }
        Ok(Some(m))
    }

    fn item_mut(&mut self, id: u32) -> Result<&mut Item, Error> {
        let i = match self.index.get(&id) {
            Some(&i) => i,
            None => {
                if self.items.len() >= MOST_ITEMS {
                    return Err(Error::Bad("HEIF: more items than are read here"));
                }
                self.items.push((id, Item::default()));
                self.index.insert(id, self.items.len() - 1);
                self.items.len() - 1
            }
        };
        Ok(&mut self.items[i].1)
    }

    fn item(&self, id: u32) -> Option<&Item> {
        self.index.get(&id).map(|&i| &self.items[i].1)
    }

    fn iinf(&mut self, k: &Bx) -> Result<(), Error> {
        let b = self.b;
        // entry_count is not trusted: the infe boxes there are
        let skip = if k.version(b) == 0 { 6 } else { 8 };
        for e in k.children(b, skip).filter(|e| &e.kind == b"infe") {
            let v = e.version(b);
            if v < 2 {
                continue;
            }
            let mut r = Rd::full(b, &e);
            let id = if v == 2 { r.u16()? as u32 } else { r.u32()? };
            let _protection = r.u16()?;
            let kind: [u8; 4] = r.bytes(4)?.try_into().map_err(|_| Error::Short)?;
            let hidden = e.flags(b) & 1 != 0;
            let it = self.item_mut(id)?;
            it.kind = kind;
            it.hidden = hidden;
        }
        Ok(())
    }

    fn iloc(&mut self, k: &Bx) -> Result<(), Error> {
        let b = self.b;
        let v = k.version(b);
        if v > 2 {
            return Err(Error::Bad("HEIF: an iloc of a version not read here"));
        }
        let mut r = Rd::full(b, k);
        let s = r.u16()?;
        let (off_size, len_size, base_size) = ((s >> 12) as usize, (s >> 8 & 15) as usize, (s >> 4 & 15) as usize);
        let index_size = if v >= 1 { (s & 15) as usize } else { 0 };
        for n in [off_size, len_size, base_size, index_size] {
            if !matches!(n, 0 | 4 | 8) {
                return Err(Error::Bad("HEIF: an iloc field of a size not 0, 4 or 8"));
            }
        }
        let count = if v < 2 { r.u16()? as usize } else { r.u32()? as usize };
        for _ in 0..count.min(MOST_ITEMS) {
            let id = if v < 2 { r.u16()? as u32 } else { r.u32()? };
            let method = if v >= 1 { r.u16()? & 15 } else { 0 };
            let dref = r.u16()?;
            let base = r.n(base_size)?;
            let extents = r.u16()? as usize;
            let mut loc = Loc { in_idat: method == 1, extents: Vec::new() };
            for _ in 0..extents {
                if index_size > 0 {
                    r.n(index_size)?;
                }
                let off = r.n(off_size)?;
                let len = r.n(len_size)?;
                loc.extents.push((base.checked_add(off).ok_or(Error::Bad("HEIF: an extent past any file"))?, len));
            }
            let it = self.item_mut(id)?;
            // only this file (data_reference_index 0) and its own bytes or idat (methods 0, 1)
            it.loc = if dref == 0 && method <= 1 { Some(loc) } else { None };
        }
        Ok(())
    }

    fn iref(&mut self, k: &Bx) -> Result<(), Error> {
        let b = self.b;
        let wide = k.version(b) != 0;
        for x in k.children(b, 4) {
            let mut r = Rd::of(b, &x);
            let from = if wide { r.u32()? } else { r.u16()? as u32 };
            let n = r.u16()? as usize;
            let mut to = Vec::with_capacity(n.min(256));
            for _ in 0..n {
                to.push(if wide { r.u32()? } else { r.u16()? as u32 });
            }
            if self.refs.len() >= MOST_ITEMS {
                return Err(Error::Bad("HEIF: more references than are read here"));
            }
            self.refs.push((x.kind, from, to));
        }
        Ok(())
    }

    fn iprp(&mut self, k: &Bx) -> Result<(), Error> {
        let b = self.b;
        if let Some(ipco) = k.child(b, b"ipco") {
            self.props = ipco.children(b, 0).take(MOST_ITEMS).collect();
        }
        for ipma in k.children(b, 0).filter(|x| &x.kind == b"ipma") {
            let (v, wide_index) = (ipma.version(b), ipma.flags(b) & 1 != 0);
            let mut r = Rd::full(b, &ipma);
            let n = r.u32()? as usize;
            for _ in 0..n.min(MOST_ITEMS) {
                let id = if v < 1 { r.u16()? as u32 } else { r.u32()? };
                let count = r.u8()? as usize;
                let mut list = Vec::with_capacity(count);
                for _ in 0..count {
                    let (essential, index) = if wide_index {
                        let x = r.u16()?;
                        (x & 0x8000 != 0, (x & 0x7FFF) as usize)
                    } else {
                        let x = r.u8()?;
                        (x & 0x80 != 0, (x & 0x7F) as usize)
                    };
                    if index != 0 {
                        list.push((index, essential));
                    }
                }
                self.item_mut(id)?.props.extend(list);
            }
        }
        Ok(())
    }

    /// The items `from` refers to by a reference of `kind`, in order.
    fn refs_from(&self, kind: &[u8; 4], from: u32) -> Vec<u32> {
        self.refs.iter().filter(|(k, f, _)| k == kind && *f == from).flat_map(|(_, _, to)| to.iter().copied()).collect()
    }

    /// The items that refer to `to` by a reference of `kind`.
    fn refs_to(&self, kind: &[u8; 4], to: u32) -> Vec<u32> {
        self.refs.iter().filter(|(k, _, t)| k == kind && t.contains(&to)).map(|(_, f, _)| *f).collect()
    }

    /// An item's properties, in the order `ipma` lists them.
    fn props(&self, it: &Item) -> impl Iterator<Item = (Bx, bool)> + '_ {
        let list = it.props.clone();
        list.into_iter().filter_map(|(i, e)| self.props.get(i - 1).map(|p| (*p, e)))
    }

    fn prop(&self, it: &Item, kind: &[u8; 4]) -> Option<Bx> {
        self.props(it).find(|(p, _)| &p.kind == kind).map(|(p, _)| p)
    }

    /// An item's bytes, its extents one after another: never more than the file holds.
    fn data(&self, it: &Item) -> Result<Cow<'a, [u8]>, Error> {
        let loc = it.loc.as_ref().ok_or(Error::Bad("HEIF: an item with no place given, or in another file"))?;
        let src: &'a [u8] = if loc.in_idat {
            let d = self.idat.ok_or(Error::Bad("HEIF: an item in idat, with no idat"))?;
            &self.b[d.data..d.end.min(self.b.len())]
        } else {
            self.b
        };
        let piece = |&(off, len): &(u64, u64)| -> Result<&'a [u8], Error> {
            let s = usize::try_from(off).ok().filter(|&s| s <= src.len()).ok_or(Error::Short)?;
            let e = if len == 0 { src.len() } else { usize::try_from(len).ok().and_then(|l| s.checked_add(l)).filter(|&e| e <= src.len()).ok_or(Error::Short)? };
            Ok(&src[s..e])
        };
        match loc.extents.as_slice() {
            [] => Err(Error::Bad("HEIF: an item with no extents")),
            [one] => Ok(Cow::Borrowed(piece(one)?)),
            many => {
                let mut v = Vec::new();
                for x in many {
                    let p = piece(x)?;
                    if v.len() + p.len() > src.len() {
                        return Err(Error::Bad("HEIF: an item's extents longer than the file"));
                    }
                    v.extend_from_slice(p);
                }
                Ok(Cow::Owned(v))
            }
        }
    }
}

/// The property kinds read (or safely passed over) here; another marked essential refuses its item.
const KNOWN: [&[u8; 4]; 19] = [b"av1C", b"hvcC", b"jpgC", b"ispe", b"pixi", b"colr", b"irot", b"imir", b"clap", b"auxC", b"a1op", b"lsel", b"a1lx", b"clli", b"mdcv", b"cclv", b"amve", b"pasp", b"rloc"];

/// Decoded samples: Y, Cb, Cr (or G, B, R for the identity matrix) at their bit depth.
#[derive(Debug, Clone)]
struct Planes {
    w: usize,
    h: usize,
    depth: u8,
    ssx: bool,
    ssy: bool,
    mono: bool,
    /// av1C's chroma_sample_position: 0 unknown, 1 vertical (left), 2 co-located
    csp: u8,
    cicp: Cicp,
    planes: [Vec<u16>; 3],
}

impl Planes {
    fn chroma_size(&self) -> (usize, usize) {
        ((self.w + self.ssx as usize) >> self.ssx as usize, (self.h + self.ssy as usize) >> self.ssy as usize)
    }
}

/// How deep grids and tone maps may lead to other items.
const MOST_DEPTH: usize = 4;

impl Meta<'_> {
    fn check_props(&self, it: &Item) -> Result<(), Error> {
        for (p, essential) in self.props(it) {
            if essential && !KNOWN.contains(&&p.kind) {
                return Err(Error::Bad("HEIF: an item with a property marked essential that is not read here"));
            }
        }
        Ok(())
    }

    /// The size `ispe` gives.
    fn ispe(&self, it: &Item) -> Option<(usize, usize)> {
        let p = self.prop(it, b"ispe")?;
        let mut r = Rd::full(self.b, &p);
        Some((r.u32().ok()? as usize, r.u32().ok()? as usize))
    }

    /// The samples of item `id`: an AV1 image, or a grid of them.
    fn planes(&self, id: u32, pixels: usize, depth: usize) -> Result<Planes, Error> {
        let it = self.item(id).ok_or(Error::Bad("HEIF: a reference to an item that is not there"))?;
        self.check_props(it)?;
        if let Some((w, h)) = self.ispe(it) {
            if w.checked_mul(h).is_none_or(|n| n > pixels) {
                return Err(Error::Bad("HEIF: a picture larger than allowed"));
            }
        }
        match &it.kind {
            b"av01" => self.av1(it, pixels),
            b"hvc1" => {
                let c = self.prop(it, b"hvcC").ok_or(Error::Bad("HEIF: an HEVC item without hvcC"))?;
                let data = self.data(it)?;
                hevc(self.b.get(c.data..c.end).ok_or(Error::Short)?, &data, pixels)
            }
            b"grid" if depth < MOST_DEPTH => self.grid(id, it, pixels, depth),
            b"grid" => Err(Error::Bad("HEIF: grids too deep")),
            _ => Err(Error::Bad("HEIF: an item of a kind not read here")),
        }
    }

    fn av1(&self, it: &Item, pixels: usize) -> Result<Planes, Error> {
        let b = self.b;
        let c = self.prop(it, b"av1C").ok_or(Error::Bad("HEIF: an AV1 item without av1C"))?;
        let cfg = b.get(c.data..c.end).ok_or(Error::Short)?;
        if cfg.len() < 4 || cfg[0] != 0x81 {
            return Err(Error::Bad("HEIF: an av1C of a version not read here"));
        }
        let (mono, csp) = (cfg[2] & 0x10 != 0, cfg[2] & 3);
        let data = self.data(it)?;
        let mut dec = phai_av1::Decoder::new();
        // its configOBUs first (the sequence header, which the item's data also carries)
        if cfg.len() > 4 {
            let _ = dec.decode(&cfg[4..]);
        }
        let frames = dec.decode(&data).map_err(|e| match e {
            phai_av1::Error::Bad(w) => Error::Bad(w),
        })?;
        // the frame of the size ispe gives (lsel's layer), else the last (the highest layer)
        let want = self.ispe(it);
        let f = frames.iter().rev().find(|f| Some((f.width as usize, f.height as usize)) == want).or(frames.last()).ok_or(Error::Bad("HEIF: AV1 data that shows no frame"))?;
        let (w, h) = (f.width as usize, f.height as usize);
        if w * h > pixels {
            return Err(Error::Bad("HEIF: a picture larger than allowed"));
        }
        let f = f.clone();
        Ok(Planes {
            w,
            h,
            depth: f.bit_depth,
            ssx: f.subsampling_x,
            ssy: f.subsampling_y,
            mono,
            csp,
            cicp: Cicp { primaries: f.primaries, transfer: f.transfer, matrix: f.matrix, full: f.full_range },
            planes: f.planes,
        })
    }

    /// A grid (HEIF 6.6.2.3): its tiles, all of one size and kind, left to right and down, cut
    /// at the size it gives.
    fn grid(&self, id: u32, it: &Item, pixels: usize, depth: usize) -> Result<Planes, Error> {
        let d = self.data(it)?;
        let mut r = Rd { b: &d, at: 0, end: d.len() };
        let (_version, flags) = (r.u8()?, r.u8()?);
        let (rows, cols) = (r.u8()? as usize + 1, r.u8()? as usize + 1);
        let n = if flags & 1 != 0 { 4 } else { 2 };
        let (w, h) = (r.n(n)? as usize, r.n(n)? as usize);
        if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|p| p > pixels) {
            return Err(Error::Bad("HEIF: a grid larger than allowed, or empty"));
        }
        let tiles = self.refs_from(b"dimg", id);
        if tiles.len() != rows * cols {
            return Err(Error::Bad("HEIF: a grid whose tiles are not rows x columns"));
        }
        let mut out: Option<Planes> = None;
        let mut first = (0, 0);
        for (k, &t) in tiles.iter().enumerate() {
            let p = self.planes(t, pixels, depth + 1)?;
            let (row, col) = (k / cols, k % cols);
            let o = match &mut out {
                Some(o) => o,
                None => {
                    // the tiles cover the grid, and no tile lies wholly outside it
                    if p.w * cols < w || p.h * rows < h || p.w * (cols - 1) >= w || p.h * (rows - 1) >= h {
                        return Err(Error::Bad("HEIF: a grid its tiles do not fit"));
                    }
                    if (p.ssx && p.w % 2 == 1) || (p.ssy && p.h % 2 == 1) {
                        return Err(Error::Bad("HEIF: a grid of tiles of an odd size with chroma halved"));
                    }
                    first = (p.w, p.h);
                    let mut o = Planes { w, h, planes: Default::default(), ..p.clone() };
                    let (cw, ch) = o.chroma_size();
                    o.planes = [vec![0; w * h], vec![0; cw * ch], vec![0; cw * ch]];
                    out.insert(o)
                }
            };
            if (p.w, p.h, p.depth, p.ssx, p.ssy, p.mono) != (first.0, first.1, o.depth, o.ssx, o.ssy, o.mono) {
                return Err(Error::Bad("HEIF: a grid of tiles that differ"));
            }
            for c in 0..3 {
                let (sx, sy) = if c == 0 { (0, 0) } else { (p.ssx as usize, p.ssy as usize) };
                let (tw, th) = if c == 0 { (p.w, p.h) } else { p.chroma_size() };
                let ow = if c == 0 { o.w } else { o.chroma_size().0 };
                let oh = if c == 0 { o.h } else { o.chroma_size().1 };
                let (x0, y0) = ((col * p.w) >> sx, (row * p.h) >> sy);
                for y in 0..th.min(oh.saturating_sub(y0)) {
                    let n = tw.min(ow.saturating_sub(x0));
                    let src = &p.planes[c][y * tw..y * tw + n];
                    o.planes[c][(y0 + y) * ow + x0..(y0 + y) * ow + x0 + n].copy_from_slice(src);
                }
            }
        }
        out.ok_or(Error::Bad("HEIF: a grid with no tiles"))
    }

    /// The `nclx` of an item, when it has one.
    fn nclx(&self, it: &Item) -> Option<Cicp> {
        self.props(it).filter(|(p, _)| &p.kind == b"colr").find_map(|(p, _)| {
            let b = self.b;
            if b.get(p.data..p.data + 4)? != b"nclx" || p.data + 11 > p.end {
                return None;
            }
            let u = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]).min(255) as u8;
            Some(Cicp { primaries: u(p.data + 4), transfer: u(p.data + 6), matrix: u(p.data + 8), full: b[p.data + 10] & 0x80 != 0 })
        })
    }

    /// The ICC profile of an item, when its `colr` gives one.
    fn icc(&self, it: &Item) -> Option<Vec<u8>> {
        self.props(it).filter(|(p, _)| &p.kind == b"colr").find_map(|(p, _)| {
            let b = self.b;
            match b.get(p.data..p.data + 4)? {
                b"prof" | b"rICC" => b.get(p.data + 4..p.end).map(|s| s.to_vec()),
                _ => None,
            }
        })
    }

    /// The item shown: `pitm`'s, or for a tone map its base image, or an alternative (`altr`)
    /// read here.
    fn shown(&self) -> Result<u32, Error> {
        let readable = |id: u32| self.item(id).is_some_and(|it| matches!(&it.kind, b"av01" | b"hvc1" | b"jpeg" | b"grid" | b"iden" | b"iovl"));
        let mut id = match self.primary {
            Some(p) => p,
            None => self.items.iter().find(|(id, it)| !it.hidden && readable(*id)).map(|(id, _)| *id).ok_or(Error::Bad("HEIF: no picture in the file"))?,
        };
        for _ in 0..MOST_DEPTH {
            if readable(id) {
                return Ok(id);
            }
            let it = self.item(id).ok_or(Error::Bad("HEIF: the primary item is not there"))?;
            if &it.kind == b"tmap" {
                if let Some(&base) = self.refs_from(b"dimg", id).first() {
                    id = base;
                    continue;
                }
            }
            if let Some(alt) = self.altr.iter().filter(|g| g.contains(&id)).flat_map(|g| g.iter()).find(|&&a| readable(a)) {
                return Ok(*alt);
            }
            break;
        }
        Err(Error::Bad("HEIF: a primary item of a kind not read here"))
    }

    /// The alpha item of `id`, and whether `id`'s colours are premultiplied by it.
    fn alpha(&self, id: u32) -> Option<(u32, bool)> {
        let a = self.refs_to(b"auxl", id).into_iter().find(|&a| {
            self.item(a).and_then(|it| self.prop(it, b"auxC")).is_some_and(|p| {
                let t = Rd::full(self.b, &p).cstr();
                t == b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha" || t == b"urn:mpeg:hevc:2015:auxid:1"
            })
        })?;
        Some((a, self.refs_from(b"prem", id).contains(&a)))
    }
}

/// Reads an AVIF file of at most `max_pixels` pixels: its primary picture, with its alpha,
/// cropped, turned and mirrored as it says.
pub fn decode_with(bytes: &[u8], max_pixels: usize) -> Result<Image, Error> {
    let max_pixels = max_pixels.min(crate::MOST_PIXELS);
    let Some(m) = Meta::read(bytes)? else {
        return sequence(bytes, max_pixels);
    };
    let id = m.shown()?;
    m.image(id, max_pixels, 0)
}

impl Meta<'_> {
    /// The output image of item `id` (HEIF 6.6.2): a coded picture (or a grid of them) with its
    /// alpha, an identity (`iden`) or overlay (`iovl`) of other items' output images, or a grid
    /// of such; then its own transforms (`clap`, `irot`, `imir`) in the order `ipma` lists them.
    fn image(&self, id: u32, pixels: usize, depth: usize) -> Result<Image, Error> {
        if depth > MOST_DEPTH {
            return Err(Error::Bad("HEIF: derived images too deep"));
        }
        let it = self.item(id).ok_or(Error::Bad("HEIF: a reference to an item that is not there"))?;
        self.check_props(it)?;
        if let Some((w, h)) = self.ispe(it) {
            if w.checked_mul(h).is_none_or(|n| n > pixels) {
                return Err(Error::Bad("HEIF: a picture larger than allowed"));
            }
        }
        let mut img = match &it.kind {
            b"iden" => match self.refs_from(b"dimg", id)[..] {
                [one] => self.image(one, pixels, depth + 1)?,
                _ => return Err(Error::Bad("HEIF: an identity item not of one image")),
            },
            b"iovl" => self.overlay(id, it, pixels, depth)?,
            // a JPEG item (HEIF Annex H): its jpgC (tables shared by items) before its own bytes
            b"jpeg" => {
                let mut j = self.prop(it, b"jpgC").and_then(|c| self.b.get(c.data..c.end)).map_or(Vec::new(), |t| t.to_vec());
                j.extend_from_slice(&self.data(it)?);
                crate::jpeg::decode_with(&j, pixels)?
            }
            b"grid" if !self.refs_from(b"dimg", id).iter().all(|&t| self.plain(t)) => self.grid_of_images(id, it, pixels, depth)?,
            _ => {
                let colour = self.planes(id, pixels, depth)?;
                let alpha = match self.alpha(id) {
                    Some((a, prem)) => Some((self.planes(a, pixels, depth)?, prem)),
                    None => None,
                };
                to_rgba(&colour, self.nclx_of(id, 0), alpha.as_ref().map(|(p, prem)| (p, *prem)))?
            }
        };
        let b = self.b;
        for (p, _) in self.props(it) {
            img = match &p.kind {
                b"clap" => clap(img, b, &p),
                b"irot" => {
                    let a = b.get(p.data).map_or(0, |v| v & 3);
                    // anticlockwise by a quarter turns: clockwise by 4 - a
                    (0..(4 - a) % 4).fold(img, |i, _| crate::rotate(&i))
                }
                b"imir" => mirror(img, b.get(p.data).is_some_and(|v| v & 1 != 0)),
                _ => img,
            };
        }
        Ok(img)
    }

    /// Whether item `id` is a coded picture with no transforms of its own: a grid of such is put
    /// together sample by sample (its chroma brought across the seams, its HDR kept to the end).
    fn plain(&self, id: u32) -> bool {
        self.item(id).is_some_and(|it| matches!(&it.kind, b"av01" | b"hvc1") && !self.props(it).any(|(p, _)| matches!(&p.kind, b"clap" | b"irot" | b"imir")))
    }

    /// `nclx` of item `id`, or of what it is made from (a derived image's first input), so a grid
    /// or an identity whose colours are said on its tiles has them.
    fn nclx_of(&self, id: u32, depth: usize) -> Option<Cicp> {
        let it = self.item(id)?;
        self.nclx(it).or_else(|| match &it.kind {
            b"iden" | b"grid" | b"iovl" if depth < MOST_DEPTH => self.nclx_of(*self.refs_from(b"dimg", id).first()?, depth + 1),
            _ => None,
        })
    }

    fn icc_of(&self, id: u32, depth: usize) -> Option<Vec<u8>> {
        let it = self.item(id)?;
        self.icc(it).or_else(|| match &it.kind {
            b"iden" | b"grid" | b"iovl" if depth < MOST_DEPTH => self.icc_of(*self.refs_from(b"dimg", id).first()?, depth + 1),
            _ => None,
        })
    }

    /// An overlay (HEIF 6.6.2.4): a canvas of one colour, its size given, each input image put
    /// at its offset over the ones before (source over, by its alpha), what falls outside cut.
    fn overlay(&self, id: u32, it: &Item, pixels: usize, depth: usize) -> Result<Image, Error> {
        let d = self.data(it)?;
        let mut r = Rd { b: &d, at: 0, end: d.len() };
        let (_version, flags) = (r.u8()?, r.u8()?);
        let n = if flags & 1 != 0 { 4 } else { 2 };
        let fill: Vec<u8> = (0..4).map(|_| r.u16().map(|v| (v >> 8) as u8)).collect::<Result<_, _>>()?;
        let (w, h) = (r.n(n)? as usize, r.n(n)? as usize);
        if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|p| p > pixels) {
            return Err(Error::Bad("HEIF: an overlay larger than allowed, or empty"));
        }
        let mut out = Image { width: w, height: h, rgba: fill.iter().copied().cycle().take(w * h * 4).collect() };
        let signed = |v: u64| if n == 2 { v as u16 as i16 as i64 } else { v as u32 as i32 as i64 };
        for t in self.refs_from(b"dimg", id) {
            let (x0, y0) = (signed(r.n(n)?), signed(r.n(n)?));
            let src = self.image(t, pixels, depth + 1)?;
            for y in 0..src.height {
                let oy = y0 + y as i64;
                if !(0..h as i64).contains(&oy) {
                    continue;
                }
                for x in 0..src.width {
                    let ox = x0 + x as i64;
                    if !(0..w as i64).contains(&ox) {
                        continue;
                    }
                    let s = &src.rgba[(y * src.width + x) * 4..][..4];
                    let o = &mut out.rgba[(oy as usize * w + ox as usize) * 4..][..4];
                    let a = s[3] as u32;
                    if a == 255 {
                        o.copy_from_slice(s);
                    } else if a > 0 {
                        // straight alpha over straight alpha
                        let da = o[3] as u32 * (255 - a) / 255;
                        let oa = a + da;
                        for k in 0..3 {
                            o[k] = ((s[k] as u32 * a + o[k] as u32 * da) / oa.max(1)) as u8;
                        }
                        o[3] = oa as u8;
                    }
                }
            }
        }
        Ok(out)
    }

    /// A grid of tiles that are themselves derived or transformed: each tile's output image put
    /// in its place, the grid cut at its size.
    fn grid_of_images(&self, id: u32, it: &Item, pixels: usize, depth: usize) -> Result<Image, Error> {
        let d = self.data(it)?;
        let mut r = Rd { b: &d, at: 0, end: d.len() };
        let (_version, flags) = (r.u8()?, r.u8()?);
        let (rows, cols) = (r.u8()? as usize + 1, r.u8()? as usize + 1);
        let n = if flags & 1 != 0 { 4 } else { 2 };
        let (w, h) = (r.n(n)? as usize, r.n(n)? as usize);
        if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|p| p > pixels) {
            return Err(Error::Bad("HEIF: a grid larger than allowed, or empty"));
        }
        let tiles = self.refs_from(b"dimg", id);
        if tiles.len() != rows * cols {
            return Err(Error::Bad("HEIF: a grid whose tiles are not rows x columns"));
        }
        let mut out = Image { width: w, height: h, rgba: vec![0; w * h * 4] };
        let mut size = None;
        for (k, &t) in tiles.iter().enumerate() {
            let p = self.image(t, pixels, depth + 1)?;
            let (tw, th) = *size.get_or_insert((p.width, p.height));
            if (p.width, p.height) != (tw, th) || tw * cols < w || th * rows < h || tw * (cols - 1) >= w || th * (rows - 1) >= h {
                return Err(Error::Bad("HEIF: a grid its tiles do not fit"));
            }
            let (x0, y0) = ((k % cols) * tw, (k / cols) * th);
            for y in 0..th.min(h - y0) {
                let m = tw.min(w - x0);
                out.rgba[((y0 + y) * w + x0) * 4..][..m * 4].copy_from_slice(&p.rgba[y * tw * 4..][..m * 4]);
            }
        }
        Ok(out)
    }
}

/// Every item of a HEIF file that is a picture (coded or derived), by id and kind: for tests
/// that read each, not only the primary (tests/heic.rs, Nokia's conformance files).
#[doc(hidden)]
pub fn picture_items(bytes: &[u8]) -> Vec<(u32, [u8; 4])> {
    let Ok(Some(m)) = Meta::read(bytes) else { return Vec::new() };
    m.items.iter().filter(|(_, it)| matches!(&it.kind, b"av01" | b"hvc1" | b"jpeg" | b"grid" | b"iden" | b"iovl")).map(|(id, it)| (*id, it.kind)).collect()
}

/// Item `id`'s output image, as [`decode_with`] gives the primary's.
#[doc(hidden)]
pub fn decode_item(bytes: &[u8], id: u32, max_pixels: usize) -> Result<Image, Error> {
    let m = Meta::read(bytes)?.ok_or(Error::Bad("HEIF: no image items"))?;
    m.image(id, max_pixels.min(crate::MOST_PIXELS), 0)
}

/// The R', G', B' of the picture shown as 16-bit samples (0 to 65535), before any transfer
/// function or tone mapping, uncut and unturned: for tests that compare them with another
/// decoder's (tests/avif.rs, against avifdec's 16-bit PNGs of HDR files).
#[doc(hidden)]
pub fn rgb16(bytes: &[u8]) -> Result<(usize, usize, Vec<[u16; 3]>), Error> {
    let m = Meta::read(bytes)?.ok_or(Error::Bad("HEIF: no image items"))?;
    let id = m.shown()?;
    let p = m.planes(id, crate::MOST_PIXELS, 0)?;
    let c = m.item(id).and_then(|it| m.nclx(it)).unwrap_or(p.cicp);
    let pixel = pixel_fn(&p, c)?;
    let to16 = |v: f32| (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
    Ok((p.w, p.h, (0..p.w * p.h).map(|i| pixel(i % p.w, i / p.w).map(to16)).collect()))
}

/// The ICC profile of the picture shown, when `colr` gives one.
pub fn icc(bytes: &[u8]) -> Option<Vec<u8>> {
    let m = Meta::read(bytes).ok()??;
    m.icc_of(m.shown().ok()?, 0)
}

/// The colours the picture shown is in when it is of standard dynamic range: `nclx`'s
/// primaries and transfer (its R', G', B', the matrix already undone), for [`crate::colours`].
pub(crate) fn code_points(bytes: &[u8]) -> Option<Cicp> {
    let m = Meta::read(bytes).ok()??;
    m.nclx_of(m.shown().ok()?, 0).filter(|c| !matches!(c.transfer, 16 | 18))
}

/// Clean aperture (HEIF 6.5.9; 14496-12 12.1.4): the picture cut to the width and height given,
/// about its centre moved by the offsets given. One that does not fit is passed over.
fn clap(img: Image, b: &[u8], p: &Bx) -> Image {
    let mut r = Rd::of(b, p);
    let mut f = || -> Option<f64> {
        let n = r.u32().ok()?;
        let d = r.u32().ok()?;
        (d != 0).then_some(n as i32 as f64 / d as f64)
    };
    let (Some(cw), Some(ch), Some(ox), Some(oy)) = (f(), f(), f(), f()) else { return img };
    let (w, h) = (img.width as f64, img.height as f64);
    let left = ox + (w - 1.0) / 2.0 - (cw - 1.0) / 2.0;
    let top = oy + (h - 1.0) / 2.0 - (ch - 1.0) / 2.0;
    let (l, t, cw, ch) = (left.round(), top.round(), cw.round(), ch.round());
    if !(l >= 0.0 && t >= 0.0 && cw >= 1.0 && ch >= 1.0 && l + cw <= w && t + ch <= h) {
        return img;
    }
    let (l, t, cw, ch) = (l as usize, t as usize, cw as usize, ch as usize);
    let mut rgba = Vec::with_capacity(cw * ch * 4);
    for y in t..t + ch {
        rgba.extend_from_slice(&img.rgba[(y * img.width + l) * 4..(y * img.width + l + cw) * 4]);
    }
    Image { width: cw, height: ch, rgba }
}

/// `imir` (HEIF 6.5.12): mode 0 exchanges the top and the bottom (about a horizontal axis), mode 1
/// (`left_right`) the left and the right; checked against Link-U's kimono files.
fn mirror(mut img: Image, left_right: bool) -> Image {
    let (w, h) = (img.width, img.height);
    if left_right {
        for row in img.rgba.chunks_exact_mut(w * 4) {
            for x in 0..w / 2 {
                for k in 0..4 {
                    row.swap(x * 4 + k, (w - 1 - x) * 4 + k);
                }
            }
        }
    } else {
        for y in 0..h / 2 {
            let (a, b) = img.rgba.split_at_mut((h - 1 - y) * w * 4);
            a[y * w * 4..(y + 1) * w * 4].swap_with_slice(&mut b[..w * 4]);
        }
    }
    img
}

/// How Y, Cb, Cr become R', G', B' (H.273 8.3).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Matrix {
    /// Kr and Kb
    Ycc(f32, f32),
    /// G, B, R as they are (matrix 0)
    Identity,
    YCgCo,
}

impl Matrix {
    fn of(c: Cicp) -> Result<Matrix, Error> {
        Ok(match c.matrix {
            0 => Matrix::Identity,
            1 => Matrix::Ycc(0.2126, 0.0722),
            4 => Matrix::Ycc(0.30, 0.11),
            7 => Matrix::Ycc(0.212, 0.087),
            8 => Matrix::YCgCo,
            // BT.2020's constant luminance shown by its non-constant matrix (files mark it so by
            // mistake, as Microsoft's HDR test file; the difference is small, a picture is better
            // than none)
            9 | 10 => Matrix::Ycc(0.2627, 0.0593),
            // chromaticity-derived constant luminance (13) likewise by the non-constant (12)
            12 | 13 => {
                // chromaticity-derived, non-constant luminance (H.273 E-22..E-23): the Y row of
                // the primaries' RGB to XYZ
                let m = crate::hdr::primaries(c.primaries).and_then(crate::hdr::rgb_to_xyz).ok_or(Error::Bad("HEIF: a chromaticity-derived matrix of unknown primaries"))?;
                Matrix::Ycc(m[1][0], m[1][2])
            }
            11 | 14 | 15..=255 => return Err(Error::Bad("HEIF: YCC of SMPTE ST 2085, ICtCp or another matrix not shown here")),
            // 5 and 6 are BT.601; 2 unspecified and 3 reserved shown as BT.601, as libavif does
            _ => Matrix::Ycc(0.299, 0.114),
        })
    }
}

/// Planes to 8-bit RGBA: the matrix and range undone, chroma brought to every pixel (straight
/// between its samples), high dynamic range made sRGB, alpha joined (taken out of the colours
/// when they were premultiplied by it).
/// R', G', B' of each pixel of `p` (each 0 to 1, before clipping) by the matrix and range of `c`,
/// the chroma brought to every pixel straight between its samples.
fn pixel_fn(p: &Planes, c: Cicp) -> Result<impl Fn(usize, usize) -> [f32; 3] + Sync + '_, Error> {
    let matrix = Matrix::of(c)?;
    let (w, h) = (p.w, p.h);
    if !(8..=16).contains(&p.depth) || p.planes[0].len() < w * h {
        return Err(Error::Bad("HEIF: samples of a depth not read here"));
    }
    let (cw, ch) = p.chroma_size();
    if !p.mono && (p.planes[1].len() < cw * ch || p.planes[2].len() < cw * ch) {
        return Err(Error::Short);
    }
    let max = ((1u32 << p.depth) - 1) as f32;
    let half = (1u32 << (p.depth - 1)) as f32;
    let scale8 = (1u32 << (p.depth - 8)) as f32;
    let full = c.full;
    let luma = move |v: f32| if full { v / max } else { (v / scale8 - 16.0) / 219.0 };
    let chroma = move |v: f32| if full { (v - half) / max } else { (v / scale8 - 128.0) / 224.0 };
    // where each output column's and row's chroma is: the two samples it lies between, and how
    // far from the first (co-sited at the left for positions 1 and 2, at the top for 2; else
    // centred, as JPEG's)
    let place = |n: usize, cn: usize, sub: bool, cosited: bool| -> Vec<(usize, usize, f32)> {
        (0..n)
            .map(|x| {
                if !sub {
                    return (x.min(cn - 1), x.min(cn - 1), 0.0);
                }
                let f = if cosited { x as f32 / 2.0 } else { (x as f32 - 0.5) / 2.0 };
                let f = f.clamp(0.0, (cn - 1) as f32);
                let i = f as usize;
                ((i).min(cn - 1), (i + 1).min(cn - 1), f - i as f32)
            })
            .collect()
    };
    let cols = place(w, cw.max(1), p.ssx, matches!(p.csp, 1 | 2));
    let rows = place(h, ch.max(1), p.ssy, p.csp == 2);
    Ok(move |x: usize, y: usize| -> [f32; 3] {
        let yv = luma(p.planes[0][y * w + x] as f32);
        if p.mono {
            return [yv; 3];
        }
        let (x0, x1, fx) = cols[x];
        let (y0, y1, fy) = rows[y];
        let s = |pl: &Vec<u16>| {
            let a = pl[y0 * cw + x0] as f32 + (pl[y0 * cw + x1] as f32 - pl[y0 * cw + x0] as f32) * fx;
            let b = pl[y1 * cw + x0] as f32 + (pl[y1 * cw + x1] as f32 - pl[y1 * cw + x0] as f32) * fx;
            a + (b - a) * fy
        };
        let (cb, cr) = (s(&p.planes[1]), s(&p.planes[2]));
        match matrix {
            Matrix::Identity => [luma(cr), yv, luma(cb)],
            Matrix::YCgCo => {
                let (cg, co) = (chroma(cb), chroma(cr));
                let t = yv - cg;
                [t + co, yv + cg, t - co]
            }
            Matrix::Ycc(kr, kb) => {
                let (pb, pr) = (chroma(cb), chroma(cr));
                let r = yv + 2.0 * (1.0 - kr) * pr;
                let b = yv + 2.0 * (1.0 - kb) * pb;
                [r, (yv - kr * r - kb * b) / (1.0 - kr - kb), b]
            }
        }
    })
}

fn to_rgba(p: &Planes, nclx: Option<Cicp>, alpha: Option<(&Planes, bool)>) -> Result<Image, Error> {
    let c = nclx.unwrap_or(p.cicp);
    let (w, h) = (p.w, p.h);
    if let Some((a, _)) = alpha {
        if (a.w, a.h) != (w, h) {
            return Err(Error::Bad("HEIF: an alpha of another size than its picture"));
        }
    }
    let pixel = pixel_fn(p, c)?;
    // alpha, 0 to 1
    let alpha_of = |i: usize| -> f32 {
        match alpha {
            None => 1.0,
            Some((a, _)) => {
                let amax = ((1u32 << a.depth.clamp(8, 16)) - 1) as f32;
                let v = a.planes[0].get(i).copied().unwrap_or(0) as f32;
                let s8 = (1u32 << (a.depth.clamp(8, 16) - 8)) as f32;
                let l = if a.cicp.full { v / amax } else { (v / s8 - 16.0) / 219.0 };
                l.clamp(0.0, 1.0)
            }
        }
    };
    let prem = alpha.is_some_and(|(_, p)| p);
    let unprem = |mut v: [f32; 3], a: f32| {
        if prem && a < 1.0 {
            v = if a <= 0.0 { [0.0; 3] } else { v.map(|c| c / a) };
        }
        v
    };
    let to8 = |e: f32| (e.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let mut rgba = vec![0u8; w * h * 4];
    let hdr = matches!(c.transfer, 16 | 18);
    if !hdr {
        crate::par::rows(&mut rgba, w * 4, |first, band| {
            for (k, px) in band.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let i = first * w + k;
                let (x, y) = (i % w, i / w);
                let a = alpha_of(i);
                let v = unprem(pixel(x, y), a);
                px.copy_from_slice(&[to8(v[0]), to8(v[1]), to8(v[2]), to8(a)]);
            }
        });
        return Ok(Image { width: w, height: h, rgba });
    }
    // PQ or HLG: made sRGB as every HDR picture is (hdr.rs)
    crate::hdr::to_srgb(&mut rgba, w, c.primaries, c.transfer == 16, None, |i| unprem(pixel(i % w, i / w), alpha_of(i)), |i| to8(alpha_of(i)))?;
    Ok(Image { width: w, height: h, rgba })
}

/// An HEVC picture (an `hvc1` item, or a sequence's first sample): its `hvcC` and its NAL units,
/// decoded by phai-hevc (Phai Studio's docs/hevc.md), held to `pixels` before any memory is taken.
fn hevc(cfg: &[u8], data: &[u8], pixels: usize) -> Result<Planes, Error> {
    let f = phai_hevc::decode_image(cfg, data, pixels as u64).map_err(|e| match e {
        phai_hevc::Error::Bad(w) | phai_hevc::Error::Unsupported(w) => Error::Bad(w),
    })?;
    let (w, h) = (f.width as usize, f.height as usize);
    if w.checked_mul(h).is_none_or(|n| n > pixels) || w == 0 || h == 0 {
        return Err(Error::Bad("HEIF: a picture larger than allowed"));
    }
    let mut planes = f.planes;
    // one depth for all three: chroma of another depth than luma brought to luma's
    if !f.monochrome && f.bit_depth_chroma != f.bit_depth {
        let (from, to) = (f.bit_depth_chroma as u32, f.bit_depth as u32);
        for p in &mut planes[1..] {
            for v in p.iter_mut() {
                *v = if to > from { *v << (to - from) } else { *v >> (from - to) };
            }
        }
    }
    Ok(Planes {
        w,
        h,
        depth: f.bit_depth,
        ssx: f.subsampling_x,
        ssy: f.subsampling_y,
        mono: f.monochrome,
        // H.265 E.3.1's chroma_sample_loc_type 0 (assumed): left, between the rows, as av1C's 1
        csp: 1,
        cicp: Cicp { primaries: f.primaries, transfer: f.transfer, matrix: f.matrix, full: f.full_range },
        planes,
    })
}

/// A sequence with no image items (`avis`): the first frame of its first picture track, with
/// the first frame of the track whose `auxl` points to it as alpha.
fn sequence(b: &[u8], pixels: usize) -> Result<Image, Error> {
    let moov = boxes(b, 0, b.len()).find(|x| &x.kind == b"moov").ok_or(Error::Bad("HEIF: neither image items nor a sequence"))?;
    struct Track {
        id: u32,
        auxl: Vec<u32>,
        cfg: Bx,
        hevc: bool,
        sample: (usize, usize),
    }
    let mut tracks = Vec::new();
    for t in moov.children(b, 0).filter(|x| &x.kind == b"trak").take(64) {
        let Some(t) = (|| -> Option<Track> {
            let tkhd = t.child(b, b"tkhd")?;
            let id = if tkhd.version(b) == 1 { boxes::u32at(b, tkhd.data + 20) } else { boxes::u32at(b, tkhd.data + 12) };
            let auxl = t.child(b, b"tref").and_then(|r| r.child(b, b"auxl")).map_or(Vec::new(), |a| (a.data..a.end).step_by(4).take(64).map(|at| boxes::u32at(b, at)).collect());
            let mdia = t.child(b, b"mdia")?;
            let hdlr = mdia.child(b, b"hdlr")?;
            if !matches!(b.get(hdlr.data + 8..hdlr.data + 12)?, b"pict" | b"vide" | b"auxv") {
                return None;
            }
            let stbl = mdia.child(b, b"minf")?.child(b, b"stbl")?;
            let stsd = stbl.child(b, b"stsd")?;
            // the first sample entry: av01 or hvc1/hev1, its visual fields (78 bytes) then its boxes
            let entry = stsd.children(b, 8).next()?;
            let hevc = match &entry.kind {
                b"av01" => false,
                b"hvc1" | b"hev1" => true,
                _ => return None,
            };
            let cfg = boxes(b, entry.data + 78, entry.end).find(|x| &x.kind == if hevc { b"hvcC" } else { b"av1C" })?;
            let stsz = stbl.child(b, b"stsz")?;
            let fixed = boxes::u32at(b, stsz.data + 4) as usize;
            let size = if fixed != 0 { fixed } else { boxes::u32at(b, stsz.data + 12) as usize };
            let off = if let Some(c) = stbl.child(b, b"stco") {
                boxes::u32at(b, c.data + 8) as usize
            } else {
                let c = stbl.child(b, b"co64")?;
                usize::try_from(boxes::u64at(b, c.data + 8)).ok()?
            };
            Some(Track { id, auxl, cfg, hevc, sample: (off, size) })
        })() else {
            continue;
        };
        tracks.push(t);
    }
    let decode = |t: &Track| -> Result<Planes, Error> {
        let (off, size) = t.sample;
        let data = off.checked_add(size).and_then(|e| b.get(off..e)).ok_or(Error::Short)?;
        let cfg = b.get(t.cfg.data..t.cfg.end).ok_or(Error::Short)?;
        if t.hevc {
            return hevc(cfg, data, pixels);
        }
        if cfg.len() < 4 || cfg[0] != 0x81 {
            return Err(Error::Bad("HEIF: an av1C of a version not read here"));
        }
        let mut dec = phai_av1::Decoder::new();
        if cfg.len() > 4 {
            let _ = dec.decode(&cfg[4..]);
        }
        let frames = dec.decode(data).map_err(|e| match e {
            phai_av1::Error::Bad(w) => Error::Bad(w),
        })?;
        let f = frames.into_iter().last().ok_or(Error::Bad("HEIF: AV1 data that shows no frame"))?;
        let (w, h) = (f.width as usize, f.height as usize);
        if w * h > pixels {
            return Err(Error::Bad("HEIF: a picture larger than allowed"));
        }
        Ok(Planes { w, h, depth: f.bit_depth, ssx: f.subsampling_x, ssy: f.subsampling_y, mono: cfg[2] & 0x10 != 0, csp: cfg[2] & 3, cicp: Cicp { primaries: f.primaries, transfer: f.transfer, matrix: f.matrix, full: f.full_range }, planes: f.planes })
    };
    let colour = tracks.iter().find(|t| t.auxl.is_empty()).ok_or(Error::Bad("HEIF: a sequence with no picture track read here"))?;
    let p = decode(colour)?;
    let a = match tracks.iter().find(|t| t.auxl.contains(&colour.id)) {
        Some(t) => decode(t).ok(),
        None => None,
    };
    to_rgba(&p, None, a.as_ref().map(|a| (a, false)))
}

/// One picture track of an AVIF sequence: its id, the tracks it is auxiliary to (`auxl`), its
/// `av1C`, where each sample is and how long each shows.
struct SeqTrack {
    id: u32,
    auxl: Vec<u32>,
    cfg: Bx,
    /// (offset, size) of each sample, in decoding order.
    samples: Vec<(usize, usize)>,
    /// How long each sample shows, in ms (`stts` by `mdhd`'s timescale).
    delays_ms: Vec<u32>,
    /// The sample entry's width and height.
    size: (usize, usize),
    /// How many times it plays (0: for ever), by its edit list.
    loops: u32,
}

/// The AV1 picture tracks (`av01`) of `moov`, each with its whole sample table: `stsz`, `stco` or
/// `co64` with `stsc` (samples to chunks), `stts` with `mdhd`'s timescale (ISO/IEC 14496-12
/// 8.6-8.7). At most `most` samples a track; every offset and size checked against the file.
fn seq_tracks(b: &[u8], most: usize) -> Vec<SeqTrack> {
    let Some(moov) = boxes(b, 0, b.len()).find(|x| &x.kind == b"moov") else { return Vec::new() };
    let mut out = Vec::new();
    for t in moov.children(b, 0).filter(|x| &x.kind == b"trak").take(64) {
        let read = || -> Option<SeqTrack> {
            let tkhd = t.child(b, b"tkhd")?;
            let id = if tkhd.version(b) == 1 { boxes::u32at(b, tkhd.data + 20) } else { boxes::u32at(b, tkhd.data + 12) };
            let auxl = t.child(b, b"tref").and_then(|r| r.child(b, b"auxl")).map_or(Vec::new(), |a| (a.data..a.end).step_by(4).take(64).map(|at| boxes::u32at(b, at)).collect());
            let mdia = t.child(b, b"mdia")?;
            let hdlr = mdia.child(b, b"hdlr")?;
            if !matches!(b.get(hdlr.data + 8..hdlr.data + 12)?, b"pict" | b"vide" | b"auxv") {
                return None;
            }
            let mdhd = mdia.child(b, b"mdhd")?;
            let timescale = boxes::u32at(b, mdhd.data + if mdhd.version(b) == 1 { 20 } else { 12 }).max(1);
            let stbl = mdia.child(b, b"minf")?.child(b, b"stbl")?;
            let entry = stbl.child(b, b"stsd")?.children(b, 8).next()?;
            if &entry.kind != b"av01" {
                return None;
            }
            let cfg = boxes(b, entry.data + 78, entry.end).find(|x| &x.kind == b"av1C")?;
            let size = (u16::from_be_bytes([*b.get(entry.data + 24)?, *b.get(entry.data + 25)?]) as usize, u16::from_be_bytes([*b.get(entry.data + 26)?, *b.get(entry.data + 27)?]) as usize);
            // sizes
            let stsz = stbl.child(b, b"stsz")?;
            let fixed = boxes::u32at(b, stsz.data + 4) as usize;
            let count = (boxes::u32at(b, stsz.data + 8) as usize).min(most);
            let sizes: Vec<usize> = if fixed != 0 {
                vec![fixed; count]
            } else {
                (0..count).map_while(|i| (stsz.data + 12 + 4 * i + 4 <= stsz.end).then(|| boxes::u32at(b, stsz.data + 12 + 4 * i) as usize)).collect()
            };
            // chunks' offsets
            let offsets: Vec<usize> = if let Some(c) = stbl.child(b, b"stco") {
                let n = boxes::u32at(b, c.data + 4) as usize;
                (0..n.min(most)).map_while(|i| (c.data + 8 + 4 * i + 4 <= c.end).then(|| boxes::u32at(b, c.data + 8 + 4 * i) as usize)).collect()
            } else {
                let c = stbl.child(b, b"co64")?;
                let n = boxes::u32at(b, c.data + 4) as usize;
                (0..n.min(most)).map_while(|i| (c.data + 8 + 8 * i + 8 <= c.end).then(|| usize::try_from(boxes::u64at(b, c.data + 8 + 8 * i)).unwrap_or(usize::MAX))).collect()
            };
            // samples per chunk: runs from a first chunk (1-based) on; none said is one a chunk
            let stsc = stbl.child(b, b"stsc");
            let runs: Vec<(usize, usize)> = stsc.map_or(vec![(1, 1)], |c| {
                let n = boxes::u32at(b, c.data + 4) as usize;
                (0..n.min(most)).map_while(|i| (c.data + 8 + 12 * i + 12 <= c.end).then(|| (boxes::u32at(b, c.data + 8 + 12 * i) as usize, boxes::u32at(b, c.data + 12 + 12 * i) as usize))).collect()
            });
            let mut samples = Vec::with_capacity(sizes.len());
            let mut s = 0;
            'chunks: for (ci, &off) in offsets.iter().enumerate() {
                let chunk = ci + 1;
                let per = runs.iter().rev().find(|r| r.0 <= chunk).map_or(1, |r| r.1);
                let mut at = off;
                for _ in 0..per.min(most) {
                    let Some(&size) = sizes.get(s) else { break 'chunks };
                    samples.push((at, size));
                    at = at.saturating_add(size);
                    s += 1;
                }
            }
            // durations
            let mut delays_ms = Vec::with_capacity(samples.len());
            if let Some(stts) = stbl.child(b, b"stts") {
                let n = boxes::u32at(b, stts.data + 4) as usize;
                for i in 0..n.min(most) {
                    let at = stts.data + 8 + 8 * i;
                    if at + 8 > stts.end || delays_ms.len() >= samples.len() {
                        break;
                    }
                    let (k, delta) = (boxes::u32at(b, at) as usize, boxes::u32at(b, at + 4) as u64);
                    let ms = (delta * 1000 / timescale as u64).min(u32::MAX as u64) as u32;
                    delays_ms.extend(std::iter::repeat_n(ms, k.min(samples.len() - delays_ms.len())));
                }
            }
            delays_ms.resize(samples.len(), 0);
            // the edit list's repeat flag (14496-12 8.6.6): for ever; an edit list without it: once;
            // none: for ever (as browsers play a sequence that says nothing)
            let loops = match t.child(b, b"edts").and_then(|e| e.child(b, b"elst")) {
                Some(e) if e.flags(b) & 1 == 0 => 1,
                _ => 0,
            };
            Some(SeqTrack { id, auxl, cfg, samples, delays_ms, size, loops })
        };
        if let Some(t) = read() {
            out.push(t);
        }
    }
    out
}

/// Whether `b` is an AVIF image sequence to be played (its major brand `avis`, as browsers decide,
/// and an AV1 picture track in `moov`).
pub fn is_sequence(b: &[u8]) -> bool {
    let Some(f) = boxes(b, 0, b.len()).next() else { return false };
    &f.kind == b"ftyp" && b.get(f.data..f.data + 4) == Some(b"avis") && seq_tracks(b, 1).iter().any(|t| t.auxl.is_empty())
}

/// An AVIF image sequence (AVIF 1.2 7, `avis`) played frame by frame: the first picture track,
/// each sample decoded in order by one AV1 decoder (later frames refer to earlier ones), its alpha
/// from the track whose `auxl` names it, decoded alongside.
pub(crate) struct Anim<'a> {
    b: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub loops: u32,
    colour: SeqTrack,
    alpha: Option<SeqTrack>,
    dec: phai_av1::Decoder,
    adec: phai_av1::Decoder,
    next: usize,
    pixels: usize,
}

impl<'a> Anim<'a> {
    pub(crate) fn new(b: &'a [u8], limits: &crate::Limits) -> Result<Anim<'a>, Error> {
        let pixels = limits.pixels.min(crate::MOST_PIXELS);
        let mut tracks = seq_tracks(b, limits.frames.max(1));
        let ci = tracks.iter().position(|t| t.auxl.is_empty() && !t.samples.is_empty()).ok_or(Error::Bad("AVIF: a sequence with no picture track"))?;
        let colour = tracks.swap_remove(ci);
        let alpha = tracks.into_iter().find(|t| t.auxl.contains(&colour.id));
        let (width, height) = colour.size;
        if width == 0 || height == 0 || width.checked_mul(height).is_none_or(|n| n > pixels) {
            return Err(Error::Bad("AVIF: a sequence larger than allowed"));
        }
        let start = |t: &SeqTrack| -> Result<phai_av1::Decoder, Error> {
            let cfg = b.get(t.cfg.data..t.cfg.end).ok_or(Error::Short)?;
            if cfg.len() < 4 || cfg[0] != 0x81 {
                return Err(Error::Bad("HEIF: an av1C of a version not read here"));
            }
            let mut d = phai_av1::Decoder::new();
            if cfg.len() > 4 {
                let _ = d.decode(&cfg[4..]);
            }
            Ok(d)
        };
        let dec = start(&colour)?;
        let adec = match &alpha {
            Some(a) => start(a)?,
            None => phai_av1::Decoder::new(),
        };
        Ok(Anim { b, width, height, loops: colour.loops, colour, alpha, dec, adec, next: 0, pixels })
    }

    pub(crate) fn frame_count(&self) -> usize {
        self.colour.samples.len()
    }

    /// The next frame, the whole canvas; `None` after the last.
    pub(crate) fn next_patch(&mut self) -> Option<Result<crate::anim::Patch, Error>> {
        let i = self.next;
        let &(off, size) = self.colour.samples.get(i)?;
        self.next += 1;
        let (b, pixels) = (self.b, self.pixels);
        let one = |dec: &mut phai_av1::Decoder, cfg: Bx, off: usize, size: usize| -> Result<Planes, Error> {
            let data = off.checked_add(size).and_then(|e| b.get(off..e)).ok_or(Error::Short)?;
            let frames = dec.decode(data).map_err(|e| match e {
                phai_av1::Error::Bad(w) => Error::Bad(w),
            })?;
            let f = frames.into_iter().last().ok_or(Error::Bad("AVIF: a sample that shows no frame"))?;
            let (w, h) = (f.width as usize, f.height as usize);
            if w.checked_mul(h).is_none_or(|n| n > pixels) {
                return Err(Error::Bad("HEIF: a picture larger than allowed"));
            }
            let c = b.get(cfg.data..cfg.end).unwrap_or(&[0, 0, 0, 0]);
            Ok(Planes { w, h, depth: f.bit_depth, ssx: f.subsampling_x, ssy: f.subsampling_y, mono: c.get(2).is_some_and(|x| x & 0x10 != 0), csp: c.get(2).map_or(0, |x| x & 3), cicp: Cicp { primaries: f.primaries, transfer: f.transfer, matrix: f.matrix, full: f.full_range }, planes: f.planes })
        };
        let r = (|| -> Result<crate::anim::Patch, Error> {
            let p = one(&mut self.dec, self.colour.cfg, off, size)?;
            if (p.w, p.h) != (self.width, self.height) {
                return Err(Error::Bad("AVIF: a frame not the sequence's size"));
            }
            // its alpha: the same sample of the alpha track; none (or broken) is opaque
            let a = match &self.alpha {
                Some(t) => match t.samples.get(i) {
                    Some(&(ao, asz)) => one(&mut self.adec, t.cfg, ao, asz).ok().filter(|a| (a.w, a.h) == (p.w, p.h)),
                    None => None,
                },
                None => None,
            };
            let img = to_rgba(&p, None, a.as_ref().map(|a| (a, false)))?;
            Ok(crate::anim::Patch { x: 0, y: 0, w: img.width, h: img.height, rgba: img.rgba, blend: crate::anim::Blend::Replace, dispose: crate::anim::Dispose::Keep, delay_ms: self.colour.delays_ms[i] })
        })();
        Some(r)
    }
}

#[cfg(test)]
mod tests;
