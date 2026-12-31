//! Decoding a slice's macroblocks: the slice data (7.3.4), the macroblock layer (7.3.5) and the
//! reconstruction of each macroblock (8.3 intra, 8.4 inter, 8.5 transform), written into the
//! picture before deblocking.

use super::bits::BitReader;
use super::cabac::{Cabac, Levels};
use super::cavlc;
use super::dpb::RefPic;
use super::intra::{self, Edge, Line};
use super::mb::{self, MbInfo, MbType, BLK_RASTER};
use super::params::{Pps, SliceGroups, Sps};
use super::pic::{MbMotion, Picture};
use super::slice::{self, SliceHeader};
use super::tables::{CBP_400, CBP_420, FIELD4, FIELD8, QPC_TABLE, ZIGZAG4, ZIGZAG8};
use super::transform::{self, Scales};
use super::Error;

pub struct SliceInput<'a> {
    pub sps: &'a Sps,
    pub pps: &'a Pps,
    pub h: &'a SliceHeader,
    pub rbsp: &'a [u8],
    pub pic: &'a mut Picture,
    pub mbs: &'a mut [MbInfo],
    pub slice_num: u32,
    pub structure: u8,
    pub lists: &'a [Vec<RefPic>; 2],
    pub cur_poc: [i32; 2],
    pub store_id: u32,
    /// MbToSliceGroupMap when the picture has slice groups (8.2.2)
    pub groups: Option<&'a [u8]>,
    /// Told of every macroblock decoded (the rows done are deblocked and given to the others).
    pub done: Option<&'a mut dyn MbDone>,
}

/// What is told of each macroblock once it is decoded.
pub trait MbDone {
    fn mb_done(&mut self, pic: &mut Picture, mbs: &[MbInfo], addr: usize);
}

/// No macroblock (`Ctx::near`).
pub const NONE: usize = usize::MAX;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// QPc from qPI (Table 8-15).
pub fn qpc_of(qpi: i32) -> i32 {
    if qpi < 30 {
        qpi
    } else {
        QPC_TABLE[(qpi - 30).min(21) as usize] as i32
    }
}

/// The parsed macroblock, before reconstruction.
pub struct MbParse {
    pub ty: MbType,
    /// sub_mb_type of each 8x8 block (P_8x8, B_8x8).
    pub sub: [u8; 4],
    pub ref_idx: [[i8; 4]; 2],
    /// mvd by list and 4x4 block (raster) of each partition's first block.
    pub mvd: [[[i32; 2]; 16]; 2],
    pub rem: [i8; 16],
    pub t8x8: bool,
}

pub struct Ctx<'a, 'b> {
    pub sps: &'a Sps,
    pub pps: &'a Pps,
    pub h: &'a SliceHeader,
    pub pic: &'b mut Picture,
    pub mbs: &'b mut [MbInfo],
    pub lists: &'a [Vec<RefPic>; 2],
    pub cur_poc: [i32; 2],
    pub store_id: u32,
    pub slice_num: u32,
    pub structure: u8,
    pub r: BitReader<'a>,
    pub cabac: Option<Cabac>,
    pub mbaff: bool,
    pub field_pic: bool,
    pub wmbs: usize,
    pub hmbs: usize,
    pub cat: u32,
    pub cw: usize,
    pub chh: usize,
    pub depth_y: u32,
    pub depth_c: u32,
    pub off_y: i32,
    pub off_c: i32,
    pub scales: Box<Scales>,
    pub slice_type: u32,
    pub qp: i32,
    // the current macroblock
    pub addr: usize,
    pub mbx: usize,
    pub mby: usize,
    pub bottom: bool,
    /// Outside MBAFF: the macroblocks to the left, above, above to the right and above to the left (6.4.9), those of
    /// this slice already decoded, else `NONE`; and whether intra prediction may read them (8.3.1.2).
    pub near: [usize; 4],
    pub near_intra: [bool; 4],
    pub field: bool,
    pub x0: usize,
    pub y0: usize,
    pub step: usize,
    pub cx0: usize,
    pub cy0: usize,
    pub done4: u16,
    /// 4x4 blocks (raster) of the current macroblock whose motion is known (6.4.11.7)
    pub mvdone: u16,
    pub cur: MbInfo,
    pub last_dqp: bool,
    // residual levels in raster positions
    pub cl: [i32; 256],
    pub dcl: [i32; 16],
    pub cc: [[i32; 128]; 2],
    pub dcc: [[i32; 8]; 2],
    pub level_limit: i32,
    /// the levels of the block read last
    pub lv: Levels,
    /// how many of each 8x8 block's levels (with the 8x8 transform) are not 0
    n8: [u8; 4],
    /// the samples predicted from each list, by plane
    pub pred: Box<[[crate::simd::H264Pred; 3]; 2]>,
    pub groups: Option<&'a [u8]>,
    pub done: Option<&'a mut dyn MbDone>,
}

pub fn decode_slice(s: &mut SliceInput) -> Result<usize, Error> {
    let sps = s.sps;
    let pps = s.pps;
    let h = s.h;
    let mbaff = h.mbaff(sps);
    let field_pic = s.structure != 0;
    let wmbs = sps.width_mbs as usize;
    let hmbs = sps.frame_height_mbs() as usize / if field_pic { 2 } else { 1 };
    let cat = sps.chroma_array_type();
    let (cw, chh) = match cat {
        1 => (8, 8),
        2 => (8, 16),
        _ => (0, 0),
    };
    let mut r = BitReader::new(s.rbsp);
    r.skip(h.data_bit);
    let cabac = if pps.cabac {
        r.align();
        Some(Cabac::new(&mut r, h.slice_type, h.cabac_init_idc, h.slice_qp)?)
    } else {
        None
    };
    let depth_y = sps.bit_depth_luma;
    let depth_c = sps.bit_depth_chroma;
    let mut ctx = Ctx {
        sps,
        pps,
        h,
        pic: s.pic,
        mbs: s.mbs,
        lists: s.lists,
        cur_poc: s.cur_poc,
        store_id: s.store_id,
        slice_num: s.slice_num,
        structure: s.structure,
        r,
        cabac,
        mbaff,
        field_pic,
        wmbs,
        hmbs,
        cat,
        cw,
        chh,
        depth_y,
        depth_c,
        off_y: 6 * (depth_y as i32 - 8),
        off_c: 6 * (depth_c as i32 - 8),
        scales: Scales::new(&pps.scaling4, &pps.scaling8),
        slice_type: h.slice_type,
        qp: h.slice_qp,
        addr: 0,
        mbx: 0,
        mby: 0,
        bottom: false,
        near: [NONE; 4],
        near_intra: [false; 4],
        field: field_pic,
        x0: 0,
        y0: 0,
        step: 1,
        cx0: 0,
        cy0: 0,
        done4: 0,
        mvdone: 0,
        cur: MbInfo::default(),
        last_dqp: false,
        cl: [0; 256],
        dcl: [0; 16],
        cc: [[0; 128]; 2],
        dcc: [[0; 8]; 2],
        pred: Box::new([[[0; 256]; 3]; 2]),
        lv: Levels::default(),
        n8: [0; 4],
        level_limit: 1 << (8 + depth_y.max(depth_c)),
        groups: s.groups,
        done: s.done.take(),
    };
    ctx.run()
}

/// MbToSliceGroupMap (8.2.2): the slice group of each macroblock address of a picture with
/// slice groups. `structure` 0 for a frame; `mbaff` for an MBAFF frame.
pub fn slice_group_map(sps: &Sps, g: &SliceGroups, change_cycle: u32, structure: u8, mbaff: bool) -> Vec<u8> {
    let w = sps.width_mbs as usize;
    let hmu = sps.height_map_units as usize;
    let n = w * hmu;
    let ng = g.count.clamp(1, 8) as usize;
    let mut m = vec![0u8; n];
    // MapUnitsInSliceGroup0 (7-35) and sizeOfUpperLeftGroup (8-14)
    let units0 = ((change_cycle as u64) * (g.change_rate as u64)).min(n as u64) as usize;
    let dir = g.change_direction as usize;
    let upper_left = if dir == 1 { n - units0 } else { units0 };
    match g.map_type {
        0 => {
            // 8.2.2.1: interleaved
            let mut i = 0;
            while i < n {
                let mut ig = 0;
                while ig < ng && i < n {
                    let run = g.run_length.get(ig).copied().unwrap_or(1).max(1) as usize;
                    for j in 0..run.min(n - i) {
                        m[i + j] = ig as u8;
                    }
                    i += run;
                    ig += 1;
                }
            }
        }
        1 => {
            // 8.2.2.2: dispersed
            for (i, v) in m.iter_mut().enumerate() {
                *v = (((i % w) + (((i / w) * ng) / 2)) % ng) as u8;
            }
        }
        2 => {
            // 8.2.2.3: foreground rectangles with the rest left over
            m.fill((ng - 1) as u8);
            for ig in (0..ng - 1).rev() {
                let (Some(&tl), Some(&br)) = (g.top_left.get(ig), g.bottom_right.get(ig)) else { continue };
                let (y0, x0, y1, x1) = (tl as usize / w, tl as usize % w, br as usize / w, br as usize % w);
                for y in y0..=y1.min(hmu.saturating_sub(1)) {
                    for x in x0..=x1.min(w - 1) {
                        m[y * w + x] = ig as u8;
                    }
                }
            }
        }
        3 => {
            // 8.2.2.4: box-out, clockwise or counter-clockwise
            m.fill(1);
            let d = dir as i64;
            let (wi, hi) = (w as i64, hmu as i64);
            let mut x = (wi - d) / 2;
            let mut y = (hi - d) / 2;
            let (mut left, mut top, mut right, mut bottom) = (x, y, x, y);
            let (mut xd, mut yd) = (d - 1, d);
            let mut k = 0;
            // every step fills a vacant unit or turns; the bound keeps a lying header finite
            let mut steps = 0usize;
            while k < units0 && steps < 8 * n + 64 {
                steps += 1;
                let idx = (y * wi + x) as usize;
                let vacant = m[idx] == 1;
                if vacant {
                    m[idx] = 0;
                }
                if xd == -1 && x == left {
                    left = (left - 1).max(0);
                    x = left;
                    xd = 0;
                    yd = 2 * d - 1;
                } else if xd == 1 && x == right {
                    right = (right + 1).min(wi - 1);
                    x = right;
                    xd = 0;
                    yd = 1 - 2 * d;
                } else if yd == -1 && y == top {
                    top = (top - 1).max(0);
                    y = top;
                    xd = 1 - 2 * d;
                    yd = 0;
                } else if yd == 1 && y == bottom {
                    bottom = (bottom + 1).min(hi - 1);
                    y = bottom;
                    xd = 2 * d - 1;
                    yd = 0;
                } else {
                    x += xd;
                    y += yd;
                }
                k += vacant as usize;
            }
        }
        4 => {
            // 8.2.2.5: raster scan
            for (i, v) in m.iter_mut().enumerate() {
                *v = if i < upper_left { dir as u8 } else { 1 - dir as u8 };
            }
        }
        5 => {
            // 8.2.2.6: wipe
            let mut k = 0;
            for j in 0..w {
                for i in 0..hmu {
                    m[i * w + j] = if k < upper_left { dir as u8 } else { 1 - dir as u8 };
                    k += 1;
                }
            }
        }
        _ => {
            // 8.2.2.7: explicit
            for (i, v) in m.iter_mut().enumerate() {
                *v = g.ids.get(i).copied().unwrap_or(0).min(7) as u8;
            }
        }
    }
    // 8.2.2.8: map units to macroblocks
    if sps.frame_mbs_only || structure != 0 {
        m
    } else if mbaff {
        (0..2 * n).map(|i| m[i / 2]).collect()
    } else {
        (0..2 * n).map(|i| m[(i / (2 * w)) * w + i % w]).collect()
    }
}

/// Adds a 4x4 block's `n` coefficients that are not 0, transformed, to the samples at `d`, and clears them.
#[inline]
fn res4(d: &mut [u16], stride: usize, c: &mut [i32; 16], n: u8, max: u16) {
    if n == 0 {
        return;
    }
    if n == 1 && c[0] != 0 {
        transform::add_dc(d, stride, 4, c[0], max as i32);
        c[0] = 0;
        return;
    }
    crate::simd::h264_idct4_add(d, stride, c, max);
    *c = [0; 16];
}

impl<'a, 'b> Ctx<'a, 'b> {
    fn pic_mbs(&self) -> usize {
        self.wmbs * self.hmbs
    }

    /// NextMbAddress (8-16).
    fn next_mb(&self, n: usize) -> usize {
        match self.groups {
            None => n + 1,
            Some(m) => {
                let g = m.get(n);
                let mut i = n + 1;
                while i < m.len() && m.get(i) != g {
                    i += 1;
                }
                i
            }
        }
    }

    /// A macroblock already decoded in this picture comes again: a broken stream (its rows may be given already).
    fn fresh(&self, addr: usize) -> Result<(), Error> {
        match self.mbs.get(addr) {
            Some(m) if m.slice == 0 => Ok(()),
            _ => Err(bad("h264: a macroblock twice in a picture")),
        }
    }

    /// The slice data loop (7.3.4). Gives the number of macroblocks decoded.
    fn run(&mut self) -> Result<usize, Error> {
        let total = self.pic_mbs();
        let addr = self.h.first_mb as usize * (1 + self.mbaff as usize);
        if addr >= total {
            return Err(bad("h264: first_mb_in_slice beyond the picture"));
        }
        if self.cabac.is_some() {
            self.run_cabac(addr, total)
        } else {
            self.run_cavlc(addr, total)
        }
    }

    fn run_cavlc(&mut self, mut addr: usize, total: usize) -> Result<usize, Error> {
        let inter = self.slice_type != slice::I;
        let mut count = 0;
        let mut pair_field = self.field_pic;
        // the bottom macroblock's field flag, read early for a skipped top macroblock
        let mut flag_read = false;
        loop {
            let mut prev_skipped = false;
            if inter {
                let run = self.r.ue()? as usize;
                if run > total - addr {
                    return Err(bad("h264: mb_skip_run beyond the picture"));
                }
                prev_skipped = run > 0;
                for i in 0..run {
                    if self.mbaff && addr.is_multiple_of(2) {
                        // 7.4.4: a skipped top macroblock takes the bottom's flag when the bottom
                        // is coded (read next), else the neighbours'
                        if i + 1 == run && self.r.more_rbsp_data() {
                            pair_field = self.r.flag();
                            flag_read = true;
                        } else {
                            pair_field = self.infer_field(addr);
                        }
                    }
                    if addr >= total {
                        return Err(bad("h264: mb_skip_run beyond the picture"));
                    }
                    self.fresh(addr)?;
                    self.start_mb(addr, if self.mbaff { pair_field } else { self.field_pic });
                    self.skip_mb()?;
                    self.end_mb();
                    count += 1;
                    addr = self.next_mb(addr);
                }
                if run > 0 && !self.r.more_rbsp_data() {
                    break;
                }
            }
            if addr >= total {
                return Err(bad("h264: macroblocks beyond the picture"));
            }
            self.fresh(addr)?;
            if self.mbaff {
                if addr.is_multiple_of(2) {
                    pair_field = self.r.flag();
                } else if prev_skipped && !flag_read {
                    pair_field = self.r.flag();
                }
                flag_read = false;
            }
            self.start_mb(addr, if self.mbaff { pair_field } else { self.field_pic });
            self.macroblock()?;
            self.end_mb();
            count += 1;
            addr = self.next_mb(addr);
            if self.r.overrun() {
                return Err(bad("h264: slice data cut short"));
            }
            if !self.r.more_rbsp_data() {
                break;
            }
            if addr >= total {
                return Err(bad("h264: macroblocks beyond the picture"));
            }
        }
        Ok(count)
    }

    fn run_cabac(&mut self, mut addr: usize, total: usize) -> Result<usize, Error> {
        let inter = self.slice_type != slice::I;
        let mut count = 0;
        let mut pair_field = self.field_pic;
        let mut prev_skipped = false;
        // the bottom macroblock's skip flag, read early for a skipped top macroblock
        let mut bottom_skip: Option<bool> = None;
        loop {
            if addr >= total {
                return Err(bad("h264: macroblocks beyond the picture"));
            }
            self.fresh(addr)?;
            if self.mbaff && addr.is_multiple_of(2) {
                // until it is decoded, the pair's flag is inferred for the contexts (7.3.4)
                pair_field = self.infer_field(addr);
                bottom_skip = None;
            }
            let field = if self.mbaff { pair_field } else { self.field_pic };
            let mut skip = false;
            if inter {
                self.start_mb(addr, field);
                skip = match bottom_skip.take() {
                    Some(v) if addr % 2 == 1 => v,
                    _ => self.cabac_skip_flag()?,
                };
                if skip && self.mbaff && addr.is_multiple_of(2) {
                    // the bottom's skip flag, and its field flag if it is coded, come first
                    self.start_mb(addr + 1, field);
                    let bs = self.cabac_skip_flag()?;
                    bottom_skip = Some(bs);
                    if !bs {
                        pair_field = self.cabac_field_flag()?;
                    }
                }
            }
            if skip {
                if self.mbaff {
                    self.start_mb(addr, pair_field);
                }
                self.skip_mb()?;
                self.end_mb();
            } else {
                if self.mbaff && (addr.is_multiple_of(2) || !prev_skipped)
                    && addr.is_multiple_of(2) {
                        self.start_mb(addr, pair_field);
                        pair_field = self.cabac_field_flag()?;
                    }
                if self.mbaff || !inter {
                    self.start_mb(addr, if self.mbaff { pair_field } else { self.field_pic });
                }
                self.macroblock()?;
                self.end_mb();
            }
            count += 1;
            prev_skipped = skip;
            let more = if self.mbaff && addr.is_multiple_of(2) { true } else { !self.cabac_end_of_slice()? };
            addr = self.next_mb(addr);
            if !more {
                break;
            }
        }
        Ok(count)
    }

}

/// The 4x4 block (raster) of the first block of each sub-macroblock partition, by the
/// sub-macroblock's shape (width, height) and partition index: (raster offset within the 8x8,
/// width and height in 4x4 blocks).
pub fn sub_part_blocks(w: u8, h: u8, i: usize) -> (usize, usize, usize) {
    match (w, h) {
        (8, 8) => (0, 2, 2),
        (8, 4) => (i * 4, 2, 1),
        (4, 8) => (i, 1, 2),
        _ => ([0, 1, 4, 5][i & 3], 1, 1),
    }
}

/// The raster index of the first 4x4 block of each 8x8 block.
pub const B8_RASTER: [usize; 4] = [0, 2, 8, 10];

/// A macroblock partition: (first 4x4 block in raster order, width, height in 4x4 blocks).
pub fn mb_part(part: u8, i: usize) -> (usize, usize, usize) {
    match part {
        mb::P16X16 => (0, 4, 4),
        mb::P16X8 => (i * 8, 4, 2),
        mb::P8X16 => (i * 2, 2, 4),
        _ => (B8_RASTER[i & 3], 2, 2),
    }
}

impl<'a, 'b> Ctx<'a, 'b> {
    /// 7.4.4: the field flag of a pair whose flag is not present: the left pair's, else the
    /// one above's, else frame.
    pub fn infer_field(&self, addr: usize) -> bool {
        let pair = addr / 2;
        let px = pair % self.wmbs;
        if px > 0 {
            let a = 2 * (pair - 1);
            if self.mbs[a].slice == self.slice_num {
                return self.mbs[a].field;
            }
        }
        if pair >= self.wmbs {
            let b = 2 * (pair - self.wmbs);
            if self.mbs[b].slice == self.slice_num {
                return self.mbs[b].field;
            }
        }
        false
    }

    /// Sets the current macroblock and where its samples are (6.4.1).
    pub fn start_mb(&mut self, addr: usize, field: bool) {
        self.addr = addr;
        if self.mbaff {
            let pair = addr / 2;
            self.mbx = pair % self.wmbs;
            self.mby = pair / self.wmbs;
            self.bottom = addr % 2 == 1;
            self.field = field;
            let b = self.bottom as usize;
            self.x0 = self.mbx * 16;
            self.cx0 = self.mbx * self.cw;
            if field {
                self.y0 = self.mby * 32 + b;
                self.cy0 = self.mby * 2 * self.chh + b;
                self.step = 2;
            } else {
                self.y0 = self.mby * 32 + b * 16;
                self.cy0 = self.mby * 2 * self.chh + b * self.chh;
                self.step = 1;
            }
        } else {
            self.mbx = addr % self.wmbs;
            self.mby = addr / self.wmbs;
            self.bottom = false;
            self.field = self.field_pic;
            self.x0 = self.mbx * 16;
            self.cx0 = self.mbx * self.cw;
            if self.field_pic {
                let par = (self.structure == 2) as usize;
                self.y0 = self.mby * 32 + par;
                self.cy0 = self.mby * 2 * self.chh + par;
                self.step = 2;
            } else {
                self.y0 = self.mby * 16;
                self.cy0 = self.mby * self.chh;
                self.step = 1;
            }
            let (w, left, up) = (self.wmbs, self.mbx > 0, self.mby > 0);
            let there = [(left, 1), (up, w), (up && self.mbx + 1 < w, w - 1), (up && left, w + 1)];
            self.near = there.map(|(there, back)| if there && self.mbs[addr - back].slice == self.slice_num { addr - back } else { NONE });
        }
        self.done4 = 0;
        self.mvdone = 0;
        self.cur = MbInfo { slice: self.slice_num, field: self.field, qp: self.qp as i8, ..MbInfo::default() };
    }

    /// Keeps the macroblock for its neighbours and for deblocking.
    pub fn end_mb(&mut self) {
        let mut m = 0u16;
        for k in 0..16 {
            if self.cur.nz[k] != 0 {
                m |= 1 << k;
            }
        }
        if self.cur.t8x8 {
            for b in B8_RASTER {
                let four = (1u16 << b) | (1 << (b + 1)) | (1 << (b + 4)) | (1 << (b + 5));
                if m & four != 0 {
                    m |= four;
                }
            }
        }
        self.cur.nzmask = m;
        self.cur.qp = self.qp as i8;
        self.mbs[self.addr] = self.cur;
        if let Some(d) = self.done.as_deref_mut() {
            d.mb_done(self.pic, self.mbs, self.addr);
        }
    }

    /// Whether macroblock `a` (not the current one) is available (6.4.8 / 6.4.10).
    #[inline]
    pub fn avail(&self, a: usize) -> bool {
        a < self.addr && self.mbs[a].slice == self.slice_num
    }

    /// The information of macroblock `a`, the current one included.
    #[inline]
    pub fn info(&self, a: usize) -> &MbInfo {
        if a == self.addr {
            &self.cur
        } else {
            &self.mbs[a]
        }
    }

    /// 6.4.12: the macroblock holding the location (xn, yn), relative to the current
    /// macroblock's upper-left sample, in a plane of macroblocks mw x mh, and the location inside
    /// it. In MBAFF frames the location is found where it lies in the frame (Table 6-4 is that
    /// geometry): a field macroblock's rows are every other row of its pair, and above it is the
    /// row of the same parity.
    pub fn locate(&self, xn: i32, yn: i32, mw: i32, mh: i32) -> Option<(usize, i32, i32)> {
        if xn >= 0 && xn < mw && yn >= 0 && yn < mh {
            return Some((self.addr, xn, yn));
        }
        if yn >= mh {
            return None;
        }
        let w = self.wmbs as i32;
        if !self.mbaff {
            let (k, xw, yw) = match (xn < 0, yn < 0) {
                (true, false) => (0, xn + mw, yn),
                (true, true) => (3, xn + mw, yn + mh),
                (false, true) if xn < mw => (1, xn, yn + mh),
                (false, true) => (2, xn - mw, yn + mh),
                // to the right: not decoded yet
                _ => return None,
            };
            let a = self.near[k];
            return (a != NONE).then_some((a, xw, yw));
        }
        let x = self.mbx as i32 * mw + xn;
        let b = self.bottom as i32;
        let y = self.mby as i32 * 2 * mh + if self.field { b + 2 * yn } else { b * mh + yn };
        if x < 0 || y < 0 || x >= w * mw {
            return None;
        }
        let pair = (y / (2 * mh) * w + x / mw) as usize;
        let yy = y % (2 * mh);
        let pf = if pair == self.addr / 2 {
            self.field
        } else {
            if !self.avail(2 * pair) {
                return None;
            }
            self.mbs[2 * pair].field
        };
        let (a, yw) = if pf { (2 * pair + (yy & 1) as usize, yy >> 1) } else { (2 * pair + (yy >= mh) as usize, yy % mh) };
        if a == self.addr {
            return Some((a, x % mw, yw));
        }
        self.avail(a).then_some((a, x % mw, yw))
    }

    /// TotalCoeff of a neighbouring block for nC (9.2.1): `idx` 0-15 luma (raster), 16 + 16 *
    /// iCbCr + chroma block (raster, two wide).
    fn nz_of(&self, a: usize, idx: usize) -> i32 {
        let m = self.info(a);
        if m.kind == mb::IPCM {
            16
        } else {
            m.nz[idx] as i32
        }
    }

    fn nc_of(&self, na: Option<i32>, nb: Option<i32>) -> i32 {
        match (na, nb) {
            (Some(a), Some(b)) => (a + b + 1) >> 1,
            (Some(a), None) => a,
            (None, Some(b)) => b,
            _ => 0,
        }
    }

    /// nC of a luma 4x4 block (raster index r).
    fn nc_luma(&self, r: usize) -> i32 {
        let (x, y) = ((r % 4) as i32 * 4, (r / 4) as i32 * 4);
        let na = self.locate(x - 1, y, 16, 16).map(|(a, xw, yw)| self.nz_of(a, (yw / 4 * 4 + xw / 4) as usize));
        let nb = self.locate(x, y - 1, 16, 16).map(|(a, xw, yw)| self.nz_of(a, (yw / 4 * 4 + xw / 4) as usize));
        self.nc_of(na, nb)
    }

    /// nC of a chroma AC block (raster index, two wide).
    fn nc_chroma(&self, c: usize, b: usize) -> i32 {
        let (x, y) = ((b % 2) as i32 * 4, (b / 2) as i32 * 4);
        let (mw, mh) = (self.cw as i32, self.chh as i32);
        let base = 16 + 16 * c;
        let na = self.locate(x - 1, y, mw, mh).map(|(a, xw, yw)| self.nz_of(a, base + (yw / 4 * 2 + xw / 4) as usize));
        let nb = self.locate(x, y - 1, mw, mh).map(|(a, xw, yw)| self.nz_of(a, base + (yw / 4 * 2 + xw / 4) as usize));
        self.nc_of(na, nb)
    }

    // ----- syntax elements, CAVLC or CABAC -----

    fn read_mb_type(&mut self) -> Result<MbType, Error> {
        let v = if self.cabac.is_some() { self.cabac_mb_type()? } else { self.r.ue()? };
        let t = match self.slice_type {
            slice::I => mb::i_type(v),
            slice::P => mb::p_type(v),
            _ => mb::b_type(v),
        };
        t.ok_or(bad("h264: mb_type out of range"))
    }

    fn read_sub_type(&mut self) -> Result<u8, Error> {
        let v = if self.cabac.is_some() { self.cabac_sub_mb_type()? } else { self.r.ue()? };
        let max = if self.slice_type == slice::B { 12 } else { 3 };
        if v > max {
            return Err(bad("h264: sub_mb_type out of range"));
        }
        Ok(v as u8)
    }

    /// The number of reference indices the current macroblock may use from a list (twice the
    /// slice's for a field macroblock of an MBAFF frame, 8.4.2.1).
    pub fn num_refs(&self, list: usize) -> u32 {
        let n = self.h.num_ref_idx_active[list];
        if self.mbaff && self.field {
            n * 2
        } else {
            n
        }
    }

    fn read_ref_idx(&mut self, list: usize, blk: usize) -> Result<i8, Error> {
        let n = self.num_refs(list).max(1);
        let v = if self.cabac.is_some() { self.cabac_ref_idx(list, blk)? } else { self.r.te(n - 1)? };
        if v >= n {
            return Err(bad("h264: ref_idx beyond the list"));
        }
        Ok(v as i8)
    }

    fn read_mvd(&mut self, list: usize, blk: usize, comp: usize) -> Result<i32, Error> {
        let v = if self.cabac.is_some() { self.cabac_mvd(list, blk, comp)? } else { self.r.se()? };
        if !(-32768..=32767).contains(&v) {
            return Err(bad("h264: mvd out of range"));
        }
        Ok(v)
    }

    fn read_cbp(&mut self, intra: bool) -> Result<u8, Error> {
        if self.cabac.is_some() {
            return self.cabac_cbp();
        }
        let v = self.r.ue()? as usize;
        let t = if self.cat == 1 || self.cat == 2 { CBP_420.get(v) } else { CBP_400.get(v) };
        let (a, b) = *t.ok_or(bad("h264: coded_block_pattern out of range"))?;
        Ok(if intra { a } else { b })
    }

    fn read_t8x8(&mut self) -> Result<bool, Error> {
        if self.cabac.is_some() {
            self.cabac_t8x8()
        } else {
            Ok(self.r.flag())
        }
    }

    fn read_qp_delta(&mut self) -> Result<i32, Error> {
        let v = if self.cabac.is_some() { self.cabac_qp_delta()? } else { self.r.se()? };
        let half = self.off_y / 2;
        if v < -(26 + half) || v > 25 + half {
            return Err(bad("h264: mb_qp_delta out of range"));
        }
        Ok(v)
    }

    /// prev_intra_pred_mode_flag and rem_intra_pred_mode: -1 for "the predicted mode".
    fn read_ipred(&mut self) -> Result<i8, Error> {
        if self.cabac.is_some() {
            return self.cabac_ipred();
        }
        if self.r.flag() {
            Ok(-1)
        } else {
            Ok(self.r.u(3) as i8)
        }
    }

    fn read_chroma_pred(&mut self) -> Result<u8, Error> {
        let v = if self.cabac.is_some() { self.cabac_chroma_pred()? } else { self.r.ue()? };
        if v > 3 {
            return Err(bad("h264: intra_chroma_pred_mode out of range"));
        }
        Ok(v as u8)
    }

    /// One residual block's levels into `lv`; gives TotalCoeff (the number of levels that are not 0). `end` is the
    /// block's last coefficient, `cat` ctxBlockCat (Table 9-42) for CABAC with `blk` its block; `nc` is nC for CAVLC.
    fn read_block(&mut self, end: usize, cat: u8, blk: usize, nc: i32) -> Result<u8, Error> {
        if self.cabac.is_some() {
            self.cabac_residual(end, cat, blk)?;
            return Ok(self.lv.n as u8);
        }
        let mut list = [0i32; 16];
        let total = cavlc::residual_block(&mut self.r, nc, 0, end, end + 1, &mut list, self.level_limit)?;
        self.lv.n = 0;
        for (k, &v) in list.iter().enumerate().filter(|(_, v)| **v != 0) {
            self.lv.at[self.lv.n] = k as u8;
            self.lv.v[self.lv.n] = v;
            self.lv.n += 1;
        }
        Ok(total)
    }

    // ----- the macroblock layer (7.3.5) -----

    fn macroblock(&mut self) -> Result<(), Error> {
        let ty = self.read_mb_type()?;
        self.cur.kind = ty.kind;
        self.cur.intra = ty.is_intra();
        if ty.kind == mb::IPCM {
            return self.pcm();
        }
        let mut p = MbParse { ty, sub: [0; 4], ref_idx: [[-1; 4]; 2], mvd: [[[0; 2]; 16]; 2], rem: [-1; 16], t8x8: false };
        let mut no_small = true;
        let b_slice = self.slice_type == slice::B;
        if !ty.is_intra() && ty.part == mb::P8X8_ && ty.kind != mb::BDIRECT {
            // sub_mb_pred (7.3.5.2)
            for i in 0..4 {
                p.sub[i] = self.read_sub_type()?;
            }
            let subs: Vec<(u8, u8, u8, u8)> = (0..4).map(|i| mb::sub_type(b_slice, p.sub[i] as u32).unwrap_or((1, 8, 8, 1))).collect();
            for (i, &(n, _, _, pred)) in subs.iter().enumerate() {
                if pred == 0 {
                    if !self.sps.direct_8x8_inference {
                        no_small = false;
                    }
                    self.cur.direct |= 1 << i;
                } else if n > 1 {
                    no_small = false;
                }
            }
            for list in 0..2 {
                for (i, &(_, _, _, pred)) in subs.iter().enumerate() {
                    if pred & (1 << list) == 0 {
                        continue;
                    }
                    p.ref_idx[list][i] = if (self.num_refs(list) > 1 || self.mbaff && self.field) && !ty.ref0 { self.read_ref_idx(list, B8_RASTER[i])? } else { 0 };
                    self.cur.ref_idx[list][i] = p.ref_idx[list][i];
                }
            }
            for list in 0..2 {
                for (i, &(n, w, h, pred)) in subs.iter().enumerate() {
                    if pred & (1 << list) == 0 {
                        continue;
                    }
                    for j in 0..n as usize {
                        let (off, bw, bh) = sub_part_blocks(w, h, j);
                        let blk = B8_RASTER[i] + off;
                        for comp in 0..2 {
                            let v = self.read_mvd(list, blk, comp)?;
                            p.mvd[list][blk][comp] = v;
                            self.fill_mvd(list, blk, bw, bh, comp, v);
                        }
                    }
                }
            }
        } else {
            if self.pps.transform_8x8_mode && ty.kind == mb::I4 {
                p.t8x8 = self.read_t8x8()?;
                self.cur.t8x8 = p.t8x8;
            }
            if ty.is_intra() {
                if ty.kind == mb::I4 {
                    let n = if p.t8x8 { 4 } else { 16 };
                    for i in 0..n {
                        p.rem[i] = self.read_ipred()?;
                    }
                }
                if self.cat == 1 || self.cat == 2 {
                    self.cur.chroma_pred = self.read_chroma_pred()?;
                }
            } else if ty.kind != mb::BDIRECT {
                let np = ty.num_parts();
                for list in 0..2 {
                    for i in 0..np {
                        if ty.pred[i] & (1 << list) == 0 {
                            continue;
                        }
                        let (blk, _, _) = mb_part(ty.part, i);
                        p.ref_idx[list][i] = if self.num_refs(list) > 1 || self.mbaff && self.field { self.read_ref_idx(list, blk)? } else { 0 };
                        self.set_part_ref(list, ty.part, i, p.ref_idx[list][i]);
                    }
                }
                for list in 0..2 {
                    for i in 0..np {
                        if ty.pred[i] & (1 << list) == 0 {
                            continue;
                        }
                        let (blk, bw, bh) = mb_part(ty.part, i);
                        for comp in 0..2 {
                            let v = self.read_mvd(list, blk, comp)?;
                            p.mvd[list][blk][comp] = v;
                            self.fill_mvd(list, blk, bw, bh, comp, v);
                        }
                    }
                }
            } else {
                self.cur.direct = 15;
            }
        }
        let cbp = if ty.kind != mb::I16 {
            let c = self.read_cbp(ty.is_intra())?;
            if c & 15 != 0 && self.pps.transform_8x8_mode && !ty.is_intra() && no_small && (ty.kind != mb::BDIRECT || self.sps.direct_8x8_inference) {
                p.t8x8 = self.read_t8x8()?;
                self.cur.t8x8 = p.t8x8;
            }
            c
        } else {
            ty.i16_cbp
        };
        self.cur.cbp = cbp;
        if cbp != 0 || ty.kind == mb::I16 {
            let d = self.read_qp_delta()?;
            self.last_dqp = d != 0;
            let off = self.off_y;
            self.qp = (self.qp + d + 52 + 2 * off) % (52 + off) - off;
            self.cur.qp = self.qp as i8;
            {
                super::prof::stage!(2);
                self.residual(&p)?;
            }
        } else {
            self.last_dqp = false;
        }
        if ty.is_intra() {
            super::prof::stage!(3);
            self.recon_intra(&p)?;
        } else {
            self.inter_mb(&p)?;
            super::prof::stage!(5);
            self.residual_inter();
        }
        Ok(())
    }

    /// Spreads |mvd| over a partition's 4x4 blocks for CABAC's contexts (9.3.3.1.1.7).
    fn fill_mvd(&mut self, list: usize, blk: usize, bw: usize, bh: usize, comp: usize, v: i32) {
        let a = v.unsigned_abs().min(255) as u8;
        for y in 0..bh {
            for x in 0..bw {
                self.cur.mvd[list][blk + y * 4 + x][comp] = a;
            }
        }
    }

    /// The reference index of a macroblock partition, kept as soon as it is read (CABAC's
    /// contexts of the next ones read it).
    fn set_part_ref(&mut self, list: usize, part: u8, i: usize, r: i8) {
        match part {
            mb::P16X16 => self.cur.ref_idx[list] = [r; 4],
            mb::P16X8 => {
                self.cur.ref_idx[list][i * 2] = r;
                self.cur.ref_idx[list][i * 2 + 1] = r;
            }
            mb::P8X16 => {
                self.cur.ref_idx[list][i] = r;
                self.cur.ref_idx[list][i + 2] = r;
            }
            _ => self.cur.ref_idx[list][i] = r,
        }
    }

    /// The residual (7.3.5.3): the DC levels into `dcl` and `dcc`, the others scaled (8.5.12.1, 8.5.13.1) into `cl`
    /// and `cc`, all in raster positions.
    fn residual(&mut self, p: &MbParse) -> Result<(), Error> {
        let scan4: &[u8; 16] = if self.field { &FIELD4 } else { &ZIGZAG4 };
        let scan8: &[u8; 64] = if self.field { &FIELD8 } else { &ZIGZAG8 };
        let i16 = p.ty.kind == mb::I16;
        let cbp = self.cur.cbp;
        let cabac = self.cabac.is_some();
        let (qy, qc) = self.qps();
        let intra = self.cur.intra;
        self.n8 = [0; 4];
        if i16 {
            let nc = if cabac { 0 } else { self.nc_luma(0) };
            let n = self.read_block(15, 0, 0, nc)?;
            self.dcl = [0; 16];
            if n > 0 {
                self.cur.cbf |= 1 << 32;
                for (&k, &v) in self.lv.at.iter().zip(&self.lv.v).take(self.lv.n) {
                    self.dcl[scan4[k as usize & 15] as usize & 15] = v;
                }
            }
        }
        let list = if intra { 0 } else { 3 };
        let m = (qy % 6) as usize;
        for i8 in 0..4 {
            if cbp & (1 << i8) == 0 {
                // not coded: nz and cbf are 0 from the start of the macroblock
                continue;
            }
            if !p.t8x8 || !cabac {
                for i4 in 0..4 {
                    let r = BLK_RASTER[i8 * 4 + i4];
                    let nc = if cabac { 0 } else { self.nc_luma(r) };
                    let n = if i16 { self.read_block(14, 1, r, nc)? } else { self.read_block(15, 2, r, nc)? };
                    self.cur.nz[r] = n;
                    if n == 0 {
                        continue;
                    }
                    self.cur.cbf |= 1 << r;
                    let lv = self.lv.at.iter().zip(&self.lv.v).take(self.lv.n);
                    if p.t8x8 {
                        // CAVLC gives an 8x8 block's levels in four turns
                        self.n8[i8] += n;
                        let ls = &self.scales.s8[!intra as usize][m];
                        let blk = &mut self.cl[i8 * 64..i8 * 64 + 64];
                        for (&k, &v) in lv {
                            let at = scan8[(4 * k as usize + i4) & 63] as usize;
                            blk[at] = transform::scaled(v, ls[at], qy, true);
                        }
                    } else {
                        let ls = &self.scales.s4[list][m];
                        let blk = &mut self.cl[r * 16..r * 16 + 16];
                        for (&k, &v) in lv {
                            let at = scan4[(k as usize + i16 as usize) & 15] as usize;
                            blk[at] = transform::scaled(v, ls[at], qy, false);
                        }
                    }
                }
            } else {
                let r0 = B8_RASTER[i8];
                let n = self.read_block(63, 5, r0, 0)?;
                self.n8[i8] = n;
                let ls = &self.scales.s8[!intra as usize][m];
                let blk = &mut self.cl[i8 * 64..i8 * 64 + 64];
                for (&k, &v) in self.lv.at.iter().zip(&self.lv.v).take(self.lv.n) {
                    let at = scan8[k as usize & 63] as usize & 63;
                    blk[at] = transform::scaled(v, ls[at], qy, true);
                }
                for r in [r0, r0 + 1, r0 + 4, r0 + 5] {
                    self.cur.nz[r] = n;
                    self.cur.cbf |= 1 << r;
                }
            }
        }
        if self.cat == 1 || self.cat == 2 {
            let nb = if self.cat == 1 { 4 } else { 8 };
            let ccbp = cbp >> 4;
            for c in 0..2 {
                self.dcc[c] = [0; 8];
                if ccbp & 3 != 0 {
                    let nc = if self.cat == 1 { -1 } else { -2 };
                    let n = self.read_block(nb - 1, 3, c, nc)?;
                    if n > 0 {
                        self.cur.cbf |= 1 << (33 + c);
                        // 8-305: in 4:2:2, c is 4 rows of 2
                        const MAP: [usize; 8] = [0, 2, 1, 4, 6, 3, 5, 7];
                        for (&k, &v) in self.lv.at.iter().zip(&self.lv.v).take(self.lv.n) {
                            let k = k as usize & 7;
                            self.dcc[c][if self.cat == 1 { k } else { MAP[k] }] = v;
                        }
                    }
                }
            }
            if ccbp & 2 == 0 {
                return Ok(());
            }
            for c in 0..2 {
                let ls = self.scales.s4[1 + c + list][(qc[c] % 6) as usize];
                for b in 0..nb {
                    let nc = if cabac { 0 } else { self.nc_chroma(c, b) };
                    let n = self.read_block(14, 4, c * 8 + b, nc)?;
                    self.cur.nz[16 + c * 16 + b] = n;
                    if n > 0 {
                        let blk = &mut self.cc[c][b * 16..b * 16 + 16];
                        for (&k, &v) in self.lv.at.iter().zip(&self.lv.v).take(self.lv.n) {
                            let at = scan4[(k as usize + 1) & 15] as usize;
                            blk[at] = transform::scaled(v, ls[at], qc[c], false);
                        }
                        self.cur.cbf |= 1 << (16 + c * 8 + b);
                    }
                }
            }
        }
        Ok(())
    }

    /// I_PCM samples (7.3.5, 8.3.5).
    fn pcm(&mut self) -> Result<(), Error> {
        self.cur.intra = true;
        self.cur.cbp = 0x2f;
        self.cur.nz = [16; 48];
        self.cur.cbf = !0;
        self.cur.ipred = [2; 16];
        self.last_dqp = false;
        let n_c = 2 * self.cw * self.chh;
        let mut samples = vec![0u32; 256 + n_c];
        if let Some(c) = self.cabac.as_mut() {
            c.pcm(&mut self.r, &mut samples, self.depth_y, self.depth_c)?;
        } else {
            self.r.align();
            for (i, s) in samples.iter_mut().enumerate() {
                *s = self.r.u(if i < 256 { self.depth_y } else { self.depth_c });
            }
            if self.r.overrun() {
                return Err(bad("h264: I_PCM samples cut short"));
            }
        }
        for y in 0..16 {
            for x in 0..16 {
                self.put(0, x, y, samples[y * 16 + x] as i32);
            }
        }
        for c in 0..2 {
            for y in 0..self.chh {
                for x in 0..self.cw {
                    self.put(1 + c, x, y, samples[256 + c * self.cw * self.chh + y * self.cw + x] as i32);
                }
            }
        }
        Ok(())
    }

    // ----- samples -----

    /// The frame position of a sample at (x, y) of the current macroblock in a plane.
    #[inline(always)]
    pub(super) fn place(&self, plane: usize, x: i32, y: i32) -> (usize, usize) {
        if plane == 0 {
            ((self.x0 as i32 + x) as usize, (self.y0 as i32 + y * self.step as i32) as usize)
        } else {
            ((self.cx0 as i32 + x) as usize, (self.cy0 as i32 + y * self.step as i32) as usize)
        }
    }

    /// The samples of the current macroblock in a plane from (x, y) on: the slice begins there, its rows as far
    /// apart as the number says (a macroblock's rows are all in one band of the picture).
    #[inline(always)]
    pub fn dst(&mut self, plane: usize, x: usize, y: usize) -> (&mut [u16], usize) {
        let (px, py) = self.place(plane, x as i32, y as i32);
        let step = self.step;
        let (band, o, stride) = self.pic.band_of(plane, py);
        (&mut band[o + px..], stride * step)
    }

    #[inline(always)]
    pub fn put(&mut self, plane: usize, x: usize, y: usize, v: i32) {
        self.dst(plane, x, y).0[0] = v as u16;
    }

    /// Writes a predicted block (raster, w wide) at (x, y).
    fn put_block(&mut self, plane: usize, x: usize, y: usize, w: usize, pred: &[i32]) {
        let (d, stride) = self.dst(plane, x, y);
        for (row, p) in d.chunks_mut(stride).zip(pred.chunks_exact(w)) {
            for (d, &p) in row[..w].iter_mut().zip(p) {
                *d = p as u16;
            }
        }
    }

    #[inline(always)]
    fn get(&self, plane: usize, x: i32, y: i32) -> i32 {
        let (px, py) = self.place(plane, x, y);
        self.pic.sample(plane, px, py) as i32
    }

    /// Adds a 4x4 luma block's coefficients, transformed, to its samples (8.5.12.2, 8-308), and clears them. `n`: how
    /// many are not 0.
    fn add4(&mut self, r: usize, n: u8) {
        let max = (1 << self.depth_y) - 1;
        let (px, py) = self.place(0, (r % 4) as i32 * 4, (r / 4) as i32 * 4);
        let (band, o, stride) = self.pic.band_of(0, py);
        let Some(c) = self.cl.as_chunks_mut::<16>().0.get_mut(r) else { return };
        res4(&mut band[o + px..], stride * self.step, c, n, max);
    }

    /// Whether a neighbouring location may be used for intra prediction (8.3.1.2 and the like).
    fn intra_ok(&self, loc: Option<(usize, i32, i32)>) -> bool {
        match loc {
            None => false,
            Some((a, xw, yw)) => {
                if a == self.addr {
                    self.done4 & (1 << ((yw / 4) * 4 + xw / 4)) != 0
                } else {
                    !(self.pps.constrained_intra_pred && !self.mbs[a].intra)
                }
            }
        }
    }

    /// Intra_4x4 or Intra_8x8 prediction of the N x N luma block at (bx, by) the quick way: when the samples to its
    /// left, above it and at its corner are all there (nearly every block); false when not.
    fn pred_line<const N: usize>(&mut self, mode: u8, bx: usize, by: usize) -> bool {
        if self.mbaff {
            return false;
        }
        let [a, b, c, d] = self.near_intra;
        let corner = if bx > 0 { by > 0 || b } else if by > 0 { a } else { d };
        if !((bx > 0 || a) && (by > 0 || b) && corner) {
            return false;
        }
        let right = if by == 0 {
            if bx + N < 16 { b } else { c }
        } else {
            // inside the macroblock: when that block comes before this one
            bx + N < 16 && self.done4 & (1 << ((by / 4 - 1) * 4 + (bx + N) / 4)) != 0
        };
        let (px, py) = self.place(0, bx as i32, by as i32);
        let (step, w, sh) = (self.step, self.pic.w, self.pic.shift[0]);
        let mut line = Line::<N>::new();
        {
            let y = py - step;
            let row = &self.pic.planes[0][y >> sh][(y & ((1 << sh) - 1)) * w + px - 1..];
            line.above(&row[..N + 1 + if right { N } else { 0 }]);
        }
        let (band, o, _) = self.pic.band_of(0, py);
        let d = &mut band[o + px - 1..];
        line.left(d.iter().step_by(w * step));
        if N == 8 {
            line.filter();
        }
        line.predict(mode, &mut d[1..], w * step);
        true
    }

    /// The neighbouring samples of an n x n luma block at (bx, by) of the macroblock; `tr`: the
    /// n samples above to the right are wanted too (filled from p[n - 1, -1] when missing).
    fn luma_edge(&self, bx: i32, by: i32, n: i32, tr: bool) -> Edge {
        let mut e = Edge::default();
        e.has_top = self.intra_ok(self.locate(bx, by - 1, 16, 16));
        e.has_corner = self.intra_ok(self.locate(bx - 1, by - 1, 16, 16));
        e.has_left = if self.mbaff && bx == 0 {
            (0..n).all(|y| self.intra_ok(self.locate(-1, by + y, 16, 16)))
        } else {
            self.intra_ok(self.locate(bx - 1, by, 16, 16))
        };
        let has_tr = tr && self.intra_ok(self.locate(bx + n, by - 1, 16, 16));
        if e.has_top {
            for x in 0..n {
                e.top[(x + 1) as usize] = self.get(0, bx + x, by - 1);
            }
            if tr {
                for x in n..2 * n {
                    e.top[(x + 1) as usize] = if has_tr { self.get(0, bx + x, by - 1) } else { e.top[n as usize] };
                }
                e.has_topright = true;
            }
        }
        if e.has_corner {
            e.top[0] = self.get(0, bx - 1, by - 1);
        }
        if e.has_left {
            for y in 0..n {
                e.left[y as usize] = self.get(0, bx - 1, by + y);
            }
        }
        e
    }

    /// The neighbouring samples of the macroblock's chroma block (8.3.4).
    fn chroma_edge(&self, plane: usize) -> Edge {
        let mut e = Edge::default();
        let (mw, mh) = (self.cw as i32, self.chh as i32);
        e.has_top = self.intra_ok(self.locate(0, -1, mw, mh));
        e.has_corner = self.intra_ok(self.locate(-1, -1, mw, mh));
        let full = ((1u32 << mh) - 1) as u16;
        e.left_ok = if self.mbaff {
            (0..mh).filter(|&y| self.intra_ok(self.locate(-1, y, mw, mh))).fold(0u16, |m, y| m | 1 << y)
        } else if self.intra_ok(self.locate(-1, 0, mw, mh)) {
            full
        } else {
            0
        };
        e.has_left = e.left_ok == full;
        if e.has_top {
            for x in 0..mw {
                e.top[(x + 1) as usize] = self.get(plane, x, -1);
            }
        }
        if e.has_corner {
            e.top[0] = self.get(plane, -1, -1);
        }
        for y in 0..mh {
            if e.left_ok & (1 << y) != 0 {
                e.left[y as usize] = self.get(plane, -1, y);
            }
        }
        e
    }

    /// intraMxMPredModeN of the neighbour holding a location (8.3.1.1 step 3, 8.3.2.1); None
    /// when dcPredModePredictedFlag is to be 1.
    fn nb_mode(&self, loc: Option<(usize, i32, i32)>) -> Option<u8> {
        let (a, xw, yw) = loc?;
        let m = self.info(a);
        if a != self.addr && !m.intra && self.pps.constrained_intra_pred {
            return None;
        }
        if m.kind != mb::I4 || !m.intra {
            return Some(2);
        }
        Some(m.ipred[((yw / 4) * 4 + xw / 4) as usize])
    }

    /// Intra4x4PredMode / Intra8x8PredMode of a block at (x, y) (8.3.1.1, 8.3.2.1).
    fn pred_mode(&self, x: i32, y: i32, rem: i8) -> u8 {
        let a = self.nb_mode(self.locate(x - 1, y, 16, 16));
        let b = self.nb_mode(self.locate(x, y - 1, 16, 16));
        let pred = match (a, b) {
            (Some(a), Some(b)) => a.min(b),
            _ => 2,
        };
        if rem < 0 {
            pred
        } else if (rem as u8) < pred {
            rem as u8
        } else {
            rem as u8 + 1
        }
    }

    /// QP'Y, and QP'C of Cb and Cr (7-40, 8.5.8 / Table 8-15).
    pub fn qps(&self) -> (i32, [i32; 2]) {
        let offs = [self.pps.chroma_qp_index_offset, self.pps.second_chroma_qp_index_offset];
        let mut c = [0; 2];
        for i in 0..2 {
            let qpi = (self.qp + offs[i]).clamp(-self.off_c, 51);
            c[i] = qpc_of(qpi) + self.off_c;
        }
        (self.qp + self.off_y, c)
    }

    /// The reconstruction of an intra macroblock (8.3, 8.5).
    fn recon_intra(&mut self, p: &MbParse) -> Result<(), Error> {
        let (qy, _) = self.qps();
        let depth = self.depth_y;
        let mut pred = [0i32; 256];
        if !self.mbaff {
            self.near_intra = self.near.map(|a| a != NONE && !(self.pps.constrained_intra_pred && !self.mbs[a].intra));
        }
        match p.ty.kind {
            mb::I4 if !p.t8x8 => {
                for blk in 0..16 {
                    let r = BLK_RASTER[blk];
                    let (bx, by) = ((r % 4) as i32 * 4, (r / 4) as i32 * 4);
                    let mode = self.pred_mode(bx, by, p.rem[blk]);
                    self.cur.ipred[r] = mode;
                    if !self.pred_line::<4>(mode, bx as usize, by as usize) {
                        let e = self.luma_edge(bx, by, 4, true);
                        intra::pred_nxn(4, mode, &e, depth, &mut pred[..16]);
                        self.put_block(0, bx as usize, by as usize, 4, &pred[..16]);
                    }
                    self.add4(r, self.cur.nz[r]);
                    self.done4 |= 1 << r;
                }
            }
            mb::I4 => {
                for k in 0..4 {
                    let r = B8_RASTER[k];
                    let (bx, by) = ((r % 4) as i32 * 4, (r / 4) as i32 * 4);
                    let mode = self.pred_mode(bx, by, p.rem[k]);
                    for q in [r, r + 1, r + 4, r + 5] {
                        self.cur.ipred[q] = mode;
                    }
                    if !self.pred_line::<8>(mode, bx as usize, by as usize) {
                        let mut e = self.luma_edge(bx, by, 8, true);
                        intra::filter8(&mut e);
                        intra::pred_nxn(8, mode, &e, depth, &mut pred[..64]);
                        self.put_block(0, bx as usize, by as usize, 8, &pred[..64]);
                    }
                    if self.cur.cbp & (1 << k) != 0 {
                        self.res8(k, bx as usize, by as usize);
                    }
                    self.done4 |= (1 << r) | (1 << (r + 1)) | (1 << (r + 4)) | (1 << (r + 5));
                }
            }
            _ => {
                let mode = p.ty.i16_mode;
                let e = self.luma_edge(0, 0, 16, false);
                if (mode == 0 && !e.has_top) || (mode == 1 && !e.has_left) || (mode == 3 && !(e.has_top && e.has_left && e.has_corner)) {
                    return Err(bad("h264: Intra_16x16 mode without its neighbours"));
                }
                intra::pred16(mode, &e, depth, &mut pred);
                self.put_block(0, 0, 0, 16, &pred);
                self.res16(qy);
            }
        }
        self.done4 = 0xffff;
        if self.cat == 1 || self.cat == 2 {
            let mode = self.cur.chroma_pred;
            for c in 0..2 {
                let e = self.chroma_edge(1 + c);
                if (mode == 1 && !e.has_left) || (mode == 2 && !e.has_top) || (mode == 3 && !(e.has_top && e.has_left && e.has_corner)) {
                    return Err(bad("h264: intra chroma mode without its neighbours"));
                }
                let n = self.cw * self.chh;
                intra::pred_chroma(mode, &e, self.cw, self.chh, self.depth_c, &mut pred[..n]);
                self.put_block(1 + c, 0, 0, self.cw, &pred[..n]);
            }
            self.res_chroma(true);
        }
        Ok(())
    }

    /// An 8x8 luma residual block (8.5.13) added at (x, y), its coefficients cleared.
    fn res8(&mut self, k: usize, x: usize, y: usize) {
        let n = self.n8[k];
        if n == 0 {
            return;
        }
        let max = (1u16 << self.depth_y) - 1;
        let (px, py) = self.place(0, x as i32, y as i32);
        let (band, o, stride) = self.pic.band_of(0, py);
        let (d, stride) = (&mut band[o + px..], stride * self.step);
        let Some(c) = self.cl.as_chunks_mut::<64>().0.get_mut(k) else { return };
        if n == 1 && c[0] != 0 {
            transform::add_dc(d, stride, 8, c[0], max as i32);
            c[0] = 0;
            return;
        }
        crate::simd::h264_idct8_add(d, stride, c, max);
        *c = [0; 64];
    }

    /// The Intra_16x16 luma residual (8.5.2).
    fn res16(&mut self, qy: i32) {
        let has_dc = self.dcl.iter().any(|&v| v != 0);
        if has_dc {
            let mut dc = self.dcl;
            transform::luma_dc(&mut dc, self.scales.s4[0][(qy % 6) as usize][0], qy);
            self.dcl = dc;
        }
        for r in 0..16 {
            let dc = if has_dc { self.dcl[r] } else { 0 };
            self.cl[r * 16] = dc;
            self.add4(r, self.cur.nz[r] + (dc != 0) as u8);
        }
        self.dcl = [0; 16];
    }

    /// The chroma residual (8.5.4) of an intra or inter macroblock.
    pub fn res_chroma(&mut self, intra: bool) {
        if self.cur.cbp >> 4 == 0 {
            return;
        }
        let (_, qc) = self.qps();
        let nb = if self.cat == 1 { 4 } else { 8 };
        for c in 0..2 {
            let list = 1 + c + if intra { 0 } else { 3 };
            let qp = qc[c];
            let mut dc = self.dcc[c];
            if dc.iter().any(|&v| v != 0) {
                if self.cat == 1 {
                    transform::chroma_dc420(&mut dc, self.scales.s4[list][(qp % 6) as usize][0], qp);
                } else {
                    let qdc = qp + 3;
                    transform::chroma_dc422(&mut dc, self.scales.s4[list][(qdc % 6) as usize][0], qdc);
                }
            }
            for b in 0..nb {
                let n = self.cur.nz[16 + c * 16 + b] + (dc[b] != 0) as u8;
                if n == 0 {
                    continue;
                }
                let (px, py) = self.place(1 + c, (b % 2) as i32 * 4, (b / 2) as i32 * 4);
                let (band, o, stride) = self.pic.band_of(1 + c, py);
                let Some(blk) = self.cc[c].as_chunks_mut::<16>().0.get_mut(b) else { continue };
                blk[0] = dc[b];
                res4(&mut band[o + px..], stride * self.step, blk, n, (1 << self.depth_c) - 1);
            }
            self.dcc[c] = [0; 8];
        }
    }

    /// The luma and chroma residual of an inter macroblock (8.5.1, 8.5.3, 8.5.4).
    pub fn residual_inter(&mut self) {
        if self.cur.cbp & 15 != 0 {
            if self.cur.t8x8 {
                for k in 0..4 {
                    if self.cur.cbp & (1 << k) != 0 {
                        let r = B8_RASTER[k];
                        self.res8(k, (r % 4) * 4, (r / 4) * 4);
                    }
                }
            } else {
                for r in 0..16 {
                    self.add4(r, self.cur.nz[r]);
                }
            }
        }
        if self.cat == 1 || self.cat == 2 {
            self.res_chroma(false);
        }
    }
}

/// Copies each macroblock's motion into the picture once it is decoded (for the direct
/// prediction of later pictures, 8.4.1.2): field pictures keep the top field's macroblocks
/// first, then the bottom field's.
/// What later pictures keep of a macroblock's motion (one not decoded is intra).
pub fn motion_kept(m: &MbInfo) -> MbMotion {
    MbMotion { mv: m.mv, ref_idx: m.ref_idx, ref_pic: m.ref_pic, intra: m.intra || m.slice == 0, field: m.field }
}

pub fn keep_motion(pic: &mut Picture, mbs: &[MbInfo], structure: u8) {
    let half = pic.motion.len() / 2;
    let base = if structure == 2 { half } else { 0 };
    for (i, m) in mbs.iter().enumerate() {
        if let Some(slot) = pic.motion.get_mut(base + i) {
            *slot = MbMotion { mv: m.mv, ref_idx: m.ref_idx, ref_pic: m.ref_pic, intra: m.intra || m.slice == 0, field: m.field };
        }
    }
}
