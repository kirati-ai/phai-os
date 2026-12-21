//! phai-av1: AV1 (AOMedia's AV1 Bitstream & Decoding Process Specification, 2019 with errata), written
//! from the specification alone: OBUs and headers (5), the symbol decoder and CDFs (8.2-8.3),
//! block decoding (5.11, 6.10), prediction (7.11), reconstruction (7.12-7.13), the loop filter
//! (7.14), CDEF (7.15), superres (7.16), loop restoration (7.17), film grain (7.18.3), motion
//! vector prediction and the motion field (7.9-7.10), and the reference bookkeeping (7.20-7.21).
//!
//! `Decoder::new()`, `set_threads(n)` and `decode(temporal_unit) -> Result<Vec<Frame>, Error>`,
//! as VP9's: a packet is one temporal unit of OBUs as Matroska's V_AV1, MP4's av01 and IVF carry
//! them (the low-overhead format, 5.2), or Annex B's length-delimited one with `set_annex_b`.
//! A frame is a [`Frame`]: its planes of samples, Y U V (or G B R), 8 to 12 bits.
//!
//! What goes wrong in a stream is an error, never a panic: a frame that cannot be decoded makes
//! the decoder wait for the next key frame. Sizes past MAX_PIXELS are refused before anything is
//! allocated.

//!
//! Phai OS's video player (phai-video) wrote it and checked it against libaom's conformance
//! vectors (242 of 242 frame-exact); it moved into Phai Studio on 2026-12-17 so phai-image reads
//! AVIF with the same decoder (Studio cannot depend on phai-os; phai-video reads it by path).
//! The checks went with it (`tests.rs`; the vectors in `tests/av1`, all of them in
//! `D:\Project.Rust\specs-dl\av1\vectors`).

#![allow(dead_code)]
// a reader of bytes: no unsafe, with one exception the owner allowed on 2026-12-12: `simd`,
// where the only unsafe is calling a function written with the CPU's own instructions after
// asking the CPU whether it has them
#![deny(unsafe_code)]
// the decoder as phai-video wrote it, lifted whole: its loops follow the specification's own
// (an index for each array, as the pseudocode has them), its functions take the arguments the
// specification's do, and `drop` ends a borrow where the next step needs the data back
#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::drop_non_drop,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::if_same_then_else,
    clippy::needless_late_init,
    clippy::unnecessary_cast,
    clippy::items_after_test_module
)]

mod simd;

/// What went wrong: the stream is broken or asks for more than is allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Bad(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Error::Bad(w) = self;
        write!(f, "{w}")
    }
}

impl std::error::Error for Error {}

/// A decoded frame: its planes of samples (one u16 each, whatever the bit depth).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// The size it is meant to be shown at (render_size); the same as width x height unless the
    /// stream says otherwise.
    pub display_width: u32,
    pub display_height: u32,
    /// 8, 10 or 12.
    pub bit_depth: u8,
    /// Chroma halved across (4:2:0, 4:2:2) and down (4:2:0).
    pub subsampling_x: bool,
    pub subsampling_y: bool,
    /// The colour space in VP9's numbering (0 unknown, 1 BT.601, 2 BT.709, ... 7 sRGB), as
    /// phai-video shows every decoder's frames, and whether the samples use the full range.
    pub color_space: u8,
    pub full_range: bool,
    /// The sequence header's colour description as ITU-T H.273 numbers it (2 unspecified when
    /// the stream does not say): colour primaries, transfer characteristics and matrix
    /// coefficients, for a reader that turns the planes into RGB itself (AVIF).
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    /// Y, U, V (or G, B, R for sRGB); a monochrome stream's U and V are mid-grey.
    pub planes: [Vec<u16>; 3],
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
use std::sync::Arc;

mod bits;
mod cdf;
mod consts;
mod decode;
mod grain;
mod header;
mod cdef;
mod inter;
mod lf;
mod lr;
mod mvpred;
mod obu;
mod prof;
mod qm;
mod recon;
mod symbol;
mod tables;
mod tile;
mod transform;

/// Warped_Filters (for simd.rs's tests).
#[cfg(test)]
pub(crate) fn warped_filters() -> [[i16; 8]; 193] {
    tables::WARPED_FILTERS
}

/// Subpel_Filters (for simd.rs's tests).
#[cfg(test)]
pub(crate) fn subpel_filters() -> [[[i16; 8]; 16]; 6] {
    tables::SUBPEL_FILTERS
}

#[cfg(test)]
mod tests;

use consts::*;
use header::{FrameHeader, RefInfo};
use obu::*;

/// The most samples a frame may have (8K is 33.2 million), as VP9's.
pub const MAX_PIXELS: u64 = 36_000_000;

/// One plane of samples, `stride` apart, at least `w` x `h` of them.
#[derive(Clone, Debug, Default)]
pub struct Plane {
    pub data: Vec<u16>,
    pub stride: usize,
    pub w: usize,
    pub h: usize,
}

impl Plane {
    pub fn new(w: usize, h: usize, stride: usize, rows: usize, fill: u16) -> Plane {
        Plane { data: vec![fill; stride * rows.max(h)], stride, w, h }
    }
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> u16 {
        self.data[y * self.stride + x]
    }
}

/// What a reference slot keeps besides its RefInfo (7.20): the frame after every filter, its
/// CDFs after the frame, its motion vectors for the motion field (7.19), its segment ids and the
/// order hints of its own references.
pub struct RefData {
    pub planes: [Plane; 3],
    pub cdfs: Box<cdf::Cdfs>,
    /// MfRefFrames and MfMvs (7.19), one per mi, mi_cols wide.
    pub mf_ref_frames: Vec<i8>,
    pub mf_mvs: Vec<[i16; 2]>,
    pub segment_ids: Vec<u8>,
    pub saved_order_hints: [u32; 8],
    pub color_space: u8,
    pub full_range: bool,
}

/// Luma samples a thread is given at least (a 256 x 256 block): below it a frame is decoded on
/// fewer threads, a frame smaller than it on the caller's alone.
const SAMPLES_A_THREAD: usize = 256 * 256;

/// The AV1 decoder: feed it temporal units in order.
pub struct Decoder {
    seq: Option<SequenceHeader>,
    refs: [RefInfo; 8],
    data: [Option<Arc<RefData>>; 8],
    threads: usize,
    annex_b: bool,
    /// Headers and bookkeeping only, no samples (for the tests of phase 1).
    headers_only: bool,
    need_key: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

/// A frame whose header is read and whose tiles are being gathered.
struct Pending<'a> {
    hdr: FrameHeader,
    tiles: Vec<&'a [u8]>,
    /// Read only to find its end: frames after an error, until a key frame.
    skip: bool,
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder { seq: None, refs: Default::default(), data: Default::default(), threads: 0, annex_b: false, headers_only: false, need_key: true }
    }

    /// At most `n` threads for a frame's tiles and filters (0: as many as the machine has, up
    /// to 12; 1: all on the caller's thread). The frames are the same either way.
    pub fn set_threads(&mut self, n: usize) {
        self.threads = n;
    }

    /// Packets in Annex B's length-delimited format (temporal_unit( sz ) of Annex B) instead of
    /// the low-overhead one.
    pub fn set_annex_b(&mut self, on: bool) {
        self.annex_b = on;
    }

    #[cfg(test)]
    pub(crate) fn set_headers_only(&mut self, on: bool) {
        self.headers_only = on;
    }

    fn thread_count(&self) -> usize {
        if self.threads == 0 {
            std::thread::available_parallelism().map_or(1, |n| n.get()).min(12)
        } else {
            self.threads
        }
    }

    /// The threads for a frame of `samples` luma samples: one for each `SAMPLES_A_THREAD`, at
    /// least one, at most `thread_count`. Starting threads costs more than a small frame takes on
    /// one (an AVIF sequence of 2 x 2 frames: 19 µs a frame on one thread, 1 ms on eight).
    fn threads_for(&self, samples: usize) -> usize {
        (samples / SAMPLES_A_THREAD).clamp(1, self.thread_count().max(1))
    }

    /// Decodes one temporal unit; gives the frames it shows, in order.
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<Frame>, Error> {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.decode_unit(data)));
        match r {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => {
                self.need_key = true;
                Err(e)
            }
            Err(_) => {
                self.need_key = true;
                Err(Error::Bad("the AV1 decoder failed on this packet"))
            }
        }
    }

    fn decode_unit(&mut self, data: &[u8]) -> Result<Vec<Frame>, Error> {
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let obus = if self.annex_b { split_annex_b(data)? } else { split_low_overhead(data)? };
        let mut out: Vec<Frame> = Vec::new();
        let mut pending: Option<Pending> = None;
        let mut seen_frame_header = false;
        for o in obus {
            if o.kind != OBU_SEQUENCE_HEADER && o.kind != OBU_TEMPORAL_DELIMITER && o.has_extension {
                // drop_obu (7.5): the OBUs of layers outside operating point 0
                if let Some(seq) = &self.seq {
                    if seq.op_idc != 0 {
                        let in_t = (seq.op_idc >> o.temporal_id) & 1 == 1;
                        let in_s = (seq.op_idc >> (o.spatial_id + 8)) & 1 == 1;
                        if !in_t || !in_s {
                            continue;
                        }
                    }
                }
            }
            match o.kind {
                OBU_SEQUENCE_HEADER => {
                    let s = SequenceHeader::parse(o.payload)?;
                    if s.max_frame_width as u64 * s.max_frame_height as u64 > MAX_PIXELS {
                        return Err(Error::Bad("an AV1 frame larger than 36 million samples"));
                    }
                    self.seq = Some(s);
                }
                OBU_TEMPORAL_DELIMITER => seen_frame_header = false,
                OBU_FRAME_HEADER | OBU_REDUNDANT_FRAME_HEADER | OBU_FRAME => {
                    if seen_frame_header {
                        // frame_header_copy: the same header again
                        if o.kind == OBU_FRAME {
                            return Err(Error::Bad("an AV1 frame OBU inside a frame"));
                        }
                        continue;
                    }
                    if o.kind == OBU_REDUNDANT_FRAME_HEADER {
                        continue;
                    }
                    let seq = self.seq.clone().ok_or(Error::Bad("an AV1 frame before its sequence header"))?;
                    let (hdr, changes) = header::parse(&seq, &self.refs, o.payload, o.temporal_id, o.spatial_id)?;
                    if hdr.show_existing_frame {
                        if let Some(f) = self.show_existing(&seq, &hdr)? {
                            out.push(f);
                        }
                        continue;
                    }
                    // after an error, frames are skipped until a key frame
                    let skip = self.need_key && !(hdr.frame_type == KEY_FRAME && hdr.show_frame);
                    if hdr.upscaled_width as u64 * hdr.frame_height as u64 > MAX_PIXELS || hdr.upscaled_width > 65536 || hdr.frame_height > 65536 {
                        return Err(Error::Bad("an AV1 frame larger than 36 million samples"));
                    }
                    if !skip {
                        for i in 0..NUM_REF_FRAMES {
                            if !changes.valid[i] {
                                self.refs[i].valid = false;
                            }
                            self.refs[i].order_hint = changes.order_hint[i];
                        }
                    }
                    seen_frame_header = true;
                    let mut p = Pending { tiles: Vec::with_capacity(hdr.tile_cols * hdr.tile_rows), hdr, skip };
                    if o.kind == OBU_FRAME {
                        // byte_alignment, then the tile group
                        let rest = o.payload.get(p.hdr.header_bytes..).ok_or(Error::Bad("an AV1 frame OBU cut short"))?;
                        if self.tile_group(&seq, &mut p, rest)? {
                            if let Some(f) = self.finish_frame(&seq, p)? {
                                out.push(f);
                            }
                            seen_frame_header = false;
                            continue;
                        }
                    }
                    pending = Some(p);
                }
                OBU_TILE_GROUP => {
                    let seq = self.seq.clone().ok_or(Error::Bad("an AV1 tile group before its sequence header"))?;
                    let Some(mut p) = pending.take() else {
                        return Err(Error::Bad("an AV1 tile group without its frame header"));
                    };
                    if self.tile_group(&seq, &mut p, o.payload)? {
                        if let Some(f) = self.finish_frame(&seq, p)? {
                            out.push(f);
                        }
                        seen_frame_header = false;
                    } else {
                        pending = Some(p);
                    }
                }
                _ => {}
            }
        }
        if pending.is_some() {
            return Err(Error::Bad("an AV1 temporal unit ends inside a frame"));
        }
        // 7.18.1: with layers, the frame shown is the last (the highest spatial layer)
        if let Some(seq) = &self.seq {
            if seq.op_idc != 0 && out.len() > 1 {
                let last = out.pop();
                out.clear();
                out.extend(last);
            }
        }
        Ok(out)
    }

    /// tile_group_obu (5.11.1): the tiles' bytes. True when the frame's last tile is in.
    fn tile_group<'a>(&self, _seq: &SequenceHeader, p: &mut Pending<'a>, data: &'a [u8]) -> Result<bool, Error> {
        let (start, end, pos) = header::tile_group_header(&p.hdr, data)?;
        if start != p.tiles.len() {
            return Err(Error::Bad("AV1 tile groups out of order"));
        }
        let mut rest = &data[pos..];
        for t in start..=end {
            let size = if t == end {
                rest.len()
            } else {
                let n = p.hdr.tile_size_bytes as usize;
                if rest.len() < n {
                    return Err(Error::Bad("an AV1 tile size cut short"));
                }
                let mut v = 0usize;
                for (i, b) in rest[..n].iter().enumerate() {
                    v |= (*b as usize) << (8 * i);
                }
                rest = &rest[n..];
                v + 1
            };
            if size > rest.len() || size == 0 {
                return Err(Error::Bad("an AV1 tile larger than its data"));
            }
            p.tiles.push(&rest[..size]);
            rest = &rest[size..];
        }
        Ok(end + 1 == p.hdr.tile_cols * p.hdr.tile_rows)
    }

    /// The frame's tiles decoded, decode_frame_wrapup (7.4), the reference update (7.20) and
    /// the output (7.18).
    fn finish_frame(&mut self, seq: &SequenceHeader, p: Pending) -> Result<Option<Frame>, Error> {
        if p.skip {
            return Ok(None);
        }
        let hdr = p.hdr;
        let color_space = color_space(seq);
        let data = if self.headers_only {
            None
        } else {
            let threads = self.threads_for(hdr.mi_cols * hdr.mi_rows * 16);
            let mut d = decode::decode_frame(seq, &hdr, &self.refs, &self.data, &p.tiles, threads)?;
            d.color_space = color_space;
            d.full_range = seq.color_range;
            Some(Arc::new(d))
        };
        if hdr.frame_type == KEY_FRAME && hdr.show_frame {
            self.need_key = false;
        }
        let info = ref_info(seq, &hdr);
        for i in 0..NUM_REF_FRAMES {
            if (hdr.refresh_frame_flags >> i) & 1 == 1 {
                self.refs[i] = info.clone();
                self.data[i] = data.clone();
            }
        }
        if !hdr.show_frame {
            return Ok(None);
        }
        Ok(Some(self.output(seq, &info, data.as_deref(), &hdr.film_grain)?))
    }

    /// show_existing_frame (7.21 and 7.20 for a key frame; 7.18 to show it).
    fn show_existing(&mut self, seq: &SequenceHeader, hdr: &FrameHeader) -> Result<Option<Frame>, Error> {
        let idx = hdr.frame_to_show_map_idx;
        if self.need_key && hdr.frame_type != KEY_FRAME {
            return Ok(None);
        }
        let info = self.refs[idx].clone();
        let data = self.data[idx].clone();
        if !self.headers_only && data.is_none() {
            return Err(Error::Bad("show_existing_frame of an empty reference"));
        }
        if hdr.frame_type == KEY_FRAME {
            // the reference frame loading process, then every slot refreshed with it
            for i in 0..NUM_REF_FRAMES {
                self.refs[i] = info.clone();
                self.data[i] = data.clone();
            }
            self.need_key = false;
        }
        Ok(Some(self.output(seq, &info, data.as_deref(), &hdr.film_grain)?))
    }

    /// The output process (7.18): the upscaled frame, UpscaledWidth x FrameHeight, with film
    /// grain when the frame asks for it.
    fn output(&self, seq: &SequenceHeader, info: &RefInfo, data: Option<&RefData>, grain: &header::FilmGrain) -> Result<Frame, Error> {
        let t = prof::time(prof::Stage::Output);
        let w = info.upscaled_width as usize;
        let h = info.frame_height as usize;
        let (ssx, ssy) = (info.subsampling_x, info.subsampling_y);
        let cw = (w + ssx as usize) >> ssx as usize;
        let ch = (h + ssy as usize) >> ssy as usize;
        let mut planes: [Vec<u16>; 3] = Default::default();
        let mid = 1u16 << (info.bit_depth - 1);
        // the rows copied by bands of 64 on threads
        let mut items: Vec<(usize, usize, &mut [u16])> = Vec::new();
        for (i, plane) in planes.iter_mut().enumerate() {
            let (pw, ph) = if i == 0 { (w, h) } else { (cw, ch) };
            match data {
                Some(_) if i == 0 || seq.num_planes > 1 => {
                    *plane = vec![0; pw * ph];
                    items.extend(plane.chunks_mut((64 * pw).max(1)).enumerate().map(|(k, c)| (i, k * 64, c)));
                }
                // monochrome: the chroma planes at the middle value
                _ => *plane = vec![mid; pw * ph],
            }
        }
        if let Some(d) = data {
            let copy = |(i, y0, band): (usize, usize, &mut [u16])| {
                let pw = if i == 0 { w } else { cw };
                let src = &d.planes[i];
                for (y, row) in band.chunks_mut(pw.max(1)).enumerate() {
                    let s = (y0 + y) * src.stride;
                    row.copy_from_slice(&src.data[s..s + pw]);
                }
            };
            lf::for_each(items, self.threads_for(w * h), copy);
        }
        let mut f = Frame {
            width: w as u32,
            height: h as u32,
            display_width: info.render_width,
            display_height: info.render_height,
            bit_depth: info.bit_depth as u8,
            subsampling_x: ssx,
            subsampling_y: ssy,
            color_space: data.map_or(color_space(seq), |d| d.color_space),
            full_range: data.map_or(seq.color_range, |d| d.full_range),
            primaries: seq.color_primaries.min(255) as u8,
            transfer: seq.transfer_characteristics.min(255) as u8,
            matrix: seq.matrix_coefficients.min(255) as u8,
            planes,
        };
        drop(t);
        if seq.film_grain_params_present && grain.apply_grain && data.is_some() {
            let _t = prof::time(prof::Stage::FilmGrain);
            grain::apply(seq, grain, &mut f, self.threads_for(info.upscaled_width as usize * info.frame_height as usize));
        }
        Ok(f)
    }
}

/// What the reference update (7.20) keeps of a frame header.
fn ref_info(seq: &SequenceHeader, h: &FrameHeader) -> RefInfo {
    RefInfo {
        valid: true,
        frame_id: h.current_frame_id,
        upscaled_width: h.upscaled_width,
        frame_width: h.frame_width,
        frame_height: h.frame_height,
        render_width: h.render_width,
        render_height: h.render_height,
        mi_cols: h.mi_cols,
        mi_rows: h.mi_rows,
        frame_type: h.frame_type,
        order_hint: h.order_hint,
        bit_depth: seq.bit_depth,
        subsampling_x: seq.subsampling_x,
        subsampling_y: seq.subsampling_y,
        showable: h.showable_frame,
        gm_params: h.gm_params,
        lf_ref_deltas: h.loop_filter_ref_deltas,
        lf_mode_deltas: h.loop_filter_mode_deltas,
        feature_enabled: h.feature_enabled,
        feature_data: h.feature_data,
        grain: h.film_grain.clone(),
    }
}

/// AV1's matrix_coefficients (H.273) as VP9's color_space code, which `Frame` carries.
fn color_space(seq: &SequenceHeader) -> u8 {
    match seq.matrix_coefficients {
        0 => 7,
        1 => 2,
        5 | 6 => 1,
        7 => 4,
        9 | 10 => 5,
        _ => 0,
    }
}
