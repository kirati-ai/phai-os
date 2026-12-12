//! A frame's decoding (7.1-7.4): the CDFs it starts from, its tiles (on threads), the
//! frame's samples gathered from them, then decode_frame_wrapup: the loop filter (7.14), CDEF
//! (7.15), superres (7.16), loop restoration (7.17), the motion field kept (7.19) and the
//! segment map.

use super::cdf::Cdfs;
use super::consts::*;
use super::header::{FrameHeader, RefInfo};
use super::obu::SequenceHeader;
use super::tile::{LrUnit, Mi, TileDecoder, TileMi};
use super::{Error, Plane, RefData};
use std::sync::Arc;

/// What every tile of a frame reads and none writes.
pub struct FrameCtx<'a> {
    pub seq: &'a SequenceHeader,
    pub hdr: &'a FrameHeader,
    pub refs: &'a [RefInfo; 8],
    pub data: &'a [Option<Arc<RefData>>; 8],
    pub cdfs: Cdfs,
    pub prev_segment_ids: Option<&'a [u8]>,
    pub mi_rows: usize,
    pub mi_cols: usize,
    pub sb_size: usize,
    pub sb_size4: usize,
    pub num_planes: usize,
    pub ssx: bool,
    pub ssy: bool,
    pub bit_depth: u32,
    /// MotionFieldMvs (7.9) for each reference frame, at 8x8, (mi_rows/2) x (mi_cols/2).
    pub motion_field: Vec<Vec<[i32; 2]>>,
    /// A motion field entry that is not valid.
    pub mf_invalid: [i32; 2],
    /// xScale and yScale (7.11.3.3) of each reference slot, None when its size is one the
    /// frame cannot be predicted from (2 * FrameWidth >= RefUpscaledWidth and the rest).
    pub ref_scale: [Option<(i64, i64)>; 8],
}

/// xScale and yScale (7.11.3.3) for a reference of ref_up_w x ref_h, or None when its size
/// breaks the conformance requirements of 7.11.3.3.
fn ref_scale(h: &FrameHeader, ref_up_w: i64, ref_h: i64) -> Option<(i64, i64)> {
    let fw = h.frame_width as i64;
    let fh = h.frame_height as i64;
    if fw == 0 || fh == 0 || ref_up_w == 0 || ref_h == 0 || 2 * fw < ref_up_w || 2 * fh < ref_h || fw > 16 * ref_up_w || fh > 16 * ref_h {
        return None;
    }
    Some((((ref_up_w << REF_SCALE_SHIFT) + fw / 2) / fw, ((ref_h << REF_SCALE_SHIFT) + fh / 2) / fh))
}

impl FrameCtx<'_> {
    /// The subsampling of plane p.
    #[inline]
    pub fn ss(&self, p: usize) -> (usize, usize) {
        if p == 0 {
            (0, 0)
        } else {
            (self.ssx as usize, self.ssy as usize)
        }
    }

    /// is_scaled (5.11.27).
    pub fn is_scaled(&self, ref_frame: i8) -> bool {
        let h = self.hdr;
        let idx = h.ref_frame_idx[((ref_frame - LAST_FRAME) as usize).min(6)];
        let r = &self.refs[idx];
        let fw = h.frame_width.max(1);
        let fh = h.frame_height.max(1);
        let x_scale = ((r.upscaled_width << REF_SCALE_SHIFT) + fw / 2) / fw;
        let y_scale = ((r.frame_height << REF_SCALE_SHIFT) + fh / 2) / fh;
        let no = 1 << REF_SCALE_SHIFT;
        x_scale != no || y_scale != no
    }

    /// The loop restoration units of plane p: (rows, columns) (count_units_in_frame, 5.11.57).
    pub fn lr_units(&self, plane: usize) -> (usize, usize) {
        let h = self.hdr;
        let (sx, sy) = self.ss(plane);
        let unit = h.loop_restoration_size[plane].max(1);
        let count = |size: usize| ((size + (unit >> 1)) / unit).max(1);
        let fh = (h.frame_height as usize + ((1 << sy) >> 1)) >> sy;
        let fw = (h.upscaled_width as usize + ((1 << sx) >> 1)) >> sx;
        (count(fh), count(fw))
    }
}

/// The frame's mi arrays: its tiles', found by row and column.
pub struct FrameMi {
    pub tiles: Vec<TileMi>,
    tile_cols: usize,
    col_tile: Vec<u16>,
    row_tile: Vec<u16>,
}

impl FrameMi {
    #[inline]
    pub fn at(&self, r: usize, c: usize) -> &Mi {
        let t = self.row_tile[r] as usize * self.tile_cols + self.col_tile[c] as usize;
        self.tiles[t].at(r, c)
    }
    #[inline]
    pub fn cdef_idx(&self, r: usize, c: usize) -> i8 {
        let t = self.row_tile[r] as usize * self.tile_cols + self.col_tile[c] as usize;
        self.tiles[t].cdef_at(r, c)
    }
}

/// decode_frame: the tiles, then decode_frame_wrapup. Gives what the reference slots keep.
pub fn decode_frame(seq: &SequenceHeader, hdr: &FrameHeader, refs: &[RefInfo; 8], data: &[Option<Arc<RefData>>; 8], tiles: &[&[u8]], threads: usize) -> Result<RefData, Error> {
    let _frame = super::prof::time(super::prof::Stage::Frame);
    let num_planes = seq.num_planes;
    // the CDFs the frame starts from: the defaults, or a reference's with their counts cleared
    let copies = super::prof::time(super::prof::Stage::Copies);
    let cdfs = if hdr.primary_ref_frame == PRIMARY_REF_NONE {
        Cdfs::new(hdr.base_q_idx)
    } else {
        let slot = hdr.ref_frame_idx[hdr.primary_ref_frame];
        let d = data[slot].as_ref().ok_or(Error::Bad("the AV1 primary reference frame is missing"))?;
        let mut c = (*d.cdfs).clone();
        c.clear_counts();
        c
    };
    // load_previous_segment_ids
    let prev_segment_ids = if hdr.primary_ref_frame != PRIMARY_REF_NONE && hdr.segmentation_enabled {
        let slot = hdr.ref_frame_idx[hdr.primary_ref_frame];
        let r = &refs[slot];
        match &data[slot] {
            Some(d) if r.mi_rows == hdr.mi_rows && r.mi_cols == hdr.mi_cols && d.segment_ids.len() == hdr.mi_rows * hdr.mi_cols => Some(&d.segment_ids[..]),
            _ => None,
        }
    } else {
        None
    };
    drop(copies);
    #[cfg(test)]
    super::prof::tool(format!(
        "{}-bit {}, tiles {}x{}, sb {}, lf {}, cdef {}, lr {}, superres {}, grain {}, {}",
        seq.bit_depth,
        if hdr.frame_is_intra { "intra" } else { "inter" },
        hdr.tile_cols,
        hdr.tile_rows,
        if seq.use_128x128_superblock { 128 } else { 64 },
        (hdr.loop_filter_level[0] | hdr.loop_filter_level[1]) != 0,
        hdr.cdef_bits > 0 || hdr.cdef_y_pri_strength.iter().chain(&hdr.cdef_y_sec_strength).any(|&v| v != 0),
        hdr.uses_lr,
        hdr.use_superres,
        hdr.film_grain.apply_grain,
        if hdr.reference_select { "compound" } else { "single" }
    ));
    let sb_size = if seq.use_128x128_superblock { BLOCK_128X128 } else { BLOCK_64X64 };
    let mut f = FrameCtx {
        seq,
        hdr,
        refs,
        data,
        cdfs,
        prev_segment_ids,
        mi_rows: hdr.mi_rows,
        mi_cols: hdr.mi_cols,
        sb_size,
        sb_size4: if seq.use_128x128_superblock { 32 } else { 16 },
        num_planes,
        ssx: seq.subsampling_x,
        ssy: seq.subsampling_y,
        bit_depth: seq.bit_depth,
        motion_field: Vec::new(),
        mf_invalid: [-(1 << 15), -(1 << 15)],
        ref_scale: std::array::from_fn(|i| ref_scale(hdr, refs[i].upscaled_width as i64, refs[i].frame_height as i64)),
    };
    // the motion field estimation (7.9), when the frame uses its references' motion vectors
    if hdr.use_ref_frame_mvs && !hdr.frame_is_intra {
        let _t = super::prof::time(super::prof::Stage::MotionField);
        f.motion_field = super::mvpred::motion_field_estimation(&f, threads);
    }
    let f = f;
    let num_tiles = hdr.tile_cols * hdr.tile_rows;
    if tiles.len() != num_tiles {
        return Err(Error::Bad("an AV1 frame without all its tiles"));
    }
    // the tiles, on threads when there are several
    let run = |t: usize| -> Result<TileOut, Error> {
        let _t = super::prof::time(super::prof::Stage::Tiles);
        let mut td = TileDecoder::new(&f, t, tiles[t]);
        td.decode()?;
        if !td.trailing_bits_ok() {
            return Err(Error::Bad("an AV1 tile does not end where its data does"));
        }
        let saved = (t == hdr.context_update_tile_id && !hdr.disable_frame_end_update_cdf).then(|| td.cdf.clone());
        Ok(TileOut { mi: td.mi, planes: td.planes, org: td.org, lr: td.lr_units, cdfs: saved })
    };
    let tile_wall = super::prof::time(super::prof::Stage::TileWall);
    let outs: Vec<Result<TileOut, Error>> = if threads <= 1 || num_tiles == 1 {
        (0..num_tiles).map(run).collect()
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut slots: Vec<Option<Result<TileOut, Error>>> = (0..num_tiles).map(|_| None).collect();
        let results: Vec<Vec<(usize, Result<TileOut, Error>)>> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads.min(num_tiles))
                .map(|_| {
                    s.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let t = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if t >= num_tiles {
                                break;
                            }
                            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(t))).unwrap_or(Err(Error::Bad("an AV1 tile failed")));
                            mine.push((t, r));
                        }
                        mine
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
        });
        for v in results {
            for (t, r) in v {
                slots[t] = Some(r);
            }
        }
        slots.into_iter().map(|s| s.unwrap_or(Err(Error::Bad("an AV1 tile was not decoded")))).collect()
    };
    drop(tile_wall);
    let mut tile_outs = Vec::with_capacity(num_tiles);
    for o in outs {
        tile_outs.push(o?);
    }
    // the frame's samples, MiCols*4 x MiRows*4 (to a whole 8x8)
    let copies = super::prof::time(super::prof::Stage::Copies);
    let mut planes: [Plane; 3] = Default::default();
    for (p, pl) in planes.iter_mut().enumerate().take(num_planes) {
        let (sx, sy) = f.ss(p);
        let w = (f.mi_cols * 4) >> sx;
        let h = (f.mi_rows * 4) >> sy;
        *pl = Plane::new(w, h, w, h, 0);
    }
    {
        // by bands of 64 rows of each plane, on threads
        let mut items: Vec<(usize, usize, &mut [u16])> = Vec::new();
        for (p, pl) in planes.iter_mut().enumerate().take(num_planes) {
            let w = pl.w;
            for (i, band) in pl.data.chunks_mut(64 * w.max(1)).enumerate() {
                items.push((p, i * 64, band));
            }
        }
        let gather = |(p, y0, band): (usize, usize, &mut [u16])| {
            let (sx, _) = f.ss(p);
            let w = (f.mi_cols * 4) >> sx;
            let y1 = y0 + band.len() / w.max(1);
            for t in &tile_outs {
                let (tx0, ty0) = t.org[p];
                let src = &t.planes[p];
                let cw = src.w.min(w.saturating_sub(tx0));
                for y in y0.max(ty0)..y1.min(ty0 + src.h) {
                    let d = (y - y0) * w + tx0;
                    let sr = (y - ty0) * src.stride;
                    band[d..d + cw].copy_from_slice(&src.data[sr..sr + cw]);
                }
            }
        };
        super::lf::for_each(items, threads, gather);
    }
    let mut saved_cdfs = None;
    let mut lr_units: Vec<LrUnit> = Vec::new();
    let mut tmis = Vec::with_capacity(num_tiles);
    for t in tile_outs {
        if t.cdfs.is_some() {
            saved_cdfs = t.cdfs;
        }
        lr_units.extend(t.lr);
        tmis.push(t.mi);
    }
    let mut col_tile = vec![0u16; f.mi_cols + 32];
    let mut row_tile = vec![0u16; f.mi_rows + 32];
    for tc in 0..hdr.tile_cols {
        for c in hdr.mi_col_starts[tc]..hdr.mi_col_starts[tc + 1] {
            col_tile[c] = tc as u16;
        }
    }
    for tr in 0..hdr.tile_rows {
        for r in hdr.mi_row_starts[tr]..hdr.mi_row_starts[tr + 1] {
            row_tile[r] = tr as u16;
        }
    }
    // past the frame's last mi (the filters read mi at row | 1 and col | 1), the last tile
    for c in hdr.mi_col_starts[hdr.tile_cols].min(col_tile.len())..col_tile.len() {
        col_tile[c] = (hdr.tile_cols - 1) as u16;
    }
    for r in hdr.mi_row_starts[hdr.tile_rows].min(row_tile.len())..row_tile.len() {
        row_tile[r] = (hdr.tile_rows - 1) as u16;
    }
    let fmi = FrameMi { tiles: tmis, tile_cols: hdr.tile_cols, col_tile, row_tile };
    drop(copies);
    // decode_frame_wrapup's filters (7.4): the loop filter, CDEF, superres, loop restoration
    if hdr.loop_filter_level[0] != 0 || hdr.loop_filter_level[1] != 0 {
        let _t = super::prof::time(super::prof::Stage::LoopFilter);
        super::lf::loop_filter(&f, &fmi, &mut planes, threads);
    }
    let t = super::prof::time(super::prof::Stage::Cdef);
    let cdef_planes = super::cdef::cdef(&f, &fmi, &planes, threads);
    drop(t);
    let t = super::prof::time(super::prof::Stage::Superres);
    let (cur, cdef_planes) = if hdr.use_superres && hdr.upscaled_width != hdr.frame_width {
        (super::lr::upscale(&f, &planes), super::lr::upscale(&f, &cdef_planes))
    } else {
        (planes, cdef_planes)
    };
    drop(t);
    let t = super::prof::time(super::prof::Stage::LoopRestoration);
    let planes = if hdr.uses_lr { super::lr::loop_restore(&f, &lr_units, &cur, cdef_planes, threads) } else { cdef_planes };
    drop(cur);
    drop(t);
    let _t = super::prof::time(super::prof::Stage::Copies);
    // the frame's CDFs after it (frame_end_update_cdf), kept with it (save_cdfs)
    let cdfs = match saved_cdfs {
        Some(c) => c,
        None => Box::new(f.cdfs.clone()),
    };
    // the segment map kept (SegmentIds; when segmentation is off or the map not updated, the
    // previous one carries on: 7.4)
    // (without segmentation every block's segment_id is 0: 5.11.8, 5.11.19)
    let mut segment_ids = vec![0u8; f.mi_rows * f.mi_cols];
    if hdr.segmentation_enabled {
        for r in 0..f.mi_rows {
            for c in 0..f.mi_cols {
                segment_ids[r * f.mi_cols + c] = fmi.at(r, c).segment_id;
            }
        }
    }
    if hdr.segmentation_enabled && !hdr.segmentation_update_map {
        if let Some(prev) = f.prev_segment_ids {
            segment_ids.copy_from_slice(prev);
        }
    }
    // the motion field kept (7.19)
    let (mf_ref_frames, mf_mvs) = motion_field_store(&f, &fmi, threads);
    Ok(RefData {
        planes,
        cdfs,
        mf_ref_frames,
        mf_mvs,
        segment_ids,
        saved_order_hints: hdr.order_hints,
        color_space: 0,
        full_range: false,
    })
}

struct TileOut {
    mi: TileMi,
    planes: [Plane; 3],
    org: [(usize, usize); 3],
    lr: Vec<LrUnit>,
    cdfs: Option<Box<Cdfs>>,
}

/// The motion field motion vector storage process (7.19), by bands of 16 mi rows on threads.
fn motion_field_store(f: &FrameCtx, fmi: &FrameMi, threads: usize) -> (Vec<i8>, Vec<[i16; 2]>) {
    let n = f.mi_rows * f.mi_cols;
    let mut refs = vec![NONE; n];
    let mut mvs = vec![[0i16; 2]; n];
    if n == 0 {
        return (refs, mvs);
    }
    // for each reference frame, whether it is behind this one (dist < 0)
    let behind: [bool; 8] = std::array::from_fn(|rf| {
        rf as i8 > INTRA_FRAME && {
            let ref_idx = f.hdr.ref_frame_idx[(rf - LAST_FRAME as usize).min(6)];
            super::header::FrameHeader::relative_dist(f.seq, f.refs[ref_idx].order_hint, f.hdr.order_hint) < 0
        }
    });
    let cols = f.mi_cols;
    let items: Vec<(usize, &mut [i8], &mut [[i16; 2]])> = refs.chunks_mut(16 * cols).zip(mvs.chunks_mut(16 * cols)).enumerate().map(|(i, (a, b))| (i * 16, a, b)).collect();
    let run = |(r0, rr, mm): (usize, &mut [i8], &mut [[i16; 2]])| {
        for (ri, (rrow, mrow)) in rr.chunks_mut(cols).zip(mm.chunks_mut(cols)).enumerate() {
            for (c, (rd, md)) in rrow.iter_mut().zip(mrow.iter_mut()).enumerate() {
                let m = fmi.at(r0 + ri, c);
                for list in 0..2 {
                    let rf = m.ref_frame[list];
                    if rf > INTRA_FRAME && behind[rf as usize & 7] {
                        let mv = m.mv[list];
                        if (mv[0] as i32).abs() <= REFMVS_LIMIT && (mv[1] as i32).abs() <= REFMVS_LIMIT {
                            *rd = rf;
                            *md = mv;
                        }
                    }
                }
            }
        }
    };
    super::lf::for_each(items, threads, run);
    (refs, mvs)
}
