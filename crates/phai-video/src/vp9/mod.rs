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
//! - Tile columns are decoded on threads of their own (as many as the machine has, up to 12, no
//!   more than the frame's tile columns; `Decoder::set_threads` sets it): spec 6.4 makes tiles
//!   of different columns independent within a frame, so each thread writes its own columns of
//!   the frame's rows. The loop filter then runs superblock rows on threads, a wavefront in the
//!   spec's order. The frames are the same samples whatever the number of threads. A tile that
//!   fails or panics on any thread is the frame's error, never a crash.

// The spec's processes are written as the spec writes them, a loop over an index that reads
// and writes several tables at that index; kept so, to be read against the spec line by line.
#![allow(clippy::needless_range_loop)]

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

use crate::samples::Samples;
use decode::{FrameBuf, FrameDecoder, MiInfo, Out, PrevMv, Tile, STOPPED};
use header::{Header, LoopFilter, Persistent, RefInfo, Segmentation, KEY_FRAME, SWITCHABLE, TX_MODE_SELECT};
use probs::{Counts, FrameContext};
use std::sync::atomic::{AtomicBool, Ordering};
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
    pub planes: [Samples; 3],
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
    /// The most threads a frame's tile columns are decoded on (0: as many as the machine has).
    threads: usize,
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
            threads: 0,
        }
    }

    /// At most `n` threads for a frame's tile columns and its loop filter (0: as many as the
    /// machine has, up to 12; 1: all on the caller's thread). The frames are the same either way.
    pub fn set_threads(&mut self, n: usize) {
        self.threads = n;
    }

    fn thread_count(&self) -> usize {
        if self.threads == 0 {
            machine_threads()
        } else {
            self.threads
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
        let mut t = std::time::Instant::now();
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
            return make_frame(&slot, self.meta[h.frame_to_show & 7], self.thread_count()).map(Some);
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
        timing::lap(0, &mut t);
        let threads = self.thread_count();
        let shared = Shared { h: &h, fc: &fc, seg: &seg, lf: &lf, prev_mvs: if use_prev { Some(&self.prev_mvs) } else { None }, prev_seg: &self.prev_seg, refs: [refs[0].as_deref(), refs[1].as_deref(), refs[2].as_deref()] };
        let Decoded { mut frame, mi, cur_seg, counts } = decode_tiles(&shared, data, comp_end, threads, &mut t)?;
        if lf.level != 0 {
            let mi_cols = h.mi_cols();
            let (ssx, ssy) = (h.ss_x, h.ss_y);
            let [p0, p1, p2] = &mut frame.planes;
            let mut planes = [
                loopfilter::PlaneMut { data: &mut p0.data, stride: p0.stride, ss_x: 0, ss_y: 0 },
                loopfilter::PlaneMut { data: &mut p1.data, stride: p1.stride, ss_x: ssx as u32, ss_y: ssy as u32 },
                loopfilter::PlaneMut { data: &mut p2.data, stride: p2.stride, ss_x: ssx as u32, ss_y: ssy as u32 },
            ];
            let done = loopfilter::filter_frame(&mut planes, h.mi_rows(), mi_cols, lf.sharpness, h.bit_depth, threads, |r, c| {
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
            if !done {
                return Err(Error::Bad("the loop filter failed (the decoder's fault)"));
            }
        }
        timing::lap(3, &mut t);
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
        let out = if show { Some(make_frame(&buf, meta, threads)?) } else { None };
        timing::lap(4, &mut t);
        Ok(out)
    }
}

/// The most threads used when none are set: a thread costs about 90 microseconds to start on
/// Windows (measured, 2026-12-12), started afresh for each frame, and on this machine's 22
/// (16 cores of three speeds) 1080p went fastest at 8-12 threads and 4K at 12-16.
const DEFAULT_MAX_THREADS: usize = 12;

/// The threads this machine runs at once (asked once), no more than DEFAULT_MAX_THREADS.
fn machine_threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()).min(DEFAULT_MAX_THREADS))
}

/// What every tile of a frame reads and nobody writes.
struct Shared<'a> {
    h: &'a Header,
    fc: &'a FrameContext,
    seg: &'a Segmentation,
    lf: &'a LoopFilter,
    prev_mvs: Option<&'a [PrevMv]>,
    prev_seg: &'a [u8],
    refs: [Option<&'a FrameBuf>; 3],
}

impl<'a> Shared<'a> {
    fn decoder(&self, cols: std::ops::Range<usize>, out: Out<'a>) -> FrameDecoder<'a> {
        FrameDecoder::new(self.h, self.fc, self.seg, self.lf, self.prev_mvs, self.prev_seg, self.refs, cols, out)
    }
}

/// A frame's tiles decoded: its samples (before the loop filter), mode info, segment map and
/// counts.
struct Decoded {
    frame: FrameBuf,
    mi: Vec<MiInfo>,
    cur_seg: Vec<u8>,
    counts: Counts,
}

/// One tile: which tile column, where it is, its bytes.
struct TileBytes<'d> {
    col: usize,
    tile: Tile,
    data: &'d [u8],
}

/// The tiles of a frame, each with its 4-byte size but the last (spec 6.4), in the stream's
/// order (tile rows, then columns in each). Sizes that point past the data are refused here,
/// before any thread starts.
fn tile_list<'d>(h: &Header, data: &'d [u8], start: usize) -> Result<Vec<TileBytes<'d>>, Error> {
    let tile_cols = 1usize << h.tile_cols_log2;
    let tile_rows = 1usize << h.tile_rows_log2;
    let (mi_rows, mi_cols) = (h.mi_rows(), h.mi_cols());
    let mut out = Vec::with_capacity(tile_cols * tile_rows);
    let mut pos = start.min(data.len());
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
            let tile = Tile { row_start: tile_offset(tr, mi_rows, h.tile_rows_log2), row_end: tile_offset(tr + 1, mi_rows, h.tile_rows_log2), col_start: tile_offset(tc, mi_cols, h.tile_cols_log2), col_end: tile_offset(tc + 1, mi_cols, h.tile_cols_log2) };
            out.push(TileBytes { col: tc, tile, data: &data[pos..pos + size] });
            pos += size;
        }
    }
    Ok(out)
}

/// get_tile_offset (spec 6.4): where tile `i` of 2^log2 starts, in mi units (whole superblocks).
fn tile_offset(i: usize, mis: usize, log2: u32) -> usize {
    let sbs = mis.div_ceil(8);
    (((i * sbs) >> log2) << 3).min(mis)
}

/// A tile column's thread that panicked (a fault of this decoder, met on that stream): the
/// frame is an error, the program goes on.
const PANICKED: Error = Error::Bad("a tile column's decoding failed (a fault in the decoder)");

/// Sets the flag when its thread panics, so the other threads stop early.
struct StopOnPanic<'s>(&'s AtomicBool);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

/// Splits each of `rows` (a plane, or the mode info, row after row, `stride` apart) at the
/// groups' column bounds `cuts` (in its own units; the last group takes the rest of the row),
/// and gives each group its pieces.
fn split_rows<'f, T>(data: &'f mut [T], stride: usize, cuts: &[usize], out: &mut [Vec<&'f mut [T]>]) {
    if stride == 0 {
        return;
    }
    let groups = out.len();
    for row in data.chunks_exact_mut(stride) {
        let mut rest = row;
        for (g, o) in out.iter_mut().enumerate() {
            let w = if g + 1 < groups { cuts[g + 1].saturating_sub(cuts[g]).min(rest.len()) } else { rest.len() };
            let (piece, tail) = rest.split_at_mut(w);
            o.push(piece);
            rest = tail;
        }
    }
}

/// Decodes a frame's tiles into the frame's buffers. With more than one tile column and thread,
/// the tile columns go in `threads` groups of neighbours, each group on its own thread writing
/// its own columns of every row (the rows split between them, so nothing is copied after);
/// each group decodes its tiles in the stream's order (a column's tile rows top to bottom, as
/// its above context needs). The counts of the groups are summed (spec 8.4.2 counts the
/// frame's symbols; a sum is the same in any order).
fn decode_tiles(sh: &Shared, data: &[u8], start: usize, threads: usize, t: &mut std::time::Instant) -> Result<Decoded, Error> {
    let h = sh.h;
    let tiles = tile_list(h, data, start)?;
    let tile_cols = 1usize << h.tile_cols_log2;
    timing::cols(tile_cols);
    let groups = threads.clamp(1, tile_cols);
    let (mi_rows, mi_cols) = (h.mi_rows(), h.mi_cols());
    let mut frame = FrameBuf::new(h.width, h.height, h.bit_depth, h.ss_x, h.ss_y);
    let mut mi = vec![MiInfo::default(); mi_rows * mi_cols];
    let mut cur_seg = if sh.seg.enabled && sh.seg.update_map { vec![0u8; mi_rows * mi_cols] } else { Vec::new() };
    // each group's first mi column
    let bounds: Vec<usize> = (0..=groups).map(|g| tile_offset(g * tile_cols / groups, mi_cols, h.tile_cols_log2)).collect();
    let mut outs: Vec<Out> = (0..groups).map(|_| Out { mi: Vec::with_capacity(mi_rows), cur_seg: Vec::new(), planes: Default::default() }).collect();
    {
        let mut mis: Vec<Vec<&mut [MiInfo]>> = (0..groups).map(|_| Vec::with_capacity(mi_rows)).collect();
        split_rows(&mut mi, mi_cols, &bounds, &mut mis);
        let mut segs: Vec<Vec<&mut [u8]>> = (0..groups).map(|_| Vec::new()).collect();
        split_rows(&mut cur_seg, mi_cols, &bounds, &mut segs);
        let mut planes: [Vec<Vec<&mut [u16]>>; 3] = std::array::from_fn(|_| (0..groups).map(|_| Vec::new()).collect());
        for (i, (plane, rows)) in frame.planes.iter_mut().zip(planes.iter_mut()).enumerate() {
            let ss_x = if i == 0 { 0 } else { h.ss_x as usize };
            let cuts: Vec<usize> = bounds.iter().map(|&b| (b * 8) >> ss_x).collect();
            split_rows(&mut plane.data, plane.stride, &cuts, rows);
        }
        let [p0, p1, p2] = planes;
        for (((o, m), s), ((a, b), c)) in outs.iter_mut().zip(mis).zip(segs).zip(p0.into_iter().zip(p1).zip(p2)) {
            o.mi = m;
            o.cur_seg = s;
            o.planes = [a, b, c];
        }
    }
    timing::lap(2, t);
    let mut counts = Counts::default();
    if groups == 1 {
        let Some(out) = outs.pop() else { return Err(Error::Bad("no columns to decode")) };
        let mut fd = sh.decoder(0..mi_cols, out);
        for t in &tiles {
            fd.decode_tile(t.data, t.tile, None)?;
        }
        counts = fd.counts;
    } else {
        let stop = AtomicBool::new(false);
        // an error comes with its tile's place in the stream (usize::MAX: stopped, or a panic)
        let results: Vec<Result<Counts, (usize, Error)>> = std::thread::scope(|s| {
            let tiles = &tiles;
            let stop = &stop;
            let bounds = &bounds;
            let work = move |g: usize, out: Out| -> Result<Counts, (usize, Error)> {
                let _guard = StopOnPanic(stop);
                let (c0, c1) = (g * tile_cols / groups, (g + 1) * tile_cols / groups);
                let mut fd = sh.decoder(bounds[g]..bounds[g + 1], out);
                for (i, t) in tiles.iter().enumerate().filter(|(_, t)| (c0..c1).contains(&t.col)) {
                    if let Err(e) = fd.decode_tile(t.data, t.tile, Some(stop)) {
                        stop.store(true, Ordering::Relaxed);
                        return Err((if e == STOPPED { usize::MAX } else { i }, e));
                    }
                }
                Ok(fd.counts)
            };
            let mut outs = outs.into_iter().enumerate();
            let first = outs.next();
            let handles: Vec<_> = outs.map(|(g, out)| s.spawn(move || work(g, out))).collect();
            // the first group on this thread; a panic there is caught as one on the others is
            let first = first.map(|(g, out)| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(g, out))));
            first.into_iter().chain(handles.into_iter().map(|j| j.join())).map(|r| r.unwrap_or(Err((usize::MAX - 1, PANICKED)))).collect()
        });
        // the error of the tile first in the stream, as one thread would have met it (when one
        // tile fails; with more, a stopped column may not reach its own), else a panic's, else
        // "stopped"
        let mut first_err: Option<(usize, Error)> = None;
        for r in results {
            match r {
                Ok(c) => counts.add(&c),
                Err(e) => {
                    if first_err.as_ref().is_none_or(|f| e.0 < f.0) {
                        first_err = Some(e);
                    }
                }
            }
        }
        if let Some((_, e)) = first_err {
            return Err(e);
        }
    }
    timing::lap(1, t);
    Ok(Decoded { frame, mi, cur_seg, counts })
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

/// The frame shown, its planes' visible samples copied out: in bands of rows on up to eight
/// threads when it is large (a 4K frame is 12 million samples).
fn make_frame(b: &FrameBuf, m: SlotMeta, threads: usize) -> Result<Frame, Error> {
    let total: usize = b.planes.iter().map(|p| p.width * p.height).sum();
    let tasks = if total < 1 << 20 { 1 } else { threads.clamp(1, 8) };
    let planes = if tasks == 1 {
        std::array::from_fn(|i| {
            let p = &b.planes[i];
            let mut v = Vec::with_capacity(p.width * p.height);
            for y in 0..p.height {
                v.extend_from_slice(&p.data[y * p.stride..y * p.stride + p.width]);
            }
            v
        })
    } else {
        let mut planes: [Vec<u16>; 3] = std::array::from_fn(|i| vec![0u16; b.planes[i].width * b.planes[i].height]);
        let ok = std::thread::scope(|s| {
            let mut inline = None;
            let mut handles = Vec::new();
            for (i, out) in planes.iter_mut().enumerate() {
                let p = &b.planes[i];
                if p.width == 0 || p.height == 0 {
                    continue;
                }
                let share = (tasks * p.width * p.height).div_ceil(total.max(1)).max(1);
                let band = p.height.div_ceil(share);
                for (k, chunk) in out.chunks_mut(band * p.width).enumerate() {
                    let copy = move || {
                        for (j, row) in chunk.chunks_exact_mut(p.width).enumerate() {
                            let y = k * band + j;
                            row.copy_from_slice(&p.data[y * p.stride..y * p.stride + p.width]);
                        }
                    };
                    if inline.is_none() {
                        inline = Some(copy);
                    } else {
                        handles.push(s.spawn(copy));
                    }
                }
            }
            let mine = inline.is_none_or(|copy| std::panic::catch_unwind(std::panic::AssertUnwindSafe(copy)).is_ok());
            handles.into_iter().fold(mine, |ok, h| h.join().is_ok() && ok)
        });
        if !ok {
            return Err(Error::Bad("copying the frame out failed (a fault in the decoder)"));
        }
        planes
    };
    Ok(Frame {
        width: b.width,
        height: b.height,
        display_width: m.display_width,
        display_height: m.display_height,
        bit_depth: b.bit_depth,
        subsampling_x: b.ss_x,
        subsampling_y: b.ss_y,
        color_space: m.color_space,
        full_range: m.full_range,
        planes: planes.map(Samples::from),
    })
}

/// How long each stage of decoding took, summed over every frame (for the speed tests only):
/// 0 headers, 1 tiles, 2 the frame's buffers made and shared out, 3 loop filter, 4 the rest.
#[cfg(test)]
pub(crate) mod timing {
    use std::sync::atomic::{AtomicU64, Ordering};
    pub static NS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
    /// The most tile columns a frame had.
    pub static COLS: AtomicU64 = AtomicU64::new(0);
    pub fn cols(n: usize) {
        COLS.fetch_max(n as u64, Ordering::Relaxed);
    }
    pub fn lap(stage: usize, t: &mut std::time::Instant) {
        let now = std::time::Instant::now();
        NS[stage].fetch_add((now - *t).as_nanos() as u64, Ordering::Relaxed);
        *t = now;
    }
    pub fn take() -> [f64; 5] {
        std::array::from_fn(|i| NS[i].swap(0, Ordering::Relaxed) as f64 / 1e9)
    }
}
#[cfg(not(test))]
mod timing {
    #[inline(always)]
    pub fn lap(_stage: usize, _t: &mut std::time::Instant) {}
    #[inline(always)]
    pub fn cols(_n: usize) {}
}
