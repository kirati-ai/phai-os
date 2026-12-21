//! phai-hevc: an HEVC decoder written from ITU-T H.265 (V11, 01/2026), Phai's own.
//!
//! What it decodes today: intra pictures (I slices), as still images (HEIC, the Main Still
//! Picture profile) and a stream's key frames are: 8 to 16 bits, 4:0:0, 4:2:0, 4:2:2 and 4:4:4,
//! the range extension's tools (transform skip up to 32x32 with rotation and its own context,
//! implicit RDPCM, extended precision, persistent Rice adaptation, bypass alignment, cross-
//! component prediction, chroma QP offset lists), PCM, lossless coding units, scaling lists,
//! tiles, wavefronts, dependent slice segments, the deblocking filter and SAO. Every picture
//! that carries a decoded picture hash SEI message is checked against it. P and B slices
//! (inter prediction) are phai-video's next step: a picture with one is refused as Unsupported.
//!
//! What if: every input is distrusted. Parameter sets are checked against the spec's ranges
//! before they size anything, pictures are held to level 6.2's size (or a smaller limit given),
//! and a stream that lies gets an Error, never a panic.

// The decoding processes are written as the spec writes them, index by index.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

mod bits;
mod cabac;
mod ctu;
mod filter;
mod hash;
mod intra;
mod params;
mod pic;
mod slice;
mod transform;
#[doc(hidden)]
pub mod writer;

#[cfg(test)]
mod tests;

use bits::unescape;
use params::{parse_pps, parse_sps, Pps, Sps, Tiles};
use pic::Pic;
use slice::SliceHeader;

pub use params::MAX_LUMA_PS;

/// What went wrong: the stream breaks the spec (Bad), or it uses what this decoder does not do
/// (Unsupported).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Bad(&'static str),
    Unsupported(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Bad(w) | Error::Unsupported(w) => write!(f, "{w}"),
        }
    }
}

impl std::error::Error for Error {}

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// A decoded picture, cropped to its conformance window: its planes of samples (one u16 each,
/// whatever the bit depth).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// BitDepthY and BitDepthC: 8 to 16.
    pub bit_depth: u8,
    pub bit_depth_chroma: u8,
    /// Chroma halved across (4:2:0, 4:2:2) and down (4:2:0).
    pub subsampling_x: bool,
    pub subsampling_y: bool,
    /// 4:0:0: planes 1 and 2 are mid-grey at 4:2:0's size.
    pub monochrome: bool,
    /// The VUI's colour description as ITU-T H.273 numbers it (2 unspecified when the stream
    /// does not say), and whether the samples use the full range.
    pub full_range: bool,
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    /// Y, Cb, Cr (or G, B, R when the matrix is 0).
    pub planes: [Vec<u16>; 3],
    /// PicOrderCntVal's low bits as the slice gave them
    pub poc_lsb: u32,
    /// Whether the decoded picture hash SEI message agreed (None when there was none).
    pub hash_ok: Option<bool>,
}

impl Frame {
    /// The width and height of plane `i` (0 luma, 1-2 chroma).
    pub fn plane_size(&self, i: usize) -> (usize, usize) {
        if i == 0 {
            (self.width as usize, self.height as usize)
        } else {
            (((self.width + self.subsampling_x as u32) >> self.subsampling_x as u32) as usize, ((self.height + self.subsampling_y as u32) >> self.subsampling_y as u32) as usize)
        }
    }
}

/// Splits an Annex B byte stream into NAL units (B.2): each after a 0x000001 start code, its
/// trailing zero bytes dropped (lifted from phai-video's H.264).
pub fn split_annexb(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 2 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    for (k, &s) in starts.iter().enumerate() {
        let mut e = if k + 1 < starts.len() { starts[k + 1] - 3 } else { data.len() };
        while e > s && data[e - 1] == 0 {
            e -= 1;
        }
        if e > s {
            out.push(&data[s..e]);
        }
    }
    out
}

/// Splits length-prefixed NAL units (ISO/IEC 14496-15), `n` bytes of length each.
pub fn split_lengths(data: &[u8], n: usize) -> Result<Vec<&[u8]>, Error> {
    if !(1..=4).contains(&n) {
        return Err(bad("hevc: a NAL unit length size not 1 to 4"));
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        if i + n > data.len() {
            return Err(bad("hevc: a NAL unit's length cut short"));
        }
        let mut len = 0usize;
        for k in 0..n {
            len = (len << 8) | data[i + k] as usize;
        }
        i += n;
        if len > data.len() - i {
            return Err(bad("hevc: a NAL unit longer than its sample"));
        }
        if len > 0 {
            out.push(&data[i..i + len]);
        }
        i += len;
    }
    Ok(out)
}

/// The HEVC decoder configuration record (ISO/IEC 14496-15 8.3.3.1, the `hvcC` box's body):
/// the length size of the samples' NAL units and the parameter set NAL units.
#[derive(Debug, Clone, Default)]
pub struct Config<'a> {
    pub length_size: usize,
    pub nals: Vec<&'a [u8]>,
}

pub fn parse_hvcc(b: &[u8]) -> Result<Config<'_>, Error> {
    if b.len() < 23 {
        return Err(bad("hevc: an hvcC record cut short"));
    }
    if b[0] != 1 {
        return Err(Error::Unsupported("hevc: an hvcC record of another version"));
    }
    let length_size = (b[21] & 3) as usize + 1;
    if length_size == 3 {
        return Err(bad("hevc: an hvcC length size of 3"));
    }
    let arrays = b[22];
    let mut at = 23;
    let mut nals = Vec::new();
    for _ in 0..arrays {
        if at + 3 > b.len() {
            return Err(bad("hevc: an hvcC array cut short"));
        }
        let n = u16::from_be_bytes([b[at + 1], b[at + 2]]);
        at += 3;
        for _ in 0..n {
            if at + 2 > b.len() {
                return Err(bad("hevc: an hvcC NAL unit cut short"));
            }
            let len = u16::from_be_bytes([b[at], b[at + 1]]) as usize;
            at += 2;
            if at + len > b.len() {
                return Err(bad("hevc: an hvcC NAL unit cut short"));
            }
            if len > 0 {
                nals.push(&b[at..at + len]);
            }
            at += len;
        }
    }
    Ok(Config { length_size, nals })
}

/// The decoding of one stream: parameter sets kept by id, the picture being decoded, the
/// pictures finished.
pub struct Decoder {
    sps: Vec<Option<Sps>>,
    pps: Vec<Option<Pps>>,
    cur: Option<Pic>,
    /// a picture being skipped (not intra): its slices are read past until the next picture
    skipping: bool,
    carry: ctu::Carry,
    prev: Option<SliceHeader>,
    out: Vec<Frame>,
    max_pixels: u64,
    /// pictures skipped because they were not intra
    pub skipped: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder { sps: vec![None; 16], pps: vec![None; 64], cur: None, skipping: false, carry: ctu::Carry::default(), prev: None, out: Vec::new(), max_pixels: MAX_LUMA_PS, skipped: 0 }
    }

    /// A decoder that refuses pictures of more than `max_pixels` luma samples.
    pub fn with_limit(max_pixels: u64) -> Decoder {
        Decoder { max_pixels: max_pixels.min(MAX_LUMA_PS), ..Decoder::new() }
    }

    /// Decodes one NAL unit (with its two-byte header, emulation prevention in place).
    pub fn decode_nal(&mut self, nal: &[u8]) -> Result<(), Error> {
        if nal.len() < 2 {
            return Err(bad("hevc: a NAL unit shorter than its header"));
        }
        if nal[0] & 0x80 != 0 {
            return Err(bad("hevc: forbidden_zero_bit set"));
        }
        let kind = (nal[0] >> 1) & 63;
        let layer = ((nal[0] & 1) << 5) | (nal[1] >> 3);
        if layer != 0 {
            return Ok(());
        }
        match kind {
            0..=9 | 16..=21 => {
                let rbsp = unescape(&nal[2..]);
                self.slice(kind, &rbsp)
            }
            33 => {
                self.finish()?;
                let sps = parse_sps(&unescape(&nal[2..]))?;
                let id = sps.id as usize;
                self.sps[id] = Some(sps);
                Ok(())
            }
            34 => {
                self.finish()?;
                let pps = parse_pps(&unescape(&nal[2..]))?;
                let id = pps.id as usize;
                self.pps[id] = Some(pps);
                Ok(())
            }
            35..=37 => self.finish(),
            40 => {
                self.suffix_sei(&unescape(&nal[2..]));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn slice(&mut self, kind: u8, rbsp: &[u8]) -> Result<(), Error> {
        let first = rbsp.first().is_some_and(|b| b & 0x80 != 0);
        if first {
            self.finish()?;
        } else if self.skipping {
            return Ok(());
        } else if self.cur.is_none() {
            return Err(bad("hevc: a slice segment with no first one of its picture"));
        }
        let (sps_all, pps_all) = (&self.sps, &self.pps);
        let lookup = |id: u32| -> Option<(Pps, Sps)> {
            let pps = pps_all.get(id as usize)?.as_ref()?;
            let sps = sps_all.get(pps.sps_id as usize)?.as_ref()?;
            Some((pps.clone(), sps.clone()))
        };
        let prev = if first { None } else { self.prev.as_ref() };
        let (h, pps, sps) = slice::parse(rbsp, kind, &lookup, prev)?;
        if first {
            if h.slice_type != slice::I {
                self.skipping = true;
                self.skipped += 1;
                return Ok(());
            }
            if sps.separate_colour_plane {
                return Err(Error::Unsupported("hevc: separate colour planes"));
            }
            if sps.width as u64 * sps.height as u64 > self.max_pixels {
                return Err(Error::Unsupported("hevc: a picture larger than the limit"));
            }
            let tiles = Tiles::new(&sps, &pps)?;
            let mut pic = Pic::new(&sps, &pps, tiles);
            pic.poc = h.poc_lsb as i32;
            pic.nal_type = kind;
            pic.pic_output = h.pic_output;
            self.cur = Some(pic);
            self.carry = ctu::Carry::default();
        } else if h.slice_type != slice::I {
            self.cur = None;
            self.skipping = true;
            self.skipped += 1;
            return Ok(());
        }
        let pic = self.cur.as_mut().ok_or(bad("hevc: no picture"))?;
        if pic.pps.id != pps.id || pic.sps.id != sps.id {
            return Err(bad("hevc: slices of one picture with different parameter sets"));
        }
        let r = ctu::decode_slice(pic, &mut self.carry, &h, rbsp);
        if !h.dependent {
            self.prev = Some(h);
        } else if let Some(p) = self.prev.as_mut() {
            p.entry_points.clear();
        }
        if r.is_err() {
            self.cur = None;
        }
        r
    }

    /// The decoded picture hash SEI message (D.2.20), kept for the picture being decoded.
    fn suffix_sei(&mut self, rbsp: &[u8]) {
        let mut at = 0;
        while at + 2 <= rbsp.len() && rbsp[at] != 0x80 {
            let mut kind = 0usize;
            while at < rbsp.len() && rbsp[at] == 0xFF {
                kind += 255;
                at += 1;
            }
            let Some(&k) = rbsp.get(at) else { return };
            kind += k as usize;
            at += 1;
            let mut size = 0usize;
            while at < rbsp.len() && rbsp[at] == 0xFF {
                size += 255;
                at += 1;
            }
            let Some(&s) = rbsp.get(at) else { return };
            size += s as usize;
            at += 1;
            if at + size > rbsp.len() {
                return;
            }
            let p = &rbsp[at..at + size];
            if kind == 132 && !p.is_empty() {
                if let Some(pic) = self.cur.as_mut() {
                    let t = p[0];
                    let each = match t {
                        0 => 16,
                        1 => 2,
                        2 => 4,
                        _ => 0,
                    };
                    let comps = if pic.sps.chroma_format_idc == 0 { 1 } else { 3 };
                    if each > 0 && p.len() > each * comps {
                        let mut v = [[0u8; 16]; 3];
                        for (c, out) in v.iter_mut().enumerate().take(comps) {
                            out[..each].copy_from_slice(&p[1 + c * each..1 + (c + 1) * each]);
                        }
                        pic.hash = Some((t, v));
                    }
                }
            }
            at += size;
        }
    }

    /// Ends the picture being decoded: its filters, its hash, and the frame.
    fn finish(&mut self) -> Result<(), Error> {
        self.skipping = false;
        let Some(mut pic) = self.cur.take() else { return Ok(()) };
        if pic.decoded != pic.sps.pic_size_ctb() as usize {
            return Err(bad("hevc: a picture with CTBs missing"));
        }
        filter::deblock(&mut pic);
        filter::sao(&mut pic);
        let mut hash_ok = None;
        if let Some((t, want)) = pic.hash {
            let comps = if pic.sps.chroma_array_type == 0 { 1 } else { 3 };
            let mut ok = true;
            for c in 0..comps {
                let (w, d) = if c == 0 { (pic.w, pic.sps.bit_depth_y) } else { (pic.cw, pic.sps.bit_depth_c) };
                let got = hash::component(t, &pic.planes[c], w, d);
                ok &= got[..] == want[c][..got.len()];
            }
            hash_ok = Some(ok);
        }
        self.out.push(frame(pic, hash_ok));
        Ok(())
    }

    /// Ends the stream: the last picture finished.
    pub fn flush(&mut self) -> Result<(), Error> {
        self.finish()
    }

    /// The pictures finished so far, taken.
    pub fn take_frames(&mut self) -> Vec<Frame> {
        std::mem::take(&mut self.out)
    }
}

fn frame(pic: Pic, hash_ok: Option<bool>) -> Frame {
    let sps = &pic.sps;
    let [l, r, t, b] = sps.conf_win;
    let (w, h) = (pic.w - l as usize - r as usize, pic.h - t as usize - b as usize);
    let (sw, sh) = (sps.sub_w as usize, sps.sub_h as usize);
    let crop = |p: &[u16], stride: usize, x0: usize, y0: usize, cw: usize, ch: usize| -> Vec<u16> {
        let mut v = Vec::with_capacity(cw * ch);
        for y in y0..y0 + ch {
            v.extend_from_slice(&p[y * stride + x0..y * stride + x0 + cw]);
        }
        v
    };
    let mono = sps.chroma_array_type == 0;
    let y = crop(&pic.planes[0], pic.w, l as usize, t as usize, w, h);
    let (u, v) = if mono {
        let n = w.div_ceil(2) * h.div_ceil(2);
        let mid = 1u16 << (sps.bit_depth_c - 1);
        (vec![mid; n], vec![mid; n])
    } else {
        let (cw, ch) = (w / sw, h / sh);
        (crop(&pic.planes[1], pic.cw, l as usize / sw, t as usize / sh, cw, ch), crop(&pic.planes[2], pic.cw, l as usize / sw, t as usize / sh, cw, ch))
    };
    Frame {
        width: w as u32,
        height: h as u32,
        bit_depth: sps.bit_depth_y as u8,
        bit_depth_chroma: sps.bit_depth_c as u8,
        subsampling_x: mono || sw == 2,
        subsampling_y: mono || sh == 2,
        monochrome: mono,
        full_range: sps.colour.full_range,
        primaries: sps.colour.primaries,
        transfer: sps.colour.transfer,
        matrix: sps.colour.matrix,
        planes: [y, u, v],
        poc_lsb: pic.poc as u32,
        hash_ok,
    }
}

/// Decodes the intra pictures of an Annex B stream (the others are counted in
/// `Decoder::skipped`).
pub fn decode_annexb(data: &[u8]) -> Result<Vec<Frame>, Error> {
    let mut d = Decoder::new();
    for nal in split_annexb(data) {
        d.decode_nal(nal)?;
    }
    d.flush()?;
    Ok(d.take_frames())
}

/// Decodes one still image: an `hvcC` record and a sample of length-prefixed NAL units (an
/// HEIF item), with pictures held to `max_pixels`.
pub fn decode_image(hvcc: &[u8], sample: &[u8], max_pixels: u64) -> Result<Frame, Error> {
    let cfg = parse_hvcc(hvcc)?;
    let mut d = Decoder::with_limit(max_pixels);
    for nal in &cfg.nals {
        d.decode_nal(nal)?;
    }
    for nal in split_lengths(sample, cfg.length_size)? {
        d.decode_nal(nal)?;
    }
    d.flush()?;
    if d.skipped > 0 {
        return Err(Error::Unsupported("hevc: an image coded with inter prediction"));
    }
    d.take_frames().into_iter().next().ok_or(bad("hevc: an image with no picture"))
}
