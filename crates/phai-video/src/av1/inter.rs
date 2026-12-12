//! Inter prediction (7.11.3): each reference's prediction by the motion vector (scaled when the
//! reference's size differs, 7.11.3.3-4) or by a warp (local or global, 7.11.3.5-8), then the
//! two blended (average, distance weights, wedge, difference or inter-intra masks,
//! 7.11.3.11-15), and overlapped motion compensation (7.11.3.9-10).

use super::consts::*;
use super::header::FrameHeader;
use super::tables::*;
use super::tile::TileDecoder;
use super::Error;
use std::sync::OnceLock;

#[inline]
fn round2(x: i64, n: u32) -> i64 {
    if n == 0 {
        x
    } else {
        (x + (1 << (n - 1))) >> n
    }
}

#[inline]
fn round2signed(x: i64, n: u32) -> i64 {
    if x >= 0 {
        round2(x, n)
    } else {
        -round2(-x, n)
    }
}

/// The resolve divisor process (7.11.3.7): (divShift, divFactor).
fn resolve_divisor(d: i64) -> (u32, i64) {
    let a = d.unsigned_abs();
    let n = 63 - a.leading_zeros();
    let e = (a - (1u64 << n)) as i64;
    let f = if n > DIV_LUT_BITS { round2(e, n - DIV_LUT_BITS) } else { e << (DIV_LUT_BITS - n) };
    let factor = DIV_LUT[f.clamp(0, DIV_LUT_NUM as i64 - 1) as usize] as i64;
    (n + DIV_LUT_PREC_BITS, if d < 0 { -factor } else { factor })
}

/// The setup shear process (7.11.3.6): (warpValid, alpha, beta, gamma, delta).
pub fn setup_shear(p: &[i32; 6]) -> (bool, i32, i32, i32, i32) {
    let alpha0 = (p[2] as i64 - (1 << WARPEDMODEL_PREC_BITS)).clamp(-32768, 32767);
    let beta0 = (p[3] as i64).clamp(-32768, 32767);
    if p[2] == 0 {
        return (false, 0, 0, 0, 0);
    }
    let (div_shift, div_factor) = resolve_divisor(p[2] as i64);
    let v = (p[4] as i64) << WARPEDMODEL_PREC_BITS;
    let gamma0 = round2signed(v.saturating_mul(div_factor), div_shift).clamp(-32768, 32767);
    let w = p[3] as i64 * p[4] as i64;
    let delta0 = (p[5] as i64 - round2signed(w.saturating_mul(div_factor), div_shift) - (1 << WARPEDMODEL_PREC_BITS)).clamp(-32768, 32767);
    let red = |x: i64| (round2signed(x, WARP_PARAM_REDUCE_BITS) << WARP_PARAM_REDUCE_BITS) as i32;
    let (alpha, beta, gamma, delta) = (red(alpha0), red(beta0), red(gamma0), red(delta0));
    let valid = 4 * alpha.abs() + 7 * beta.abs() < (1 << WARPEDMODEL_PREC_BITS) && 4 * gamma.abs() + 4 * delta.abs() < (1 << WARPEDMODEL_PREC_BITS);
    (valid, alpha, beta, gamma, delta)
}

/// The wedge directions (7.11.3.11).
const WEDGE_HORIZONTAL: usize = 0;
const WEDGE_VERTICAL: usize = 1;
const WEDGE_OBLIQUE27: usize = 2;
const WEDGE_OBLIQUE63: usize = 3;
const WEDGE_OBLIQUE117: usize = 4;
const WEDGE_OBLIQUE153: usize = 5;

/// Wedge_Codebook (7.11.3.11): direction, x offset, y offset, by block shape.
const WEDGE_CODEBOOK: [[[usize; 3]; 16]; 3] = [
    [
        [WEDGE_OBLIQUE27, 4, 4],
        [WEDGE_OBLIQUE63, 4, 4],
        [WEDGE_OBLIQUE117, 4, 4],
        [WEDGE_OBLIQUE153, 4, 4],
        [WEDGE_HORIZONTAL, 4, 2],
        [WEDGE_HORIZONTAL, 4, 4],
        [WEDGE_HORIZONTAL, 4, 6],
        [WEDGE_VERTICAL, 4, 4],
        [WEDGE_OBLIQUE27, 4, 2],
        [WEDGE_OBLIQUE27, 4, 6],
        [WEDGE_OBLIQUE153, 4, 2],
        [WEDGE_OBLIQUE153, 4, 6],
        [WEDGE_OBLIQUE63, 2, 4],
        [WEDGE_OBLIQUE63, 6, 4],
        [WEDGE_OBLIQUE117, 2, 4],
        [WEDGE_OBLIQUE117, 6, 4],
    ],
    [
        [WEDGE_OBLIQUE27, 4, 4],
        [WEDGE_OBLIQUE63, 4, 4],
        [WEDGE_OBLIQUE117, 4, 4],
        [WEDGE_OBLIQUE153, 4, 4],
        [WEDGE_VERTICAL, 2, 4],
        [WEDGE_VERTICAL, 4, 4],
        [WEDGE_VERTICAL, 6, 4],
        [WEDGE_HORIZONTAL, 4, 4],
        [WEDGE_OBLIQUE27, 4, 2],
        [WEDGE_OBLIQUE27, 4, 6],
        [WEDGE_OBLIQUE153, 4, 2],
        [WEDGE_OBLIQUE153, 4, 6],
        [WEDGE_OBLIQUE63, 2, 4],
        [WEDGE_OBLIQUE63, 6, 4],
        [WEDGE_OBLIQUE117, 2, 4],
        [WEDGE_OBLIQUE117, 6, 4],
    ],
    [
        [WEDGE_OBLIQUE27, 4, 4],
        [WEDGE_OBLIQUE63, 4, 4],
        [WEDGE_OBLIQUE117, 4, 4],
        [WEDGE_OBLIQUE153, 4, 4],
        [WEDGE_HORIZONTAL, 4, 2],
        [WEDGE_HORIZONTAL, 4, 6],
        [WEDGE_VERTICAL, 2, 4],
        [WEDGE_VERTICAL, 6, 4],
        [WEDGE_OBLIQUE27, 4, 2],
        [WEDGE_OBLIQUE27, 4, 6],
        [WEDGE_OBLIQUE153, 4, 2],
        [WEDGE_OBLIQUE153, 4, 6],
        [WEDGE_OBLIQUE63, 2, 4],
        [WEDGE_OBLIQUE63, 6, 4],
        [WEDGE_OBLIQUE117, 2, 4],
        [WEDGE_OBLIQUE117, 6, 4],
    ],
];

/// WedgeMasks (initialise_wedge_mask_table, 7.11.3.11): for each block size with wedges, both
/// signs, the 16 wedges, w*h each; empty for the sizes without.
fn wedge_masks() -> &'static Vec<Vec<u8>> {
    static T: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    T.get_or_init(|| {
        const N: usize = MASK_MASTER_SIZE;
        let mut master = vec![[[0u8; N]; N]; 6];
        for j in 0..N {
            let mut shift = (N / 4) as isize;
            let mut i = 0;
            while i < N {
                master[WEDGE_OBLIQUE63][i][j] = WEDGE_MASTER_OBLIQUE_EVEN[(j as isize - shift).clamp(0, N as isize - 1) as usize] as u8;
                shift -= 1;
                master[WEDGE_OBLIQUE63][i + 1][j] = WEDGE_MASTER_OBLIQUE_ODD[(j as isize - shift).clamp(0, N as isize - 1) as usize] as u8;
                master[WEDGE_VERTICAL][i][j] = WEDGE_MASTER_VERTICAL[j] as u8;
                master[WEDGE_VERTICAL][i + 1][j] = WEDGE_MASTER_VERTICAL[j] as u8;
                i += 2;
            }
        }
        for i in 0..N {
            for j in 0..N {
                let msk = master[WEDGE_OBLIQUE63][i][j];
                master[WEDGE_OBLIQUE27][j][i] = msk;
                master[WEDGE_OBLIQUE117][i][N - 1 - j] = 64 - msk;
                master[WEDGE_OBLIQUE153][N - 1 - j][i] = 64 - msk;
                master[WEDGE_HORIZONTAL][j][i] = master[WEDGE_VERTICAL][i][j];
            }
        }
        let mut out = vec![Vec::new(); BLOCK_SIZES];
        for (bsize, o) in out.iter_mut().enumerate().skip(BLOCK_8X8) {
            if WEDGE_BITS[bsize] == 0 {
                continue;
            }
            let w = block_width(bsize);
            let h = block_height(bsize);
            let shape = {
                let (w4, h4) = (NUM_4X4_BLOCKS_WIDE[bsize], NUM_4X4_BLOCKS_HIGH[bsize]);
                if h4 > w4 {
                    0
                } else if h4 < w4 {
                    1
                } else {
                    2
                }
            };
            let mut v = vec![0u8; 2 * 16 * w * h];
            for wedge in 0..16 {
                let [dir, xo, yo] = WEDGE_CODEBOOK[shape][wedge];
                let xoff = N / 2 - ((xo * w) >> 3);
                let yoff = N / 2 - ((yo * h) >> 3);
                let mut sum = 0usize;
                for i in 0..w {
                    sum += master[dir][yoff][xoff + i] as usize;
                }
                for i in 1..h {
                    sum += master[dir][yoff + i][xoff] as usize;
                }
                let avg = (sum + (w + h - 1) / 2) / (w + h - 1);
                let flip = (avg < 32) as usize;
                for i in 0..h {
                    for j in 0..w {
                        let m = master[dir][yoff + i][xoff + j];
                        v[(flip * 16 + wedge) * w * h + i * w + j] = m;
                        v[((1 - flip) * 16 + wedge) * w * h + i * w + j] = 64 - m;
                    }
                }
            }
            *o = v;
        }
        out
    })
}

/// A plane to predict from: a reference frame's, or for intrabc the tile's own (its samples
/// start at org). Samples past `last` repeat the edge (Clip3 in 7.11.3.4).
struct Src<'a> {
    data: &'a [u16],
    stride: usize,
    org: (isize, isize),
    size: (isize, isize),
    last: (isize, isize),
}

impl Src<'_> {
    /// The `w` x `h` samples from (x0, y0), edges repeated, into `out` (w wide).
    fn rows<T: From<u16> + Copy>(&self, x0: isize, y0: isize, w: usize, h: usize, out: &mut [T]) {
        let inside_x = x0 >= 0 && x0 + w as isize - 1 <= self.last.0 && x0 - self.org.0 >= 0 && x0 - self.org.0 + w as isize <= self.size.0;
        for (r, o) in out.chunks_exact_mut(w).take(h).enumerate() {
            let y = (y0 + r as isize).clamp(0, self.last.1) - self.org.1;
            let y = y.clamp(0, self.size.1 - 1) as usize;
            let row = &self.data[y * self.stride..];
            if inside_x {
                let s = (x0 - self.org.0) as usize;
                for (d, &v) in o.iter_mut().zip(&row[s..s + w]) {
                    *d = T::from(v);
                }
            } else {
                for (c, d) in o.iter_mut().enumerate() {
                    let x = (x0 + c as isize).clamp(0, self.last.0) - self.org.0;
                    *d = T::from(row[x.clamp(0, self.size.0 - 1) as usize]);
                }
            }
        }
    }

    #[inline]
    fn at(&self, x: isize, y: isize) -> i32 {
        let x = x.clamp(0, self.last.0) - self.org.0;
        let y = y.clamp(0, self.last.1) - self.org.1;
        let x = x.clamp(0, self.size.0 - 1);
        let y = y.clamp(0, self.size.1 - 1);
        self.data[y as usize * self.stride + x as usize] as i32
    }
}

impl TileDecoder<'_> {
    /// The rounding variables derivation process (7.11.3.2): InterRound0, InterRound1,
    /// InterPostRound.
    fn rounding(&self, is_compound: bool) -> (u32, u32, u32) {
        let mut r0 = 3;
        let mut r1 = if is_compound { 7 } else { 11 };
        if self.f.bit_depth == 12 {
            r0 += 2;
            if !is_compound {
                r1 -= 2;
            }
        }
        (r0, r1, 2 * FILTER_BITS - r0 - r1)
    }

    /// The plane to predict from: ref_idx None for intrabc (the frame being decoded).
    fn src(&self, plane: usize, ref_idx: Option<usize>) -> Result<Src<'_>, Error> {
        let f = self.f;
        let (sx, sy) = f.ss(plane);
        match ref_idx {
            Some(i) => {
                let r = &f.refs[i];
                let d = f.data[i].as_ref().ok_or(Error::Bad("an AV1 reference frame is missing"))?;
                let pl = &d.planes[plane];
                if pl.data.is_empty() || pl.w == 0 || pl.h == 0 {
                    return Err(Error::Bad("an AV1 reference frame lacks a plane"));
                }
                let last_x = ((r.upscaled_width as isize + sx as isize) >> sx) - 1;
                let last_y = ((r.frame_height as isize + sy as isize) >> sy) - 1;
                Ok(Src { data: &pl.data, stride: pl.stride, org: (0, 0), size: (pl.w as isize, pl.h as isize), last: (last_x, last_y) })
            }
            None => {
                let pl = &self.planes[plane];
                let (x0, y0) = self.org[plane];
                let last_x = (((f.mi_cols * 4) as isize + sx as isize) >> sx) - 1;
                let last_y = (((f.mi_rows * 4) as isize + sy as isize) >> sy) - 1;
                Ok(Src { data: &pl.data, stride: pl.stride, org: (x0 as isize, y0 as isize), size: (pl.w as isize, pl.h as isize), last: (last_x, last_y) })
            }
        }
    }

    /// The motion vector scaling process (7.11.3.3): (startX, startY, stepX, stepY).
    fn scale_mv(&self, plane: usize, ref_idx: Option<usize>, x: usize, y: usize, mv: [i32; 2]) -> Result<(i64, i64, i64, i64), Error> {
        let f = self.f;
        // xScale and yScale: worked out once a frame for each slot; the frame itself (intrabc)
        // is its own size
        let (x_scale, y_scale) = match ref_idx {
            Some(i) => f.ref_scale[i].ok_or(Error::Bad("an AV1 reference frame of a size it cannot be predicted from"))?,
            None => (1 << REF_SCALE_SHIFT, 1 << REF_SCALE_SHIFT),
        };
        let (sx, sy) = f.ss(plane);
        let half = 1i64 << (SUBPEL_BITS - 1);
        let orig_x = ((x as i64) << SUBPEL_BITS) + ((2 * mv[1] as i64) >> sx) + half;
        let orig_y = ((y as i64) << SUBPEL_BITS) + ((2 * mv[0] as i64) >> sy) + half;
        let base_x = orig_x * x_scale - (half << REF_SCALE_SHIFT);
        let base_y = orig_y * y_scale - (half << REF_SCALE_SHIFT);
        let off = (1i64 << (SCALE_SUBPEL_BITS - SUBPEL_BITS)) / 2;
        let sh = REF_SCALE_SHIFT + SUBPEL_BITS - SCALE_SUBPEL_BITS;
        Ok((round2signed(base_x, sh) + off, round2signed(base_y, sh) + off, round2signed(x_scale, REF_SCALE_SHIFT - SCALE_SUBPEL_BITS), round2signed(y_scale, REF_SCALE_SHIFT - SCALE_SUBPEL_BITS)))
    }

    /// The block inter prediction process (7.11.3.4) into `out` (w * h).
    #[allow(clippy::too_many_arguments)]
    fn block_inter(&mut self, plane: usize, ref_idx: Option<usize>, x: i64, y: i64, x_step: i64, y_step: i64, w: usize, h: usize, cand_row: usize, cand_col: usize, round: (u32, u32), out: &mut Vec<i32>) -> Result<(), Error> {
        let (r0, r1) = round;
        let filters = self.mi.at(cand_row, cand_col).interp_filter;
        let small = |f: u8, n: usize| -> usize {
            if n <= 4 {
                if f == EIGHTTAP || f == EIGHTTAP_SHARP {
                    return 4;
                } else if f == EIGHTTAP_SMOOTH {
                    return 5;
                }
            }
            (f as usize).min(5)
        };
        let fh_idx = small(filters[1], w);
        let fv_idx = small(filters[0], h);
        let inter_h = ((((h as i64 - 1) * y_step + (1 << SCALE_SUBPEL_BITS) - 1) >> SCALE_SUBPEL_BITS) + 8) as usize;
        // the reference samples this block reads, edges repeated
        let x0 = (x >> 10) - 3;
        let y0 = (y >> 10) - 3;
        let xf = x & 1023;
        let cols = ((((xf + x_step * (w as i64 - 1)) >> 10) + 8) as usize).max(8);
        let mut fetch = std::mem::take(&mut self.scratch.fetch);
        let mut inter = std::mem::take(&mut self.scratch.inter);
        {
            let src = self.src(plane, ref_idx)?;
            fetch.clear();
            fetch.resize(cols * inter_h, 0);
            src.rows(x0 as isize, y0 as isize, cols, inter_h, &mut fetch);
        }
        inter.clear();
        inter.resize(inter_h * w, 0);
        out.clear();
        out.resize(w * h, 0);
        let fhs = &SUBPEL_FILTERS[fh_idx];
        let fvs = &SUBPEL_FILTERS[fv_idx];
        let yf = y & 1023;
        if x_step == 1 << SCALE_SUBPEL_BITS && y_step == 1 << SCALE_SUBPEL_BITS {
            // not scaled: one filter for the whole block each way, xf and yf below 1024
            let kh = &fhs[((xf >> 6) & SUBPEL_MASK as i64) as usize];
            let kv = &fvs[((yf >> 6) & SUBPEL_MASK as i64) as usize];
            filter_rows(&fetch, cols, kh, w, r0, &mut inter);
            filter_cols(&inter, kv, w, h, r1, out);
        } else {
            for r in 0..inter_h {
                let row = &fetch[r * cols..(r + 1) * cols];
                for c in 0..w {
                    let p = xf + x_step * c as i64;
                    let k = &fhs[((p >> 6) & SUBPEL_MASK as i64) as usize];
                    let base = (p >> 10) as usize;
                    let mut s = 0i32;
                    for t in 0..8 {
                        s += k[t] as i32 * row[base + t];
                    }
                    inter[r * w + c] = round2(s as i64, r0) as i32;
                }
            }
            for r in 0..h {
                let p = yf + y_step * r as i64;
                let k = &fvs[((p >> 6) & SUBPEL_MASK as i64) as usize];
                let base = (p >> 10) as usize;
                for c in 0..w {
                    let mut s = 0i64;
                    for t in 0..8 {
                        s += k[t] as i64 * inter[(base + t) * w + c] as i64;
                    }
                    out[r * w + c] = round2(s, r1) as i32;
                }
            }
        }
        self.scratch.fetch = fetch;
        self.scratch.inter = inter;
        Ok(())
    }

    /// The block warp process (7.11.3.5) for the 8x8 at (i8, j8), into `out` (w wide).
    #[allow(clippy::too_many_arguments)]
    fn block_warp(&self, params: &[i32; 6], shear: (i32, i32, i32, i32), plane: usize, ref_idx: usize, x: usize, y: usize, i8: usize, j8: usize, w: usize, h: usize, out: &mut [i32], round: (u32, u32)) -> Result<(), Error> {
        let src = self.src(plane, Some(ref_idx))?;
        let (sx, sy) = self.f.ss(plane);
        let src_x = ((x + j8 * 8 + 4) << sx) as i64;
        let src_y = ((y + i8 * 8 + 4) << sy) as i64;
        let dst_x = params[2] as i64 * src_x + params[3] as i64 * src_y + params[0] as i64;
        let dst_y = params[4] as i64 * src_x + params[5] as i64 * src_y + params[1] as i64;
        let (alpha, beta, gamma, delta) = shear;
        let x4 = dst_x >> sx;
        let y4 = dst_y >> sy;
        let ix4 = x4 >> WARPEDMODEL_PREC_BITS;
        let sx4 = x4 & ((1 << WARPEDMODEL_PREC_BITS) - 1);
        let iy4 = y4 >> WARPEDMODEL_PREC_BITS;
        let sy4 = y4 & ((1 << WARPEDMODEL_PREC_BITS) - 1);
        // the 15 x 15 reference samples the 8x8 reads, from (ix4 - 7, iy4 - 7); samples and the
        // filtered values (at most about 23000 either way at any bit depth) fit in i16, so each
        // output is a dot product of 8 i16s
        let mut win = [Px(0); 15 * 15];
        let cx = (ix4 - 7).clamp(-(1 << 30), 1 << 30) as isize;
        let cy = (iy4 - 7).clamp(-(1 << 30), 1 << 30) as isize;
        src.rows(cx, cy, 15, 15, &mut win);
        let win: [i16; 15 * 15] = win.map(|p| p.0);
        // the horizontal filter, kept column by column (inter_t[i2][i1]) for the vertical one
        let mut inter_t = [[0i16; 16]; 8];
        let add0 = (1i32 << round.0) >> 1;
        // (warpValid keeps 4|alpha| + 7|beta| and 4|gamma| + 4|delta| under 1 << 16, so the
        // positions fit in i32)
        let offs32 = |v: i32| ((((v + (1 << (WARPEDDIFF_PREC_BITS - 1))) >> WARPEDDIFF_PREC_BITS) + WARPEDPIXEL_PREC_SHIFTS as i32).clamp(0, 192)) as usize;
        let (sx4, sy4) = (sx4 as i32, sy4 as i32);
        for i1 in 0..15 {
            let row = &win[i1 * 15..i1 * 15 + 15];
            let base = sx4 - 4 * alpha + beta * (i1 as i32 - 7);
            for i2 in 0..8 {
                let s = dot8(&WARPED_FILTERS[offs32(base + alpha * i2 as i32)], &row[i2..i2 + 8]);
                inter_t[i2][i1] = ((s + add0) >> round.0) as i16;
            }
        }
        // the vertical filter
        let lim_i = (h as i64 - i8 as i64 * 8 - 4).min(4);
        let lim_j = (w as i64 - j8 as i64 * 8 - 4).min(4);
        let nj = (lim_j + 4).clamp(0, 8) as usize;
        let add1 = (1i32 << round.1) >> 1;
        for i1 in -4i64..lim_i {
            let oy = (i8 as i64 * 8 + i1 + 4) as usize;
            let ox = j8 * 8;
            let at = (i1 + 4) as usize;
            let base = sy4 - 4 * gamma + delta * i1 as i32;
            for (i2, d) in out[oy * w + ox..oy * w + ox + nj].iter_mut().enumerate() {
                let s = dot8(&WARPED_FILTERS[offs32(base + gamma * i2 as i32)], &inter_t[i2][at..at + 8]);
                *d = (s + add1) >> round.1;
            }
        }
        Ok(())
    }

    /// The warp estimation process (7.11.3.8): LocalWarpParams and LocalValid.
    fn warp_estimation(&mut self) {
        let b = &self.b;
        let mut a = [[0i64; 2]; 2];
        let mut bx = [0i64; 2];
        let mut by = [0i64; 2];
        let mid_y = (b.mi_row * 4 + b.bh4 * 2) as i64 - 1;
        let mid_x = (b.mi_col * 4 + b.bw4 * 2) as i64 - 1;
        let suy = mid_y * 8;
        let sux = mid_x * 8;
        let duy = suy + b.mv[0][0] as i64;
        let dux = sux + b.mv[0][1] as i64;
        let ls = |a: i64, b: i64| ((a * b) >> 2) + (a + b);
        for i in 0..self.warp.num_samples.min(LEAST_SQUARES_SAMPLES_MAX) {
            let c = self.warp.cand_list[i];
            let sy = c[0] as i64 - suy;
            let sx = c[1] as i64 - sux;
            let dy = c[2] as i64 - duy;
            let dx = c[3] as i64 - dux;
            if (sx - dx).abs() < LS_MV_MAX as i64 && (sy - dy).abs() < LS_MV_MAX as i64 {
                a[0][0] += ls(sx, sx) + 8;
                a[0][1] += ls(sx, sy) + 4;
                a[1][1] += ls(sy, sy) + 8;
                bx[0] += ls(sx, dx) + 8;
                bx[1] += ls(sy, dx) + 4;
                by[0] += ls(sx, dy) + 4;
                by[1] += ls(sy, dy) + 8;
            }
        }
        let det = a[0][0] * a[1][1] - a[0][1] * a[0][1];
        self.scratch.local_valid = det != 0;
        if det == 0 {
            return;
        }
        let (mut div_shift, mut div_factor) = {
            let (s, f) = resolve_divisor(det);
            (s as i64, f)
        };
        div_shift -= WARPEDMODEL_PREC_BITS as i64;
        if div_shift < 0 {
            div_factor <<= -div_shift;
            div_shift = 0;
        }
        let div = |v: i64| -> i64 {
            // Round2Signed(v * divFactor, divShift), in 128 bits so no product overflows
            let p = v as i128 * div_factor as i128;
            let s = div_shift as u32;
            let r = if s == 0 {
                p
            } else if p >= 0 {
                (p + (1i128 << (s - 1))) >> s
            } else {
                -((-p + (1i128 << (s - 1))) >> s)
            };
            r.clamp(i64::MIN as i128, i64::MAX as i128) as i64
        };
        let one = 1i64 << WARPEDMODEL_PREC_BITS;
        let clamp = WARPEDMODEL_NONDIAGAFFINE_CLAMP as i64;
        let nondiag = |v: i64| div(v).clamp(-clamp + 1, clamp - 1);
        let diag = |v: i64| div(v).clamp(one - clamp + 1, one + clamp - 1);
        let mut p = [0i64; 6];
        p[2] = diag(a[1][1] * bx[0] - a[0][1] * bx[1]);
        p[3] = nondiag(-a[0][1] * bx[0] + a[0][0] * bx[1]);
        p[4] = nondiag(a[1][1] * by[0] - a[0][1] * by[1]);
        p[5] = diag(-a[0][1] * by[0] + a[0][0] * by[1]);
        let mvx = self.b.mv[0][1] as i64;
        let mvy = self.b.mv[0][0] as i64;
        let vx = mvx * (1 << (WARPEDMODEL_PREC_BITS - 3)) - (mid_x * (p[2] - one) + mid_y * p[3]);
        let vy = mvy * (1 << (WARPEDMODEL_PREC_BITS - 3)) - (mid_x * p[4] + mid_y * (p[5] - one));
        let t = WARPEDMODEL_TRANS_CLAMP as i64;
        p[0] = vx.clamp(-t, t - 1);
        p[1] = vy.clamp(-t, t - 1);
        for i in 0..6 {
            self.scratch.local_warp[i] = p[i] as i32;
        }
    }

    /// The inter prediction process (7.11.3.1) for a w x h region at (x, y) of plane, with the
    /// motion vectors of the mi at (cand_row, cand_col).
    #[allow(clippy::too_many_arguments)]
    pub fn predict_inter(&mut self, plane: usize, x: usize, y: usize, w: usize, h: usize, cand_row: usize, cand_col: usize) -> Result<(), Error> {
        let _t = super::prof::time(super::prof::Stage::Inter);
        let f = self.f;
        let hdr = f.hdr;
        let cand = *self.mi.at(cand_row, cand_col);
        let is_compound = cand.ref_frame[1] > INTRA_FRAME;
        let (r0, r1, post) = self.rounding(is_compound);
        let b = self.b.clone();
        if plane == 0 && b.motion_mode == LOCALWARP {
            self.warp_estimation();
            if self.scratch.local_valid {
                self.scratch.local_valid = setup_shear(&self.scratch.local_warp).0;
            }
        }
        let mut preds = std::mem::take(&mut self.scratch.preds);
        for (ref_list, pred) in preds.iter_mut().enumerate().take(1 + is_compound as usize) {
            let ref_frame = cand.ref_frame[ref_list];
            let is_global_mode = b.y_mode == GLOBALMV || b.y_mode == GLOBAL_GLOBALMV;
            let gm_type = if ref_frame > INTRA_FRAME { hdr.gm_type[ref_frame as usize] } else { IDENTITY };
            let global_valid = is_global_mode && gm_type > TRANSLATION && setup_shear(&hdr.gm_params[ref_frame as usize]).0;
            let use_warp = if w < 8 || h < 8 || hdr.force_integer_mv {
                0
            } else if b.motion_mode == LOCALWARP && self.scratch.local_valid {
                1
            } else if is_global_mode && gm_type > TRANSLATION && !f.is_scaled(ref_frame) && global_valid {
                2
            } else {
                0
            };
            let mv = [cand.mv[ref_list][0] as i32, cand.mv[ref_list][1] as i32];
            let ref_idx = if b.use_intrabc {
                None
            } else {
                if ref_frame < LAST_FRAME {
                    self.scratch.preds = preds;
                    return Err(Error::Bad("an AV1 inter block without a reference frame"));
                }
                Some(hdr.ref_frame_idx[(ref_frame - LAST_FRAME) as usize])
            };
            if use_warp != 0 {
                let _t = super::prof::time(super::prof::Stage::Warp);
                let params = if use_warp == 1 { self.scratch.local_warp } else { hdr.gm_params[ref_frame as usize] };
                let (_, alpha, beta, gamma, delta) = setup_shear(&params);
                pred.clear();
                pred.resize(w * h, 0);
                let ri = ref_idx.unwrap_or(0);
                for i8 in 0..=((h - 1) >> 3) {
                    for j8 in 0..=((w - 1) >> 3) {
                        if let Err(e) = self.block_warp(&params, (alpha, beta, gamma, delta), plane, ri, x, y, i8, j8, w, h, pred, (r0, r1)) {
                            self.scratch.preds = preds;
                            return Err(e);
                        }
                    }
                }
            } else {
                let r = self.scale_mv(plane, ref_idx, x, y, mv).and_then(|(sx, sy, stx, sty)| self.block_inter(plane, ref_idx, sx, sy, stx, sty, w, h, cand_row, cand_col, (r0, r1), pred));
                if let Err(e) = r {
                    self.scratch.preds = preds;
                    return Err(e);
                }
            }
        }
        let is_inter_intra = b.is_inter && b.ref_frame[1] == INTRA_FRAME;
        // the mask (7.11.3.11-13)
        if b.compound_type == COMPOUND_WEDGE && plane == 0 {
            let t = &wedge_masks()[b.mi_size];
            let n = w * h;
            let at = (b.wedge_sign * 16 + b.wedge_index) * n;
            self.scratch.mask.clear();
            if t.len() >= at + n {
                self.scratch.mask.extend_from_slice(&t[at..at + n]);
            } else {
                self.scratch.mask.resize(n, 32);
            }
            self.scratch.mask_w = w;
        } else if b.compound_type == COMPOUND_INTRA {
            let scale = MAX_SB_SIZE / w.max(h);
            let m = &mut self.scratch.mask;
            m.clear();
            m.resize(w * h, 32);
            for i in 0..h {
                for j in 0..w {
                    m[i * w + j] = match b.interintra_mode {
                        II_V_PRED => II_WEIGHTS_1D[i * scale] as u8,
                        II_H_PRED => II_WEIGHTS_1D[j * scale] as u8,
                        II_SMOOTH_PRED => II_WEIGHTS_1D[i.min(j) * scale] as u8,
                        _ => 32,
                    };
                }
            }
            self.scratch.mask_w = w;
        } else if b.compound_type == COMPOUND_DIFFWTD && plane == 0 && is_compound {
            let m = &mut self.scratch.mask;
            m.clear();
            m.resize(w * h, 0);
            for i in 0..w * h {
                let diff = (preds[0][i] - preds[1][i]).abs() as i64;
                let diff = round2(diff, (f.bit_depth - 8) + post);
                let v = (38 + diff / 16).clamp(0, 64) as u8;
                m[i] = if b.mask_type != 0 { 64 - v } else { v };
            }
            self.scratch.mask_w = w;
        }
        let (fwd, bck) = if b.compound_type == COMPOUND_DISTANCE && is_compound { self.distance_weights(&cand) } else { (0, 0) };
        let max = (1i64 << f.bit_depth) - 1;
        let (sx, sy) = f.ss(plane);
        let (o, stride) = self.offset(plane, x, y);
        let max32 = max as i32;
        if !is_compound && !is_inter_intra {
            let pl = &mut self.planes[plane];
            for (src, dst) in preds[0].chunks_exact(w).zip(pl.data[o..].chunks_mut(stride)).take(h) {
                for (d, &v) in dst[..w].iter_mut().zip(src) {
                    *d = v.clamp(0, max32) as u16;
                }
            }
        } else if is_compound && b.compound_type == COMPOUND_AVERAGE {
            let pl = &mut self.planes[plane];
            let sh = 1 + post;
            let add = 1 << (sh - 1);
            for ((a, bb), dst) in preds[0].chunks_exact(w).zip(preds[1].chunks_exact(w)).zip(pl.data[o..].chunks_mut(stride)).take(h) {
                for ((d, &x), &y) in dst[..w].iter_mut().zip(a).zip(bb) {
                    *d = ((x + y + add) >> sh).clamp(0, max32) as u16;
                }
            }
        } else if is_compound && b.compound_type == COMPOUND_DISTANCE {
            let pl = &mut self.planes[plane];
            let sh = 4 + post;
            let add = 1 << (sh - 1);
            let (fw, bw) = (fwd as i32, bck as i32);
            for ((a, bb), dst) in preds[0].chunks_exact(w).zip(preds[1].chunks_exact(w)).zip(pl.data[o..].chunks_mut(stride)).take(h) {
                for ((d, &x), &y) in dst[..w].iter_mut().zip(a).zip(bb) {
                    *d = ((fw * x + bw * y + add) >> sh).clamp(0, max32) as u16;
                }
            }
        } else {
            // the mask blend process (7.11.3.14)
            let mask = &self.scratch.mask;
            let mw = self.scratch.mask_w;
            let mget = |r: usize, c: usize| mask.get(r * mw + c).copied().unwrap_or(32) as i64;
            let pl = &mut self.planes[plane];
            for yy in 0..h {
                for xx in 0..w {
                    let m = if (sx == 0 && sy == 0) || (b.interintra && !b.wedge_interintra) {
                        mget(yy, xx)
                    } else if sx == 1 && sy == 0 {
                        round2(mget(yy, 2 * xx) + mget(yy, 2 * xx + 1), 1)
                    } else if sx == 0 && sy == 1 {
                        round2(mget(2 * yy, xx) + mget(2 * yy + 1, xx), 1)
                    } else {
                        round2(mget(2 * yy, 2 * xx) + mget(2 * yy, 2 * xx + 1) + mget(2 * yy + 1, 2 * xx) + mget(2 * yy + 1, 2 * xx + 1), 2)
                    };
                    let at = o + yy * stride + xx;
                    if b.interintra {
                        let p0 = round2(preds[0][yy * w + xx] as i64, post).clamp(0, max);
                        let p1 = pl.data[at] as i64;
                        pl.data[at] = round2(m * p1 + (64 - m) * p0, 6) as u16;
                    } else {
                        let p0 = preds[0][yy * w + xx] as i64;
                        let p1 = preds[1].get(yy * w + xx).copied().unwrap_or(0) as i64;
                        pl.data[at] = round2(m * p0 + (64 - m) * p1, 6 + post).clamp(0, max) as u16;
                    }
                }
            }
        }
        self.scratch.preds = preds;
        if b.motion_mode == OBMC {
            let _t = super::prof::time(super::prof::Stage::Obmc);
            self.overlapped_motion_compensation(plane, w, h)?;
        }
        Ok(())
    }

    /// The distance weights process (7.11.3.15): (FwdWeight, BckWeight).
    fn distance_weights(&self, cand: &super::tile::Mi) -> (i64, i64) {
        let h = self.f.hdr;
        let mut dist = [0i32; 2];
        for (l, d) in dist.iter_mut().enumerate() {
            let oh = h.order_hints[cand.ref_frame[l].max(0) as usize];
            *d = FrameHeader::relative_dist(self.f.seq, oh, h.order_hint).abs().clamp(0, MAX_FRAME_DISTANCE);
        }
        let d0 = dist[1];
        let d1 = dist[0];
        let order = (d0 <= d1) as usize;
        if d0 == 0 || d1 == 0 {
            return (QUANT_DIST_LOOKUP[3][order] as i64, QUANT_DIST_LOOKUP[3][1 - order] as i64);
        }
        let mut i = 0;
        while i < 3 {
            let c0 = QUANT_DIST_WEIGHT[i][order];
            let c1 = QUANT_DIST_WEIGHT[i][1 - order];
            if order == 1 {
                if d0 * c0 > d1 * c1 {
                    break;
                }
            } else if d0 * c0 < d1 * c1 {
                break;
            }
            i += 1;
        }
        (QUANT_DIST_LOOKUP[i][order] as i64, QUANT_DIST_LOOKUP[i][1 - order] as i64)
    }

    /// The overlapped motion compensation process (7.11.3.9) with its blending (7.11.3.10).
    fn overlapped_motion_compensation(&mut self, plane: usize, w: usize, h: usize) -> Result<(), Error> {
        let f = self.f;
        let b = self.b.clone();
        let (sx, sy) = f.ss(plane);
        let max = (1i32 << f.bit_depth) - 1;
        let mask_of = |len: usize| -> &'static [i32] {
            match len {
                2 => &OBMC_MASK_2,
                4 => &OBMC_MASK_4,
                8 => &OBMC_MASK_8,
                16 => &OBMC_MASK_16,
                _ => &OBMC_MASK_32,
            }
        };
        let mut obmc = std::mem::take(&mut self.scratch.obmc);
        let mut run = |td: &mut Self, pass: usize, cand_row: usize, cand_col: usize, x4: usize, y4: usize, pw: usize, ph: usize, mask: &[i32]| -> Result<(), Error> {
            let m = *td.mi.at(cand_row, cand_col);
            let mv = [m.mv[0][0] as i32, m.mv[0][1] as i32];
            let ref_idx = f.hdr.ref_frame_idx[(m.ref_frame[0] - LAST_FRAME) as usize];
            let px = (x4 * 4) >> sx;
            let py = (y4 * 4) >> sy;
            let (stx, sty, stepx, stepy) = td.scale_mv(plane, Some(ref_idx), px, py, mv)?;
            // with the rounding of the block being predicted, a single prediction (7.11.3.2)
            let (r0, r1, _) = td.rounding(false);
            td.block_inter(plane, Some(ref_idx), stx, sty, stepx, stepy, pw, ph, cand_row, cand_col, (r0, r1), &mut obmc)?;
            let (o, stride) = td.offset(plane, px, py);
            let pl = &mut td.planes[plane];
            for i in 0..ph {
                for j in 0..pw {
                    let mm = if pass == 0 { mask[i] } else { mask[j] };
                    let at = o + i * stride + j;
                    let p = obmc[i * pw + j].clamp(0, max);
                    pl.data[at] = ((mm * pl.data[at] as i32 + (64 - mm) * p + 32) >> 6) as u16;
                }
            }
            Ok(())
        };
        if b.avail_u && SUBSAMPLED_SIZE[b.mi_size][sx][sy] as usize >= BLOCK_8X8 {
            let w4 = b.bw4;
            let mut x4 = b.mi_col;
            let mut count = 0;
            let limit = 4.min(MI_WIDTH_LOG2[b.mi_size] as usize);
            while count < limit && x4 < f.mi_cols.min(b.mi_col + w4) {
                let cand_row = b.mi_row - 1;
                let cand_col = x4 | 1;
                let cand_sz = self.mi.at(cand_row, cand_col).mi_size as usize;
                let step4 = (NUM_4X4_BLOCKS_WIDE[cand_sz] as usize).clamp(2, 16);
                if self.mi.at(cand_row, cand_col).ref_frame[0] > INTRA_FRAME {
                    count += 1;
                    let pw = w.min((step4 * 4) >> sx);
                    let ph = (h >> 1).min(32 >> sy);
                    run(self, 0, cand_row, cand_col, x4, b.mi_row, pw, ph, mask_of(ph))?;
                }
                x4 += step4;
            }
        }
        if b.avail_l {
            let h4 = b.bh4;
            let mut y4 = b.mi_row;
            let mut count = 0;
            let limit = 4.min(MI_HEIGHT_LOG2[b.mi_size] as usize);
            while count < limit && y4 < f.mi_rows.min(b.mi_row + h4) {
                let cand_col = b.mi_col - 1;
                let cand_row = y4 | 1;
                let cand_sz = self.mi.at(cand_row, cand_col).mi_size as usize;
                let step4 = (NUM_4X4_BLOCKS_HIGH[cand_sz] as usize).clamp(2, 16);
                if self.mi.at(cand_row, cand_col).ref_frame[0] > INTRA_FRAME {
                    count += 1;
                    let pw = (w >> 1).min(32 >> sx);
                    let ph = h.min((step4 * 4) >> sy);
                    run(self, 1, cand_row, cand_col, b.mi_col, y4, pw, ph, mask_of(pw))?;
                }
                y4 += step4;
            }
        }
        self.scratch.obmc = obmc;
        Ok(())
    }
}

/// The horizontal filter of 7.11.3.4 when it is not scaled: each of `inter`'s rows (w wide)
/// from `fetch`'s (cols wide), Round2 by r0.
fn filter_rows(fetch: &[i32], cols: usize, k: &[i16; 8], w: usize, r0: u32, inter: &mut [i32]) {
    let add = 1 << r0 >> 1;
    for (src, dst) in fetch.chunks_exact(cols).zip(inter.chunks_exact_mut(w)) {
        let src = &src[..w + 7];
        dst.fill(add);
        for (t, &kt) in k.iter().enumerate() {
            let kt = kt as i32;
            if kt == 0 {
                continue;
            }
            for (d, &v) in dst.iter_mut().zip(&src[t..t + w]) {
                *d += kt * v;
            }
        }
        for d in dst.iter_mut() {
            *d >>= r0;
        }
    }
}

/// The vertical filter of 7.11.3.4 when it is not scaled: `out` (w x h) from `inter`, Round2
/// by r1.
fn filter_cols(inter: &[i32], k: &[i16; 8], w: usize, h: usize, r1: u32, out: &mut [i32]) {
    let add = 1 << r1 >> 1;
    for (r, dst) in out.chunks_exact_mut(w).take(h).enumerate() {
        dst.fill(add);
        for (t, &kt) in k.iter().enumerate() {
            let kt = kt as i32;
            if kt == 0 {
                continue;
            }
            let src = &inter[(r + t) * w..(r + t + 1) * w];
            for (d, &v) in dst.iter_mut().zip(src) {
                *d += kt * v;
            }
        }
        for d in dst.iter_mut() {
            *d >>= r1;
        }
    }
}

/// A sample as i16 (Src::rows into an i16 buffer; samples are at most 12 bits).
#[derive(Clone, Copy)]
struct Px(i16);

impl From<u16> for Px {
    #[inline(always)]
    fn from(v: u16) -> Px {
        Px(v as i16)
    }
}

/// The 8-tap sum of 7.11.3.5's filters.
#[inline(always)]
fn dot8(k: &[i16; 8], s: &[i16]) -> i32 {
    let s: &[i16; 8] = s[..8].try_into().unwrap_or(&[0; 8]);
    let mut acc = 0i32;
    for t in 0..8 {
        acc += k[t] as i32 * s[t] as i32;
    }
    acc
}
