//! How long each kind of drawing takes on a 1280 x 800 canvas.
use phai_display::canvas::{Canvas, Rect};
fn main() {
    let (w, h) = (1280usize, 800usize);
    let look = phai_display::look(w, h);
    let mut c = Canvas::new(w, h);
    let t = |name: &str, f: &mut dyn FnMut()| {
        // the fastest of 20: other programs on the computer slow some runs, never speed one up
        let mut best = f64::MAX;
        for _ in 0..20 {
            let s = std::time::Instant::now();
            f();
            best = best.min(s.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!("{name:12} {best:.2} ms");
    };
    t("copy", &mut || c.copy_from(&look.wallpaper));
    t("glass 500k", &mut || c.glass(Rect::new(100, 100, 800, 625), 14.0, &look.frosted, 0.4, 0.2));
    t("shadow", &mut || c.shadow(Rect::new(100, 100, 800, 625), 14.0, 34.0, 12, 0.6));
    t("round 500k", &mut || c.round(Rect::new(100, 100, 800, 625), 14.0, |_, _, _| 0x80102030));
    let pic = vec![0xFF203040u32; 800 * 625];
    t("picture", &mut || c.picture(&pic, 800, Rect::new(0, 0, 800, 625), 100, 100, 14.0));
    // a fading window's frame: the screen kept from before copied back under it, its picture at
    // half strength and its shadow over it (what phai-display draws while a window fades)
    let backdrop = c.px.clone();
    let r = Rect::new(100, 100, 800, 625);
    t("fade frame", &mut || {
        let a = r.grow(28);
        for y in a.y..a.bottom() {
            let i = y as usize * w + a.x as usize;
            c.px[i..i + a.w as usize].copy_from_slice(&backdrop[i..i + a.w as usize]);
        }
        c.shadow(r, 14.0, 18.0, 6, 0.2);
        c.picture_scaled(&pic, 800, 625, r, 0.5);
    });
}
