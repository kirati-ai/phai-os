//! Inter prediction (spec 8.5.2): a block taken from a reference frame at a motion vector with
//! 1/16-sample precision, through the 8-tap filters, from a reference of the same size or one
//! scaled (up to twice as large, down to a sixteenth).

/// subpel_filters (spec 10.5): [filter][phase][tap], filters numbered REGULAR (EIGHTTAP),
/// SMOOTH, SHARP, BILINEAR.
pub const FILTERS: [[[i32; 8]; 16]; 4] = [
    [
        [0, 0, 0, 128, 0, 0, 0, 0],
        [0, 1, -5, 126, 8, -3, 1, 0],
        [-1, 3, -10, 122, 18, -6, 2, 0],
        [-1, 4, -13, 118, 27, -9, 3, -1],
        [-1, 4, -16, 112, 37, -11, 4, -1],
        [-1, 5, -18, 105, 48, -14, 4, -1],
        [-1, 5, -19, 97, 58, -16, 5, -1],
        [-1, 6, -19, 88, 68, -18, 5, -1],
        [-1, 6, -19, 78, 78, -19, 6, -1],
        [-1, 5, -18, 68, 88, -19, 6, -1],
        [-1, 5, -16, 58, 97, -19, 5, -1],
        [-1, 4, -14, 48, 105, -18, 5, -1],
        [-1, 4, -11, 37, 112, -16, 4, -1],
        [-1, 3, -9, 27, 118, -13, 4, -1],
        [0, 2, -6, 18, 122, -10, 3, -1],
        [0, 1, -3, 8, 126, -5, 1, 0],
    ],
    [
        [0, 0, 0, 128, 0, 0, 0, 0],
        [-3, -1, 32, 64, 38, 1, -3, 0],
        [-2, -2, 29, 63, 41, 2, -3, 0],
        [-2, -2, 26, 63, 43, 4, -4, 0],
        [-2, -3, 24, 62, 46, 5, -4, 0],
        [-2, -3, 21, 60, 49, 7, -4, 0],
        [-1, -4, 18, 59, 51, 9, -4, 0],
        [-1, -4, 16, 57, 53, 12, -4, -1],
        [-1, -4, 14, 55, 55, 14, -4, -1],
        [-1, -4, 12, 53, 57, 16, -4, -1],
        [0, -4, 9, 51, 59, 18, -4, -1],
        [0, -4, 7, 49, 60, 21, -3, -2],
        [0, -4, 5, 46, 62, 24, -3, -2],
        [0, -4, 4, 43, 63, 26, -2, -2],
        [0, -3, 2, 41, 63, 29, -2, -2],
        [0, -3, 1, 38, 64, 32, -1, -3],
    ],
    [
        [0, 0, 0, 128, 0, 0, 0, 0],
        [-1, 3, -7, 127, 8, -3, 1, 0],
        [-2, 5, -13, 125, 17, -6, 3, -1],
        [-3, 7, -17, 121, 27, -10, 5, -2],
        [-4, 9, -20, 115, 37, -13, 6, -2],
        [-4, 10, -23, 108, 48, -16, 8, -3],
        [-4, 10, -24, 100, 59, -19, 9, -3],
        [-4, 11, -24, 90, 70, -21, 10, -4],
        [-4, 11, -23, 80, 80, -23, 11, -4],
        [-4, 10, -21, 70, 90, -24, 11, -4],
        [-3, 9, -19, 59, 100, -24, 10, -4],
        [-3, 8, -16, 48, 108, -23, 10, -4],
        [-2, 6, -13, 37, 115, -20, 9, -4],
        [-2, 5, -10, 27, 121, -17, 7, -3],
        [-1, 3, -6, 17, 125, -13, 5, -2],
        [0, 1, -3, 8, 127, -7, 3, -1],
    ],
    [
        [0, 0, 0, 128, 0, 0, 0, 0],
        [0, 0, 0, 120, 8, 0, 0, 0],
        [0, 0, 0, 112, 16, 0, 0, 0],
        [0, 0, 0, 104, 24, 0, 0, 0],
        [0, 0, 0, 96, 32, 0, 0, 0],
        [0, 0, 0, 88, 40, 0, 0, 0],
        [0, 0, 0, 80, 48, 0, 0, 0],
        [0, 0, 0, 72, 56, 0, 0, 0],
        [0, 0, 0, 64, 64, 0, 0, 0],
        [0, 0, 0, 56, 72, 0, 0, 0],
        [0, 0, 0, 48, 80, 0, 0, 0],
        [0, 0, 0, 40, 88, 0, 0, 0],
        [0, 0, 0, 32, 96, 0, 0, 0],
        [0, 0, 0, 24, 104, 0, 0, 0],
        [0, 0, 0, 16, 112, 0, 0, 0],
        [0, 0, 0, 8, 120, 0, 0, 0],
    ],
];

/// A plane of a reference frame: its samples and its real size (what lies past it is its edge,
/// repeated: spec 8.5.2.3's Clip3(0, lastX, ...)).
pub struct RefPlane<'a> {
    pub data: &'a [u16],
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

/// Where to read in the reference: the top-left sample in 1/16 samples, and the step between
/// output samples (16 when not scaled).
#[derive(Clone, Copy, Debug)]
pub struct Pos {
    pub x: i64,
    pub y: i64,
    pub step_x: i64,
    pub step_y: i64,
}

/// The largest window a 64x64 block can read from a reference scaled by up to 2: 64 outputs
/// step 32 is 63 * 2 + 1 + 8 samples, plus slack.
const WIN: usize = 64 * 2 + 16 + 8;

/// Buffers kept between blocks.
#[derive(Default)]
pub struct Scratch {
    pub win: Vec<u16>,
    pub mid: Vec<u16>,
}

/// Predicts a w x h block into `dst` (rows of `dst_stride`): written, or averaged with what is
/// there when `avg` (the second reference of compound prediction: Round2(p0 + p1, 1)).
#[allow(clippy::too_many_arguments)]
pub fn predict(dst: &mut [u16], dst_stride: usize, w: usize, h: usize, r: &RefPlane, p: Pos, filter: usize, bit_depth: u8, avg: bool, scratch: &mut Scratch) {
    let max = (1i32 << bit_depth) - 1;
    let fx = (p.x & 15) as usize;
    let fy = (p.y & 15) as usize;
    let x0 = (p.x >> 4) - 3;
    let y0 = (p.y >> 4) - 3;
    let cols = ((fx as i64 + (w as i64 - 1) * p.step_x) >> 4) as usize + 8;
    let rows = ((fy as i64 + (h as i64 - 1) * p.step_y) >> 4) as usize + 8;
    if r.width == 0 || r.height == 0 || cols > WIN + 64 || rows > WIN + 64 {
        return;
    }
    // the window, straight from the frame when inside it, else copied with its edges repeated
    let inside = x0 >= 0 && y0 >= 0 && (x0 as usize + cols) <= r.width && (y0 as usize + rows) <= r.height;
    let (src, sstride, base): (&[u16], usize, usize) = if inside {
        (r.data, r.stride, y0 as usize * r.stride + x0 as usize)
    } else {
        let win = &mut scratch.win;
        win.clear();
        win.resize(cols * rows, 0);
        let lx = r.width as i64 - 1;
        let ly = r.height as i64 - 1;
        for yy in 0..rows {
            let sy = (y0 + yy as i64).clamp(0, ly) as usize;
            let line = &r.data[sy * r.stride..];
            for xx in 0..cols {
                let sx = (x0 + xx as i64).clamp(0, lx) as usize;
                win[yy * cols + xx] = line[sx];
            }
        }
        (&scratch.win[..], cols, 0)
    };
    let store = |dst: &mut [u16], i: usize, v: i32| {
        let v = v.clamp(0, max) as u16;
        dst[i] = if avg { ((dst[i] as u32 + v as u32 + 1) >> 1) as u16 } else { v };
    };
    let unscaled = p.step_x == 16 && p.step_y == 16;
    if unscaled && fx == 0 && fy == 0 {
        for yy in 0..h {
            let s = base + (yy + 3) * sstride + 3;
            for xx in 0..w {
                store(dst, yy * dst_stride + xx, src[s + xx] as i32);
            }
        }
        return;
    }
    // horizontal pass into `mid` (rows x w), each rounded and clipped to a sample (spec 8.5.2.4)
    if scratch.mid.len() < rows * 64 {
        scratch.mid.resize(rows * 64, 0);
    }
    let mid = &mut scratch.mid;
    let kx = &FILTERS[filter & 3];
    for yy in 0..rows {
        let s = base + yy * sstride;
        for xx in 0..w {
            let pos = fx + xx * p.step_x as usize;
            let k = &kx[pos & 15];
            let at = s + (pos >> 4);
            let t = &src[at..at + 8];
            let mut sum = 0i32;
            for i in 0..8 {
                sum += k[i] * t[i] as i32;
            }
            mid[yy * 64 + xx] = ((sum + 64) >> 7).clamp(0, max) as u16;
        }
    }
    // vertical pass
    for yy in 0..h {
        let pos = fy + yy * p.step_y as usize;
        let k = &kx[pos & 15];
        let r0 = pos >> 4;
        for xx in 0..w {
            let mut sum = 0i32;
            for i in 0..8 {
                sum += k[i] * mid[(r0 + i) * 64 + xx] as i32;
            }
            store(dst, yy * dst_stride + xx, (sum + 64) >> 7);
        }
    }
}
