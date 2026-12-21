//! A colour filter array's mosaic made full colour. A Bayer pattern (two by two: one red, two
//! greens across from each other, one blue, in any of the four phases) is filled by the
//! gradient-corrected linear interpolation of Malvar, He and Cutler ("High-quality linear
//! interpolation for demosaicing of Bayer-patterned color images", ICASSP 2004): each missing
//! colour from its own neighbours, corrected by the known colour's local change. Past the edge the
//! mosaic goes on in straight lines through each colour's own pixels (two pixels out:
//! 2·v(1) − v(3) and 2·v(0) − v(2)), so a smooth change is read there as within, not folded as a
//! mirror would. Any other pattern (up to 8 × 8, any number of colours), and a mosaic narrower
//! or lower than four pixels, takes the average of the nearest pixels of each colour.

use super::Planes;

/// The pattern: `rows` × `cols` entries, each the plane (0 to `planes` − 1) its pixel measures,
/// its origin the mosaic's top-left pixel.
pub(super) struct Cfa {
    pub rows: usize,
    pub cols: usize,
    pub plane: Vec<usize>,
    pub planes: usize,
}

impl Cfa {
    fn at(&self, x: usize, y: usize) -> usize {
        self.plane[(y % self.rows) * self.cols + x % self.cols]
    }

    /// Whether the pattern is Bayer's: red, green, green, blue (planes 0, 1, 2) in a two by two
    /// square, the greens across from each other, in any phase.
    fn bayer(&self) -> bool {
        if self.rows != 2 || self.cols != 2 || self.planes != 3 {
            return false;
        }
        let p = &self.plane;
        let mut sorted = p.clone();
        sorted.sort_unstable();
        sorted == [0, 1, 1, 2] && ((p[0] == 1 && p[3] == 1) || (p[1] == 1 && p[2] == 1))
    }
}

/// The full-colour picture of mosaic `m` (one plane).
pub(super) fn demosaic(m: &Planes, cfa: &Cfa) -> Planes {
    if cfa.bayer() && m.w >= 4 && m.h >= 4 {
        bayer(m, cfa)
    } else {
        nearest(m, cfa)
    }
}

/// One line of the mosaic with two values more at each end, each going on in a straight line
/// through the pixels of its own colour (every other one); at least four values.
fn extend(line: &[i32], out: &mut [i32]) {
    let n = line.len();
    out[2..n + 2].copy_from_slice(line);
    out[1] = 2 * line[1] - line[3];
    out[0] = 2 * line[0] - line[2];
    out[n + 2] = 2 * line[n - 2] - line[n - 4];
    out[n + 3] = 2 * line[n - 1] - line[n - 3];
}

fn bayer(m: &Planes, cfa: &Cfa) -> Planes {
    let (w, h) = (m.w, m.h);
    // the mosaic with two pixels round it, so the 5 × 5 kernels need no checks: each row
    // extended, then each column of the extended rows
    let (pw, ph) = (w + 4, h + 4);
    let mut p = vec![0i32; pw * ph];
    let mut row = vec![0i32; w];
    for y in 0..h {
        row.iter_mut()
            .zip(&m.v[y * w..(y + 1) * w])
            .for_each(|(r, v)| *r = *v as i32);
        extend(&row, &mut p[(y + 2) * pw..(y + 3) * pw]);
    }
    let mut col = vec![0i32; h];
    let mut ext = vec![0i32; h + 4];
    for x in 0..pw {
        col.iter_mut()
            .enumerate()
            .for_each(|(y, c)| *c = p[(y + 2) * pw + x]);
        extend(&col, &mut ext);
        for (y, v) in ext.iter().enumerate() {
            p[y * pw + x] = *v;
        }
    }
    let mut out = vec![0u16; w * h * 3];
    let clamp = |v: i32| (v.clamp(0, 65535 * 16) / 16) as u16;
    // each band of rows on a core of its own (crate::par)
    crate::par::rows(&mut out, w * 3, |first, band| {
        for (r, line) in band.chunks_mut(w * 3).enumerate() {
            let y = first + r;
            for x in 0..w {
                let c = (y + 2) * pw + x + 2;
                let g = |dx: isize, dy: isize| p[(c as isize + dy * pw as isize + dx) as usize];
                let centre = g(0, 0);
                let here = cfa.at(x, y);
                let o = x * 3;
                // the four kernels (×16: the paper's eighths, its halves made whole)
                let cross1 = g(-1, 0) + g(1, 0) + g(0, -1) + g(0, 1);
                let cross2 = g(-2, 0) + g(2, 0) + g(0, -2) + g(0, 2);
                let diag1 = g(-1, -1) + g(1, -1) + g(-1, 1) + g(1, 1);
                if here == 1 {
                    // green: red and blue from the row's and the column's neighbours
                    let horiz = 8 * (g(-1, 0) + g(1, 0)) + 10 * centre
                        - 2 * diag1
                        - 2 * (g(-2, 0) + g(2, 0))
                        + (g(0, -2) + g(0, 2));
                    let vert = 8 * (g(0, -1) + g(0, 1)) + 10 * centre
                        - 2 * diag1
                        - 2 * (g(0, -2) + g(0, 2))
                        + (g(-2, 0) + g(2, 0));
                    let row_colour = cfa.at(x + 1, y);
                    let (r, b) = if row_colour == 0 {
                        (horiz, vert)
                    } else {
                        (vert, horiz)
                    };
                    line[o] = clamp(r);
                    line[o + 1] = centre as u16;
                    line[o + 2] = clamp(b);
                } else {
                    // red or blue: green from the cross, the other from the diagonals
                    let green = 8 * centre + 4 * cross1 - 2 * cross2;
                    let other = 12 * centre + 4 * diag1 - 3 * cross2;
                    line[o + here] = centre as u16;
                    line[o + 1] = clamp(green);
                    line[o + 2 - here] = clamp(other);
                }
            }
        }
    });
    Planes { w, h, n: 3, v: out }
}

fn nearest(m: &Planes, cfa: &Cfa) -> Planes {
    let (w, h, n) = (m.w, m.h, cfa.planes);
    let mut out = vec![0u16; w * h * n];
    crate::par::rows(&mut out, w * n, |first, band| {
        let mut sum = vec![0u32; n];
        let mut count = vec![0u32; n];
        for (r, line) in band.chunks_mut(w * n).enumerate() {
            for x in 0..w {
                fill(
                    m,
                    cfa,
                    x,
                    first + r,
                    &mut line[x * n..(x + 1) * n],
                    &mut sum,
                    &mut count,
                );
            }
        }
    });
    Planes { w, h, n, v: out }
}

/// One pixel by averages: its own colour as measured, each other from the smallest square round
/// it that has that colour.
fn fill(
    m: &Planes,
    cfa: &Cfa,
    x: usize,
    y: usize,
    out: &mut [u16],
    sum: &mut [u32],
    count: &mut [u32],
) {
    let (w, h) = (m.w, m.h);
    let here = cfa.at(x, y);
    out[here] = m.v[y * w + x];
    for reach in 1..=4isize {
        sum.fill(0);
        count.fill(0);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (yy, xx) = (y as isize + dy, x as isize + dx);
                if yy < 0 || xx < 0 || yy >= h as isize || xx >= w as isize {
                    continue;
                }
                let (xx, yy) = (xx as usize, yy as usize);
                let k = cfa.at(xx, yy);
                sum[k] += m.v[yy * w + xx] as u32;
                count[k] += 1;
            }
        }
        let mut all = true;
        for k in (0..out.len()).filter(|&k| k != here) {
            match (sum[k] + count[k] / 2).checked_div(count[k]) {
                Some(v) => out[k] = v as u16,
                None => all = false,
            }
        }
        if all {
            break;
        }
    }
}
