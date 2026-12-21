//! Film grain synthesis (7.18.3): noise made from the frame's seed by an auto-regressive
//! filter over Gaussian white noise (7.18.3.3), scaled by the brightness of each sample
//! (7.18.3.4) and added to the output picture in 32-row stripes of 32x32 blocks (7.18.3.5).
//! Only the picture shown gets it; the reference frames stay without.

use super::consts::MC_IDENTITY;
use super::header::FilmGrain;
use super::obu::SequenceHeader;
use super::tables::GAUSSIAN_SEQUENCE;
use super::Frame;

#[inline]
fn round2(x: i32, n: u32) -> i32 {
    if n == 0 {
        x
    } else {
        (x + (1 << (n - 1))) >> n
    }
}

/// The random number process (7.18.3.2).
struct Random(u32);

impl Random {
    fn get(&mut self, bits: u32) -> i32 {
        let r = self.0;
        let bit = (r ^ (r >> 1) ^ (r >> 3) ^ (r >> 12)) & 1;
        let r = (r >> 1) | (bit << 15);
        self.0 = r;
        ((r >> (16 - bits)) & ((1 << bits) - 1)) as i32
    }
}

const LUMA_W: usize = 82;
const LUMA_H: usize = 73;

/// The film grain synthesis process (7.18.3) on the output frame.
pub fn apply(seq: &SequenceHeader, g: &FilmGrain, f: &mut Frame, threads: usize) {
    let bd = f.bit_depth as u32;
    if !(8..=12).contains(&bd) {
        return;
    }
    let w = f.width as usize;
    let h = f.height as usize;
    if w == 0 || h == 0 {
        return;
    }
    let num_planes = if seq.mono_chrome { 1 } else { 3 };
    let (sx, sy) = (f.subsampling_x as usize, f.subsampling_y as usize);
    let center = 128i32 << (bd - 8);
    let gmin = -center;
    let gmax = (256i32 << (bd - 8)) - 1 - center;
    let mut rnd = Random(g.grain_seed);
    // the generate grain process (7.18.3.3)
    let shift = 12 - bd + g.grain_scale_shift;
    let mut luma = vec![0i32; LUMA_W * LUMA_H];
    for v in luma.iter_mut() {
        let gv = if g.num_y_points > 0 { GAUSSIAN_SEQUENCE[rnd.get(11) as usize] as i32 } else { 0 };
        *v = round2(gv, shift);
    }
    let ar_shift = g.ar_coeff_shift_minus_6 + 6;
    let lag = g.ar_coeff_lag as isize;
    for y in 3..LUMA_H {
        for x in 3..LUMA_W - 3 {
            let mut s = 0;
            let mut pos = 0;
            'rows: for dr in -lag..=0 {
                for dc in -lag..=lag {
                    if dr == 0 && dc == 0 {
                        break 'rows;
                    }
                    let c = g.ar_coeffs_y_plus_128[pos] as i32 - 128;
                    s += luma[(y as isize + dr) as usize * LUMA_W + (x as isize + dc) as usize] * c;
                    pos += 1;
                }
            }
            let i = y * LUMA_W + x;
            luma[i] = (luma[i] + round2(s, ar_shift)).clamp(gmin, gmax);
        }
    }
    let cw = if sx == 1 { 44 } else { 82 };
    let chh = if sy == 1 { 38 } else { 73 };
    let mut cb = vec![0i32; cw * chh];
    let mut cr = vec![0i32; cw * chh];
    if num_planes > 1 {
        rnd.0 = g.grain_seed ^ 0xb524;
        for v in cb.iter_mut() {
            let gv = if g.num_cb_points > 0 || g.chroma_scaling_from_luma { GAUSSIAN_SEQUENCE[rnd.get(11) as usize] as i32 } else { 0 };
            *v = round2(gv, shift);
        }
        rnd.0 = g.grain_seed ^ 0x49d8;
        for v in cr.iter_mut() {
            let gv = if g.num_cr_points > 0 || g.chroma_scaling_from_luma { GAUSSIAN_SEQUENCE[rnd.get(11) as usize] as i32 } else { 0 };
            *v = round2(gv, shift);
        }
        for y in 3..chh {
            for x in 3..cw - 3 {
                let mut s0 = 0;
                let mut s1 = 0;
                let mut pos = 0;
                'rows: for dr in -lag..=0 {
                    for dc in -lag..=lag {
                        let c0 = g.ar_coeffs_cb_plus_128[pos] as i32 - 128;
                        let c1 = g.ar_coeffs_cr_plus_128[pos] as i32 - 128;
                        if dr == 0 && dc == 0 {
                            if g.num_y_points > 0 {
                                let mut l = 0;
                                let lx = ((x - 3) << sx) + 3;
                                let ly = ((y - 3) << sy) + 3;
                                for i in 0..=sy {
                                    for j in 0..=sx {
                                        l += luma[(ly + i) * LUMA_W + lx + j];
                                    }
                                }
                                let l = round2(l, (sx + sy) as u32);
                                s0 += l * c0;
                                s1 += l * c1;
                            }
                            break 'rows;
                        }
                        let k = (y as isize + dr) as usize * cw + (x as isize + dc) as usize;
                        s0 += cb[k] * c0;
                        s1 += cr[k] * c1;
                        pos += 1;
                    }
                }
                let i = y * cw + x;
                cb[i] = (cb[i] + round2(s0, ar_shift)).clamp(gmin, gmax);
                cr[i] = (cr[i] + round2(s1, ar_shift)).clamp(gmin, gmax);
            }
        }
    }
    // the scaling lookup initialization process (7.18.3.4)
    let mut lut = [[0i32; 256]; 3];
    for (plane, l) in lut.iter_mut().enumerate().take(num_planes) {
        let (n, xs, ys) = if plane == 0 || g.chroma_scaling_from_luma {
            (g.num_y_points, &g.point_y_value, &g.point_y_scaling)
        } else if plane == 1 {
            (g.num_cb_points, &g.point_cb_value, &g.point_cb_scaling)
        } else {
            (g.num_cr_points, &g.point_cr_value, &g.point_cr_scaling)
        };
        let n = n.min(16);
        if n == 0 {
            continue;
        }
        for x in 0..xs[0] as usize {
            l[x] = ys[0] as i32;
        }
        for i in 0..n - 1 {
            let dy = ys[i + 1] as i32 - ys[i] as i32;
            let dx = xs[i + 1] as i32 - xs[i] as i32;
            if dx <= 0 {
                continue;
            }
            let delta = dy * ((65536 + (dx >> 1)) / dx);
            for x in 0..dx {
                let v = ys[i] as i32 + ((x * delta + 32768) >> 16);
                if let Some(e) = l.get_mut(xs[i] as usize + x as usize) {
                    *e = v;
                }
            }
        }
        for x in xs[n - 1] as usize..256 {
            l[x] = ys[n - 1] as i32;
        }
    }
    let scale_lut = |plane: usize, index: i32| -> i32 {
        let sh = bd - 8;
        let x = (index >> sh).clamp(0, 255);
        let rem = index - (x << sh);
        if bd == 8 || x == 255 {
            lut[plane][x as usize]
        } else {
            let start = lut[plane][x as usize];
            let end = lut[plane][x as usize + 1];
            start + round2((end - start) * rem, sh)
        }
    };
    // the add noise synthesis process (7.18.3.5): the noise stripes
    let stripes = h.div_ceil(2).div_ceil(16).max(1);
    let pw = |p: usize| if p == 0 { w } else { (w + sx) >> sx };
    let ph = |p: usize| if p == 0 { h } else { (h + sy) >> sy };
    let sw = [w + 48, ((w + sx) >> sx) + 48, ((w + sx) >> sx) + 48];
    let stripe_h = [34, 34 >> sy, 34 >> sy];
    let mut noise: Vec<[Vec<i32>; 3]> = (0..stripes).map(|_| [vec![0; sw[0] * stripe_h[0]], vec![0; sw[1] * stripe_h[1]], vec![0; sw[2] * stripe_h[2]]]).collect();
    for (luma_num, stripe) in noise.iter_mut().enumerate() {
        let y = luma_num * 16;
        if y >= h.div_ceil(2) {
            break;
        }
        rnd.0 = g.grain_seed;
        rnd.0 ^= (((luma_num * 37 + 178) & 255) << 8) as u32;
        rnd.0 ^= ((luma_num * 173 + 105) & 255) as u32;
        let mut x = 0;
        while x < w.div_ceil(2) {
            let r = rnd.get(8);
            let off_x = (r >> 4) as usize;
            let off_y = (r & 15) as usize;
            for plane in 0..num_planes {
                let psx = if plane > 0 { sx } else { 0 };
                let psy = if plane > 0 { sy } else { 0 };
                let pox = if psx == 1 { 6 + off_x } else { 9 + off_x * 2 };
                let poy = if psy == 1 { 6 + off_y } else { 9 + off_y * 2 };
                let (src, srcw) = match plane {
                    0 => (&luma, LUMA_W),
                    1 => (&cb, cw),
                    _ => (&cr, cw),
                };
                let out = &mut stripe[plane];
                let ow = sw[plane];
                for i in 0..(34 >> psy) {
                    for j in 0..(34 >> psx) {
                        let mut gv = src[(poy + i) * srcw + pox + j];
                        if psx == 0 {
                            let at = i * ow + x * 2 + j;
                            if at >= out.len() || x * 2 + j >= ow {
                                continue;
                            }
                            if j < 2 && g.overlap_flag && x > 0 {
                                let old = out[at];
                                gv = if j == 0 { old * 27 + gv * 17 } else { old * 17 + gv * 27 };
                                gv = round2(gv, 5).clamp(gmin, gmax);
                            }
                            out[at] = gv;
                        } else {
                            let at = i * ow + x + j;
                            if at >= out.len() || x + j >= ow {
                                continue;
                            }
                            if j == 0 && g.overlap_flag && x > 0 {
                                let old = out[at];
                                gv = round2(old * 23 + gv * 22, 5).clamp(gmin, gmax);
                            }
                            out[at] = gv;
                        }
                    }
                }
            }
            x += 16;
        }
    }
    // the noise image, then the noise blended with the picture
    let noise_at = |plane: usize, y: usize, x: usize| -> i32 {
        let psy = if plane > 0 { sy } else { 0 };
        let luma_num = (y >> (5 - psy)).min(stripes - 1);
        let i = y - (luma_num << (5 - psy));
        let ow = sw[plane];
        let mut gv = noise[luma_num][plane][i * ow + x];
        if psy == 0 {
            if i < 2 && luma_num > 0 && g.overlap_flag {
                let old = noise[luma_num - 1][plane][(i + 32) * ow + x];
                gv = if i == 0 { old * 27 + gv * 17 } else { old * 17 + gv * 27 };
                gv = round2(gv, 5).clamp(gmin, gmax);
            }
        } else if i < 1 && luma_num > 0 && g.overlap_flag {
            let old = noise[luma_num - 1][plane][(i + 16) * ow + x];
            gv = round2(old * 23 + gv * 22, 5).clamp(gmin, gmax);
        }
        gv
    };
    let (min_v, max_luma, max_chroma) = if g.clip_to_restricted_range {
        let ml = 235 << (bd - 8);
        (16 << (bd - 8), ml, if seq.matrix_coefficients == MC_IDENTITY { ml } else { 240 << (bd - 8) })
    } else {
        let m = (256 << (bd - 8)) - 1;
        (0, m, m)
    };
    let scaling_shift = g.grain_scaling_minus_8 + 8;
    let max_px = (1i32 << bd) - 1;
    // every sample on its own: bands of 32 rows on threads, the chroma first (it reads the luma
    // without its noise), then the luma
    let [l0, l1, l2] = &mut f.planes;
    if num_planes > 1 && ph(1) > 0 {
        let (cpw, cph) = (pw(1), ph(1));
        let luma_plane: &[u16] = l0;
        let n = (32 * cpw).max(1);
        let items: Vec<(usize, &mut [u16], &mut [u16])> = l1[..cpw * cph].chunks_mut(n).zip(l2[..cpw * cph].chunks_mut(n)).enumerate().map(|(i, (a, b))| (i * 32, a, b)).collect();
        let run = |(y0, c1, c2): (usize, &mut [u16], &mut [u16])| {
            let rows = c1.len() / cpw.max(1);
            for yy in 0..rows {
                let y = y0 + yy;
                for x in 0..cpw {
                    let lx = x << sx;
                    let ly = (y << sy).min(h - 1);
                    let lnx = (lx + 1).min(w - 1);
                    let lx = lx.min(w - 1);
                    let ly_row = &luma_plane[ly * w..];
                    let avg = if sx == 1 { round2(ly_row[lx] as i32 + ly_row[lnx] as i32, 1) } else { ly_row[lx] as i32 };
                    for (plane, (n, mult, lmult, offset)) in [(g.num_cb_points, g.cb_mult, g.cb_luma_mult, g.cb_offset), (g.num_cr_points, g.cr_mult, g.cr_luma_mult, g.cr_offset)].into_iter().enumerate() {
                        let plane = plane + 1;
                        if n == 0 && !g.chroma_scaling_from_luma {
                            continue;
                        }
                        let dst = if plane == 1 { &mut c1[yy * cpw + x] } else { &mut c2[yy * cpw + x] };
                        let orig = *dst as i32;
                        let merged = if g.chroma_scaling_from_luma {
                            avg
                        } else {
                            let combined = avg * (lmult as i32 - 128) + orig * (mult as i32 - 128);
                            ((combined >> 6) + ((offset as i32 - 256) << (bd - 8))).clamp(0, max_px)
                        };
                        let nz = round2(scale_lut(plane, merged) * noise_at(plane, y, x), scaling_shift);
                        *dst = (orig + nz).clamp(min_v, max_chroma) as u16;
                    }
                }
            }
        };
        super::lf::for_each(items, threads.max(1), run);
    }
    if g.num_y_points > 0 {
        let n = (32 * w).max(1);
        let items: Vec<(usize, &mut [u16])> = l0[..w * h].chunks_mut(n).enumerate().map(|(i, a)| (i * 32, a)).collect();
        let run = |(y0, band): (usize, &mut [u16])| {
            for (yy, row) in band.chunks_mut(w).enumerate() {
                let y = y0 + yy;
                for (x, px) in row.iter_mut().enumerate() {
                    let orig = *px as i32;
                    let nz = round2(scale_lut(0, orig) * noise_at(0, y, x), scaling_shift);
                    *px = (orig + nz).clamp(min_v, max_luma) as u16;
                }
            }
        };
        super::lf::for_each(items, threads.max(1), run);
    }
}
