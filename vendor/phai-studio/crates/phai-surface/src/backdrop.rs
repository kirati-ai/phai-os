//! A form's grove on Phai OS (`window { background-image: grove(...) }`, phai-theme's
//! [`backdrop`](phai_theme::backdrop)): drawn by the CPU as on Windows, swaying with the form's
//! clock, and frosted glass over it (`backdrop-filter: blur()`) - the grove under a card blurred.
//! Each is made once for its size and frame and kept, so a frame that only moves the pointer
//! draws no grove again.

use std::cell::RefCell;

use crate::sheet::Grove;
use crate::{Painter, Rect};

/// Frames a second a swaying grove is drawn at (as Windows' forms).
const FPS: f32 = 8.0;
/// The widest a grove is drawn before the painter stretches it.
const MAX_W: i32 = 960;

type Key = (i32, i32, String, u64);

/// A frosted box on the form (design pixels, its corners' radius): where the card's lens bends the light.
pub type GlassBox = (Rect, f32);

thread_local! {
    /// The grove as last drawn: its key, its size and its pixels.
    static GROVE: RefCell<Option<(Key, usize, usize, Vec<u8>)>> = const { RefCell::new(None) };
    /// Frosted boxes as last made: by the box, its blur and the grove's key.
    static FROSTS: RefCell<Vec<((Rect, i32, Key), Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

/// The frame a grove is at, at the form's clock `phase` (seconds): 0 for a still one.
fn moment(g: &Grove, phase: f32) -> u64 {
    if g.sways() { (phase.max(0.0) * FPS) as u64 } else { 0 }
}

/// The grove's pixels for `area` at `phase`: (width, height, RGBA), made when they are not kept -
/// by the graphics card where there is one (the `gpu` feature: a lens at each of `glass`), by the
/// CPU else.
fn pixels<R>(g: &Grove, area: Rect, phase: f32, glass: &[GlassBox], with: impl FnOnce(&Key, usize, usize, &[u8]) -> R) -> R {
    let key: Key = (area.w, area.h, format!("{}{glass:?}", g.css()), moment(g, phase));
    GROVE.with(|cell| {
        let mut kept = cell.borrow_mut();
        if kept.as_ref().is_none_or(|k| k.0 != key) {
            let k = ((area.w + MAX_W - 1) / MAX_W).max(1);
            let (w, h) = ((area.w / k).max(1) as usize, (area.h / k).max(1) as usize);
            let t = key.3 as f64 / FPS as f64;
            let boxes: Vec<([f32; 4], f32)> = glass.iter().map(|(r, rad)| ([(r.x - area.x) as f32 / k as f32, (r.y - area.y) as f32 / k as f32, r.w as f32 / k as f32, r.h as f32 / k as f32], rad / k as f32)).collect();
            let px = by_card(g, w as u32, h as u32, t, &boxes).unwrap_or_else(|| g.paint(w, h, t));
            *kept = Some((key.clone(), w, h, px));
        }
        let (k, w, h, px) = kept.as_ref().unwrap();
        with(k, *w, *h, px)
    })
}

/// The grove by the graphics card (phai-gpu), or None: no `gpu` feature, no card, or one that failed.
#[cfg(feature = "gpu")]
fn by_card(g: &Grove, w: u32, h: u32, t: f64, glass: &[([f32; 4], f32)]) -> Option<Vec<u8>> {
    let c = g.color;
    phai_gpu::draw(&phai_gpu::Scene { width: w, height: h, time: (t * g.speed as f64) as f32, tilt: [0.0, 0.0], color: [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0], layers: g.layers as u32, glass: glass.to_vec() })
}

#[cfg(not(feature = "gpu"))]
fn by_card(_: &Grove, _: u32, _: u32, _: f64, _: &[([f32; 4], f32)]) -> Option<Vec<u8>> {
    None
}

/// Draws the grove filling `area`, the card's lens at each of `glass` (the form's frosted cards).
pub fn paint(p: &mut dyn Painter, area: Rect, g: &Grove, phase: f32, glass: &[GlassBox]) {
    if area.w <= 0 || area.h <= 0 {
        return;
    }
    pixels(g, area, phase, glass, |_, w, h, px| p.image(px, w, h, area));
}

/// The grove under box `r` (in `area`, the window) blurred by `blur` pixels: RGBA, `r.w` x `r.h`.
pub fn frosted(g: &Grove, area: Rect, r: Rect, blur: i32, phase: f32, glass: &[GlassBox]) -> Vec<u8> {
    let (bw, bh) = (r.w.max(1) as usize, r.h.max(1) as usize);
    pixels(g, area, phase, glass, |key, w, h, px| {
        let id = (r, blur, key.clone());
        if let Some(px) = FROSTS.with(|f| f.borrow().iter().find(|(k, _)| *k == id).map(|(_, v)| v.clone())) {
            return px;
        }
        // the grove's pixels under the box, at the box's size
        let mut out = vec![0u8; bw * bh * 4];
        for y in 0..bh {
            for x in 0..bw {
                let gx = (((r.x - area.x) as f32 + x as f32 + 0.5) * w as f32 / area.w.max(1) as f32) as isize;
                let gy = (((r.y - area.y) as f32 + y as f32 + 0.5) * h as f32 / area.h.max(1) as f32) as isize;
                let (gx, gy) = (gx.clamp(0, w as isize - 1) as usize, gy.clamp(0, h as isize - 1) as usize);
                out[(y * bw + x) * 4..(y * bw + x) * 4 + 4].copy_from_slice(&px[(gy * w + gx) * 4..(gy * w + gx) * 4 + 4]);
            }
        }
        phai_theme::backdrop::blur(&mut out, bw, bh, ((blur as f32) / 1.7).ceil().max(1.0) as usize);
        FROSTS.with(|f| {
            let mut f = f.borrow_mut();
            // only the last frame's: a swaying grove's old ones are of no use
            f.retain(|(k, _)| k.2 == id.2);
            f.truncate(32);
            f.push((id, out.clone()));
        });
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grove_is_kept_until_its_frame_changes_and_a_card_frosts_it() {
        let g = Grove::default();
        let area = Rect::new(0, 0, 200, 120);
        let a = pixels(&g, area, 0.0, &[], |k, _, _, px| (k.clone(), px.to_vec()));
        let b = pixels(&g, area, 0.05, &[], |k, _, _, px| (k.clone(), px.to_vec()));
        assert_eq!(a, b, "the same frame: kept");
        let c = pixels(&g, area, 2.0, &[], |k, _, _, _| k.clone());
        assert_ne!(a.0, c, "a later frame: drawn again");
        let still = Grove { speed: 0.0, ..g };
        assert_eq!(moment(&still, 9.0), 0);
        // frosted: as large as the card, softer than the grove under it
        let card = Rect::new(20, 20, 80, 60);
        let soft = frosted(&g, area, card, 12, 0.0, &[]);
        assert_eq!(soft.len(), 80 * 60 * 4);
        let sharp = pixels(&g, area, 0.0, &[], |_, w, _, px| (0..80).map(|x| px[(40 * w + 20 + x) * 4 + 1] as i32).collect::<Vec<_>>());
        let blurred: Vec<i32> = (0..80).map(|x| soft[(20 * 80 + x) * 4 + 1] as i32).collect();
        let rough = |v: &[i32]| v.windows(2).map(|p| (p[0] - p[1]).abs()).sum::<i32>();
        assert!(rough(&blurred) < rough(&sharp), "{} {}", rough(&blurred), rough(&sharp));
        assert_eq!(frosted(&g, area, card, 12, 0.0, &[]), soft, "kept");
    }
}
