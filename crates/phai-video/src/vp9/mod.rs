//! VP9 (ภ4): Phai's own decoder, written from the VP9 bitstream specification (v0.7) and nothing
//! else. `Decoder::decode` takes one packet (a frame, or a superframe of several) and gives the
//! frames it shows, in the order they are shown.
//!
//! - Profiles 0-3: 8, 10 and 12 bits; 4:2:0, 4:2:2, 4:4:0 and 4:4:4. Pixels are kept as `u16`
//!   for every depth, so one path serves all of them; profile 0 is the one exercised most.
//! - A broken packet gives an error and never a panic. After one, the decoder waits for the next
//!   key frame (or intra-only frame) and carries on from there; the frames between give an error
//!   saying so.
//! - Sizes are refused before anything is allocated when larger than 36 million pixels (any side
//!   up to the 65536 the header can say: the test vector vp90-2-13-largescaling is 20400x120).
//! - Nothing grows with the length of a stream: eight reference slots, four probability
//!   contexts, and the previous frame's motion vectors and segment map.

pub mod bits;
pub mod decode;
pub mod header;
pub mod inter;
pub mod intra;
pub mod loopfilter;
pub mod probs;
pub mod quant;
pub mod scan;
pub mod transform;

#[cfg(test)]
mod tests;

pub use crate::Error;

use decode::{FrameBuf, FrameDecoder, PrevMv, Tile};
use header::{Header, Persistent, RefInfo, KEY_FRAME, SWITCHABLE, TX_MODE_SELECT};
use probs::FrameContext;
use std::sync::Arc;

/// The widest or tallest frame decoded: all the header can say (16 bits + 1); the area is the
/// bound that matters.
pub const MAX_SIDE: u32 = 65536;
/// The most pixels a frame may have (8K is 33.2 million).
pub const MAX_PIXELS: u64 = 36_000_000;

/// A decoded frame: three planes of samples, each `plane_size(i)`, rows one after another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// The size it is meant to be shown at (render_size); the same as width x height unless the
    /// stream says otherwise.
    pub display_width: u32,
    pub display_height: u32,
    /// 8, 10 or 12.
    pub bit_depth: u8,
    /// Chroma halved across (4:2:0, 4:2:2) and down (4:2:0, 4:4:0).
    pub subsampling_x: bool,
    pub subsampling_y: bool,
    /// The spec's color_space (0 unknown, 1 BT.601, 2 BT.709, ... 7 sRGB) and whether the samples
    /// use the full range.
    pub color_space: u8,
    pub full_range: bool,
    /// Y, U, V (or G, B, R for sRGB).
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

/// What a reference slot holds besides its samples.
#[derive(Clone, Copy, Debug, Default)]
struct SlotMeta {
    color_space: u8,
    full_range: bool,
    display_width: u32,
    display_height: u32,
}

/// What is kept of the frame decoded last.
#[derive(Clone, Copy, Debug)]
struct Last {
    width: u32,
    height: u32,
    show_frame: bool,
    frame_type: u8,
}

/// The VP9 decoder: feed it packets in order.
pub struct Decoder {
    slots: [Option<Arc<FrameBuf>>; 8],
    meta: [SlotMeta; 8],
    contexts: Vec<FrameContext>,
    persistent: Persistent,
    last: Option<Last>,
    last_header: Option<Header>,
    prev_mvs: Vec<PrevMv>,
    prev_seg: Vec<u8>,
    need_key: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder {
            slots: Default::default(),
            meta: [SlotMeta::default(); 8],
            contexts: vec![FrameContext::default(); 4],
            persistent: Persistent::default(),
            last: None,
            last_header: None,
            prev_mvs: Vec::new(),
            prev_seg: Vec::new(),
            need_key: true,
        }
    }

    /// Decodes one packet; gives the frames it shows (none for a hidden frame, two or more for a
    /// superframe that shows more than one).
    /// What the decoder holds between packets, in bytes (for the tests: a long stream must not
    /// make it grow).
    #[cfg(test)]
    pub(crate) fn footprint(&self) -> usize {
        let slots: usize = self.slots.iter().flatten().map(|b| b.planes.iter().map(|p| p.data.capacity() * 2).sum::<usize>()).sum();
        slots + self.contexts.capacity() * std::mem::size_of::<FrameContext>() + self.prev_mvs.capacity() * std::mem::size_of::<PrevMv>() + self.prev_seg.capacity()
    }

    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<Frame>, Error> {
        let parts = split_superframe(data)?;
        let mut out = Vec::new();
        for part in parts {
            if part.is_empty() {
                continue;
            }
            match self.decode_one(part) {
                Ok(Some(f)) => out.push(f),
                Ok(None) => {}
                Err(e) => {
                    self.need_key = true;
                    return Err(e);
                }
            }
        }
        Ok(out)
    }

    fn decode_one(&mut self, data: &[u8]) -> Result<Option<Frame>, Error> {
        const WAITING: Error = Error::Bad("waiting for a key frame");
        let mut refs_info: [Option<RefInfo>; 8] = [None; 8];
        for (i, s) in self.slots.iter().enumerate() {
            if let Some(b) = s {
                refs_info[i] = Some(RefInfo { width: b.width, height: b.height, bit_depth: b.bit_depth, ss_x: b.ss_x, ss_y: b.ss_y });
            }
        }
        let mut h = match header::uncompressed(data, &mut self.persistent, &refs_info, self.last_header.as_ref()) {
            Ok(h) => h,
            Err(_) if self.need_key => return Err(WAITING),
            Err(e) => return Err(e),
        };
        if h.show_existing_frame {
            if self.need_key {
                return Err(WAITING);
            }
            let slot = self.slots[h.frame_to_show & 7].clone().ok_or(Error::Bad("show_existing_frame of an empty slot"))?;
            return Ok(Some(make_frame(&slot, self.meta[h.frame_to_show & 7])));
        }
        if h.width > MAX_SIDE || h.height > MAX_SIDE || h.width as u64 * h.height as u64 > MAX_PIXELS {
            return Err(Error::Bad("a frame larger than this decoder takes"));
        }
        if h.tile_cols_log2 > 6 {
            return Err(Error::Bad("more than 64 tile columns"));
        }
        if self.need_key {
            if !h.is_intra() {
                return Err(WAITING);
            }
            // starting again: nothing decoded before the break is a reference any more
            self.slots = Default::default();
        }
        if h.error_resilient {
            // setup_past_independence clears the sign bias too (as libvpx does)
            h.sign_bias = [false; 4];
        }
        let mi_n = h.mi_rows() * h.mi_cols();
        let size_changed = self.last.is_none_or(|l| l.width != h.width || l.height != h.height);
        if h.reset_contexts {
            let d = FrameContext::default();
            if h.frame_type == KEY_FRAME || h.error_resilient || h.reset_frame_context == 3 {
                for c in self.contexts.iter_mut() {
                    *c = d.clone();
                }
            } else if h.reset_frame_context == 2 {
                self.contexts[h.frame_context_idx & 3] = d;
            }
            h.frame_context_idx = 0;
        }
        if h.reset_contexts || size_changed || self.prev_seg.len() != mi_n {
            self.prev_seg.clear();
            self.prev_seg.resize(mi_n, 0);
        }
        let ctx_idx = h.frame_context_idx & 3;
        let mut fc = self.contexts[ctx_idx].clone();
        let comp_start = h.uncompressed_size;
        let comp_end = comp_start.checked_add(h.header_size).filter(|&e| e <= data.len()).ok_or(Error::Bad("the compressed header runs past the frame"))?;
        header::compressed(&data[comp_start..comp_end], &mut h, &mut fc)?;

        let mut refs: [Option<Arc<FrameBuf>>; 3] = [None, None, None];
        if !h.is_intra() {
            for i in 0..3 {
                refs[i] = self.slots[h.ref_frame_idx[i] & 7].clone();
            }
        }
        let use_prev = !h.error_resilient && !h.is_intra() && !size_changed && self.last.is_some_and(|l| l.show_frame) && self.prev_mvs.len() == mi_n;
        let seg = self.persistent.seg.clone();
        let lf = self.persistent.lf.clone();
        let (frame, mi, cur_seg, counts) = {
            let mut fd = FrameDecoder::new(&h, &fc, &seg, &lf, if use_prev { Some(&self.prev_mvs) } else { None }, &self.prev_seg, [refs[0].as_deref(), refs[1].as_deref(), refs[2].as_deref()]);
            decode_tiles(&mut fd, &h, data, comp_end)?;
            (std::mem::take(&mut fd.frame), std::mem::take(&mut fd.mi), std::mem::take(&mut fd.cur_seg), std::mem::take(&mut fd.counts))
        };
        let mut frame = frame;
        if lf.level != 0 {
            let mi_cols = h.mi_cols();
            let (ssx, ssy) = (h.ss_x, h.ss_y);
            let [p0, p1, p2] = &mut frame.planes;
            let mut planes = [
                loopfilter::PlaneMut { data: &mut p0.data, stride: p0.stride, ss_x: 0, ss_y: 0 },
                loopfilter::PlaneMut { data: &mut p1.data, stride: p1.stride, ss_x: ssx as u32, ss_y: ssy as u32 },
                loopfilter::PlaneMut { data: &mut p2.data, stride: p2.stride, ss_x: ssx as u32, ss_y: ssy as u32 },
            ];
            loopfilter::filter_frame(&mut planes, h.mi_rows(), mi_cols, lf.sharpness, h.bit_depth, |r, c| {
                let m = &mi[r * mi_cols + c];
                loopfilter::LfBlock {
                    level: m.level,
                    tx: m.tx_size,
                    uv_tx: decode::uv_tx_size(m.sb_type as usize, m.tx_size, ssx, ssy),
                    skip_inter: m.skip && m.is_inter,
                    row0: m.row0 as u32,
                    col0: m.col0 as u32,
                }
            });
        }
        if !h.error_resilient && !h.frame_parallel {
            let pre = &self.contexts[ctx_idx];
            let last_key = self.last.is_some_and(|l| l.frame_type == KEY_FRAME);
            probs::adapt_coef(&mut fc, pre, &counts, h.is_intra(), last_key, 3);
            if !h.is_intra() {
                probs::adapt_noncoef(&mut fc, pre, &counts, h.interp_filter == SWITCHABLE, h.tx_mode == TX_MODE_SELECT, h.allow_hp);
            }
        }
        if h.refresh_frame_context {
            self.contexts[ctx_idx] = fc;
        }
        let meta = SlotMeta { color_space: h.color_space, full_range: h.color_range, display_width: h.render_width, display_height: h.render_height };
        let buf = Arc::new(frame);
        for i in 0..8 {
            if (h.refresh_frame_flags >> i) & 1 == 1 {
                self.slots[i] = Some(buf.clone());
                self.meta[i] = meta;
            }
        }
        self.prev_mvs.clear();
        self.prev_mvs.extend(mi.iter().map(|m| PrevMv { ref_frame: m.ref_frame, mv: [m.mv[3][0], m.mv[3][1]] }));
        if seg.enabled && seg.update_map {
            // spec 8.1 step 3: only a frame that sends the map changes the one kept
            self.prev_seg = cur_seg;
        }
        self.last = Some(Last { width: h.width, height: h.height, show_frame: h.show_frame, frame_type: h.frame_type });
        let show = h.show_frame;
        self.last_header = Some(h);
        self.need_key = false;
        Ok(if show { Some(make_frame(&buf, meta)) } else { None })
    }
}

/// The tiles of a frame, each with its 4-byte size but the last (spec 6.4).
fn decode_tiles(fd: &mut FrameDecoder, h: &Header, data: &[u8], start: usize) -> Result<(), Error> {
    let tile_cols = 1usize << h.tile_cols_log2;
    let tile_rows = 1usize << h.tile_rows_log2;
    let (mi_rows, mi_cols) = (h.mi_rows(), h.mi_cols());
    let offset = |i: usize, mis: usize, log2: u32| -> usize {
        let sbs = mis.div_ceil(8);
        (((i * sbs) >> log2) << 3).min(mis)
    };
    let mut pos = start;
    for tr in 0..tile_rows {
        for tc in 0..tile_cols {
            let last = tr == tile_rows - 1 && tc == tile_cols - 1;
            let size = if last {
                data.len() - pos
            } else {
                let b = data.get(pos..pos + 4).ok_or(Error::Bad("a tile size cut short"))?;
                pos += 4;
                let s = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
                if s > data.len() - pos {
                    return Err(Error::Bad("a tile larger than the frame"));
                }
                s
            };
            let tile = Tile { row_start: offset(tr, mi_rows, h.tile_rows_log2), row_end: offset(tr + 1, mi_rows, h.tile_rows_log2), col_start: offset(tc, mi_cols, h.tile_cols_log2), col_end: offset(tc + 1, mi_cols, h.tile_cols_log2) };
            fd.decode_tile(&data[pos..pos + size], tile)?;
            pos += size;
        }
    }
    Ok(())
}

/// The frames of a packet: those its superframe index lists (spec Annex B), or the packet itself.
pub fn split_superframe(data: &[u8]) -> Result<Vec<&[u8]>, Error> {
    if let Some(&marker) = data.last() {
        if marker & 0xe0 == 0xc0 {
            let frames = (marker & 7) as usize + 1;
            let mag = ((marker >> 3) & 3) as usize + 1;
            let index_sz = 2 + mag * frames;
            if data.len() >= index_sz && data[data.len() - index_sz] == marker {
                let avail = data.len() - index_sz;
                let idx = &data[data.len() - index_sz + 1..];
                let mut out = Vec::with_capacity(frames);
                let mut pos = 0usize;
                for f in 0..frames {
                    let mut sz = 0usize;
                    for b in 0..mag {
                        sz |= (idx[f * mag + b] as usize) << (8 * b);
                    }
                    if sz > avail - pos {
                        return Err(Error::Bad("a superframe index larger than its data"));
                    }
                    out.push(&data[pos..pos + sz]);
                    pos += sz;
                }
                return Ok(out);
            }
        }
    }
    Ok(vec![data])
}

fn make_frame(b: &FrameBuf, m: SlotMeta) -> Frame {
    let planes = std::array::from_fn(|i| {
        let p = &b.planes[i];
        let mut v = Vec::with_capacity(p.width * p.height);
        for y in 0..p.height {
            v.extend_from_slice(&p.data[y * p.stride..y * p.stride + p.width]);
        }
        v
    });
    Frame {
        width: b.width,
        height: b.height,
        display_width: m.display_width,
        display_height: m.display_height,
        bit_depth: b.bit_depth,
        subsampling_x: b.ss_x,
        subsampling_y: b.ss_y,
        color_space: m.color_space,
        full_range: m.full_range,
        planes,
    }
}
