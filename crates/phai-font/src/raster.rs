//! Outlines to coverage: every edge adds the signed area it covers to the cells it crosses, and a
//! running sum along each row gives how much of each pixel is inside (non-zero filling, clamped,
//! which is right for the overlapping contours variable-font instances keep). Curves are cut into
//! lines short enough that the error stays under a tenth of a pixel.

use crate::Cmd;

/// A glyph drawn: `w` x `h` coverage values (0-255), its top-left at (`left`, `top`) from the pen
/// on the baseline (y down).
#[derive(Debug, Clone, Default)]
pub struct Bitmap {
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    pub cov: Vec<u8>,
}

struct Acc {
    w: usize,
    h: usize,
    a: Vec<f32>,
}

impl Acc {
    fn line(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
        if (y0 - y1).abs() < 1e-6 {
            return;
        }
        let (dir, (x0, y0), (x1, y1)) = if y0 < y1 { (1.0, (x0, y0), (x1, y1)) } else { (-1.0, (x1, y1), (x0, y0)) };
        let dxdy = (x1 - x0) / (y1 - y0);
        let wmax = self.w as f32;
        let ystart = y0.max(0.0);
        let yend = y1.min(self.h as f32);
        let mut x = x0 + (ystart - y0) * dxdy;
        let mut row = ystart.floor() as usize;
        while (row as f32) < yend {
            let top = (row as f32).max(ystart);
            let bot = ((row + 1) as f32).min(yend);
            let dy = bot - top;
            if dy <= 0.0 {
                row += 1;
                continue;
            }
            let xn = x + dxdy * dy;
            let d = dy * dir;
            let (xa, xb) = if x < xn { (x.clamp(0.0, wmax), xn.clamp(0.0, wmax)) } else { (xn.clamp(0.0, wmax), x.clamp(0.0, wmax)) };
            let base = row * (self.w + 2);
            let ia = xa.floor() as usize;
            let ib = xb.ceil() as usize;
            if ib <= ia + 1 {
                // inside one cell: the part right of the edge's middle is covered
                let xm = (xa + xb) / 2.0 - ia as f32;
                self.a[base + ia] += d * (1.0 - xm);
                self.a[base + ia + 1] += d * xm;
            } else {
                // across cells: the edge's area spread by how far it runs in each
                let s = 1.0 / (xb - xa);
                let fa = xa - ia as f32;
                let a0 = 0.5 * s * (1.0 - fa) * (1.0 - fa);
                let fb = xb - (ib - 1) as f32;
                let am = 0.5 * s * fb * fb;
                self.a[base + ia] += d * a0;
                if ib == ia + 2 {
                    self.a[base + ia + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - fa);
                    self.a[base + ia + 1] += d * (a1 - a0);
                    for i in ia + 2..ib - 1 {
                        self.a[base + i] += d * s;
                    }
                    let a2 = a1 + (ib - ia - 3) as f32 * s;
                    self.a[base + ib - 1] += d * (1.0 - a2 - am);
                }
                self.a[base + ib] += d * am;
            }
            x = xn;
            row += 1;
        }
    }
}

/// Draws an outline at `scale` pixels per font unit, the pen at x = `dx` (a fraction of a pixel).
pub fn rasterize(cmds: &[Cmd], scale: f32, dx: f32) -> Bitmap {
    // the outline in pixels, y down, and its bounds
    let (mut xmin, mut ymin, mut xmax, mut ymax) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut see = |x: f32, y: f32| {
        xmin = xmin.min(x);
        xmax = xmax.max(x);
        ymin = ymin.min(y);
        ymax = ymax.max(y);
    };
    for c in cmds {
        match *c {
            Cmd::Move(x, y) | Cmd::Line(x, y) => see(x * scale + dx, -y * scale),
            Cmd::Quad(a, b, x, y) => {
                see(a * scale + dx, -b * scale);
                see(x * scale + dx, -y * scale);
            }
            Cmd::Close => {}
        }
    }
    if xmin > xmax {
        return Bitmap::default();
    }
    let (left, top) = (xmin.floor() as i32, ymin.floor() as i32);
    let (w, h) = ((xmax.ceil() as i32 - left).max(1) as usize, (ymax.ceil() as i32 - top).max(1) as usize);
    let mut acc = Acc { w, h, a: vec![0.0; (w + 2) * h + 1] };
    let px = |x: f32, y: f32| (x * scale + dx - left as f32, -y * scale - top as f32);
    let (mut start, mut cur) = ((0.0, 0.0), (0.0, 0.0));
    for c in cmds {
        match *c {
            Cmd::Move(x, y) => {
                if cur != start {
                    acc.line(cur, start);
                }
                start = px(x, y);
                cur = start;
            }
            Cmd::Line(x, y) => {
                let p = px(x, y);
                acc.line(cur, p);
                cur = p;
            }
            Cmd::Quad(a, b, x, y) => {
                let (c1, p) = (px(a, b), px(x, y));
                // segments so the curve strays under 0.1 px: n = sqrt(|p0 - 2c + p| / 0.8)
                let dd = ((cur.0 - 2.0 * c1.0 + p.0).powi(2) + (cur.1 - 2.0 * c1.1 + p.1).powi(2)).sqrt();
                let n = ((dd / 0.8).sqrt().ceil() as usize).clamp(1, 64);
                let mut last = cur;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let q = (u * u * cur.0 + 2.0 * u * t * c1.0 + t * t * p.0, u * u * cur.1 + 2.0 * u * t * c1.1 + t * t * p.1);
                    acc.line(last, q);
                    last = q;
                }
                cur = p;
            }
            Cmd::Close => {
                if cur != start {
                    acc.line(cur, start);
                }
                cur = start;
            }
        }
    }
    if cur != start {
        acc.line(cur, start);
    }
    let mut cov = vec![0u8; w * h];
    for y in 0..h {
        let mut s = 0.0f32;
        for x in 0..w {
            s += acc.a[y * (w + 2) + x];
            cov[y * w + x] = (s.abs().min(1.0) * 255.0 + 0.5) as u8;
        }
    }
    Bitmap { left, top, w, h, cov }
}
