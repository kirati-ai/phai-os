//! One image plane (the primary picture or its alpha): its header (T.832 8.4), the tile packets'
//! headers (8.7.4-8.7.8), each macroblock's DC, LP, CBPHP, HP and flexbits (8.7.11-8.7.19) with
//! their adaptive tables (8.8-8.12), and the coefficients they give (clause 9.4-9.8), into the
//! planes `dc` (each macroblock's DC and LP coefficients) and `px` (the HP ones, later the samples).

use super::bits::*;
use super::recon::{self, Grid, Region};
use crate::Error;

pub(super) const YONLY: u8 = 0;
pub(super) const YUV420: u8 = 1;
pub(super) const YUV422: u8 = 2;
pub(super) const YUV444: u8 = 3;
pub(super) const YUVK: u8 = 4;
pub(super) const NCOMPONENT: u8 = 6;

pub(super) const ALL: u8 = 0;
pub(super) const NOHIGHPASS: u8 = 2;
pub(super) const DCONLY: u8 = 3;

const SCAN_ORDER0: [usize; 16] = [0, 4, 1, 5, 8, 2, 9, 6, 12, 3, 10, 13, 7, 14, 11, 15];
const SCAN_ORDER1: [usize; 16] = [0, 1, 2, 5, 4, 3, 6, 9, 8, 7, 12, 15, 13, 10, 11, 14];
const SCAN_TOTALS: [i32; 16] = [0, 32, 30, 28, 26, 24, 22, 20, 18, 16, 14, 12, 10, 8, 6, 4];
const TRANSPOSE444: [usize; 16] = [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15];
const TRANSPOSE422: [usize; 8] = [0, 2, 1, 3, 4, 6, 5, 7];
const TRANSPOSE420: [usize; 4] = [0, 2, 1, 3];
const HIER: [usize; 16] = [0, 1, 4, 5, 2, 3, 6, 7, 8, 9, 12, 13, 10, 11, 14, 15];

/// What the image header (8.3) says that every plane needs.
pub(super) struct Shape {
    pub mbw: usize,
    pub mbh: usize,
    /// Macroblock columns and rows where the tiles begin, each ending with `mbw` / `mbh`.
    pub tile_x: Vec<usize>,
    pub tile_y: Vec<usize>,
    pub hard: bool,
    pub overlap: u8,
}

/// The quantization parameters of one tile (or the plane's, when uniform).
#[derive(Clone, Default)]
struct Qp {
    dc: [u8; 16],
    lp: Vec<[u8; 16]>,
    hp: Vec<[u8; 16]>,
    use_dc: bool,
    use_lp: bool,
}

/// An adaptive VLC table choice (8.8).
#[derive(Clone, Copy, Default)]
struct Adapt {
    table: usize,
    delta: usize,
    delta2: usize,
    disc1: i32,
    disc2: i32,
}

impl Adapt {
    fn one() -> Adapt {
        Adapt::default()
    }

    fn two() -> Adapt {
        Adapt { table: 1, delta: 0, delta2: 1, disc1: 0, disc2: 0 }
    }

    /// AdaptVLCTable1 (Table 101).
    fn adapt1(&mut self) {
        if self.disc1 < -8 && self.table != 0 {
            self.table -= 1;
            self.disc1 = 0;
        } else if self.disc1 > 8 && self.table != 1 {
            self.table += 1;
            self.disc1 = 0;
        } else {
            self.disc1 = self.disc1.clamp(-64, 64);
        }
    }

    /// AdaptVLCTable2 (Table 102).
    fn adapt2(&mut self, max: usize) {
        let change = if self.disc1 < -8 && self.table != 0 {
            self.table -= 1;
            true
        } else if self.disc2 > 8 && self.table != max {
            self.table += 1;
            true
        } else {
            false
        };
        if change {
            self.disc1 = 0;
            self.disc2 = 0;
            (self.delta, self.delta2) = if self.table == max {
                (self.table - 1, self.table - 1)
            } else if self.table == 0 {
                (0, 0)
            } else {
                (self.table - 1, self.table)
            };
        } else {
            self.disc1 = self.disc1.clamp(-64, 64);
            self.disc2 = self.disc2.clamp(-64, 64);
        }
    }
}

/// The adaptive normalization of a band (8.12).
#[derive(Clone, Copy, Default)]
struct Model {
    state: [i32; 2],
    bits: [i32; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Band {
    Dc,
    Lp,
    Hp,
}

/// The adaptive state of the parse, set again at each tile's first macroblock.
#[derive(Default)]
struct State {
    abs_dc: [Adapt; 2],
    model_dc: Model,
    first_lp: [Adapt; 2],
    ind_lp: [[Adapt; 2]; 2],
    abs_lp: [Adapt; 2],
    model_lp: Model,
    lp_order: [usize; 16],
    lp_totals: [i32; 16],
    count_zero: i32,
    count_max: i32,
    first_hp: [Adapt; 2],
    ind_hp: [[Adapt; 2]; 2],
    abs_hp: [Adapt; 2],
    model_hp: Model,
    hor_order: [usize; 16],
    hor_totals: [i32; 16],
    ver_order: [usize; 16],
    ver_totals: [i32; 16],
    num_cbphp: Adapt,
    num_blk: Adapt,
    cb_state: [i32; 2],
    cb_ones: [i32; 2],
    cb_zeros: [i32; 2],
}

/// One image plane being decoded.
pub(super) struct Plane {
    pub fmt: u8,
    pub nc: usize,
    pub scaled: bool,
    pub bands: u8,
    pub center_x: u8,
    pub center_y: u8,
    pub shift_bits: u32,
    /// LEN_MANTISSA and EXP_BIAS of 32-bit floating point output (Table 27)
    pub len_mantissa: u32,
    pub exp_bias: i64,
    dc_uniform: bool,
    lp_uniform: bool,
    hp_uniform: bool,
    plane_qp: Qp,
    tiles: Vec<Qp>,
    pub mbw: usize,
    pub mbh: usize,
    /// Per component: the DC/LP plane, `dw[c]` wide (each macroblock `bw[c]` x `bh[c]`).
    pub dc: Vec<Vec<i32>>,
    pub dw: Vec<usize>,
    pub bw: Vec<usize>,
    pub bh: Vec<usize>,
    /// Per component: the sample plane, `pw[c]` x `ph[c]`.
    pub px: Vec<Vec<i32>>,
    pub pw: Vec<usize>,
    pub ph: Vec<usize>,
    // per macroblock (and component)
    pred: Vec<[i32; 7]>,
    dc_mode: Vec<u8>,
    lp_index: Vec<u8>,
    hp_index: Vec<u8>,
    hp_mode: Vec<u8>,
    hp_bits: Vec<[u8; 2]>,
    hp_scale: Vec<i32>,
    cbphp: Vec<u32>,
    st: State,
    trim: u32,
}

/// QuantMap (Table 149).
fn quant_map(qp: u8, scaled: bool, shift: u32) -> i64 {
    let qp = qp as u32;
    if qp == 0 {
        return 1;
    }
    let (man, exp) = if !scaled {
        if qp < 32 {
            ((qp + 3) >> 2, 0)
        } else if qp < 48 {
            ((16 + qp % 16 + 1) >> 1, (qp >> 4) - 2)
        } else {
            (16 + qp % 16, (qp >> 4) - 3)
        }
    } else if qp < 16 {
        (qp, shift)
    } else {
        (16 + qp % 16, (qp >> 4) - 1 + shift)
    };
    (man as i64) << exp
}

/// A wide number put back into a coefficient: clamped, so a broken file cannot overflow later.
fn sat(v: i64) -> i32 {
    v.clamp(-(1 << 30), 1 << 30) as i32
}

impl Plane {
    /// IMAGE_PLANE_HEADER (Table 27); `out_bd` is the image's OUTPUT_BITDEPTH.
    pub fn header(b: &mut Bits, shape: &Shape, out_bd: u32, alpha: bool) -> Result<Plane, Error> {
        let fmt = b.u(3)? as u8;
        let scaled = b.bit()?;
        let bands = b.u(4)? as u8;
        if bands > DCONLY || ![YONLY, YUV420, YUV422, YUV444, YUVK, NCOMPONENT].contains(&fmt) || (alpha && fmt != YONLY) {
            return Err(Error::Bad("JPEG XR: a plane of a kind not in the spec"));
        }
        let (mut center_x, mut center_y) = (0, 0);
        let mut nc = match fmt {
            YONLY => 1,
            YUVK => 4,
            _ => 3,
        };
        if matches!(fmt, YUV420 | YUV422 | YUV444) {
            if fmt == YUV444 {
                b.u(4)?;
            } else {
                b.u(1)?;
                center_x = b.u(3)? as u8;
            }
            if fmt == YUV420 {
                b.u(1)?;
                center_y = b.u(3)? as u8;
            } else {
                b.u(4)?;
            }
        } else if fmt == NCOMPONENT {
            let n = b.u(4)? as usize;
            nc = if n == 15 { b.u(12)? as usize + 16 } else { n + 1 };
            if n != 15 {
                b.u(4)?;
            }
        }
        if nc > 16 || center_x > 4 || center_y > 4 {
            return Err(Error::Bad("JPEG XR: more than 16 components, or a chroma place not in the spec"));
        }
        let (mut shift_bits, mut len_mantissa, mut exp_bias) = (0, 0, 0);
        match out_bd {
            2 | 3 | 6 => shift_bits = b.u(8)?,
            7 => {
                len_mantissa = b.u(8)?;
                exp_bias = b.u(8)? as i64;
            }
            _ => {}
        }
        if shift_bits > 16 {
            return Err(Error::Bad("JPEG XR: SHIFT_BITS past 16"));
        }
        if out_bd == 7 && !(1..=23).contains(&len_mantissa) {
            return Err(Error::Bad("JPEG XR: a floating point mantissa of no bits or more than 23"));
        }
        let mut p = Plane::new(fmt, nc, scaled, bands, shape);
        p.center_x = center_x;
        p.center_y = center_y;
        p.shift_bits = shift_bits;
        p.len_mantissa = len_mantissa;
        p.exp_bias = exp_bias;
        p.dc_uniform = b.bit()?;
        if p.dc_uniform {
            p.plane_qp.dc = read_qp(b, nc)?;
        }
        if bands != DCONLY {
            b.u(1)?;
            p.lp_uniform = b.bit()?;
            if p.lp_uniform {
                p.plane_qp.lp = vec![read_qp(b, nc)?];
            }
            if bands != NOHIGHPASS {
                b.u(1)?;
                p.hp_uniform = b.bit()?;
                if p.hp_uniform {
                    p.plane_qp.hp = vec![read_qp(b, nc)?];
                }
            }
        }
        b.align();
        Ok(p)
    }

    fn new(fmt: u8, nc: usize, scaled: bool, bands: u8, shape: &Shape) -> Plane {
        let (mbw, mbh) = (shape.mbw, shape.mbh);
        let mbs = mbw * mbh;
        let sub = |c: usize| c > 0 && (fmt == YUV420 || fmt == YUV422);
        let bw: Vec<usize> = (0..nc).map(|c| if sub(c) { 2 } else { 4 }).collect();
        let bh: Vec<usize> = (0..nc).map(|c| if c > 0 && fmt == YUV420 { 2 } else { 4 }).collect();
        let dw: Vec<usize> = (0..nc).map(|c| mbw * bw[c]).collect();
        let pw: Vec<usize> = (0..nc).map(|c| mbw * 4 * bw[c]).collect();
        let ph: Vec<usize> = (0..nc).map(|c| mbh * 4 * bh[c]).collect();
        let tiles = (shape.tile_x.len() - 1) * (shape.tile_y.len() - 1);
        Plane {
            fmt,
            nc,
            scaled,
            bands,
            center_x: 0,
            center_y: 0,
            shift_bits: 0,
            len_mantissa: 0,
            exp_bias: 0,
            dc_uniform: false,
            lp_uniform: false,
            hp_uniform: false,
            plane_qp: Qp::default(),
            tiles: vec![Qp::default(); tiles],
            mbw,
            mbh,
            dc: (0..nc).map(|c| vec![0; dw[c] * mbh * bh[c]]).collect(),
            dw,
            bw,
            bh,
            px: (0..nc).map(|c| vec![0; pw[c] * ph[c]]).collect(),
            pw,
            ph,
            pred: vec![[0; 7]; mbs * nc],
            dc_mode: vec![0; mbs],
            lp_index: vec![0; mbs],
            hp_index: vec![0; mbs],
            hp_mode: vec![2; mbs],
            hp_bits: vec![[0; 2]; mbs],
            hp_scale: vec![0; mbs * nc],
            cbphp: vec![0; mbs * nc],
            st: State::default(),
            trim: 0,
        }
    }

    /// How many bands the plane has (NumBands, Table 30).
    pub fn num_bands(&self) -> usize {
        4 - self.bands as usize
    }

    fn sub(&self) -> bool {
        self.fmt == YUV420 || self.fmt == YUV422
    }

    pub fn set_trim(&mut self, trim: u32) {
        self.trim = trim;
    }

    /// TILE_HEADER_DC (Table 41).
    pub fn tile_dc(&mut self, b: &mut Bits, tile: usize) -> Result<(), Error> {
        self.tiles[tile].dc = if self.dc_uniform { self.plane_qp.dc } else { read_qp(b, self.nc)? };
        Ok(())
    }

    /// TILE_HEADER_LOWPASS (Table 43), when the plane has LP.
    pub fn tile_lp(&mut self, b: &mut Bits, tile: usize) -> Result<(), Error> {
        if self.bands == DCONLY {
            return Ok(());
        }
        let t = &mut self.tiles[tile];
        t.use_dc = false;
        if self.lp_uniform {
            t.lp = self.plane_qp.lp.clone();
        } else if b.bit()? {
            t.use_dc = true;
            t.lp = vec![t.dc];
        } else {
            let n = b.u(4)? as usize + 1;
            t.lp = (0..n).map(|_| read_qp(b, self.nc)).collect::<Result<_, _>>()?;
        }
        Ok(())
    }

    /// TILE_HEADER_HIGHPASS (Table 45), when the plane has HP.
    pub fn tile_hp(&mut self, b: &mut Bits, tile: usize) -> Result<(), Error> {
        if self.bands == DCONLY || self.bands == NOHIGHPASS {
            return Ok(());
        }
        let t = &mut self.tiles[tile];
        t.use_lp = false;
        if self.hp_uniform {
            t.hp = self.plane_qp.hp.clone();
        } else if b.bit()? {
            t.use_lp = true;
            t.hp = t.lp.clone();
        } else {
            let n = b.u(4)? as usize + 1;
            t.hp = (0..n).map(|_| read_qp(b, self.nc)).collect::<Result<_, _>>()?;
        }
        Ok(())
    }

    /// LP_QP_INDEX of a macroblock, when it is coded.
    pub fn lp_qp_index(&mut self, b: &mut Bits, tile: usize, mb: usize) -> Result<(), Error> {
        let t = &self.tiles[tile];
        if self.bands == DCONLY {
            return Ok(());
        }
        self.lp_index[mb] = if t.lp.len() > 1 && !t.use_dc { qp_index(b, t.lp.len())? } else { 0 };
        Ok(())
    }

    /// HP_QP_INDEX of a macroblock (after its LP_QP_INDEX).
    pub fn hp_qp_index(&mut self, b: &mut Bits, tile: usize, mb: usize) -> Result<(), Error> {
        let t = &self.tiles[tile];
        if self.bands == DCONLY || self.bands == NOHIGHPASS {
            return Ok(());
        }
        self.hp_index[mb] = if t.hp.len() > 1 && !t.use_lp {
            qp_index(b, t.hp.len())?
        } else if t.use_lp {
            self.lp_index[mb]
        } else {
            0
        };
        if self.hp_index[mb] as usize >= t.hp.len() {
            return Err(Error::Bad("JPEG XR: a quantizer index past the tile's"));
        }
        Ok(())
    }

    fn edges(&self, shape: &Shape, tx: usize, ty: usize, mbx: usize, mby: usize) -> (bool, bool) {
        (mbx == shape.tile_x[tx], mby == shape.tile_y[ty])
    }

    // ---- DC (8.7.11, 9.5.1, 9.6.1, 9.8.1)

    /// MB_DC of macroblock (`mbx`, `mby`) in tile (`tx`, `ty`), and its DC coefficients decoded.
    pub fn mb_dc(&mut self, b: &mut Bits, shape: &Shape, tx: usize, ty: usize, mbx: usize, mby: usize) -> Result<(), Error> {
        let t = Tables::get();
        let (left, top) = self.edges(shape, tx, ty, mbx, mby);
        if left && top {
            self.st.abs_dc = [Adapt::one(); 2];
            self.st.model_dc = Model { state: [0; 2], bits: [8; 2] };
        }
        let mut lap = [0i32; 2];
        let mut dc = [0i32; 16];
        if matches!(self.fmt, YONLY | YUVK | NCOMPONENT) {
            for (n, d) in dc.iter_mut().enumerate().take(self.nc) {
                let abs = b.bit()?;
                let m = (n != 0) as usize;
                lap[m] += abs as i32;
                *d = self.decode_dc(b, self.st.model_dc.bits[m], false, abs)?;
            }
        } else {
            let v = b.vlc(&t.val_dc_yuv)?;
            for (n, mask) in [4, 2, 1].into_iter().enumerate() {
                let abs = v & mask != 0;
                let m = (n != 0) as usize;
                lap[m] += abs as i32;
                dc[n] = self.decode_dc(b, self.st.model_dc.bits[m], n != 0, abs)?;
            }
        }
        update_model(&mut self.st.model_dc, lap, Band::Dc, self.fmt, self.nc);
        if mbx + 1 == shape.tile_x[tx + 1] || (mbx - shape.tile_x[tx]).is_multiple_of(16) {
            for a in self.st.abs_dc.iter_mut() {
                a.adapt1();
            }
        }
        // DC prediction (Tables 128-130)
        let mb = mby * self.mbw + mbx;
        let nc = self.nc;
        let mode = if left && top {
            3
        } else if left {
            1
        } else if top {
            0
        } else {
            let p = |m: usize, c: usize| self.pred[m * nc + c][0] as i64;
            let (l, tp, tl) = (mb - 1, mb - self.mbw, mb - self.mbw - 1);
            let (mut hor, mut ver) = ((p(tl, 0) - p(l, 0)).abs(), (p(tl, 0) - p(tp, 0)).abs());
            if !matches!(self.fmt, YONLY | NCOMPONENT) {
                let scale = match self.fmt {
                    YUV420 => 8,
                    YUV422 => 4,
                    _ => 2,
                };
                hor = hor * scale + (p(tl, 1) - p(l, 1)).abs() + (p(tl, 2) - p(l, 2)).abs();
                ver = ver * scale + (p(tl, 1) - p(tp, 1)).abs() + (p(tl, 2) - p(tp, 2)).abs();
            }
            if hor * 4 < ver {
                1
            } else if ver * 4 < hor {
                0
            } else {
                2
            }
        };
        self.dc_mode[mb] = mode;
        let qp = self.tiles[tx + ty * (shape.tile_x.len() - 1)].dc;
        for c in 0..nc {
            let mut v = dc[c] as i64;
            if mode != 3 {
                let l = if mbx > 0 { self.pred[(mb - 1) * nc + c][0] as i64 } else { 0 };
                let tp = if mby > 0 { self.pred[(mb - self.mbw) * nc + c][0] as i64 } else { 0 };
                v += match mode {
                    0 => l,
                    1 => tp,
                    _ if c == 0 || !self.sub() => (tp + l) >> 1,
                    _ => (tp + l + 1) >> 1,
                };
            }
            let v = sat(v);
            self.pred[mb * nc + c][0] = v;
            let q = quant_map(qp[c], self.scaled, (c == 0) as u32);
            *self.coef(c, mbx, mby, 0) = sat(v as i64 * q);
        }
        Ok(())
    }

    /// DECODE_DC (Table 49).
    fn decode_dc(&mut self, b: &mut Bits, bits: i32, chroma: bool, abs: bool) -> Result<i32, Error> {
        let mut dc: i64 = if abs { self.abs_level(b, Band::Dc, chroma, false)? as i64 - 1 } else { 0 };
        if bits > 0 {
            dc = (dc << bits) | b.u(bits as u32)? as i64;
        }
        if dc != 0 && b.bit()? {
            dc = -dc;
        }
        Ok(sat(dc))
    }

    /// DECODE_ABS_LEVEL (Table 50).
    fn abs_level(&mut self, b: &mut Bits, band: Band, chroma: bool, ctx: bool) -> Result<i32, Error> {
        let a = match band {
            Band::Dc => &mut self.st.abs_dc[chroma as usize],
            Band::Lp => &mut self.st.abs_lp[ctx as usize],
            Band::Hp => &mut self.st.abs_hp[ctx as usize],
        };
        let idx = b.vlc(&Tables::get().abs_level[a.table])?;
        a.disc1 += ABS_LEVEL_DELTA[idx];
        if idx < 6 {
            const REMAP: [i32; 6] = [2, 3, 4, 6, 10, 14];
            const FIXED: [u32; 6] = [0, 0, 1, 2, 2, 2];
            Ok(REMAP[idx] + b.u(FIXED[idx])? as i32)
        } else {
            let mut fixed = b.u(4)? + 4;
            if fixed == 19 {
                fixed += b.u(2)?;
                if fixed == 22 {
                    fixed += b.u(3)?;
                }
            }
            if fixed > 29 {
                return Err(Error::Bad("JPEG XR: a level too long"));
            }
            Ok(2 + (1 << fixed) + b.u(fixed)? as i32)
        }
    }

    /// The `j`-th DC/LP coefficient of a macroblock's component `c`.
    fn coef(&mut self, c: usize, mbx: usize, mby: usize, j: usize) -> &mut i32 {
        let (bw, bh) = (self.bw[c], self.bh[c]);
        &mut self.dc[c][(mby * bh + j / bw) * self.dw[c] + mbx * bw + j % bw]
    }

    // ---- LP (8.7.16, 9.5.2, 9.6.2, 9.8.2)

    /// MB_LP of a macroblock (after its MB_DC), and its LP coefficients decoded.
    pub fn mb_lp(&mut self, b: &mut Bits, shape: &Shape, tx: usize, ty: usize, mbx: usize, mby: usize) -> Result<(), Error> {
        let t = Tables::get();
        let (left, top) = self.edges(shape, tx, ty, mbx, mby);
        if left && top {
            self.st.count_zero = 1;
            self.st.count_max = 1;
            self.st.first_lp = [Adapt::two(); 2];
            self.st.ind_lp = [[Adapt::two(); 2]; 2];
            self.st.abs_lp = [Adapt::one(); 2];
            self.st.lp_order = SCAN_ORDER0;
            self.st.model_lp = Model { state: [0; 2], bits: [4; 2] };
        }
        if (mbx - shape.tile_x[tx]).is_multiple_of(16) {
            self.st.lp_totals = SCAN_TOTALS;
        }
        let mut lap = [0i32; 2];
        let full = if self.sub() { 2 } else { self.nc };
        let cbp = if matches!(self.fmt, YUV420 | YUV422 | YUV444) {
            let max = full as i32 * 4 - 5;
            let v = if self.st.count_zero <= 0 || self.st.count_max < 0 {
                let v = b.vlc(if self.fmt == YUV444 { &t.cbplp_444 } else { &t.cbplp_42x })? as i32;
                if self.st.count_max < self.st.count_zero {
                    max - v
                } else {
                    v
                }
            } else {
                b.u(full as u32)? as i32
            };
            self.st.count_zero = (self.st.count_zero + 1 - 4 * (v == 0) as i32).clamp(-8, 7);
            self.st.count_max = (self.st.count_max + 1 - 4 * (v == max) as i32).clamp(-8, 7);
            v as u32
        } else {
            let mut v = 0;
            for n in 0..self.nc {
                v |= (b.u(1)?) << n;
            }
            v
        };
        let mut input = [[0i32; 16]; 16];
        for n in 0..full {
            let index = (n != 0) as usize;
            let mut count = 0;
            if (cbp >> n) & 1 == 1 {
                let loc = match (self.fmt, n) {
                    (YUV420, 1) => 10,
                    (YUV422, 1) => 2,
                    _ => 1,
                };
                let mut rl = [0i32; 32];
                count = self.decode_block(b, n != 0, Band::Lp, loc, &mut rl)?;
                if self.sub() && n > 0 {
                    let mut temp = [0i32; 14];
                    let chr = if self.fmt == YUV422 { 14 } else { 6 };
                    let mut i = 0usize;
                    for k in 0..count {
                        i += rl[k * 2] as usize;
                        if i >= chr {
                            return Err(Error::Bad("JPEG XR: a chroma LP coefficient past the block"));
                        }
                        temp[i] = rl[k * 2 + 1];
                        i += 1;
                    }
                    const REMAP: [usize; 7] = [4, 1, 2, 3, 5, 6, 7];
                    let off = (self.fmt == YUV420) as usize;
                    for (k, &v) in temp.iter().enumerate().take(chr) {
                        let r = REMAP[(k >> 1) + off];
                        let j = if self.fmt == YUV420 { TRANSPOSE420[r] } else { TRANSPOSE422[r] };
                        input[(k & 1) + 1][j] = v;
                    }
                } else {
                    let mut i = 1usize;
                    for k in 0..count {
                        i += rl[k * 2] as usize;
                        if i > 15 {
                            return Err(Error::Bad("JPEG XR: an LP coefficient past the block"));
                        }
                        // AdaptiveLPScan (Table 113)
                        let st = &mut self.st;
                        input[n][st.lp_order[i]] = rl[k * 2 + 1];
                        st.lp_totals[i] += 1;
                        if i > 1 && st.lp_totals[i] > st.lp_totals[i - 1] {
                            st.lp_totals.swap(i, i - 1);
                            st.lp_order.swap(i, i - 1);
                        }
                        i += 1;
                    }
                }
            }
            let bits = self.st.model_lp.bits[index];
            lap[index] += count as i32;
            if bits > 0 {
                if self.fmt == YUV420 && n > 0 {
                    for &k in &TRANSPOSE420[1..] {
                        for c in [1, 2] {
                            input[c][k] = refine(b, input[c][k], bits)?;
                        }
                    }
                } else if self.fmt == YUV422 && n > 0 {
                    for &k in &TRANSPOSE422[1..] {
                        for c in [1, 2] {
                            input[c][k] = refine(b, input[c][k], bits)?;
                        }
                    }
                } else {
                    for &k in &TRANSPOSE444[1..] {
                        input[n][k] = refine(b, input[n][k], bits)?;
                    }
                }
            }
        }
        update_model(&mut self.st.model_lp, lap, Band::Lp, self.fmt, self.nc);
        if mbx + 1 == shape.tile_x[tx + 1] || (mbx - shape.tile_x[tx]).is_multiple_of(16) {
            let st = &mut self.st;
            for a in st.first_lp.iter_mut() {
                a.adapt2(4);
            }
            for a in st.ind_lp.iter_mut().flatten() {
                a.adapt2(3);
            }
            for a in st.abs_lp.iter_mut() {
                a.adapt1();
            }
        }
        self.lp_decode(shape, tx, ty, mbx, mby, &input);
        Ok(())
    }

    /// LP prediction and dequantization (Tables 131-134, 147).
    fn lp_decode(&mut self, shape: &Shape, tx: usize, ty: usize, mbx: usize, mby: usize, input: &[[i32; 16]; 16]) {
        let mb = mby * self.mbw + mbx;
        let nc = self.nc;
        let dc_mode = self.dc_mode[mb];
        let lp_mode = if dc_mode == 0 && self.lp_index[mb] == self.lp_index[mb - 1] {
            0
        } else if dc_mode == 1 && self.lp_index[mb] == self.lp_index[mb - self.mbw] {
            1
        } else {
            2
        };
        let tile = &self.tiles[tx + ty * (shape.tile_x.len() - 1)];
        let qps = tile.lp.get(self.lp_index[mb] as usize).copied().unwrap_or([0; 16]);
        let mut lp = [[0i32; 16]; 16];
        for c in 0..nc {
            let mut v: [i64; 16] = std::array::from_fn(|j| input[c][j] as i64);
            let l = if mbx > 0 { self.pred[(mb - 1) * nc + c] } else { [0; 7] };
            let t = if mby > 0 { self.pred[(mb - self.mbw) * nc + c] } else { [0; 7] };
            let (l, t) = (l.map(|x| x as i64), t.map(|x| x as i64));
            let n = if c > 0 && self.fmt == YUV420 {
                match lp_mode {
                    0 => v[2] += l[2],
                    1 => v[1] += t[1],
                    _ => {}
                }
                4
            } else if c > 0 && self.fmt == YUV422 {
                match lp_mode {
                    0 => {
                        v[4] += l[4];
                        v[2] += l[2];
                        v[6] += l[6];
                    }
                    1 => {
                        v[4] += t[4];
                        v[1] += t[5];
                        v[5] += v[1];
                    }
                    _ if dc_mode == 1 => v[5] += v[1],
                    _ => {}
                }
                8
            } else {
                match lp_mode {
                    0 => {
                        v[4] += l[4];
                        v[8] += l[5];
                        v[12] += l[6];
                    }
                    1 => {
                        v[1] += t[1];
                        v[2] += t[2];
                        v[3] += t[3];
                    }
                    _ => {}
                }
                16
            };
            let v = v.map(sat);
            let p = &mut self.pred[mb * nc + c];
            if n == 16 {
                p[1..5].copy_from_slice(&v[1..5]);
                p[5] = v[8];
                p[6] = v[12];
            } else if n == 4 {
                p[1] = v[1];
                p[2] = v[2];
            } else {
                p[1] = v[1];
                p[2] = v[2];
                p[4] = v[4];
                p[5] = v[5];
                p[6] = v[6];
            }
            lp[c] = v;
            let q = quant_map(qps[c], self.scaled, (c == 0) as u32);
            for (j, &x) in v.iter().enumerate().take(n).skip(1) {
                *self.coef(c, mbx, mby, j) = sat(x as i64 * q);
            }
        }
        self.hp_mode[mb] = self.hp_pred_mode(&lp[..nc]);
    }

    /// DECODE_BLOCK (Table 72): `rl` gets (run, level) pairs; the count comes back.
    fn decode_block(&mut self, b: &mut Bits, chroma: bool, band: Band, mut loc: usize, rl: &mut [i32; 32]) -> Result<usize, Error> {
        let t = Tables::get();
        let ch = chroma as usize;
        let first = {
            let a = if band == Band::Lp { &mut self.st.first_lp[ch] } else { &mut self.st.first_hp[ch] };
            let v = b.vlc(&t.first_index[a.table])?;
            a.disc1 += FIRST_INDEX_DELTA[a.delta][v];
            a.disc2 += FIRST_INDEX_DELTA[a.delta2][v];
            v
        };
        let sign = b.bit()?;
        let sr = first & 1;
        let mut srn = first >> 2;
        let mut ctx = sr & srn;
        let mut level = if first & 2 != 0 { self.abs_level(b, band, chroma, ctx != 0)? } else { 1 };
        rl[1] = if sign { -level } else { level };
        rl[0] = if sr == 0 { run(b, 15 - loc as i32)? } else { 0 };
        loc += rl[0] as usize + 1;
        let mut n = 1;
        while srn != 0 {
            if n >= 16 || loc > 16 {
                return Err(Error::Bad("JPEG XR: more coefficients than a block has"));
            }
            let r = if srn & 1 == 0 { run(b, 15 - loc as i32)? } else { 0 };
            rl[n * 2] = r;
            loc += r as usize + 1;
            let idx = if loc < 15 {
                let a = if band == Band::Lp { &mut self.st.ind_lp[ch][ctx] } else { &mut self.st.ind_hp[ch][ctx] };
                let v = b.vlc(&t.index_a[a.table])?;
                a.disc1 += INDEX1_DELTA[a.delta][v];
                a.disc2 += INDEX1_DELTA[a.delta2][v];
                v
            } else if loc == 15 {
                b.vlc(&t.index_b)?
            } else if loc == 16 {
                b.u(1)? as usize
            } else {
                return Err(Error::Bad("JPEG XR: a run past the block"));
            };
            srn = idx >> 1;
            ctx &= srn;
            let sign = b.bit()?;
            level = if idx & 1 != 0 { self.abs_level(b, band, chroma, ctx != 0)? } else { 1 };
            rl[n * 2 + 1] = if sign { -level } else { level };
            n += 1;
        }
        Ok(n)
    }

    // ---- CBPHP and HP (8.7.17-8.7.19, 9.5.3-9.8.3)

    /// MB_CBPHP (Table 57) with its prediction (Tables 65-68).
    pub fn mb_cbphp(&mut self, b: &mut Bits, shape: &Shape, tx: usize, ty: usize, mbx: usize, mby: usize) -> Result<(), Error> {
        const FLC: [u32; 6] = [0, 2, 1, 2, 2, 0];
        const OFF: [usize; 6] = [0, 4, 2, 8, 12, 1];
        const OUT: [u32; 16] = [0, 15, 3, 12, 1, 2, 4, 8, 5, 6, 9, 10, 7, 11, 13, 14];
        let t = Tables::get();
        let (left, top) = self.edges(shape, tx, ty, mbx, mby);
        if left && top {
            self.st.num_cbphp = Adapt::one();
            self.st.num_blk = Adapt::one();
        }
        let mono = matches!(self.fmt, YONLY | YUVK | NCOMPONENT);
        let comps = if matches!(self.fmt, YUVK | NCOMPONENT) { self.nc } else { 1 };
        let mut diff = [0u32; 16];
        for i in 0..comps {
            let v = b.vlc(&t.num_cbphp[self.st.num_cbphp.table])?;
            self.st.num_cbphp.disc1 += NUM_CBPHP_DELTA[v];
            let cbphp = refine_cbphp(b, v as u32)?;
            for block in 0..4 {
                if cbphp & (1 << block) == 0 {
                    continue;
                }
                let v = if mono {
                    let v = b.vlc(&t.num_blk_mono[self.st.num_blk.table])?;
                    self.st.num_blk.disc1 += NUM_CBPHP_DELTA[v];
                    v
                } else {
                    let v = b.vlc(&t.num_blk_yuv[self.st.num_blk.table])?;
                    self.st.num_blk.disc1 += NUM_BLK_YUV_DELTA[v];
                    v
                };
                let mut val = v + 1;
                let mut blk = 0u32;
                if val >= 6 {
                    let chr = b.vlc(&t.chr)? as u32;
                    blk = 0x10 * (chr + 1);
                    if val >= 9 {
                        val += b.vlc(&t.chr)?;
                    }
                    val -= 6;
                }
                let mut code = OFF[val];
                if FLC[val] > 0 {
                    code += b.u(FLC[val])? as usize;
                }
                blk += OUT[code];
                match self.fmt {
                    YUV444 => {
                        diff[0] |= (blk & 0xF) << (block * 4);
                        for k in 0..2 {
                            if (blk >> (k + 4)) & 1 == 1 {
                                let n = b.vlc(&t.num_ch_blk)? as u32;
                                diff[k + 1] |= refine_cbphp(b, n + 1)? << (block * 4);
                            }
                        }
                    }
                    YUV422 => {
                        diff[0] |= (blk & 0xF) << (block * 4);
                        const SHIFT: [u32; 4] = [0, 1, 4, 5];
                        for k in 0..2 {
                            if (blk >> (k + 4)) & 1 == 1 {
                                let v = b.vlc(&t.chr)?;
                                diff[k + 1] |= SHIFT[v + 1] << ((block & 1) | (block & 2) << 1);
                            }
                        }
                    }
                    YUV420 => {
                        diff[0] |= (blk & 0xF) << (block * 4);
                        diff[1] |= ((blk >> 4) & 1) << block;
                        diff[2] |= ((blk >> 5) & 1) << block;
                    }
                    _ => diff[i] |= blk << (block * 4),
                }
            }
        }
        // PredCBPHP (Tables 65-68)
        if left && top {
            self.st.cb_state = [0; 2];
            self.st.cb_ones = [-4; 2];
            self.st.cb_zeros = [4; 2];
        }
        let mb = mby * self.mbw + mbx;
        let nc = self.nc;
        let near = |s: &Plane, c: usize, left_bit: u32, top_bit: u32| -> u32 {
            if left {
                if top {
                    1
                } else {
                    (s.cbphp[(mb - s.mbw) * nc + c] >> top_bit) & 1
                }
            } else {
                (s.cbphp[(mb - 1) * nc + c] >> left_bit) & 1
            }
        };
        let full = if self.sub() { 1 } else { nc };
        for c in 0..full {
            let c1 = (c > 0) as usize;
            let mut v = diff[c];
            if self.st.cb_state[c1] == 0 {
                v ^= near(self, c, 5, 10);
                v ^= 0x02 & (v << 1);
                v ^= 0x10 & (v << 3);
                v ^= 0x20 & (v << 1);
                v ^= (v & 0x33) << 2;
                v ^= (v & 0xCC) << 6;
                v ^= (v & 0x3300) << 2;
            } else if self.st.cb_state[c1] == 2 {
                v ^= 0xFFFF;
            }
            self.update_cbphp_model(c1, v.count_ones() as i32);
            self.cbphp[mb * nc + c] = v;
        }
        if self.sub() {
            for c in [1, 2] {
                let mut v = diff[c];
                if self.st.cb_state[1] == 0 {
                    if self.fmt == YUV422 {
                        v ^= near(self, c, 1, 6);
                        v ^= (v & 0x01) << 1;
                        v ^= (v & 0x03) << 2;
                        v ^= (v & 0x0C) << 2;
                        v ^= (v & 0x30) << 2;
                    } else {
                        v ^= near(self, c, 1, 2);
                        v ^= 0x02 & (v << 1);
                        v ^= (v & 0x3) << 2;
                    }
                } else if self.st.cb_state[1] == 2 {
                    v ^= if self.fmt == YUV422 { 0xFF } else { 0x0F };
                }
                let ones = v.count_ones() as i32 * if self.fmt == YUV422 { 2 } else { 4 };
                self.update_cbphp_model(1, ones);
                self.cbphp[mb * nc + c] = v;
            }
        }
        Ok(())
    }

    /// UpdateCBPHPModel (Table 106).
    fn update_cbphp_model(&mut self, i: usize, n: i32) {
        let st = &mut self.st;
        st.cb_ones[i] = (st.cb_ones[i] + n - 3).clamp(-16, 15);
        st.cb_zeros[i] = (st.cb_zeros[i] + 16 - n - 3).clamp(-16, 15);
        st.cb_state[i] = if st.cb_ones[i] < 0 {
            if st.cb_ones[i] < st.cb_zeros[i] {
                1
            } else {
                2
            }
        } else if st.cb_zeros[i] < 0 {
            2
        } else {
            0
        };
    }

    /// The HP blocks of component `c` of a macroblock: (count, blocks across).
    fn hp_blocks(&self, c: usize) -> (usize, usize) {
        match (c > 0, self.fmt) {
            (true, YUV420) => (4, 2),
            (true, YUV422) => (8, 2),
            _ => (16, 4),
        }
    }

    /// Where coefficient `k` of HP block `blk` of component `c` of a macroblock is in `px`.
    fn hp_at(&self, c: usize, mbx: usize, mby: usize, blk: usize, k: usize) -> usize {
        let across = self.hp_blocks(c).1;
        let x = mbx * 4 * self.bw[c] + 4 * (blk % across) + k % 4;
        let y = mby * 4 * self.bh[c] + 4 * (blk / across) + k / 4;
        y * self.pw[c] + x
    }

    /// MB_HP (Table 69), with the flexbits too when `flex` (MB_HP_FLEX, Table 70).
    #[allow(clippy::too_many_arguments)] // the macroblock's place, as MB_DC and MB_LP take it, and the mode
    pub fn mb_hp(&mut self, b: &mut Bits, shape: &Shape, tx: usize, ty: usize, mbx: usize, mby: usize, flex: bool) -> Result<(), Error> {
        let (left, top) = self.edges(shape, tx, ty, mbx, mby);
        if left && top {
            self.st.first_hp = [Adapt::two(); 2];
            self.st.ind_hp = [[Adapt::two(); 2]; 2];
            self.st.abs_hp = [Adapt::one(); 2];
            self.st.hor_order = SCAN_ORDER0;
            self.st.ver_order = SCAN_ORDER1;
            self.st.model_hp = Model { state: [0; 2], bits: [0; 2] };
        }
        if (mbx - shape.tile_x[tx]).is_multiple_of(16) {
            self.st.hor_totals = SCAN_TOTALS;
            self.st.ver_totals = SCAN_TOTALS;
        }
        let mb = mby * self.mbw + mbx;
        let mode = self.hp_mode[mb];
        let tile = &self.tiles[tx + ty * (shape.tile_x.len() - 1)];
        let qps = tile.hp.get(self.hp_index[mb] as usize).copied().unwrap_or([0; 16]);
        for c in 0..self.nc {
            self.hp_scale[mb * self.nc + c] = sat(quant_map(qps[c], self.scaled, 1));
        }
        let mut lap = [0i32; 2];
        for c in 0..self.nc {
            let chroma = c > 0;
            let bits = self.st.model_hp.bits[chroma as usize];
            let (blocks, _) = self.hp_blocks(c);
            let mut cbp = self.cbphp[mb * self.nc + c];
            for blk in (0..blocks).map(|i| if blocks == 16 { HIER[i] } else { i }) {
                for k in 1..16 {
                    let at = self.hp_at(c, mbx, mby, blk, k);
                    self.px[c][at] = 0;
                }
                let mut count = 0;
                if cbp & 1 == 1 {
                    let mut rl = [0i32; 32];
                    count = self.decode_block(b, chroma, Band::Hp, 1, &mut rl)?;
                    let mut k = 1usize;
                    for n in 0..count {
                        k += rl[n * 2] as usize;
                        if k > 15 {
                            return Err(Error::Bad("JPEG XR: an HP coefficient past the block"));
                        }
                        // AdaptiveHPScan (Table 114)
                        let st = &mut self.st;
                        let (order, totals) = if mode == 1 { (&mut st.ver_order, &mut st.ver_totals) } else { (&mut st.hor_order, &mut st.hor_totals) };
                        let pos = order[k];
                        totals[k] += 1;
                        if k > 1 && totals[k] > totals[k - 1] {
                            totals.swap(k, k - 1);
                            order.swap(k, k - 1);
                        }
                        let at = self.hp_at(c, mbx, mby, blk, pos);
                        self.px[c][at] = rl[n * 2 + 1];
                        k += 1;
                    }
                }
                if flex {
                    self.block_flex(b, c, mbx, mby, blk, bits)?;
                }
                lap[chroma as usize] += count as i32;
                cbp >>= 1;
            }
        }
        self.hp_bits[mb] = [self.st.model_hp.bits[0].clamp(0, 15) as u8, self.st.model_hp.bits[1].clamp(0, 15) as u8];
        update_model(&mut self.st.model_hp, lap, Band::Hp, self.fmt, self.nc);
        if mbx + 1 == shape.tile_x[tx + 1] || (mbx - shape.tile_x[tx]).is_multiple_of(16) {
            let st = &mut self.st;
            for a in st.first_hp.iter_mut() {
                a.adapt2(4);
            }
            for a in st.ind_hp.iter_mut().flatten() {
                a.adapt2(3);
            }
            for a in st.abs_hp.iter_mut() {
                a.adapt1();
            }
            st.num_cbphp.adapt1();
            st.num_blk.adapt1();
        }
        Ok(())
    }

    /// MB_FLEXBITS (Table 83), in a frequency-ordered file.
    pub fn mb_flex(&mut self, b: &mut Bits, mbx: usize, mby: usize) -> Result<(), Error> {
        let mb = mby * self.mbw + mbx;
        for c in 0..self.nc {
            let bits = self.hp_bits[mb][(c > 0) as usize] as i32;
            let (blocks, _) = self.hp_blocks(c);
            for blk in (0..blocks).map(|i| if blocks == 16 { HIER[i] } else { i }) {
                self.block_flex(b, c, mbx, mby, blk, bits)?;
            }
        }
        Ok(())
    }

    /// BLOCK_FLEXBITS (Table 84) with the HP remap (Table 126): each coefficient its VLC part
    /// shifted up by the model's bits, plus its flexbits.
    fn block_flex(&mut self, b: &mut Bits, c: usize, mbx: usize, mby: usize, blk: usize, bits: i32) -> Result<(), Error> {
        let left = if self.bands == ALL { (bits - self.trim as i32).max(0) as u32 } else { 0 };
        for &k in &TRANSPOSE444[1..] {
            let at = self.hp_at(c, mbx, mby, blk, k);
            let vlc = self.px[c][at] as i64;
            let mut flex = 0i64;
            if left > 0 {
                let r = b.u(left)? as i64;
                // the coefficient's sign, or its own sign bit when the VLC part is 0 (DECODE_FLEX)
                let negative = vlc < 0 || (vlc == 0 && r != 0 && b.bit()?);
                flex = if negative { -r } else { r };
                flex <<= self.trim;
            }
            self.px[c][at] = sat((vlc << bits) + flex);
        }
        Ok(())
    }

    /// CalcHPPredMode (Table 135), from the macroblock's LP coefficients after prediction and
    /// before dequantization: Windows' codec decides so, though the spec's text names the
    /// dequantized ones (a mix of luma and chroma with different quantizers decides otherwise now
    /// and then; tests/jxr.rs w_freq.jxr has such a macroblock).
    fn hp_pred_mode(&self, lp: &[[i32; 16]]) -> u8 {
        let a = |c: usize, j: usize| (lp[c][j] as i64).abs();
        let mut hor = a(0, 1) + a(0, 2) + a(0, 3);
        let mut ver = a(0, 4) + a(0, 8) + a(0, 12);
        if !matches!(self.fmt, YONLY | NCOMPONENT) {
            for c in [1, 2] {
                hor += a(c, 1);
                match self.fmt {
                    YUV420 => ver += a(c, 2),
                    YUV422 => {
                        ver += a(c, 2) + a(c, 6);
                        hor += a(c, 5);
                    }
                    _ => ver += a(c, 4),
                }
            }
        }
        if hor * 4 < ver {
            0
        } else if ver * 4 < hor {
            1
        } else {
            2
        }
    }

    /// After all the packets: the HP coefficients of a file without flexbits shifted up, then
    /// every macroblock's dequantized (Table 148) and predicted (Table 136).
    pub fn finish_hp(&mut self, flex_done: bool) {
        if self.bands == DCONLY || self.bands == NOHIGHPASS {
            return;
        }
        for mby in 0..self.mbh {
            for mbx in 0..self.mbw {
                let mb = mby * self.mbw + mbx;
                for c in 0..self.nc {
                    let (blocks, across) = self.hp_blocks(c);
                    let scale = self.hp_scale[mb * self.nc + c] as i64;
                    let shift = if flex_done { 0 } else { self.hp_bits[mb][(c > 0) as usize] as u32 };
                    for blk in 0..blocks {
                        for k in 1..16 {
                            let at = self.hp_at(c, mbx, mby, blk, k);
                            self.px[c][at] = sat(((self.px[c][at] as i64) << shift) * scale);
                        }
                    }
                    let mode = self.hp_mode[mb];
                    for blk in 0..blocks {
                        let (bx, by) = (blk % across, blk / across);
                        let (from, ks) = match mode {
                            0 if bx > 0 => (blk - 1, [4, 8, 12]),
                            1 if by > 0 => (blk - across, [1, 2, 3]),
                            _ => continue,
                        };
                        for k in ks {
                            let src = self.px[c][self.hp_at(c, mbx, mby, from, k)] as i64;
                            let at = self.hp_at(c, mbx, mby, blk, k);
                            self.px[c][at] = sat(self.px[c][at] as i64 + src);
                        }
                    }
                }
            }
        }
    }

    // ---- reconstruction (9.9)

    /// The two levels of inverse transform and overlap filtering (Table 150): `px` becomes the
    /// plane's samples.
    pub fn reconstruct(&mut self, shape: &Shape) {
        for c in 0..self.nc {
            let (bw, bh) = (self.bw[c], self.bh[c]);
            // first level (Table 151)
            for mby in 0..self.mbh {
                for mbx in 0..self.mbw {
                    let n = bw * bh;
                    let mut v = [0i64; 16];
                    for (j, x) in v.iter_mut().enumerate().take(n) {
                        *x = *self.coef(c, mbx, mby, j) as i64;
                    }
                    if n == 16 {
                        recon::ict4x4(&mut v);
                    } else {
                        if n == 8 {
                            let mut a = [v[0], v[4]];
                            recon::t2pt(&mut a);
                            [v[0], v[4]] = a;
                        }
                        let mut a = [v[0], v[1], v[2], v[3]];
                        t2x2h0(&mut a);
                        [v[0], v[1], v[2], v[3]] = a;
                        v.swap(1, 2);
                        if n == 8 {
                            let mut a = [v[4], v[6], v[5], v[7]];
                            t2x2h0(&mut a);
                            [v[4], v[6], v[5], v[7]] = a;
                            v.swap(5, 6);
                        }
                    }
                    for (j, &x) in v.iter().enumerate().take(n) {
                        let x = if c > 0 && self.scaled { x * 2 } else { x };
                        *self.coef(c, mbx, mby, j) = x as i32;
                    }
                }
            }
            let (mbw, mbh) = (self.mbw, self.mbh);
            let regions = |sx: usize, sy: usize| -> Vec<Region> {
                if shape.hard {
                    let mut r = Vec::new();
                    for ty in 0..shape.tile_y.len() - 1 {
                        for tx in 0..shape.tile_x.len() - 1 {
                            r.push(Region { x0: shape.tile_x[tx] * sx, x1: shape.tile_x[tx + 1] * sx, y0: shape.tile_y[ty] * sy, y1: shape.tile_y[ty + 1] * sy });
                        }
                    }
                    r
                } else {
                    vec![Region { x0: 0, x1: mbw * sx, y0: 0, y1: mbh * sy }]
                }
            };
            if shape.overlap == 2 {
                let rs = regions(bw, bh);
                let mut g = Grid { v: &mut self.dc[c], w: self.dw[c] };
                for r in rs {
                    if bw == 4 && bh == 4 {
                        recon::overlap4(&mut g, r);
                    } else {
                        recon::overlap2(&mut g, r);
                    }
                }
            }
            // second level (Tables 157-159)
            let (dw, pw) = (self.dw[c], self.pw[c]);
            for (i, &v) in self.dc[c].iter().enumerate() {
                self.px[c][(i / dw) * 4 * pw + (i % dw) * 4] = v;
            }
            // the DC and LP coefficients are in the samples now: their memory goes back
            self.dc[c] = Vec::new();
            let mut g = Grid { v: &mut self.px[c], w: pw };
            for y in (0..self.ph[c]).step_by(4) {
                for x in (0..pw).step_by(4) {
                    g.ict(x, y);
                }
            }
            if shape.overlap != 0 {
                for r in regions(4 * bw, 4 * bh) {
                    recon::overlap4(&mut g, r);
                }
            }
        }
    }
}

fn t2x2h0(c: &mut [i64; 4]) {
    c[0] += c[3];
    c[1] -= c[2];
    let t1 = (c[0] - c[1]) >> 1;
    let t2 = c[2];
    c[2] = t1 - c[3];
    c[3] = t1 - t2;
    c[0] -= c[3];
    c[1] += c[2];
}

/// DC_QP / one set of LP_QP or HP_QP (Tables 32-35): a quantizer for each component.
fn read_qp(b: &mut Bits, nc: usize) -> Result<[u8; 16], Error> {
    let mode = if nc == 1 { 0 } else { b.u(2)? };
    let mut q = [0u8; 16];
    match mode {
        0 => q = [b.u(8)? as u8; 16],
        1 => {
            q = [b.u(8)? as u8; 16];
            let chroma = b.u(8)? as u8;
            q[1..].fill(chroma);
        }
        2 => {
            for v in q.iter_mut().take(nc) {
                *v = b.u(8)? as u8;
            }
        }
        _ => return Err(Error::Bad("JPEG XR: a COMPONENT_MODE not in the spec")),
    }
    Ok(q)
}

/// DECODE_QP_INDEX (Table 47).
fn qp_index(b: &mut Bits, n: usize) -> Result<u8, Error> {
    const BITS: [u32; 17] = [0, 0, 1, 1, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4];
    if !b.bit()? {
        return Ok(0);
    }
    Ok(b.u(BITS[n.min(16)])? as u8 + 1)
}

/// DECODE_RUN (Table 73).
fn run(b: &mut Bits, max: i32) -> Result<i32, Error> {
    const REMAP: [i32; 15] = [1, 2, 3, 5, 7, 1, 2, 3, 5, 7, 1, 2, 3, 4, 5];
    const BIN: [i32; 15] = [-1, -1, -1, -1, 2, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0];
    const FIXED: [u32; 15] = [0, 0, 1, 1, 3, 0, 0, 1, 1, 2, 0, 0, 0, 0, 1];
    let t = Tables::get();
    if !(1..=14).contains(&max) {
        return Err(Error::Bad("JPEG XR: a run where none can be"));
    }
    if max < 5 {
        return Ok(if max == 1 { 1 } else { b.vlc(&t.run_value[max as usize - 2])? as i32 + 1 });
    }
    let idx = (b.vlc(&t.run_index)? as i32 + 5 * BIN[max as usize]) as usize;
    let r = REMAP[idx] + b.u(FIXED[idx])? as i32;
    if r > max {
        return Err(Error::Bad("JPEG XR: a run past the block"));
    }
    Ok(r)
}

/// REFINE_LP (Table 54).
fn refine(b: &mut Bits, c: i32, bits: i32) -> Result<i32, Error> {
    let r = b.u(bits as u32)? as i64;
    let c = c as i64;
    Ok(sat(if c > 0 {
        (c << bits) + r
    } else if c < 0 {
        (c << bits) - r
    } else if r != 0 && b.bit()? {
        -r
    } else {
        r
    }))
}

/// REFINE_CBPHP (Table 58).
fn refine_cbphp(b: &mut Bits, n: u32) -> Result<u32, Error> {
    Ok(match n {
        1 => 1 << b.u(2)?,
        2 => REF_CBPHP1_VALUE[b.vlc(&Tables::get().ref_cbphp1)?],
        3 => 0xF ^ (1 << b.u(2)?),
        4 => 0xF,
        _ => 0,
    })
}

/// UpdateModelMB (Table 116).
fn update_model(m: &mut Model, mut lap: [i32; 2], band: Band, fmt: u8, nc: usize) {
    const WEIGHT0: [i32; 3] = [240, 12, 1];
    const WEIGHT1: [[i32; 16]; 3] = [
        [0, 240, 120, 80, 60, 48, 40, 34, 30, 27, 24, 22, 20, 18, 17, 16],
        [0, 12, 6, 4, 3, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1],
        [0, 16, 8, 5, 4, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1, 1],
    ];
    const WEIGHT2: [i32; 6] = [120, 37, 2, 120, 18, 1];
    let band = band as usize;
    lap[0] *= WEIGHT0[band];
    match fmt {
        YUV420 => lap[1] *= WEIGHT2[band],
        YUV422 => lap[1] *= WEIGHT2[3 + band],
        _ => {
            lap[1] *= WEIGHT1[band][(nc - 1).min(15)];
            if band == 2 {
                lap[1] >>= 4;
            }
        }
    }
    let models = if fmt == YONLY { 1 } else { 2 };
    for j in 0..models {
        let mut ms = m.state[j];
        let mut delta = (lap[j] - 70) >> 2;
        if delta <= -8 {
            delta = (delta + 4).max(-16);
            ms += delta;
            if ms < -8 {
                if m.bits[j] == 0 {
                    ms = -8;
                } else {
                    ms = 0;
                    m.bits[j] -= 1;
                }
            }
        } else if delta >= 8 {
            delta = (delta - 4).min(15);
            ms += delta;
            if ms > 8 {
                if m.bits[j] >= 15 {
                    m.bits[j] = 15;
                    ms = 8;
                } else {
                    ms = 0;
                    m.bits[j] += 1;
                }
            }
        }
        m.state[j] = ms;
    }
}
