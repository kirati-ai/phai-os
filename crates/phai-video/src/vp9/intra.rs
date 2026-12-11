//! Intra prediction (spec 8.5.1): the edges around a transform block, then the ten predictors.

pub const DC_PRED: u8 = 0;
pub const V_PRED: u8 = 1;
pub const H_PRED: u8 = 2;
pub const D45_PRED: u8 = 3;
pub const D135_PRED: u8 = 4;
pub const D117_PRED: u8 = 5;
pub const D153_PRED: u8 = 6;
pub const D207_PRED: u8 = 7;
pub const D63_PRED: u8 = 8;
pub const TM_PRED: u8 = 9;

/// Where a transform block sits and what is around it.
pub struct Edge {
    /// The block's top-left sample in the plane.
    pub x: usize,
    pub y: usize,
    /// log2 of its size in samples (2..5).
    pub log2: u32,
    pub have_left: bool,
    pub have_above: bool,
    /// The above-right samples belong to this block (not its right edge).
    pub have_right: bool,
    /// The last decoded column and row of the plane (MiCols * 8 >> ss - 1).
    pub max_x: usize,
    pub max_y: usize,
    pub bit_depth: u8,
}

#[inline(always)]
fn avg2(a: u16, b: u16) -> u16 {
    ((a as u32 + b as u32 + 1) >> 1) as u16
}
#[inline(always)]
fn avg3(a: u16, b: u16, c: u16) -> u16 {
    ((a as u32 + 2 * b as u32 + c as u32 + 2) >> 2) as u16
}

/// Predicts into `plane` (rows of `stride`) at the block, reading its edges from the same plane.
pub fn predict(plane: &mut [u16], stride: usize, e: &Edge, mode: u8) {
    let mut rows: Vec<&mut [u16]> = plane.chunks_mut(stride.max(1)).collect();
    predict_rows(&mut rows, e, mode);
}

/// The same on a plane given as its rows (`rows[y][x]`; the rows may be only some columns of
/// the frame's, x counted from the first of them).
pub fn predict_rows(rows: &mut [&mut [u16]], e: &Edge, mode: u8) {
    let bs = 1usize << e.log2;
    let base = 1u32 << (e.bit_depth - 1);
    // the edges (spec 8.5.1.1)
    let mut above = [0u16; 65]; // above[0] is aboveRow[-1]
    let mut left = [0u16; 32];
    if e.have_left {
        for (i, l) in left.iter_mut().enumerate().take(bs) {
            let yy = (e.y + i).min(e.max_y);
            *l = rows[yy][e.x - 1];
        }
    } else {
        left[..bs].fill((base + 1) as u16);
    }
    if e.have_above {
        let row = &rows[e.y - 1];
        for i in 0..bs {
            above[1 + i] = row[(e.x + i).min(e.max_x)];
        }
        if e.have_right && bs == 4 {
            for i in bs..2 * bs {
                above[1 + i] = row[(e.x + i).min(e.max_x)];
            }
        } else {
            let last = above[bs];
            above[1 + bs..1 + 2 * bs].fill(last);
        }
        above[0] = if e.have_left { row[e.x - 1] } else { (base + 1) as u16 };
    } else {
        above[..1 + 2 * bs].fill((base - 1) as u16);
    }
    let a = |i: isize| above[(i + 1) as usize];
    let l = |i: usize| left[i];
    let max = ((1u32 << e.bit_depth) - 1) as i32;
    // the block is made here, then written row by row
    let mut out = [[0u16; 32]; 32];
    let mut put = |r: usize, c: usize, v: u16| out[r][c] = v;
    match mode {
        V_PRED => {
            for r in 0..bs {
                for c in 0..bs {
                    put(r, c, a(c as isize));
                }
            }
        }
        H_PRED => {
            for r in 0..bs {
                for c in 0..bs {
                    put(r, c, l(r));
                }
            }
        }
        D207_PRED => {
            let mut p = [[0u16; 32]; 32];
            for r in 0..bs - 1 {
                p[r][0] = avg2(l(r), l(r + 1));
            }
            p[bs - 1][0] = l(bs - 1);
            if bs >= 3 {
                for r in 0..bs - 2 {
                    p[r][1] = avg3(l(r), l(r + 1), l(r + 2));
                }
            }
            p[bs - 2][1] = avg3(l(bs - 2), l(bs - 1), l(bs - 1));
            p[bs - 1][1] = l(bs - 1);
            for c in 2..bs {
                p[bs - 1][c] = l(bs - 1);
            }
            for r in (0..bs - 1).rev() {
                for c in 2..bs {
                    p[r][c] = p[r + 1][c - 2];
                }
            }
            for r in 0..bs {
                for c in 0..bs {
                    put(r, c, p[r][c]);
                }
            }
        }
        D45_PRED => {
            for r in 0..bs {
                for c in 0..bs {
                    let i = (r + c) as isize;
                    let v = if r + c + 2 < 2 * bs { avg3(a(i), a(i + 1), a(i + 2)) } else { a(2 * bs as isize - 1) };
                    put(r, c, v);
                }
            }
        }
        D63_PRED => {
            for r in 0..bs {
                for c in 0..bs {
                    let i = (r / 2 + c) as isize;
                    let v = if r & 1 == 1 { avg3(a(i), a(i + 1), a(i + 2)) } else { avg2(a(i), a(i + 1)) };
                    put(r, c, v);
                }
            }
        }
        D117_PRED => {
            let mut p = [[0u16; 32]; 32];
            for c in 0..bs {
                p[0][c] = avg2(a(c as isize - 1), a(c as isize));
            }
            p[1][0] = avg3(l(0), a(-1), a(0));
            for c in 1..bs {
                p[1][c] = avg3(a(c as isize - 2), a(c as isize - 1), a(c as isize));
            }
            p[2][0] = avg3(a(-1), l(0), l(1));
            for r in 3..bs {
                p[r][0] = avg3(l(r - 3), l(r - 2), l(r - 1));
            }
            for r in 2..bs {
                for c in 1..bs {
                    p[r][c] = p[r - 2][c - 1];
                }
            }
            for r in 0..bs {
                for c in 0..bs {
                    put(r, c, p[r][c]);
                }
            }
        }
        D135_PRED => {
            let mut p = [[0u16; 32]; 32];
            p[0][0] = avg3(l(0), a(-1), a(0));
            for c in 1..bs {
                p[0][c] = avg3(a(c as isize - 2), a(c as isize - 1), a(c as isize));
            }
            p[1][0] = avg3(a(-1), l(0), l(1));
            for r in 2..bs {
                p[r][0] = avg3(l(r - 2), l(r - 1), l(r));
            }
            for r in 1..bs {
                for c in 1..bs {
                    p[r][c] = p[r - 1][c - 1];
                }
            }
            for r in 0..bs {
                for c in 0..bs {
                    put(r, c, p[r][c]);
                }
            }
        }
        D153_PRED => {
            let mut p = [[0u16; 32]; 32];
            p[0][0] = avg2(l(0), a(-1));
            for r in 1..bs {
                p[r][0] = avg2(l(r - 1), l(r));
            }
            p[0][1] = avg3(l(0), a(-1), a(0));
            p[1][1] = avg3(a(-1), l(0), l(1));
            for r in 2..bs {
                p[r][1] = avg3(l(r - 2), l(r - 1), l(r));
            }
            for c in 2..bs {
                p[0][c] = avg3(a(c as isize - 3), a(c as isize - 2), a(c as isize - 1));
            }
            for r in 1..bs {
                for c in 2..bs {
                    p[r][c] = p[r - 1][c - 2];
                }
            }
            for r in 0..bs {
                for c in 0..bs {
                    put(r, c, p[r][c]);
                }
            }
        }
        TM_PRED => {
            let corner = a(-1) as i32;
            for r in 0..bs {
                for c in 0..bs {
                    let v = (l(r) as i32 + a(c as isize) as i32 - corner).clamp(0, max);
                    put(r, c, v as u16);
                }
            }
        }
        _ => {
            // DC_PRED (and any mode number past the end, which a broken stream cannot give)
            let v = match (e.have_left, e.have_above) {
                (true, true) => {
                    let s: u32 = left[..bs].iter().map(|&v| v as u32).sum::<u32>() + above[1..1 + bs].iter().map(|&v| v as u32).sum::<u32>();
                    (s + bs as u32) >> (e.log2 + 1)
                }
                (true, false) => {
                    let s: u32 = left[..bs].iter().map(|&v| v as u32).sum();
                    (s + (bs as u32 >> 1)) >> e.log2
                }
                (false, true) => {
                    let s: u32 = above[1..1 + bs].iter().map(|&v| v as u32).sum();
                    (s + (bs as u32 >> 1)) >> e.log2
                }
                (false, false) => base,
            };
            for r in 0..bs {
                for c in 0..bs {
                    put(r, c, v as u16);
                }
            }
        }
    }
    for (row, src) in rows[e.y..e.y + bs].iter_mut().zip(out.iter()) {
        row[e.x..e.x + bs].copy_from_slice(&src[..bs]);
    }
}
