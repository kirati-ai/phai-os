//! A picture as a card: a thin line round it and a soft shadow under it, so one that is white shows
//! its edges on a white ground (New Project's pictures of programs).

use crate::{resize, Image};

/// `img` as a card, `w` x `h` pixels in all, clear round it: as large as fits with its shadow, its shape
/// kept, in the middle; never made larger than it is. `unit` is how many pixels a design pixel is (2 at 200 %). The
/// line and the shadow are half clear, so they suit a light ground and a dark one. None for a picture
/// or a place with no pixels.
pub fn card(img: &Image, w: usize, h: usize, unit: f32) -> Option<Image> {
    let unit = if unit.is_finite() { unit.clamp(0.5, 8.0) } else { 1.0 };
    let px = |v: f32| (v * unit).round() as usize;
    let (line, blur, down) = (px(1.0).max(1), px(6.0).max(1), px(2.0));
    // the shadow's reach on every side, the same at the top so the card stands in the middle
    let edge = line + blur + down;
    if img.width == 0 || img.height == 0 || img.rgba.len() < img.width * img.height * 4 || w <= 2 * edge || h <= 2 * edge {
        return None;
    }
    let k = ((w - 2 * edge) as f64 / img.width as f64).min((h - 2 * edge) as f64 / img.height as f64).min(1.0);
    let (iw, ih) = (((img.width as f64 * k).round() as usize).clamp(1, w - 2 * edge), ((img.height as f64 * k).round() as usize).clamp(1, h - 2 * edge));
    let small;
    let pic = if (iw, ih) == (img.width, img.height) {
        img
    } else {
        small = resize(img, iw, ih);
        &small
    };
    let (x0, y0) = ((w - iw) / 2, (h - ih) / 2);
    let mut out = vec![0u8; w * h * 4];
    // how far outside the span from..from + len (pixel middles) `v` is
    let outside = |v: usize, from: usize, len: usize| from.saturating_sub(v).max((v + 1).saturating_sub(from + len));
    for y in 0..h {
        let (dy, sy) = (outside(y, y0, ih), outside(y, y0 + down, ih));
        for x in 0..w {
            let at = (y * w + x) * 4;
            let dx = outside(x, x0, iw);
            let d = dx.max(dy);
            let under = if d == 0 {
                let from = ((y - y0) * iw + (x - x0)) * 4;
                out[at..at + 4].copy_from_slice(&pic.rgba[from..from + 4]);
                continue;
            } else if d <= line {
                [128, 128, 128, 150]
            } else {
                let far = ((dx * dx + sy * sy) as f32).sqrt() - line as f32;
                let k = (1.0 - far / (blur as f32 + 1.0)).clamp(0.0, 1.0);
                [0, 0, 0, (k * k * 70.0).round() as u8]
            };
            out[at..at + 4].copy_from_slice(&under);
        }
    }
    Some(Image { width: w, height: h, rgba: out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_white_picture_has_a_line_and_a_shadow() {
        let white = |w: usize, h: usize| Image { width: w, height: h, rgba: vec![255; w * h * 4] };
        let c = card(&white(800, 400), 200, 124, 1.0).unwrap();
        assert_eq!((c.width, c.height, c.rgba.len()), (200, 124, 200 * 124 * 4));
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&c.rgba[(y * 200 + x) * 4..][..4]).unwrap();
        // 182 x 91 in the middle: from (9, 16)
        assert_eq!((at(9, 60), at(190, 60), at(100, 16), at(100, 106)), ([255; 4], [255; 4], [255; 4], [255; 4]));
        assert_eq!((at(8, 60), at(191, 60), at(100, 15), at(100, 107)), ([128, 128, 128, 150], [128, 128, 128, 150], [128, 128, 128, 150], [128, 128, 128, 150]));
        assert!(at(100, 108)[3] > at(100, 112)[3] && at(100, 108)[3] > at(100, 14)[3], "the shadow falls down and fades");
        assert_eq!((at(0, 0)[3], at(199, 123)[3]), (0, 0), "clear at the corners");
    }

    #[test]
    fn odd_sizes() {
        let img = |w: usize, h: usize| Image { width: w, height: h, rgba: vec![9; w * h * 4] };
        // small: as it is, in the middle
        let c = card(&img(10, 10), 60, 60, 1.0).unwrap();
        assert_eq!(c.rgba.chunks_exact(4).filter(|p| *p == [9, 9, 9, 9]).count(), 100);
        // a phone's picture, a line one pixel thin, 200 %
        for (w, h) in [(780, 1458), (3000, 1), (1, 3000)] {
            for k in [1.0, 1.25, 2.0, f32::NAN] {
                assert!(card(&img(w, h), 400, 248, k).is_some(), "{w} x {h} at {k}");
            }
        }
        assert!(card(&img(0, 5), 60, 60, 1.0).is_none() && card(&img(5, 5), 18, 60, 1.0).is_none() && card(&img(5, 5), 0, 0, 1.0).is_none());
        assert!(card(&Image { width: 5, height: 5, rgba: vec![] }, 60, 60, 1.0).is_none(), "fewer bytes than it says");
    }
}
