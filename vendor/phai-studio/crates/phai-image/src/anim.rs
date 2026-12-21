//! Moving pictures (GIF, APNG, animated WebP) drawn frame by frame on one canvas, as each
//! specification says: a frame covers part of the canvas, is laid over what is there or replaces
//! it, and afterwards leaves its part as it is, clears it or puts back what was there before.
//!
//! The canvas is kept once and each frame is handed out as a copy: a picture of ten thousand
//! frames needs memory for the canvas, one saved part and the frame being looked at, never for
//! all the frames at once.

use crate::{Error, Image, Limits};

/// How a frame is laid on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blend {
    /// Its pixels replace the canvas's (APNG's SOURCE, WebP's "do not blend").
    Replace,
    /// Over the canvas with the specification's formula, rounded (GIF's transparency, APNG's OVER).
    Over,
    /// Over the canvas with the integer form libwebp and the browsers use for WebP's frames.
    OverWebp,
}

/// What happens to a frame's part of the canvas before the next frame is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dispose {
    /// Left as it is.
    Keep,
    /// Cleared to transparent (browsers clear to transparent, not to a GIF's background colour).
    Clear,
    /// Put back as it was before the frame was drawn.
    Previous,
}

/// One frame as the file gives it: a rectangle of pixels and how to lay it.
pub(crate) struct Patch {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub blend: Blend,
    pub dispose: Dispose,
    pub delay_ms: u32,
}

/// One frame of a moving picture: the whole canvas as it looks while this frame shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub image: Image,
    /// How long it shows, as the file says. Browsers show a frame of 10 ms or less for 100 ms
    /// (GIFs made for old programs say 0); [`Frame::shown_ms`] gives that.
    pub delay_ms: u32,
}

impl Frame {
    /// How long a browser shows this frame: 100 ms when the file asks for 10 ms or less.
    pub fn shown_ms(&self) -> u32 {
        if self.delay_ms <= 10 { 100 } else { self.delay_ms }
    }
}

/// A whole moving picture, every frame decoded (see [`crate::frames`] for one at a time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Animation {
    pub width: usize,
    pub height: usize,
    /// How many times it plays through: 0 is for ever.
    pub loops: u32,
    pub frames: Vec<Frame>,
}

/// The canvas and what the last frame asked to be done with its part.
pub(crate) struct Canvas {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    // the last frame's rectangle (clipped), its disposal and, for Previous, what was under it
    pending: Option<(usize, usize, usize, usize, Dispose, Vec<u8>)>,
}

/// `s` over `d`, non-premultiplied, rounded to the nearest (PNG's "alpha channel processing", the WebP container's
/// formula): alpha a = sa + da (1 - sa), colour (sc sa + dc da (1 - sa)) / a.
fn over(d: &mut [u8], s: &[u8]) {
    let sa = s[3] as u32;
    if sa == 255 {
        d.copy_from_slice(s);
        return;
    }
    if sa == 0 {
        return;
    }
    let da = d[3] as u32;
    // in 255ths squared: a = sa*255 + da*(255 - sa)
    let a = sa * 255 + da * (255 - sa);
    for c in 0..3 {
        let v = s[c] as u32 * sa * 255 + d[c] as u32 * da * (255 - sa);
        d[c] = ((v + a / 2) / a) as u8;
    }
    d[3] = ((a + 127) / 255) as u8;
}

/// libwebp's blend of a non-premultiplied pixel (anim_decode.c, BlendPixelNonPremult), which the
/// browsers use for WebP too, so frames match them bit for bit.
/// An opaque pixel is copied (libwebp blends only pixels that are not), and so is any pixel over
/// a transparent one: the formula's exact answer there is the pixel itself, which libwebp gives
/// too for frames it draws on a cleared canvas.
fn over_webp(d: &mut [u8], s: &[u8]) {
    let sa = s[3] as u32;
    if sa == 0 {
        return;
    }
    let da = d[3] as u32;
    if sa == 255 || da == 0 {
        d.copy_from_slice(s);
        return;
    }
    let dfa = (da * (256 - sa)) >> 8;
    let ba = sa + dfa;
    let scale = (1u32 << 24) / ba;
    for c in 0..3 {
        let v = (s[c] as u32 * sa + d[c] as u32 * dfa) as u64 * scale as u64;
        d[c] = (v >> 24) as u8;
    }
    d[3] = ba as u8;
}

impl Canvas {
    pub fn new(w: usize, h: usize, limits: &Limits) -> Result<Canvas, Error> {
        if w == 0 || h == 0 {
            return Err(Error::Bad("a picture of no size"));
        }
        if w.checked_mul(h).is_none_or(|n| n > limits.pixels.min(crate::MOST_PIXELS)) {
            return Err(Error::Bad("a picture larger than allowed"));
        }
        Ok(Canvas { w, h, rgba: vec![0; w * h * 4], pending: None })
    }

    /// Lays `p` on the canvas (after doing what the frame before asked) and gives the canvas.
    pub fn draw(&mut self, p: &Patch) -> Frame {
        if let Some((x, y, w, h, how, saved)) = self.pending.take() {
            for row in 0..h {
                let at = ((y + row) * self.w + x) * 4;
                match how {
                    Dispose::Keep => {}
                    Dispose::Clear => self.rgba[at..at + w * 4].fill(0),
                    Dispose::Previous => self.rgba[at..at + w * 4].copy_from_slice(&saved[row * w * 4..(row + 1) * w * 4]),
                }
            }
        }
        // the part of the frame inside the canvas (a GIF's frame may lie partly outside)
        let (x0, y0) = (p.x.min(self.w), p.y.min(self.h));
        let (w, h) = ((p.x.saturating_add(p.w)).min(self.w) - x0, (p.y.saturating_add(p.h)).min(self.h) - y0);
        let mut saved = Vec::new();
        if p.dispose == Dispose::Previous {
            saved.reserve_exact(w * h * 4);
            for row in 0..h {
                let at = ((y0 + row) * self.w + x0) * 4;
                saved.extend_from_slice(&self.rgba[at..at + w * 4]);
            }
        }
        for row in 0..h {
            let d = ((y0 + row) * self.w + x0) * 4;
            let s = (row * p.w) * 4;
            let (dst, src) = (&mut self.rgba[d..d + w * 4], &p.rgba[s..s + w * 4]);
            match p.blend {
                Blend::Replace => dst.copy_from_slice(src),
                Blend::Over => dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0).for_each(|(d, s)| over(d, s)),
                Blend::OverWebp => dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0).for_each(|(d, s)| over_webp(d, s)),
            }
        }
        self.pending = Some((x0, y0, w, h, p.dispose, saved));
        Frame { image: Image { width: self.w, height: self.h, rgba: self.rgba.clone() }, delay_ms: p.delay_ms }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(x: usize, y: usize, px: [u8; 4], blend: Blend, dispose: Dispose) -> Patch {
        Patch { x, y, w: 2, h: 2, rgba: px.repeat(4), blend, dispose, delay_ms: 10 }
    }

    #[test]
    fn disposal_and_blending() {
        let mut c = Canvas::new(3, 3, &Limits::default()).unwrap();
        let f = c.draw(&patch(0, 0, [255, 0, 0, 255], Blend::Replace, Dispose::Previous));
        assert_eq!(&f.image.rgba[0..4], &[255, 0, 0, 255]);
        // the first frame's "previous" puts back the empty canvas
        let f = c.draw(&patch(1, 1, [0, 0, 255, 255], Blend::Over, Dispose::Clear));
        assert_eq!(&f.image.rgba[0..4], &[0, 0, 0, 0], "put back");
        assert_eq!(&f.image.rgba[16..20], &[0, 0, 255, 255]);
        let f = c.draw(&patch(2, 2, [0, 255, 0, 128], Blend::Over, Dispose::Keep));
        assert_eq!(&f.image.rgba[16..20], &[0, 0, 0, 0], "cleared");
        assert_eq!(&f.image.rgba[32..36], &[0, 255, 0, 128], "over nothing keeps its colour");
        // clipped: only the one pixel inside the canvas is drawn
        assert_eq!(f.image.rgba.len(), 36);
        let mut d = [0, 0, 0, 255];
        over(&mut d, &[255, 255, 255, 128]);
        assert_eq!(d, [128, 128, 128, 255]);
        let mut d = [0, 0, 0, 255];
        over_webp(&mut d, &[255, 255, 255, 128]);
        assert_eq!(d[3], 255);
        // a frame far outside the canvas draws nothing and does not panic
        let far = Patch { x: usize::MAX - 1, y: 7, w: 2, h: 2, rgba: vec![9; 16], blend: Blend::Replace, dispose: Dispose::Previous, delay_ms: 0 };
        c.draw(&far);
        c.draw(&far);
        assert_eq!(Frame { image: Image { width: 1, height: 1, rgba: vec![0; 4] }, delay_ms: 0 }.shown_ms(), 100);
    }

    #[test]
    fn huge_canvas_refused_before_memory() {
        assert!(Canvas::new(1 << 20, 1 << 20, &Limits::default()).is_err());
        assert!(Canvas::new(usize::MAX, 2, &Limits::default()).is_err());
        assert!(Canvas::new(100, 100, &Limits { pixels: 99 * 100, ..Limits::default() }).is_err());
        assert!(Canvas::new(0, 5, &Limits::default()).is_err());
    }
}
