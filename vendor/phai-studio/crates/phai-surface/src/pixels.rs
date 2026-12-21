//! Pixels: a software canvas for a program with no canvas of its own (Phai Studio's designer on
//! Windows draws a Phai form into one, then shows it). Pixels are `0xAARRGGBB` with alpha
//! premultiplied - in memory B, G, R, A, as a 32-bit Windows DIB keeps them.
//!
//! It draws in design pixels and holds device pixels: `scale` is the screen's (1.5 at 144 dpi), so
//! a form looks sharp at any size. Words and icons come from the program (a mask of coverage).

use crate::Rect;

/// The signed distance from (px, py) to a rounded rectangle's edge: negative inside.
pub fn round_distance(x: f32, y: f32, w: f32, h: f32, radius: f32, px: f32, py: f32) -> f32 {
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let qx = (px - cx).abs() - (w / 2.0 - r);
    let qy = (py - cy).abs() - (h / 2.0 - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// A software canvas (see the module).
#[derive(Debug, Clone)]
pub struct Pixels {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    pub scale: f32,
    /// Where drawing may go, in device pixels (x0, y0, x1, y1); None: everywhere ([`Pixels::set_clip`]).
    pub clip: Option<(i32, i32, i32, i32)>,
}

/// `c` over `under`, both premultiplied.
fn over(under: u32, c: u32) -> u32 {
    let a = c >> 24;
    if a == 255 {
        return c;
    }
    if a == 0 {
        return under;
    }
    let k = 255 - a;
    let ch = |s: u32| {
        let d = (under >> s) & 0xff;
        let v = (c >> s) & 0xff;
        (v + (d * k + 127) / 255).min(255) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// A premultiplied colour with its alpha times `k` (0 to 1).
fn times(c: u32, k: f32) -> u32 {
    if k >= 1.0 {
        return c;
    }
    let m = |s: u32| ((((c >> s) & 0xff) as f32 * k).round() as u32) << s;
    m(24) | m(16) | m(8) | m(0)
}

impl Pixels {
    /// A canvas of `w` by `h` device pixels, all clear.
    pub fn new(w: i32, h: i32, scale: f32) -> Pixels {
        Pixels { w: w.max(0), h: h.max(0), px: vec![0; (w.max(0) * h.max(0)) as usize], scale: if scale > 0.0 { scale } else { 1.0 }, clip: None }
    }

    /// The device pixel at (x, y).
    pub fn at(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return 0;
        }
        self.px[(y * self.w + x) as usize]
    }

    /// Draws only inside the design rectangle `r` from now on; None: everywhere again.
    pub fn set_clip(&mut self, r: Option<Rect>) {
        let s = self.scale;
        self.clip = r.map(|r| ((r.x as f32 * s).round() as i32, (r.y as f32 * s).round() as i32, (r.right() as f32 * s).round() as i32, (r.bottom() as f32 * s).round() as i32));
    }

    fn put(&mut self, x: i32, y: i32, c: u32) {
        if self.clip.is_some_and(|(x0, y0, x1, y1)| x < x0 || y < y0 || x >= x1 || y >= y1) {
            return;
        }
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let i = (y * self.w + x) as usize;
            self.px[i] = over(self.px[i], c);
        }
    }

    /// The device pixels a design rectangle covers, clipped to the canvas.
    fn span(&self, r: Rect) -> (i32, i32, i32, i32) {
        let s = self.scale;
        let x0 = ((r.x as f32 * s).floor() as i32).max(0);
        let y0 = ((r.y as f32 * s).floor() as i32).max(0);
        let x1 = ((r.right() as f32 * s).ceil() as i32).min(self.w);
        let y1 = ((r.bottom() as f32 * s).ceil() as i32).min(self.h);
        (x0, y0, x1, y1)
    }

    /// A design rectangle of one colour, over what is there.
    pub fn fill(&mut self, r: Rect, color: u32) {
        let s = self.scale;
        let (x0, y0, x1, y1) = (((r.x as f32 * s).round() as i32).max(0), ((r.y as f32 * s).round() as i32).max(0), ((r.right() as f32 * s).round() as i32).min(self.w), ((r.bottom() as f32 * s).round() as i32).min(self.h));
        // a line of one design pixel stays at least one device pixel
        let (x1, y1) = (x1.max((x0 + 1).min(self.w)), y1.max((y0 + 1).min(self.h)));
        for y in y0..y1 {
            for x in x0..x1 {
                self.put(x, y, color);
            }
        }
    }

    /// A rounded design rectangle, smooth at its edge; `paint` gives each pixel's colour from its
    /// place and distance to the edge, in design pixels, as phai-display's canvas does.
    pub fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
        let s = self.scale;
        let (x0, y0, x1, y1) = self.span(r);
        let (fx, fy, fw, fh) = (r.x as f32 * s, r.y as f32 * s, r.w as f32 * s, r.h as f32 * s);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = round_distance(fx, fy, fw, fh, radius * s, x as f32 + 0.5, y as f32 + 0.5);
                let cover = (0.5 - d).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let c = paint((x as f32 / s) as i32, (y as f32 / s) as i32, d / s);
                if c != 0 {
                    self.put(x, y, times(c, cover));
                }
            }
        }
    }

    /// Glass over what is behind: darker, a little light at the top, a rim lit emerald by `glow`.
    /// (phai-display frosts what is behind; here it is shaded, close enough to design by.)
    pub fn glass(&mut self, r: Rect, radius: f32, dark: f32, glow: f32) {
        let top = r.y as f32;
        let h = r.h.max(1) as f32;
        let rim = crate::look::rim((50.0 + 90.0 * glow.min(1.5)) as u8);
        self.round(r, radius, &mut |_, y, d| {
            if d > -1.2 {
                rim
            } else {
                let v = ((y as f32 - top) / h).clamp(0.0, 1.0);
                let light = (1.0 - v / 0.5).max(0.0) * 0.08;
                let base = crate::rgba(8, 26, 18, (dark.clamp(0.0, 1.0) * 255.0) as u8);
                over(base, crate::rgba(200, 255, 225, (light * 255.0) as u8))
            }
        });
    }

    /// The genie ([`crate::genie`]): `pic` (`pw` by `ph`, premultiplied `0xAARRGGBB` as these
    /// pixels are) poured between `from` (the window) and `to` (its tile), design pixels, at `t`.
    pub fn genie(&mut self, pic: &[u32], pw: usize, ph: usize, from: Rect, to: Rect, t: f32) {
        if pw == 0 || ph == 0 || pic.len() < pw * ph {
            return;
        }
        let s = self.scale;
        let dev = |r: Rect| Rect::new((r.x as f32 * s).round() as i32, (r.y as f32 * s).round() as i32, (r.w as f32 * s).round() as i32, (r.h as f32 * s).round() as i32);
        let alpha = crate::genie::alpha(t);
        for row in crate::genie::rows(dev(from), dev(to), t) {
            if row.y < 0 || row.y >= self.h {
                continue;
            }
            let sy = ((row.v * ph as f32) as usize).min(ph - 1);
            for x in (row.left as i32).max(0)..(row.right.ceil() as i32).min(self.w) {
                let u = (x as f32 + 0.5 - row.left) / (row.right - row.left);
                let sx = ((u.clamp(0.0, 0.999) * pw as f32) as usize).min(pw - 1);
                let c = pic[sy * pw + sx];
                if c >> 24 != 0 {
                    self.put(x, row.y, times(c, alpha));
                }
            }
        }
    }

    /// A picture (`pw` by `ph`, R G B A each, not premultiplied) at device (x, y), over what is
    /// there, pixel for pixel: a cursor shown in the designer.
    pub fn picture(&mut self, rgba: &[u8], pw: i32, ph: i32, x: i32, y: i32) {
        for j in 0..ph {
            for i in 0..pw {
                let k = ((j * pw + i) * 4) as usize;
                if let [r, g, b, a] = rgba[k..k + 4] {
                    if a > 0 {
                        self.put(x + i, y + j, crate::rgba(r, g, b, a));
                    }
                }
            }
        }
    }

    /// A picture (`pw` by `ph`, R G B A, not premultiplied) stretched over the design rectangle
    /// `dest`, smoothly (each device pixel the mean of the four nearest): a form's grove, a
    /// program's image.
    pub fn image(&mut self, rgba: &[u8], pw: usize, ph: usize, dest: Rect) {
        if pw == 0 || ph == 0 || rgba.len() < pw * ph * 4 {
            return;
        }
        let (x0, y0, x1, y1) = self.span(dest);
        let s = self.scale;
        let (dw, dh) = (dest.w as f32 * s, dest.h as f32 * s);
        if dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let at = |x: usize, y: usize, c: usize| rgba[(y.min(ph - 1) * pw + x.min(pw - 1)) * 4 + c] as f32;
        for y in y0..y1 {
            let fy = ((y as f32 + 0.5 - dest.y as f32 * s) * ph as f32 / dh - 0.5).max(0.0);
            let (iy, ty) = (fy.floor() as usize, fy.fract());
            for x in x0..x1 {
                let fx = ((x as f32 + 0.5 - dest.x as f32 * s) * pw as f32 / dw - 0.5).max(0.0);
                let (ix, tx) = (fx.floor() as usize, fx.fract());
                let c = |k: usize| {
                    let top = at(ix, iy, k) * (1.0 - tx) + at(ix + 1, iy, k) * tx;
                    let bottom = at(ix, iy + 1, k) * (1.0 - tx) + at(ix + 1, iy + 1, k) * tx;
                    (top * (1.0 - ty) + bottom * ty).round() as u8
                };
                let a = c(3);
                if a > 0 {
                    self.put(x, y, crate::rgba(c(0), c(1), c(2), a));
                }
            }
        }
    }

    /// A path (in design pixels) drawn as `ink` in `color` (premultiplied), its edges smooth, only
    /// where the canvas and its clip are: the coverage is worked out for that part alone.
    pub fn fill_path(&mut self, path: &crate::path::Path, ink: crate::path::Ink, color: u32) {
        self.paint_path(path, crate::path::Cover::Ink(ink), &crate::brush::Brush::Solid(color));
    }

    /// A path (in design pixels) covered as `how` (filled, stroked, a pen's line) and painted with
    /// `brush` (a colour, a gradient, a pattern), as [`Self::fill_path`].
    pub fn paint_path(&mut self, path: &crate::path::Path, how: crate::path::Cover, brush: &crate::brush::Brush) {
        if path.is_empty() || brush.solid() == Some(0) || matches!(brush, crate::brush::Brush::Solid(c) if c >> 24 == 0) {
            return;
        }
        let shader = brush.shader(self.scale);
        let (polys, share) = crate::path::covered(path, how, self.scale);
        let Some((x0, y0, x1, y1)) = crate::path::reach(&polys) else { return };
        let (cx0, cy0, cx1, cy1) = self.clip.unwrap_or((0, 0, self.w, self.h));
        let (x0, y0, x1, y1) = (x0.max(cx0).max(0), y0.max(cy0).max(0), x1.min(cx1).min(self.w), y1.min(cy1).min(self.h));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let w = (x1 - x0) as usize;
        let c = crate::path::cover(&polys, x0, y0, w, (y1 - y0) as usize);
        let solid = shader.solid();
        for (i, v) in c.iter().enumerate() {
            let cov = v.min(1.0) * share;
            if cov > 0.002 {
                let (x, y) = (x0 + (i % w) as i32, y0 + (i / w) as i32);
                let colour = solid.unwrap_or_else(|| shader.at(x as f64 + 0.5, y as f64 + 0.5));
                self.put(x, y, times(colour, cov));
            }
        }
    }

    /// Coverage `cov` (`mw` by `mh`, 0 to 255) at device (x, y), in `color`: words, icons.
    pub fn mask(&mut self, cov: &[u8], mw: i32, mh: i32, x: i32, y: i32, color: (u8, u8, u8)) {
        for j in 0..mh {
            for i in 0..mw {
                let a = cov[(j * mw + i) as usize];
                if a > 0 {
                    self.put(x + i, y + j, crate::rgba(color.0, color.1, color.2, a));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rgba;

    /// A clip keeps drawing inside it (at the canvas's scale) until it is taken off.
    #[test]
    fn a_clip_keeps_drawing_inside() {
        let mut p = Pixels::new(40, 40, 2.0);
        p.set_clip(Some(Rect::new(5, 5, 5, 5)));
        p.fill(Rect::new(0, 0, 20, 20), rgba(255, 0, 0, 255));
        assert_eq!(p.at(10, 10), rgba(255, 0, 0, 255));
        assert_eq!(p.at(9, 10), 0);
        assert_eq!(p.at(20, 10), 0);
        p.set_clip(None);
        p.fill(Rect::new(0, 0, 20, 20), rgba(255, 0, 0, 255));
        assert_eq!(p.at(0, 0), rgba(255, 0, 0, 255));
    }

    /// The genie on pixels: at first the window's picture where it stands, part way poured toward
    /// its tile (narrower near it), at the end gone; at a scale of 2 in device pixels.
    #[test]
    fn the_genie_pours_a_picture() {
        let pic = vec![rgba(255, 0, 0, 255); 40 * 30];
        let (win, tile) = (Rect::new(10, 10, 40, 30), Rect::new(60, 80, 10, 10));
        let mut p = Pixels::new(200, 200, 2.0);
        p.genie(&pic, 40, 30, win, tile, 0.0);
        assert_eq!(p.at(30, 30), rgba(255, 0, 0, 255), "the window as it is");
        assert_eq!(p.at(110, 30), 0);
        let width = |p: &Pixels, y: i32| (0..p.w).filter(|&x| p.at(x, y) != 0).count();
        let mut p = Pixels::new(200, 200, 2.0);
        p.genie(&pic, 40, 30, win, tile, 0.6);
        let ys: Vec<i32> = (0..200).filter(|&y| width(&p, y) > 0).collect();
        assert!(!ys.is_empty() && ys[0] > 20, "slid down: {:?}", ys.first());
        assert!(width(&p, *ys.last().unwrap()) < width(&p, ys[0]), "narrower toward the tile");
        let mut p = Pixels::new(200, 200, 2.0);
        p.genie(&pic, 40, 30, win, tile, 1.0);
        assert!(p.px.iter().all(|c| *c == 0), "gone");
    }

    /// The distance is negative inside, zero on the edge, and rounds the corners.
    #[test]
    fn a_rounded_rectangle_s_distance() {
        assert_eq!(round_distance(0.0, 0.0, 100.0, 40.0, 10.0, 50.0, 20.0), -20.0, "the middle: half the height in");
        assert_eq!(round_distance(0.0, 0.0, 100.0, 40.0, 10.0, 50.0, 0.0), 0.0, "on the top edge");
        assert!(round_distance(0.0, 0.0, 100.0, 40.0, 10.0, 0.5, 0.5) > 0.0, "a corner pixel is outside");
    }

    /// At a scale of 2 a design pixel is four device pixels; edges are smooth, colours blend.
    #[test]
    fn it_draws_at_the_screen_s_scale() {
        let mut p = Pixels::new(40, 40, 2.0);
        p.fill(Rect::new(0, 0, 10, 10), rgba(255, 0, 0, 255));
        assert_eq!(p.at(19, 19), rgba(255, 0, 0, 255));
        assert_eq!(p.at(20, 20), 0);
        p.fill(Rect::new(0, 0, 10, 10), rgba(0, 0, 255, 128));
        let c = p.at(5, 5);
        assert!((c >> 16 & 0xff) > 100 && (c & 0xff) > 100 && c >> 24 == 255, "half blue over red: {c:08x}");
        let mut p = Pixels::new(40, 40, 2.0);
        let mut seen = Vec::new();
        p.round(Rect::new(0, 0, 20, 20), 10.0, &mut |x, y, d| {
            seen.push((x, y, d));
            rgba(0, 255, 0, 255)
        });
        assert_eq!(p.at(20, 20) >> 24, 255, "the middle");
        assert_eq!(p.at(0, 0), 0, "the corner, outside the circle");
        let edge = p.at(20, 0) >> 24;
        assert!(edge > 0 && edge < 255, "smooth at the edge: {edge}");
        assert!(seen.iter().any(|&(x, y, d)| (x, y) == (10, 10) && d < -9.0), "paint is asked in design pixels");
    }
}
