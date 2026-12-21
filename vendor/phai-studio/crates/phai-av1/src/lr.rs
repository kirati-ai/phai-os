//! After CDEF: superres upscaling (7.16) and loop restoration (7.17), the Wiener filter and the
//! self-guided filter, each on its restoration unit, within its 64-row stripe.

use super::consts::*;
use super::decode::FrameCtx;
use super::tile::LrUnit;
use super::tables::{SGR_PARAMS, UPSCALE_FILTER};
use super::Plane;

/// Round2 for a shift that may be 0.
#[inline]
fn round2(x: i64, n: u32) -> i64 {
    if n == 0 {
        x
    } else {
        (x + (1 << (n - 1))) >> n
    }
}

/// The upscaling process (7.16): each plane widened from FrameWidth to UpscaledWidth.
pub fn upscale(f: &FrameCtx, input: &[Plane; 3]) -> [Plane; 3] {
    let h = f.hdr;
    let mut out: [Plane; 3] = Default::default();
    let max = (1i32 << f.bit_depth) - 1;
    for p in 0..f.num_planes {
        let (sx, _) = f.ss(p);
        let src = &input[p];
        let down_w = ((h.frame_width as usize + sx) >> sx) as i64;
        let up_w = ((h.upscaled_width as usize + sx) >> sx) as i64;
        let step = ((down_w << SUPERRES_SCALE_BITS) + up_w / 2) / up_w;
        let err = up_w * step - (down_w << SUPERRES_SCALE_BITS);
        let mut initial = (-((up_w - down_w) << (SUPERRES_SCALE_BITS - 1)) + up_w / 2) / up_w + (1 << (SUPERRES_EXTRA_BITS - 1)) - err / 2;
        initial &= SUPERRES_SCALE_MASK as i64;
        let max_x = (((f.mi_cols >> sx) * 4) as i64 - 1).min(src.w as i64 - 1);
        let w = up_w as usize;
        let mut pl = Plane::new(w, src.h, w, src.h, 0);
        for y in 0..src.h {
            let row = &src.data[y * src.stride..y * src.stride + src.w];
            let o = &mut pl.data[y * w..y * w + w];
            for (x, v) in o.iter_mut().enumerate() {
                let src_x = -(1 << SUPERRES_SCALE_BITS) + initial + x as i64 * step;
                let px = src_x >> SUPERRES_SCALE_BITS;
                let sub = ((src_x & SUPERRES_SCALE_MASK as i64) >> SUPERRES_EXTRA_BITS) as usize;
                let mut sum = 0i32;
                for (k, &t) in UPSCALE_FILTER[sub].iter().enumerate() {
                    let sxx = (px + k as i64 - SUPERRES_FILTER_OFFSET as i64).clamp(0, max_x) as usize;
                    sum += row[sxx] as i32 * t as i32;
                }
                *v = ((sum + 64) >> FILTER_BITS).clamp(0, max) as u16;
            }
        }
        out[p] = pl;
    }
    out
}

/// One piece of a plane to restore: rows y0..y1 in one stripe and one unit row.
struct Band {
    plane: usize,
    y0: usize,
    y1: usize,
    stripe_start: isize,
    stripe_end: isize,
    unit_row: usize,
}

/// The loop restoration process (7.17): LrFrame from UpscaledCurrFrame (`cur`) and
/// UpscaledCdefFrame (`cdef`). The pieces are shared among `threads` threads; each reads only
/// `cur` and `cdef`, so the output is the same on any number.
pub fn loop_restore(f: &FrameCtx, units: &[LrUnit], cur: &[Plane; 3], cdef: [Plane; 3], threads: usize) -> [Plane; 3] {
    let h = f.hdr;
    if !h.uses_lr {
        return cdef;
    }
    // each plane's units, by row and column (a unit never read stays RESTORE_NONE)
    let mut grids: [Vec<Option<&LrUnit>>; 3] = Default::default();
    let mut dims = [(0usize, 0usize); 3];
    for p in 0..f.num_planes {
        if h.frame_restoration_type[p] == RESTORE_NONE {
            continue;
        }
        let (rows, cols) = f.lr_units(p);
        dims[p] = (rows, cols);
        grids[p] = vec![None; rows * cols];
    }
    for u in units {
        let p = u.plane as usize;
        let (rows, cols) = dims[p];
        if (u.row as usize) < rows && (u.col as usize) < cols {
            grids[p][u.row as usize * cols + u.col as usize] = Some(u);
        }
    }
    // the pieces: runs of rows with the same stripe and unit row (7.17.1)
    let mut bands = Vec::new();
    for p in 0..f.num_planes {
        if h.frame_restoration_type[p] == RESTORE_NONE {
            continue;
        }
        let (sx, sy) = f.ss(p);
        let _ = sx;
        let unit = h.loop_restoration_size[p];
        let plane_h = (h.frame_height as usize + sy) >> sy;
        let key = |py: usize| {
            let row = (py << sy) >> 2;
            let stripe = (row * 4 + 8) / 64;
            let unit_row = (((row * 4 + 8) >> sy) / unit).min(dims[p].0 - 1);
            (stripe, unit_row)
        };
        let mut y0 = 0;
        while y0 < plane_h {
            let k = key(y0);
            let mut y1 = y0 + 1;
            while y1 < plane_h && key(y1) == k {
                y1 += 1;
            }
            let start = (-8 + k.0 as isize * 64) >> sy;
            bands.push(Band { plane: p, y0, y1, stripe_start: start, stripe_end: start + (64 >> sy) - 1, unit_row: k.1 });
            y0 = y1;
        }
    }
    let run = |b: &Band| -> Vec<u16> {
        let p = b.plane;
        let (sx, _) = f.ss(p);
        let unit = h.loop_restoration_size[p];
        let plane_w = (h.upscaled_width as usize + sx) >> sx;
        let (_, cols) = dims[p];
        let src = &cdef[p];
        let mut out = Vec::with_capacity((b.y1 - b.y0) * plane_w);
        for y in b.y0..b.y1 {
            out.extend_from_slice(&src.data[y * src.stride..y * src.stride + plane_w]);
        }
        for uc in 0..cols {
            let x0 = uc * unit;
            let x1 = if uc == cols - 1 { plane_w } else { ((uc + 1) * unit).min(plane_w) };
            if x0 >= x1 {
                continue;
            }
            let Some(u) = grids[p][b.unit_row * cols + uc] else { continue };
            let r = Rect { x: x0, y: b.y0, w: x1 - x0, h: b.y1 - b.y0 };
            let win = window(f, p, cur, &cdef, b, &r);
            match u.kind {
                RESTORE_WIENER => wiener(f, u, &win, &r, &mut out, plane_w),
                RESTORE_SGRPROJ => self_guided(f, u, &win, &cdef[p], &r, &mut out, plane_w),
                _ => {}
            }
        }
        out
    };
    let results: Vec<Vec<u16>> = if threads <= 1 || bands.len() < 2 {
        bands.iter().map(run).collect()
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut slots: Vec<Vec<u16>> = (0..bands.len()).map(|_| Vec::new()).collect();
        let done: Vec<Vec<(usize, Vec<u16>)>> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads.min(bands.len()))
                .map(|_| {
                    s.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if i >= bands.len() {
                                break;
                            }
                            mine.push((i, run(&bands[i])));
                        }
                        mine
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
        });
        for v in done {
            for (i, r) in v {
                slots[i] = r;
            }
        }
        slots
    };
    let mut out = cdef;
    for (b, r) in bands.iter().zip(results) {
        let (sx, _) = f.ss(b.plane);
        let plane_w = (h.upscaled_width as usize + sx) >> sx;
        if r.len() != (b.y1 - b.y0) * plane_w {
            continue;
        }
        let pl = &mut out[b.plane];
        for (i, y) in (b.y0..b.y1).enumerate() {
            pl.data[y * pl.stride..y * pl.stride + plane_w].copy_from_slice(&r[i * plane_w..(i + 1) * plane_w]);
        }
    }
    out
}

struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// The samples around a rectangle, 3 on every side, by the get source sample process (7.17.6):
/// (w + 6) wide, from (x - 3, y - 3).
fn window(f: &FrameCtx, p: usize, cur: &[Plane; 3], cdef: &[Plane; 3], b: &Band, r: &Rect) -> Vec<i32> {
    let h = f.hdr;
    let (sx, sy) = f.ss(p);
    let end_x = (((h.upscaled_width as usize + sx) >> sx) - 1) as isize;
    let end_y = (((h.frame_height as usize + sy) >> sy) - 1) as isize;
    let ww = r.w + 6;
    let mut win = vec![0i32; ww * (r.h + 6)];
    for i in 0..r.h + 6 {
        let mut y = (r.y as isize + i as isize - 3).clamp(0, end_y);
        let pl = if y < b.stripe_start {
            y = y.max(b.stripe_start - 2);
            &cur[p]
        } else if y > b.stripe_end {
            y = y.min(b.stripe_end + 2);
            &cur[p]
        } else {
            &cdef[p]
        };
        let row = &pl.data[y as usize * pl.stride..];
        for j in 0..ww {
            let x = (r.x as isize + j as isize - 3).clamp(0, end_x);
            win[i * ww + j] = row[x as usize] as i32;
        }
    }
    win
}

/// The Wiener filter process (7.17.4) with its coefficients (7.17.5).
fn wiener(f: &FrameCtx, u: &LrUnit, win: &[i32], r: &Rect, out: &mut [u16], out_w: usize) {
    let coeffs = |c: &[i32; 3]| {
        let mut t = [0i32; 7];
        t[3] = 128;
        for i in 0..3 {
            t[i] = c[i];
            t[6 - i] = c[i];
            t[3] -= 2 * c[i];
        }
        t
    };
    let vf = coeffs(&u.wiener[0]);
    let hf = coeffs(&u.wiener[1]);
    let bd = f.bit_depth;
    // the rounding variables (7.11.3.2) when not compound
    let (round0, round1) = if bd == 12 { (5u32, 9u32) } else { (3, 11) };
    let offset = 1i32 << (bd + FILTER_BITS - round0 - 1);
    let limit = (1i32 << (bd + 1 + FILTER_BITS - round0)) - 1;
    let ww = r.w + 6;
    // each pass tap by tap over whole rows, in i32 (the sums stay under 1 << 26 at 12 bits)
    let mut inter = vec![0i32; (r.h + 6) * r.w];
    let mut acc = vec![0i32; r.w];
    for (row, dst) in inter.chunks_exact_mut(r.w.max(1)).enumerate().take(r.h + 6) {
        let src = &win[row * ww..row * ww + ww];
        acc.fill(0);
        for (t, &k) in hf.iter().enumerate() {
            for (a, &x) in acc.iter_mut().zip(&src[t..t + r.w]) {
                *a += k * x;
            }
        }
        let half = 1i32 << (round0 - 1);
        for (d, &a) in dst.iter_mut().zip(&acc) {
            *d = ((a + half) >> round0).clamp(-offset, limit - offset);
        }
    }
    let max = (1i32 << bd) - 1;
    let half = 1i32 << (round1 - 1);
    for row in 0..r.h {
        acc.fill(0);
        for (t, &k) in vf.iter().enumerate() {
            let src = &inter[(row + t) * r.w..(row + t + 1) * r.w];
            for (a, &x) in acc.iter_mut().zip(src) {
                *a += k * x;
            }
        }
        let dst = &mut out[row * out_w + r.x..row * out_w + r.x + r.w];
        for (d, &a) in dst.iter_mut().zip(&acc) {
            *d = ((a + half) >> round1).clamp(0, max) as u16;
        }
    }
}

/// The self guided filter process (7.17.2) with its two box filters (7.17.3).
fn self_guided(f: &FrameCtx, u: &LrUnit, win: &[i32], cdef: &Plane, r: &Rect, out: &mut [u16], out_w: usize) {
    let set = u.sgr_set as usize;
    let flt0 = box_filter(f, win, cdef, r, set, 0);
    let flt1 = box_filter(f, win, cdef, r, set, 1);
    let w0 = u.sgr_xqd[0] as i64;
    let w1 = u.sgr_xqd[1] as i64;
    let w2 = (1 << SGRPROJ_PRJ_BITS) - w0 - w1;
    let r0 = SGR_PARAMS[set][0] as i64;
    let r1 = SGR_PARAMS[set][2] as i64;
    let max = (1i64 << f.bit_depth) - 1;
    for i in 0..r.h {
        for j in 0..r.w {
            let uu = (cdef.data[(r.y + i) * cdef.stride + r.x + j] as i64) << SGRPROJ_RST_BITS;
            let mut v = w1 * uu;
            v += if r0 != 0 { w0 * flt0[i * r.w + j] } else { w0 * uu };
            v += if r1 != 0 { w2 * flt1[i * r.w + j] } else { w2 * uu };
            out[i * out_w + r.x + j] = round2(v, SGRPROJ_RST_BITS + SGRPROJ_PRJ_BITS).clamp(0, max) as u16;
        }
    }
}

/// The box filter process (7.17.3): F for one pass, empty when its radius is 0.
fn box_filter(f: &FrameCtx, win: &[i32], cdef: &Plane, r: &Rect, set: usize, pass: usize) -> Vec<i64> {
    let rad = SGR_PARAMS[set][pass * 2] as isize;
    if rad == 0 {
        return Vec::new();
    }
    let eps = SGR_PARAMS[set][pass * 2 + 1] as i64;
    let bd = f.bit_depth;
    let n = ((2 * rad + 1) * (2 * rad + 1)) as i64;
    let n2e = n * n * eps;
    let s = ((1 << SGRPROJ_MTABLE_BITS) + n2e / 2) / n2e;
    let one_over_n = ((1 << SGRPROJ_RECIP_BITS) + n / 2) / n;
    let ww = r.w + 6;
    let aw = r.w + 2;
    let mut a_arr = vec![0i64; (r.h + 2) * aw];
    let mut b_arr = vec![0i64; (r.h + 2) * aw];
    for i in -1..r.h as isize + 1 {
        // pass 0 uses only odd rows of A and B
        if pass == 0 && (i & 1) == 0 {
            continue;
        }
        for j in -1..r.w as isize + 1 {
            let mut a = 0i64;
            let mut b = 0i64;
            for dy in -rad..=rad {
                let row = ((i + dy + 3) as usize) * ww;
                for dx in -rad..=rad {
                    let c = win[row + (j + dx + 3) as usize] as i64;
                    a += c * c;
                    b += c;
                }
            }
            let a = round2(a, 2 * (bd - 8));
            let d = round2(b, bd - 8);
            let p = (a * n - d * d).max(0);
            let z = round2(p * s, SGRPROJ_MTABLE_BITS);
            let a2 = if z >= 255 {
                256
            } else if z == 0 {
                1
            } else {
                ((z << SGRPROJ_SGR_BITS) + z / 2) / (z + 1)
            };
            let b2 = ((1 << SGRPROJ_SGR_BITS) - a2) * b * one_over_n;
            let k = (i + 1) as usize * aw + (j + 1) as usize;
            a_arr[k] = a2;
            b_arr[k] = round2(b2, SGRPROJ_RECIP_BITS);
        }
    }
    let mut out = vec![0i64; r.h * r.w];
    for i in 0..r.h {
        let shift = if pass == 0 && (i & 1) == 1 { 4 } else { 5 };
        for j in 0..r.w {
            let mut a = 0i64;
            let mut b = 0i64;
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let weight = if pass == 0 {
                        if ((i as isize + dy) & 1) != 0 {
                            if dx == 0 {
                                6
                            } else {
                                5
                            }
                        } else {
                            0
                        }
                    } else if dx == 0 || dy == 0 {
                        4
                    } else {
                        3
                    };
                    if weight == 0 {
                        continue;
                    }
                    let k = (i as isize + 1 + dy) as usize * aw + (j as isize + 1 + dx) as usize;
                    a += weight * a_arr[k];
                    b += weight * b_arr[k];
                }
            }
            let v = a * cdef.data[(r.y + i) * cdef.stride + r.x + j] as i64 + b;
            out[i * r.w + j] = round2(v, SGRPROJ_SGR_BITS + shift - SGRPROJ_RST_BITS);
        }
    }
    out
}

